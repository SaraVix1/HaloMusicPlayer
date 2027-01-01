//! Music and the audiobook each keep their own place.
//!
//! `queue` (with `player.current_index` …) is always the queue of what is
//! active. While a book is active (`player.book` holds its key) the music queue
//! waits in `music_queue`, its place in `music.session`. A book needs no such
//! copy: its queue is its files, its place is `audiobook_state.last_track_id`
//! with that file's progress.
//!
//! Functions on `&Connection` run under the DB lock their caller holds.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::audio::{PlaybackStatus, PlayerHandle};
use crate::backend::Backend;
use crate::commands::audiobooks;
use crate::commands::player::{self, QueueTrack};
use halo_core::queue::{RepeatMode, ShuffleOrder};

const KEY_BOOK: &str = "player.book";
const KEY_MUSIC: &str = "music.session";

/// The waiting music queue's place and modes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Music {
    pub index: Option<i64>,
    /// The song at `index`, to notice when it was deleted meanwhile.
    pub track_id: Option<i64>,
    pub position_ms: i64,
    pub shuffle: bool,
    pub order: Option<ShuffleOrder>,
    pub repeat: String,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// The book whose files are the queue. `None`: the queue is music (also when
/// audiobooks were turned off meanwhile: its files are music then).
pub(crate) fn active_book(conn: &Connection) -> Option<String> {
    player::read_string(conn, KEY_BOOK)?;
    conn.query_row(
        "SELECT t.book_key FROM queue q JOIN tracks t ON t.id = q.track_id
         WHERE t.kind = 'audiobook' AND t.book_key IS NOT NULL LIMIT 1",
        [],
        |r| r.get(0),
    )
    .ok()
}

pub(crate) fn read_music(conn: &Connection) -> Music {
    player::read_string(conn, KEY_MUSIC).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

pub(crate) fn write_music(conn: &Connection, m: &Music) -> Result<(), String> {
    player::write_string(conn, KEY_MUSIC, &serde_json::to_string(m).map_err(|e| e.to_string())?)
}

/// Put the music queue aside and make `key` the active book. The caller fills
/// `queue` with the book's files next. A book already active: only the key changes.
pub(crate) fn begin_book(conn: &Connection, key: &str, position_ms: i64) -> Result<(), String> {
    if active_book(conn).is_none() {
        let index = player::read_int(conn, player::KEY_CURRENT_INDEX);
        let shuffle = player::shuffle_enabled(conn);
        let music = Music {
            index,
            track_id: index.and_then(|i| player::track_at_index(conn, i).ok().flatten()).map(|t| t.0),
            position_ms,
            shuffle,
            order: if shuffle { player::read_saved_shuffle(conn, player::queue_length(conn)?) } else { None },
            repeat: player::read_repeat(conn).as_str().to_string(),
        };
        let tx = conn.unchecked_transaction().map_err(err)?;
        tx.execute_batch(
            "DELETE FROM music_queue;
             INSERT INTO music_queue (track_id, position) SELECT track_id, position FROM queue;
             DELETE FROM queue;",
        )
        .map_err(err)?;
        write_music(&tx, &music)?;
        player::write_string(&tx, KEY_BOOK, key)?;
        tx.commit().map_err(err)?;
    }
    player::write_string(conn, KEY_BOOK, key)?;
    // A book plays its files once, in order.
    player::write_string(conn, player::KEY_SHUFFLE, "0")?;
    player::write_string(conn, player::KEY_REPEAT, RepeatMode::Off.as_str())
}

/// The modes music had, back in `player.*`; the waiting queue is given up
/// (other music replaces it).
pub(crate) fn end_book(conn: &Connection) -> Result<(), String> {
    if player::read_string(conn, KEY_BOOK).is_none() {
        return Ok(());
    }
    let m = read_music(conn);
    let tx = conn.unchecked_transaction().map_err(err)?;
    player::write_string(&tx, player::KEY_SHUFFLE, if m.shuffle { "1" } else { "0" })?;
    player::write_string(&tx, player::KEY_REPEAT, RepeatMode::parse(&m.repeat).as_str())?;
    player::delete_key(&tx, KEY_BOOK)?;
    player::delete_key(&tx, KEY_MUSIC)?;
    tx.execute("DELETE FROM music_queue", []).map_err(err)?;
    tx.commit().map_err(err)
}

/// Make the waiting music queue the active one again, at its place. The caller
/// drops the in-memory shuffle order and loads the song.
pub(crate) fn restore_music(conn: &Connection) -> Result<(), String> {
    let m = read_music(conn);
    // Songs may have been deleted meanwhile: renumber, and find the song by id.
    let rows: Vec<(i64, i64)> = {
        let mut stmt = conn.prepare("SELECT track_id, position FROM music_queue ORDER BY position").map_err(err)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let same = m.index.and_then(|i| rows.iter().position(|r| r.1 == i && Some(r.0) == m.track_id));
    let index = same.or_else(|| m.index.map(|i| (i.max(0) as usize).min(ids.len().saturating_sub(1))));
    player::replace_queue(conn, &ids)?;
    end_book(conn)?;
    match index.filter(|_| !ids.is_empty()) {
        Some(i) => player::write_string(conn, player::KEY_CURRENT_INDEX, &i.to_string())?,
        None => player::delete_key(conn, player::KEY_CURRENT_INDEX)?,
    }
    let position = if same.is_some() { m.position_ms.max(0) } else { 0 };
    player::write_string(conn, player::KEY_POSITION_MS, &position.to_string())?;
    match m.order.filter(|o| m.shuffle && o.is_consistent(ids.len() as i64)) {
        Some(order) => player::write_shuffle_order(conn, &order),
        None => player::delete_key(conn, player::KEY_SHUFFLE_ORDER),
    }
}

/// Add songs to the waiting music queue: after its current song (`next`) or at
/// the end. Returns the index of the first one.
pub(crate) fn add_to_music(conn: &Connection, ids: &[i64], next: bool) -> Result<i64, String> {
    let mut m = read_music(conn);
    let len = conn
        .query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM music_queue", [], |r| r.get::<_, i64>(0))
        .map_err(err)?;
    let at = if next { m.index.map_or(0, |i| (i + 1).min(len)) } else { len };
    let n = ids.len() as i64;
    let tx = conn.unchecked_transaction().map_err(err)?;
    tx.execute("UPDATE music_queue SET position = position + ?1 WHERE position >= ?2", params![n, at]).map_err(err)?;
    for (k, id) in ids.iter().enumerate() {
        tx.execute("INSERT INTO music_queue (track_id, position) VALUES (?1, ?2)", params![id, at + k as i64])
            .map_err(err)?;
    }
    if let Some(order) = m.order.as_mut() {
        if next {
            order.on_insert_next(at, n);
        } else {
            let mut rng = fastrand::Rng::new();
            (at..at + n).for_each(|i| order.on_insert(i, &mut rng));
        }
    }
    write_music(&tx, &m)?;
    tx.commit().map_err(err)?;
    Ok(at)
}

fn waiting_len(conn: &Connection) -> Result<i64, String> {
    conn.query_row("SELECT COUNT(*) FROM music_queue", [], |r| r.get(0)).map_err(err)
}

/// Shuffle for the waiting music.
pub(crate) fn shuffle_waiting(conn: &Connection, on: bool) -> Result<(), String> {
    let mut m = read_music(conn);
    m.shuffle = on;
    m.order = if on { Some(ShuffleOrder::new(waiting_len(conn)?, m.index.unwrap_or(0), &mut fastrand::Rng::new())) } else { None };
    write_music(conn, &m)
}

/// The waiting music's place, and its order while shuffle is on.
fn waiting_place(conn: &Connection) -> Result<(Music, i64), String> {
    let mut m = read_music(conn);
    let len = waiting_len(conn)?;
    m.index = m.index.filter(|i| (0..len).contains(i));
    m.order = m.order.filter(|o| m.shuffle && o.is_consistent(len));
    Ok((m, len))
}

fn waiting_next(conn: &Connection) -> Result<Vec<QueueTrack>, String> {
    let (m, len) = waiting_place(conn)?;
    let mut rows: Vec<Option<QueueTrack>> = player::queue_tracks(conn, "music_queue", None)?.into_iter().map(Some).collect();
    let next = player::up_next_indices(m.order.as_ref(), m.index, len).1;
    Ok(next.into_iter().filter_map(|i| rows.get_mut(i as usize).and_then(Option::take)).collect())
}

fn unqueue_waiting(conn: &Connection, entry: i64) -> Result<(), String> {
    let (mut m, _) = waiting_place(conn)?;
    let at: Option<i64> =
        conn.query_row("SELECT position FROM music_queue WHERE id = ?1", [entry], |r| r.get(0)).optional().map_err(err)?;
    let Some(at) = at else { return Ok(()) };
    let tx = conn.unchecked_transaction().map_err(err)?;
    tx.execute("DELETE FROM music_queue WHERE id = ?1", [entry]).map_err(err)?;
    tx.execute("UPDATE music_queue SET position = position - 1 WHERE position > ?1", [at]).map_err(err)?;
    if let Some(order) = m.order.as_mut() {
        order.on_remove(at);
    }
    m.index = m.index.map(|i| if at < i { i - 1 } else { i });
    write_music(&tx, &m)?;
    tx.commit().map_err(err)
}

fn move_waiting(conn: &Connection, from: usize, to: usize) -> Result<(), String> {
    let (mut m, len) = waiting_place(conn)?;
    if let (Some(order), Some(_)) = (m.order.as_mut(), m.index) {
        return if order.move_upcoming(from, to) { write_music(conn, &m) } else { Ok(()) };
    }
    let base = m.index.map_or(0, |i| i + 1);
    let (a, b) = (base + from as i64, base + to as i64);
    if a < len && b < len { player::move_queue_position(conn, "music_queue", a, b) } else { Ok(()) }
}

fn clear_waiting(conn: &Connection) -> Result<(), String> {
    let (mut m, _) = waiting_place(conn)?;
    let tx = conn.unchecked_transaction().map_err(err)?;
    tx.execute("DELETE FROM music_queue WHERE position != ?1", [m.index.unwrap_or(-1)]).map_err(err)?;
    tx.execute("UPDATE music_queue SET position = 0", []).map_err(err)?;
    m.order = (m.shuffle && m.index.is_some()).then(|| ShuffleOrder { order: vec![0], pos: 0 });
    m.index = m.index.map(|_| 0);
    write_music(&tx, &m)?;
    tx.commit().map_err(err)
}

// ── Commands ──────────────────────────────────────────────────────────────────

/// The music that waits while a book plays.
#[derive(Debug, Clone)]
pub struct WaitingMusic {
    pub track: Option<player::CurrentTrack>,
    pub position_ms: i64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
}

/// `None`: no book plays, the player has the music.
pub fn waiting_music(app: &Backend) -> Result<Option<WaitingMusic>, String> {
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    if active_book(&conn).is_none() {
        return Ok(None);
    }
    let (m, _) = waiting_place(&conn)?;
    let song = match m.index {
        Some(i) => player::queue_track(&conn, "music_queue", i)?,
        None => None,
    };
    Ok(Some(WaitingMusic {
        position_ms: if song.as_ref().map(|s| s.track_id) == m.track_id { m.position_ms.max(0) } else { 0 },
        track: song.and_then(|s| player::fetch_current_track(&conn, s.track_id)),
        shuffle: m.shuffle,
        repeat: RepeatMode::parse(&m.repeat),
    }))
}

/// Where the loaded queue goes on while the player is stopped (after a start).
pub fn saved_position(app: &Backend) -> Result<i64, String> {
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    Ok(player::read_int(&conn, player::KEY_POSITION_MS).unwrap_or(0).max(0))
}

/// The music's "Up next", also while it waits for a book.
pub fn music_up_next(app: &Backend) -> Result<Vec<QueueTrack>, String> {
    {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        if active_book(&conn).is_some() {
            return waiting_next(&conn);
        }
    }
    Ok(player::get_up_next(app)?.upcoming)
}

/// A change to the music's "Up next".
pub enum QueueEdit {
    /// `QueueTrack::queue_id`
    Remove(i64),
    /// Places in "Up next", from 0.
    Move(usize, usize),
    Clear,
}

pub fn edit_music(app: &Backend, edit: QueueEdit) -> Result<(), String> {
    {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        if active_book(&conn).is_some() {
            return match edit {
                QueueEdit::Remove(entry) => unqueue_waiting(&conn, entry),
                QueueEdit::Move(from, to) => move_waiting(&conn, from, to),
                QueueEdit::Clear => clear_waiting(&conn),
            };
        }
    }
    match edit {
        QueueEdit::Remove(entry) => player::remove_from_queue(app.clone(), entry),
        QueueEdit::Move(from, to) => player::move_up_next(app.clone(), from, to),
        QueueEdit::Clear => player::clear_up_next(app.clone()),
    }
}

/// A button of the music's own player: with a book playing, the music comes
/// back first, at its place. Did it have to?
pub fn take_over(app: &Backend) -> Result<bool, String> {
    let book = active_book(&*app.db().lock().map_err(|e| e.to_string())?).is_some();
    if book {
        back_to_music(app, None, true)?;
    }
    Ok(book)
}

/// Home's "Resume music": continue the music where it stopped. Music already
/// active: play / pause.
pub fn resume_music(app: &Backend) -> Result<(), String> {
    if take_over(app)? {
        return Ok(());
    }
    player::toggle_play_pause(app.clone())
}

fn in_queue(app: &Backend, track_id: i64) -> bool {
    app.db().lock().is_ok_and(|c| {
        c.query_row("SELECT EXISTS(SELECT 1 FROM queue WHERE track_id = ?1)", [track_id], |r| r.get(0)).unwrap_or(false)
    })
}

/// Home's "Resume audiobook": continue `key` where it stopped. Already active: play / pause.
pub fn resume_book(app: &Backend, key: String) -> Result<(), String> {
    let active = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        active_book(&conn)
    };
    // A song can't be in a book's queue, so this is really the book.
    let snap = app.player().snapshot();
    let loaded = snap.status != PlaybackStatus::Stopped && snap.track_id.is_some_and(|id| in_queue(app, id));
    if active.as_ref() == Some(&key) && loaded && !audiobooks::is_temporary() {
        return player::toggle_play_pause(app.clone());
    }
    audiobooks::play_book(app.clone(), key, None, None, audiobooks::Mode::Progress)
}

/// From the book to the waiting music queue: at its place, or at the start of
/// the song at `index`. `play: false` only switches (the player stops).
pub(crate) fn back_to_music(app: &Backend, index: Option<i64>, play: bool) -> Result<(), String> {
    let mut result = Ok(());
    {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        let handle = app.state::<PlayerHandle>();
        audiobooks::leave(&conn, handle);
        restore_music(&conn)?;
        player::forget_shuffle(app);
        if let Some(i) = index {
            if player::shuffle_enabled(&conn) {
                // `add_to_music` put it right after the current one.
                let len = player::queue_length(&conn)?;
                let mut order = player::load_shuffle(app, &conn, len, player::read_int(&conn, player::KEY_CURRENT_INDEX).unwrap_or(i));
                order.jump_to(i);
                player::commit_shuffle(app, &conn, &order)?;
            }
            player::write_string(&conn, player::KEY_CURRENT_INDEX, &i.to_string())?;
            player::write_string(&conn, player::KEY_POSITION_MS, "0")?;
        }
        if !play {
            handle.stop();
        } else if player::queue_length(&conn)? > 0 {
            // The queue is the music's now: a book must not play on under it.
            result = player::load_saved(handle, &conn).inspect_err(|_| handle.stop());
        }
    }
    player::emit_state(app);
    crate::scanner::purge_temporary(app);
    result
}

/// Audiobooks were turned off, or the active book's files are no longer one:
/// return to the music queue, stopped.
pub(crate) fn drop_lost_book(app: &Backend) {
    let lost = app
        .db()
        .lock()
        .is_ok_and(|conn| player::read_string(&conn, KEY_BOOK).is_some() && active_book(&conn).is_none());
    if lost {
        if let Err(e) = back_to_music(app, None, false) {
            eprintln!("returning to the music queue failed: {e}");
        }
    }
}

/// A book to resume on Home.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BookPlace {
    pub key: String,
    pub title: String,
    pub file: String,
    pub album_art_path: Option<String>,
}

/// What Home's resume cards show.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Sessions {
    pub music: Option<QueueTrack>,
    pub book: Option<BookPlace>,
}

pub fn get_sessions(app: &Backend) -> Result<Sessions, String> {
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    sessions(&conn)
}

fn sessions(conn: &Connection) -> Result<Sessions, String> {
    let (table, index) = if active_book(conn).is_some() {
        ("music_queue", read_music(conn).index)
    } else {
        ("queue", player::read_int(conn, player::KEY_CURRENT_INDEX))
    };
    Ok(Sessions { music: player::queue_track(conn, table, index.unwrap_or(0))?, book: book_place(conn)? })
}

/// The book listened to last, at the file it continues in. `None`: audiobooks
/// are off, none was started, or it is finished.
fn book_place(conn: &Connection) -> Result<Option<BookPlace>, String> {
    if !audiobooks::read_settings(conn).enabled {
        return Ok(None);
    }
    let active = active_book(conn);
    conn.query_row(
        "SELECT t.book_key, COALESCE(NULLIF(t.title, ''), replace(t.file_path, rtrim(t.file_path, replace(replace(t.file_path, '/', ''), '\\', '')), '')),
                COALESCE(t.album_art_path, (SELECT x.album_art_path FROM tracks x
                    WHERE x.kind = 'audiobook' AND x.book_key = t.book_key AND x.album_art_path IS NOT NULL LIMIT 1))
         FROM audiobook_state s JOIN tracks t ON t.id = s.last_track_id
         WHERE t.kind = 'audiobook' AND t.book_key = s.book_key
           AND EXISTS (SELECT 1 FROM tracks f LEFT JOIN audiobook_progress p ON p.track_id = f.id
                       WHERE f.kind = 'audiobook' AND f.book_key = s.book_key AND COALESCE(p.finished, 0) = 0)
         ORDER BY s.book_key IS ?1 DESC,
                  (SELECT MAX(p.updated_at) FROM audiobook_progress p JOIN tracks f ON f.id = p.track_id
                   WHERE f.book_key = s.book_key) DESC
         LIMIT 1",
        [active],
        |r| {
            let key: String = r.get(0)?;
            Ok(BookPlace {
                title: audiobooks::book_title(&key).to_string(),
                key,
                file: r.get(1)?,
                album_art_path: r.get(2)?,
            })
        },
    )
    .optional()
    .map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::player::{read_int, read_string, replace_queue, write_string};

    /// Songs 1–6 and the book files 11–13.
    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        for id in 1..=6 {
            conn.execute("INSERT INTO tracks (id, file_path, title) VALUES (?1, ?2, ?3)", params![id, format!("/m/{id}.mp3"), format!("Song {id}")]).unwrap();
        }
        for id in 11..=13 {
            conn.execute("INSERT INTO tracks (id, file_path, title, album_name, duration_ms) VALUES (?1, ?2, ?3, 'Dune', 600000)", params![id, format!("/b/Dune/{id}.m4b"), format!("Part {id}")]).unwrap();
        }
        audiobooks::reclassify(&conn).unwrap();
        conn
    }

    fn ids(conn: &Connection, table: &str) -> Vec<i64> {
        let mut st = conn.prepare(&format!("SELECT track_id FROM {table} ORDER BY position")).unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    /// Music 1–5 at song 3 (index 2), then the book.
    fn start_book(conn: &Connection) {
        replace_queue(conn, &[1, 2, 3, 4, 5]).unwrap();
        write_string(conn, player::KEY_CURRENT_INDEX, "2").unwrap();
        begin_book(conn, "/b/Dune", 61_000).unwrap();
        replace_queue(conn, &[11, 12, 13]).unwrap();
        write_string(conn, player::KEY_CURRENT_INDEX, "1").unwrap();
    }

    /// Upgrading a library from before 024 with a book in the queue.
    #[test]
    fn migration_recognises_a_book_that_was_playing() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute_batch(
            "DROP TABLE music_queue;
             INSERT INTO tracks (id, file_path, kind, book_key) VALUES (1, '/b/1.mp3', 'audiobook', '/b'), (2, '/b/2.mp3', 'audiobook', '/b');
             INSERT INTO queue (track_id, position) VALUES (1, 0), (2, 1);
             INSERT OR REPLACE INTO app_state (key, value) VALUES ('player.current_index', '1');
             INSERT INTO audiobook_progress (track_id, position_ms, finished) VALUES (1, 599000, 1), (2, 40000, 0);
             PRAGMA user_version = 23;",
        )
        .unwrap();
        crate::db::migrations::run(&conn).unwrap();
        assert_eq!(active_book(&conn).as_deref(), Some("/b"));
        let place = |id: i64| -> (i64, bool) {
            conn.query_row("SELECT position_ms, finished FROM audiobook_progress WHERE track_id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
        };
        assert_eq!((place(1), place(2)), ((0, true), (40_000, false)));
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM music_queue", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn a_book_puts_the_music_aside_and_back() {
        let conn = db();
        write_string(&conn, player::KEY_REPEAT, "one").unwrap();
        assert_eq!(active_book(&conn), None);
        start_book(&conn);
        assert_eq!(active_book(&conn).as_deref(), Some("/b/Dune"));
        assert_eq!(read_string(&conn, player::KEY_REPEAT).as_deref(), Some("off"), "a book doesn't repeat");
        assert_eq!(ids(&conn, "music_queue"), [1, 2, 3, 4, 5]);

        // Another book: the music stays as it was.
        begin_book(&conn, "/b/Other", 5).unwrap();
        assert_eq!(ids(&conn, "music_queue"), [1, 2, 3, 4, 5]);
        assert_eq!(read_music(&conn).position_ms, 61_000);

        restore_music(&conn).unwrap();
        assert_eq!(active_book(&conn), None);
        assert_eq!(ids(&conn, "queue"), [1, 2, 3, 4, 5]);
        assert_eq!(ids(&conn, "music_queue"), [0i64; 0]);
        assert_eq!(read_int(&conn, player::KEY_CURRENT_INDEX), Some(2));
        assert_eq!(read_int(&conn, player::KEY_POSITION_MS), Some(61_000));
        assert_eq!(read_string(&conn, player::KEY_REPEAT).as_deref(), Some("one"));
    }

    #[test]
    fn the_shuffle_order_comes_back() {
        let conn = db();
        let order = ShuffleOrder { order: vec![4, 2, 0, 1, 3], pos: 1 };
        replace_queue(&conn, &[1, 2, 3, 4, 5]).unwrap();
        write_string(&conn, player::KEY_CURRENT_INDEX, "2").unwrap();
        write_string(&conn, player::KEY_SHUFFLE, "1").unwrap();
        player::write_shuffle_order(&conn, &order).unwrap();
        begin_book(&conn, "/b/Dune", 0).unwrap();
        assert!(!player::shuffle_enabled(&conn));
        replace_queue(&conn, &[11, 12, 13]).unwrap();
        // "Play next" lands after the current song in the shuffle order too.
        assert_eq!(add_to_music(&conn, &[6], true).unwrap(), 3);
        restore_music(&conn).unwrap();
        assert!(player::shuffle_enabled(&conn));
        assert_eq!(ids(&conn, "queue"), [1, 2, 3, 6, 4, 5]);
        let back = player::read_saved_shuffle(&conn, 6).unwrap();
        assert_eq!((back.current(), back.upcoming()[0]), (Some(2), 3));
    }

    #[test]
    fn songs_added_during_a_book_go_to_the_music() {
        let conn = db();
        start_book(&conn);
        assert_eq!(add_to_music(&conn, &[6], true).unwrap(), 3);
        assert_eq!(add_to_music(&conn, &[1, 2], false).unwrap(), 6);
        assert_eq!(ids(&conn, "music_queue"), [1, 2, 3, 6, 4, 5, 1, 2]);
        assert_eq!(ids(&conn, "queue"), [11, 12, 13], "the book is untouched");
    }

    #[test]
    fn songs_deleted_during_a_book() {
        let conn = db();
        start_book(&conn);
        // One before the current song: same song, new index.
        conn.execute("DELETE FROM tracks WHERE id = 1", []).unwrap();
        restore_music(&conn).unwrap();
        assert_eq!(ids(&conn, "queue"), [2, 3, 4, 5]);
        assert_eq!(read_int(&conn, player::KEY_CURRENT_INDEX), Some(1));
        assert_eq!(read_int(&conn, player::KEY_POSITION_MS), Some(61_000));
        // The current song itself: the next one, from its start.
        begin_book(&conn, "/b/Dune", 9_000).unwrap();
        conn.execute("DELETE FROM tracks WHERE id = 3", []).unwrap();
        restore_music(&conn).unwrap();
        assert_eq!(ids(&conn, "queue"), [2, 4, 5]);
        assert_eq!(read_int(&conn, player::KEY_CURRENT_INDEX), Some(1));
        assert_eq!(read_int(&conn, player::KEY_POSITION_MS), Some(0));
    }

    #[test]
    fn no_music_before_the_book() {
        let conn = db();
        begin_book(&conn, "/b/Dune", 0).unwrap();
        replace_queue(&conn, &[11, 12, 13]).unwrap();
        write_string(&conn, player::KEY_CURRENT_INDEX, "0").unwrap();
        assert!(sessions(&conn).unwrap().music.is_none());
        restore_music(&conn).unwrap();
        assert_eq!(read_int(&conn, player::KEY_CURRENT_INDEX), None);
        assert_eq!(player::queue_length(&conn).unwrap(), 0);
    }

    #[test]
    fn home_shows_what_can_be_resumed() {
        let conn = db();
        let s = sessions(&conn).unwrap();
        assert!(s.music.is_none() && s.book.is_none(), "nothing was played yet");
        start_book(&conn);
        assert!(sessions(&conn).unwrap().book.is_none(), "not started");
        audiobooks::set_last(&conn, 12).unwrap();
        let s = sessions(&conn).unwrap();
        assert_eq!(s.music.unwrap().track_id, 3);
        let b = s.book.unwrap();
        assert_eq!((b.key.as_str(), b.title.as_str(), b.file.as_str()), ("/b/Dune", "Dune", "Part 12"));
        // Turned off: no book card.
        write_string(&conn, audiobooks::ENABLED_PREF, "false").unwrap();
        assert!(sessions(&conn).unwrap().book.is_none());
        // Its files are music now, so the queue counts as music.
        audiobooks::reclassify(&conn).unwrap();
        assert_eq!(active_book(&conn), None);
    }

    #[test]
    fn waiting_songs_are_not_purged() {
        let conn = db();
        start_book(&conn);
        conn.execute("UPDATE tracks SET kind = 'temp' WHERE id IN (4, 6)", []).unwrap();
        conn.execute("UPDATE tracks SET kind = 'missing', missing_since = 0 WHERE id = 5", []).unwrap();
        assert_eq!(crate::scanner::temporary::purge_temp(&conn, None).unwrap(), 1, "only 6, which waits nowhere");
        assert_eq!(crate::scanner::reconcile::purge_missing(&conn, 0).unwrap(), 0);
        assert_eq!(ids(&conn, "music_queue"), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn the_waiting_queue_can_be_edited() {
        let conn = db();
        start_book(&conn);
        let next = |c: &Connection| waiting_next(c).unwrap().iter().map(|t| t.track_id).collect::<Vec<_>>();
        let entry = |c: &Connection, song: i64| c.query_row("SELECT id FROM music_queue WHERE track_id = ?1", [song], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(next(&conn), [4, 5], "music 1-5, at song 3");
        add_to_music(&conn, &[6], false).unwrap();
        move_waiting(&conn, 2, 0).unwrap();
        assert_eq!(next(&conn), [6, 4, 5]);
        unqueue_waiting(&conn, entry(&conn, 1)).unwrap();
        assert_eq!((next(&conn), read_music(&conn).index), (vec![6, 4, 5], Some(1)));
        // Shuffled: the order moves, not the queue.
        shuffle_waiting(&conn, true).unwrap();
        let order = next(&conn);
        assert_eq!(order.len(), 4);
        move_waiting(&conn, 0, 1).unwrap();
        assert_eq!(next(&conn)[..2], [order[1], order[0]]);
        unqueue_waiting(&conn, entry(&conn, order[0])).unwrap();
        assert!(!next(&conn).contains(&order[0]) && next(&conn).len() == 3);
        clear_waiting(&conn).unwrap();
        assert!(next(&conn).is_empty());
        assert_eq!(ids(&conn, "queue"), [11, 12, 13], "the book is untouched");
        restore_music(&conn).unwrap();
        assert_eq!((ids(&conn, "queue"), read_int(&conn, player::KEY_CURRENT_INDEX)), (vec![3], Some(0)));
        assert_eq!(read_int(&conn, player::KEY_POSITION_MS), Some(61_000));
    }
}
