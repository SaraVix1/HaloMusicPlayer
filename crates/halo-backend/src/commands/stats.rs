use rusqlite::Connection;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use crate::backend::{Backend, BackendEvent};

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Increment play_count and set last_played_at. Called when a track ends
/// naturally or when the user skips past the scrobble threshold.
pub fn record_play(conn: &Connection, track_id: i64) {
    let now = now_unix();
    let _ = conn.execute(
        "UPDATE tracks SET play_count = play_count + 1, last_played_at = ?1 WHERE id = ?2",
        rusqlite::params![now, track_id],
    );
    // A song played from outside the library counts towards "add this folder?".
    let temp: Option<String> = conn
        .query_row("SELECT file_path FROM tracks WHERE id = ?1 AND kind = 'temp'", [track_id], |r| r.get(0))
        .ok();
    if let Some(path) = temp {
        crate::scanner::suggestions::record_play(conn, &path);
    }
}

/// Increment skip_count. Called when the user skips before the play threshold.
pub fn record_skip(conn: &Connection, track_id: i64) {
    let _ = conn.execute(
        "UPDATE tracks SET skip_count = skip_count + 1 WHERE id = ?1",
        rusqlite::params![track_id],
    );
}


pub fn set_rating(app: Backend, track_id: i64, rating: i64) -> Result<(), String> {
    set_ratings(&app, &[track_id], rating)
}

/// The same rating for all of them, in one go.
pub fn set_ratings(app: &Backend, track_ids: &[i64], rating: i64) -> Result<(), String> {
    if !(0..=5).contains(&rating) {
        return Err("rating must be 0–5".into());
    }
    {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        for id in track_ids {
            tx.execute("UPDATE tracks SET rating = ?1 WHERE id = ?2", rusqlite::params![rating, id]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
    }
    // Notify all windows so now-playing rating updates immediately.
    for &track_id in track_ids {
        app.emit(BackendEvent::RatingChanged { track_id, rating });
    }
    Ok(())
}

pub fn reset_all_stats(db: &Mutex<Connection>) -> Result<(), String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE tracks SET play_count = 0, skip_count = 0, last_played_at = NULL, rating = 0",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reset_clears_every_song_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("halo-stats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::db::open(dir).unwrap();
        conn.execute_batch(
            "INSERT INTO tracks (id, file_path, title, play_count, skip_count, last_played_at, rating)
             VALUES (1, '/a', 'A', 3, 1, 1700000000, 5), (2, '/b', 'B', 0, 2, NULL, 0)",
        )
        .unwrap();
        let db = Mutex::new(conn);
        reset_all_stats(&db).unwrap();
        let conn = db.lock().unwrap();
        let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM tracks WHERE play_count = 0 AND skip_count = 0 AND last_played_at IS NULL AND rating = 0"), 2);
        assert_eq!(count("SELECT COUNT(*) FROM tracks WHERE title IN ('A', 'B')"), 2);
    }
}
