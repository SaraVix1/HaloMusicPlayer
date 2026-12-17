use crate::scanner;
use rusqlite::Connection;
use std::sync::Mutex;
use crate::backend::{Backend, BackendEvent};

/// Rescan the music folders (audiobook folders outside the library have their
/// own Rescan in Settings → Audiobooks). Blocking — run it off the UI thread.
pub fn scan_library(
    app: Backend,
    override_metadata: bool,
) -> Result<scanner::ScanSummary, String> {
    let (delimiters, extensions, music) = {
        let state = app.state::<Mutex<Connection>>();
        let conn = state.lock().map_err(|e| e.to_string())?;
        let (delimiters, extensions) = scanner::read_scan_options(&conn).map_err(|e| e.to_string())?;
        (delimiters, extensions, music_folder_ids(&conn)?)
    };

    let options = scanner::ScanOptions {
        override_metadata,
        delimiters,
        extensions,
    };

    scanner::run_scan_folders(app, options, Some(&music))
}

/// The library's own folders (not the hidden audiobook-only ones).
fn music_folder_ids(conn: &Connection) -> Result<Vec<i64>, String> {
    let mut st = conn.prepare("SELECT id FROM folders WHERE audiobooks_only = 0").map_err(|e| e.to_string())?;
    let rows = st.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

pub fn clear_cache(app: Backend) -> Result<(), String> {
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("album-art");
    scanner::clear_cache(&cache_dir)?;

    let state = app.state::<Mutex<Connection>>();
    let conn = state.lock().map_err(|e| e.to_string())?;
    conn.execute("UPDATE tracks SET album_art_path = NULL", [])
        .map_err(|e| e.to_string())?;
    drop(conn);
    app.emit(BackendEvent::LibraryChanged);
    Ok(())
}

pub fn clear_database(app: Backend) -> Result<(), String> {
    let state = app.state::<Mutex<Connection>>();
    let conn = state.lock().map_err(|e| e.to_string())?;
    scanner::clear_database(&conn)?;
    drop(conn);
    app.emit(BackendEvent::LibraryChanged);
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ScanSettings {
    pub delimiters: String,
    pub extensions: String,
}

pub fn get_scan_settings(db: &Mutex<Connection>) -> Result<ScanSettings, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let delimiters: String = conn
        .query_row(
            "SELECT value FROM app_state WHERE key = 'scan.delimiters'",
            [],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| ",;|:&".to_string());
    let extensions: String = conn
        .query_row(
            "SELECT value FROM app_state WHERE key = 'scan.extensions'",
            [],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| "mp3,flac,m4a,m4b,aac,ogg,wav,opus,wma,aiff,aif".to_string());
    Ok(ScanSettings {
        delimiters,
        extensions,
    })
}

pub fn set_scan_settings(
    settings: ScanSettings,
    db: &Mutex<Connection>,
) -> Result<(), String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO app_state (key, value) VALUES ('scan.delimiters', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [&settings.delimiters],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO app_state (key, value) VALUES ('scan.extensions', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [&settings.extensions],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// How many songs are hidden because their file is gone.
pub fn missing_count(db: &Mutex<Connection>) -> Result<i64, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    crate::scanner::reconcile::missing_count(&conn)
}

/// "Clean up now": delete the missing songs for good (except those in the
/// queue or a playlist). Returns how many were deleted.
pub fn clean_up_missing(app: Backend) -> Result<usize, String> {
    let n = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        crate::scanner::reconcile::purge_missing(&conn, 0)?
    };
    app.emit(BackendEvent::LibraryChanged);
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_rescan_leaves_out_audiobook_folders() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO folders (id, path, audiobooks_only) VALUES (1, '/m/Songs', 0), (2, '/m/Books', 1), (3, '/m/More', 0);",
        )
        .unwrap();
        assert_eq!(music_folder_ids(&conn).unwrap(), [1, 3]);
    }
}
