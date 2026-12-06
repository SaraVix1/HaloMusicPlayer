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
use std::collections::HashMap;
use std::sync::Mutex;

use crate::backend::{Backend, BackendEvent};
use crate::commands::library::{norm_path, track_row, Track, TRACK_COLUMNS};

pub const ENABLED_PREF: &str = "audiobooks.enabled";
pub const FOLDERS_PREF: &str = "audiobooks.folders";
pub const SKIP_BACK_PREF: &str = "audiobooks.skip_back";
pub const SKIP_FORWARD_PREF: &str = "audiobooks.skip_forward";
pub const REWIND_PREF: &str = "audiobooks.rewind";

/// Defaults: the usual audiobook skip lengths, and a few seconds of
/// re-listening when you resume.
pub const DEFAULT_SKIP_BACK_S: i64 = 15;
pub const DEFAULT_SKIP_FORWARD_S: i64 = 30;
pub const DEFAULT_REWIND_S: i64 = 3;

/// Genre names (lower-case) that mark a book.
const GENRES: [&str; 5] = ["audiobook", "audiobooks", "audio book", "spoken word", "spokenword"];

/// A file this close to its end counts as finished (seconds of credits, a
/// closing jingle …).
const FINISHED_TAIL_MS: i64 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
            let book = settings.enabled && is_audiobook(path, genres.get(id).unwrap_or(&no_genres), &settings.folders);
            let want = if book { "audiobook" } else { "music" };
            (want != kind).then_some((*id, want))
        })
        .collect();

    if changes.is_empty() {
        return Ok(0);
    }
    let tx = conn.unchecked_transaction().map_err(err)?;
    {
        let mut update = tx.prepare("UPDATE tracks SET kind = ?2 WHERE id = ?1").map_err(err)?;
        for (id, kind) in &changes {
            update.execute(params![id, kind]).map_err(err)?;
        }
    }
    tx.commit().map_err(err)?;
    Ok(changes.len())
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
        reclassify(&conn)?;
        read_settings(&conn)
    };
    app.emit(BackendEvent::LibraryChanged);
    Ok(settings)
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

// ── Books ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Book {
    /// Album name (or the title of a single-file book).
    pub key: String,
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
}

const BOOK_KEY: &str = "COALESCE(NULLIF(t.album_name, ''), t.title, '')";

/// Every book, most recently listened first, then by name.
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
                 WHERE t2.kind = 'audiobook' AND COALESCE(NULLIF(t2.album_name, ''), t2.title, '') = {BOOK_KEY}
                   AND t2.album_art_path IS NOT NULL LIMIT 1),
                (SELECT GROUP_CONCAT(name, ', ') FROM (
                   SELECT DISTINCT aa.name AS name FROM tracks t3
                   JOIN track_album_artists taa ON taa.track_id = t3.id
                   JOIN album_artists aa ON aa.id = taa.album_artist_id
                   WHERE t3.kind = 'audiobook' AND COALESCE(NULLIF(t3.album_name, ''), t3.title, '') = {BOOK_KEY}
                   ORDER BY aa.name COLLATE NOCASE)),
                (SELECT GROUP_CONCAT(name, ', ') FROM (
                   SELECT DISTINCT a.name AS name FROM tracks t4
                   JOIN track_artists ta ON ta.track_id = t4.id
                   JOIN artists a ON a.id = ta.artist_id
                   WHERE t4.kind = 'audiobook' AND COALESCE(NULLIF(t4.album_name, ''), t4.title, '') = {BOOK_KEY}
                   ORDER BY a.name COLLATE NOCASE)),
                (SELECT s.last_track_id FROM audiobook_state s WHERE s.book_key = {BOOK_KEY})
         FROM tracks t
         LEFT JOIN audiobook_progress p ON p.track_id = t.id
         WHERE t.kind = 'audiobook'
         GROUP BY book
         ORDER BY MAX(p.updated_at) IS NULL, MAX(p.updated_at) DESC, book COLLATE NOCASE"
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            let album_artists: Option<String> = r.get(7)?;
            let artists: Option<String> = r.get(8)?;
            Ok(Book {
                key: r.get(0)?,
                tracks: r.get(1)?,
                duration_ms: r.get(2)?,
                listened_ms: r.get(3)?,
                finished_tracks: r.get(4)?,
                last_listened_at: r.get(5)?,
                album_art_path: r.get(6)?,
                author: album_artists.or(artists).unwrap_or_default(),
                resume_track_id: r.get(9)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// The files of a book in play order (disc, track number, then file name).
pub fn get_book_tracks(key: String, db: &Mutex<Connection>) -> Result<Vec<Track>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let sql = format!(
        "SELECT {TRACK_COLUMNS} FROM tracks t
         WHERE t.kind = 'audiobook' AND {BOOK_KEY} = ?1
         ORDER BY COALESCE(t.disc_number, 0), COALESCE(t.track_number, 0), t.file_path COLLATE NOCASE"
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt.query_map([key], track_row).map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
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
pub fn play_book(app: Backend, key: String, from: Option<i64>) -> Result<(), String> {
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
    let (index, pos) = resume_point(&ids, &progress, last, from, rewind);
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
        assert_eq!(books[0].key, "Dune");
        assert_eq!(get_book_tracks("Dune".into(), &db).unwrap().len(), 1);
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
        assert_eq!((st.enabled, st.skip_back_s, st.skip_forward_s, st.rewind_s), (true, 15, 30, 3));
        let db = Mutex::new(conn);
        assert_eq!(set_seconds(SKIP_BACK_PREF, 10, &db).unwrap().skip_back_s, 10);
        assert_eq!(set_seconds(SKIP_FORWARD_PREF, 9999, &db).unwrap().skip_forward_s, 600);
        assert!(set_seconds("audiobooks.enabled", 1, &db).is_err());
        write_pref(&db.lock().unwrap(), REWIND_PREF, "abc").unwrap();
        assert_eq!(get_settings(&db).unwrap().rewind_s, 3, "junk falls back to the default");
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
        reset_book("Dune".into(), &db).unwrap();
        let b = &get_books(&db).unwrap()[0];
        assert_eq!((b.listened_ms, b.resume_track_id, b.last_listened_at.clone()), (0, None, None));
    }
}
