//! What a rescan does about songs whose file is gone.
//!
//! They are not deleted: `tracks.kind` becomes `'missing'` and `missing_since`
//! starts a 30-day clock (every music view filters on `kind = 'music'`, so a
//! missing song is hidden everywhere). If the file comes back, the next scan
//! restores the same row — rating, play count and playlist entries intact. After
//! [`KEEP_DAYS`] the row is deleted, unless it is in the queue or a playlist
//! (playlists keep their songs; they show up greyed out as unavailable).
//!
//! Safety first: an unmounted drive must never wipe a folder, so nothing is
//! marked in a folder that can't be read, that couldn't be read completely, or
//! that suddenly looks empty. A song is only marked when its file really is
//! absent, and the song playing right now is never touched.

use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Days a missing song is kept before it is deleted for good.
pub const KEEP_DAYS: i64 = 30;

/// What reconciling one folder did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Songs newly marked missing.
    pub marked: usize,
    /// Missing songs whose file is back.
    pub restored: usize,
    /// Why nothing was removed from the folder, if it was skipped.
    pub note: Option<String>,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Reconcile the songs of one managed folder with what a scan found in it.
/// `walked` holds the scanned file paths as stored in `tracks.file_path`;
/// `walk_clean` is false if the walk hit unreadable places; `protect` is the song
/// playing now.
pub fn reconcile_folder(
    conn: &Connection,
    folder_id: i64,
    root: &Path,
    walked: &HashSet<String>,
    walk_clean: bool,
    protect: Option<i64>,
) -> Result<Outcome, String> {
    let mut out = Outcome::default();

    // Files that are back (found by the scan, wherever they were before).
    let missing: Vec<(i64, String)> = {
        let mut st = conn.prepare("SELECT id, file_path FROM tracks WHERE kind = 'missing'").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (id, _) in missing.iter().filter(|(_, p)| walked.contains(p)) {
        // `music`; the audiobook rules run after the scan and set `audiobook` again.
        conn.execute(
            "UPDATE tracks SET kind = 'music', missing_since = NULL, folder_id = ?2 WHERE id = ?1",
            params![id, folder_id],
        )
        .map_err(err)?;
        out.restored += 1;
    }

    // Is it safe to conclude anything from the absence of files?
    if !root.is_dir() || std::fs::read_dir(root).is_err() {
        out.note = Some(format!("{} isn't available, so nothing was removed from it.", root.display()));
        return Ok(out);
    }
    if !walk_clean {
        out.note = Some(format!("Some places in {} couldn't be read, so nothing was removed from it.", root.display()));
        return Ok(out);
    }
    let live: Vec<(i64, String)> = {
        let mut st = conn
            .prepare("SELECT id, file_path FROM tracks WHERE folder_id = ?1 AND kind IN ('music', 'audiobook')")
            .map_err(err)?;
        let rows = st.query_map([folder_id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    if walked.is_empty() && !live.is_empty() {
        out.note = Some(format!("{} looks empty, so nothing was removed from it.", root.display()));
        return Ok(out);
    }

    for (id, path) in &live {
        // Not walked is not enough (the scan may skip an extension you turned off):
        // the file itself has to be gone.
        if walked.contains(path) || Some(*id) == protect || Path::new(path).exists() {
            continue;
        }
        conn.execute(
            "UPDATE tracks SET kind = 'missing', missing_since = CAST(strftime('%s', 'now') AS INTEGER) WHERE id = ?1",
            [id],
        )
        .map_err(err)?;
        out.marked += 1;
    }
    Ok(out)
}

/// Delete missing songs that have been missing longer than `older_than_days`
/// (0 = all of them), except those in the queue or a playlist. Returns how many.
pub fn purge_missing(conn: &Connection, older_than_days: i64) -> Result<usize, String> {
    conn.execute(
        "DELETE FROM tracks
         WHERE kind = 'missing'
           AND COALESCE(missing_since, 0) <= CAST(strftime('%s', 'now') AS INTEGER) - ?1 * 86400
           AND id NOT IN (SELECT track_id FROM queue)
           AND id NOT IN (SELECT track_id FROM music_queue)
           AND id NOT IN (SELECT track_id FROM playlist_tracks)",
        [older_than_days],
    )
    .map_err(err)
}

/// How many songs are hidden because their file is gone.
pub fn missing_count(conn: &Connection) -> Result<i64, String> {
    conn.query_row("SELECT COUNT(*) FROM tracks WHERE kind = 'missing'", [], |r| r.get(0)).map_err(err)
}

/// A folder is being removed from the library: its songs become missing and
/// no longer point at it.
pub fn release_folder(conn: &Connection, folder_id: i64) -> Result<usize, String> {
    let n = conn
        .execute(
            "UPDATE tracks SET kind = 'missing', missing_since = CAST(strftime('%s', 'now') AS INTEGER)
             WHERE folder_id = ?1 AND kind IN ('music', 'audiobook')",
            [folder_id],
        )
        .map_err(err)?;
    conn.execute("UPDATE tracks SET folder_id = NULL WHERE folder_id = ?1", [folder_id]).map_err(err)?;
    Ok(n)
}

/// A file name without what a tidy-up changes: case, spaces, punctuation and
/// the leading zeros of numbers ("Ep 7 .mp3" = "EP 0007.mp3"). The folder is part of it.
fn rename_key(path: &str) -> (String, String) {
    let cut = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let mut key = String::new();
    let mut chars = path[cut..].chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut n = String::from(c);
            while let Some(d) = chars.next_if(char::is_ascii_digit) {
                n.push(d);
            }
            // `#` keeps "1 2" apart from "12".
            key.push('#');
            key.push_str(n.trim_start_matches('0'));
            key.push('#');
        } else if !c.is_ascii() || c.is_ascii_alphabetic() {
            key.extend(c.to_lowercase());
        }
    }
    (path[..cut].to_string(), key)
}

/// Point songs whose file is gone at the renamed file in the same folder, when
/// exactly one new file there has the same name but for `rename_key`.
/// Runs before the walked files are imported. Returns how many were followed.
pub fn follow_renames(conn: &Connection, walked: &HashSet<String>) -> Result<usize, String> {
    let known: HashMap<String, (i64, bool)> = {
        let mut st = conn.prepare("SELECT file_path, id, kind IN ('music', 'audiobook', 'missing') FROM tracks").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?)))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let mut new: HashMap<(String, String), Vec<&String>> = HashMap::new();
    for path in walked.iter().filter(|p| !known.contains_key(*p)) {
        new.entry(rename_key(path)).or_default().push(path);
    }
    if new.is_empty() {
        return Ok(0);
    }
    let mut gone: HashMap<(String, String), Vec<i64>> = HashMap::new();
    for (path, (id, follow)) in &known {
        if *follow && !walked.contains(path) {
            let key = rename_key(path);
            if new.contains_key(&key) && !Path::new(path).exists() {
                gone.entry(key).or_default().push(*id);
            }
        }
    }
    let tx = conn.unchecked_transaction().map_err(err)?;
    let mut n = 0;
    for (key, ids) in gone {
        if let ([id], [path]) = (ids.as_slice(), new[&key].as_slice()) {
            tx.execute("UPDATE tracks SET file_path = ?2 WHERE id = ?1", params![id, path]).map_err(err)?;
            n += 1;
        }
    }
    tx.commit().map_err(err)?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    #[test]
    fn renamed_files_keep_their_song() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        for (id, path, kind) in [
            (1, "/nope/Ep 569.mp3", "audiobook"),
            (2, "/nope/Ep 1539 .mp3", "missing"),
            (3, "/nope/a 1.mp3", "music"),
            (4, "/nope/a 01.mp3", "music"),
            (5, "/nope/kept.mp3", "music"),
            (6, "/nope/Ep 7.mp3", "temp"),
        ] {
            conn.execute("INSERT INTO tracks (id, file_path, kind) VALUES (?1, ?2, ?3)", params![id, path, kind]).unwrap();
        }
        let walked: HashSet<String> = [
            "/nope/Ep 0569.mp3", "/nope/Ep 1539.mp3", "/nope/a 001.mp3", "/nope/kept.mp3", "/nope/Ep 0007.mp3", "/other/Ep 0569.mp3",
        ]
        .map(String::from)
        .into();
        assert_eq!(follow_renames(&conn, &walked).unwrap(), 2);
        let path = |id: i64| -> String { conn.query_row("SELECT file_path FROM tracks WHERE id = ?1", [id], |r| r.get(0)).unwrap() };
        assert_eq!(path(1), "/nope/Ep 0569.mp3");
        assert_eq!(path(2), "/nope/Ep 1539.mp3");
        assert_eq!((path(3), path(4)), ("/nope/a 1.mp3".into(), "/nope/a 01.mp3".into()), "two could be it: leave both");
        assert_eq!(path(6), "/nope/Ep 7.mp3");
        assert_ne!(rename_key("/a/Ep 1 2.mp3"), rename_key("/a/Ep 12.mp3"));
        assert_eq!(follow_renames(&conn, &walked).unwrap(), 0);
    }


    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn
    }

    /// A folder on disk with these files (created for real, so `exists()` works).
    struct Disk(std::path::PathBuf);

    impl Disk {
        fn new(name: &str, files: &[&str]) -> Self {
            let dir = std::env::temp_dir().join(format!("halo-reconcile-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for f in files {
                std::fs::write(dir.join(f), b"x").unwrap();
            }
            Disk(dir)
        }

        fn path(&self, f: &str) -> String {
            self.0.join(f).to_string_lossy().to_string()
        }
    }

    impl Drop for Disk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn setup(disk: &Disk, files: &[&str]) -> Connection {
        let conn = db();
        conn.execute("INSERT INTO folders (id, path) VALUES (1, ?1)", [disk.0.to_string_lossy().to_string()]).unwrap();
        for (i, f) in files.iter().enumerate() {
            conn.execute(
                "INSERT INTO tracks (id, file_path, title, folder_id, play_count) VALUES (?1, ?2, ?3, 1, 5)",
                params![i as i64 + 1, disk.path(f), *f],
            )
            .unwrap();
        }
        conn
    }

    fn kind(conn: &Connection, id: i64) -> String {
        conn.query_row("SELECT kind FROM tracks WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    fn walked(disk: &Disk, files: &[&str]) -> HashSet<String> {
        files.iter().map(|f| disk.path(f)).collect()
    }

    #[test]
    fn a_deleted_file_is_marked_missing_and_comes_back_with_its_stats() {
        let disk = Disk::new("basic", &["a.mp3", "b.mp3", "c.mp3"]);
        let conn = setup(&disk, &["a.mp3", "b.mp3", "c.mp3"]);
        std::fs::remove_file(disk.0.join("b.mp3")).unwrap();

        let out = reconcile_folder(&conn, 1, &disk.0, &walked(&disk, &["a.mp3", "c.mp3"]), true, None).unwrap();
        assert_eq!((out.marked, out.restored, out.note), (1, 0, None));
        assert_eq!(kind(&conn, 2), "missing");
        assert_eq!((kind(&conn, 1), kind(&conn, 3)), ("music".into(), "music".into()));
        let since: Option<i64> = conn.query_row("SELECT missing_since FROM tracks WHERE id = 2", [], |r| r.get(0)).unwrap();
        assert!(since.is_some());
        assert_eq!(missing_count(&conn).unwrap(), 1);

        // The same scan again changes nothing.
        let again = reconcile_folder(&conn, 1, &disk.0, &walked(&disk, &["a.mp3", "c.mp3"]), true, None).unwrap();
        assert_eq!((again.marked, again.restored), (0, 0));

        // The file returns: same row, same play count.
        std::fs::write(disk.0.join("b.mp3"), b"x").unwrap();
        let back = reconcile_folder(&conn, 1, &disk.0, &walked(&disk, &["a.mp3", "b.mp3", "c.mp3"]), true, None).unwrap();
        assert_eq!((back.marked, back.restored), (0, 1));
        assert_eq!(kind(&conn, 2), "music");
        let (plays, since): (i64, Option<i64>) =
            conn.query_row("SELECT play_count, missing_since FROM tracks WHERE id = 2", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((plays, since), (5, None));
    }

    #[test]
    fn an_unreadable_or_vanished_folder_removes_nothing() {
        let disk = Disk::new("guards", &["a.mp3", "b.mp3"]);
        let conn = setup(&disk, &["a.mp3", "b.mp3"]);

        // The whole folder is gone (drive not mounted).
        let gone = std::env::temp_dir().join("halo-reconcile-definitely-not-here");
        let out = reconcile_folder(&conn, 1, &gone, &HashSet::new(), true, None).unwrap();
        assert!(out.note.as_deref().unwrap().contains("isn't available"));
        assert_eq!(out.marked, 0);

        // The walk hit an unreadable subfolder.
        let out = reconcile_folder(&conn, 1, &disk.0, &walked(&disk, &["a.mp3"]), false, None).unwrap();
        assert!(out.note.as_deref().unwrap().contains("couldn't be read"));
        assert_eq!(out.marked, 0);

        // The folder exists but the scan found nothing although it had songs.
        std::fs::remove_file(disk.0.join("a.mp3")).unwrap();
        std::fs::remove_file(disk.0.join("b.mp3")).unwrap();
        let out = reconcile_folder(&conn, 1, &disk.0, &HashSet::new(), true, None).unwrap();
        assert!(out.note.as_deref().unwrap().contains("looks empty"));
        assert_eq!((out.marked, missing_count(&conn).unwrap()), (0, 0));
    }

    #[test]
    fn files_that_exist_and_the_playing_song_are_never_marked() {
        let disk = Disk::new("protect", &["a.mp3", "b.mp3", "c.mp3"]);
        let conn = setup(&disk, &["a.mp3", "b.mp3", "c.mp3"]);
        // The scan skipped b (say its extension was switched off) but the file is there.
        let out = reconcile_folder(&conn, 1, &disk.0, &walked(&disk, &["a.mp3", "c.mp3"]), true, None).unwrap();
        assert_eq!(out.marked, 0);
        // c is really gone but is playing right now.
        std::fs::remove_file(disk.0.join("c.mp3")).unwrap();
        let out = reconcile_folder(&conn, 1, &disk.0, &walked(&disk, &["a.mp3"]), true, Some(3)).unwrap();
        assert_eq!(out.marked, 0);
        let out = reconcile_folder(&conn, 1, &disk.0, &walked(&disk, &["a.mp3"]), true, None).unwrap();
        assert_eq!(out.marked, 1);
        assert_eq!(kind(&conn, 3), "missing");
    }

    #[test]
    fn purge_keeps_recent_queued_and_playlisted_songs() {
        let disk = Disk::new("purge", &["a.mp3"]);
        let conn = setup(&disk, &["a.mp3", "b.mp3", "c.mp3", "d.mp3", "e.mp3"]);
        // 2 long gone, 3 long gone but queued, 4 long gone but in a playlist, 5 just went.
        conn.execute("UPDATE tracks SET kind = 'missing', missing_since = CAST(strftime('%s','now') AS INTEGER) - 40 * 86400 WHERE id IN (2, 3, 4)", []).unwrap();
        conn.execute("UPDATE tracks SET kind = 'missing', missing_since = CAST(strftime('%s','now') AS INTEGER) - 86400 WHERE id = 5", []).unwrap();
        conn.execute("INSERT INTO queue (position, track_id) VALUES (0, 3)", []).unwrap();
        conn.execute("INSERT INTO playlists (id, name) VALUES (1, 'P')", []).unwrap();
        conn.execute("INSERT INTO playlist_tracks (playlist_id, track_id, position) VALUES (1, 4, 0)", []).unwrap();

        assert_eq!(purge_missing(&conn, KEEP_DAYS).unwrap(), 1);
        let ids: Vec<i64> = conn.prepare("SELECT id FROM tracks ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(ids, vec![1, 3, 4, 5]);
        // "Clean up now" takes the recent one too, but still not the queued / playlisted.
        assert_eq!(purge_missing(&conn, 0).unwrap(), 1);
        let ids: Vec<i64> = conn.prepare("SELECT id FROM tracks ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(ids, vec![1, 3, 4]);
    }

    #[test]
    fn removing_a_folder_hides_its_songs_and_frees_the_folder() {
        let disk = Disk::new("release", &["a.mp3", "b.mp3"]);
        let conn = setup(&disk, &["a.mp3", "b.mp3"]);
        assert_eq!(release_folder(&conn, 1).unwrap(), 2);
        assert_eq!(missing_count(&conn).unwrap(), 2);
        let with_folder: i64 = conn.query_row("SELECT COUNT(*) FROM tracks WHERE folder_id IS NOT NULL", [], |r| r.get(0)).unwrap();
        assert_eq!(with_folder, 0);
        // The folder row can now be deleted (foreign keys are on).
        conn.execute("DELETE FROM folders WHERE id = 1", []).unwrap();
        // Adding the folder again and scanning restores them.
        conn.execute("INSERT INTO folders (id, path) VALUES (2, ?1)", [disk.0.to_string_lossy().to_string()]).unwrap();
        let out = reconcile_folder(&conn, 2, &disk.0, &walked(&disk, &["a.mp3", "b.mp3"]), true, None).unwrap();
        assert_eq!(out.restored, 2);
        assert_eq!(kind(&conn, 1), "music");
    }
}
