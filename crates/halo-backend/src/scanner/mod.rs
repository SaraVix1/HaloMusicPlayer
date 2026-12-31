pub mod art;
pub mod metadata;
pub mod reconcile;
pub mod suggestions;
pub mod temporary;
pub mod walker;
pub mod waveform;

use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use crate::backend::{Backend, BackendEvent};

#[derive(Debug, Clone, Serialize)]
pub struct ScanProgress {
    pub current: usize,
    pub total: usize,
    pub current_file: String,
    pub inserted: usize,
    pub updated: usize,
    pub skipped: usize,
    pub failed: usize,
    pub done: bool,
    /// Songs hidden because their file is gone (final event only).
    pub missing: usize,
    /// Missing songs whose file is back (final event only).
    pub restored: usize,
    /// Folders a rescan left alone, with why (final event only).
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanSummary {
    pub total: usize,
    pub inserted: usize,
    pub updated: usize,
    pub skipped: usize,
    pub failed: usize,
    pub missing: usize,
    pub restored: usize,
    pub notes: Vec<String>,
}

#[derive(Default)]
struct Counts {
    inserted: usize,
    updated: usize,
    skipped: usize,
    failed: usize,
}

pub struct ScanOptions {
    pub override_metadata: bool,
    pub delimiters: String,
    pub extensions: Vec<String>,
}

pub fn read_scan_options(conn: &Connection) -> rusqlite::Result<(String, Vec<String>)> {
    let delimiters: String = conn
        .query_row(
            "SELECT value FROM app_state WHERE key = 'scan.delimiters'",
            [],
            |row| row.get::<_, String>(0),
        )
        .unwrap_or_else(|_| ",;|:&".to_string());
    let extensions: String = conn
        .query_row(
            "SELECT value FROM app_state WHERE key = 'scan.extensions'",
            [],
            |row| row.get::<_, String>(0),
        )
        .unwrap_or_else(|_| "mp3,flac,m4a,m4b,aac,ogg,wav,opus,wma,aiff,aif".to_string());
    let exts: Vec<String> = extensions
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    Ok((delimiters, exts))
}

pub fn run_scan(app: Backend, options: ScanOptions) -> Result<ScanSummary, String> {
    run_scan_folders(app, options, None)
}

/// `run_scan` limited to the folders in `only` (by id); `None` scans them all.
pub fn run_scan_folders(app: Backend, options: ScanOptions, only: Option<&[i64]>) -> Result<ScanSummary, String> {
    let _busy = crate::busy::Guard::new();
    let state = app.state::<Mutex<Connection>>();
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("album-art");
    std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

    let mut folders: Vec<(i64, PathBuf)> = {
        let conn = state.lock().map_err(|e| e.to_string())?;
        managed_folders(&conn)?
    };
    if let Some(ids) = only {
        folders.retain(|(id, _)| ids.contains(id));
    }

    let mut files: Vec<(i64, PathBuf)> = Vec::new();
    // Per folder: what the walk found (as stored paths) and whether it read everything.
    let mut walks: Vec<(i64, PathBuf, std::collections::HashSet<String>, bool)> = Vec::new();
    for (folder_id, folder_path) in &folders {
        let (found, clean) = walker::walk_checked(folder_path, &options.extensions);
        let set = found.iter().map(|p| p.to_string_lossy().to_string()).collect();
        walks.push((*folder_id, folder_path.clone(), set, clean));
        for path in found {
            files.push((*folder_id, path));
        }
    }

    // Renamed files keep their song (progress, playlists, ratings) instead of
    // being added as new ones while the old ones go missing.
    if let Ok(conn) = state.lock() {
        for (_, _, walked, _) in &walks {
            if let Err(e) = reconcile::follow_renames(&conn, walked) {
                eprintln!("scan: following renamed files failed: {e}");
            }
        }
    }

    let total = files.len();
    let mut counts = Counts::default();

    app.emit(BackendEvent::ScanProgress(ScanProgress {
            current: 0,
            total,
            current_file: String::new(),
            inserted: 0,
            updated: 0,
            skipped: 0,
            failed: 0,
            done: false,
            missing: 0,
            restored: 0,
            notes: vec![],
        }));

    for (idx, (folder_id, path)) in files.iter().enumerate() {
        let display = path.display().to_string();
        match process_file(&app, state, Some(*folder_id), path, &options, &cache_dir) {
            Ok(Outcome::Inserted) => counts.inserted += 1,
            Ok(Outcome::Updated) => counts.updated += 1,
            Ok(Outcome::Skipped) => counts.skipped += 1,
            Err(_) => counts.failed += 1,
        }

        app.emit(BackendEvent::ScanProgress(ScanProgress {
                current: idx + 1,
                total,
                current_file: display,
                inserted: counts.inserted,
                updated: counts.updated,
                skipped: counts.skipped,
                failed: counts.failed,
                done: false,
                missing: 0,
                restored: 0,
                notes: vec![],
            }));
    }

    // Songs whose file is gone are hidden (not deleted); returned files are restored.
    let (mut missing, mut restored, mut notes) = (0, 0, Vec::new());
    {
        let playing = app.state::<crate::audio::PlayerHandle>().snapshot().track_id;
        if let Ok(conn) = state.lock() {
            for (folder_id, root, walked, clean) in &walks {
                match reconcile::reconcile_folder(&conn, *folder_id, root, walked, *clean, playing) {
                    Ok(o) => {
                        missing += o.marked;
                        restored += o.restored;
                        notes.extend(o.note);
                    }
                    Err(e) => eprintln!("scan: reconcile failed for {}: {e}", root.display()),
                }
            }
            if let Err(e) = reconcile::purge_missing(&conn, reconcile::KEEP_DAYS) {
                eprintln!("scan: purging old missing songs failed: {e}");
            }
            if let Err(e) = temporary::purge_temp(&conn, playing) {
                eprintln!("scan: purging temporary songs failed: {e}");
            }
        }
    }

    let summary = ScanSummary {
        total,
        inserted: counts.inserted,
        updated: counts.updated,
        skipped: counts.skipped,
        failed: counts.failed,
        missing,
        restored,
        notes: notes.clone(),
    };

    app.emit(BackendEvent::ScanProgress(ScanProgress {
            current: total,
            total,
            current_file: String::new(),
            inserted: counts.inserted,
            updated: counts.updated,
            skipped: counts.skipped,
            failed: counts.failed,
            done: true,
            missing,
            restored,
            notes,
        }));

    reclassify_audiobooks(state);
    app.emit(BackendEvent::LibraryChanged);

    Ok(summary)
}

/// The managed library folders as `(id, path)`.
pub(crate) fn managed_folders(conn: &Connection) -> Result<Vec<(i64, PathBuf)>, String> {
    let mut stmt = conn
        .prepare("SELECT id, path FROM folders")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            let id: i64 = row.get(0)?;
            let path: String = row.get(1)?;
            Ok((id, PathBuf::from(path)))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

fn track_id_for_path(state: &Mutex<Connection>, path: &Path) -> Option<i64> {
    let conn = state.lock().ok()?;
    conn.query_row(
        "SELECT id FROM tracks WHERE file_path = ?1",
        [path.to_string_lossy().as_ref()],
        |row| row.get(0),
    )
    .ok()
}

/// How `import_paths` treats files that aren't in the library yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Played from outside: a hidden temporary row (see `temporary`).
    Temporary,
    /// "Add to library": a normal song (a temporary one is promoted).
    Library,
}

/// Resolve individual audio files to library track ids, importing any that
/// aren't in the library yet — used when files are opened from the OS file
/// manager. New files go through the same `process_file` pipeline as a scan
/// (tags, artist/genre junctions, album art, lyrics) and are attached to the
/// deepest managed folder that contains them, or to no folder. Returns ids in
/// input order; unreadable files are skipped.
pub fn import_paths(app: &Backend, paths: &[PathBuf], mode: ImportMode) -> Vec<i64> {
    let state = app.state::<Mutex<Connection>>();
    let Ok(cache_dir) = app.path().app_cache_dir().map(|d| d.join("album-art")) else {
        return Vec::new();
    };
    let _ = std::fs::create_dir_all(&cache_dir);
    let (options, folders) = {
        let Ok(conn) = state.lock() else { return Vec::new() };
        let (delimiters, extensions) =
            read_scan_options(&conn).unwrap_or_else(|_| (",;|:&".into(), Vec::new()));
        let options = ScanOptions { override_metadata: false, delimiters, extensions };
        (options, managed_folders(&conn).unwrap_or_default())
    };

    let mut ids = Vec::new();
    for path in paths {
        // The library may store the path as given or symlink-resolved,
        // depending on how its folder was added — accept either.
        let canonical = path.canonicalize().ok();
        let candidates: Vec<&Path> = std::iter::once(path.as_path())
            .chain(canonical.as_deref())
            .collect();
        if let Some(id) = candidates.iter().find_map(|p| track_id_for_path(state, p)) {
            if mode == ImportMode::Library {
                if let Ok(conn) = state.lock() {
                    let _ = temporary::promote(&conn, id);
                }
            }
            ids.push(id);
            continue;
        }
        let folder_id = folders
            .iter()
            .filter(|(_, root)| {
                let root_canonical = root.canonicalize().ok();
                candidates.iter().any(|p| {
                    p.starts_with(root) || root_canonical.as_ref().is_some_and(|r| p.starts_with(r))
                })
            })
            .max_by_key(|(_, root)| root.components().count())
            .map(|(id, _)| *id);
        match process_file(app, state, folder_id, path, &options, &cache_dir) {
            Ok(_) => {
                if let Some(id) = track_id_for_path(state, path) {
                    if mode == ImportMode::Temporary {
                        // Outside every library folder: played, not added.
                        if let Ok(conn) = state.lock() {
                            let _ = temporary::mark_temporary(&conn, id);
                        }
                    }
                    ids.push(id);
                }
            }
            Err(e) => eprintln!("open file: import failed for {}: {e}", path.display()),
        }
    }
    reclassify_audiobooks(state);
    ids
}

/// Delete temporary songs that are no longer queued, in a playlist or playing.
pub fn purge_temporary(app: &Backend) {
    let playing = app.state::<crate::audio::PlayerHandle>().snapshot().track_id;
    if let Ok(conn) = app.db().lock() {
        if let Err(e) = temporary::purge_temp(&conn, playing) {
            eprintln!("purging temporary songs failed: {e}");
        }
    }
}

/// New or re-tagged files may be audiobooks (genre, `.m4b`, audiobook folder).
pub(crate) fn reclassify_audiobooks(state: &Mutex<Connection>) {
    if let Ok(conn) = state.lock() {
        if let Err(e) = crate::commands::audiobooks::reclassify(&conn) {
            eprintln!("audiobooks: reclassify failed: {e}");
        }
    }
}

enum Outcome {
    Inserted,
    Updated,
    Skipped,
}

fn process_file(
    _app: &Backend,
    state: &Mutex<Connection>,
    folder_id: Option<i64>,
    path: &Path,
    options: &ScanOptions,
    cache_dir: &Path,
) -> Result<Outcome, String> {
    let path_str = path.to_string_lossy().to_string();

    let fs_meta = std::fs::metadata(path).ok();
    let modified_at_fs: Option<i64> = fs_meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    let file_size: Option<i64> = fs_meta.map(|m| m.len() as i64);

    let existing: Option<(i64, Option<i64>, bool)> = {
        let conn = state.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, CAST(strftime('%s', modified_at) AS INTEGER), kind IN ('missing', 'temp') FROM tracks WHERE file_path = ?1",
            [&path_str],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1).ok().flatten(), row.get::<_, bool>(2)?)),
        )
        .ok()
    };

    // A missing or temporary song found in a library folder is re-read and becomes a normal song.
    if let Some((_, existing_modified, false)) = existing {
        if !options.override_metadata {
            let unchanged = match (existing_modified, modified_at_fs) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            };
            if unchanged {
                return Ok(Outcome::Skipped);
            }
        }
    }

    let meta = metadata::extract(path).map_err(|e| e.to_string())?;

    let album_art_path = if let Some(picture) = &meta.album_art {
        art::cache_picture(picture, cache_dir).ok()
    } else {
        None
    };

    let mut conn = state.lock().map_err(|e| e.to_string())?;

    let outcome = {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let is_update = existing.is_some();
        upsert_track(&tx, &path_str, folder_id, &meta, album_art_path.as_deref(), file_size, modified_at_fs, is_update)?;
        let track_id: i64 = tx
            .query_row(
                "SELECT id FROM tracks WHERE file_path = ?1",
                [&path_str],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        link_multi_values(&tx, track_id, &meta, &options.delimiters)?;
        tx.commit().map_err(|e| e.to_string())?;
        if is_update { Outcome::Updated } else { Outcome::Inserted }
    };

    Ok(outcome)
}

#[allow(clippy::too_many_arguments)]
fn upsert_track(
    conn: &Connection,
    path: &str,
    folder_id: Option<i64>,
    meta: &metadata::TrackMetadata,
    album_art_path: Option<&str>,
    file_size: Option<i64>,
    modified_at: Option<i64>,
    is_update: bool,
) -> Result<(), String> {
    if is_update {
        conn.execute(
            "UPDATE tracks SET
                title = ?2, album_name = ?3, track_number = ?4, disc_number = ?5,
                duration_ms = ?6, year = ?7, bitrate = ?8, sample_rate = ?9,
                file_format = ?10, file_size = ?11, album_art_path = COALESCE(?12, album_art_path),
                folder_id = ?13, modified_at = datetime(?14, 'unixepoch'),
                scanned_at = CURRENT_TIMESTAMP,
                lyrics = COALESCE(?15, lyrics),
                narrator = ?16, series = ?17, series_part = ?18, description = ?19,
                kind = CASE WHEN kind IN ('missing', 'temp') THEN 'music' ELSE kind END,
                missing_since = NULL,
                cover_bytes = CASE WHEN ?20 = 0 AND COALESCE(?12, album_art_path) IS NOT NULL THEN NULL ELSE ?20 END,
                -- A cover that grew past the optimiser's limit is checked again
                -- (unless its original was restored: left alone).
                cover_state = CASE WHEN cover_state = 3 THEN 3
                                   WHEN ?20 > ?21 AND ?20 IS NOT cover_bytes THEN NULL
                                   ELSE cover_state END
            WHERE file_path = ?1",
            params![
                path,
                meta.title,
                meta.album_name,
                meta.track_number,
                meta.disc_number,
                meta.duration_ms,
                meta.year,
                meta.bitrate,
                meta.sample_rate,
                meta.file_format,
                file_size,
                album_art_path,
                folder_id,
                modified_at,
                meta.lyrics,
                meta.narrator,
                meta.series,
                meta.series_part,
                meta.description,
                meta.cover_bytes,
                crate::commands::cover_optimizer::LIMIT as i64,
            ],
        )
        .map_err(|e| e.to_string())?;
    } else {
        conn.execute(
            "INSERT INTO tracks (
                file_path, title, album_name, track_number, disc_number,
                duration_ms, year, bitrate, sample_rate, file_format,
                file_size, album_art_path, folder_id, modified_at, lyrics,
                narrator, series, series_part, description, added_at, cover_bytes
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, datetime(?14, 'unixepoch'), ?15,
                      ?16, ?17, ?18, ?19, CURRENT_TIMESTAMP, CASE WHEN ?20 = 0 AND ?12 IS NOT NULL THEN NULL ELSE ?20 END)",
            params![
                path,
                meta.title,
                meta.album_name,
                meta.track_number,
                meta.disc_number,
                meta.duration_ms,
                meta.year,
                meta.bitrate,
                meta.sample_rate,
                meta.file_format,
                file_size,
                album_art_path,
                folder_id,
                modified_at,
                meta.lyrics,
                meta.narrator,
                meta.series,
                meta.series_part,
                meta.description,
                meta.cover_bytes,
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn link_multi_values(
    conn: &Connection,
    track_id: i64,
    meta: &metadata::TrackMetadata,
    delimiters: &str,
) -> Result<(), String> {
    conn.execute("DELETE FROM track_artists WHERE track_id = ?1", [track_id])
        .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM track_album_artists WHERE track_id = ?1",
        [track_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM track_composers WHERE track_id = ?1",
        [track_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM track_genres WHERE track_id = ?1", [track_id])
        .map_err(|e| e.to_string())?;

    for name in split_multi(&meta.artists, delimiters) {
        let id = upsert_named(conn, "artists", &name)?;
        conn.execute(
            "INSERT OR IGNORE INTO track_artists (track_id, artist_id) VALUES (?1, ?2)",
            params![track_id, id],
        )
        .map_err(|e| e.to_string())?;
    }
    for name in split_multi(&meta.album_artists, delimiters) {
        let id = upsert_named(conn, "album_artists", &name)?;
        conn.execute(
            "INSERT OR IGNORE INTO track_album_artists (track_id, album_artist_id) VALUES (?1, ?2)",
            params![track_id, id],
        )
        .map_err(|e| e.to_string())?;
    }
    for name in split_multi(&meta.composers, delimiters) {
        let id = upsert_named(conn, "composers", &name)?;
        conn.execute(
            "INSERT OR IGNORE INTO track_composers (track_id, composer_id) VALUES (?1, ?2)",
            params![track_id, id],
        )
        .map_err(|e| e.to_string())?;
    }
    for name in split_multi(&meta.genres, delimiters) {
        let id = upsert_named(conn, "genres", &name)?;
        conn.execute(
            "INSERT OR IGNORE INTO track_genres (track_id, genre_id) VALUES (?1, ?2)",
            params![track_id, id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn upsert_named(conn: &Connection, table: &str, name: &str) -> Result<i64, String> {
    conn.execute(
        &format!("INSERT OR IGNORE INTO {} (name) VALUES (?1)", table),
        [name],
    )
    .map_err(|e| e.to_string())?;
    conn.query_row(
        &format!("SELECT id FROM {} WHERE name = ?1", table),
        [name],
        |row| row.get::<_, i64>(0),
    )
    .map_err(|e| e.to_string())
}

pub fn split_multi(values: &[String], delimiters: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let delim_chars: Vec<char> = delimiters.chars().collect();
    for raw in values {
        for part in raw.split(|c| delim_chars.contains(&c)) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let s = trimmed.to_string();
            if !out.iter().any(|existing| existing.eq_ignore_ascii_case(&s)) {
                out.push(s);
            }
        }
    }
    out
}

pub fn clear_database(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "DELETE FROM track_artists;
         DELETE FROM track_album_artists;
         DELETE FROM track_composers;
         DELETE FROM track_genres;
         DELETE FROM playlist_tracks;
         DELETE FROM queue;
         DELETE FROM music_queue;
         DELETE FROM tracks;
         DELETE FROM artists;
         DELETE FROM album_artists;
         DELETE FROM composers;
         DELETE FROM genres;
         DELETE FROM playlists;",
    )
    .map_err(|e| e.to_string())
}

pub fn clear_cache(cache_dir: &Path) -> Result<(), String> {
    if cache_dir.exists() {
        std::fs::remove_dir_all(cache_dir).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tracks.cover_bytes` from the scanner: the biggest picture's size; NULL
    /// when the file has none but the song shows a cover from elsewhere; a
    /// cover that grew past the limit is checked again unless restored.
    #[test]
    fn cover_size_marker() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        let bytes = |p: &str| -> Option<i64> {
            conn.query_row("SELECT cover_bytes FROM tracks WHERE file_path = ?1", [p], |r| r.get(0)).unwrap()
        };
        let state = |p: &str| -> Option<i64> {
            conn.query_row("SELECT cover_state FROM tracks WHERE file_path = ?1", [p], |r| r.get(0)).unwrap()
        };
        let meta = |n: i64| metadata::TrackMetadata { cover_bytes: Some(n), ..Default::default() };

        upsert_track(&conn, "/a", None, &meta(300_000), Some("/art/a.jpg"), None, None, false).unwrap();
        assert_eq!(bytes("/a"), Some(300_000));
        upsert_track(&conn, "/b", None, &meta(0), None, None, None, false).unwrap();
        assert_eq!(bytes("/b"), Some(0));
        upsert_track(&conn, "/c", None, &meta(0), Some("/art/c.jpg"), None, None, false).unwrap();
        assert_eq!(bytes("/c"), None);

        // Checked, then the file gets a 2 MB cover: checked again.
        conn.execute("UPDATE tracks SET cover_state = 1", []).unwrap();
        upsert_track(&conn, "/a", None, &meta(2_000_000), Some("/art/a2.jpg"), None, None, true).unwrap();
        assert_eq!((bytes("/a"), state("/a")), (Some(2_000_000), None));
        // Rescanned unchanged: stays checked.
        conn.execute("UPDATE tracks SET cover_state = 1", []).unwrap();
        upsert_track(&conn, "/a", None, &meta(2_000_000), Some("/art/a2.jpg"), None, None, true).unwrap();
        assert_eq!(state("/a"), Some(1));
        // Restored originals are left alone.
        conn.execute("UPDATE tracks SET cover_state = 3 WHERE file_path = '/b'", []).unwrap();
        upsert_track(&conn, "/b", None, &meta(3_000_000), Some("/art/b.jpg"), None, None, true).unwrap();
        assert_eq!(state("/b"), Some(3));
    }

    #[test]
    fn split_multi_dedupes_and_trims() {
        let input = vec!["Artist A; Artist B & Artist C".to_string()];
        let result = split_multi(&input, ",;|:&");
        assert_eq!(result, vec!["Artist A", "Artist B", "Artist C"]);
    }

    #[test]
    fn split_multi_case_insensitive_dedupe() {
        let input = vec!["pop; Pop".to_string()];
        let result = split_multi(&input, ",;|:&");
        assert_eq!(result, vec!["pop"]);
    }

    #[test]
    fn split_multi_respects_custom_delims() {
        let input = vec!["a/b/c".to_string()];
        let result = split_multi(&input, "/");
        assert_eq!(result, vec!["a", "b", "c"]);
    }
}
