//! Halo's copies of the covers (`AppPaths::art_dir`), when they aren't where
//! the library says: moved out of a phone's cache, or deleted from outside.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection};

use super::{art, metadata};
use crate::backend::{Backend, BackendEvent};

/// Bring the covers of an older Halo from `from` to `to`, and everything that
/// names them. Also when the files are gone: [`restore`] then makes them anew.
pub fn move_art(conn: &mut Connection, from: &Path, to: &Path) -> Result<(), String> {
    if from == to {
        return Ok(());
    }
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let (old, new) = (entry.path(), to.join(entry.file_name()));
        // (Named by content: one that is there already is the same.)
        if !new.exists() && std::fs::rename(&old, &new).is_err() {
            std::fs::copy(&old, &new).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(&old);
    }
    let _ = std::fs::remove_dir(from);
    let prefix = |p: &Path| format!("{}/", p.to_string_lossy());
    let names = params![prefix(from), prefix(to)];
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for (table, column) in [
        ("tracks", "album_art_path"),
        ("cover_backups", "old_art_path"),
        ("cover_backups", "new_art_path"),
        ("cover_backups", "old_pictures"),
        ("cover_backups", "new_pictures"),
        ("tag_edit_history", "changes"),
    ] {
        let sql = format!("UPDATE {table} SET {column} = replace({column}, ?1, ?2) WHERE instr({column}, ?1) > 0");
        tx.execute(&sql, names).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

/// Read covers that are gone from the disk out of the music files again.
/// `found` is called now and then, and at the end, once some are back.
pub fn restore(db: &Mutex<Connection>, art_dir: &Path, mut found: impl FnMut()) -> Result<usize, String> {
    let songs: Vec<(i64, PathBuf, String)> = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        let mut st = conn
            .prepare("SELECT id, file_path, album_art_path FROM tracks WHERE album_art_path IS NOT NULL AND kind <> 'missing' ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?), r.get(2)?))).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    let (mut back, mut told, mut last) = (0, 0, Instant::now());
    for (id, file, shown) in songs {
        // (The songs of an album share one: the first brings it back for all.)
        if Path::new(&shown).exists() {
            continue;
        }
        // A file that can't be read now (a drive that isn't there) may be back next time.
        let Ok(meta) = metadata::extract(&file) else { continue };
        let now = match &meta.album_art {
            Some(picture) => {
                std::fs::create_dir_all(art_dir).map_err(|e| e.to_string())?;
                Some(art::cache_picture(picture, art_dir)?)
            }
            None => None,
        };
        back += usize::from(now.is_some());
        if now.as_ref() != Some(&shown) {
            // (Not over a cover the user has changed in the meantime.)
            let conn = db.lock().map_err(|e| e.to_string())?;
            conn.execute("UPDATE tracks SET album_art_path = ?2 WHERE id = ?1 AND album_art_path = ?3", params![id, now, shown])
                .map_err(|e| e.to_string())?;
        }
        if back > told && last.elapsed() > Duration::from_secs(2) {
            found();
            (told, last) = (back, Instant::now());
        }
    }
    if back > told {
        found();
    }
    Ok(back)
}

/// [`restore`], beside everything else.
pub fn start(app: &Backend) {
    let app = app.clone();
    let _ = std::thread::Builder::new().name("halo-covers".into()).spawn(move || {
        match restore(app.db(), &app.path().art_dir(), || app.emit(BackendEvent::LibraryChanged)) {
            Ok(0) => {}
            Ok(n) => eprintln!("covers: {n} were gone, read again from the music files"),
            Err(e) => eprintln!("covers: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use halo_tags::{write, Field, Value};

    fn place(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("halo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn library() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn
    }

    fn shown(conn: &Connection, id: i64) -> Option<String> {
        conn.query_row("SELECT album_art_path FROM tracks WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn covers_move_with_everything_that_names_them() {
        let dir = place("move-art");
        let (from, to) = (dir.join("cache/album-art"), dir.join("files/album-art"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("a.jpg"), "a").unwrap();
        let (old, new) = (from.join("a.jpg").display().to_string(), to.join("a.jpg").display().to_string());
        let mut conn = library();
        conn.execute("INSERT INTO tracks (id, file_path, album_art_path) VALUES (1, '/1.mp3', ?1), (2, '/2.mp3', '/elsewhere/b.jpg')", [&old]).unwrap();
        conn.execute(
            "INSERT INTO tag_edit_history (batch_id, track_id, file_path, changes, created_at) VALUES (1, 1, '/1.mp3', ?1, 0)",
            [format!(r#"[{{"field":"ArtPath","old":{{"Text":"{old}"}},"new":{{"Text":"{old}"}}}}]"#)],
        )
        .unwrap();
        // Twice: the second start finds nothing to do.
        for _ in 0..2 {
            move_art(&mut conn, &from, &to).unwrap();
            assert_eq!(std::fs::read(&new).unwrap(), b"a");
            assert!(!from.exists());
            assert_eq!((shown(&conn, 1).as_deref(), shown(&conn, 2).as_deref()), (Some(new.as_str()), Some("/elsewhere/b.jpg")));
            let changes: String = conn.query_row("SELECT changes FROM tag_edit_history", [], |r| r.get(0)).unwrap();
            assert_eq!(changes.matches(&new).count(), 2);
            assert!(!changes.contains(&old));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn lost_covers_come_back_from_the_files() {
        let dir = place("lost-art");
        let art = dir.join("album-art");
        let wav = |name: &str, cover: Option<&str>| {
            let p = dir.join(name);
            let mut b = b"RIFF\x24\x01\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x44\xac\0\0\x88\x58\x01\0\x02\0\x10\0data\0\x01\0\0".to_vec();
            b.resize(b.len() + 256, 0);
            std::fs::write(&p, b).unwrap();
            if let Some(text) = cover {
                let img = dir.join(format!("{text}.png"));
                std::fs::write(&img, format!("\u{89}PNG {text}")).unwrap();
                write(p.to_str().unwrap(), &[(Field::Cover, Value::Pictures(vec![(img.to_string_lossy().into_owned(), 3)]))]).unwrap();
            }
            p.to_string_lossy().into_owned()
        };
        let songs = [wav("1.wav", Some("one")), wav("2.wav", Some("one")), wav("3.wav", Some("two")), wav("4.wav", None), "/gone.wav".into()];
        let conn = library();
        for (i, p) in songs.iter().enumerate() {
            conn.execute("INSERT INTO tracks (id, file_path, album_art_path) VALUES (?1, ?2, '/lost/x.png')", params![i as i64 + 1, p]).unwrap();
        }
        let db = Mutex::new(conn);
        let mut told = 0;
        assert_eq!(restore(&db, &art, || told += 1).unwrap(), 3);
        assert_eq!(told, 1);
        let now: Vec<_> = (1..=5).map(|i| shown(&db.lock().unwrap(), i)).collect();
        assert_eq!(now[0], now[1]);
        assert_ne!(now[0], now[2]);
        for p in now[..3].iter().flatten() {
            assert!(Path::new(p).starts_with(&art) && Path::new(p).exists());
        }
        // No picture in the file: none to show. A file that isn't there: left for the next time.
        assert_eq!((now[3].as_deref(), now[4].as_deref()), (None, Some("/lost/x.png")));

        // The folder emptied: one read brings a shared cover back for both songs.
        std::fs::remove_dir_all(&art).unwrap();
        assert_eq!(restore(&db, &art, || {}).unwrap(), 2);
        assert_eq!((1..=3).map(|i| shown(&db.lock().unwrap(), i)).collect::<Vec<_>>(), now[..3]);
        assert_eq!(restore(&db, &art, || panic!("nothing was lost")).unwrap(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
