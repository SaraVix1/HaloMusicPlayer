//! The gentle "add this folder to your library?" nudge.
//!
//! Playing songs from outside the library (they are temporary, see `temporary`)
//! is counted per folder. The nudge shows on Home — never as a pop-up and never
//! on the first song: after [`SESSION_PLAYS`] plays from one folder, or at the
//! next launch once there was at least [`LAUNCH_PLAYS`]. "Not now" snoozes the
//! folder for [`SNOOZE_DAYS`] days, "Never" stops asking about it; adding the
//! folder (or the folder becoming part of the library some other way) ends it.

use rusqlite::{params, Connection};
use std::path::Path;

/// Plays from one folder before the nudge shows during a session.
pub const SESSION_PLAYS: i64 = 3;
/// … and at launch (the songs were played in an earlier session).
pub const LAUNCH_PLAYS: i64 = 1;
pub const SNOOZE_DAYS: i64 = 7;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub folder: String,
    pub plays: i64,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// The folder a file is in (`/a/b/c.mp3` → `/a/b`), for either separator.
pub fn parent_dir(path: &str) -> Option<String> {
    let cut = path.rfind(['/', '\\'])?;
    let dir = &path[..cut];
    (!dir.is_empty()).then(|| dir.to_string())
}

fn same_or_inside(path: &str, root: &str) -> bool {
    let norm = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_string();
    let (p, r) = (norm(path), norm(root));
    if r.is_empty() {
        return false;
    }
    let (p, r) = if cfg!(windows) { (p.to_lowercase(), r.to_lowercase()) } else { (p, r) };
    p == r || p.starts_with(&format!("{r}/"))
}

/// A temporary song was played: count it for its folder (unless that folder is muted).
pub fn record_play(conn: &Connection, file_path: &str) {
    // (Halo's own copy is in no folder of yours.)
    let Some(dir) = parent_dir(file_path).filter(|_| !super::copies::is_copy(file_path)) else { return };
    let _ = conn.execute(
        "INSERT INTO folder_suggestions (folder, plays) VALUES (?1, 1)
         ON CONFLICT(folder) DO UPDATE SET plays = plays + 1",
        [dir],
    );
}

/// On upgrade: songs older versions added without a folder count as plays, so
/// the nudge shows for their folder at the first launch.
pub fn seed_from_temp(conn: &Connection) -> Result<usize, String> {
    let paths: Vec<String> = {
        let mut st = conn.prepare("SELECT file_path FROM tracks WHERE kind = 'temp'").map_err(err)?;
        let rows = st.query_map([], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let n = paths.len();
    for p in paths {
        record_play(conn, &p);
    }
    Ok(n)
}

/// The folder to suggest now, if any: the most-played eligible one that still
/// exists and isn't already inside the library. `at_launch` uses the lower threshold.
pub fn get(conn: &Connection, at_launch: bool) -> Result<Option<Suggestion>, String> {
    let need = if at_launch { LAUNCH_PLAYS } else { SESSION_PLAYS };
    let managed: Vec<String> = {
        let mut st = conn.prepare("SELECT path FROM folders").map_err(err)?;
        let rows = st.query_map([], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let rows: Vec<(String, i64)> = {
        let mut st = conn
            .prepare(
                "SELECT folder, plays FROM folder_suggestions
                 WHERE plays >= ?1
                   AND (state = 'new' OR (state = 'snoozed' AND COALESCE(snooze_until, 0) <= CAST(strftime('%s', 'now') AS INTEGER)))
                 ORDER BY plays DESC, folder",
            )
            .map_err(err)?;
        let rows = st.query_map([need], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (folder, plays) in rows {
        if managed.iter().any(|m| same_or_inside(&folder, m)) {
            // The folder is in the library now: nothing left to suggest.
            let _ = conn.execute("DELETE FROM folder_suggestions WHERE folder = ?1", [&folder]);
            continue;
        }
        if !Path::new(&folder).is_dir() {
            continue; // not mounted (or gone): don't offer it
        }
        return Ok(Some(Suggestion { folder, plays }));
    }
    Ok(None)
}

/// "Not now": ask again in a week, after more plays.
pub fn snooze(conn: &Connection, folder: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE folder_suggestions SET state = 'snoozed', plays = 0,
                snooze_until = CAST(strftime('%s', 'now') AS INTEGER) + ?2 * 86400
         WHERE folder = ?1",
        params![folder, SNOOZE_DAYS],
    )
    .map_err(err)?;
    Ok(())
}

/// "Never for this folder".
pub fn never(conn: &Connection, folder: &str) -> Result<(), String> {
    conn.execute("UPDATE folder_suggestions SET state = 'never' WHERE folder = ?1", [folder]).map_err(err)?;
    Ok(())
}

/// The folder was added to the library.
pub fn done(conn: &Connection, folder: &str) -> Result<(), String> {
    conn.execute("DELETE FROM folder_suggestions WHERE folder = ?1", [folder]).map_err(err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn
    }

    /// A real folder (suggestions only offer folders that exist).
    fn dir(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("halo-sugg-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().to_string()
    }

    fn play(conn: &Connection, folder: &str, n: usize) {
        for i in 0..n {
            record_play(conn, &format!("{folder}/song{i}.mp3"));
        }
    }

    #[test]
    fn parent_dirs() {
        assert_eq!(parent_dir("/a/b/c.mp3").as_deref(), Some("/a/b"));
        assert_eq!(parent_dir("C:\\Music\\x\\c.mp3").as_deref(), Some("C:\\Music\\x"));
        assert_eq!(parent_dir("c.mp3"), None);
        assert_eq!(parent_dir("/c.mp3"), None);
    }

    #[test]
    fn nothing_on_the_first_songs_then_after_three() {
        let conn = db();
        let f = dir("three");
        play(&conn, &f, 1);
        assert_eq!(get(&conn, false).unwrap(), None);
        play(&conn, &f, 1);
        assert_eq!(get(&conn, false).unwrap(), None);
        play(&conn, &f, 1);
        assert_eq!(get(&conn, false).unwrap(), Some(Suggestion { folder: f.clone(), plays: 3 }));
        std::fs::remove_dir_all(&f).ok();
    }

    #[test]
    fn at_launch_one_earlier_play_is_enough() {
        let conn = db();
        let f = dir("launch");
        play(&conn, &f, 1);
        assert_eq!(get(&conn, false).unwrap(), None);
        assert_eq!(get(&conn, true).unwrap().map(|s| s.folder), Some(f.clone()));
        std::fs::remove_dir_all(&f).ok();
    }

    #[test]
    fn not_now_snoozes_and_never_stops_asking() {
        let conn = db();
        let (a, b) = (dir("snooze-a"), dir("snooze-b"));
        play(&conn, &a, 4);
        play(&conn, &b, 4);
        snooze(&conn, &a).unwrap();
        never(&conn, &b).unwrap();
        assert_eq!(get(&conn, true).unwrap(), None, "snoozed and muted");
        // The snooze runs out: the folder can come back once it has plays again.
        conn.execute("UPDATE folder_suggestions SET snooze_until = 1 WHERE folder = ?1", [&a]).unwrap();
        assert_eq!(get(&conn, true).unwrap(), None, "plays were reset to 0");
        play(&conn, &a, 1);
        assert_eq!(get(&conn, true).unwrap().map(|s| s.folder), Some(a.clone()));
        // Muted folders stay muted however much is played from them.
        play(&conn, &b, 10);
        assert_ne!(get(&conn, true).unwrap().map(|s| s.folder), Some(b.clone()));
        std::fs::remove_dir_all(&a).ok();
        std::fs::remove_dir_all(&b).ok();
    }

    #[test]
    fn the_most_played_folder_wins_and_library_folders_are_dropped() {
        let conn = db();
        let (a, b) = (dir("win-a"), dir("win-b"));
        play(&conn, &a, 3);
        play(&conn, &b, 5);
        assert_eq!(get(&conn, false).unwrap().map(|s| s.folder), Some(b.clone()));
        // b is added to the library: it (and anything inside it) is never suggested again.
        conn.execute("INSERT INTO folders (path) VALUES (?1)", [&b]).unwrap();
        assert_eq!(get(&conn, false).unwrap().map(|s| s.folder), Some(a.clone()));
        let left: i64 = conn.query_row("SELECT COUNT(*) FROM folder_suggestions WHERE folder = ?1", [&b], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
        done(&conn, &a).unwrap();
        assert_eq!(get(&conn, false).unwrap(), None);
        std::fs::remove_dir_all(&a).ok();
        std::fs::remove_dir_all(&b).ok();
    }

    #[test]
    fn a_folder_that_is_gone_is_not_offered() {
        let conn = db();
        let f = std::env::temp_dir().join("halo-sugg-definitely-gone").to_string_lossy().to_string();
        play(&conn, &f, 5);
        assert_eq!(get(&conn, true).unwrap(), None);
    }

    #[test]
    fn upgrade_seeds_plays_from_loose_songs() {
        let conn = db();
        let f = dir("seed");
        for i in 0..3 {
            conn.execute(
                "INSERT INTO tracks (file_path, title, kind) VALUES (?1, 't', 'temp')",
                [format!("{f}/{i}.mp3")],
            )
            .unwrap();
        }
        assert_eq!(seed_from_temp(&conn).unwrap(), 3);
        assert_eq!(get(&conn, true).unwrap(), Some(Suggestion { folder: f.clone(), plays: 3 }));
        std::fs::remove_dir_all(&f).ok();
    }
}
