//! Audiobooks, part 1: which tracks are books, and where you stopped.
//!
//! A track is an audiobook when its genre is "Audiobook" / "Spoken Word" (and
//! a few spellings), the file is an `.m4b`, or it sits in a folder the user
//! marked as an audiobook folder. [`reclassify`] sets `tracks.kind` from that
//! after every scan and tag save; the music views only read `kind = 'music'`
//! (see `library::MUSIC`). With the master switch off every track is music.
//!
//! A *book* is the set of audiobook tracks with the same album name (or, for
//! a track without an album, the same title); a multi-file book plays its
//! files in disc / track order and each file is a chapter.

use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use crate::backend::{Backend, BackendEvent};
use crate::commands::library::{norm_path, track_row, Track, TRACK_COLUMNS};
use crate::scanner::{self, ScanSummary};

pub const ENABLED_PREF: &str = "audiobooks.enabled";
pub const FOLDERS_PREF: &str = "audiobooks.folders";
pub const SKIP_BACK_PREF: &str = "audiobooks.skip_back";
pub const SKIP_FORWARD_PREF: &str = "audiobooks.skip_forward";
pub const REWIND_PREF: &str = "audiobooks.rewind";
pub const DEFAULT_SPEED_PREF: &str = "audiobooks.default_speed";

/// Defaults: the usual audiobook skip lengths, and a few seconds of
/// re-listening when you resume.
pub const DEFAULT_SKIP_BACK_S: i64 = 5;
pub const DEFAULT_SKIP_FORWARD_S: i64 = 5;
pub const DEFAULT_REWIND_S: i64 = 3;
/// Speed a book starts at, until you pick one for it.
pub const DEFAULT_SPEED: f32 = 1.0;

/// Genre names (lower-case) that mark a book.
const GENRES: [&str; 5] = ["audiobook", "audiobooks", "audio book", "spoken word", "spokenword"];

/// A file this close to its end counts as finished (seconds of credits, a
/// closing jingle …).
const FINISHED_TAIL_MS: i64 = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Settings {
    /// Master switch. Off: no track is a book and the feature is hidden.
    pub enabled: bool,
    /// Library folders whose songs are all audiobooks.
    pub folders: Vec<String>,
    /// Seconds the back / forward buttons skip while a book plays.
    pub skip_back_s: i64,
    pub skip_forward_s: i64,
    /// Seconds to rewind when you resume a book.
    pub rewind_s: i64,
    /// Speed of a book you haven't set a speed for.
    pub default_speed: f32,
}

/// Pure rule: is this file a book?
pub fn is_audiobook(path: &str, genres: &[String], folders: &[String]) -> bool {
    if path.to_ascii_lowercase().ends_with(".m4b") {
        return true;
    }
    if genres.iter().any(|g| GENRES.contains(&g.trim().to_lowercase().as_str())) {
        return true;
    }
    let p = norm_path(path);
    folders.iter().any(|f| {
        let f = norm_path(f);
        if f.is_empty() {
            return false;
        }
        let prefix = format!("{f}/");
        if cfg!(windows) {
            p.to_lowercase().starts_with(&prefix.to_lowercase())
        } else {
            p.starts_with(&prefix)
        }
    })
}

pub fn read_settings(conn: &Connection) -> Settings {
    let get = |key: &str| -> Option<String> {
        conn.query_row("SELECT value FROM app_state WHERE key = ?1", [key], |r| r.get(0)).ok()
    };
    Settings {
        enabled: get(ENABLED_PREF).as_deref() != Some("false"),
        folders: get(FOLDERS_PREF)
            .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
            .unwrap_or_default(),
        skip_back_s: seconds(get(SKIP_BACK_PREF), DEFAULT_SKIP_BACK_S),
        skip_forward_s: seconds(get(SKIP_FORWARD_PREF), DEFAULT_SKIP_FORWARD_S),
        rewind_s: seconds(get(REWIND_PREF), DEFAULT_REWIND_S),
        default_speed: get(DEFAULT_SPEED_PREF)
            .and_then(|v| v.parse::<f32>().ok())
            .map(crate::audio::stretch::clamp_speed)
            .unwrap_or(DEFAULT_SPEED),
    }
}

/// A saved number of seconds (0–600), or `default`.
fn seconds(v: Option<String>, default: i64) -> i64 {
    v.and_then(|v| v.parse::<i64>().ok()).filter(|n| (0..=600).contains(n)).unwrap_or(default)
}

fn write_pref(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO app_state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Set `tracks.kind` for every track from the current settings; returns how
/// many tracks changed. Cheap (one pass over the library), so it runs after
/// each scan and tag save instead of being tracked per file.
pub fn reclassify(conn: &Connection) -> Result<usize, String> {
    let settings = read_settings(conn);
    let err = |e: rusqlite::Error| e.to_string();

    let mut genres: HashMap<i64, Vec<String>> = HashMap::new();
    if settings.enabled {
        let placeholders = GENRES.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT tg.track_id, g.name FROM track_genres tg JOIN genres g ON g.id = tg.genre_id
             WHERE lower(trim(g.name)) IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql).map_err(err)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(GENRES.iter()), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(err)?;
        for row in rows {
            let (id, name) = row.map_err(err)?;
            genres.entry(id).or_default().push(name);
        }
    }

    let mut stmt = conn.prepare("SELECT id, file_path, kind FROM tracks").map_err(err)?;
    let rows: Vec<(i64, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    drop(stmt);

    let no_genres: Vec<String> = Vec::new();
    let changes: Vec<(i64, &'static str)> = rows
        .iter()
        .filter_map(|(id, path, kind)| {
            // Missing songs (and, later, temporary ones) have a state of their own.
            if kind == "missing" || kind == "temp" {
                return None;
            }
            let book = settings.enabled && is_audiobook(path, genres.get(id).unwrap_or(&no_genres), &settings.folders);
            let want = if book { "audiobook" } else { "music" };
            (want != kind).then_some((*id, want))
        })
        .collect();

    if !changes.is_empty() {
        let tx = conn.unchecked_transaction().map_err(err)?;
        {
            let mut update = tx.prepare("UPDATE tracks SET kind = ?2 WHERE id = ?1").map_err(err)?;
            for (id, kind) in &changes {
                update.execute(params![id, kind]).map_err(err)?;
            }
        }
        tx.commit().map_err(err)?;
    }
    assign_books(conn)?;
    Ok(changes.len())
}

/// Between a folder and the album name in the key of a book that shares its folder.
const KEY_SEP: char = '\u{1f}';

/// The name shown for a book: its folder, or its album when the folder holds several.
pub fn book_title(key: &str) -> &str {
    match key.split_once(KEY_SEP) {
        Some((_, album)) => album,
        None => key.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(key),
    }
}

/// Set `tracks.book_key` of every audiobook file: one book per folder, except
/// that `.m4b` files with different album names in a folder are a book each.
/// A book whose key changes takes its speed and last file along.
fn assign_books(conn: &Connection) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    // (id, folder, album or title, is .m4b, current key)
    let mut stmt = conn
        .prepare(
            "SELECT id, file_path, COALESCE(NULLIF(album_name, ''), title, ''), book_key
             FROM tracks WHERE kind = 'audiobook'",
        )
        .map_err(err)?;
    let rows: Vec<(i64, String, String, bool, Option<String>)> = stmt
        .query_map([], |r| {
            let path = norm_path(&r.get::<_, String>(1)?);
            let folder = path.rsplit_once('/').map_or("", |p| p.0).to_string();
            Ok((r.get(0)?, folder, r.get(2)?, path.to_ascii_lowercase().ends_with(".m4b"), r.get(3)?))
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    drop(stmt);

    let mut m4b_albums: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (_, folder, album, m4b, _) in &rows {
        if *m4b {
            m4b_albums.entry(folder).or_default().insert(album);
        }
    }

    let tx = conn.unchecked_transaction().map_err(err)?;
    // (old key, new key); a file not keyed yet was grouped by album name.
    let mut moved: HashSet<(String, String)> = HashSet::new();
    for (id, folder, album, m4b, old) in &rows {
        let split = *m4b && m4b_albums.get(folder.as_str()).is_some_and(|a| a.len() > 1);
        let key = if split { format!("{folder}{KEY_SEP}{album}") } else { folder.clone() };
        if old.as_ref() != Some(&key) {
            tx.execute("UPDATE tracks SET book_key = ?2 WHERE id = ?1", params![id, key]).map_err(err)?;
            moved.insert((old.clone().unwrap_or_else(|| album.clone()), key));
        }
    }
    for (old, new) in &moved {
        // Two books merged into one folder: the more recently used settings win.
        tx.execute(
            "INSERT INTO audiobook_state (book_key, last_track_id, speed, updated_at)
             SELECT ?2, last_track_id, speed, updated_at FROM audiobook_state WHERE book_key = ?1
             ON CONFLICT(book_key) DO UPDATE SET last_track_id = excluded.last_track_id,
                 speed = excluded.speed, updated_at = excluded.updated_at
             WHERE excluded.updated_at > audiobook_state.updated_at",
            [old, new],
        )
        .map_err(err)?;
        tx.execute(
            "UPDATE audiobook_state SET last_track_id = NULL
             WHERE book_key = ?1 AND last_track_id NOT IN (SELECT id FROM tracks WHERE book_key = ?1)",
            [new],
        )
        .map_err(err)?;
    }
    for (old, _) in &moved {
        tx.execute(
            "DELETE FROM audiobook_state WHERE book_key = ?1 AND NOT EXISTS (SELECT 1 FROM tracks WHERE book_key = ?1)",
            [old],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)
}

// ── Settings commands ─────────────────────────────────────────────────────────

pub fn get_settings(db: &Mutex<Connection>) -> Result<Settings, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    Ok(read_settings(&conn))
}

/// Master switch. Reclassifies and tells the views to reload.
pub fn set_enabled(app: &Backend, enabled: bool) -> Result<Settings, String> {
    let settings = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        write_pref(&conn, ENABLED_PREF, &enabled.to_string())?;
        reclassify(&conn)?;
        read_settings(&conn)
    };
    app.emit(BackendEvent::LibraryChanged);
    Ok(settings)
}

/// The audiobook folders (replaces the list). Reclassifies and tells the views to reload.
pub fn set_folders(app: &Backend, folders: Vec<String>) -> Result<Settings, String> {
    let mut clean: Vec<String> = Vec::new();
    for f in folders {
        let f = norm_path(f.trim());
        if !f.is_empty() && !clean.contains(&f) {
            clean.push(f);
        }
    }
    let settings = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        write_pref(&conn, FOLDERS_PREF, &serde_json::to_string(&clean).map_err(|e| e.to_string())?)?;
        sync_folders(&conn, &clean)?;
        reclassify(&conn)?;
        read_settings(&conn)
    };
    crate::watcher::reconfigure(app);
    app.emit(BackendEvent::LibraryChanged);
    Ok(settings)
}

/// Is folder `path` the folder `root`, or inside it?
fn within(path: &str, root: &str) -> bool {
    let p = format!("{}/", norm_path(path.trim()));
    let root = format!("{}/", norm_path(root));
    if cfg!(windows) {
        p.to_lowercase().starts_with(&root.to_lowercase())
    } else {
        p.starts_with(&root)
    }
}

/// The scanned folders as `(id, path, audiobooks_only)`.
fn folder_rows(conn: &Connection) -> Result<Vec<(i64, String, bool)>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let mut stmt = conn.prepare("SELECT id, path, audiobooks_only FROM folders").map_err(err)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err)
}

/// Keep the scanned folders in step with the audiobook folders. One outside the
/// library gets its own row, which Settings → Library doesn't list. Such a row
/// goes away with its folder, and its songs are hidden as missing, so progress
/// returns if the folder is added again.
fn sync_folders(conn: &Connection, chosen: &[String]) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    let (gone, kept): (Vec<_>, Vec<_>) = folder_rows(conn)?
        .into_iter()
        .partition(|(_, path, only)| *only && !chosen.iter().any(|c| *c == norm_path(path)));
    for (id, path, _) in gone {
        match kept.iter().find(|(_, root, _)| within(&path, root)) {
            // Still scanned as part of another folder.
            Some((cover, _, _)) => {
                conn.execute("UPDATE tracks SET folder_id = ?2 WHERE folder_id = ?1", [id, *cover]).map_err(err)?;
            }
            None => {
                crate::scanner::reconcile::release_folder(conn, id)?;
            }
        }
        conn.execute("DELETE FROM folders WHERE id = ?1", [id]).map_err(err)?;
    }

    // Outer folders first, so one inside another needs no row of its own.
    let mut chosen: Vec<&String> = chosen.iter().collect();
    chosen.sort_by_key(|c| c.len());
    for c in chosen {
        if !folder_rows(conn)?.iter().any(|(_, root, _)| within(c, root)) {
            // Native separators, like a path from the folder picker.
            let path: std::path::PathBuf = std::path::Path::new(c).components().collect();
            conn.execute(
                "INSERT OR IGNORE INTO folders (path, audiobooks_only) VALUES (?1, 1)",
                [path.to_string_lossy().as_ref()],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

/// Scan the audiobook folders only. Blocking — run it off the UI thread.
pub fn rescan(app: Backend) -> Result<ScanSummary, String> {
    let (ids, options) = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        let chosen = read_settings(&conn).folders;
        sync_folders(&conn, &chosen)?;
        let ids: Vec<i64> = folder_rows(&conn)?
            .into_iter()
            .filter(|(_, root, _)| chosen.iter().any(|c| within(c, root) || within(root, c)))
            .map(|(id, _, _)| id)
            .collect();
        let (delimiters, extensions) = scanner::read_scan_options(&conn).map_err(|e| e.to_string())?;
        (ids, scanner::ScanOptions { override_metadata: false, delimiters, extensions })
    };
    crate::watcher::reconfigure(&app);
    scanner::run_scan_folders(app, options, Some(&ids))
}

/// Skip back / forward / rewind seconds (`key` is one of the `*_PREF` names above).
pub fn set_seconds(key: &str, value: i64, db: &Mutex<Connection>) -> Result<Settings, String> {
    if ![SKIP_BACK_PREF, SKIP_FORWARD_PREF, REWIND_PREF].contains(&key) {
        return Err(format!("unknown audiobook option {key}"));
    }
    let conn = db.lock().map_err(|e| e.to_string())?;
    write_pref(&conn, key, &value.clamp(0, 600).to_string())?;
    Ok(read_settings(&conn))
}

/// The speed a book starts at, from Settings.
pub fn set_default_speed(speed: f32, db: &Mutex<Connection>) -> Result<Settings, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    write_pref(&conn, DEFAULT_SPEED_PREF, &crate::audio::stretch::clamp_speed(speed).to_string())?;
    Ok(read_settings(&conn))
}

// ── Books ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Book {
    /// The book's folder (see `assign_books`).
    pub key: String,
    /// Its folder name, or the album of an `.m4b` that shares a folder.
    pub title: String,
    pub author: String,
    pub album_art_path: Option<String>,
    pub tracks: i64,
    pub duration_ms: i64,
    /// Time listened: finished files count in full.
    pub listened_ms: i64,
    pub finished_tracks: i64,
    /// When you last listened (SQLite timestamp), if ever.
    pub last_listened_at: Option<String>,
    /// The file to continue in (`None`: never started).
    pub resume_track_id: Option<i64>,
    /// Book tags (`scanner::book_tags`), each the value on most of its files.
    pub narrator: Option<String>,
    pub series: Option<String>,
    pub series_part: Option<String>,
    pub description: Option<String>,
}

/// SQL for the value of `column` on most of a book's files (empty ones left out).
fn most_common(column: &str) -> String {
    format!(
        "(SELECT t5.{column} FROM tracks t5
           WHERE t5.kind = 'audiobook' AND t5.book_key = {BOOK_KEY} AND TRIM(COALESCE(t5.{column}, '')) <> ''
           GROUP BY t5.{column} ORDER BY COUNT(*) DESC, t5.{column} LIMIT 1)"
    )
}

const BOOK_KEY: &str = "t.book_key";

/// Every book, most recently listened first, then by name.
/// The author from "count\u{1f}name" of the top album artist and artist: the
/// one on more files (the album artist on a tie).
fn most_common_author(album_artist: Option<String>, artist: Option<String>) -> String {
    let split = |v: Option<String>| {
        v.and_then(|v| v.split_once('\u{1f}').map(|(n, name)| (n.parse::<i64>().unwrap_or(0), name.to_string())))
    };
    match (split(album_artist), split(artist)) {
        (Some((na, a)), Some((nb, b))) => if nb > na { b } else { a },
        (Some((_, a)), None) => a,
        (None, Some((_, b))) => b,
        (None, None) => String::new(),
    }
}

pub fn get_books(db: &Mutex<Connection>) -> Result<Vec<Book>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let sql = format!(
        "SELECT {BOOK_KEY} AS book,
                COUNT(t.id),
                COALESCE(SUM(t.duration_ms), 0),
                COALESCE(SUM(CASE WHEN p.finished = 1 THEN t.duration_ms ELSE COALESCE(p.position_ms, 0) END), 0),
                COALESCE(SUM(p.finished), 0),
                MAX(p.updated_at),
                (SELECT t2.album_art_path FROM tracks t2
                 WHERE t2.kind = 'audiobook' AND t2.book_key = {BOOK_KEY}
                   AND t2.album_art_path IS NOT NULL LIMIT 1),
                -- The author: the album artist or artist on the most files.
                (SELECT COUNT(*) || char(31) || aa.name FROM tracks t3
                   JOIN track_album_artists taa ON taa.track_id = t3.id
                   JOIN album_artists aa ON aa.id = taa.album_artist_id
                   WHERE t3.kind = 'audiobook' AND t3.book_key = {BOOK_KEY}
                   GROUP BY aa.id ORDER BY COUNT(*) DESC, aa.name COLLATE NOCASE LIMIT 1),
                (SELECT COUNT(*) || char(31) || a.name FROM tracks t4
                   JOIN track_artists ta ON ta.track_id = t4.id
                   JOIN artists a ON a.id = ta.artist_id
                   WHERE t4.kind = 'audiobook' AND t4.book_key = {BOOK_KEY}
                   GROUP BY a.id ORDER BY COUNT(*) DESC, a.name COLLATE NOCASE LIMIT 1),
                (SELECT s.last_track_id FROM audiobook_state s WHERE s.book_key = {BOOK_KEY}),
                {narrator}, {series}, {series_part}, {description}
         FROM tracks t
         LEFT JOIN audiobook_progress p ON p.track_id = t.id
         WHERE t.kind = 'audiobook'
         GROUP BY book",
        narrator = most_common("narrator"),
        series = most_common("series"),
        series_part = most_common("series_part"),
        description = most_common("description"),
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            let album_artists: Option<String> = r.get(7)?;
            let artists: Option<String> = r.get(8)?;
            let key: String = r.get(0)?;
            Ok(Book {
                title: book_title(&key).to_string(),
                key,
                tracks: r.get(1)?,
                duration_ms: r.get(2)?,
                listened_ms: r.get(3)?,
                finished_tracks: r.get(4)?,
                last_listened_at: r.get(5)?,
                album_art_path: r.get(6)?,
                author: most_common_author(album_artists, artists),
                resume_track_id: r.get(9)?,
                narrator: r.get(10)?,
                series: r.get(11)?,
                series_part: r.get(12)?,
                description: r.get(13)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut books = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    // Started books first (newest first; `None` sorts last reversed), then by name.
    books.sort_by_cached_key(|b| (std::cmp::Reverse(b.last_listened_at.clone()), b.title.to_lowercase()));
    Ok(books)
}

/// A piece of a file name, for ordering: a number (by value) or letters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum NamePart {
    /// Digits without leading zeros, compared by length first (so 999 < 1000).
    Number(usize, String),
    Text(String),
}

/// How a file sorts in a book: by its name, ignoring case, spaces and
/// punctuation, with numbers compared by value ("Ep 999" before "Ep 1000",
/// "Ep 7" the same as "ep 007"). The extension is left out.
pub fn name_order(path: &str) -> Vec<NamePart> {
    let path = norm_path(path);
    let name = path.rsplit('/').next().unwrap_or(&path);
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let mut parts = Vec::new();
    let mut digits = String::new();
    let mut letters = String::new();
    let flush_digits = |digits: &mut String, parts: &mut Vec<NamePart>| {
        if !digits.is_empty() {
            let n = digits.trim_start_matches('0').to_string();
            parts.push(NamePart::Number(n.len(), n));
            digits.clear();
        }
    };
    for c in stem.chars() {
        if c.is_ascii_digit() {
            if !letters.is_empty() {
                parts.push(NamePart::Text(std::mem::take(&mut letters)));
            }
            digits.push(c);
        } else if c.is_alphanumeric() {
            flush_digits(&mut digits, &mut parts);
            letters.extend(c.to_lowercase());
        } else {
            // Spaces and punctuation are skipped, but they end a number ("2500 001").
            flush_digits(&mut digits, &mut parts);
        }
    }
    flush_digits(&mut digits, &mut parts);
    if !letters.is_empty() {
        parts.push(NamePart::Text(letters));
    }
    parts
}

/// The files of a book in play order: by file name (`name_order`), then disc /
/// track number and path for names that compare equal.
pub fn get_book_tracks(key: String, db: &Mutex<Connection>) -> Result<Vec<Track>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let sql = format!(
        "SELECT {TRACK_COLUMNS} FROM tracks t
         WHERE t.kind = 'audiobook' AND {BOOK_KEY} = ?1"
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt.query_map([key], track_row).map_err(|e| e.to_string())?;
    let mut tracks = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    tracks.sort_by_cached_key(|t| {
        (
            name_order(&t.file_path),
            t.disc_number.unwrap_or(0),
            t.track_number.unwrap_or(0),
            t.file_path.to_lowercase(),
        )
    });
    Ok(tracks)
}

/// Per-file progress of one book (files without progress are absent).
pub fn get_book_progress(key: String, db: &Mutex<Connection>) -> Result<HashMap<i64, Progress>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let sql = format!(
        "SELECT p.track_id, p.position_ms, p.finished FROM audiobook_progress p
         JOIN tracks t ON t.id = p.track_id
         WHERE t.kind = 'audiobook' AND {BOOK_KEY} = ?1"
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([key], |r| Ok((r.get(0)?, Progress { position_ms: r.get(1)?, finished: r.get::<_, i64>(2)? != 0 })))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<HashMap<_, _>, _>>().map_err(|e| e.to_string())
}

/// Where "Resume" on a book starts: `(file index, position in ms)`.
/// `from` picks the file explicitly (a click on a chapter); otherwise it is
/// the file you were last in, else the first unfinished one, else the first.
/// Finished files start over; others rewind `rewind_s` seconds.
pub fn resume_point(
    files: &[i64],
    progress: &HashMap<i64, Progress>,
    last_track: Option<i64>,
    from: Option<i64>,
    rewind_s: i64,
) -> (usize, i64) {
    let pick = from
        .and_then(|id| files.iter().position(|f| *f == id))
        .or_else(|| last_track.and_then(|id| files.iter().position(|f| *f == id)))
        .or_else(|| files.iter().position(|f| !progress.get(f).is_some_and(|p| p.finished)))
        .unwrap_or(0);
    let pos = match progress.get(&files[pick]) {
        Some(p) if !p.finished => (p.position_ms - rewind_s * 1000).max(0),
        _ => 0,
    };
    (pick, pos)
}

/// Play a book from where you left off (or from the file `from`), as the queue.
pub fn play_book(app: Backend, key: String, from: Option<i64>, at_ms: Option<i64>) -> Result<(), String> {
    let (ids, progress, last, rewind) = {
        let db = app.db();
        let tracks = get_book_tracks(key.clone(), db)?;
        if tracks.is_empty() {
            return Err(format!("no audiobook named {key}"));
        }
        let progress = get_book_progress(key.clone(), db)?;
        let conn = db.lock().map_err(|e| e.to_string())?;
        let last: Option<i64> = conn
            .query_row("SELECT last_track_id FROM audiobook_state WHERE book_key = ?1", [&key], |r| r.get(0))
            .unwrap_or(None);
        let rewind = read_settings(&conn).rewind_s;
        (tracks.iter().map(|t| t.id).collect::<Vec<_>>(), progress, last, rewind)
    };
    let (index, mut pos) = resume_point(&ids, &progress, last, from, rewind);
    if let Some(at) = at_ms {
        // An explicit place (a chapter or bookmark) wins over the saved position.
        pos = at.max(0);
    }
    crate::commands::player::set_shuffle(app.clone(), false)?;
    crate::commands::player::set_queue_and_play(app.clone(), ids, index as i64)?;
    if pos > 0 {
        crate::commands::player::seek_to(app, pos as u64)?;
    }
    Ok(())
}

// ── Progress ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Progress {
    pub position_ms: i64,
    pub finished: bool,
}

/// Is `position_ms` in the tail of a `duration_ms` file (so the file is done)?
pub fn is_finished(position_ms: i64, duration_ms: Option<i64>) -> bool {
    match duration_ms {
        // Very short files (a few seconds) only finish at their very end.
        Some(d) if d > 0 => position_ms >= d - FINISHED_TAIL_MS.min(d / 2),
        _ => false,
    }
}

/// Remember where you are in a book file and make it the file to continue in.
/// Meant to be called every few seconds while a book plays, and on pause.
pub fn save_progress(track_id: i64, position_ms: i64, db: &Mutex<Connection>) -> Result<Progress, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let duration: Option<i64> = conn
        .query_row("SELECT duration_ms FROM tracks WHERE id = ?1 AND kind = 'audiobook'", [track_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let position_ms = position_ms.max(0);
    let finished = is_finished(position_ms, duration);
    conn.execute(
        "INSERT INTO audiobook_progress (track_id, position_ms, finished, updated_at)
         VALUES (?1, ?2, ?3, CURRENT_TIMESTAMP)
         ON CONFLICT(track_id) DO UPDATE SET position_ms = excluded.position_ms,
             finished = excluded.finished, updated_at = CURRENT_TIMESTAMP",
        params![track_id, position_ms, finished],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        &format!(
            "INSERT INTO audiobook_state (book_key, last_track_id, updated_at)
             SELECT {BOOK_KEY}, t.id, CURRENT_TIMESTAMP FROM tracks t WHERE t.id = ?1
             ON CONFLICT(book_key) DO UPDATE SET last_track_id = excluded.last_track_id,
                 updated_at = CURRENT_TIMESTAMP"
        ),
        [track_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(Progress { position_ms, finished })
}

pub fn get_progress(track_id: i64, db: &Mutex<Connection>) -> Result<Option<Progress>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    match conn.query_row(
        "SELECT position_ms, finished FROM audiobook_progress WHERE track_id = ?1",
        [track_id],
        |r| Ok(Progress { position_ms: r.get(0)?, finished: r.get::<_, i64>(1)? != 0 }),
    ) {
        Ok(p) => Ok(Some(p)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Forget the progress of a whole book ("mark as unplayed").
pub fn reset_book(key: String, db: &Mutex<Connection>) -> Result<(), String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    conn.execute(
        &format!(
            "DELETE FROM audiobook_progress WHERE track_id IN
             (SELECT t.id FROM tracks t WHERE t.kind = 'audiobook' AND {BOOK_KEY} = ?1)"
        ),
        [&key],
    )
    .map_err(|e| e.to_string())?;
    conn.execute("UPDATE audiobook_state SET last_track_id = NULL WHERE book_key = ?1", [&key])
        .map_err(|e| e.to_string())?;
    Ok(())
}


// ── Speed ─────────────────────────────────────────────────────────────────────

/// The speed a file plays at: its book's saved speed (else the default speed
/// from Settings) for an audiobook, 1.0 for music.
pub fn speed_for_track(conn: &Connection, track_id: i64) -> f32 {
    let kind: Option<String> = conn.query_row("SELECT kind FROM tracks WHERE id = ?1", [track_id], |r| r.get(0)).ok();
    if kind.as_deref() != Some("audiobook") {
        return 1.0;
    }
    let saved: Option<f64> = conn
        .query_row(
            &format!(
                "SELECT s.speed FROM tracks t JOIN audiobook_state s ON s.book_key = {BOOK_KEY}
                 WHERE t.id = ?1 AND t.kind = 'audiobook'"
            ),
            [track_id],
            |r| r.get(0),
        )
        .ok();
    match saved {
        Some(v) => crate::audio::stretch::clamp_speed(v as f32),
        None => read_settings(conn).default_speed,
    }
}

/// Before loading `track_id`: set the player to that file's speed.
pub fn apply_speed(conn: &Connection, player: &crate::audio::PlayerHandle, track_id: i64) {
    player.set_speed(speed_for_track(conn, track_id));
}

/// Remember `speed` for a book; applied right away when the book is playing.
pub fn set_book_speed(app: &Backend, key: String, speed: f32) -> Result<f32, String> {
    let speed = crate::audio::stretch::clamp_speed(speed);
    let playing_this_book = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO audiobook_state (book_key, speed, updated_at) VALUES (?1, ?2, CURRENT_TIMESTAMP)
             ON CONFLICT(book_key) DO UPDATE SET speed = excluded.speed, updated_at = CURRENT_TIMESTAMP",
            params![key, speed as f64],
        )
        .map_err(|e| e.to_string())?;
        let playing = app.state::<crate::audio::PlayerHandle>().snapshot().track_id;
        match playing {
            Some(id) => conn
                .query_row(
                    &format!("SELECT 1 FROM tracks t WHERE t.id = ?1 AND t.kind = 'audiobook' AND {BOOK_KEY} = ?2"),
                    params![id, key],
                    |_| Ok(()),
                )
                .is_ok(),
            None => false,
        }
    };
    if playing_this_book {
        app.state::<crate::audio::PlayerHandle>().set_speed(speed);
        crate::commands::player::emit_state(app);
    }
    Ok(speed)
}

/// The saved speed of a book (the default speed when none was set).
pub fn get_book_speed(key: String, db: &Mutex<Connection>) -> Result<f32, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let saved: Option<f64> = conn.query_row("SELECT speed FROM audiobook_state WHERE book_key = ?1", [&key], |r| r.get(0)).ok();
    Ok(saved.map(|v| crate::audio::stretch::clamp_speed(v as f32)).unwrap_or_else(|| read_settings(&conn).default_speed))
}

// ── Saving progress while a book plays ────────────────────────────────────────

/// Seconds between saves while playing.
const SAVE_EVERY_S: u32 = 5;

#[derive(Default)]
struct Saver {
    track_id: Option<i64>,
    is_book: bool,
    last_pos_ms: u64,
    was_playing: bool,
    secs: u32,
}

static SAVER: Mutex<Saver> = Mutex::new(Saver { track_id: None, is_book: false, last_pos_ms: 0, was_playing: false, secs: 0 });

/// What to do on this tick; pure so it can be tested.
#[derive(Debug, PartialEq, Eq)]
enum SaveAction {
    Nothing,
    /// Save this file at this position.
    Save(i64, u64),
}

/// One ~1 s step of the saver: `now` is the player's track and position,
/// `playing` whether it is playing. Returns what to save (a track change saves
/// the file that was playing; a pause saves once; playing saves every few seconds).
fn step(s: &mut Saver, now_track: Option<i64>, now_is_book: bool, pos_ms: u64, playing: bool) -> SaveAction {
    let mut action = SaveAction::Nothing;
    if s.track_id != now_track {
        if let (true, Some(prev)) = (s.is_book, s.track_id) {
            action = SaveAction::Save(prev, s.last_pos_ms);
        }
        s.track_id = now_track;
        s.is_book = now_is_book;
        s.secs = 0;
        s.was_playing = false;
        s.last_pos_ms = pos_ms;
        if action != SaveAction::Nothing {
            // The new file's own progress is saved from the next tick on.
            return action;
        }
    }
    if let (true, Some(id)) = (s.is_book, s.track_id) {
        s.last_pos_ms = pos_ms;
        if playing {
            s.secs += 1;
            if s.secs >= SAVE_EVERY_S {
                s.secs = 0;
                action = SaveAction::Save(id, pos_ms);
            }
        } else if s.was_playing {
            s.secs = 0;
            action = SaveAction::Save(id, pos_ms);
        }
        s.was_playing = playing;
    }
    action
}

/// Called by the state ticker about once a second: keep the progress of the
/// playing book file up to date (every few seconds, on pause, when the file
/// changes or ends).
pub fn tick(app: &Backend) {
    use crate::audio::PlaybackStatus;
    let snap = app.state::<crate::audio::PlayerHandle>().snapshot();
    let db = app.db();
    let action = {
        let Ok(mut s) = SAVER.lock() else { return };
        let is_book = if s.track_id == snap.track_id {
            s.is_book
        } else {
            match (snap.track_id, db.lock()) {
                (Some(id), Ok(conn)) => conn
                    .query_row("SELECT kind = 'audiobook' FROM tracks WHERE id = ?1", [id], |r| r.get::<_, bool>(0))
                    .unwrap_or(false),
                _ => false,
            }
        };
        step(&mut s, snap.track_id, is_book, snap.position_ms, snap.status == PlaybackStatus::Playing)
    };
    if let SaveAction::Save(id, pos) = action {
        if let Err(e) = save_progress(id, pos as i64, db) {
            eprintln!("audiobooks: saving progress failed: {e}");
        }
    }
}

// ── Chapters ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Chapter {
    pub track_id: i64,
    /// Where it starts in its file.
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
}

/// Chapter marks of an MP4 / M4B file: the Nero `chpl` atom (`moov/udta/chpl`).
/// Returns `(start_ms, title)`, empty when the file has none. Only the box
/// headers are read, so even a very large file is quick.
pub fn read_mp4_chapters(path: &std::path::Path) -> Vec<(i64, String)> {
    use std::io::{Read, Seek, SeekFrom};
    fn find(f: &mut std::fs::File, mut pos: u64, end: u64, name: &[u8; 4]) -> Option<(u64, u64)> {
        while pos + 8 <= end {
            f.seek(SeekFrom::Start(pos)).ok()?;
            let mut h = [0u8; 8];
            f.read_exact(&mut h).ok()?;
            let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
            let mut header = 8;
            if size == 1 {
                let mut big = [0u8; 8];
                f.read_exact(&mut big).ok()?;
                size = u64::from_be_bytes(big);
                header = 16;
            } else if size == 0 {
                size = end - pos;
            }
            if size < header {
                return None;
            }
            if &h[4..8] == name {
                return Some((pos + header, pos + size));
            }
            pos += size;
        }
        None
    }
    let Ok(mut f) = std::fs::File::open(path) else { return vec![] };
    let Ok(len) = f.metadata().map(|m| m.len()) else { return vec![] };
    let Some((moov_s, moov_e)) = find(&mut f, 0, len, b"moov") else { return vec![] };
    let Some((udta_s, udta_e)) = find(&mut f, moov_s, moov_e, b"udta") else { return vec![] };
    let Some((chpl_s, chpl_e)) = find(&mut f, udta_s, udta_e, b"chpl") else { return vec![] };
    let mut data = vec![0u8; (chpl_e - chpl_s).min(4 << 20) as usize];
    if f.seek(SeekFrom::Start(chpl_s)).is_err() || f.read_exact(&mut data).is_err() {
        return vec![];
    }
    parse_chpl(&data)
}

/// The payload of a `chpl` box: version, flags, 4 reserved bytes, count, then
/// per chapter a start time (100 ns units) and a length-prefixed title.
pub fn parse_chpl(d: &[u8]) -> Vec<(i64, String)> {
    if d.len() < 9 {
        return vec![];
    }
    let count = d[8] as usize;
    let mut pos = 9;
    let mut out = Vec::new();
    for _ in 0..count {
        if pos + 9 > d.len() {
            break;
        }
        let start = u64::from_be_bytes(d[pos..pos + 8].try_into().unwrap());
        let n = d[pos + 8] as usize;
        pos += 9;
        if pos + n > d.len() {
            break;
        }
        out.push(((start / 10_000) as i64, String::from_utf8_lossy(&d[pos..pos + n]).trim().to_string()));
        pos += n;
    }
    out.sort_by_key(|c| c.0);
    out
}

/// All chapters of a book in play order: the chapter marks inside each file
/// (an `.m4b` with chapters) or, for a file without marks, the file itself.
pub fn get_book_chapters(key: String, db: &Mutex<Connection>) -> Result<Vec<Chapter>, String> {
    let tracks = get_book_tracks(key, db)?;
    let mut out = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        let dur = t.duration_ms.unwrap_or(0);
        let marks = read_mp4_chapters(std::path::Path::new(&t.file_path));
        if marks.len() >= 2 {
            for (n, (start, title)) in marks.iter().enumerate() {
                let end = marks.get(n + 1).map(|m| m.0).unwrap_or(dur);
                out.push(Chapter {
                    track_id: t.id,
                    start_ms: *start,
                    end_ms: end.max(*start),
                    title: if title.is_empty() { format!("Chapter {}", out.len() + 1) } else { title.clone() },
                });
            }
        } else {
            out.push(Chapter {
                track_id: t.id,
                start_ms: 0,
                end_ms: dur,
                title: t.title.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Chapter {}", i + 1)),
            });
        }
    }
    Ok(out)
}

/// Index of the chapter that holds `position_ms` of file `track_id`.
pub fn chapter_at(chapters: &[Chapter], track_id: i64, position_ms: i64) -> Option<usize> {
    chapters
        .iter()
        .rposition(|c| c.track_id == track_id && c.start_ms <= position_ms)
        .or_else(|| chapters.iter().position(|c| c.track_id == track_id))
}

// ── Bookmarks ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Bookmark {
    pub id: i64,
    pub track_id: i64,
    pub position_ms: i64,
    pub label: String,
    pub created_at: String,
}

pub fn add_bookmark(track_id: i64, position_ms: i64, label: String, db: &Mutex<Connection>) -> Result<Bookmark, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    conn.query_row("SELECT 1 FROM tracks WHERE id = ?1 AND kind = 'audiobook'", [track_id], |_| Ok(()))
        .map_err(|_| "bookmarks are for audiobooks".to_string())?;
    let position_ms = position_ms.max(0);
    conn.execute(
        "INSERT INTO audiobook_bookmarks (track_id, position_ms, label) VALUES (?1, ?2, ?3)",
        params![track_id, position_ms, label.trim()],
    )
    .map_err(|e| e.to_string())?;
    let id = conn.last_insert_rowid();
    conn.query_row(
        "SELECT id, track_id, position_ms, label, COALESCE(created_at, '') FROM audiobook_bookmarks WHERE id = ?1",
        [id],
        |r| Ok(Bookmark { id: r.get(0)?, track_id: r.get(1)?, position_ms: r.get(2)?, label: r.get(3)?, created_at: r.get(4)? }),
    )
    .map_err(|e| e.to_string())
}

/// A book's bookmarks in book order (file order, then position).
pub fn get_bookmarks(key: String, db: &Mutex<Connection>) -> Result<Vec<Bookmark>, String> {
    let order: HashMap<i64, usize> =
        get_book_tracks(key.clone(), db)?.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let conn = db.lock().map_err(|e| e.to_string())?;
    let sql = format!(
        "SELECT b.id, b.track_id, b.position_ms, b.label, COALESCE(b.created_at, '')
         FROM audiobook_bookmarks b JOIN tracks t ON t.id = b.track_id
         WHERE t.kind = 'audiobook' AND {BOOK_KEY} = ?1"
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([key], |r| Ok(Bookmark { id: r.get(0)?, track_id: r.get(1)?, position_ms: r.get(2)?, label: r.get(3)?, created_at: r.get(4)? }))
        .map_err(|e| e.to_string())?;
    let mut marks = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    marks.sort_by_key(|b| (order.get(&b.track_id).copied().unwrap_or(usize::MAX), b.position_ms));
    Ok(marks)
}

pub fn delete_bookmark(id: i64, db: &Mutex<Connection>) -> Result<(), String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM audiobook_bookmarks WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn m4b_genre_and_folder_make_a_book() {
        assert!(is_audiobook("/books/Dune.m4b", &[], &[]));
        assert!(is_audiobook("/BOOKS/DUNE.M4B", &[], &[]));
        assert!(is_audiobook("/m/a.mp3", &s(&["Audiobook"]), &[]));
        assert!(is_audiobook("/m/a.mp3", &s(&[" Spoken Word "]), &[]));
        assert!(is_audiobook("/m/a.mp3", &s(&["Rock", "audio book"]), &[]));
        assert!(!is_audiobook("/m/a.mp3", &s(&["Rock", "Spoken Wordsmith"]), &[]));
        assert!(!is_audiobook("/m/a.m4a", &[], &[]));
    }

    #[test]
    fn folders_match_whole_path_components() {
        let f = s(&["/media/Books"]);
        assert!(is_audiobook("/media/Books/Dune/01.mp3", &[], &f));
        assert!(is_audiobook("/media/Books/01.mp3", &[], &s(&["/media/Books/"])));
        assert!(!is_audiobook("/media/BooksAndMore/01.mp3", &[], &f));
        assert!(!is_audiobook("/media/Music/01.mp3", &[], &f));
        assert!(!is_audiobook("/media/Books/01.mp3", &[], &s(&[""])));
        // Windows-style separators compare the same.
        assert!(is_audiobook("C:\\Books\\Dune\\01.mp3", &[], &s(&["C:/Books"])));
    }

    fn scanned(conn: &Connection) -> Vec<(String, bool)> {
        let mut rows: Vec<(String, bool)> = folder_rows(conn).unwrap().into_iter().map(|(_, p, o)| (p, o)).collect();
        rows.sort();
        rows
    }

    #[test]
    fn audiobook_folders_are_scanned_apart_from_the_library() {
        let conn = db();
        conn.execute("INSERT INTO folders (path) VALUES ('/m/Songs')", []).unwrap();
        let chosen = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();

        // Inside the library: nothing to add. Outside: a row of its own, once.
        sync_folders(&conn, &chosen(&["/m/Songs/Books", "/m/Audio/A", "/m/Audio"])).unwrap();
        assert_eq!(scanned(&conn), vec![("/m/Audio".into(), true), ("/m/Songs".into(), false)]);

        // A song in it is hidden when the folder is no longer an audiobook folder.
        let id: i64 = conn.query_row("SELECT id FROM folders WHERE path = '/m/Audio'", [], |r| r.get(0)).unwrap();
        add(&conn, 1, "/m/Audio/1.mp3", "A", None, 1000);
        conn.execute("UPDATE tracks SET folder_id = ?1", [id]).unwrap();
        sync_folders(&conn, &[]).unwrap();
        assert_eq!(scanned(&conn), vec![("/m/Songs".into(), false)]);
        assert_eq!(kinds(&conn), vec![(1, "missing".to_string())]);
    }

    #[test]
    fn migration_moves_a_shared_folder_to_audiobooks() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE folders (id INTEGER PRIMARY KEY, path TEXT UNIQUE);
             CREATE TABLE app_state (key TEXT PRIMARY KEY, value TEXT);
             INSERT INTO folders (path) VALUES ('/m/Songs'), ('/m/Books');
             INSERT INTO app_state VALUES ('audiobooks.folders', '[\"/m/Books\"]');",
        )
        .unwrap();
        conn.execute_batch(include_str!("../../migrations/020_audiobook_folders.sql")).unwrap();
        let only: Vec<String> = conn
            .prepare("SELECT path FROM folders WHERE audiobooks_only = 1")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(only, vec!["/m/Books".to_string()]);
    }

    #[test]
    fn finished_means_the_tail_of_the_file() {
        assert!(!is_finished(0, Some(600_000)));
        assert!(!is_finished(580_000, Some(600_000)));
        assert!(is_finished(590_000, Some(600_000)));
        assert!(is_finished(600_000, Some(600_000)));
        assert!(!is_finished(1_000, Some(4_000)));
        assert!(is_finished(2_000, Some(4_000)));
        assert!(!is_finished(5_000, None));
        assert!(!is_finished(5_000, Some(0)));
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn
    }

    fn add(conn: &Connection, id: i64, path: &str, album: &str, genre: Option<&str>, dur: i64) {
        conn.execute(
            "INSERT INTO tracks (id, file_path, title, album_name, duration_ms, track_number) VALUES (?1, ?2, ?3, ?4, ?5, ?1)",
            params![id, path, format!("T{id}"), album, dur],
        )
        .unwrap();
        if let Some(g) = genre {
            conn.execute("INSERT OR IGNORE INTO genres (name) VALUES (?1)", [g]).unwrap();
            conn.execute(
                "INSERT INTO track_genres (track_id, genre_id) SELECT ?1, id FROM genres WHERE name = ?2",
                params![id, g],
            )
            .unwrap();
        }
    }

    fn kinds(conn: &Connection) -> Vec<(i64, String)> {
        let mut st = conn.prepare("SELECT id, kind FROM tracks ORDER BY id").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect()
    }

    #[test]
    fn reclassify_follows_genre_folders_and_the_master_switch() {
        let conn = db();
        add(&conn, 1, "/m/Rock/a.mp3", "Album", Some("Rock"), 200_000);
        add(&conn, 2, "/m/Books/Dune/01.mp3", "Dune", Some("Audiobook"), 600_000);
        add(&conn, 3, "/m/Books/Dune/02.mp3", "Dune", Some("Audiobook"), 600_000);
        add(&conn, 4, "/m/Talks/x.mp3", "Talk", None, 300_000);
        add(&conn, 5, "/m/Other/Hobbit.m4b", "Hobbit", None, 900_000);

        assert_eq!(reclassify(&conn).unwrap(), 3);
        let k = kinds(&conn);
        assert_eq!(k[0].1, "music");
        assert_eq!(k[1].1, "audiobook");
        assert_eq!(k[2].1, "audiobook");
        assert_eq!(k[3].1, "music");
        assert_eq!(k[4].1, "audiobook");
        assert_eq!(reclassify(&conn).unwrap(), 0, "second pass changes nothing");

        // A chosen folder turns its songs into books; removing it turns them back.
        write_pref(&conn, FOLDERS_PREF, r#"["/m/Talks"]"#).unwrap();
        assert_eq!(reclassify(&conn).unwrap(), 1);
        assert_eq!(kinds(&conn)[3].1, "audiobook");
        write_pref(&conn, FOLDERS_PREF, "[]").unwrap();
        assert_eq!(reclassify(&conn).unwrap(), 1);
        assert_eq!(kinds(&conn)[3].1, "music");

        // Master switch off: everything is music again.
        write_pref(&conn, ENABLED_PREF, "false").unwrap();
        assert_eq!(reclassify(&conn).unwrap(), 3);
        assert!(kinds(&conn).iter().all(|(_, k)| k == "music"));
        write_pref(&conn, ENABLED_PREF, "true").unwrap();
        assert_eq!(reclassify(&conn).unwrap(), 3);
    }

    #[test]
    fn music_views_do_not_see_books() {
        use crate::commands::library;
        let conn = db();
        add(&conn, 1, "/m/Rock/a.mp3", "Album", Some("Rock"), 200_000);
        add(&conn, 2, "/m/Books/Dune/01.mp3", "Dune", Some("Audiobook"), 600_000);
        reclassify(&conn).unwrap();
        let db = Mutex::new(conn);

        let q = || library::TracksQuery::default();
        let tracks = library::get_tracks(q(), &db).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, 1);
        assert_eq!(library::track_count(&db).unwrap(), 1);
        let albums = library::get_albums(&db).unwrap();
        assert_eq!(albums.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Album"]);
        let genres = library::get_genres(&db).unwrap();
        assert_eq!(genres.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Rock"]);
        assert_eq!(library::get_home_shelves(10, &db).unwrap().library_tracks, 1);
        // Searching for the book finds nothing.
        let hits = crate::commands::search::search_library("Dune".into(), &db).unwrap();
        assert!(hits.tracks.is_empty() && hits.albums.is_empty());

        // … and the book view sees only the book.
        let books = get_books(&db).unwrap();
        assert_eq!(books.len(), 1);
        assert_eq!((books[0].key.as_str(), books[0].title.as_str()), ("/m/Books/Dune", "Dune"));
        assert_eq!(get_book_tracks("/m/Books/Dune".into(), &db).unwrap().len(), 1);
        assert!(get_book_tracks("Album".into(), &db).unwrap().is_empty());
    }

    #[test]
    fn resume_point_rules() {
        let files = [10, 11, 12];
        let mut pr: HashMap<i64, Progress> = HashMap::new();
        // Never started: first file, from the top.
        assert_eq!(resume_point(&files, &pr, None, None, 3), (0, 0));
        // 1 finished, 2 half-way: continue in 2 (the first unfinished), rewound 3 s.
        pr.insert(10, Progress { position_ms: 590_000, finished: true });
        pr.insert(11, Progress { position_ms: 100_000, finished: false });
        assert_eq!(resume_point(&files, &pr, None, None, 3), (1, 97_000));
        // The file you were last in wins.
        assert_eq!(resume_point(&files, &pr, Some(12), None, 3), (2, 0));
        // A click on a chapter wins over everything; a finished one starts over.
        assert_eq!(resume_point(&files, &pr, Some(12), Some(10), 3), (0, 0));
        assert_eq!(resume_point(&files, &pr, Some(12), Some(11), 0), (1, 100_000));
        // Rewind never goes below zero; an unknown file id falls back.
        pr.insert(12, Progress { position_ms: 1_000, finished: false });
        assert_eq!(resume_point(&files, &pr, Some(12), Some(999), 3), (2, 0));
        // Everything finished: start the first file over.
        pr.insert(11, Progress { position_ms: 399_000, finished: true });
        pr.insert(12, Progress { position_ms: 399_000, finished: true });
        assert_eq!(resume_point(&files, &pr, None, None, 3), (0, 0));
    }

    #[test]
    fn settings_defaults_and_limits() {
        let conn = db();
        let st = read_settings(&conn);
        assert_eq!((st.enabled, st.skip_back_s, st.skip_forward_s, st.rewind_s), (true, 5, 5, 3));
        let db = Mutex::new(conn);
        assert_eq!(set_seconds(SKIP_BACK_PREF, 10, &db).unwrap().skip_back_s, 10);
        assert_eq!(set_seconds(SKIP_FORWARD_PREF, 9999, &db).unwrap().skip_forward_s, 600);
        assert!(set_seconds("audiobooks.enabled", 1, &db).is_err());
        write_pref(&db.lock().unwrap(), REWIND_PREF, "abc").unwrap();
        assert_eq!(get_settings(&db).unwrap().rewind_s, 3, "junk falls back to the default");
    }

    #[test]
    fn saver_saves_every_few_seconds_on_pause_and_on_track_change() {
        let mut s = Saver::default();
        // A book file starts playing at 10 s.
        assert_eq!(step(&mut s, Some(1), true, 10_000, true), SaveAction::Nothing);
        for i in 1..SAVE_EVERY_S - 1 {
            assert_eq!(step(&mut s, Some(1), true, 10_000 + i as u64 * 1000, true), SaveAction::Nothing);
        }
        // The fifth second saves.
        assert_eq!(step(&mut s, Some(1), true, 14_000, true), SaveAction::Save(1, 14_000));
        // Pause saves once, then nothing while paused.
        assert_eq!(step(&mut s, Some(1), true, 15_000, true), SaveAction::Nothing);
        assert_eq!(step(&mut s, Some(1), true, 16_000, false), SaveAction::Save(1, 16_000));
        assert_eq!(step(&mut s, Some(1), true, 16_000, false), SaveAction::Nothing);
        // Track change saves the file that was playing (at its last position).
        assert_eq!(step(&mut s, Some(2), true, 0, true), SaveAction::Save(1, 16_000));
        // Playback stops (track becomes None): the last book file is saved too.
        assert_eq!(step(&mut s, Some(2), true, 1_000, true), SaveAction::Nothing);
        assert_eq!(step(&mut s, None, false, 0, false), SaveAction::Save(2, 1_000));
    }

    #[test]
    fn saver_ignores_music() {
        let mut s = Saver::default();
        for i in 0..20 {
            assert_eq!(step(&mut s, Some(7), false, i * 1000, true), SaveAction::Nothing);
        }
        assert_eq!(step(&mut s, Some(8), false, 0, true), SaveAction::Nothing);
    }

    fn chpl(entries: &[(u64, &str)]) -> Vec<u8> {
        let mut d = vec![1, 0, 0, 0, 0, 0, 0, 0, entries.len() as u8];
        for (ms, title) in entries {
            d.extend_from_slice(&(ms * 10_000).to_be_bytes());
            d.push(title.len() as u8);
            d.extend_from_slice(title.as_bytes());
        }
        d
    }

    #[test]
    fn chpl_payload_is_parsed() {
        let d = chpl(&[(0, "Intro"), (90_500, "Part One"), (400_000, "Épilogue")]);
        assert_eq!(
            parse_chpl(&d),
            vec![(0, "Intro".to_string()), (90_500, "Part One".to_string()), (400_000, "Épilogue".to_string())]
        );
        // Truncated or empty data never panics.
        assert!(parse_chpl(&[]).is_empty());
        assert_eq!(parse_chpl(&d[..d.len() - 3]).len(), 2);
        // Out-of-order marks are sorted.
        assert_eq!(parse_chpl(&chpl(&[(5000, "b"), (0, "a")]))[0].1, "a");
    }

    #[test]
    fn chapters_of_a_real_mp4_box_tree_and_of_plain_files() {
        // moov { udta { chpl } } after an mdat, like most .m4b files.
        let payload = chpl(&[(0, "One"), (60_000, "Two")]);
        let boxed = |name: &[u8; 4], body: &[u8]| {
            let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend_from_slice(name);
            b.extend_from_slice(body);
            b
        };
        let mut file = boxed(b"ftyp", b"M4B \0\0\0\0");
        file.extend(boxed(b"mdat", &[0u8; 100]));
        file.extend(boxed(b"moov", &boxed(b"udta", &boxed(b"chpl", &payload))));
        let dir = std::env::temp_dir().join(format!("halo-chpl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("b.m4b");
        std::fs::write(&path, &file).unwrap();
        assert_eq!(read_mp4_chapters(&path), vec![(0, "One".to_string()), (60_000, "Two".to_string())]);
        assert!(read_mp4_chapters(&dir.join("missing.m4b")).is_empty());

        // A book with this file (2 chapters) and a plain second file (1 chapter).
        let conn = db();
        let p1 = path.to_string_lossy().to_string();
        add(&conn, 1, &p1, "Book", Some("Audiobook"), 120_000);
        add(&conn, 2, &dir.join("c.mp3").to_string_lossy(), "Book", Some("Audiobook"), 30_000);
        reclassify(&conn).unwrap();
        let db = Mutex::new(conn);
        let ch = get_book_chapters(norm_path(&dir.to_string_lossy()), &db).unwrap();
        assert_eq!(
            ch.iter().map(|c| (c.track_id, c.start_ms, c.end_ms, c.title.as_str())).collect::<Vec<_>>(),
            vec![(1, 0, 60_000, "One"), (1, 60_000, 120_000, "Two"), (2, 0, 30_000, "T2")]
        );
        assert_eq!(chapter_at(&ch, 1, 59_999), Some(0));
        assert_eq!(chapter_at(&ch, 1, 60_000), Some(1));
        assert_eq!(chapter_at(&ch, 2, 5), Some(2));
        assert_eq!(chapter_at(&ch, 99, 5), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn files_sort_by_name_with_numbers_by_value() {
        let mut names = vec![
            "/b/KI PI 2500 Ep 1000.mp3",
            "/b/KI PI 2500 EP 1927.mp3",
            "/b/KI PI 2500 Ep 999.mp3",
            "/b/KI PI 2500 Ep 1583..mp3",
            "/b/KI PI 2500 Ep 1539 .mp3",
            "/b/KI PI 2500 Ep 1612.MP3",
            "/b/KI PI 2500 Ep 135.mp3",
            "/b/KI PI 2500 Ep 002.mp3",
            "/b/KI PI 2500 Ep 10.mp3",
            "/b/KI.PI. 2500 Ep 3.mp3",
        ];
        names.sort_by_cached_key(|n| name_order(n));
        assert_eq!(
            names,
            [
                "/b/KI PI 2500 Ep 002.mp3",
                "/b/KI.PI. 2500 Ep 3.mp3",
                "/b/KI PI 2500 Ep 10.mp3",
                "/b/KI PI 2500 Ep 135.mp3",
                "/b/KI PI 2500 Ep 999.mp3",
                "/b/KI PI 2500 Ep 1000.mp3",
                "/b/KI PI 2500 Ep 1539 .mp3",
                "/b/KI PI 2500 Ep 1583..mp3",
                "/b/KI PI 2500 Ep 1612.MP3",
                "/b/KI PI 2500 EP 1927.mp3",
            ]
        );
        assert_eq!(name_order("/b/Ep 7.mp3"), name_order("/b/ep-007.mp3"));
        assert!(name_order("/b/Book 2500 001.mp3") < name_order("/b/Book 2500 002.mp3"));
    }

    #[test]
    fn a_book_is_a_folder_and_keeps_its_speed() {
        let conn = db();
        // Grouped by album before: one speed saved under the album name.
        add(&conn, 1, "/b/KI PI/Ep 1.mp3", "K.I. P.I.", Some("Audiobook"), 1000);
        add(&conn, 2, "/b/KI PI/Ep 2.mp3", "Other tag", Some("Audiobook"), 1000);
        add(&conn, 3, "/b/Loose/Dune.m4b", "Dune", None, 1000);
        add(&conn, 4, "/b/Loose/Emma.m4b", "Emma", None, 1000);
        add(&conn, 5, "/b/One/Part 1.m4b", "Iliad", None, 1000);
        add(&conn, 6, "/b/One/Part 2.m4b", "Iliad", None, 1000);
        conn.execute("INSERT INTO audiobook_state (book_key, speed, last_track_id) VALUES ('K.I. P.I.', 1.3, 1)", []).unwrap();
        reclassify(&conn).unwrap();
        assert_eq!(speed_for_track(&conn, 2), 1.3, "carried over to the folder");
        let states: i64 = conn.query_row("SELECT COUNT(*) FROM audiobook_state", [], |r| r.get(0)).unwrap();
        assert_eq!(states, 1, "the old row is gone");
        let db = Mutex::new(conn);
        let mut titles: Vec<String> = get_books(&db).unwrap().into_iter().map(|b| b.title).collect();
        titles.sort();
        assert_eq!(titles, ["Dune", "Emma", "KI PI", "One"]);
    }

    #[test]
    fn a_books_author_is_its_most_common_artist() {
        let conn = db();
        for i in 1..=3 {
            add(&conn, i, &format!("/b/KI PI/Ep {i}.mp3"), "KI PI", Some("Audiobook"), 1000);
        }
        conn.execute_batch(
            "INSERT INTO artists (id, name) VALUES (1, 'Kalki'), (2, '@somechannel'), (3, 'donate');
             INSERT INTO track_artists (track_id, artist_id) VALUES (1, 1), (2, 1), (3, 1), (2, 2), (3, 3);
             INSERT INTO album_artists (id, name) VALUES (1, '@pocketfm');
             INSERT INTO track_album_artists (track_id, album_artist_id) VALUES (1, 1);",
        )
        .unwrap();
        reclassify(&conn).unwrap();
        let db = Mutex::new(conn);
        assert_eq!(get_books(&db).unwrap()[0].author, "Kalki", "the artist is on more files than the album artist");
        {
            let conn = db.lock().unwrap();
            conn.execute_batch(
                "UPDATE tracks SET narrator = 'Reader A', series = 'Saga', series_part = '2', description = 'Plot';
                 UPDATE tracks SET narrator = 'Reader B', description = '' WHERE id = 3;",
            )
            .unwrap();
        }
        let b = get_books(&db).unwrap().remove(0);
        assert_eq!(
            (b.narrator.as_deref(), b.series.as_deref(), b.series_part.as_deref(), b.description.as_deref()),
            (Some("Reader A"), Some("Saga"), Some("2"), Some("Plot"))
        );
        assert_eq!(most_common_author(Some("3\u{1f}Narrator".into()), Some("3\u{1f}X".into())), "Narrator");
    }

    #[test]
    fn bookmarks_are_per_book_and_ordered() {
        let conn = db();
        add(&conn, 1, "/b/Dune/01.mp3", "Dune", Some("Audiobook"), 600_000);
        add(&conn, 2, "/b/Dune/02.mp3", "Dune", Some("Audiobook"), 600_000);
        add(&conn, 3, "/b/Hobbit/01.mp3", "Hobbit", Some("Audiobook"), 600_000);
        add(&conn, 4, "/m/a.mp3", "Album", Some("Rock"), 200_000);
        reclassify(&conn).unwrap();
        let db = Mutex::new(conn);
        let late = add_bookmark(2, 5_000, " Great line ".into(), &db).unwrap();
        assert_eq!(late.label, "Great line");
        add_bookmark(1, 90_000, "Start".into(), &db).unwrap();
        add_bookmark(1, 10_000, "".into(), &db).unwrap();
        add_bookmark(3, 1_000, "Other book".into(), &db).unwrap();
        assert!(add_bookmark(4, 1_000, "music".into(), &db).is_err());
        let dune = get_bookmarks("/b/Dune".into(), &db).unwrap();
        assert_eq!(dune.iter().map(|b| (b.track_id, b.position_ms)).collect::<Vec<_>>(), vec![(1, 10_000), (1, 90_000), (2, 5_000)]);
        delete_bookmark(late.id, &db).unwrap();
        assert_eq!(get_bookmarks("/b/Dune".into(), &db).unwrap().len(), 2);
        assert_eq!(get_bookmarks("/b/Hobbit".into(), &db).unwrap().len(), 1);
    }

    #[test]
    fn speed_follows_the_book_and_music_is_always_normal() {
        let conn = db();
        add(&conn, 1, "/b/Dune/01.mp3", "Dune", Some("Audiobook"), 600_000);
        add(&conn, 2, "/m/a.mp3", "Album", Some("Rock"), 200_000);
        reclassify(&conn).unwrap();
        assert_eq!(speed_for_track(&conn, 1), 1.0, "default speed");
        assert_eq!(speed_for_track(&conn, 2), 1.0);
        let db = Mutex::new(conn);
        set_default_speed(1.25, &db).unwrap();
        assert_eq!(speed_for_track(&db.lock().unwrap(), 1), 1.25);
        assert_eq!(speed_for_track(&db.lock().unwrap(), 2), 1.0, "music ignores it");
        db.lock().unwrap().execute("INSERT INTO audiobook_state (book_key, speed) VALUES ('/b/Dune', 1.75)", []).unwrap();
        assert_eq!(speed_for_track(&db.lock().unwrap(), 1), 1.75);
        assert_eq!(get_book_speed("/b/Dune".into(), &db).unwrap(), 1.75);
        assert_eq!(get_book_speed("Other".into(), &db).unwrap(), 1.25);
        assert_eq!(set_default_speed(9.0, &db).unwrap().default_speed, 3.0);
    }

    #[test]
    fn progress_resume_and_book_summary() {
        let conn = db();
        add(&conn, 1, "/m/Books/Dune/01.mp3", "Dune", Some("Audiobook"), 600_000);
        add(&conn, 2, "/m/Books/Dune/02.mp3", "Dune", Some("Audiobook"), 400_000);
        add(&conn, 3, "/m/Rock/a.mp3", "Album", Some("Rock"), 200_000);
        reclassify(&conn).unwrap();
        let db = Mutex::new(conn);

        let b = &get_books(&db).unwrap()[0];
        assert_eq!((b.tracks, b.duration_ms, b.listened_ms, b.resume_track_id), (2, 1_000_000, 0, None));
        assert_eq!(b.last_listened_at, None);

        // Finish file 1, stop 100 s into file 2.
        assert!(save_progress(1, 598_000, &db).unwrap().finished);
        let p = save_progress(2, 100_000, &db).unwrap();
        assert_eq!(p, Progress { position_ms: 100_000, finished: false });
        assert_eq!(get_progress(2, &db).unwrap(), Some(p));
        assert_eq!(get_progress(3, &db).unwrap(), None);

        let b = &get_books(&db).unwrap()[0];
        assert_eq!(b.listened_ms, 700_000, "a finished file counts in full");
        assert_eq!(b.finished_tracks, 1);
        assert_eq!(b.resume_track_id, Some(2));
        assert!(b.last_listened_at.is_some());

        // Music files have no progress.
        assert!(save_progress(3, 1_000, &db).is_err());

        // Mark as unplayed.
        reset_book("/m/Books/Dune".into(), &db).unwrap();
        let b = &get_books(&db).unwrap()[0];
        assert_eq!((b.listened_ms, b.resume_track_id, b.last_listened_at.clone()), (0, None, None));
    }
}
