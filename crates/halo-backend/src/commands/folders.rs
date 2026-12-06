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
        .prepare("SELECT id, path, added_at FROM folders ORDER BY added_at ASC")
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
