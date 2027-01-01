//! Songs played from outside the library are temporary.
//!
//! "Open with Halo", a drop with "Play now" / "Add to queue": the file needs a
//! database row to be queued and played, but it is not added to the library. The
//! row gets `kind = 'temp'`, which every music view already ignores (they filter
//! on `kind = 'music'`, see HAZARDS), and is deleted again when it is no longer in
//! the queue or a playlist. A temporary song stays in a playlist it was added to
//! (hidden from the library, shown in the playlist). Scanning a folder that
//! contains the file — or "Add to library" — turns the same row into a normal song, keeping its
//! rating and play count.

use rusqlite::{params, Connection};

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// A just-imported song that is in no library folder becomes temporary.
/// Songs inside a library folder (`folder_id` set) are left alone. Returns
/// whether the song was changed.
pub fn mark_temporary(conn: &Connection, track_id: i64) -> Result<bool, String> {
    let n = conn
        .execute(
            "UPDATE tracks SET kind = 'temp' WHERE id = ?1 AND folder_id IS NULL AND kind IN ('music', 'audiobook')",
            [track_id],
        )
        .map_err(err)?;
    Ok(n > 0)
}

/// "Add to library" for a song that is temporary (or hidden as missing).
pub fn promote(conn: &Connection, track_id: i64) -> Result<bool, String> {
    let n = conn
        .execute(
            "UPDATE tracks SET kind = 'music', missing_since = NULL WHERE id = ?1 AND kind IN ('temp', 'missing')",
            [track_id],
        )
        .map_err(err)?;
    Ok(n > 0)
}

/// Delete temporary songs nobody needs: not in the queue, not in a playlist, and
/// not the one playing now. Returns how many were deleted.
pub fn purge_temp(conn: &Connection, playing: Option<i64>) -> Result<usize, String> {
    let gone = conn.execute(
        "DELETE FROM tracks
         WHERE kind = 'temp'
           AND id IS NOT ?1
           AND id NOT IN (SELECT track_id FROM queue)
           AND id NOT IN (SELECT track_id FROM music_queue)
           AND id NOT IN (SELECT track_id FROM playlist_tracks)",
        params![playing],
    )
    .map_err(err)?;
    if let Some(dir) = super::copies::place() {
        super::copies::sweep(conn, dir)?;
    }
    Ok(gone)
}

/// One-off, when upgrading: songs that an older Halo added by opening / dropping
/// loose files (no library folder, in no playlist) become temporary.
pub fn convert_loose_songs(conn: &Connection) -> Result<usize, String> {
    conn.execute(
        "UPDATE tracks SET kind = 'temp'
         WHERE folder_id IS NULL AND kind IN ('music', 'audiobook')
           AND id NOT IN (SELECT track_id FROM playlist_tracks)",
        [],
    )
    .map_err(err)
}

/// How many temporary songs there are.
pub fn temp_count(conn: &Connection) -> Result<i64, String> {
    conn.query_row("SELECT COUNT(*) FROM tracks WHERE kind = 'temp'", [], |r| r.get(0)).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute("INSERT INTO folders (id, path) VALUES (1, '/lib')", []).unwrap();
        // 1 in the library, 2 and 3 loose, 4 loose audiobook.
        for (id, folder, kind) in [(1, Some(1), "music"), (2, None, "music"), (3, None, "music"), (4, None, "audiobook")] {
            conn.execute(
                "INSERT INTO tracks (id, file_path, title, folder_id, kind, play_count) VALUES (?1, ?2, 't', ?3, ?4, 3)",
                params![id, format!("/x/{id}.mp3"), folder, kind],
            )
            .unwrap();
        }
        conn
    }

    fn kind(conn: &Connection, id: i64) -> String {
        conn.query_row("SELECT kind FROM tracks WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn only_songs_outside_the_library_become_temporary() {
        let conn = db();
        assert!(!mark_temporary(&conn, 1).unwrap(), "a library song stays");
        assert!(mark_temporary(&conn, 2).unwrap());
        assert!(!mark_temporary(&conn, 2).unwrap(), "already temporary");
        assert_eq!((kind(&conn, 1), kind(&conn, 2)), ("music".into(), "temp".into()));
        assert_eq!(temp_count(&conn).unwrap(), 1);
    }

    #[test]
    fn promoting_keeps_the_row_and_its_stats() {
        let conn = db();
        mark_temporary(&conn, 2).unwrap();
        assert!(promote(&conn, 2).unwrap());
        assert_eq!(kind(&conn, 2), "music");
        let plays: i64 = conn.query_row("SELECT play_count FROM tracks WHERE id = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(plays, 3);
        assert!(!promote(&conn, 1).unwrap(), "a normal song is not 'promoted'");
    }

    #[test]
    fn purge_keeps_queued_playlisted_and_playing_songs() {
        let conn = db();
        for id in [2, 3, 4] {
            mark_temporary(&conn, id).unwrap();
        }
        conn.execute("INSERT INTO tracks (id, file_path, title, kind) VALUES (5, '/x/5.mp3', 't', 'temp')", []).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path, title, kind) VALUES (6, '/x/6.mp3', 't', 'temp')", []).unwrap();
        conn.execute("INSERT INTO queue (position, track_id) VALUES (0, 2)", []).unwrap();
        conn.execute("INSERT INTO playlists (id, name) VALUES (1, 'P')", []).unwrap();
        conn.execute("INSERT INTO playlist_tracks (playlist_id, track_id, position) VALUES (1, 3, 0)", []).unwrap();
        // 2 queued, 3 in a playlist, 4 playing now → kept; 5, 6 deleted.
        assert_eq!(purge_temp(&conn, Some(4)).unwrap(), 2);
        let ids: Vec<i64> = conn.prepare("SELECT id FROM tracks ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(ids, vec![1, 2, 3, 4]);
        // Once nothing plays and the queue is empty, only the playlisted one stays.
        conn.execute("DELETE FROM queue", []).unwrap();
        assert_eq!(purge_temp(&conn, None).unwrap(), 2);
        let ids: Vec<i64> = conn.prepare("SELECT id FROM tracks ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(ids, vec![1, 3]);
        assert_eq!(kind(&conn, 3), "temp");
    }

    #[test]
    fn music_views_do_not_see_temporary_songs() {
        use crate::commands::library;
        let conn = db();
        mark_temporary(&conn, 2).unwrap();
        mark_temporary(&conn, 3).unwrap();
        let db = std::sync::Mutex::new(conn);
        let tracks = library::get_tracks(library::TracksQuery::default(), &db).unwrap();
        assert_eq!(tracks.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1]);
        assert_eq!(library::track_count(&db).unwrap(), 1);
    }

    #[test]
    fn upgrading_turns_loose_songs_temporary_except_playlisted_ones() {
        let conn = db();
        conn.execute("INSERT INTO playlists (id, name) VALUES (1, 'P')", []).unwrap();
        conn.execute("INSERT INTO playlist_tracks (playlist_id, track_id, position) VALUES (1, 3, 0)", []).unwrap();
        assert_eq!(convert_loose_songs(&conn).unwrap(), 2); // 2 and 4
        assert_eq!(
            (kind(&conn, 1), kind(&conn, 2), kind(&conn, 3), kind(&conn, 4)),
            ("music".into(), "temp".into(), "music".into(), "temp".into())
        );
    }
}
