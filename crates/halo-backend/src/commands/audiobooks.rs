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
use std::time::{Duration, Instant};

use crate::audio::eq::Sound;
use crate::backend::{Backend, BackendEvent};
use crate::commands::library::{norm_path, track_row, Track, TRACK_COLUMNS};
use crate::commands::{player, sessions};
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
        enabled: is_enabled(get(ENABLED_PREF).as_deref(), crate::audio::output::is_phone()),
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

/// On from the start on the desktop. On a phone books are an app of their own,
/// which is there once it was asked for.
fn is_enabled(saved: Option<&str>, phone: bool) -> bool {
    saved.map_or(!phone, |v| v != "false")
}

/// Are there files that would be books if audiobooks were on?
pub fn any_books(conn: &Connection) -> Result<bool, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let genres = GENRES.map(|g| format!("'{g}'")).join(",");
    conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM tracks WHERE kind IN ('music', 'audiobook') AND lower(file_path) LIKE '%.m4b')
                 OR EXISTS(SELECT 1 FROM tracks t JOIN track_genres tg ON tg.track_id = t.id JOIN genres g ON g.id = tg.genre_id
                           WHERE t.kind IN ('music', 'audiobook') AND lower(trim(g.name)) IN ({genres}))"
        ),
        [],
        |r| r.get(0),
    )
    .map_err(err)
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
    sessions::drop_lost_book(app);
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
    sessions::drop_lost_book(app);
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
    /// Book tags (`halo_tags::book`), each the value on most of its files.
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
    books(&conn, None)
}

pub fn get_book(key: &str, db: &Mutex<Connection>) -> Result<Option<Book>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    Ok(books(&conn, Some(key))?.pop())
}

/// All, or only the one.
fn books(conn: &Connection, only: Option<&str>) -> Result<Vec<Book>, String> {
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
                -- The author: the album artist or artist on the most files
                -- (of several, the first in the tags).
                (SELECT COUNT(*) || char(31) || aa.name FROM tracks t3
                   JOIN track_album_artists taa ON taa.track_id = t3.id
                   JOIN album_artists aa ON aa.id = taa.album_artist_id
                   WHERE t3.kind = 'audiobook' AND t3.book_key = {BOOK_KEY}
                   GROUP BY aa.id ORDER BY COUNT(*) DESC, MIN(taa.rowid) LIMIT 1),
                (SELECT COUNT(*) || char(31) || a.name FROM tracks t4
                   JOIN track_artists ta ON ta.track_id = t4.id
                   JOIN artists a ON a.id = ta.artist_id
                   WHERE t4.kind = 'audiobook' AND t4.book_key = {BOOK_KEY}
                   GROUP BY a.id ORDER BY COUNT(*) DESC, MIN(ta.rowid) LIMIT 1),
                (SELECT s.last_track_id FROM audiobook_state s WHERE s.book_key = {BOOK_KEY}),
                {narrator}, {series}, {series_part}, {description}
         FROM tracks t
         LEFT JOIN audiobook_progress p ON p.track_id = t.id
         WHERE t.kind = 'audiobook' {and}
         GROUP BY book",
        and = if only.is_some() { "AND t.book_key = ?1" } else { "" },
        narrator = most_common("narrator"),
        series = most_common("series"),
        series_part = most_common("series_part"),
        description = most_common("description"),
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(only), |r| {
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
    book_tracks(&conn, &key)
}

fn book_tracks(conn: &Connection, key: &str) -> Result<Vec<Track>, String> {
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
    book_progress(&conn, &key)
}

fn book_progress(conn: &Connection, key: &str) -> Result<HashMap<i64, Progress>, String> {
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

/// Where a book starts to play: `(file index, position in ms)`.
/// `from` picks the file explicitly; otherwise it is the file you were last in
/// (the next one when that is completed), else the first unfinished one, else
/// the first. Only the file you were last in continues at its place (rewound
/// `rewind_s` seconds); any other starts at its beginning.
pub fn resume_point(
    files: &[i64],
    progress: &HashMap<i64, Progress>,
    last_track: Option<i64>,
    from: Option<i64>,
    rewind_s: i64,
) -> (usize, i64) {
    let index = |id: i64| files.iter().position(|f| *f == id);
    let place = |i: usize| progress.get(&files[i]).map_or(0, |p| (p.position_ms - rewind_s * 1000).max(0));
    if let Some(i) = from.and_then(index) {
        return (i, if last_track == from { place(i) } else { 0 });
    }
    if let Some(i) = last_track.and_then(index) {
        let completed = progress.get(&files[i]).is_some_and(|p| p.finished && p.position_ms == 0);
        return if completed && i + 1 < files.len() { (i + 1, 0) } else { (i, place(i)) };
    }
    match files.iter().position(|f| !progress.get(f).is_some_and(|p| p.finished)) {
        Some(i) => (i, place(i)),
        None => (0, 0),
    }
}

/// How a file of a book is played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The book's progress follows.
    Progress,
    /// "Temporary listening": progress and the resume place stay as they are,
    /// also for the files that follow.
    Temporary,
}

/// May `target` just be played, or does the user have to say how?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Play(Mode),
    /// File indices: where the progress is, and the one picked.
    Ask { at: usize, to: usize },
}

/// A jump to another file asks, except to the next one (that is progress).
/// `place`: the file the progress is at (`None`: a book not really started);
/// `temporary`: the file playing in temporary listening.
pub fn decide(files: &[i64], place: Option<i64>, temporary: Option<i64>, target: i64) -> Decision {
    let index = |id: i64| files.iter().position(|f| *f == id);
    let (Some(at), Some(to)) = (place.and_then(index), index(target)) else {
        return Decision::Play(Mode::Progress);
    };
    if to == at {
        return Decision::Play(Mode::Progress);
    }
    if temporary.and_then(index).is_some_and(|t| to == t || to == t + 1) {
        return Decision::Play(Mode::Temporary);
    }
    if to == at + 1 {
        return Decision::Play(Mode::Progress);
    }
    Decision::Ask { at, to }
}

/// The question to show before a jump: "You are at file `at`. Play file `to`?" (from 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub key: String,
    pub track_id: i64,
    pub at_ms: Option<i64>,
    pub at: usize,
    pub to: usize,
}

fn last_track(conn: &Connection, key: &str) -> Option<i64> {
    conn.query_row("SELECT last_track_id FROM audiobook_state WHERE book_key = ?1", [key], |r| r.get(0)).unwrap_or(None)
}

/// The file the book's progress is at, once it counts as started: something
/// is completed, or 30 seconds were heard.
fn place_of(conn: &Connection, key: &str) -> Result<Option<i64>, String> {
    let progress = book_progress(conn, key)?;
    let started = progress.values().any(|p| p.finished || p.position_ms >= i64::from(MARK_AFTER_S) * 1000);
    Ok(last_track(conn, key).filter(|_| started))
}

fn decision(conn: &Connection, key: &str, target: i64) -> Result<Decision, String> {
    let files: Vec<i64> = book_tracks(conn, key)?.iter().map(|t| t.id).collect();
    let temporary = if is_temporary() && sessions::active_book(conn).as_deref() == Some(key) { current(conn).map(|c| c.1) } else { None };
    Ok(decide(&files, place_of(conn, key)?, temporary, target))
}

/// Play the picked file (at `at_ms`: a chapter or bookmark), or return the
/// question to ask first.
pub fn play_or_ask(app: &Backend, key: String, track_id: i64, at_ms: Option<i64>) -> Result<Option<Question>, String> {
    let decision = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        decision(&conn, &key, track_id)?
    };
    match decision {
        Decision::Play(mode) => play_book(app.clone(), key, Some(track_id), at_ms, mode).map(|()| None),
        Decision::Ask { at, to } => Ok(Some(Question { key, track_id, at_ms, at: at + 1, to: to + 1 })),
    }
}

/// Play one file where no question can be asked ("Open with Halo", a
/// playlist): a jump leaves the progress alone.
pub(crate) fn play_file(app: Backend, key: String, track_id: i64) -> Result<(), String> {
    let mode = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        match decision(&conn, &key, track_id)? {
            Decision::Play(mode) => mode,
            Decision::Ask { .. } => Mode::Temporary,
        }
    };
    play_book(app, key, Some(track_id), None, mode)
}

/// The book all of these files belong to.
pub(crate) fn one_book(conn: &Connection, ids: &[i64]) -> Option<String> {
    let book = |id: &i64| -> Option<String> {
        conn.query_row("SELECT book_key FROM tracks WHERE id = ?1 AND kind = 'audiobook'", [id], |r| r.get(0)).ok().flatten()
    };
    let first = book(ids.first()?)?;
    ids[1..].iter().all(|id| book(id).as_ref() == Some(&first)).then_some(first)
}

/// Play a book from where you left off, or from the file `from` (at `at_ms`),
/// as the queue. The music queue waits (`sessions`).
pub fn play_book(app: Backend, key: String, from: Option<i64>, at_ms: Option<i64>, mode: Mode) -> Result<(), String> {
    let handle = app.player();
    {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        let tracks = book_tracks(&conn, &key)?;
        let files: Vec<i64> = tracks.iter().map(|t| t.id).collect();
        if files.is_empty() {
            return Err(format!("no audiobook named {key}"));
        }
        let was_book = sessions::active_book(&conn).is_some();
        let music_at = match (current(&conn), handle.snapshot()) {
            (Some((_, id, _)), snap) if snap.track_id == Some(id) => snap.position_ms as i64,
            _ => player::read_int(&conn, player::KEY_POSITION_MS).unwrap_or(0),
        };
        let was_temporary = is_temporary();
        leave(&conn, handle);
        let place = place_of(&conn, &key)?;
        let progress = book_progress(&conn, &key)?;
        let last = last_track(&conn, &key);
        let (index, mut pos) = resume_point(&files, &progress, last, from, read_settings(&conn).rewind_s);
        let id = files[index];
        if let Some(at) = at_ms {
            // An explicit place (a chapter or bookmark) wins over the saved position.
            pos = at.max(0);
        } else if from.is_some() && last != from {
            pos = recall(id, 0, i64::MAX).unwrap_or(0);
        }

        // First the file: if it can't be opened, nothing was switched.
        player::load_track(handle, &conn, id, &tracks[index].file_path).inspect_err(|_| set_temporary(was_temporary))?;
        sessions::begin_book(&conn, &key, if was_book { 0 } else { music_at })?;
        player::clear_shuffle(&app, &conn)?;
        player::replace_queue(&conn, &files)?;
        player::write_string(&conn, player::KEY_CURRENT_INDEX, &index.to_string())?;
        player::write_string(&conn, player::KEY_POSITION_MS, "0")?;
        if pos > 0 {
            handle.seek(pos as u64)?;
        }

        set_temporary(mode == Mode::Temporary);
        if mode == Mode::Progress {
            match place {
                // A regular jump moves the progress: done before it, not from it on.
                Some(at) if from.is_some() && at != id && files.get(index.wrapping_sub(1)) != Some(&at) => {
                    move_place(&conn, &files, index)?;
                }
                // The next file: the ones before it are done.
                Some(at) if from.is_some() && at != id => mark_done(&conn, &files[..index])?,
                Some(_) => {}
                // Not really started: forget a wrong first click.
                None => move_place(&conn, &files[index..], 0)?,
            }
            set_last(&conn, id)?;
        }
    }
    player::emit_state(&app);
    app.emit(BackendEvent::BookProgress);
    Ok(())
}

// ── Listening session ─────────────────────────────────────────────────────────

/// Where files were left, for Previous / Next: the last few, only while Halo
/// runs, and only for a while (Halo can stay in the tray for days).
const PLACES: usize = 3;
const PLACE_KEPT: Duration = Duration::from_secs(4 * 3600);

#[derive(Debug, Clone, Copy)]
struct Place {
    track_id: i64,
    position_ms: i64,
    left: Instant,
}

/// Oldest first.
#[derive(Debug, Default)]
struct Places(Vec<Place>);

impl Places {
    /// `start..end`: the chapter (or whole file) the position is in; one place each.
    fn forget(&mut self, track_id: i64, start: i64, end: i64) {
        self.0.retain(|p| p.track_id != track_id || !(start..end).contains(&p.position_ms));
    }

    fn remember(&mut self, place: Place, start: i64, end: i64) {
        self.forget(place.track_id, start, end);
        self.0.push(place);
        let extra = self.0.len().saturating_sub(PLACES);
        self.0.drain(..extra);
    }

    fn recall(&self, track_id: i64, start: i64, end: i64, now: Instant) -> Option<i64> {
        self.0
            .iter()
            .rev()
            .find(|p| p.track_id == track_id && (start..end).contains(&p.position_ms))
            .filter(|p| now.saturating_duration_since(p.left) < PLACE_KEPT)
            .map(|p| p.position_ms)
    }
}

struct Listening {
    places: Places,
    temporary: bool,
}

static LISTENING: Mutex<Listening> = Mutex::new(Listening { places: Places(Vec::new()), temporary: false });

fn listening() -> std::sync::MutexGuard<'static, Listening> {
    LISTENING.lock().unwrap_or_else(|e| e.into_inner())
}

/// "Temporary listening" is on: nothing is saved for the playing book.
pub fn is_temporary() -> bool {
    listening().temporary
}

pub(crate) fn set_temporary(on: bool) {
    listening().temporary = on;
}

fn recall(track_id: i64, start: i64, end: i64) -> Option<i64> {
    listening().places.recall(track_id, start, end, Instant::now())
}

/// Remember where a file (or chapter `start..end` of it) was left; one left at its end has no place.
fn remember(track_id: i64, position_ms: i64, start: i64, end: i64) {
    let places = &mut listening().places;
    if is_finished(position_ms - start, Some(end - start)) {
        places.forget(track_id, start, end);
    } else {
        places.remember(Place { track_id, position_ms, left: Instant::now() }, start, end);
    }
}

/// The queue's current entry: `(index, track, path)`.
fn current(conn: &Connection) -> Option<(i64, i64, String)> {
    let index = player::read_int(conn, player::KEY_CURRENT_INDEX)?;
    player::track_at_index(conn, index).ok().flatten().map(|(id, path)| (index, id, path))
}

fn duration_of(conn: &Connection, track_id: i64) -> i64 {
    conn.query_row("SELECT duration_ms FROM tracks WHERE id = ?1", [track_id], |r| r.get::<_, Option<i64>>(0))
        .ok()
        .flatten()
        .unwrap_or(0)
}

/// Where the chapters of a file start (`[0]`: the file is one chapter).
fn chapter_starts(path: &str) -> Vec<i64> {
    let marks = read_mp4_chapters(std::path::Path::new(path));
    if marks.len() < 2 {
        return vec![0];
    }
    marks.into_iter().map(|m| m.0).collect()
}

/// The chapter `position_ms` is in: `(index, start, end)`.
fn chapter_range(starts: &[i64], position_ms: i64, duration_ms: i64) -> (usize, i64, i64) {
    let i = starts.iter().rposition(|s| *s <= position_ms).unwrap_or(0);
    let start = if i == 0 { 0 } else { starts[i] };
    (i, start, starts.get(i + 1).copied().unwrap_or(duration_ms.max(position_ms + 1)))
}

/// Something else is about to be loaded: save the playing book file's place.
/// Ends temporary listening.
pub(crate) fn leave(conn: &Connection, handle: &crate::audio::PlayerHandle) {
    if sessions::active_book(conn).is_some() {
        if let (Some((_, id, path)), snap) = (current(conn), handle.snapshot()) {
            if snap.track_id == Some(id) {
                let pos = snap.position_ms as i64;
                let (_, start, end) = chapter_range(&chapter_starts(&path), pos, duration_of(conn, id));
                remember(id, pos, start, end);
                if !is_temporary() {
                    if let Err(e) = store_progress(conn, id, pos) {
                        eprintln!("audiobooks: saving progress failed: {e}");
                    }
                }
            }
        }
    }
    set_temporary(false);
}

/// Where the chapter that plays ends in its file: `(file, end, position)`.
/// `None`: with its file, or no book plays. (The file is read once.)
pub(crate) fn chapter_end(app: &Backend) -> Option<(i64, i64, i64)> {
    static READ: Mutex<Option<(i64, Vec<i64>)>> = Mutex::new(None);
    let snap = app.player().snapshot();
    let conn = app.db().lock().ok()?;
    sessions::active_book(&conn)?;
    let (_, id, path) = current(&conn).filter(|c| snap.track_id == Some(c.1))?;
    let duration = duration_of(&conn, id);
    drop(conn);
    let mut read = READ.lock().ok()?;
    if read.as_ref().map(|r| r.0) != Some(id) {
        *read = Some((id, chapter_starts(&path)));
    }
    let starts = &read.as_ref()?.1;
    let pos = snap.position_ms as i64;
    let (chapter, _, end) = chapter_range(starts, pos, duration);
    (chapter + 1 < starts.len()).then_some((id, end, pos))
}

/// Previous / Next in a book: the chapter or file before / after, always (no
/// restart of the current one), at the place it was left a moment ago.
pub(crate) fn step_book(app: &Backend, forward: bool) -> Result<(), String> {
    let handle = app.player();
    let mut scrobble = None;
    let resume = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        let snap = handle.snapshot();
        match current(&conn) {
            Some((index, id, path)) if snap.track_id == Some(id) => {
                let pos = snap.position_ms as i64;
                let starts = chapter_starts(&path);
                let duration = duration_of(&conn, id);
                let (chapter, start, end) = chapter_range(&starts, pos, duration);
                let other = if forward { chapter + 1 } else { chapter.wrapping_sub(1) };
                if let Some(&to) = starts.get(other) {
                    // Another chapter of this file.
                    remember(id, pos, start, end);
                    let (_, to, to_end) = chapter_range(&starts, to, duration);
                    handle.seek(recall(id, to, to_end).unwrap_or(to).max(0) as u64)?;
                } else if let Some((next, next_path)) = player::track_at_index(&conn, if forward { index + 1 } else { index - 1 })? {
                    remember(id, pos, start, end);
                    scrobble = player::count_leaving(&conn, &snap);
                    let place = place_target(&conn, next);
                    let starts = chapter_starts(&next_path);
                    let first = if forward { 0 } else { *starts.last().unwrap_or(&0) };
                    let (_, first, last) = chapter_range(&starts, first, duration_of(&conn, next));
                    let at = place.or_else(|| recall(next, first, last)).unwrap_or(first);
                    player::load_index(handle, &conn, if forward { index + 1 } else { index - 1 })?;
                    if !is_temporary() {
                        store_progress(&conn, id, pos)?;
                        if forward {
                            mark_done(&conn, &[id])?;
                        }
                    }
                    if at > 0 {
                        handle.seek(at as u64)?;
                    }
                    arrived(&conn);
                } else if !forward {
                    handle.seek(0)?;
                }
                None
            }
            // Nothing loaded yet: continue the book.
            _ => sessions::active_book(&conn),
        }
    };
    if let Some(key) = resume {
        return play_book(app.clone(), key, None, None, Mode::Progress);
    }
    if let Some(id) = scrobble {
        crate::commands::lastfm::on_track_scrobble(app, id);
    }
    player::emit_state(app);
    app.emit(BackendEvent::BookProgress);
    Ok(())
}

/// Temporary listening came back to the file the progress is at: its saved place.
fn place_target(conn: &Connection, next: i64) -> Option<i64> {
    if !is_temporary() || last_track(conn, &sessions::active_book(conn)?) != Some(next) {
        return None;
    }
    conn.query_row("SELECT position_ms FROM audiobook_progress WHERE track_id = ?1", [next], |r| r.get(0)).ok()
}

/// A book file played to its end: completed, and it has no place any more.
pub(crate) fn file_ended(conn: &Connection, track_id: i64) {
    listening().places.forget(track_id, 0, i64::MAX);
    if is_temporary() || one_book(conn, &[track_id]).is_none() {
        return;
    }
    if let Err(e) = mark_done(conn, &[track_id]) {
        eprintln!("audiobooks: saving progress failed: {e}");
    }
}

/// The next / previous file of the active book was loaded: it is the file to
/// continue in. Temporary listening ends when it reaches that file.
pub(crate) fn arrived(conn: &Connection) {
    let Some(key) = sessions::active_book(conn) else { return };
    let Some((_, id, _)) = current(conn) else { return };
    if is_temporary() {
        if last_track(conn, &key) == Some(id) {
            set_temporary(false);
        }
    } else if let Err(e) = set_last(conn, id) {
        eprintln!("audiobooks: saving progress failed: {e}");
    }
}

/// After launch: the stopped player shows the file the book continues in
/// (temporary listening may have been elsewhere).
pub(crate) fn show_place(app: &Backend) {
    let Ok(conn) = app.db().lock() else { return };
    let Some(key) = sessions::active_book(&conn) else { return };
    let Some(last) = last_track(&conn, &key) else { return };
    let index: Option<i64> =
        conn.query_row("SELECT position FROM queue WHERE track_id = ?1 LIMIT 1", [last], |r| r.get(0)).ok();
    if let Some(i) = index {
        let _ = player::write_string(&conn, player::KEY_CURRENT_INDEX, &i.to_string());
    }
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
    store_progress(&conn, track_id, position_ms)
}

/// Reaching the tail completes a file; listening to it again never takes that
/// away. A completed file left at its end has no place (position 0).
fn store_progress(conn: &Connection, track_id: i64, position_ms: i64) -> Result<Progress, String> {
    let duration: Option<i64> = conn
        .query_row("SELECT duration_ms FROM tracks WHERE id = ?1 AND kind = 'audiobook'", [track_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let at_end = is_finished(position_ms, duration);
    let position_ms = if at_end { 0 } else { position_ms.max(0) };
    let finished = conn
        .query_row(
            "INSERT INTO audiobook_progress (track_id, position_ms, finished, updated_at)
             VALUES (?1, ?2, ?3, CURRENT_TIMESTAMP)
             ON CONFLICT(track_id) DO UPDATE SET position_ms = excluded.position_ms,
                 finished = MAX(finished, excluded.finished), updated_at = CURRENT_TIMESTAMP
             RETURNING finished",
            params![track_id, position_ms, at_end],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    set_last(conn, track_id)?;
    Ok(Progress { position_ms, finished })
}

/// Make `track_id` the file its book continues in, and drop the places of
/// half-heard files but the last few.
pub(crate) fn set_last(conn: &Connection, track_id: i64) -> Result<(), String> {
    conn.execute(
        &format!(
            "INSERT INTO audiobook_state (book_key, last_track_id, speed, updated_at)
             SELECT {BOOK_KEY}, t.id, ?2, CURRENT_TIMESTAMP FROM tracks t WHERE t.id = ?1 AND t.book_key IS NOT NULL
             ON CONFLICT(book_key) DO UPDATE SET last_track_id = excluded.last_track_id,
                 updated_at = CURRENT_TIMESTAMP"
        ),
        params![track_id, read_settings(conn).default_speed as f64],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "WITH half AS (SELECT p.track_id, p.updated_at FROM audiobook_progress p JOIN tracks t ON t.id = p.track_id
                       WHERE p.finished = 0 AND t.book_key = (SELECT book_key FROM tracks WHERE id = ?1))
         DELETE FROM audiobook_progress WHERE track_id <> ?1 AND track_id IN (SELECT track_id FROM half)
           AND track_id NOT IN (SELECT track_id FROM half ORDER BY updated_at DESC LIMIT ?2)",
        params![track_id, PLACES as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Count files as completed (one transaction).
fn mark_done(conn: &Connection, ids: &[i64]) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    let tx = conn.unchecked_transaction().map_err(err)?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO audiobook_progress (track_id, position_ms, finished, updated_at)
                 VALUES (?1, 0, 1, CURRENT_TIMESTAMP)
                 ON CONFLICT(track_id) DO UPDATE SET finished = 1, position_ms = 0, updated_at = CURRENT_TIMESTAMP",
            )
            .map_err(err)?;
        for id in ids {
            stmt.execute([id]).map_err(err)?;
        }
    }
    tx.commit().map_err(err)
}

/// "Regular progress": the book is now at `files[index]`. The files before it
/// are completed, it and the ones after are not.
fn move_place(conn: &Connection, files: &[i64], index: usize) -> Result<(), String> {
    mark_done(conn, &files[..index])?;
    let err = |e: rusqlite::Error| e.to_string();
    let tx = conn.unchecked_transaction().map_err(err)?;
    for id in &files[index..] {
        tx.execute("DELETE FROM audiobook_progress WHERE track_id = ?1", [id]).map_err(err)?;
    }
    tx.commit().map_err(err)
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
    let mut listening = listening();
    listening.places.0.clear();
    listening.temporary = false;
    Ok(())
}


// ── Speed ─────────────────────────────────────────────────────────────────────

/// The speed a file plays at: its book's saved speed (else the default speed
/// from Settings) for an audiobook, 1.0 for music.
pub fn speed_for_track(conn: &Connection, track_id: i64) -> f32 {
    if !is_book_file(conn, track_id) {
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

/// Before loading `track_id`: set the player to that file's speed, and to the
/// equalizer of music or of audiobooks.
pub fn prepare(conn: &Connection, player: &crate::audio::PlayerHandle, track_id: i64) {
    player.set_speed(speed_for_track(conn, track_id));
    player.set_sound(if is_book_file(conn, track_id) { Sound::Book } else { Sound::Music });
}

fn is_book_file(conn: &Connection, track_id: i64) -> bool {
    conn.query_row("SELECT kind = 'audiobook' FROM tracks WHERE id = ?1", [track_id], |r| r.get(0)).unwrap_or(false)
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
/// Seconds heard of a file before the ones before it count as completed (a
/// wrong click changes nothing).
const MARK_AFTER_S: u32 = 30;

#[derive(Default)]
struct Saver {
    track_id: Option<i64>,
    was_playing: bool,
    secs: u32,
    /// Seconds heard of this file.
    heard: u32,
}

static SAVER: Mutex<Saver> = Mutex::new(Saver { track_id: None, was_playing: false, secs: 0, heard: 0 });

/// What to do on this tick; pure so it can be tested.
#[derive(Debug, Default, PartialEq, Eq)]
struct SaveAction {
    save: bool,
    /// The files before this one are completed.
    mark_before: bool,
}

/// One ~1 s step of the saver for the playing book file: saves every few
/// seconds, and once on pause. Leaving a file saves it at once (`leave`, `step_book`).
fn step(s: &mut Saver, track: i64, playing: bool) -> SaveAction {
    let mut action = SaveAction::default();
    if s.track_id != Some(track) {
        *s = Saver { track_id: Some(track), ..Saver::default() };
    }
    if playing {
        s.heard = s.heard.saturating_add(1);
        action.mark_before = s.heard == MARK_AFTER_S;
        s.secs += 1;
    }
    if s.secs >= SAVE_EVERY_S || (!playing && s.was_playing) || action.mark_before {
        s.secs = 0;
        action.save = true;
    }
    s.was_playing = playing;
    action
}

/// Called by the state ticker about once a second: keep the progress of the
/// playing book file up to date.
pub fn tick(app: &Backend) {
    use crate::audio::PlaybackStatus;
    let changed = {
        // The lock first: whoever loads another file holds it meanwhile.
        let Ok(conn) = app.db().lock() else { return };
        let snap = app.player().snapshot();
        let Some(id) = snap.track_id else { return };
        if is_temporary() || current(&conn).map(|c| c.1) != Some(id) || one_book(&conn, &[id]).is_none() {
            return;
        }
        let playing = snap.status == PlaybackStatus::Playing;
        let action = match SAVER.lock() {
            Ok(mut s) => step(&mut s, id, playing),
            Err(_) => return,
        };
        let mut result = Ok(());
        if action.save {
            result = store_progress(&conn, id, snap.position_ms as i64).map(|_| ());
        }
        if action.mark_before && sessions::active_book(&conn).is_some() {
            result = result.and_then(|()| mark_before(&conn));
        }
        if let Err(e) = result {
            eprintln!("audiobooks: saving progress failed: {e}");
        }
        action.mark_before || (action.save && !playing)
    };
    if changed {
        app.emit(BackendEvent::BookProgress);
    }
}

/// The files before the playing one are completed ("starting at file 30").
fn mark_before(conn: &Connection) -> Result<(), String> {
    let Some((index, _, _)) = current(conn) else { return Ok(()) };
    let ids: Vec<i64> = {
        let mut stmt = conn
            .prepare(
                "SELECT q.track_id FROM queue q LEFT JOIN audiobook_progress p ON p.track_id = q.track_id
                 WHERE q.position < ?1 AND COALESCE(p.finished, 0) = 0",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([index], |r| r.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    mark_done(conn, &ids)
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
/// headers are read, so even a very large file is quick. Other kinds of files
/// aren't even opened: on a phone that takes a second for a thousand.
pub fn read_mp4_chapters(path: &std::path::Path) -> Vec<(i64, String)> {
    use std::io::{Read, Seek, SeekFrom};
    let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !["m4b", "m4a", "mp4", "aac"].contains(&kind.as_str()) {
        return vec![];
    }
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

/// The chapter marks of a file, and its modified time when they were read.
type Marks = (Option<String>, Vec<(i64, String)>);

/// The chapter marks of a book's files: read from the disk once per file, and
/// again when a scan found it changed.
fn book_marks(key: &str, db: &Mutex<Connection>) -> Result<HashMap<String, Vec<(i64, String)>>, String> {
    static READ: Mutex<Option<HashMap<String, Marks>>> = Mutex::new(None);
    let files = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT file_path, CAST(modified_at AS TEXT) FROM tracks WHERE kind = 'audiobook' AND book_key = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([key], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<(String, Option<String>)>, _>>().map_err(|e| e.to_string())?
    };
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    let read = read.get_or_insert_default();
    let mut out = HashMap::new();
    for (path, modified) in files {
        let marks = match read.get(&path) {
            Some((at, marks)) if *at == modified => marks.clone(),
            _ => {
                let marks = read_mp4_chapters(std::path::Path::new(&path));
                read.insert(path.clone(), (modified, marks.clone()));
                marks
            }
        };
        out.insert(path, marks);
    }
    Ok(out)
}

/// All chapters of a book in play order: the chapter marks inside each file
/// (an `.m4b` with chapters) or, for a file without marks, the file itself.
pub fn get_book_chapters(key: String, db: &Mutex<Connection>) -> Result<Vec<Chapter>, String> {
    let marks_of = book_marks(&key, db)?;
    let tracks = get_book_tracks(key, db)?;
    let mut out = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        let dur = t.duration_ms.unwrap_or(0);
        let marks = marks_of.get(&t.file_path).map_or(&[][..], Vec::as_slice);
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
    fn a_phone_waits_to_be_asked() {
        assert!(is_enabled(None, false) && !is_enabled(None, true));
        assert!(is_enabled(Some("true"), true) && !is_enabled(Some("false"), false));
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
        // 1 completed, 2 half-way: continue in 2 (the first unfinished), rewound 3 s.
        pr.insert(10, Progress { position_ms: 0, finished: true });
        pr.insert(11, Progress { position_ms: 100_000, finished: false });
        assert_eq!(resume_point(&files, &pr, None, None, 3), (1, 97_000));
        // The file you were last in wins; a completed one leads to the next.
        assert_eq!(resume_point(&files, &pr, Some(12), None, 3), (2, 0));
        assert_eq!(resume_point(&files, &pr, Some(10), None, 3), (1, 0));
        // Listening to a completed file again: its place.
        pr.insert(10, Progress { position_ms: 50_000, finished: true });
        assert_eq!(resume_point(&files, &pr, Some(10), None, 3), (0, 47_000));
        // A picked file starts at its beginning, except the one you were last in.
        assert_eq!(resume_point(&files, &pr, Some(12), Some(11), 0), (1, 0));
        assert_eq!(resume_point(&files, &pr, Some(11), Some(11), 0), (1, 100_000));
        // Rewind never goes below zero; an unknown file id falls back.
        pr.insert(12, Progress { position_ms: 1_000, finished: false });
        assert_eq!(resume_point(&files, &pr, Some(12), Some(999), 3), (2, 0));
        // Everything finished: start the first file over.
        for id in files {
            pr.insert(id, Progress { position_ms: 0, finished: true });
        }
        assert_eq!(resume_point(&files, &pr, None, None, 3), (0, 0));
        assert_eq!(resume_point(&files, &pr, Some(12), None, 3), (2, 0));
    }

    #[test]
    fn when_a_jump_asks() {
        let files: Vec<i64> = (101..=140).collect(); // file n = 100 + n
        let progress = Decision::Play(Mode::Progress);
        // Not started: any file, no question.
        assert_eq!(decide(&files, None, None, 130), progress);
        // At file 30: itself and the next one are progress; the rest asks.
        assert_eq!(decide(&files, Some(130), None, 130), progress);
        assert_eq!(decide(&files, Some(130), None, 131), progress);
        assert_eq!(decide(&files, Some(130), None, 110), Decision::Ask { at: 29, to: 9 });
        assert_eq!(decide(&files, Some(130), None, 129), Decision::Ask { at: 29, to: 28 });
        assert_eq!(decide(&files, Some(130), None, 135), Decision::Ask { at: 29, to: 34 });
        // Temporary listening at file 10: 11 follows on; file 30 is the progress again.
        assert_eq!(decide(&files, Some(130), Some(110), 111), Decision::Play(Mode::Temporary));
        assert_eq!(decide(&files, Some(130), Some(110), 130), progress);
        assert_eq!(decide(&files, Some(130), Some(110), 105), Decision::Ask { at: 29, to: 4 });
    }

    #[test]
    fn only_the_last_places_are_kept_for_a_while() {
        let now = Instant::now();
        let end = 600_000;
        let mut p = Places::default();
        let leave = |p: &mut Places, id, pos, left| p.remember(Place { track_id: id, position_ms: pos, left }, 0, end);
        leave(&mut p, 30, 12_000, now);
        assert_eq!(p.recall(30, 0, end, now), Some(12_000));
        // Left again: the newer place.
        leave(&mut p, 30, 20_000, now);
        assert_eq!(p.recall(30, 0, end, now), Some(20_000));
        for id in 31..=33 {
            leave(&mut p, id, 5_000, now);
        }
        assert_eq!(p.recall(30, 0, end, now), None, "only the last three");
        assert_eq!(p.recall(31, 0, end, now), Some(5_000));
        // Hours later it is another session.
        assert_eq!(p.recall(33, 0, end, now + PLACE_KEPT), None);
        // Chapters of one file have a place each.
        let mut p = Places::default();
        p.remember(Place { track_id: 1, position_ms: 10_000, left: now }, 0, 60_000);
        p.remember(Place { track_id: 1, position_ms: 70_000, left: now }, 60_000, 120_000);
        assert_eq!(p.recall(1, 0, 60_000, now), Some(10_000));
        assert_eq!(p.recall(1, 60_000, 120_000, now), Some(70_000));
        assert_eq!(p.recall(1, 120_000, 180_000, now), None);
    }

    #[test]
    fn chapters_of_a_file_by_position() {
        let starts = [0, 60_000, 120_000];
        assert_eq!(chapter_range(&starts, 10_000, 180_000), (0, 0, 60_000));
        assert_eq!(chapter_range(&starts, 60_000, 180_000), (1, 60_000, 120_000));
        assert_eq!(chapter_range(&starts, 170_000, 180_000), (2, 120_000, 180_000));
        assert_eq!(chapter_range(&[0], 5_000, 0), (0, 0, 5_001), "unknown length");
    }

    /// A 40-file book as the queue, at file `n` (track 100 + n).
    fn book_at(n: i64) -> Connection {
        let conn = db();
        for i in 1..=40 {
            add(&conn, 100 + i, &format!("/b/Long/{i:03}.mp3"), "Long", Some("Audiobook"), 600_000);
        }
        reclassify(&conn).unwrap();
        sessions::begin_book(&conn, "/b/Long", 0).unwrap();
        player::replace_queue(&conn, &(101..=140).collect::<Vec<_>>()).unwrap();
        player::write_string(&conn, player::KEY_CURRENT_INDEX, &(n - 1).to_string()).unwrap();
        conn
    }

    fn done(conn: &Connection) -> Vec<i64> {
        let mut v: Vec<i64> = book_progress(conn, "/b/Long").unwrap().into_iter().filter(|p| p.1.finished).map(|p| p.0 - 100).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn starting_at_file_30_completes_the_ones_before() {
        let conn = book_at(30);
        store_progress(&conn, 130, 10_000).unwrap();
        assert_eq!(place_of(&conn, "/b/Long").unwrap(), None, "10 seconds may be a wrong click");
        mark_before(&conn).unwrap();
        assert_eq!(done(&conn), (1..=29).collect::<Vec<_>>());
        assert_eq!(place_of(&conn, "/b/Long").unwrap(), Some(130));
        let db = Mutex::new(conn);
        let b = &get_books(&db).unwrap()[0];
        assert_eq!(b.listened_ms, 29 * 600_000 + 10_000);
    }

    #[test]
    fn regular_progress_moves_both_ways() {
        let conn = book_at(30);
        mark_before(&conn).unwrap();
        store_progress(&conn, 130, 100_000).unwrap();
        let files: Vec<i64> = (101..=140).collect();
        move_place(&conn, &files, 9).unwrap(); // file 10
        assert_eq!(done(&conn), (1..=9).collect::<Vec<_>>());
        assert_eq!(book_progress(&conn, "/b/Long").unwrap().get(&130), None);
        move_place(&conn, &files, 34).unwrap(); // file 35
        assert_eq!(done(&conn), (1..=34).collect::<Vec<_>>());
    }

    #[test]
    fn listening_again_keeps_a_file_completed() {
        let conn = book_at(1);
        assert!(store_progress(&conn, 101, 595_000).unwrap().finished);
        assert_eq!(store_progress(&conn, 101, 50_000).unwrap(), Progress { position_ms: 50_000, finished: true });
        assert_eq!(done(&conn), [1]);
    }

    #[test]
    fn half_heard_files_beyond_the_last_three_are_forgotten() {
        let conn = book_at(5);
        for (n, minute) in [(1, 1), (2, 2), (3, 3), (4, 4)] {
            conn.execute(
                "INSERT INTO audiobook_progress (track_id, position_ms, finished, updated_at) VALUES (?1, 9000, 0, ?2)",
                params![100 + n, format!("2026-01-01 10:0{minute}:00")],
            )
            .unwrap();
        }
        store_progress(&conn, 105, 40_000).unwrap();
        let mut left: Vec<i64> = book_progress(&conn, "/b/Long").unwrap().into_keys().collect();
        left.sort_unstable();
        assert_eq!(left, [103, 104, 105]);
    }

    #[test]
    fn a_file_that_ends_is_completed_a_song_is_not() {
        let conn = book_at(1);
        add(&conn, 1, "/m/a.mp3", "Album", None, 1000);
        store_progress(&conn, 101, 100_000).unwrap();
        file_ended(&conn, 101);
        file_ended(&conn, 1);
        let rows: Vec<(i64, i64, bool)> = conn
            .prepare("SELECT track_id, position_ms, finished FROM audiobook_progress")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rows, [(101, 0, true)]);
    }

    #[test]
    fn files_of_one_book_are_recognised() {
        let conn = book_at(1);
        add(&conn, 1, "/m/a.mp3", "Album", None, 1000);
        assert_eq!(one_book(&conn, &[103, 101]).as_deref(), Some("/b/Long"));
        assert_eq!(one_book(&conn, &[103, 1]), None);
        assert_eq!(one_book(&conn, &[1]), None);
        assert_eq!(one_book(&conn, &[]), None);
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
    fn saver_saves_every_few_seconds_and_on_pause() {
        let save = SaveAction { save: true, mark_before: false };
        let mut s = Saver::default();
        for _ in 1..SAVE_EVERY_S {
            assert_eq!(step(&mut s, 1, true), SaveAction::default());
        }
        assert_eq!(step(&mut s, 1, true), save);
        // Pause saves once, then nothing while paused.
        assert_eq!(step(&mut s, 1, true), SaveAction::default());
        assert_eq!(step(&mut s, 1, false), save);
        assert_eq!(step(&mut s, 1, false), SaveAction::default());
    }

    #[test]
    fn thirty_seconds_heard_count_the_files_before() {
        let mut s = Saver::default();
        let marks = |s: &mut Saver, id, n: u32, playing| (0..n).filter(|_| step(s, id, playing).mark_before).count();
        assert_eq!(marks(&mut s, 1, 29, true), 0);
        assert_eq!(marks(&mut s, 1, 60, false), 0, "a pause doesn't count");
        assert_eq!(marks(&mut s, 1, 1, true), 1);
        assert_eq!(marks(&mut s, 1, 100, true), 0, "once per file");
        assert_eq!(marks(&mut s, 2, 29, true), 0, "another file starts over");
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
        let mp3 = dir.join("b.mp3");
        std::fs::write(&mp3, &file).unwrap();
        assert!(read_mp4_chapters(&mp3).is_empty(), "not even opened");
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
        for b in get_books(&db).unwrap() {
            let one = get_book(&b.key, &db).unwrap().unwrap();
            assert_eq!((one.key, one.tracks, one.listened_ms), (b.key, b.tracks, b.listened_ms), "the same one alone");
        }
        assert!(get_book("no such book", &db).unwrap().is_none());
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
