use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use crate::backend::Backend;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub added_at: String,
}

pub fn get_folders(db: &Mutex<Connection>) -> Result<Vec<Folder>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT id, path, added_at FROM folders WHERE audiobooks_only = 0 ORDER BY added_at ASC")
        .map_err(|e| e.to_string())?;
    let folders = stmt
        .query_map([], |row| {
            Ok(Folder {
                id: row.get(0)?,
                path: row.get(1)?,
                added_at: row.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(folders)
}

pub fn add_folder(
    path: String,
    app: Backend,
    db: &Mutex<Connection>,
) -> Result<Folder, String> {
    let folder = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        conn.execute("INSERT OR IGNORE INTO folders (path) VALUES (?1)", [&path])
            .map_err(|e| e.to_string())?;
        // Added as a music folder: list it, even if it was an audiobook folder.
        conn.execute("UPDATE folders SET audiobooks_only = 0 WHERE path = ?1", [&path])
            .map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, path, added_at FROM folders WHERE path = ?1",
            [&path],
            |row| {
                Ok(Folder {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    added_at: row.get(2)?,
                })
            },
        )
        .map_err(|e| e.to_string())?
    };
    // Keep the folder watcher in sync if it's active.
    crate::watcher::reconfigure(&app);
    Ok(folder)
}

pub fn remove_folder(id: i64, app: Backend, db: &Mutex<Connection>) -> Result<(), String> {
    {
        let conn = db.lock().map_err(|e| e.to_string())?;
        // Its songs are hidden as missing (restored if the folder is added again).
        crate::scanner::reconcile::release_folder(&conn, id)?;
        conn.execute("DELETE FROM folders WHERE id = ?1", [id])
            .map_err(|e| e.to_string())?;
    }
    crate::watcher::reconfigure(&app);
    app.emit(crate::backend::BackendEvent::LibraryChanged);
    Ok(())
}

// ── "Add this folder to your library?" (scanner/suggestions.rs) ──────────────

pub use crate::scanner::suggestions::Suggestion;

/// The folder to nudge about on Home, if any (`at_launch`: the first look after starting).
pub fn get_folder_suggestion(at_launch: bool, db: &Mutex<Connection>) -> Result<Option<Suggestion>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    crate::scanner::suggestions::get(&conn, at_launch)
}

/// "Not now": ask again in a week.
pub fn snooze_folder_suggestion(folder: String, db: &Mutex<Connection>) -> Result<(), String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    crate::scanner::suggestions::snooze(&conn, &folder)
}

/// "Never for this folder".
pub fn mute_folder_suggestion(folder: String, db: &Mutex<Connection>) -> Result<(), String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    crate::scanner::suggestions::never(&conn, &folder)
}

/// "Add folder": add it to the library and scan it (its temporary songs
/// become normal songs in place). Blocking — run it off the UI thread.
pub fn add_suggested_folder(app: Backend, folder: String) -> Result<(), String> {
    add_folder(folder.clone(), app.clone(), app.db())?;
    crate::commands::scan::scan_library(app.clone(), false)?;
    {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        crate::scanner::suggestions::done(&conn, &folder)?;
    }
    Ok(())
}
