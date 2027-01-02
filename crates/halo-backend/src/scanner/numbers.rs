//! Older Halos found no track number in a FLAC, OGG or Opus file that writes it
//! as "1/7", and a scan skips songs whose files haven't changed: their numbers
//! are read once more.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use lofty::file::TaggedFileExt;
use rusqlite::{params, Connection};

use crate::backend::{Backend, BackendEvent};
use crate::commands::ui::{get_pref, set_pref};

/// Absent until the first run; then the ids of the songs whose files weren't
/// there (a drive that isn't plugged in), to look at next time.
const LEFT: &str = "scan.numbers_left";

/// Returns how many songs got a number. Only fills in what is empty.
pub fn read_again(db: &Mutex<Connection>) -> Result<usize, String> {
    let left: Option<HashSet<i64>> =
        get_pref(LEFT.into(), db)?.map(|s| s.split(',').filter_map(|id| id.parse().ok()).collect());
    if left.as_ref().is_some_and(|l| l.is_empty()) {
        return Ok(0);
    }
    let songs: Vec<(i64, String)> = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        let mut st = conn
            .prepare(
                "SELECT id, file_path FROM tracks WHERE (track_number IS NULL OR disc_number IS NULL)
                 AND file_format IN ('Flac', 'Vorbis', 'Opus', 'Speex') AND kind <> 'temp' ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    let (mut found, mut away) = (0, Vec::new());
    for (id, path) in songs.into_iter().filter(|(id, _)| left.as_ref().is_none_or(|l| l.contains(id))) {
        let path = Path::new(&path);
        if !path.exists() {
            away.push(id.to_string());
            continue;
        }
        let Ok(file) = halo_tags::open(path) else { continue };
        let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else { continue };
        let (track, disc) = (halo_tags::track(tag).0, halo_tags::disc(tag).0);
        if track.is_none() && disc.is_none() {
            continue;
        }
        let conn = db.lock().map_err(|e| e.to_string())?;
        found += conn
            .execute(
                "UPDATE tracks SET track_number = COALESCE(track_number, ?2), disc_number = COALESCE(disc_number, ?3)
                 WHERE id = ?1 AND ((track_number IS NULL AND ?2 IS NOT NULL) OR (disc_number IS NULL AND ?3 IS NOT NULL))",
                params![id, track, disc],
            )
            .map_err(|e| e.to_string())?;
    }
    set_pref(LEFT.into(), away.join(","), db)?;
    Ok(found)
}

/// [`read_again`], beside everything else.
pub fn start(app: &Backend) {
    let app = app.clone();
    let _ = std::thread::Builder::new().name("halo-numbers".into()).spawn(move || {
        let _busy = crate::busy::Guard::new();
        match read_again(app.db()) {
            Ok(0) => {}
            Ok(n) => {
                app.emit(BackendEvent::LibraryChanged);
                eprintln!("track numbers: {n} songs have theirs now");
            }
            Err(e) => eprintln!("track numbers: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use lofty::config::WriteOptions;
    use lofty::tag::{ItemKey, Tag, TagExt, TagType};

    use super::*;

    /// A FLAC without sound whose numbers are written as pairs.
    fn flac(path: &Path, track: &str, disc: &str) {
        let info = [&[16, 0, 16, 0, 0, 0, 0, 0, 0, 0][..], &((44100u64 << 44) | (15 << 36)).to_be_bytes(), &[0; 16]].concat();
        std::fs::write(path, [&b"fLaC\x00\x00\x00\x22"[..], &info, &[0x81, 0, 4, 0], &[0; 1024]].concat()).unwrap();
        let mut tag = Tag::new(TagType::VorbisComments);
        tag.insert_text(ItemKey::TrackNumber, track.into());
        tag.insert_text(ItemKey::DiscNumber, disc.into());
        tag.save_to_path(path, WriteOptions::default()).unwrap();
    }

    #[test]
    fn songs_in_the_library_get_their_numbers() {
        let dir = std::env::temp_dir().join(format!("halo-numbers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = |n: &str| dir.join(n);
        flac(&at("a.flac"), "3/7", "1/2");
        flac(&at("b.flac"), "4/7", "2/2");
        let meta = super::super::metadata::extract(&at("a.flac")).unwrap();
        assert_eq!((meta.track_number, meta.disc_number), (Some(3), Some(1)));

        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        for (id, name, track) in [(1, "a.flac", None), (2, "b.flac", Some(9)), (3, "away.flac", None::<i64>)] {
            conn.execute(
                "INSERT INTO tracks (id, file_path, title, file_format, track_number) VALUES (?1, ?2, 't', 'Flac', ?3)",
                params![id, at(name).to_str(), track],
            )
            .unwrap();
        }
        let db = Mutex::new(conn);
        let row = |id: i64| {
            let conn = db.lock().unwrap();
            conn.query_row("SELECT track_number, disc_number FROM tracks WHERE id = ?1", [id], |r| {
                Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?))
            })
            .unwrap()
        };
        assert_eq!(read_again(&db).unwrap(), 2);
        // What was there stays.
        assert_eq!((row(1), row(2), row(3)), ((Some(3), Some(1)), (Some(9), Some(2)), (None, None)));
        // The one that wasn't there is looked at once it is, and nothing else.
        assert_eq!(get_pref(LEFT.into(), &db).unwrap().as_deref(), Some("3"));
        db.lock().unwrap().execute("UPDATE tracks SET track_number = NULL WHERE id = 1", []).unwrap();
        flac(&at("away.flac"), "5/7", "x");
        assert_eq!(read_again(&db).unwrap(), 1);
        assert_eq!((row(1).0, row(3)), (None, (Some(5), None)));
        assert_eq!(get_pref(LEFT.into(), &db).unwrap().as_deref(), Some(""));
        assert_eq!(read_again(&db).unwrap(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
