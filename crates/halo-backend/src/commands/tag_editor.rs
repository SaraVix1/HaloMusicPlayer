//! Halo's tag editor: one song, or one album, at a time.
//!
//! Reading and writing the files is `halo_tags` (shared with Halo Tagsmith).
//! This module adds what needs Halo's library: load a song's / album's tags
//! (`load_tracks`, `album_track_ids`), work out what an edit changes per file
//! (`track_change`, `cover_changes`), write it and mirror it into the
//! database (`apply_changes` + `finish_batch`), and undo the last save
//! (`undo_batch`).
//!
//! Multi-value fields (artists, album artists, composers, genres) are read as
//! the raw tag items and compared *split* by the scan delimiters, the same way
//! the scanner fills the database. Fields an edit doesn't change are never
//! rewritten. Each written file's old values go into `tag_edit_history`, so a
//! save can be undone exactly (raw items restored as they were).

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::backend::{Backend, BackendEvent};
use crate::scanner::{read_scan_options, split_multi};

pub use halo_tags::{Field, Kind, Tags, Value};

// ── Fields and values ─────────────────────────────────────────────────────────

/// What one undo-history entry changed: a tag in the file, or a value only
/// Halo's database keeps. Stored by name ("Title", "ArtPath", …): the names
/// are the same as before the tag code moved to `halo_tags`, so older history
/// still undoes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EditField {
    Tag(Field),
    Halo(HaloField),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HaloField {
    /// The cover Halo shows (`tracks.album_art_path`).
    ArtPath,
    /// The file's full path. Only older history has it (the removed rename
    /// tool); undoing it renames the file back.
    FileName,
}

impl From<Field> for EditField {
    fn from(f: Field) -> Self {
        EditField::Tag(f)
    }
}

/// A value as text: lists split by the scan delimiters and joined with "; ",
/// empty as "".
pub fn display(v: &Value, delims: &str) -> String {
    match v {
        Value::Text(v) => v.clone().unwrap_or_default(),
        Value::Number(n) => n.map(|n| n.to_string()).unwrap_or_default(),
        Value::List(items) => split_multi(items, delims).join("; "),
        Value::Pictures(p) => p.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>().join("; "),
    }
}

/// What the user typed into `f`'s box, as its value: text trimmed (empty
/// clears), numbers checked, names split by the scan delimiters.
pub fn parse(f: Field, input: &str, delims: &str) -> Result<Value, String> {
    let s = input.trim();
    Ok(match f.kind() {
        Kind::Text => Value::Text(Some(s.to_string()).filter(|s| !s.is_empty())),
        Kind::Number if s.is_empty() => Value::Number(None),
        Kind::Number => Value::Number(Some(s.parse().map_err(|_| format!("{} must be a whole number.", f.label()))?)),
        Kind::List => Value::List(split_multi(&[s.to_string()], delims)),
    })
}

/// One track's editable tags, as read from its file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackTags {
    pub id: i64,
    pub file_path: String,
    /// Set when the file couldn't be read; such songs can't be edited.
    pub error: Option<String>,
    pub tags: Tags,
    /// The cover Halo shows for this song (from the database).
    pub art_path: Option<String>,
    /// An audiobook in Halo's library (the editor then shows book fields).
    pub audiobook: bool,
}

impl TrackTags {
    pub fn get(&self, f: Field) -> Value {
        self.tags.get(f)
    }

    pub fn file_name(&self) -> &str {
        Path::new(&self.file_path).file_name().and_then(|n| n.to_str()).unwrap_or(&self.file_path)
    }
}

// ── Changes ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: EditField,
    pub old: Value,
    pub new: Value,
}

/// Everything one file will get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackChange {
    pub track_id: i64,
    pub file_path: String,
    pub changes: Vec<FieldChange>,
}

fn clean_text(v: &Option<String>) -> Option<String> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// The value already says this (lists compared split, text trimmed).
fn same(old: &Value, new: &Value, delims: &str) -> bool {
    match (old, new) {
        (Value::List(a), Value::List(b)) => split_multi(a, delims) == split_multi(b, delims),
        (Value::Text(a), Value::Text(b)) => clean_text(a) == clean_text(b),
        _ => old == new,
    }
}

/// What writing `fields` into `t` changes (`None` when nothing would, or the
/// file couldn't be read).
pub fn track_change(t: &TrackTags, fields: &[(Field, Value)], delims: &str) -> Option<TrackChange> {
    if t.error.is_some() {
        return None;
    }
    let changes: Vec<FieldChange> = fields
        .iter()
        .filter_map(|(f, new)| {
            let old = t.get(*f);
            (!same(&old, new, delims)).then(|| FieldChange { field: (*f).into(), old, new: new.clone() })
        })
        .collect();
    (!changes.is_empty()).then(|| TrackChange { track_id: t.id, file_path: t.file_path.clone(), changes })
}

/// Put extra changes (e.g. the cover) into a plan, one entry per file.
pub fn merge(mut plan: Vec<TrackChange>, extra: Vec<TrackChange>) -> Vec<TrackChange> {
    for c in extra {
        match plan.iter_mut().find(|p| p.track_id == c.track_id) {
            Some(p) => p.changes.extend(c.changes),
            None => plan.push(c),
        }
    }
    plan
}

/// The songs of the album `album` (the name as the library shows it), in
/// disc / track order.
pub fn album_track_ids(conn: &Connection, album: &str) -> Result<Vec<i64>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id FROM tracks WHERE COALESCE(TRIM(album_name), '') = ?1
             ORDER BY disc_number, track_number, title COLLATE NOCASE",
        )
        .map_err(|e| e.to_string())?;
    let ids = stmt
        .query_map([album.trim()], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string());
    ids
}

// ── Cover ─────────────────────────────────────────────────────────────────────

/// The file's cover pictures (see `halo_tags::cover_slots`), saved in `cache_dir`.
fn cover_pictures(path: &str, cache_dir: &Path) -> Result<Vec<(String, u8)>, String> {
    let pics = halo_tags::read_cover(path)?;
    pics.iter()
        .map(|p| crate::scanner::art::cache_picture(p, cache_dir).map(|c| (c, p.pic_type().as_u8())))
        .collect()
}

/// Where a phone keeps the covers undo puts back.
pub const OLD_COVERS: &str = "old-covers";

fn cover_changes_in(cache_dir: &Path, tracks: &[TrackTags], new_image: &str) -> Result<Vec<TrackChange>, String> {
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let front = lofty::picture::PictureType::CoverFront.as_u8();
    let new = vec![(new_image.to_string(), front)];
    for t in tracks.iter().filter(|t| t.error.is_none()) {
        let old = cover_pictures(&t.file_path, cache_dir)?;
        // Pictures are named by their content: the same name, the same image.
        let name = |p: &[(String, u8)]| p.iter().map(|(f, k)| (Path::new(f).file_name().map(ToOwned::to_owned), *k)).collect::<Vec<_>>();
        if name(&old) == name(&new) {
            continue;
        }
        out.push(TrackChange {
            track_id: t.id,
            file_path: t.file_path.clone(),
            changes: vec![
                FieldChange { field: Field::Cover.into(), old: Value::Pictures(old), new: Value::Pictures(new.clone()) },
                FieldChange {
                    field: EditField::Halo(HaloField::ArtPath),
                    old: Value::Text(t.art_path.clone()),
                    new: Value::Text(Some(new_image.to_string())),
                },
            ],
        });
    }
    Ok(out)
}

/// The changes that give `tracks` the cover image `new_image` (a file in the
/// album-art cache, from `metadata_editor::process_art`: at most 750 px and
/// 500 KB). Each file's current cover is saved first so undo can put it back.
pub fn cover_changes(app: &Backend, tracks: &[TrackTags], new_image: &str) -> Result<Vec<TrackChange>, String> {
    cover_changes_in(&app.path().keep_dir(if crate::audio::output::is_phone() { OLD_COVERS } else { "album-art" }), tracks, new_image)
}

// ── Reading ───────────────────────────────────────────────────────────────────

/// Read one file's editable tags.
pub fn read_file(id: i64, file_path: &str) -> TrackTags {
    let (tags, error) = match halo_tags::read(file_path) {
        Ok(t) => (t, None),
        Err(e) => (Tags::default(), Some(e)),
    };
    TrackTags { id, file_path: file_path.to_string(), error, tags, ..Default::default() }
}

/// Read the tags of `ids` from their files (in the given order).
pub fn load_tracks(db: &Mutex<Connection>, ids: &[i64]) -> Result<Vec<TrackTags>, String> {
    let paths: Vec<(i64, String, Option<String>, bool)> = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT file_path, album_art_path, kind = 'audiobook' FROM tracks WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        ids.iter()
            .filter_map(|id| {
                stmt.query_row([id], |r| {
                    Ok((*id, r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, bool>(2)?))
                })
                .ok()
            })
            .collect()
    };
    Ok(paths
        .into_iter()
        .map(|(id, p, art, audiobook)| TrackTags { art_path: art, audiobook, ..read_file(id, &p) })
        .collect())
}

/// Everything the read-only song info view shows: the file's tags plus what
/// the scan recorded about the file.
#[derive(Debug, Clone)]
pub struct SongInfo {
    pub tags: TrackTags,
    pub album_art_path: Option<String>,
    pub format: Option<String>,
    pub bitrate: Option<i64>,
    pub sample_rate: Option<i64>,
    /// Lossless files only.
    pub bit_depth: Option<u8>,
    pub file_size: Option<i64>,
    pub duration_ms: Option<i64>,
    pub play_count: i64,
}

pub fn song_info(db: &Mutex<Connection>, track_id: i64) -> Result<SongInfo, String> {
    let (path, art, format, bitrate, sample_rate, file_size, duration_ms, play_count) = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT file_path, album_art_path, file_format, bitrate, sample_rate, file_size, duration_ms,
                    COALESCE(play_count, 0)
             FROM tracks WHERE id = ?1",
            [track_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                    r.get::<_, i64>(7)?,
                ))
            },
        )
        .map_err(|e| e.to_string())?
    };
    Ok(SongInfo {
        tags: read_file(track_id, &path),
        album_art_path: art,
        format,
        bitrate,
        sample_rate,
        bit_depth: crate::scanner::metadata::bit_depth(&path),
        file_size,
        duration_ms,
        play_count,
    })
}

pub type InfoRows = Vec<(String, String)>;

/// How a song's details read, as (name, value): its tags, then its file. Only
/// what is known.
pub fn info_rows(info: &SongInfo) -> (InfoRows, InfoRows) {
    let tags = Field::ALL
        .iter()
        .map(|f| (f.label().to_string(), display(&info.tags.tags.get(*f), ",;|:&")))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    let known = |v: Option<i64>| v.filter(|v| *v > 0);
    let length = |ms: i64| {
        let (h, m, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
        if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
    };
    let file = [
        ("Format", info.format.as_ref().map(|f| f.to_uppercase())),
        ("Length", known(info.duration_ms).map(length)),
        ("Bitrate", known(info.bitrate).map(|b| format!("{b} kbps"))),
        ("Sample rate", known(info.sample_rate).map(|r| format!("{:.1} kHz", r as f64 / 1000.0))),
        ("Bit depth", info.bit_depth.map(|b| format!("{b} bit"))),
        ("Size", known(info.file_size).map(|s| format!("{:.1} MB", s as f64 / 1_048_576.0))),
        ("Plays", Some(info.play_count.to_string())),
        ("Path", Some(info.tags.file_path.clone())),
    ];
    (tags, file.into_iter().filter_map(|(n, v)| Some((n.to_string(), v?))).collect())
}

// ── Writing, and keeping the library in step ──────────────────────────────────

fn upsert_name(conn: &Connection, table: &str, name: &str) -> Result<i64, String> {
    conn.execute(&format!("INSERT OR IGNORE INTO {table} (name) VALUES (?1)"), [name])
        .map_err(|e| e.to_string())?;
    conn.query_row(&format!("SELECT id FROM {table} WHERE name = ?1"), [name], |r| r.get(0))
        .map_err(|e| e.to_string())
}

/// Mirror written fields into Halo's database (the columns and junction tables
/// it keeps; comment, publisher, … live only in the file).
pub fn update_db(conn: &Connection, track_id: i64, fields: &[(EditField, Value)], delims: &str) -> Result<(), String> {
    use EditField::{Halo, Tag};
    let err = |e: rusqlite::Error| e.to_string();
    for (f, v) in fields {
        let column = match f {
            Halo(HaloField::FileName) => Some("file_path"),
            Halo(HaloField::ArtPath) => Some("album_art_path"),
            Tag(Field::Title) => Some("title"),
            Tag(Field::Album) => Some("album_name"),
            Tag(Field::Year) => Some("year"),
            Tag(Field::Track) => Some("track_number"),
            Tag(Field::Disc) => Some("disc_number"),
            Tag(Field::Series) => Some("series"),
            Tag(Field::SeriesPart) => Some("series_part"),
            Tag(Field::Description) => Some("description"),
            _ => None,
        };
        if let (Tag(Field::Cover), Value::Pictures(pictures)) = (f, v) {
            // What the cover optimiser goes by. (None in the file: not known, as
            // Halo may show one from the folder. 3: the user put the original back.)
            let bytes = pictures.iter().filter_map(|(p, _)| std::fs::metadata(p).ok()).map(|m| m.len() as i64).max();
            conn.execute(
                "UPDATE tracks SET cover_bytes = ?2, cover_state = CASE WHEN cover_state = 3 THEN 3 END WHERE id = ?1",
                params![track_id, bytes],
            )
            .map_err(err)?;
            continue;
        }
        if let (Tag(Field::Narrator), Value::List(items)) = (f, v) {
            let joined = Some(split_multi(items, delims).join("; ")).filter(|s| !s.is_empty());
            conn.execute("UPDATE tracks SET narrator = ?2 WHERE id = ?1", params![track_id, joined]).map_err(err)?;
            continue;
        }
        if let Some(col) = column {
            let sql = format!("UPDATE tracks SET {col} = ?2 WHERE id = ?1");
            match v {
                Value::Text(t) => conn.execute(&sql, params![track_id, t]).map_err(err)?,
                Value::Number(n) => conn.execute(&sql, params![track_id, n]).map_err(err)?,
                Value::List(_) | Value::Pictures(_) => 0,
            };
            continue;
        }
        let (table, junction, col) = match f {
            Tag(Field::Artists) => ("artists", "track_artists", "artist_id"),
            Tag(Field::AlbumArtists) => ("album_artists", "track_album_artists", "album_artist_id"),
            Tag(Field::Composers) => ("composers", "track_composers", "composer_id"),
            Tag(Field::Genres) => ("genres", "track_genres", "genre_id"),
            _ => continue,
        };
        let Value::List(items) = v else { continue };
        conn.execute(&format!("DELETE FROM {junction} WHERE track_id = ?1"), [track_id])
            .map_err(err)?;
        for name in split_multi(items, delims) {
            let id = upsert_name(conn, table, &name)?;
            conn.execute(
                &format!("INSERT OR IGNORE INTO {junction} (track_id, {col}) VALUES (?1, ?2)"),
                params![track_id, id],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

pub fn delimiters(conn: &Connection) -> String {
    read_scan_options(conn).map(|(d, _)| d).unwrap_or_else(|_| ",;|:&".into())
}

/// Result of writing one file.
#[derive(Debug, Clone)]
pub struct WriteResult {
    pub track_id: i64,
    pub file_path: String,
    pub error: Option<String>,
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Write `changes` to the files and the database, and record the old values
/// under `batch_id` for undo. A file that fails is reported and skipped; the
/// rest go on. `before`: called with each song about to be written.
fn apply_changes(db: &Mutex<Connection>, batch_id: i64, changes: &[TrackChange], before: impl Fn(i64, &str)) -> Vec<WriteResult> {
    let _busy = crate::busy::Guard::new();
    let delims = db.lock().map(|c| delimiters(&c)).unwrap_or_else(|_| ",;|:&".into());
    changes
        .iter()
        .map(|c| {
            let fields: Vec<(EditField, Value)> = c.changes.iter().map(|fc| (fc.field, fc.new.clone())).collect();
            before(c.track_id, &c.file_path);
            let result = change_file(&c.file_path, &fields).and_then(|()| {
                let conn = db.lock().map_err(|e| e.to_string())?;
                update_db(&conn, c.track_id, &fields, &delims)?;
                let json = serde_json::to_string(&c.changes).map_err(|e| e.to_string())?;
                conn.execute(
                    "INSERT INTO tag_edit_history (batch_id, track_id, file_path, changes, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![batch_id, c.track_id, c.file_path, json, now_unix()],
                )
                .map_err(|e| e.to_string())?;
                Ok(())
            });
            WriteResult { track_id: c.track_id, file_path: c.file_path.clone(), error: result.err() }
        })
        .collect()
}

/// Before a song's file is written: the player reads on from a copy.
pub fn step_aside(app: &Backend, track_id: i64, path: &str) {
    app.player().step_aside(track_id, Path::new(path), &app.path().cache_dir);
}

/// Save: writes `changes`, keeps the old values for undo, tells every view.
pub fn save(app: &Backend, changes: &[TrackChange]) -> Vec<WriteResult> {
    let batch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let results = apply_changes(app.db(), batch, changes, |id, path| step_aside(app, id, path));
    if let Err(e) = finish_batch(app) {
        eprintln!("tag editor: {e}");
    }
    results
}

/// What a save changed: what undoing it takes back.
pub fn batch_changes(conn: &Connection, batch_id: i64) -> Result<Vec<TrackChange>, String> {
    let mut st = conn.prepare("SELECT track_id, file_path, changes FROM tag_edit_history WHERE batch_id = ?1").map_err(|e| e.to_string())?;
    let rows = st.query_map([batch_id], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?))).map_err(|e| e.to_string())?;
    rows.map(|r| {
        let (track_id, file_path, json) = r.map_err(|e| e.to_string())?;
        Ok(TrackChange { track_id, file_path, changes: serde_json::from_str(&json).map_err(|e| e.to_string())? })
    })
    .collect()
}

/// Apply `fields` to the file now at `path`: tags first, then a rename
/// (`HaloField::FileName` holds the new full path; only undo of older history
/// renames).
fn change_file(path: &str, fields: &[(EditField, Value)]) -> Result<(), String> {
    let tags: Vec<(Field, Value)> = fields
        .iter()
        .filter_map(|(f, v)| match f {
            EditField::Tag(t) => Some((*t, v.clone())),
            EditField::Halo(_) => None,
        })
        .collect();
    if !tags.is_empty() {
        halo_tags::write(path, &tags)?;
    }
    if let Some((_, Value::Text(Some(to)))) = fields.iter().find(|(f, _)| *f == EditField::Halo(HaloField::FileName)) {
        rename_song(path, to)?;
    }
    Ok(())
}

/// Rename a song file and its `.lrc` lyrics file, if it has one.
fn rename_song(from: &str, to: &str) -> Result<(), String> {
    let (f, t) = (Path::new(from), Path::new(to));
    let same_file = from.to_lowercase() == to.to_lowercase();
    if !same_file && t.exists() {
        return Err(format!("{} already exists", t.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    }
    std::fs::rename(f, t).map_err(|e| format!("Couldn't rename: {e}"))?;
    let (lf, lt) = (f.with_extension("lrc"), t.with_extension("lrc"));
    if lf.exists() && !lt.exists() {
        let _ = std::fs::rename(lf, lt);
    }
    Ok(())
}

/// How many saves of undo history to keep.
const KEEP_BATCHES: i64 = 20;

/// After a save: drop old undo history and tell every view the library
/// changed (once per save, not once per file).
fn finish_batch(app: &Backend) -> Result<(), String> {
    {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM tag_edit_history WHERE batch_id NOT IN
             (SELECT DISTINCT batch_id FROM tag_edit_history ORDER BY batch_id DESC LIMIT ?1)",
            [KEEP_BATCHES],
        )
        .map_err(|e| e.to_string())?;
        // A genre edit can turn a song into an audiobook (or back).
        crate::commands::audiobooks::reclassify(&conn)?;
    }
    app.emit(BackendEvent::LibraryChanged);
    Ok(())
}

/// The newest save that can be undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchInfo {
    pub batch_id: i64,
    pub files: i64,
}

pub fn last_batch(conn: &Connection) -> Result<Option<BatchInfo>, String> {
    conn.query_row(
        "SELECT batch_id, COUNT(*) FROM tag_edit_history
         GROUP BY batch_id ORDER BY batch_id DESC LIMIT 1",
        [],
        |r| Ok(BatchInfo { batch_id: r.get(0)?, files: r.get(1)? }),
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        e => Err(e.to_string()),
    })
}

/// The newest save, if it changed any of `ids`: the only save "Undo last
/// edit" may offer while editing these songs (undo always takes the newest
/// save, and one made on other songs shouldn't be undone from here).
pub fn last_batch_for(conn: &Connection, ids: &[i64]) -> Result<Option<BatchInfo>, String> {
    let Some(b) = last_batch(conn)? else { return Ok(None) };
    let mut st = conn
        .prepare("SELECT 1 FROM tag_edit_history WHERE batch_id = ?1 AND track_id = ?2")
        .map_err(|e| e.to_string())?;
    for id in ids {
        if st.exists(rusqlite::params![b.batch_id, id]).map_err(|e| e.to_string())? {
            return Ok(Some(b));
        }
    }
    Ok(None)
}

/// Put back the old values of every file in `batch_id`, then forget the
/// batch. Files that fail keep their history row so undo can be retried.
pub fn undo_batch(app: &Backend, batch_id: i64) -> Result<Vec<WriteResult>, String> {
    let results = undo_batch_in(app.db(), batch_id, |id, path| step_aside(app, id, path))?;
    {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        crate::commands::audiobooks::reclassify(&conn)?;
    }
    app.emit(BackendEvent::LibraryChanged);
    Ok(results)
}

fn undo_batch_in(db: &Mutex<Connection>, batch_id: i64, before: impl Fn(i64, &str)) -> Result<Vec<WriteResult>, String> {
    let _busy = crate::busy::Guard::new();
    let (rows, delims) = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT id, track_id, file_path, changes FROM tag_edit_history WHERE batch_id = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([batch_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        (rows, delimiters(&conn))
    };
    let results = rows
        .into_iter()
        .map(|(row_id, track_id, file_path, json)| {
            let result = serde_json::from_str::<Vec<FieldChange>>(&json)
                .map_err(|e| e.to_string())
                .and_then(|changes| {
                    // A renamed file is now at the new path.
                    let now = changes
                        .iter()
                        .find_map(|c| match (&c.field, &c.new) {
                            (EditField::Halo(HaloField::FileName), Value::Text(Some(p))) => Some(p.clone()),
                            _ => None,
                        })
                        .unwrap_or_else(|| file_path.clone());
                    let fields: Vec<(EditField, Value)> = changes.into_iter().map(|c| (c.field, c.old)).collect();
                    before(track_id, &now);
                    change_file(&now, &fields)?;
                    let conn = db.lock().map_err(|e| e.to_string())?;
                    update_db(&conn, track_id, &fields, &delims)?;
                    conn.execute("DELETE FROM tag_edit_history WHERE id = ?1", [row_id])
                        .map_err(|e| e.to_string())?;
                    Ok(())
                });
            WriteResult { track_id, file_path, error: result.err() }
        })
        .collect();
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = ",;|:&";

    /// A tiny valid WAV (0.01 s of silence, no tags) in its own temp dir.
    fn wav_file(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("halo-tag-editor-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        wav_in(&dir, "song.wav")
    }

    fn wav_in(dir: &Path, file: &str) -> std::path::PathBuf {
        let path = dir.join(file);
        let data = vec![0u8; 882]; // 441 frames, 16-bit mono, 44.1 kHz
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend(&(36 + data.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(&16u32.to_le_bytes());
        b.extend(&1u16.to_le_bytes()); // PCM
        b.extend(&1u16.to_le_bytes()); // mono
        b.extend(&44100u32.to_le_bytes());
        b.extend(&88200u32.to_le_bytes());
        b.extend(&2u16.to_le_bytes());
        b.extend(&16u16.to_le_bytes());
        b.extend(b"data");
        b.extend(&(data.len() as u32).to_le_bytes());
        b.extend(&data);
        std::fs::write(&path, b).unwrap();
        path
    }

    /// A minimal FLAC (STREAMINFO + PADDING, no tags) in its own temp dir.
    fn flac_file(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("halo-tag-editor-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("book.flac");
        let mut b = Vec::new();
        b.extend(b"fLaC");
        b.extend([0x00, 0x00, 0x00, 0x22]); // STREAMINFO, 34 bytes
        b.extend(4096u16.to_be_bytes());
        b.extend(4096u16.to_be_bytes());
        b.extend([0u8; 6]);
        let packed: u64 = (44100u64 << 44) | (15u64 << 36); // 44.1 kHz, mono, 16-bit
        b.extend(packed.to_be_bytes());
        b.extend([0u8; 16]); // MD5
        b.extend([0x81, 0x00, 0x04, 0x00]); // last block: PADDING, 1024 bytes
        b.extend([0u8; 1024]);
        std::fs::write(&path, b).unwrap();
        path
    }

    fn db_with(files: &[(i64, &str, &str)]) -> Mutex<Connection> {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        for (id, path, album) in files {
            conn.execute(
                "INSERT INTO tracks (id, file_path, title, album_name, track_number) VALUES (?1, ?2, ?3, ?4, ?1)",
                params![id, path, format!("T{id}"), album],
            )
            .unwrap();
        }
        Mutex::new(conn)
    }

    fn composer_ids(db: &Mutex<Connection>, name: &str) -> Vec<i64> {
        let conn = db.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT j.track_id FROM track_composers j JOIN composers c ON c.id = j.composer_id WHERE c.name = ?1 ORDER BY 1")
            .unwrap();
        let ids = stmt.query_map([name], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        ids
    }

    #[test]
    fn typed_values_are_parsed() {
        assert_eq!(parse(Field::Title, "  New  ", D).unwrap(), Value::Text(Some("New".into())));
        assert_eq!(parse(Field::Title, "   ", D).unwrap(), Value::Text(None));
        assert_eq!(parse(Field::Year, "1995", D).unwrap(), Value::Number(Some(1995)));
        assert_eq!(parse(Field::Year, "", D).unwrap(), Value::Number(None));
        assert!(parse(Field::Track, "3a", D).is_err());
        assert_eq!(parse(Field::Composers, "Deva; Ilaiyaraaja", D).unwrap(), Value::List(vec!["Deva".into(), "Ilaiyaraaja".into()]));
    }

    #[test]
    fn only_real_changes_are_planned() {
        let t = TrackTags {
            id: 1,
            file_path: "/m/a.mp3".into(),
            tags: Tags { title: Some("A".into()), composers: vec!["Deva, Ilaiyaraaja".into()], ..Default::default() },
            ..Default::default()
        };
        let same = [
            (Field::Title, Value::Text(Some(" A ".into()))),
            (Field::Composers, Value::List(vec!["Deva".into(), "Ilaiyaraaja".into()])),
        ];
        assert_eq!(track_change(&t, &same, D), None);
        let c = track_change(&t, &[(Field::Title, Value::Text(Some("B".into())))], D).unwrap();
        assert_eq!(
            c.changes,
            vec![FieldChange { field: Field::Title.into(), old: Value::Text(Some("A".into())), new: Value::Text(Some("B".into())) }]
        );
        // An unreadable file is never written.
        let bad = TrackTags { error: Some("x".into()), ..t };
        assert_eq!(track_change(&bad, &[(Field::Title, Value::Text(Some("B".into())))], D), None);
    }

    #[test]
    fn older_history_still_reads() {
        // As written before the tag code moved to halo_tags.
        let json = r#"[{"field":"FileName","old":{"Text":"/a.mp3"},"new":{"Text":"/b.mp3"}},
                       {"field":"Composers","old":{"List":["Deva"]},"new":{"List":[]}},
                       {"field":"ArtPath","old":{"Text":null},"new":{"Text":"/c.jpg"}},
                       {"field":"Cover","old":{"Pictures":[]},"new":{"Pictures":[["/c.jpg",3]]}}]"#;
        let got: Vec<FieldChange> = serde_json::from_str(json).unwrap();
        let fields: Vec<EditField> = got.iter().map(|c| c.field).collect();
        assert_eq!(
            fields,
            vec![
                EditField::Halo(HaloField::FileName),
                Field::Composers.into(),
                EditField::Halo(HaloField::ArtPath),
                Field::Cover.into(),
            ]
        );
        // And new history is written the same way.
        let back = serde_json::to_string(&got).unwrap();
        assert!(back.contains(r#""field":"FileName""#) && back.contains(r#""field":"Composers""#));
    }

    #[test]
    fn album_songs_come_in_track_order() {
        let db = db_with(&[(2, "/m/x/2.mp3", "X"), (1, "/m/x/1.mp3", " X "), (3, "/m/y/3.mp3", "Y")]);
        let conn = db.lock().unwrap();
        assert_eq!(album_track_ids(&conn, "X").unwrap(), vec![1, 2]);
        assert_eq!(album_track_ids(&conn, "Z").unwrap(), Vec::<i64>::new());
    }

    #[test]
    fn edit_one_song_then_undo() {
        let path = wav_file("song");
        let p = path.to_str().unwrap().to_string();
        let db = db_with(&[(1, &p, "Old album")]);
        halo_tags::write(&p, &[(Field::Title, Value::Text(Some("Old".into()))), (Field::Comment, Value::Text(Some("keep me".into())))])
            .unwrap();
        let before = load_tracks(&db, &[1]).unwrap().remove(0);
        assert_eq!(before.error, None);

        let fields: Vec<(Field, Value)> = [
            (Field::Title, "New"),
            (Field::Artists, "A. R. Rahman"),
            (Field::Album, "Roja"),
            (Field::AlbumArtists, "A. R. Rahman"),
            (Field::Year, "1992"),
            (Field::Track, "4"),
            (Field::Genres, "Film"),
            (Field::Composers, "Deva; Ilaiyaraaja"),
        ]
        .into_iter()
        .map(|(f, s)| (f, parse(f, s, D).unwrap()))
        .collect();
        let change = track_change(&before, &fields, D).unwrap();
        assert!(apply_changes(&db, 42, &[change], |_, _| {}).iter().all(|r| r.error.is_none()));

        let after = read_file(1, &p);
        assert_eq!(after.tags.title.as_deref(), Some("New"));
        assert_eq!(after.tags.composers, vec!["Deva", "Ilaiyaraaja"]);
        assert_eq!((after.tags.year, after.tags.track), (Some(1992), Some(4)));
        assert_eq!(after.tags.comment.as_deref(), Some("keep me"));
        {
            let conn = db.lock().unwrap();
            let (title, album, year): (String, String, i64) = conn
                .query_row("SELECT title, album_name, year FROM tracks WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap();
            assert_eq!((title.as_str(), album.as_str(), year), ("New", "Roja", 1992));
            assert_eq!(last_batch(&conn).unwrap(), Some(BatchInfo { batch_id: 42, files: 1 }));
            assert_eq!(last_batch_for(&conn, &[7, 1]).unwrap(), Some(BatchInfo { batch_id: 42, files: 1 }));
            // Another song's dialog doesn't offer to undo this save.
            assert_eq!(last_batch_for(&conn, &[7]).unwrap(), None);
        }
        assert_eq!(composer_ids(&db, "Ilaiyaraaja"), vec![1]);

        assert!(undo_batch_in(&db, 42, |_, _| {}).unwrap().iter().all(|r| r.error.is_none()));
        assert_eq!(read_file(1, &p), before);
        {
            let conn = db.lock().unwrap();
            assert_eq!(last_batch(&conn).unwrap(), None);
            let title: String = conn.query_row("SELECT title FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
            assert_eq!(title, "Old");
        }
        assert!(composer_ids(&db, "Ilaiyaraaja").is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn edit_an_album_then_undo() {
        let dir = wav_file("album").parent().unwrap().to_path_buf();
        let (a, b) = (wav_in(&dir, "1.wav"), wav_in(&dir, "2.wav"));
        let (a, b) = (a.to_str().unwrap().to_string(), b.to_str().unwrap().to_string());
        let db = db_with(&[(1, &a, "Album"), (2, &b, "Album")]);
        let album = (Field::Album, Value::Text(Some("Album".into())));
        halo_tags::write(&a, &[album.clone(), (Field::Artists, Value::List(vec!["Singer A".into()]))]).unwrap();
        halo_tags::write(&b, &[album, (Field::Artists, Value::List(vec!["Singer B".into()]))]).unwrap();
        let ids = album_track_ids(&db.lock().unwrap(), "Album").unwrap();
        let tracks = load_tracks(&db, &ids).unwrap();

        // Shared fields for every song (the artists differ, so they're left
        // alone), plus each song's own title and track number.
        let shared = vec![(Field::Album, Value::Text(Some("Album (Remastered)".into()))), (Field::Year, Value::Number(Some(2001)))];
        let plan: Vec<TrackChange> = tracks
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let mut f = shared.clone();
                f.push((Field::Title, Value::Text(Some(format!("Song {}", i + 1)))));
                f.push((Field::Track, Value::Number(Some(i as u32 + 1))));
                track_change(t, &f, D)
            })
            .collect();
        assert_eq!(plan.len(), 2);
        assert!(apply_changes(&db, 7, &plan, |_, _| {}).iter().all(|r| r.error.is_none()));
        let (ra, rb) = (read_file(1, &a), read_file(2, &b));
        assert_eq!((ra.tags.album.as_deref(), ra.tags.title.as_deref(), ra.tags.track), (Some("Album (Remastered)"), Some("Song 1"), Some(1)));
        assert_eq!((rb.tags.year, rb.tags.title.as_deref(), rb.tags.track), (Some(2001), Some("Song 2"), Some(2)));
        assert_eq!((ra.tags.artists, rb.tags.artists), (vec!["Singer A".to_string()], vec!["Singer B".to_string()]));
        assert_eq!(album_track_ids(&db.lock().unwrap(), "Album (Remastered)").unwrap(), vec![1, 2]);

        assert!(undo_batch_in(&db, 7, |_, _| {}).unwrap().iter().all(|r| r.error.is_none()));
        assert_eq!(load_tracks(&db, &ids).unwrap(), tracks);
        assert_eq!(album_track_ids(&db.lock().unwrap(), "Album").unwrap(), vec![1, 2]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn edit_a_book() {
        // FLAC: WAV's RIFF INFO tag has no place for the book fields.
        let path = flac_file("book");
        let p = path.to_str().unwrap().to_string();
        let db = db_with(&[(1, &p, "")]);
        db.lock().unwrap().execute("UPDATE tracks SET kind = 'audiobook' WHERE id = 1", []).unwrap();
        let t = load_tracks(&db, &[1]).unwrap().remove(0);
        assert!(t.audiobook);
        let fields: Vec<(Field, Value)> = [
            (Field::Album, "The Great Hunt"),
            (Field::Narrator, "Michael Kramer; Kate Reading"),
            (Field::Series, "The Wheel of Time"),
            (Field::SeriesPart, "2"),
            (Field::Description, "The second book."),
        ]
        .into_iter()
        .map(|(f, s)| (f, parse(f, s, D).unwrap()))
        .collect();
        let c = track_change(&t, &fields, D).unwrap();
        assert!(apply_changes(&db, 9, &[c], |_, _| {}).iter().all(|r| r.error.is_none()));
        let r = read_file(1, &p);
        assert_eq!(r.tags.series.as_deref(), Some("The Wheel of Time"));
        assert_eq!(r.tags.description.as_deref(), Some("The second book."));
        let conn = db.lock().unwrap();
        let (narrator, series, part): (String, String, String) = conn
            .query_row("SELECT narrator, series, series_part FROM tracks WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!((narrator.as_str(), series.as_str(), part.as_str()), ("Michael Kramer; Kate Reading", "The Wheel of Time", "2"));
        drop(conn);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn cover_saves_and_undoes() {
        let path = wav_file("cover");
        let dir = path.parent().unwrap().to_path_buf();
        let cache = dir.join("cache");
        let p = path.to_str().unwrap().to_string();
        // A "cover" image: any bytes will do for the tag.
        let img = dir.join("new.png");
        std::fs::write(&img, b"\x89PNG fake image").unwrap();
        let img = img.to_string_lossy().into_owned();
        let db = db_with(&[(1, &p, "")]);
        db.lock().unwrap().execute("UPDATE tracks SET album_art_path = '/old/folder.jpg' WHERE id = 1", []).unwrap();
        let t = load_tracks(&db, &[1]).unwrap().remove(0);
        assert_eq!(t.art_path.as_deref(), Some("/old/folder.jpg"));

        let changes = cover_changes_in(&cache, std::slice::from_ref(&t), &img).unwrap();
        assert_eq!(changes[0].changes[0].old, Value::Pictures(vec![])); // no embedded cover yet
        assert!(apply_changes(&db, 5, &changes, |_, _| {}).iter().all(|r| r.error.is_none()));
        let embedded = cover_pictures(&p, &cache).unwrap();
        assert_eq!(embedded.len(), 1);
        assert_eq!(embedded[0].1, 3); // front cover
        assert_eq!(std::fs::read(&embedded[0].0).unwrap(), b"\x89PNG fake image");
        let embedded = embedded[0].0.clone();
        let shown = |db: &Mutex<Connection>| -> Option<String> {
            db.lock().unwrap().query_row("SELECT album_art_path FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap()
        };
        assert_eq!(shown(&db).as_deref(), Some(img.as_str()));
        let size: Option<i64> = db.lock().unwrap().query_row("SELECT cover_bytes FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(size, Some(15));
        // Same image again: nothing to do.
        let again = load_tracks(&db, &[1]).unwrap();
        assert!(cover_changes_in(&cache, &again, &embedded).unwrap().is_empty());

        assert!(undo_batch_in(&db, 5, |_, _| {}).unwrap().iter().all(|r| r.error.is_none()));
        assert!(cover_pictures(&p, &cache).unwrap().is_empty());
        assert_eq!(shown(&db).as_deref(), Some("/old/folder.jpg"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn older_rename_history_still_undoes() {
        let path = wav_file("rename");
        let dir = path.parent().unwrap().to_path_buf();
        let (old, new) = (path.to_str().unwrap().to_string(), dir.join("renamed.wav").to_string_lossy().into_owned());
        std::fs::rename(&old, &new).unwrap();
        std::fs::write(dir.join("renamed.lrc"), "[00:00]x").unwrap();
        let db = db_with(&[(1, &new, "")]);
        let json = format!(r#"[{{"field":"FileName","old":{{"Text":"{old}"}},"new":{{"Text":"{new}"}}}}]"#);
        db.lock()
            .unwrap()
            .execute(
                "INSERT INTO tag_edit_history (batch_id, track_id, file_path, changes, created_at) VALUES (3, 1, ?1, ?2, 0)",
                params![old, json],
            )
            .unwrap();
        assert!(undo_batch_in(&db, 3, |_, _| {}).unwrap().iter().all(|r| r.error.is_none()));
        assert!(Path::new(&old).exists() && dir.join("song.lrc").exists());
        let p: String = db.lock().unwrap().query_row("SELECT file_path FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(p, old);
        let _ = std::fs::remove_dir_all(dir);
    }
}
