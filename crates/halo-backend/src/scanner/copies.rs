//! Copies of songs that another app handed over (phone only).
//!
//! A song from WhatsApp or Google Drive isn't a file Halo may open later: it
//! gets a copy of its own, `opened/<hash>/<its name>`, and a temporary row (see
//! `temporary`). The copy goes once that row is gone. The same song handed over
//! twice has one copy, so one row.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::open_files::is_playable;

static PLACE: OnceLock<PathBuf> = OnceLock::new();

/// A copy this new may still be on its way to a row.
const ARRIVING: Duration = Duration::from_secs(10 * 60);

/// Where they are kept; without it there are none.
pub fn set_place(dir: PathBuf) {
    let _ = PLACE.set(dir);
}

pub fn place() -> Option<&'static Path> {
    PLACE.get().map(PathBuf::as_path)
}

pub fn is_copy(path: &str) -> bool {
    place().is_some_and(|dir| Path::new(path).starts_with(dir))
}

/// The ending a song of this kind has: some apps give a name without one.
fn ending(kind: &str) -> Option<&'static str> {
    Some(match kind.to_ascii_lowercase().trim_start_matches("audio/").trim_start_matches("x-") {
        "mpeg" | "mp3" | "mpeg3" | "mpg" => "mp3",
        "flac" => "flac",
        "mp4" | "m4a" | "mp4a-latm" => "m4a",
        "m4b" => "m4b",
        "aac" | "aac-adts" => "aac",
        "ogg" | "vorbis" | "application/ogg" => "ogg",
        "wav" | "wave" | "vnd.wave" | "pn-wav" => "wav",
        "aiff" | "aif" => "aiff",
        _ => return None,
    })
}

/// The song's file name: what the app calls it, with an ending Halo plays.
fn file_name(name: &str, kind: &str) -> Option<String> {
    let name: String = name.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c }).collect();
    let name = name.trim().trim_start_matches('.');
    let name = if name.is_empty() { "Song" } else { name };
    // (Voice messages say "audio/ogg", but are Opus.)
    let other = Path::new(name).extension().is_some_and(|e| ["opus", "wma", "amr"].iter().any(|o| e.eq_ignore_ascii_case(o)));
    if other {
        return None;
    }
    let full = if is_playable(Path::new(name)) { name.to_string() } else { format!("{name}.{}", ending(kind)?) };
    // (A file name may have 255 bytes.)
    let (stem, end) = full.rsplit_once('.')?;
    let mut cut = stem.len().min(200);
    while !stem.is_char_boundary(cut) {
        cut -= 1;
    }
    Some(format!("{}.{end}", &stem[..cut]))
}

/// Takes the file `from` in as a copy. `None`: not a kind Halo plays. `from` is gone after.
pub fn keep(from: &Path, name: &str, kind: &str, dir: &Path) -> Result<Option<PathBuf>, String> {
    let done = take(from, name, kind, dir).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(from);
    done
}

fn take(from: &Path, name: &str, kind: &str, dir: &Path) -> std::io::Result<Option<PathBuf>> {
    let Some(name) = file_name(name, kind) else { return Ok(None) };
    let mut file = std::fs::File::open(from)?;
    let mut hash = Sha256::new();
    let mut part = vec![0; 1 << 16];
    loop {
        match file.read(&mut part)? {
            0 => break,
            n => hash.update(&part[..n]),
        }
    }
    let own = dir.join(&hex::encode(hash.finalize())[..24]);
    std::fs::create_dir_all(&own)?;
    if let Some(known) = std::fs::read_dir(&own)?.flatten().map(|e| e.path()).find(|p| is_playable(p)) {
        // New again: it is on its way to a row once more.
        std::fs::File::options().append(true).open(&known)?.set_modified(SystemTime::now())?;
        return Ok(Some(known));
    }
    let to = own.join(name);
    std::fs::rename(from, &to)?;
    Ok(Some(to))
}

/// Deletes the copies in `dir` that no song in the database uses any more.
pub fn sweep(conn: &Connection, dir: &Path) -> Result<usize, String> {
    sweep_before(conn, dir, SystemTime::now() - ARRIVING)
}

fn sweep_before(conn: &Connection, dir: &Path, before: SystemTime) -> Result<usize, String> {
    let Ok(all) = std::fs::read_dir(dir) else { return Ok(0) };
    let all: Vec<PathBuf> = all.flatten().map(|e| e.path()).collect();
    if all.is_empty() {
        return Ok(0);
    }
    let used: HashSet<PathBuf> = {
        let mut st = conn.prepare("SELECT file_path FROM tracks WHERE folder_id IS NULL").map_err(|e| e.to_string())?;
        let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        rows.flatten().map(PathBuf::from).filter(|p| p.starts_with(dir)).collect()
    };
    let old = |p: &Path| p.metadata().and_then(|m| m.modified()).is_ok_and(|at| at <= before);
    let mut gone = 0;
    for entry in all {
        let removed = if entry.is_dir() {
            let files: Vec<PathBuf> = std::fs::read_dir(&entry).map(|f| f.flatten().map(|e| e.path()).collect()).unwrap_or_default();
            let keep = if files.is_empty() { !old(&entry) } else { files.iter().any(|f| used.contains(f) || !old(f)) };
            !keep && std::fs::remove_dir_all(&entry).is_ok()
        } else {
            old(&entry) && std::fs::remove_file(&entry).is_ok()
        };
        gone += usize::from(removed);
    }
    Ok(gone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("halo-copies-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn arrives(dir: &Path, bytes: &str) -> PathBuf {
        let f = dir.join("arriving");
        std::fs::write(&f, bytes).unwrap();
        f
    }

    #[test]
    fn names_get_an_ending_halo_plays() {
        let n = |name, kind| file_name(name, kind);
        assert_eq!(n("Roja.mp3", "audio/mpeg").as_deref(), Some("Roja.mp3"));
        assert_eq!(n("Roja", "audio/mpeg").as_deref(), Some("Roja.mp3"));
        assert_eq!(n("AUD-2026", "audio/x-m4a").as_deref(), Some("AUD-2026.m4a"));
        assert_eq!(n("", "audio/flac").as_deref(), Some("Song.flac"));
        assert_eq!(n("../../halo.db", "audio/ogg").as_deref(), Some("_.._halo.db.ogg"));
        assert_eq!(n("voice.opus", "audio/ogg"), None);
        assert_eq!(n("letter.pdf", "application/pdf"), None);
        assert!(n(&"பா".repeat(200), "audio/mpeg").unwrap().len() <= 204);
    }

    #[test]
    fn the_same_song_has_one_copy() {
        let d = dir("same");
        let one = keep(&arrives(&d, "abc"), "Roja.mp3", "", &d).unwrap().unwrap();
        let again = keep(&arrives(&d, "abc"), "Roja (1).mp3", "", &d).unwrap().unwrap();
        let other = keep(&arrives(&d, "xyz"), "Roja.mp3", "", &d).unwrap().unwrap();
        assert_eq!(one, again);
        assert_ne!(one, other);
        assert_eq!(one.file_name().unwrap(), "Roja.mp3");
        assert_eq!(keep(&arrives(&d, "abc"), "a.pdf", "application/pdf", &d).unwrap(), None);
        assert!(!d.join("arriving").exists(), "what wasn't taken is gone too");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn copies_go_with_their_song() {
        let d = dir("sweep");
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        let used = keep(&arrives(&d, "used"), "used.mp3", "", &d).unwrap().unwrap();
        let left = keep(&arrives(&d, "left"), "left.mp3", "", &d).unwrap().unwrap();
        conn.execute("INSERT INTO tracks (file_path, title, kind) VALUES (?1, 't', 'temp')", [used.to_string_lossy()]).unwrap();
        assert_eq!(sweep(&conn, &d).unwrap(), 0, "just arrived");
        let later = SystemTime::now() + Duration::from_secs(5);
        assert_eq!(sweep_before(&conn, &d, later).unwrap(), 1);
        assert!(used.exists() && !left.exists());
        conn.execute("DELETE FROM tracks", []).unwrap();
        arrives(&d, "never finished");
        assert_eq!(sweep_before(&conn, &d, later).unwrap(), 2);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
