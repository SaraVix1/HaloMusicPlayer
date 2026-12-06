//! Folder watcher — when the "watch folders for changes" preference is on,
//! filesystem changes inside managed folders trigger a debounced library
//! rescan so the library stays in sync without a manual rescan.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rusqlite::Connection;
use crate::backend::{Backend, BackendEvent};

use crate::scanner;

const KEY_WATCH: &str = "library.watch_folders";
/// Quiet period after the last change before a rescan fires.
const DEBOUNCE: Duration = Duration::from_secs(2);

/// Managed state: holds the channel the notify callback writes to and the live
/// watcher handle (dropping it stops watching).
pub struct FolderWatcher {
    tx: Sender<()>,
    watcher: Mutex<Option<RecommendedWatcher>>,
}

/// Files Halo itself just rewrote (cover optimiser), with when: their change
/// events don't trigger a rescan for a few seconds.
static OWN_WRITES: std::sync::Mutex<Vec<(std::path::PathBuf, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
const OWN_WRITE_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// Call just before Halo rewrites `path`, so the watcher ignores it.
pub fn ignore_own_write(path: &std::path::Path) {
    if let Ok(mut v) = OWN_WRITES.lock() {
        v.retain(|(_, at)| at.elapsed() < OWN_WRITE_GRACE);
        v.push((path.to_path_buf(), std::time::Instant::now()));
    }
}

fn is_own_write(paths: &[std::path::PathBuf]) -> bool {
    let Ok(v) = OWN_WRITES.lock() else { return false };
    !paths.is_empty()
        && paths.iter().all(|p| v.iter().any(|(q, at)| at.elapsed() < OWN_WRITE_GRACE && (p == q || p.parent() == q.parent() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))))
}

pub fn is_enabled(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT value FROM app_state WHERE key = ?1",
        [KEY_WATCH],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .map(|s| s == "true")
    .unwrap_or(false)
}

fn managed_folders(conn: &Connection) -> Vec<PathBuf> {
    conn.prepare("SELECT path FROM folders")
        .and_then(|mut stmt| {
            stmt.query_map([], |row| row.get::<_, String>(0))
                .map(|rows| rows.flatten().map(PathBuf::from).collect())
        })
        .unwrap_or_default()
}

/// Create the watcher state and spawn the long-lived debounce thread. Call
/// `reconfigure` afterward to start watching if the preference is enabled.
pub fn init(app: &Backend) -> FolderWatcher {
    let (tx, rx) = channel::<()>();
    let app_for_thread = app.clone();
    std::thread::Builder::new()
        .name("halo-folder-watch".into())
        .spawn(move || debounce_loop(app_for_thread, rx))
        .ok();
    FolderWatcher {
        tx,
        watcher: Mutex::new(None),
    }
}

/// Coalesces bursts of filesystem events into a single rescan once changes go
/// quiet for `DEBOUNCE`.
fn debounce_loop(app: Backend, rx: Receiver<()>) {
    loop {
        // Block until the first change of a burst.
        if rx.recv().is_err() {
            return;
        }
        // Drain until the filesystem has been quiet for DEBOUNCE.
        loop {
            match rx.recv_timeout(DEBOUNCE) {
                Ok(()) => continue,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }

        let options = {
            let state = app.state::<Mutex<Connection>>();
            let Ok(conn) = state.lock() else { continue };
            match scanner::read_scan_options(&conn) {
                Ok((delimiters, extensions)) => Some(scanner::ScanOptions {
                    override_metadata: false,
                    delimiters,
                    extensions,
                }),
                Err(_) => None,
            }
        };
        if let Some(options) = options {
            if scanner::run_scan(app.clone(), options).is_ok() {
                app.emit(BackendEvent::LibraryChanged);
            }
        }
    }
}

/// Start, restart, or stop watching based on the current preference and the
/// current set of managed folders. Safe to call repeatedly (on startup, when
/// the toggle changes, and when folders are added/removed).
pub fn reconfigure(app: &Backend) {
    let Some(watcher_state) = app.try_state::<FolderWatcher>() else { return };
    let db = app.state::<Mutex<Connection>>();

    let (enabled, folders) = {
        let Ok(conn) = db.lock() else { return };
        (is_enabled(&conn), managed_folders(&conn))
    };

    let Ok(mut guard) = watcher_state.watcher.lock() else { return };

    if !enabled {
        *guard = None; // drop the watcher → stop watching
        return;
    }

    let tx = watcher_state.tx.clone();
    let mut watcher = match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res {
            if matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(_)
            ) && !is_own_write(&event.paths)
            {
                let _ = tx.send(());
            }
        }
    }) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("folder watcher create failed: {e}");
            return;
        }
    };

    for folder in &folders {
        if let Err(e) = watcher.watch(folder, RecursiveMode::Recursive) {
            eprintln!("watch {folder:?} failed: {e}");
        }
    }
    *guard = Some(watcher);
}

/// IPC: toggle the watch-folders preference and apply it immediately.
pub fn set_watch_folders(app: Backend, enabled: bool) -> Result<(), String> {
    {
        let db = app.state::<Mutex<Connection>>();
        let conn = db.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO app_state (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [KEY_WATCH, if enabled { "true" } else { "false" }],
        )
        .map_err(|e| e.to_string())?;
    }
    reconfigure(&app);
    Ok(())
}
