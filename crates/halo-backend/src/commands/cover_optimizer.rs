//! Cover optimiser: a slow, low-priority background job that shrinks covers
//! over 500 KB — inside the music files and in Halo's album-art cache — to a
//! JPEG of at most 750 × 750 under 500 KB. Covers under 500 KB are never
//! touched.
//!
//! Each song is checked once (`tracks.cover_state`; new songs start
//! unchecked), and only if the scanner marked its cover as too big
//! (`tracks.cover_bytes` over 500 KB, or not known yet): files with small
//! covers are never opened. A replaced cover is backed up for 30 days (`cover_backups`,
//! files in `<cache>/cover-backups/`) so "Restore original covers" can put it
//! back exactly (same picture types and positions, via `halo_tags`'s cover
//! writer). The job waits while a scan or tag-editor save runs
//! (`crate::busy`), skips the playing song, and pauses between songs.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use lofty::picture::{MimeType, Picture, PictureType};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use halo_tags::{read_cover, write as write_fields, Field, Value};
use super::tag_editor::{step_aside, OLD_COVERS};
use crate::backend::{Backend, BackendEvent};

/// Covers over this are shrunk.
pub const LIMIT: usize = 500 * 1024;
const _: () = assert!(LIMIT == 512000, "update OVERSIZED with LIMIT");
/// … to at most this many pixels per side.
pub const MAX_SIDE: u32 = 750;
/// Settings → Library → "Shrink oversized covers" (on unless "false").
pub const PREF: &str = "covers.shrink";
/// Backups are kept this long.
const KEEP_SECS: i64 = 30 * 24 * 3600;
/// A failed song is tried again after this long.
const RETRY_SECS: i64 = 7 * 24 * 3600;
/// Pause between songs, and before the first one after launch: a slow,
/// lazy job that leaves the machine to the app.
const BETWEEN: Duration = Duration::from_secs(5);
const START_DELAY: Duration = Duration::from_secs(5 * 60);

const DONE: i64 = 1;
const FAILED: i64 = 2;
const RESTORED: i64 = 3;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ── Shrinking one image ───────────────────────────────────────────────────────

/// A JPEG of `bytes` fitting `MAX_SIDE` and under `LIMIT`, at the highest
/// quality that fits; `None` when the image is already ≤ `LIMIT`.
pub fn shrink(bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
    use image::codecs::jpeg::JpegEncoder;
    if bytes.len() <= LIMIT {
        return Ok(None);
    }
    let img = image::load_from_memory(bytes).map_err(|e| format!("Can't read the cover image: {e}"))?;
    let img = if img.width() > MAX_SIDE || img.height() > MAX_SIDE {
        img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let rgb = img.to_rgb8();
    for quality in [92u8, 88, 84, 80, 75, 70, 60, 50, 40] {
        let mut out = Vec::new();
        rgb.write_with_encoder(JpegEncoder::new_with_quality(&mut out, quality)).map_err(|e| e.to_string())?;
        if out.len() < LIMIT {
            return Ok(Some(out));
        }
    }
    Err("Couldn't get the cover under 500 KB.".into())
}

fn jpeg_picture(bytes: Vec<u8>, kind: PictureType) -> Picture {
    Picture::new_unchecked(kind, Some(MimeType::Jpeg), None, bytes)
}

// ── Paths ─────────────────────────────────────────────────────────────────────

struct Dirs {
    art: PathBuf,
    backups: PathBuf,
}

fn dirs(app: &Backend) -> Result<Dirs, String> {
    let cache = app.path().app_cache_dir()?;
    let d = Dirs { art: cache.join("album-art"), backups: app.path().keep_dir("cover-backups") };
    std::fs::create_dir_all(&d.art).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&d.backups).map_err(|e| e.to_string())?;
    Ok(d)
}

fn file_size(p: &str) -> usize {
    std::fs::metadata(p).map(|m| m.len() as usize).unwrap_or(0)
}

// ── One song ──────────────────────────────────────────────────────────────────

/// What checking one song did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing over 500 KB.
    Fine,
    /// The cover in the file was shrunk (bytes before, after).
    Shrunk(usize, usize),
    /// Only Halo's copy was shrunk (e.g. art from a folder image).
    CopyShrunk(usize, usize),
}

fn process(conn_db: &Mutex<Connection>, d: &Dirs, track_id: i64) -> Result<Outcome, String> {
    let (path, art): (String, Option<String>) = {
        let conn = conn_db.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT file_path, album_art_path FROM tracks WHERE id = ?1", [track_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|e| e.to_string())?
    };
    let pics = read_cover(&path)?;

    if pics.iter().any(|p| p.data().len() > LIMIT) {
        // Back up the cover pictures as they are (named by content, like the
        // album-art cache), shrink the big ones, write them in place.
        let mut old = Vec::new();
        let mut new = Vec::new();
        let (mut before, mut after, mut biggest) = (0usize, 0usize, 0usize);
        for p in &pics {
            let kind = p.pic_type().as_u8();
            let backup = crate::scanner::art::cache_picture(p, &d.backups)?;
            before += p.data().len();
            let written = match shrink(p.data())? {
                Some(small) => crate::scanner::art::cache_picture(&jpeg_picture(small, p.pic_type()), &d.art)?,
                None => crate::scanner::art::cache_picture(p, &d.art)?,
            };
            let n = file_size(&written);
            after += n;
            biggest = biggest.max(n);
            old.push((backup, kind));
            new.push((written, kind));
        }
        crate::watcher::ignore_own_write(Path::new(&path));
        write_fields(&path, &[(Field::Cover, Value::Pictures(new.clone()))])?;

        // Halo's copy of this cover (same content name in album-art) → the new one.
        let old_copy = old.first().and_then(|(b, _)| Path::new(b).file_name()).map(|n| d.art.join(n).to_string_lossy().into_owned());
        let new_art = match (&art, &old_copy) {
            (Some(a), Some(c)) if a == c => new.first().map(|(p, _)| p.clone()),
            _ => art.clone(),
        };
        let conn = conn_db.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO cover_backups (track_id, old_pictures, new_pictures, old_art_path, new_art_path,
                 bytes_before, bytes_after, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                track_id,
                serde_json::to_string(&old).map_err(|e| e.to_string())?,
                serde_json::to_string(&new).map_err(|e| e.to_string())?,
                art,
                new_art,
                before as i64,
                after as i64,
                now()
            ],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE tracks SET album_art_path = ?2, cover_bytes = ?3 WHERE id = ?1",
            params![track_id, new_art, biggest as i64],
        )
        .map_err(|e| e.to_string())?;
        return Ok(Outcome::Shrunk(before, after));
    }

    // No big cover in the file, but Halo's copy may be big (folder images):
    // shrink the copy for every song that shows it. The folder image stays.
    if let Some(a) = art.filter(|a| file_size(a) > LIMIT) {
        let bytes = std::fs::read(&a).map_err(|e| e.to_string())?;
        if let Some(small) = shrink(&bytes)? {
            let n = small.len();
            let new = crate::scanner::art::cache_picture(&jpeg_picture(small, PictureType::CoverFront), &d.art)?;
            let conn = conn_db.lock().map_err(|e| e.to_string())?;
            conn.execute("UPDATE tracks SET album_art_path = ?2 WHERE album_art_path = ?1", params![a, new])
                .map_err(|e| e.to_string())?;
            return Ok(Outcome::CopyShrunk(bytes.len(), n));
        }
    }
    Ok(Outcome::Fine)
}

fn mark(conn: &Connection, track_id: i64, state: i64) {
    let _ = conn.execute(
        "UPDATE tracks SET cover_state = ?2, cover_checked_at = ?3 WHERE id = ?1",
        params![track_id, state, now()],
    );
}

/// Songs the job still has to look at (`cover_state` NULL) whose cover the
/// scanner found too big, or couldn't size.
const OVERSIZED: &str = "(cover_bytes IS NULL OR cover_bytes > 512000)";

/// The next song to check: marked oversized and never checked, or failed a
/// week ago; not `skip`.
fn next_track(conn: &Connection, skip: Option<i64>) -> Option<i64> {
    conn.query_row(
        &format!(
            "SELECT id FROM tracks
             WHERE (cover_state IS NULL OR (cover_state = ?1 AND cover_checked_at < ?2)) AND id != ?3
               AND {OVERSIZED}
             ORDER BY id LIMIT 1"
        ),
        params![FAILED, now() - RETRY_SECS, skip.unwrap_or(-1)],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

// ── Cleanup ───────────────────────────────────────────────────────────────────

/// Backups older than 30 days: delete their files (unless a newer backup
/// shares them) and mark them expired. The rows stay for the "saved" total.
fn expire_backups(conn: &Connection) -> Result<(), String> {
    let cutoff = now() - KEEP_SECS;
    let mut stmt = conn
        .prepare("SELECT id, old_pictures FROM cover_backups WHERE expired = 0 AND created_at < ?1")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([cutoff], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    for (id, json) in rows {
        conn.execute("UPDATE cover_backups SET expired = 1 WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
        let files: Vec<(String, u8)> = serde_json::from_str(&json).unwrap_or_default();
        for (f, _) in files {
            let still_used: bool = conn
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM cover_backups WHERE expired = 0 AND instr(old_pictures, ?1) > 0)",
                    [&f],
                    |r| r.get(0),
                )
                .unwrap_or(true);
            if !still_used {
                let _ = std::fs::remove_file(&f);
            }
        }
    }
    Ok(())
}

/// Album-art cache files nothing refers to any more (songs, tag-editor undo
/// history, cover backups) and older than a day: delete them.
fn sweep_art_cache(conn: &Connection, art_dir: &Path) -> Result<usize, String> {
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut collect = |sql: &str| -> Result<(), String> {
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| r.get::<_, Option<String>>(0)).map_err(|e| e.to_string())?;
        for r in rows.flatten().flatten() {
            used.insert(r);
        }
        Ok(())
    };
    collect("SELECT album_art_path FROM tracks")?;
    collect("SELECT old_art_path FROM cover_backups WHERE restored = 0")?;
    collect("SELECT new_pictures FROM cover_backups WHERE restored = 0")?;
    collect("SELECT changes FROM tag_edit_history")?;
    let used_text: Vec<&String> = used.iter().collect();
    let mut removed = 0;
    let day = Duration::from_secs(24 * 3600);
    for entry in std::fs::read_dir(art_dir).map_err(|e| e.to_string())?.flatten() {
        let p = entry.path();
        let s = p.to_string_lossy().into_owned();
        let old_enough = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e > day);
        let referenced = used.contains(&s) || used_text.iter().any(|u| u.contains(s.as_str()));
        if old_enough && !referenced && std::fs::remove_file(&p).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

// ── Status and Restore ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Songs not checked yet.
    pub pending: i64,
    /// Covers shrunk so far.
    pub shrunk: i64,
    /// Bytes saved in the music files.
    pub saved: i64,
    /// Originals that can still be restored.
    pub restorable: i64,
}

pub fn status(db: &Mutex<Connection>) -> Result<Status, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let pending = conn
        .query_row(&format!("SELECT COUNT(*) FROM tracks WHERE cover_state IS NULL AND {OVERSIZED}"), [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let (shrunk, saved, restorable) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(bytes_before - bytes_after), 0),
                    COALESCE(SUM(expired = 0 AND restored = 0), 0)
             FROM cover_backups WHERE restored = 0",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| e.to_string())?;
    Ok(Status { pending, shrunk, saved, restorable })
}

/// Put every backed-up original cover back (exactly, in place) and leave
/// those songs alone from now on. (restored, failed)
pub fn restore_all(app: &Backend) -> Result<(usize, Vec<String>), String> {
    let _busy = crate::busy::Guard::new();
    let restored = restore_in(app.db(), &dirs(app)?, |id, path| step_aside(app, id, path))?;
    app.emit(BackendEvent::LibraryChanged);
    Ok(restored)
}

/// A backup row: id, track, old pictures (JSON), old / new album-art path.
type BackupRow = (i64, i64, String, Option<String>, Option<String>, String);

/// Are these the pictures Halo wrote? (Its files are named by their content.)
fn still_ours(path: &str, new: &[(String, u8)]) -> Result<bool, String> {
    let now: Vec<String> = read_cover(path)?.iter().map(|p| hex::encode(Sha256::digest(p.data()))).collect();
    Ok(now.iter().map(|n| Some(n.as_str())).eq(new.iter().map(|(f, _)| Path::new(f).file_stem().and_then(|s| s.to_str()))))
}

fn restore_in(db: &Mutex<Connection>, d: &Dirs, before: impl Fn(i64, &str)) -> Result<(usize, Vec<String>), String> {
    let rows: Vec<BackupRow> = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, track_id, old_pictures, old_art_path, new_art_path, new_pictures FROM cover_backups
                 WHERE expired = 0 AND restored = 0 ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([at_once()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    let (mut ok, mut failed) = (0, Vec::new());
    for (id, track_id, json, old_art, new_art, new_json) in rows {
        let result = (|| -> Result<bool, String> {
            let path: String = db
                .lock()
                .map_err(|e| e.to_string())?
                .query_row("SELECT file_path FROM tracks WHERE id = ?1", [track_id], |r| r.get(0))
                .map_err(|_| "The song is no longer in the library.".to_string())?;
            let old: Vec<(String, u8)> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            let new: Vec<(String, u8)> = serde_json::from_str(&new_json).map_err(|e| e.to_string())?;
            if !still_ours(&path, &new)? {
                // Another cover was chosen since: that one stays, the backup goes.
                let conn = db.lock().map_err(|e| e.to_string())?;
                conn.execute("UPDATE cover_backups SET created_at = 0 WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
                return Ok(false);
            }
            if let Some((missing, _)) = old.iter().find(|(f, _)| !Path::new(f).exists()) {
                return Err(format!("The backup {missing} is gone."));
            }
            crate::watcher::ignore_own_write(Path::new(&path));
            before(track_id, &path);
            write_fields(&path, &[(Field::Cover, Value::Pictures(old.clone()))])?;
            // Halo's copy: the original again (copied back into album-art).
            if let (Some(o), Some((first, _))) = (&old_art, old.first()) {
                if !Path::new(o).exists() {
                    let _ = std::fs::create_dir_all(&d.art);
                    let _ = std::fs::copy(first, o);
                }
            }
            let conn = db.lock().map_err(|e| e.to_string())?;
            conn.execute(
                "UPDATE tracks SET album_art_path = ?2 WHERE id = ?1 AND album_art_path IS ?3",
                params![track_id, old_art, new_art],
            )
            .map_err(|e| e.to_string())?;
            conn.execute("UPDATE cover_backups SET restored = 1 WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
            mark(&conn, track_id, RESTORED);
            Ok(true)
        })();
        match result {
            Ok(true) => ok += 1,
            Ok(false) => {}
            Err(e) => failed.push(e),
        }
    }
    expire_backups(&*db.lock().map_err(|e| e.to_string())?)?;
    Ok((ok, failed))
}

// ── On demand (a phone) ───────────────────────────────────────────────────────

/// Android asks about at most this many files at once.
const ASKED_AT_ONCE: i64 = 2000;

fn at_once() -> i64 {
    if crate::audio::output::is_phone() { ASKED_AT_ONCE } else { -1 }
}

/// The songs whose cover in the file is too big, but for those whose original
/// was put back.
fn oversized(conn: &Connection) -> Result<Vec<(i64, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, file_path FROM tracks
             WHERE cover_bytes > ?1 AND (cover_state IS NULL OR cover_state = ?2) AND kind != 'missing'
             ORDER BY id LIMIT ?3",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![LIMIT as i64, FAILED, at_once()], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

/// What [`shrink_these`] can be given now, and whether the song that plays
/// would belong to it.
pub fn to_shrink(app: &Backend) -> Result<(Vec<(i64, String)>, bool), String> {
    let playing = app.player().snapshot();
    let playing = playing.track_id.filter(|_| playing.status == crate::audio::PlaybackStatus::Playing);
    let mut songs = oversized(&*app.db().lock().map_err(|e| e.to_string())?)?;
    let all = songs.len();
    songs.retain(|(id, _)| Some(*id) != playing);
    let waits = songs.len() < all;
    Ok((songs, waits))
}

/// The files [`restore_all`] will write.
pub fn to_restore(db: &Mutex<Connection>) -> Result<Vec<String>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT t.file_path FROM (SELECT id, track_id FROM cover_backups WHERE expired = 0 AND restored = 0 ORDER BY id DESC LIMIT ?1) b
             JOIN tracks t ON t.id = b.track_id AND t.kind != 'missing' ORDER BY b.id DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([at_once()], |r| r.get(0)).map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

/// Shrink the covers of these songs now, one after the other. `progress` gets
/// how many are done. (shrunk, failed)
pub fn shrink_these(app: &Backend, songs: &[(i64, String)], progress: impl Fn(usize)) -> Result<(usize, Vec<String>), String> {
    let _busy = crate::busy::Guard::new();
    let d = dirs(app)?;
    let (mut shrunk, mut failed) = (0, Vec::new());
    for (i, (id, path)) in songs.iter().enumerate() {
        progress(i);
        step_aside(app, *id, path);
        let result = process(app.db(), &d, *id);
        if let Ok(conn) = app.db().lock() {
            mark(&conn, *id, if result.is_ok() { DONE } else { FAILED });
        }
        match result {
            Ok(Outcome::Fine) => {}
            Ok(_) => shrunk += 1,
            Err(e) => failed.push(format!("{}: {e}", Path::new(path).file_name().unwrap_or_default().to_string_lossy())),
        }
    }
    app.emit(BackendEvent::LibraryChanged);
    Ok((shrunk, failed))
}

/// Old backups and pictures nothing uses any more go. (On the desktop the
/// background job does it.)
pub fn tidy(app: &Backend) -> Result<(), String> {
    let d = dirs(app)?;
    let old = app.path().keep_dir(OLD_COVERS);
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    expire_backups(&conn)?;
    sweep_art_cache(&conn, &d.art)?;
    if old.exists() {
        sweep_art_cache(&conn, &old)?;
    }
    Ok(())
}

// ── The background job ────────────────────────────────────────────────────────

pub fn enabled(db: &Mutex<Connection>) -> bool {
    db.lock()
        .ok()
        .and_then(|c| c.query_row("SELECT value FROM app_state WHERE key = ?1", [PREF], |r| r.get::<_, String>(0)).ok())
        .as_deref()
        != Some("false")
}

/// Start the job (once per run). It sleeps five minutes first, then checks
/// one oversized song at a time with a pause between, waiting while the
/// library is busy or the setting is off.
pub fn start(app: &Backend) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new().name("cover-optimiser".into()).spawn(move || {
        std::thread::sleep(START_DELAY);
        let Ok(d) = dirs(&app) else { return };
        if let Ok(conn) = app.db().lock() {
            let _ = expire_backups(&conn);
            let _ = sweep_art_cache(&conn, &d.art);
        }
        loop {
            if !enabled(app.db()) || crate::busy::is_busy() {
                std::thread::sleep(Duration::from_secs(5));
                continue;
            }
            let playing = app.state::<crate::audio::PlayerHandle>().snapshot().track_id;
            let next = app.db().lock().ok().and_then(|c| next_track(&c, playing));
            let Some(id) = next else {
                // All checked: look again in a while (new songs, expired backups).
                std::thread::sleep(Duration::from_secs(120));
                if let Ok(conn) = app.db().lock() {
                    let _ = expire_backups(&conn);
                }
                continue;
            };
            let result = process(app.db(), &d, id);
            if let Ok(conn) = app.db().lock() {
                mark(&conn, id, if result.is_ok() { DONE } else { FAILED });
            }
            match result {
                Ok(Outcome::Fine) => {}
                Ok(_) => app.emit(BackendEvent::CoversOptimised),
                Err(e) => eprintln!("cover optimiser, song {id}: {e}"),
            }
            std::thread::sleep(BETWEEN);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A noisy PNG that is well over 500 KB.
    fn big_png(w: u32, h: u32) -> Vec<u8> {
        let mut img = image::RgbImage::new(w, h);
        let mut seed: u32 = 12345;
        for p in img.pixels_mut() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            *p = image::Rgb([(seed >> 16) as u8, (seed >> 8) as u8, seed as u8]);
        }
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn shrinks_only_big_covers() {
        let big = big_png(1500, 1500);
        assert!(big.len() > LIMIT);
        let small = shrink(&big).unwrap().unwrap();
        assert!(small.len() < LIMIT);
        let img = image::load_from_memory(&small).unwrap();
        assert!(img.width() <= MAX_SIDE && img.height() <= MAX_SIDE);
        assert_eq!(shrink(&small).unwrap(), None); // already fine
        assert!(shrink(&vec![7u8; LIMIT + 1]).is_err()); // not an image
    }

    fn wav(dir: &Path) -> String {
        let path = dir.join("song.wav");
        let data = vec![0u8; 882];
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend(&(36 + data.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(&16u32.to_le_bytes());
        b.extend(&1u16.to_le_bytes());
        b.extend(&1u16.to_le_bytes());
        b.extend(&44100u32.to_le_bytes());
        b.extend(&88200u32.to_le_bytes());
        b.extend(&2u16.to_le_bytes());
        b.extend(&16u16.to_le_bytes());
        b.extend(b"data");
        b.extend(&(data.len() as u32).to_le_bytes());
        b.extend(&data);
        std::fs::write(&path, b).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn pictures(path: &str) -> Vec<(u8, Vec<u8>)> {
        use lofty::file::TaggedFileExt;
        let t = lofty::probe::Probe::open(path).unwrap().read().unwrap();
        t.primary_tag().map(|tag| tag.pictures().iter().map(|p| (p.pic_type().as_u8(), p.data().to_vec())).collect()).unwrap_or_default()
    }

    #[test]
    fn shrink_in_file_then_restore_exactly() {
        use lofty::config::WriteOptions;
        use lofty::file::{AudioFile, TaggedFileExt};
        use lofty::tag::Tag;
        let dir = std::env::temp_dir().join(format!("halo-cover-opt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = Dirs { art: dir.join("album-art"), backups: dir.join("cover-backups") };
        std::fs::create_dir_all(&d.art).unwrap();
        std::fs::create_dir_all(&d.backups).unwrap();
        let p = wav(&dir);
        // Like the downloads: a big cover stored as "media", then a small back cover.
        let big = big_png(1200, 1200);
        {
            let mut tagged = lofty::probe::Probe::open(&p).unwrap().read().unwrap();
            let kind = tagged.primary_tag_type();
            tagged.insert_tag(Tag::new(kind));
            let tag = tagged.primary_tag_mut().unwrap();
            tag.push_picture(Picture::new_unchecked(PictureType::Media, Some(MimeType::Png), None, big.clone()));
            tag.push_picture(Picture::new_unchecked(PictureType::CoverBack, Some(MimeType::Png), None, b"back".to_vec()));
            tagged.save_to_path(&p, WriteOptions::default()).unwrap();
        }
        let before = pictures(&p);
        // Halo's copy of the big cover, as the scanner would have made it.
        let copy = crate::scanner::art::cache_picture(&Picture::new_unchecked(PictureType::Media, Some(MimeType::Png), None, big), &d.art).unwrap();

        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path, album_art_path) VALUES (1, ?1, ?2)", params![p, copy]).unwrap();
        let db = Mutex::new(conn);
        assert_eq!(next_track(&db.lock().unwrap(), None), Some(1));
        assert_eq!(next_track(&db.lock().unwrap(), Some(1)), None); // the playing song is skipped

        let out = process(&db, &d, 1).unwrap();
        mark(&db.lock().unwrap(), 1, DONE);
        let Outcome::Shrunk(b, a) = out else { panic!("{out:?}") };
        assert!(a < b && a < LIMIT);
        let after = pictures(&p);
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].0, 6); // still "media", still first
        assert!(after[0].1.len() < LIMIT);
        assert_eq!(after[1], (4, b"back".to_vec()));
        let art: String = db.lock().unwrap().query_row("SELECT album_art_path FROM tracks", [], |r| r.get(0)).unwrap();
        assert_ne!(art, copy);
        assert!(file_size(&art) < LIMIT);
        assert_eq!(next_track(&db.lock().unwrap(), None), None);
        let st = status(&db).unwrap();
        assert_eq!((st.pending, st.shrunk, st.restorable), (0, 1, 1));
        assert!(st.saved > 0);

        let (ok, failed) = restore_in(&db, &d, |_, _| {}).unwrap();
        assert_eq!((ok, failed.len()), (1, 0));
        assert_eq!(pictures(&p), before); // byte for byte, types and order
        let art: String = db.lock().unwrap().query_row("SELECT album_art_path FROM tracks", [], |r| r.get(0)).unwrap();
        assert_eq!(art, copy);
        let state: i64 = db.lock().unwrap().query_row("SELECT cover_state FROM tracks", [], |r| r.get(0)).unwrap();
        assert_eq!(state, RESTORED); // left alone from now on
        assert_eq!(status(&db).unwrap().restorable, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A cover chosen after the shrinking isn't undone by "Restore".
    #[test]
    fn restore_leaves_a_newer_cover_alone() {
        let dir = std::env::temp_dir().join(format!("halo-cover-opt4-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = Dirs { art: dir.join("album-art"), backups: dir.join("cover-backups") };
        std::fs::create_dir_all(&d.art).unwrap();
        std::fs::create_dir_all(&d.backups).unwrap();
        let p = wav(&dir);
        let image = |name: &str, side: u32| {
            let f = dir.join(name);
            std::fs::write(&f, big_png(side, side)).unwrap();
            vec![(f.to_string_lossy().into_owned(), 3u8)]
        };
        write_fields(&p, &[(Field::Cover, Value::Pictures(image("big.png", 1200)))]).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path) VALUES (1, ?1)", [&p]).unwrap();
        let db = Mutex::new(conn);
        assert!(matches!(process(&db, &d, 1).unwrap(), Outcome::Shrunk(..)));
        write_fields(&p, &[(Field::Cover, Value::Pictures(image("mine.png", 40)))]).unwrap();
        let mine = pictures(&p);
        assert_eq!(restore_in(&db, &d, |_, _| {}).unwrap(), (0, Vec::new()));
        assert_eq!(pictures(&p), mine);
        assert_eq!(status(&db).unwrap().restorable, 0);
        assert_eq!(std::fs::read_dir(&d.backups).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn small_covers_and_folder_art() {
        let dir = std::env::temp_dir().join(format!("halo-cover-opt2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = Dirs { art: dir.join("album-art"), backups: dir.join("cover-backups") };
        std::fs::create_dir_all(&d.art).unwrap();
        std::fs::create_dir_all(&d.backups).unwrap();
        let p = wav(&dir); // no embedded cover
        let folder_art = d.art.join("folder.png");
        std::fs::write(&folder_art, big_png(1000, 1000)).unwrap();
        let fa = folder_art.to_string_lossy().into_owned();
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path, album_art_path) VALUES (1, ?1, ?2)", params![p, fa]).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path, album_art_path) VALUES (2, '/x/2.wav', ?1)", [&fa]).unwrap();
        let db = Mutex::new(conn);
        // Only Halo's copy changes, for every song showing it; the file isn't touched.
        let before = std::fs::read(&p).unwrap();
        assert!(matches!(process(&db, &d, 1).unwrap(), Outcome::CopyShrunk(..)));
        assert_eq!(std::fs::read(&p).unwrap(), before);
        let arts: Vec<String> = db
            .lock()
            .unwrap()
            .prepare("SELECT album_art_path FROM tracks ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(arts[0] == arts[1] && arts[0] != fa && file_size(&arts[0]) < LIMIT);
        assert!(folder_art.exists()); // the cache sweep removes it later, once unused
        assert_eq!(process(&db, &d, 1).unwrap(), Outcome::Fine);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Only songs the scanner marked as oversized (or couldn't size) are
    /// opened; small covers count neither as work nor as pending.
    #[test]
    fn only_marked_covers_are_checked() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO tracks (id, file_path, cover_bytes) VALUES
                 (1, '/a', 0), (2, '/b', 400000), (3, '/c', 600000), (4, '/d', NULL), (5, '/e', 512000);",
        )
        .unwrap();
        assert_eq!(next_track(&conn, None), Some(3));
        mark(&conn, 3, DONE);
        assert_eq!(next_track(&conn, None), Some(4));
        mark(&conn, 4, DONE);
        assert_eq!(next_track(&conn, None), None);
        let db = Mutex::new(conn);
        assert_eq!(status(&db).unwrap().pending, 0);
        db.lock().unwrap().execute("UPDATE tracks SET cover_state = NULL WHERE id = 3", []).unwrap();
        assert_eq!(status(&db).unwrap().pending, 1);
    }

    #[test]
    fn a_phone_offers_only_what_is_too_big() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO tracks (id, file_path, cover_bytes, cover_state) VALUES
                 (1, '/small', 400000, NULL), (2, '/big', 600000, NULL), (3, '/unknown', NULL, NULL),
                 (4, '/failed', 600000, 2), (5, '/restored', 600000, 3);
             INSERT INTO tracks (id, file_path, cover_bytes, kind) VALUES (6, '/gone', 600000, 'missing');",
        )
        .unwrap();
        let ids: Vec<i64> = oversized(&conn).unwrap().into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, vec![2, 4]);
    }

    #[test]
    fn backups_expire_after_30_days() {
        let dir = std::env::temp_dir().join(format!("halo-cover-opt3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("backup.png");
        std::fs::write(&f, b"x").unwrap();
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        let old = serde_json::to_string(&vec![(f.to_string_lossy().into_owned(), 6u8)]).unwrap();
        conn.execute(
            "INSERT INTO cover_backups (track_id, old_pictures, new_pictures, bytes_before, bytes_after, created_at)
             VALUES (1, ?1, '[]', 1000, 100, ?2)",
            params![old, now() - KEEP_SECS - 10],
        )
        .unwrap();
        expire_backups(&conn).unwrap();
        assert!(!f.exists());
        let db = Mutex::new(conn);
        let st = status(&db).unwrap();
        assert_eq!((st.shrunk, st.saved, st.restorable), (1, 900, 0)); // still counted as saved
        let _ = std::fs::remove_dir_all(dir);
    }
}
