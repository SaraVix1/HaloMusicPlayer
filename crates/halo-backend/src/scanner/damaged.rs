//! Songs whose damaged tags an older Halo couldn't read are in the library by
//! their file name only, and a scan skips them (their files haven't changed):
//! read once more, now that `halo_tags::open` copes with them.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::Connection;

use super::{metadata, process_file, read_scan_options, ScanOptions};
use crate::backend::{Backend, BackendEvent};
use crate::commands::ui::{get_pref, set_pref};

/// Set once all of them have been read.
const DONE: &str = "scan.damaged_tags_read";

/// Returns how many songs have their tags now.
pub fn read_again(db: &Mutex<Connection>, art_dir: &Path) -> Result<usize, String> {
    if get_pref(DONE.into(), db)?.is_some() {
        return Ok(0);
    }
    let (songs, options) = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        let mut st = conn
            .prepare(
                "SELECT file_path, folder_id FROM tracks t WHERE album_name IS NULL AND kind NOT IN ('missing', 'temp')
                 AND NOT EXISTS (SELECT 1 FROM track_artists a WHERE a.track_id = t.id) ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = st.query_map([], |r| Ok((PathBuf::from(r.get::<_, String>(0)?), r.get(1)?))).map_err(|e| e.to_string())?;
        let songs: Vec<(PathBuf, Option<i64>)> = rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
        let (delimiters, extensions) = read_scan_options(&conn).map_err(|e| e.to_string())?;
        (songs, ScanOptions { override_metadata: true, delimiters, extensions })
    };
    let (mut found, mut all) = (0, true);
    for (path, folder) in songs {
        let Ok(meta) = metadata::extract(&path) else {
            // (A drive that isn't there now may be back next time.)
            all &= path.exists();
            continue;
        };
        if meta.album_name.is_none() && meta.artists.is_empty() {
            continue;
        }
        std::fs::create_dir_all(art_dir).map_err(|e| e.to_string())?;
        match process_file(db, folder, &path, &options, art_dir) {
            Ok(_) => found += 1,
            Err(e) => eprintln!("damaged tags: {}: {e}", path.display()),
        }
    }
    if all {
        set_pref(DONE.into(), "1".into(), db)?;
    }
    Ok(found)
}

/// [`read_again`], beside everything else.
pub fn start(app: &Backend) {
    let app = app.clone();
    let _ = std::thread::Builder::new().name("halo-damaged".into()).spawn(move || {
        let _busy = crate::busy::Guard::new();
        match read_again(app.db(), &app.path().art_dir()) {
            Ok(0) => {}
            Ok(n) => {
                super::reclassify_audiobooks(app.db());
                app.emit(BackendEvent::LibraryChanged);
                eprintln!("damaged tags: {n} songs read again");
            }
            Err(e) => eprintln!("damaged tags: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An MP3 whose year is "abcd": lofty alone refuses the whole file.
    fn damaged(path: &Path) {
        let frame = |id: &str, t: &str| [id.as_bytes(), &(t.len() as u32 + 1).to_be_bytes(), &[0, 0, 0], t.as_bytes()].concat();
        let frames = [frame("TIT2", "Song"), frame("TYER", "abcd"), frame("TALB", "Album"), frame("TPE1", "Singer")].concat();
        let mut sound = vec![0xff, 0xfb, 0x90, 0x00];
        sound.resize(417, 0);
        std::fs::write(path, [&b"ID3\x03\0\0\0\0\0"[..], &[frames.len() as u8], &frames, &sound.repeat(20)].concat()).unwrap();
    }

    #[test]
    fn a_song_known_by_its_file_name_gets_its_tags() {
        let dir = std::env::temp_dir().join(format!("halo-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let song = dir.join("file name.mp3");
        damaged(&song);
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path, title, rating) VALUES (1, ?1, 'file name', 4)", [song.to_str()]).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path, title) VALUES (2, '/gone/away.mp3', 'away')", []).unwrap();
        let db = Mutex::new(conn);

        assert_eq!(read_again(&db, &dir.join("art")).unwrap(), 1);
        let row = |sql: &str| db.lock().unwrap().query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(row("SELECT title || '/' || album_name || '/' || rating FROM tracks WHERE id = 1"), "Song/Album/4");
        assert_eq!(row("SELECT name FROM artists"), "Singer");
        // One couldn't be looked at: again next time, then never more.
        assert!(get_pref(DONE.into(), &db).unwrap().is_none());
        db.lock().unwrap().execute("DELETE FROM tracks WHERE id = 2", []).unwrap();
        assert_eq!(read_again(&db, &dir.join("art")).unwrap(), 0);
        assert!(get_pref(DONE.into(), &db).unwrap().is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
