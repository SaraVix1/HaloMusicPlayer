//! Tag editor window (bulk editing): browse the library by a field, load the
//! matching tracks' tags from their files, work out exactly what a bulk edit
//! changes per file (`plan`), write only those fields (`apply_changes`) and
//! undo the last batch (`undo_batch`).
//!
//! Multi-value fields (artists, album artists, composers, genres) are read as
//! the raw tag items and compared *split* by the scan delimiters, the same way
//! the scanner fills the database. Fields a bulk edit doesn't touch are never
//! rewritten. Each written file's old values go into `tag_edit_history`, so a
//! batch can be undone exactly (raw items restored as they were).

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, ItemValue, Tag, TagItem, TagType};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::backend::{Backend, BackendEvent};
use crate::scanner::book_tags::{self, BookField};
use crate::scanner::{read_scan_options, split_multi};

// ── Fields and values ─────────────────────────────────────────────────────────

/// Library field the left panel browses by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BrowseField {
    Composer,
    Artist,
    AlbumArtist,
    Album,
    Genre,
    Year,
    Folder,
}

impl BrowseField {
    pub const ALL: [BrowseField; 7] = [
        BrowseField::Composer,
        BrowseField::Artist,
        BrowseField::AlbumArtist,
        BrowseField::Album,
        BrowseField::Genre,
        BrowseField::Year,
        BrowseField::Folder,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BrowseField::Composer => "Composer",
            BrowseField::Artist => "Artist",
            BrowseField::AlbumArtist => "Album artist",
            BrowseField::Album => "Album",
            BrowseField::Genre => "Genre",
            BrowseField::Year => "Year",
            BrowseField::Folder => "Folder",
        }
    }

    /// The tag field a merge rewrites (Year and Folder can't be merged).
    pub fn tag_field(self) -> Option<Field> {
        match self {
            BrowseField::Composer => Some(Field::Composers),
            BrowseField::Artist => Some(Field::Artists),
            BrowseField::AlbumArtist => Some(Field::AlbumArtists),
            BrowseField::Genre => Some(Field::Genres),
            BrowseField::Album => Some(Field::Album),
            BrowseField::Year | BrowseField::Folder => None,
        }
    }

    /// Names of people, which MusicBrainz can look up.
    pub fn is_person(self) -> bool {
        matches!(self, BrowseField::Composer | BrowseField::Artist | BrowseField::AlbumArtist)
    }

    /// (name table, junction table, junction column) for multi-value fields.
    fn junction(self) -> Option<(&'static str, &'static str, &'static str)> {
        match self {
            BrowseField::Composer => Some(("composers", "track_composers", "composer_id")),
            BrowseField::Artist => Some(("artists", "track_artists", "artist_id")),
            BrowseField::AlbumArtist => Some(("album_artists", "track_album_artists", "album_artist_id")),
            BrowseField::Genre => Some(("genres", "track_genres", "genre_id")),
            _ => None,
        }
    }
}

impl std::fmt::Display for BrowseField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// A tag field the editor can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Field {
    Title,
    Album,
    Artists,
    AlbumArtists,
    Composers,
    Genres,
    Year,
    Track,
    TrackTotal,
    Disc,
    DiscTotal,
    Comment,
    Publisher,
    Copyright,
    Language,
    Lyricist,
    Conductor,
    Bpm,
    OriginalDate,
    Mood,
    Isrc,
    SortTitle,
    SortArtist,
    SortAlbumArtist,
    SortAlbum,
    /// Audiobooks (`scanner::book_tags`): narrator(s), series name and number,
    /// description.
    Narrator,
    Series,
    SeriesPart,
    Description,
    /// The file's path (rename). Not a tag and not in `ALL`; its value is the
    /// full path.
    FileName,
    /// The embedded cover: the front-cover pictures, or if there are none the
    /// first picture (what Halo's scanner shows). `Value::Pictures`; not in
    /// `ALL`.
    Cover,
    /// The cover Halo shows (`tracks.album_art_path`), changed alongside
    /// `Cover` so undo restores it exactly. Database only; not in `ALL`.
    ArtPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number,
    List,
}

impl Field {
    pub const ALL: [Field; 29] = [
        Field::Title,
        Field::Artists,
        Field::Album,
        Field::AlbumArtists,
        Field::Composers,
        Field::Genres,
        Field::Year,
        Field::Track,
        Field::TrackTotal,
        Field::Disc,
        Field::DiscTotal,
        Field::Comment,
        Field::Publisher,
        Field::Copyright,
        Field::Language,
        Field::Lyricist,
        Field::Conductor,
        Field::Bpm,
        Field::OriginalDate,
        Field::Mood,
        Field::Isrc,
        Field::SortTitle,
        Field::SortArtist,
        Field::SortAlbumArtist,
        Field::SortAlbum,
        Field::Narrator,
        Field::Series,
        Field::SeriesPart,
        Field::Description,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Field::Title => "Title",
            Field::Album => "Album",
            Field::Artists => "Artist",
            Field::AlbumArtists => "Album artist",
            Field::Composers => "Composer",
            Field::Genres => "Genre",
            Field::Year => "Year",
            Field::Track => "Track #",
            Field::TrackTotal => "Track total",
            Field::Disc => "Disc #",
            Field::DiscTotal => "Disc total",
            Field::Comment => "Comment",
            Field::Publisher => "Publisher",
            Field::Copyright => "Copyright",
            Field::Language => "Language",
            Field::Lyricist => "Lyricist",
            Field::Conductor => "Conductor",
            Field::Bpm => "BPM",
            Field::OriginalDate => "Original date",
            Field::Mood => "Mood",
            Field::Isrc => "ISRC",
            Field::SortTitle => "Sort title",
            Field::SortArtist => "Sort artist",
            Field::SortAlbumArtist => "Sort album artist",
            Field::SortAlbum => "Sort album",
            Field::Narrator => "Narrator",
            Field::Series => "Series",
            Field::SeriesPart => "Series number",
            Field::Description => "Description",
            Field::FileName => "File name",
            Field::Cover => "Cover",
            Field::ArtPath => "Cover in Halo",
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Field::Artists | Field::AlbumArtists | Field::Composers | Field::Genres | Field::Lyricist | Field::Narrator => {
                Kind::List
            }
            Field::Year | Field::Track | Field::TrackTotal | Field::Disc | Field::DiscTotal | Field::Bpm => Kind::Number,
            _ => Kind::Text,
        }
    }
}

/// A field's value. Lists hold the raw tag items (one item may still contain
/// several delimited names, e.g. "A, B").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Text(Option<String>),
    Number(Option<u32>),
    List(Vec<String>),
    /// Cover pictures: (image file, ID3 picture type), in tag order.
    Pictures(Vec<(String, u8)>),
}

impl Value {
    /// For display / comparison: lists split by the scan delimiters and joined
    /// with "; ", empty as "".
    pub fn display(&self, delims: &str) -> String {
        match self {
            Value::Text(v) => v.clone().unwrap_or_default(),
            Value::Number(n) => n.map(|n| n.to_string()).unwrap_or_default(),
            Value::List(items) => split_multi(items, delims).join("; "),
            Value::Pictures(p) if p.is_empty() => String::new(),
            Value::Pictures(p) => p.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>().join("; "),
        }
    }
}

/// One track's editable tags, as read from its file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackTags {
    pub id: i64,
    pub file_path: String,
    /// Set when the file couldn't be read; such rows can't be edited.
    pub error: Option<String>,
    pub title: Option<String>,
    pub album: Option<String>,
    pub artists: Vec<String>,
    pub album_artists: Vec<String>,
    pub composers: Vec<String>,
    pub genres: Vec<String>,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub comment: Option<String>,
    pub publisher: Option<String>,
    pub copyright: Option<String>,
    pub language: Option<String>,
    pub lyricist: Vec<String>,
    pub conductor: Option<String>,
    pub bpm: Option<u32>,
    pub original_date: Option<String>,
    pub mood: Option<String>,
    pub isrc: Option<String>,
    pub sort_title: Option<String>,
    pub sort_artist: Option<String>,
    pub sort_album_artist: Option<String>,
    pub sort_album: Option<String>,
    pub narrator: Vec<String>,
    pub series: Option<String>,
    pub series_part: Option<String>,
    pub description: Option<String>,
    /// The cover Halo shows for this song (from the database).
    pub art_path: Option<String>,
    /// An audiobook in Halo's library (the editor then shows book fields).
    pub audiobook: bool,
}

impl TrackTags {
    pub fn get(&self, f: Field) -> Value {
        match f {
            Field::Title => Value::Text(self.title.clone()),
            Field::Album => Value::Text(self.album.clone()),
            Field::Artists => Value::List(self.artists.clone()),
            Field::AlbumArtists => Value::List(self.album_artists.clone()),
            Field::Composers => Value::List(self.composers.clone()),
            Field::Genres => Value::List(self.genres.clone()),
            Field::Year => Value::Number(self.year),
            Field::Track => Value::Number(self.track),
            Field::TrackTotal => Value::Number(self.track_total),
            Field::Disc => Value::Number(self.disc),
            Field::DiscTotal => Value::Number(self.disc_total),
            Field::Comment => Value::Text(self.comment.clone()),
            Field::Publisher => Value::Text(self.publisher.clone()),
            Field::Copyright => Value::Text(self.copyright.clone()),
            Field::Language => Value::Text(self.language.clone()),
            Field::Lyricist => Value::List(self.lyricist.clone()),
            Field::Conductor => Value::Text(self.conductor.clone()),
            Field::Bpm => Value::Number(self.bpm),
            Field::OriginalDate => Value::Text(self.original_date.clone()),
            Field::Mood => Value::Text(self.mood.clone()),
            Field::Isrc => Value::Text(self.isrc.clone()),
            Field::SortTitle => Value::Text(self.sort_title.clone()),
            Field::SortArtist => Value::Text(self.sort_artist.clone()),
            Field::SortAlbumArtist => Value::Text(self.sort_album_artist.clone()),
            Field::SortAlbum => Value::Text(self.sort_album.clone()),
            Field::Narrator => Value::List(self.narrator.clone()),
            Field::Series => Value::Text(self.series.clone()),
            Field::SeriesPart => Value::Text(self.series_part.clone()),
            Field::Description => Value::Text(self.description.clone()),
            Field::FileName => Value::Text(Some(self.file_path.clone())),
            // The embedded cover isn't read with the tags (see `cover_changes`).
            Field::Cover => Value::Pictures(Vec::new()),
            Field::ArtPath => Value::Text(self.art_path.clone()),
        }
    }

    pub fn set(&mut self, f: Field, v: Value) {
        let text = |v: Value| match v {
            Value::Text(t) => t,
            _ => None,
        };
        let num = |v: Value| match v {
            Value::Number(n) => n,
            _ => None,
        };
        let list = |v: Value| match v {
            Value::List(l) => l,
            _ => Vec::new(),
        };
        match f {
            Field::Title => self.title = text(v),
            Field::Album => self.album = text(v),
            Field::Artists => self.artists = list(v),
            Field::AlbumArtists => self.album_artists = list(v),
            Field::Composers => self.composers = list(v),
            Field::Genres => self.genres = list(v),
            Field::Year => self.year = num(v),
            Field::Track => self.track = num(v),
            Field::TrackTotal => self.track_total = num(v),
            Field::Disc => self.disc = num(v),
            Field::DiscTotal => self.disc_total = num(v),
            Field::Comment => self.comment = text(v),
            Field::Publisher => self.publisher = text(v),
            Field::Copyright => self.copyright = text(v),
            Field::Language => self.language = text(v),
            Field::Lyricist => self.lyricist = list(v),
            Field::Conductor => self.conductor = text(v),
            Field::Bpm => self.bpm = num(v),
            Field::OriginalDate => self.original_date = text(v),
            Field::Mood => self.mood = text(v),
            Field::Isrc => self.isrc = text(v),
            Field::SortTitle => self.sort_title = text(v),
            Field::SortArtist => self.sort_artist = text(v),
            Field::SortAlbumArtist => self.sort_album_artist = text(v),
            Field::SortAlbum => self.sort_album = text(v),
            Field::Narrator => self.narrator = list(v),
            Field::Series => self.series = text(v),
            Field::SeriesPart => self.series_part = text(v),
            Field::Description => self.description = text(v),
            Field::FileName => self.file_path = text(v).unwrap_or_default(),
            Field::Cover => {}
            Field::ArtPath => self.art_path = text(v),
        }
    }

    pub fn file_name(&self) -> &str {
        Path::new(&self.file_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&self.file_path)
    }
}

// ── Edits and the change plan ─────────────────────────────────────────────────

/// What to do to a multi-value field on every selected track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListOp {
    Replace(Vec<String>),
    Add(Vec<String>),
    Remove(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// Set a text / number field on every track (`None` clears it).
    Set(Value),
    List(ListOp),
    /// Merge names: every value matching (ignoring case) a name in `.0`
    /// becomes `.1`; other values stay. Works on text and list fields.
    Rename(Vec<String>, String),
    /// Find & replace inside text and list values.
    Replace(FindReplace),
}

/// A find & replace: `find` → `with`, optionally matching case / whole words.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FindReplace {
    pub find: String,
    pub with: String,
    pub match_case: bool,
    pub whole_word: bool,
}

impl FindReplace {
    /// `s` with every match replaced, or `None` when nothing matched. Runs
    /// of spaces a replacement leaves behind collapse to one and the ends are
    /// trimmed ("Song (Remix) Live" − "(Remix)" → "Song Live").
    pub fn apply(&self, s: &str) -> Option<String> {
        let find: Vec<char> = self.find.chars().collect();
        if find.is_empty() {
            return None;
        }
        let chars: Vec<char> = s.chars().collect();
        let same = |a: char, b: char| {
            if self.match_case { a == b } else { a == b || a.to_lowercase().eq(b.to_lowercase()) }
        };
        let is_word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
        let mut out = String::with_capacity(s.len());
        let (mut i, mut hit) = (0, false);
        while i < chars.len() {
            let fits = i + find.len() <= chars.len()
                && chars[i..i + find.len()].iter().zip(&find).all(|(a, b)| same(*a, *b))
                && (!self.whole_word
                    || (!is_word(i.checked_sub(1).and_then(|j| chars.get(j))) && !is_word(chars.get(i + find.len()))));
            if fits {
                out.push_str(&self.with);
                i += find.len();
                hit = true;
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        hit.then(|| out.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

/// The edits the user made in the form: only these fields are touched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BulkEdit {
    pub ops: Vec<(Field, Op)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: Field,
    pub old: Value,
    pub new: Value,
}

/// Everything one file will get, for the preview and for writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackChange {
    pub track_id: i64,
    pub file_path: String,
    pub changes: Vec<FieldChange>,
}

fn clean_text(v: &Option<String>) -> Option<String> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

fn contains_ci(list: &[String], name: &str) -> bool {
    list.iter().any(|x| x.eq_ignore_ascii_case(name))
}

/// The new value of `f` on a track after `op`, or `None` when it stays as is.
fn apply_op(old: &Value, op: &Op, delims: &str) -> Option<Value> {
    match (old, op) {
        (Value::Text(o), Op::Set(Value::Text(n))) => {
            let n = clean_text(n);
            (clean_text(o) != n).then_some(Value::Text(n))
        }
        (Value::Number(o), Op::Set(Value::Number(n))) => (o != n).then_some(Value::Number(*n)),
        (Value::Text(o), Op::Rename(from, to)) => {
            let cur = o.as_deref().map(str::trim).unwrap_or("");
            (!cur.is_empty() && contains_ci(from, cur) && cur != to.trim()).then(|| Value::Text(Some(to.trim().to_string())))
        }
        (Value::Text(o), Op::Replace(fr)) => {
            let new = fr.apply(o.as_deref()?)?;
            let new = (!new.is_empty()).then_some(new);
            (new != *o).then_some(Value::Text(new))
        }
        (Value::List(raw), Op::Replace(fr)) => {
            let current = split_multi(raw, delims);
            let mut new: Vec<String> = Vec::new();
            for c in &current {
                let v = fr.apply(c).unwrap_or_else(|| c.clone());
                if !v.is_empty() && !contains_ci(&new, &v) {
                    new.push(v);
                }
            }
            (new != current).then_some(Value::List(new))
        }
        (Value::List(raw), Op::Rename(from, to)) => {
            let current = split_multi(raw, delims);
            let mut new: Vec<String> = Vec::new();
            for c in &current {
                let v = if contains_ci(from, c) { to.trim().to_string() } else { c.clone() };
                if !contains_ci(&new, &v) {
                    new.push(v);
                }
            }
            (new != current).then_some(Value::List(new))
        }
        (Value::List(raw), Op::List(lop)) => {
            let current = split_multi(raw, delims);
            let new: Vec<String> = match lop {
                ListOp::Replace(names) => split_multi(names, delims),
                ListOp::Add(names) => {
                    let mut out = current.clone();
                    for n in split_multi(names, delims) {
                        if !contains_ci(&out, &n) {
                            out.push(n);
                        }
                    }
                    out
                }
                ListOp::Remove(names) => {
                    let names = split_multi(names, delims);
                    current.iter().filter(|c| !contains_ci(&names, c)).cloned().collect()
                }
            };
            (new != current).then_some(Value::List(new))
        }
        _ => None,
    }
}

/// Work out exactly what `edit` changes on each of `tracks` (unreadable files
/// and fields that would stay the same are left out).
pub fn plan(tracks: &[TrackTags], edit: &BulkEdit, delims: &str) -> Vec<TrackChange> {
    tracks
        .iter()
        .filter(|t| t.error.is_none())
        .filter_map(|t| {
            let changes: Vec<FieldChange> = edit
                .ops
                .iter()
                .filter_map(|(f, op)| {
                    let old = t.get(*f);
                    apply_op(&old, op, delims).map(|new| FieldChange { field: *f, old, new })
                })
                .collect();
            (!changes.is_empty()).then(|| TrackChange {
                track_id: t.id,
                file_path: t.file_path.clone(),
                changes,
            })
        })
        .collect()
}

// ── Browsing ──────────────────────────────────────────────────────────────────

/// A value of the browsed field with how many tracks have it. An empty name
/// stands for tracks where the field is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameCount {
    pub name: String,
    pub count: i64,
}

fn parent_dir(path: &str) -> String {
    Path::new(path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn query_pairs(conn: &Connection, sql: &str) -> Result<Vec<(String, i64)>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, i64>(1)?)))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// Every value of `field` with its track count, sorted by name; tracks with
/// the field empty come first as `""` (when there are any).
pub fn list_names(conn: &Connection, field: BrowseField) -> Result<Vec<NameCount>, String> {
    let mut pairs: Vec<(String, i64)> = match field {
        f if f.junction().is_some() => {
            let (table, junction, col) = f.junction().unwrap();
            let mut v = query_pairs(
                conn,
                &format!(
                    "SELECT n.name, COUNT(DISTINCT j.track_id) FROM {table} n
                     JOIN {junction} j ON j.{col} = n.id
                     GROUP BY n.id ORDER BY n.name COLLATE NOCASE"
                ),
            )?;
            let empty: i64 = conn
                .query_row(
                    &format!(
                        "SELECT COUNT(*) FROM tracks t
                         WHERE NOT EXISTS (SELECT 1 FROM {junction} j WHERE j.track_id = t.id)"
                    ),
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            v.insert(0, (String::new(), empty));
            v
        }
        BrowseField::Album => query_pairs(
            conn,
            "SELECT COALESCE(TRIM(album_name), ''), COUNT(*) FROM tracks
             GROUP BY 1 ORDER BY 1 COLLATE NOCASE",
        )?,
        BrowseField::Year => query_pairs(
            conn,
            "SELECT COALESCE(CAST(year AS TEXT), ''), COUNT(*) FROM tracks
             GROUP BY 1 ORDER BY 1 DESC",
        )?,
        _ => {
            // Folder: the directory each file is in.
            let mut stmt = conn.prepare("SELECT file_path FROM tracks").map_err(|e| e.to_string())?;
            let paths = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            let mut counts: std::collections::BTreeMap<String, i64> = Default::default();
            for p in paths {
                *counts.entry(parent_dir(&p)).or_default() += 1;
            }
            counts.into_iter().collect()
        }
    };
    // Year sorts newest first, but "no year" belongs at the top like the rest.
    if let Some(i) = pairs.iter().position(|(n, _)| n.is_empty()) {
        let e = pairs.remove(i);
        pairs.insert(0, e);
    }
    Ok(pairs
        .into_iter()
        .filter(|(_, c)| *c > 0)
        .map(|(name, count)| NameCount { name, count })
        .collect())
}

/// Ids of the tracks that have any of `names` in `field`, in album order.
pub fn track_ids_for(conn: &Connection, field: BrowseField, names: &[String]) -> Result<Vec<i64>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, file_path, COALESCE(TRIM(album_name), ''), COALESCE(CAST(year AS TEXT), '')
             FROM tracks
             ORDER BY album_name COLLATE NOCASE, disc_number, track_number, title COLLATE NOCASE",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    let wanted: HashSet<&str> = names.iter().map(String::as_str).collect();
    let keep: HashSet<i64> = match field.junction() {
        Some((table, junction, col)) => {
            let mut ids = HashSet::new();
            let mut by_name = conn
                .prepare(&format!(
                    "SELECT j.track_id FROM {junction} j JOIN {table} n ON n.id = j.{col} WHERE n.name = ?1"
                ))
                .map_err(|e| e.to_string())?;
            for name in names.iter().filter(|n| !n.is_empty()) {
                let found = by_name
                    .query_map([name], |r| r.get::<_, i64>(0))
                    .map_err(|e| e.to_string())?;
                for id in found {
                    ids.insert(id.map_err(|e| e.to_string())?);
                }
            }
            if wanted.contains("") {
                let mut empty = conn
                    .prepare(&format!(
                        "SELECT t.id FROM tracks t
                         WHERE NOT EXISTS (SELECT 1 FROM {junction} j WHERE j.track_id = t.id)"
                    ))
                    .map_err(|e| e.to_string())?;
                for id in empty.query_map([], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())? {
                    ids.insert(id.map_err(|e| e.to_string())?);
                }
            }
            ids
        }
        None => rows
            .iter()
            .filter(|(_, path, album, year)| {
                let v = match field {
                    BrowseField::Album => album.clone(),
                    BrowseField::Year => year.clone(),
                    _ => parent_dir(path),
                };
                wanted.contains(v.as_str())
            })
            .map(|(id, ..)| *id)
            .collect(),
    };
    Ok(rows.into_iter().map(|(id, ..)| id).filter(|id| keep.contains(id)).collect())
}

// ── Similar names and merging ─────────────────────────────────────────────────

/// Fold a name for comparison: lowercase, common Latin accents removed, and
/// everything but letters and digits dropped ("A.R. Rahman" → "arrahman").
pub fn name_key(name: &str) -> String {
    const FOLD: [(&str, char); 7] = [
        ("àáâãäåāăą", 'a'),
        ("çćč", 'c'),
        ("èéêëēėęě", 'e'),
        ("ìíîïīį", 'i'),
        ("ñńň", 'n'),
        ("òóôõöøō", 'o'),
        ("ùúûüūů", 'u'),
    ];
    name.chars()
        .flat_map(char::to_lowercase)
        .map(|c| FOLD.iter().find(|(set, _)| set.contains(c)).map_or(c, |(_, to)| *to))
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// 0..=1: how alike two names look once folded (1 = same spelling apart from
/// dots, spaces, case and accents).
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (name_key(a).chars().collect(), name_key(b).chars().collect());
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 0.0;
    }
    1.0 - levenshtein(&a, &b) as f32 / longest as f32
}

/// Names at least this alike are suggested.
pub const SIMILAR_AT: f32 = 0.8;

/// Other names in `names` that look like `target`, most alike first. Only
/// suggestions: e.g. "Hariharan" / "Haricharan" are different singers.
pub fn similar_names(names: &[NameCount], target: &str, limit: usize) -> Vec<NameCount> {
    let mut scored: Vec<(f32, &NameCount)> = names
        .iter()
        .filter(|n| !n.name.is_empty() && n.name != target)
        .map(|n| (similarity(&n.name, target), n))
        .filter(|(s, _)| *s >= SIMILAR_AT)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.count.cmp(&a.1.count)));
    scored.into_iter().take(limit).map(|(_, n)| n.clone()).collect()
}

/// The changes that merge the names `from` into `to` in `field` (only the
/// matching value changes in each file).
pub fn merge_changes(db: &Mutex<Connection>, field: BrowseField, from: &[String], to: &str) -> Result<Vec<TrackChange>, String> {
    let tag_field = field.tag_field().ok_or("This field can't be merged.")?;
    let to = to.trim();
    if to.is_empty() {
        return Err("Type the spelling to keep.".into());
    }
    let (ids, delims) = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        (track_ids_for(&conn, field, from)?, delimiters(&conn))
    };
    let tracks = load_tracks(db, &ids)?;
    let edit = BulkEdit { ops: vec![(tag_field, Op::Rename(from.to_vec(), to.to_string()))] };
    Ok(plan(&tracks, &edit, &delims))
}

// ── Cover ─────────────────────────────────────────────────────────────────────

fn mime_of(path: &str) -> lofty::picture::MimeType {
    use lofty::picture::MimeType;
    match Path::new(path).extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
        Some("png") => MimeType::Png,
        Some("gif") => MimeType::Gif,
        Some("bmp") => MimeType::Bmp,
        Some("tif" | "tiff") => MimeType::Tiff,
        _ => MimeType::Jpeg,
    }
}

/// Where "the cover" sits among the tag's pictures, and which pictures it
/// is: every front-cover picture, or else the first picture of any type
/// (many downloads store the cover as "media" or "other").
fn cover_slots(pics: &[lofty::picture::Picture]) -> (usize, Vec<usize>) {
    use lofty::picture::PictureType;
    let fronts: Vec<usize> = pics.iter().enumerate().filter(|(_, p)| p.pic_type() == PictureType::CoverFront).map(|(i, _)| i).collect();
    match (fronts.first(), pics.is_empty()) {
        (Some(&first), _) => (first, fronts),
        (None, false) => (0, vec![0]),
        (None, true) => (0, Vec::new()),
    }
}

/// Replace the cover pictures (see `cover_slots`) with `new`, in the same
/// place. Other pictures (back cover, artist photos…) stay where they are.
fn set_cover(tag: &mut Tag, new: &[(String, u8)]) -> Result<(), String> {
    use lofty::picture::{Picture, PictureType};
    let mut pics: Vec<Picture> = tag.pictures().to_vec();
    let (at, old) = cover_slots(&pics);
    for i in old.iter().rev() {
        pics.remove(*i);
    }
    let mut insert = Vec::new();
    for (path, kind) in new {
        let bytes = std::fs::read(path).map_err(|e| format!("Can't read the cover image: {e}"))?;
        insert.push(Picture::new_unchecked(PictureType::from_u8(*kind), Some(mime_of(path)), None, bytes));
    }
    let at = at.min(pics.len());
    pics.splice(at..at, insert);
    while !tag.pictures().is_empty() {
        tag.remove_picture(0);
    }
    for p in pics {
        tag.push_picture(p);
    }
    Ok(())
}

/// The file's cover pictures (see `cover_slots`), as they are.
pub(crate) fn read_cover(path: &str) -> Result<Vec<lofty::picture::Picture>, String> {
    guarded(|| {
        let tagged = Probe::open(path).and_then(|p| p.read()).map_err(|e| e.to_string())?;
        let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else { return Ok(Vec::new()) };
        let pics = tag.pictures();
        Ok(cover_slots(pics).1.into_iter().map(|i| pics[i].clone()).collect())
    })
}

/// The file's cover pictures (see `cover_slots`), saved in `cache_dir`.
fn cover_pictures(path: &str, cache_dir: &Path) -> Result<Vec<(String, u8)>, String> {
    guarded(|| {
        let tagged = Probe::open(path).and_then(|p| p.read()).map_err(|e| e.to_string())?;
        let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else { return Ok(Vec::new()) };
        let pics = tag.pictures();
        let (_, slots) = cover_slots(pics);
        slots
            .into_iter()
            .map(|i| crate::scanner::art::cache_picture(&pics[i], cache_dir).map(|p| (p, pics[i].pic_type().as_u8())))
            .collect()
    })
}

fn cover_changes_in(cache_dir: &Path, tracks: &[TrackTags], new_image: &str) -> Result<Vec<TrackChange>, String> {
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let front = lofty::picture::PictureType::CoverFront.as_u8();
    let new = vec![(new_image.to_string(), front)];
    for t in tracks.iter().filter(|t| t.error.is_none()) {
        let old = cover_pictures(&t.file_path, cache_dir)?;
        // Covers are cached by content: the same path means the same image.
        if old == new {
            continue;
        }
        out.push(TrackChange {
            track_id: t.id,
            file_path: t.file_path.clone(),
            changes: vec![
                FieldChange { field: Field::Cover, old: Value::Pictures(old), new: Value::Pictures(new.clone()) },
                FieldChange {
                    field: Field::ArtPath,
                    old: Value::Text(t.art_path.clone()),
                    new: Value::Text(Some(new_image.to_string())),
                },
            ],
        });
    }
    Ok(out)
}

/// The changes that give `tracks` the cover image `new_image` (a file in the
/// album-art cache, e.g. from `metadata_editor::process_art`). Each file's
/// current front cover is saved first so undo can put it back.
pub fn cover_changes(app: &Backend, tracks: &[TrackTags], new_image: &str) -> Result<Vec<TrackChange>, String> {
    let cache_dir = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("album-art");
    cover_changes_in(&cache_dir, tracks, new_image)
}

// ── File names ⇄ tags ─────────────────────────────────────────────────────────

/// Placeholders in file-name patterns, and the field each stands for.
pub const PLACEHOLDERS: [(&str, Option<Field>); 10] = [
    ("%title%", Some(Field::Title)),
    ("%artist%", Some(Field::Artists)),
    ("%album%", Some(Field::Album)),
    ("%albumartist%", Some(Field::AlbumArtists)),
    ("%composer%", Some(Field::Composers)),
    ("%genre%", Some(Field::Genres)),
    ("%year%", Some(Field::Year)),
    ("%track%", Some(Field::Track)),
    ("%disc%", Some(Field::Disc)),
    // Matches anything, keeps nothing (tags from file names only).
    ("%ignore%", None),
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Lit(String),
    /// A placeholder; `None` = %ignore%.
    Ph(Option<Field>),
}

fn tokens(pattern: &str) -> Result<Vec<Tok>, String> {
    let mut out: Vec<Tok> = Vec::new();
    let mut rest = pattern;
    while !rest.is_empty() {
        match rest.find('%') {
            Some(0) => {
                let (name, field) = PLACEHOLDERS
                    .iter()
                    .find(|(n, _)| rest.to_lowercase().starts_with(n))
                    .ok_or_else(|| format!("Unknown placeholder at “{}”.", rest.chars().take(14).collect::<String>()))?;
                if matches!(out.last(), Some(Tok::Ph(_))) {
                    return Err("Put some text between two placeholders, e.g. “%track% - %title%”.".into());
                }
                out.push(Tok::Ph(*field));
                rest = &rest[name.len()..];
            }
            Some(i) => {
                out.push(Tok::Lit(rest[..i].to_string()));
                rest = &rest[i..];
            }
            None => {
                out.push(Tok::Lit(rest.to_string()));
                rest = "";
            }
        }
    }
    if !out.iter().any(|t| matches!(t, Tok::Ph(_))) {
        return Err("Use at least one placeholder, e.g. %title%.".into());
    }
    Ok(out)
}

/// Match `s` against the tokens: each placeholder takes the shortest text up
/// to the next literal (the last one takes the rest). Captures are trimmed.
fn match_tokens(toks: &[Tok], s: &str) -> Option<Vec<(Option<Field>, String)>> {
    match toks.split_first() {
        None => s.is_empty().then(Vec::new),
        Some((Tok::Lit(l), rest)) => s.strip_prefix(l.as_str()).and_then(|r| match_tokens(rest, r)),
        Some((Tok::Ph(f), rest)) => {
            let Some(Tok::Lit(next)) = rest.first() else {
                let v = s.trim();
                return (!v.is_empty()).then(|| vec![(*f, v.to_string())]);
            };
            for (i, _) in s.match_indices(next.as_str()) {
                let v = s[..i].trim();
                if v.is_empty() {
                    continue;
                }
                if let Some(mut more) = match_tokens(rest, &s[i..]) {
                    more.insert(0, (*f, v.to_string()));
                    return Some(more);
                }
            }
            None
        }
    }
}

/// The path a pattern is matched against: the file name without extension,
/// plus as many parent folders as the pattern has "/" ("%album%/%title%").
fn name_subject(path: &str, pattern: &str) -> String {
    let p = Path::new(path);
    let mut parts: Vec<String> = vec![p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()];
    let mut dir = p.parent();
    for _ in 0..pattern.matches('/').count() {
        let Some(d) = dir else { break };
        parts.insert(0, d.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        dir = d.parent();
    }
    parts.join("/")
}

/// What a file-name operation would do, plus the files it skips and why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamePlan {
    pub changes: Vec<TrackChange>,
    /// (file name, reason)
    pub skipped: Vec<(String, String)>,
}

/// Fill tags from file names: "01 - Song.mp3" with "%track% - %title%" sets
/// track 1 and title "Song".
pub fn tags_from_names(tracks: &[TrackTags], pattern: &str, delims: &str) -> Result<NamePlan, String> {
    let toks = tokens(pattern.trim())?;
    let mut plan = NamePlan::default();
    for t in tracks.iter().filter(|t| t.error.is_none()) {
        let subject = name_subject(&t.file_path, pattern);
        let Some(caps) = match_tokens(&toks, &subject) else {
            plan.skipped.push((t.file_name().to_string(), "doesn't match the pattern".into()));
            continue;
        };
        let mut changes = Vec::new();
        let mut bad = None;
        for (f, v) in caps {
            let Some(f) = f else { continue };
            let op = match f.kind() {
                Kind::Text => Op::Set(Value::Text(Some(v))),
                Kind::List => Op::List(ListOp::Replace(vec![v])),
                Kind::Number => match v.parse::<u32>() {
                    Ok(n) => Op::Set(Value::Number(Some(n))),
                    Err(_) => {
                        bad = Some(format!("{} “{v}” isn't a number", f.label().to_lowercase()));
                        break;
                    }
                },
            };
            let old = t.get(f);
            if let Some(new) = apply_op(&old, &op, delims) {
                changes.push(FieldChange { field: f, old, new });
            }
        }
        if let Some(reason) = bad {
            plan.skipped.push((t.file_name().to_string(), reason));
        } else if !changes.is_empty() {
            plan.changes.push(TrackChange { track_id: t.id, file_path: t.file_path.clone(), changes });
        }
    }
    Ok(plan)
}

/// Characters file systems refuse (Windows is the strictest) → "_".
fn safe_file_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c })
        .collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    name.chars().take(180).collect()
}

/// New file names from tags: "%track% - %title%" → "01 - Song.mp3", in the
/// same folder, same extension. `exists` says whether a path is taken (the
/// real file system, or a stand-in in tests).
pub fn rename_plan(
    tracks: &[TrackTags],
    pattern: &str,
    delims: &str,
    exists: impl Fn(&Path) -> bool,
) -> Result<NamePlan, String> {
    let pattern = pattern.trim();
    if pattern.contains(['/', '\\']) {
        return Err("Renaming keeps files in their folder: leave “/” out of the pattern.".into());
    }
    let toks = tokens(pattern)?;
    if toks.contains(&Tok::Ph(None)) {
        return Err("%ignore% only works for tags from file names.".into());
    }
    let mut plan = NamePlan::default();
    let mut targets: std::collections::HashMap<String, usize> = Default::default();
    for t in tracks.iter().filter(|t| t.error.is_none()) {
        let mut name = String::new();
        let mut missing = None;
        for tok in &toks {
            match tok {
                Tok::Lit(l) => name.push_str(l),
                Tok::Ph(Some(f)) => {
                    let v = match (f, t.get(*f)) {
                        (Field::Track, Value::Number(Some(n))) => format!("{n:02}"),
                        (_, v) => v.display(delims).replace("; ", ", "),
                    };
                    if v.is_empty() {
                        missing = Some(f.label().to_lowercase());
                        break;
                    }
                    name.push_str(&v);
                }
                Tok::Ph(None) => {}
            }
        }
        if let Some(field) = missing {
            plan.skipped.push((t.file_name().to_string(), format!("no {field}")));
            continue;
        }
        let old = Path::new(&t.file_path);
        let ext = old.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let base = safe_file_name(&name);
        if base.is_empty() {
            plan.skipped.push((t.file_name().to_string(), "the new name would be empty".into()));
            continue;
        }
        let new = old.with_file_name(format!("{base}{ext}"));
        let new_s = new.to_string_lossy().into_owned();
        if new_s == t.file_path {
            continue;
        }
        // Only the letter case changes: the same file on Windows / macOS.
        let same_file = new_s.to_lowercase() == t.file_path.to_lowercase();
        if !same_file && exists(&new) {
            plan.skipped.push((t.file_name().to_string(), format!("“{base}{ext}” already exists")));
            continue;
        }
        let key = new_s.to_lowercase();
        if let Some(&i) = targets.get(&key) {
            // Two songs would get the same name: skip both.
            let other = plan.changes.remove(i);
            for v in targets.values_mut() {
                if *v > i {
                    *v -= 1;
                }
            }
            targets.remove(&key);
            let other_name = Path::new(&other.file_path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let why = format!("would also be named “{base}{ext}”");
            plan.skipped.push((other_name, why.clone()));
            plan.skipped.push((t.file_name().to_string(), why));
            continue;
        }
        targets.insert(key, plan.changes.len());
        plan.changes.push(TrackChange {
            track_id: t.id,
            file_path: t.file_path.clone(),
            changes: vec![FieldChange {
                field: Field::FileName,
                old: Value::Text(Some(t.file_path.clone())),
                new: Value::Text(Some(new_s)),
            }],
        });
    }
    Ok(plan)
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

// ── Online lookup (MusicBrainz) ───────────────────────────────────────────────

/// An artist MusicBrainz knows, with the other spellings it lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineArtist {
    pub name: String,
    pub disambiguation: Option<String>,
    pub aliases: Vec<String>,
    pub score: u32,
}

/// Re-fetch cached lookups after this long.
const LOOKUP_TTL_SECS: i64 = 30 * 24 * 3600;
/// MusicBrainz allows one request per second per client.
const MB_GAP: std::time::Duration = std::time::Duration::from_millis(1100);

pub(crate) fn user_agent() -> String {
    format!("HaloMusicPlayer/{} ( https://github.com/SaraVix1/HaloMusicPlayer )", env!("CARGO_PKG_VERSION"))
}

/// Wait so MusicBrainz requests are at least `MB_GAP` apart (process-wide).
pub(crate) fn mb_rate_limit() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = *last {
        let since = t.elapsed();
        if since < MB_GAP {
            std::thread::sleep(MB_GAP - since);
        }
    }
    *last = Some(std::time::Instant::now());
}

fn fetch_musicbrainz(name: &str) -> Result<String, String> {
    mb_rate_limit();
    let query = format!("artist:\"{}\" OR alias:\"{}\"", name.replace('"', ""), name.replace('"', ""));
    let reply = ureq::get("https://musicbrainz.org/ws/2/artist/")
        .query("query", &query)
        .query("limit", "5")
        .query("fmt", "json")
        .set("User-Agent", &user_agent())
        .timeout(std::time::Duration::from_secs(10))
        .call();
    match reply {
        Ok(r) => r.into_string().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(code, _)) => Err(format!("MusicBrainz answered with HTTP {code}.")),
        Err(ureq::Error::Transport(_)) => Err("Couldn't reach MusicBrainz. Check your internet connection.".into()),
    }
}

/// The artists in a MusicBrainz search reply that match well (score ≥ 85).
pub fn parse_artists(json: &str) -> Result<Vec<OnlineArtist>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let artists = v["artists"].as_array().ok_or("MusicBrainz sent no artists.")?;
    Ok(artists
        .iter()
        .filter_map(|a| {
            let score = a["score"].as_u64().unwrap_or(0) as u32;
            let name = a["name"].as_str()?.to_string();
            (score >= 85).then(|| {
                let mut aliases: Vec<String> = a["aliases"]
                    .as_array()
                    .map(|l| l.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect())
                    .unwrap_or_default();
                aliases.retain(|x| x != &name);
                aliases.dedup();
                OnlineArtist {
                    name,
                    disambiguation: a["disambiguation"].as_str().filter(|s| !s.is_empty()).map(String::from),
                    aliases,
                    score,
                }
            })
        })
        .take(3)
        .collect())
}

fn lookup_with(
    db: &Mutex<Connection>,
    name: &str,
    fetch: impl FnOnce(&str) -> Result<String, String>,
) -> Result<Vec<OnlineArtist>, String> {
    let key = name_key(name);
    let cached: Option<String> = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT result FROM name_lookups WHERE query = ?1 AND fetched_at > ?2",
            params![key, now_unix() - LOOKUP_TTL_SECS],
            |r| r.get(0),
        )
        .ok()
    };
    if let Some(json) = cached {
        return serde_json::from_str(&json).map_err(|e| e.to_string());
    }
    // Fetch without holding the DB lock (it can take seconds).
    let found = parse_artists(&fetch(name)?)?;
    let conn = db.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO name_lookups (query, result, fetched_at) VALUES (?1, ?2, ?3)",
        params![key, serde_json::to_string(&found).map_err(|e| e.to_string())?, now_unix()],
    )
    .map_err(|e| e.to_string())?;
    Ok(found)
}

/// Look `name` up on MusicBrainz (cached for 30 days; ≤ 1 request/second).
pub fn lookup_artist(db: &Mutex<Connection>, name: &str) -> Result<Vec<OnlineArtist>, String> {
    lookup_with(db, name, fetch_musicbrainz)
}

// ── Reading and writing files ─────────────────────────────────────────────────

/// Run a lofty call, turning a panic (lofty can panic on unusual files) into
/// an error for that one file instead of taking the app down.
fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err("The tag library couldn't handle this file.".into()))
}

/// Read one file's editable tags (primary tag, else the first one).
pub fn read_file(id: i64, file_path: &str) -> TrackTags {
    guarded(|| Ok(read_file_inner(id, file_path))).unwrap_or_else(|e| TrackTags {
        id,
        file_path: file_path.to_string(),
        error: Some(e),
        ..Default::default()
    })
}

fn read_file_inner(id: i64, file_path: &str) -> TrackTags {
    let mut t = TrackTags {
        id,
        file_path: file_path.to_string(),
        ..Default::default()
    };
    let tagged = match Probe::open(file_path).and_then(|p| p.read()) {
        Ok(f) => f,
        Err(e) => {
            t.error = Some(e.to_string());
            return t;
        }
    };
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return t;
    };
    let strings = |k: &ItemKey| tag.get_strings(k).map(String::from).collect::<Vec<_>>();
    t.title = tag.title().map(|s| s.to_string());
    t.album = tag.album().map(|s| s.to_string());
    t.artists = strings(&ItemKey::TrackArtist);
    if t.artists.is_empty() {
        t.artists.extend(tag.artist().map(|s| s.to_string()));
    }
    t.album_artists = strings(&ItemKey::AlbumArtist);
    t.composers = strings(&ItemKey::Composer);
    t.genres = strings(&ItemKey::Genre);
    if t.genres.is_empty() {
        t.genres.extend(tag.genre().map(|s| s.to_string()));
    }
    t.year = tag.year();
    t.track = tag.track();
    t.track_total = tag.track_total();
    t.disc = tag.disk();
    t.disc_total = tag.disk_total();
    t.comment = tag.get_string(&ItemKey::Comment).map(String::from);
    t.publisher = tag.get_string(&ItemKey::Label).map(String::from);
    t.copyright = tag.get_string(&ItemKey::CopyrightMessage).map(String::from);
    t.language = tag.get_string(&ItemKey::Language).map(String::from);
    let one = |k: ItemKey| tag.get_string(&k).map(String::from);
    t.lyricist = strings(&ItemKey::Lyricist);
    t.conductor = one(ItemKey::Conductor);
    // ID3v2 TBPM / MP4 tmpo map to IntegerBpm, Vorbis / APE "BPM" to Bpm;
    // "120.5" style values keep their whole part.
    t.bpm = one(ItemKey::IntegerBpm)
        .or_else(|| one(ItemKey::Bpm))
        .and_then(|s| s.trim().split(['.', ',']).next().and_then(|n| n.parse().ok()));
    t.original_date = one(ItemKey::OriginalReleaseDate);
    t.mood = one(ItemKey::Mood);
    t.isrc = one(ItemKey::Isrc);
    t.sort_title = one(ItemKey::TrackTitleSortOrder);
    t.sort_artist = one(ItemKey::TrackArtistSortOrder);
    t.sort_album_artist = one(ItemKey::AlbumArtistSortOrder);
    t.sort_album = one(ItemKey::AlbumTitleSortOrder);
    let book = book_tags::read(tag, Path::new(file_path));
    t.narrator = book.narrator;
    t.series = book.series;
    t.series_part = book.series_part;
    t.description = book.description;
    t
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

/// Replace `key` with `items`, in the multi-value form the tag format keeps:
/// Vorbis comments repeat the field; ID3v2 and APE separate values with NUL
/// (pushing several ID3v2 items keeps only the last one!); MP4 and the rest
/// get one "; "-joined value, which the scanner splits again.
pub(crate) fn set_items(tag: &mut Tag, key: ItemKey, items: &[String]) {
    tag.remove_key(&key);
    let items: Vec<&String> = items.iter().filter(|s| !s.trim().is_empty()).collect();
    if items.is_empty() {
        return;
    }
    let joined = |sep: &str| vec![items.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(sep)];
    let values: Vec<String> = match tag.tag_type() {
        TagType::VorbisComments => items.into_iter().cloned().collect(),
        TagType::Id3v2 | TagType::Ape => joined("\0"),
        _ => joined("; "),
    };
    for v in values {
        let _ = tag.push(TagItem::new(key.clone(), ItemValue::Text(v)));
    }
}

fn set_one(tag: &mut Tag, key: ItemKey, v: &Option<String>) {
    set_items(tag, key, v.as_slice());
}

/// Write `fields` (and nothing else) into the file at `path`. Files without
/// any tag get one of their format's primary type.
pub fn write_fields(path: &str, fields: &[(Field, Value)]) -> Result<(), String> {
    guarded(|| write_fields_inner(path, fields))
}

fn write_fields_inner(path: &str, fields: &[(Field, Value)]) -> Result<(), String> {
    let mut tagged = Probe::open(path)
        .and_then(|p| p.read())
        .map_err(|e| format!("Cannot read tags: {e}"))?;
    if tagged.primary_tag().is_none() && tagged.first_tag().is_none() {
        let kind = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(kind));
    }
    let tag = match tagged.primary_tag().is_some() {
        true => tagged.primary_tag_mut(),
        false => tagged.first_tag_mut(),
    }
    .ok_or("No tag found in file")?;

    let mut id3_pending = Vec::new();
    for (f, v) in fields {
        match (f, v) {
            (Field::Narrator, Value::List(l)) => id3_pending.extend(book_tags::set(tag, BookField::Narrator, l)?),
            (Field::Series, Value::Text(t)) => id3_pending.extend(book_tags::set(tag, BookField::Series, t.as_slice())?),
            (Field::SeriesPart, Value::Text(t)) => {
                id3_pending.extend(book_tags::set(tag, BookField::SeriesPart, t.as_slice())?)
            }
            (Field::Description, Value::Text(t)) => {
                id3_pending.extend(book_tags::set(tag, BookField::Description, t.as_slice())?)
            }
            (Field::Title, Value::Text(t)) => match t {
                Some(t) => tag.set_title(t.clone()),
                None => tag.remove_title(),
            },
            (Field::Album, Value::Text(t)) => match t {
                Some(t) => tag.set_album(t.clone()),
                None => tag.remove_album(),
            },
            (Field::Artists, Value::List(l)) => set_items(tag, ItemKey::TrackArtist, l),
            (Field::AlbumArtists, Value::List(l)) => set_items(tag, ItemKey::AlbumArtist, l),
            (Field::Composers, Value::List(l)) => set_items(tag, ItemKey::Composer, l),
            (Field::Genres, Value::List(l)) => set_items(tag, ItemKey::Genre, l),
            (Field::Year, Value::Number(n)) => match n {
                Some(n) => tag.set_year(*n),
                None => tag.remove_year(),
            },
            (Field::Track, Value::Number(n)) => match n {
                Some(n) => tag.set_track(*n),
                None => tag.remove_track(),
            },
            (Field::TrackTotal, Value::Number(n)) => match n {
                Some(n) => tag.set_track_total(*n),
                None => tag.remove_track_total(),
            },
            (Field::Disc, Value::Number(n)) => match n {
                Some(n) => tag.set_disk(*n),
                None => tag.remove_disk(),
            },
            (Field::DiscTotal, Value::Number(n)) => match n {
                Some(n) => tag.set_disk_total(*n),
                None => tag.remove_disk_total(),
            },
            (Field::Comment, Value::Text(t)) => set_one(tag, ItemKey::Comment, t),
            (Field::Publisher, Value::Text(t)) => set_one(tag, ItemKey::Label, t),
            (Field::Copyright, Value::Text(t)) => set_one(tag, ItemKey::CopyrightMessage, t),
            (Field::Language, Value::Text(t)) => set_one(tag, ItemKey::Language, t),
            (Field::Lyricist, Value::List(l)) => set_items(tag, ItemKey::Lyricist, l),
            (Field::Conductor, Value::Text(t)) => set_one(tag, ItemKey::Conductor, t),
            (Field::Bpm, Value::Number(n)) => {
                tag.remove_key(&ItemKey::Bpm);
                tag.remove_key(&ItemKey::IntegerBpm);
                if let Some(n) = n {
                    let key = match tag.tag_type() {
                        TagType::VorbisComments | TagType::Ape => ItemKey::Bpm,
                        _ => ItemKey::IntegerBpm,
                    };
                    let _ = tag.push(TagItem::new(key, ItemValue::Text(n.to_string())));
                }
            }
            (Field::OriginalDate, Value::Text(t)) => set_one(tag, ItemKey::OriginalReleaseDate, t),
            (Field::Mood, Value::Text(t)) => set_one(tag, ItemKey::Mood, t),
            (Field::Isrc, Value::Text(t)) => set_one(tag, ItemKey::Isrc, t),
            (Field::SortTitle, Value::Text(t)) => set_one(tag, ItemKey::TrackTitleSortOrder, t),
            (Field::SortArtist, Value::Text(t)) => set_one(tag, ItemKey::TrackArtistSortOrder, t),
            (Field::SortAlbumArtist, Value::Text(t)) => set_one(tag, ItemKey::AlbumArtistSortOrder, t),
            (Field::SortAlbum, Value::Text(t)) => set_one(tag, ItemKey::AlbumTitleSortOrder, t),
            (Field::Cover, Value::Pictures(p)) => set_cover(tag, p)?,
            _ => return Err(format!("{} got the wrong kind of value", f.label())),
        }
    }
    tagged
        .save_to_path(path, WriteOptions::default())
        .map_err(|e| format!("Failed to save tags: {e}"))?;
    book_tags::write_id3(path, &id3_pending)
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
        file_size,
        duration_ms,
        play_count,
    })
}

fn upsert_name(conn: &Connection, table: &str, name: &str) -> Result<i64, String> {
    conn.execute(&format!("INSERT OR IGNORE INTO {table} (name) VALUES (?1)"), [name])
        .map_err(|e| e.to_string())?;
    conn.query_row(&format!("SELECT id FROM {table} WHERE name = ?1"), [name], |r| r.get(0))
        .map_err(|e| e.to_string())
}

/// Mirror written fields into Halo's database (the columns and junction tables
/// it keeps; comment, publisher, … live only in the file).
pub fn update_db(conn: &Connection, track_id: i64, fields: &[(Field, Value)], delims: &str) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    for (f, v) in fields {
        let column = match f {
            Field::FileName => Some("file_path"),
            Field::ArtPath => Some("album_art_path"),
            Field::Title => Some("title"),
            Field::Album => Some("album_name"),
            Field::Year => Some("year"),
            Field::Track => Some("track_number"),
            Field::Disc => Some("disc_number"),
            Field::Series => Some("series"),
            Field::SeriesPart => Some("series_part"),
            Field::Description => Some("description"),
            _ => None,
        };
        if let (Field::Narrator, Value::List(items)) = (f, v) {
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
        let browse = match f {
            Field::Artists => BrowseField::Artist,
            Field::AlbumArtists => BrowseField::AlbumArtist,
            Field::Composers => BrowseField::Composer,
            Field::Genres => BrowseField::Genre,
            _ => continue,
        };
        let (table, junction, col) = browse.junction().expect("list field");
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

/// Write `changes` (one chunk of a batch) to the files and the database, and
/// record the old values under `batch_id` for undo. A file that fails is
/// reported and skipped; the rest go on. Call `finish_batch` after the last
/// chunk.
pub fn apply_changes(db: &Mutex<Connection>, batch_id: i64, changes: &[TrackChange]) -> Vec<WriteResult> {
    let _busy = crate::busy::Guard::new();
    let delims = db.lock().map(|c| delimiters(&c)).unwrap_or_else(|_| ",;|:&".into());
    changes
        .iter()
        .map(|c| {
            let fields: Vec<(Field, Value)> = c.changes.iter().map(|fc| (fc.field, fc.new.clone())).collect();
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
            WriteResult {
                track_id: c.track_id,
                file_path: c.file_path.clone(),
                error: result.err(),
            }
        })
        .collect()
}

/// Apply `fields` to the file now at `path`: tags first, then a rename
/// (`Field::FileName` holds the new full path).
fn change_file(path: &str, fields: &[(Field, Value)]) -> Result<(), String> {
    let tags: Vec<(Field, Value)> =
        fields.iter().filter(|(f, _)| !matches!(f, Field::FileName | Field::ArtPath)).cloned().collect();
    if !tags.is_empty() {
        write_fields(path, &tags)?;
    }
    if let Some((_, Value::Text(Some(to)))) = fields.iter().find(|(f, _)| *f == Field::FileName) {
        rename_song(path, to)?;
    }
    Ok(())
}

/// How many batches of undo history to keep.
const KEEP_BATCHES: i64 = 20;

/// After the last chunk: drop old undo history and tell every view the library
/// changed (once per batch, not once per file).
pub fn finish_batch(app: &Backend) -> Result<(), String> {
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

/// The newest batch that can be undone.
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

/// Put back the old values of every file in `batch_id`, then forget the
/// batch. Files that fail keep their history row so undo can be retried.
pub fn undo_batch(app: &Backend, batch_id: i64) -> Result<Vec<WriteResult>, String> {
    let results = undo_batch_in(app.db(), batch_id)?;
    {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        crate::commands::audiobooks::reclassify(&conn)?;
    }
    app.emit(BackendEvent::LibraryChanged);
    Ok(results)
}

fn undo_batch_in(db: &Mutex<Connection>, batch_id: i64) -> Result<Vec<WriteResult>, String> {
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
                            (Field::FileName, Value::Text(Some(p))) => Some(p.clone()),
                            _ => None,
                        })
                        .unwrap_or_else(|| file_path.clone());
                    let fields: Vec<(Field, Value)> = changes.into_iter().map(|c| (c.field, c.old)).collect();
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

    fn track(id: i64) -> TrackTags {
        TrackTags {
            id,
            file_path: format!("/music/{id}.mp3"),
            title: Some(format!("Song {id}")),
            album: Some("Album".into()),
            artists: vec!["A".into()],
            composers: vec!["Ilaiyaraaja".into()],
            year: Some(1990),
            ..Default::default()
        }
    }

    fn edit(ops: Vec<(Field, Op)>) -> BulkEdit {
        BulkEdit { ops }
    }

    #[test]
    fn untouched_and_unchanged_fields_are_left_out() {
        let tracks = vec![track(1), track(2)];
        // Same album as before: nothing to write.
        let e = edit(vec![(Field::Album, Op::Set(Value::Text(Some("Album".into()))))]);
        assert!(plan(&tracks, &e, D).is_empty());
        // New year on both, nothing else listed.
        let e = edit(vec![(Field::Year, Op::Set(Value::Number(Some(1991))))]);
        let p = plan(&tracks, &e, D);
        assert_eq!(p.len(), 2);
        assert_eq!(
            p[0].changes,
            vec![FieldChange { field: Field::Year, old: Value::Number(Some(1990)), new: Value::Number(Some(1991)) }]
        );
    }

    #[test]
    fn text_is_trimmed_and_empty_clears() {
        let tracks = vec![track(1)];
        let e = edit(vec![(Field::Album, Op::Set(Value::Text(Some("  Album  ".into()))))]);
        assert!(plan(&tracks, &e, D).is_empty());
        let e = edit(vec![(Field::Album, Op::Set(Value::Text(Some("  ".into()))))]);
        assert_eq!(plan(&tracks, &e, D)[0].changes[0].new, Value::Text(None));
        // Clearing an already-empty field changes nothing.
        let e = edit(vec![(Field::Comment, Op::Set(Value::Text(None)))]);
        assert!(plan(&tracks, &e, D).is_empty());
    }

    #[test]
    fn list_ops_replace_add_remove() {
        let mut t = track(1);
        t.artists = vec!["A, B".into()]; // one raw item holding two names
        let tracks = vec![t];
        let run = |op: ListOp| plan(&tracks, &edit(vec![(Field::Artists, Op::List(op))]), D);

        assert_eq!(run(ListOp::Add(vec!["C".into()]))[0].changes[0].new, Value::List(vec!["A".into(), "B".into(), "C".into()]));
        // Adding a name that's already there (any case) changes nothing.
        assert!(run(ListOp::Add(vec!["b".into()])).is_empty());
        assert_eq!(run(ListOp::Remove(vec!["a".into()]))[0].changes[0].new, Value::List(vec!["B".into()]));
        assert!(run(ListOp::Remove(vec!["Z".into()])).is_empty());
        // Replace with the same names (split) is no change; old keeps the raw item.
        assert!(run(ListOp::Replace(vec!["A; B".into()])).is_empty());
        let p = run(ListOp::Replace(vec!["X".into()]));
        assert_eq!(p[0].changes[0].old, Value::List(vec!["A, B".into()]));
        assert_eq!(p[0].changes[0].new, Value::List(vec!["X".into()]));
    }

    #[test]
    fn unreadable_files_are_skipped() {
        let mut bad = track(2);
        bad.error = Some("missing".into());
        let e = edit(vec![(Field::Year, Op::Set(Value::Number(Some(2000))))]);
        let p = plan(&[track(1), bad], &e, D);
        assert_eq!(p.iter().map(|c| c.track_id).collect::<Vec<_>>(), vec![1]);
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        for (id, path, album, year) in [
            (1, "/m/a/1.mp3", "X", Some(1990)),
            (2, "/m/a/2.mp3", "X", None),
            (3, "/m/b/3.mp3", "Y", Some(1990)),
        ] {
            conn.execute(
                "INSERT INTO tracks (id, file_path, title, album_name, year) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, path, format!("T{id}"), album, year],
            )
            .unwrap();
        }
        update_db(&conn, 1, &[(Field::Composers, Value::List(vec!["Deva, Ilaiyaraaja".into()]))], D).unwrap();
        update_db(&conn, 3, &[(Field::Composers, Value::List(vec!["Deva".into()]))], D).unwrap();
        conn
    }

    #[test]
    fn browse_names_counts_and_empty() {
        let conn = db();
        let names = list_names(&conn, BrowseField::Composer).unwrap();
        let got: Vec<(&str, i64)> = names.iter().map(|n| (n.name.as_str(), n.count)).collect();
        assert_eq!(got, vec![("", 1), ("Deva", 2), ("Ilaiyaraaja", 1)]);
        let years: Vec<String> = list_names(&conn, BrowseField::Year).unwrap().into_iter().map(|n| n.name).collect();
        assert_eq!(years, vec!["", "1990"]);
        let folders = list_names(&conn, BrowseField::Folder).unwrap();
        assert_eq!(folders.iter().map(|n| n.count).collect::<Vec<_>>(), vec![2, 1]);
    }

    #[test]
    fn browse_track_ids() {
        let conn = db();
        assert_eq!(track_ids_for(&conn, BrowseField::Composer, &["Deva".into()]).unwrap(), vec![1, 3]);
        assert_eq!(track_ids_for(&conn, BrowseField::Composer, &["".into()]).unwrap(), vec![2]);
        assert_eq!(track_ids_for(&conn, BrowseField::Year, &["".into()]).unwrap(), vec![2]);
        assert_eq!(track_ids_for(&conn, BrowseField::Album, &["Y".into(), "X".into()]).unwrap(), vec![1, 2, 3]);
        assert_eq!(track_ids_for(&conn, BrowseField::Folder, &["/m/b".into()]).unwrap(), vec![3]);
    }

    #[test]
    fn update_db_mirrors_columns_and_names() {
        let conn = db();
        update_db(
            &conn,
            2,
            &[
                (Field::Title, Value::Text(Some("New".into()))),
                (Field::Year, Value::Number(Some(2001))),
                (Field::Composers, Value::List(vec!["Deva".into()])),
            ],
            D,
        )
        .unwrap();
        let (title, year): (String, i64) =
            conn.query_row("SELECT title, year FROM tracks WHERE id = 2", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((title.as_str(), year), ("New", 2001));
        let mut ids = track_ids_for(&conn, BrowseField::Composer, &["Deva".into()]).unwrap();
        ids.sort();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    fn nc(name: &str, count: i64) -> NameCount {
        NameCount { name: name.into(), count }
    }

    #[test]
    fn name_keys_and_similarity() {
        assert_eq!(name_key("A.R. Rahman"), "arrahman");
        assert_eq!(name_key("A. R.  Rahman"), name_key("AR rahman"));
        assert_eq!(name_key("Beyoncé"), "beyonce");
        assert_eq!(similarity("A.R. Rahman", "AR Rahman"), 1.0);
        assert!(similarity("Shahul Hameed", "Sahul Hameed") >= SIMILAR_AT);
        assert!(similarity("Ilaiyaraaja", "Deva") < SIMILAR_AT);
        assert_eq!(similarity("", "..."), 0.0);
    }

    #[test]
    fn similar_names_are_ranked_and_exclude_the_name_itself() {
        let names = vec![nc("", 3), nc("Sahul Hameed", 4), nc("Shahul Hameed", 2), nc("Shahul H.", 1), nc("Deva", 9)];
        let got: Vec<String> = similar_names(&names, "Shahul Hameed", 5).into_iter().map(|n| n.name).collect();
        assert_eq!(got, vec!["Sahul Hameed"]);
    }

    #[test]
    fn rename_merges_only_the_matching_name() {
        let mut t = track(1);
        t.artists = vec!["Sahul Hameed, Suresh Peters".into()];
        t.album = Some("bombay".into());
        let e = edit(vec![
            (Field::Artists, Op::Rename(vec!["sahul hameed".into()], "Shahul Hameed".into())),
            (Field::Album, Op::Rename(vec!["Bombay".into()], "Bombay".into())),
        ]);
        let p = plan(&[t], &e, D);
        assert_eq!(p[0].changes.len(), 2);
        assert_eq!(p[0].changes[0].new, Value::List(vec!["Shahul Hameed".into(), "Suresh Peters".into()]));
        assert_eq!(p[0].changes[1].new, Value::Text(Some("Bombay".into())));
        // Merging into a name the song already has doesn't duplicate it.
        let mut t = track(2);
        t.artists = vec!["A".into(), "a.".into()];
        let p = plan(&[t], &edit(vec![(Field::Artists, Op::Rename(vec!["a.".into()], "A".into()))]), D);
        assert_eq!(p[0].changes[0].new, Value::List(vec!["A".into()]));
    }

    fn fr(find: &str, with: &str, match_case: bool, whole_word: bool) -> FindReplace {
        FindReplace { find: find.into(), with: with.into(), match_case, whole_word }
    }

    #[test]
    fn find_replace_text() {
        assert_eq!(fr("(F)", "", false, false).apply("Poove Mudhal Poove (F)").as_deref(), Some("Poove Mudhal Poove"));
        assert_eq!(fr("remix", "Mix", false, false).apply("Song (Remix) REMIX").as_deref(), Some("Song (Mix) Mix"));
        assert_eq!(fr("remix", "Mix", true, false).apply("Song (Remix)"), None);
        // Whole words only: "Raja" inside "Rajarajan" stays.
        assert_eq!(fr("raja", "Raaja", false, true).apply("Raja Rajarajan raja").as_deref(), Some("Raaja Rajarajan Raaja"));
        // Non-Latin text and case folding.
        assert_eq!(fr("ÉTÉ", "x", false, false).apply("un été").as_deref(), Some("un x"));
        assert_eq!(fr("", "x", false, false).apply("abc"), None);
        assert_eq!(fr("a", "b", false, false).apply("xyz"), None);
    }

    #[test]
    fn find_replace_in_plan() {
        let mut t = track(1);
        t.title = Some("Hey Keechu Kiliye (M)".into());
        t.comment = Some("MassTamilan.com".into());
        t.artists = vec!["Mano, Swarnalatha (Chorus)".into()];
        let op = |f: &FindReplace| Op::Replace(f.clone());
        let strip = fr("MassTamilan.com", "", false, false);
        let e = edit(vec![
            (Field::Title, op(&fr("(M)", "", false, false))),
            (Field::Comment, op(&strip)),
            (Field::Artists, op(&fr(" (Chorus)", "", false, false))),
            (Field::Album, op(&strip)), // no match: left out
        ]);
        let p = plan(&[t], &e, D);
        let ch: Vec<(Field, Value)> = p[0].changes.iter().map(|c| (c.field, c.new.clone())).collect();
        assert_eq!(
            ch,
            vec![
                (Field::Title, Value::Text(Some("Hey Keechu Kiliye".into()))),
                (Field::Comment, Value::Text(None)), // emptied → cleared
                (Field::Artists, Value::List(vec!["Mano".into(), "Swarnalatha".into()])),
            ]
        );
    }

    fn named(id: i64, path: &str) -> TrackTags {
        TrackTags { id, file_path: path.into(), ..Default::default() }
    }

    #[test]
    fn patterns_are_checked() {
        assert!(tokens("%title%").is_ok());
        assert!(tokens("%track%%title%").unwrap_err().contains("between"));
        assert!(tokens("%nope% - x").unwrap_err().contains("Unknown"));
        assert!(tokens("just text").unwrap_err().contains("placeholder"));
        assert_eq!(tokens("%TRACK% - %Title%").unwrap(), vec![Tok::Ph(Some(Field::Track)), Tok::Lit(" - ".into()), Tok::Ph(Some(Field::Title))]);
    }

    #[test]
    fn tags_come_from_file_names() {
        let mut a = named(1, "/m/Bombay/01 - Kannalane - A. R. Rahman.mp3");
        a.title = Some("Old".into());
        let b = named(2, "/m/Bombay/Uyire.mp3");
        let c = named(3, "/m/Bombay/x1 - Bad - y.mp3");
        let p = tags_from_names(&[a, b, c], "%track% - %title% - %ignore%", D).unwrap();
        assert_eq!(p.changes.len(), 1);
        let ch: Vec<(Field, Value)> = p.changes[0].changes.iter().map(|c| (c.field, c.new.clone())).collect();
        assert_eq!(ch, vec![(Field::Track, Value::Number(Some(1))), (Field::Title, Value::Text(Some("Kannalane".into())))]);
        assert_eq!(
            p.skipped,
            vec![
                ("Uyire.mp3".to_string(), "doesn't match the pattern".to_string()),
                ("x1 - Bad - y.mp3".to_string(), "track # “x1” isn't a number".to_string()),
            ]
        );
        // Folders: "%album%/%title%" reads the parent folder too.
        let p = tags_from_names(&[named(4, "/m/Bombay/Uyire.mp3")], "%album%/%title%", D).unwrap();
        let ch: Vec<Value> = p.changes[0].changes.iter().map(|c| c.new.clone()).collect();
        assert_eq!(ch, vec![Value::Text(Some("Bombay".into())), Value::Text(Some("Uyire".into()))]);
        // Non-greedy: the title stops at the first " - ".
        let p = tags_from_names(&[named(5, "/m/A - B - C.mp3")], "%artist% - %title%", D).unwrap();
        assert_eq!(p.changes[0].changes[0].new, Value::List(vec!["A".into()]));
        assert_eq!(p.changes[0].changes[1].new, Value::Text(Some("B - C".into())));
    }

    #[test]
    fn renames_come_from_tags() {
        let song = |id: i64, path: &str, track: Option<u32>, title: &str| TrackTags {
            track,
            title: Some(title.into()),
            artists: vec!["A. R. Rahman, Hariharan".into()],
            ..named(id, path)
        };
        let tracks = vec![
            song(1, "/m/x/Kannalane-Enadhu.mp3", Some(1), "Kannalane: Enadhu?"),
            song(2, "/m/x/Uyire.mp3", None, "Uyire"),
            song(3, "/m/x/a.mp3", Some(3), "Same"),
            song(4, "/m/x/b.mp3", Some(3), "Same"),
            song(5, "/m/x/Taken.mp3", Some(5), "Taken Name"),
            song(6, "/m/x/05 - taken name.mp3", Some(5), "Taken Name"),
        ];
        let exists = |p: &Path| p.to_string_lossy() == "/m/x/05 - Taken Name.mp3";
        let p = rename_plan(&tracks, "%track% - %title%", D, exists).unwrap();
        let renames: Vec<(String, Value)> = p.changes.iter().map(|c| (c.file_path.clone(), c.changes[0].new.clone())).collect();
        assert_eq!(
            renames,
            vec![
                // Illegal characters become "_"; track numbers get two digits.
                ("/m/x/Kannalane-Enadhu.mp3".into(), Value::Text(Some("/m/x/01 - Kannalane_ Enadhu_.mp3".into()))),
                // A letter-case-only rename of the same file is fine.
                ("/m/x/05 - taken name.mp3".into(), Value::Text(Some("/m/x/05 - Taken Name.mp3".into()))),
            ]
        );
        let skipped: Vec<&str> = p.skipped.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(skipped, vec!["Uyire.mp3", "a.mp3", "b.mp3", "Taken.mp3"]);
        assert_eq!(p.skipped[0].1, "no track #");
        // Lists read naturally in names.
        let p = rename_plan(&tracks[..1], "%artist% - %title%", D, |_| false).unwrap();
        assert_eq!(p.changes[0].changes[0].new, Value::Text(Some("/m/x/A. R. Rahman, Hariharan - Kannalane_ Enadhu_.mp3".into())));
        assert!(rename_plan(&tracks, "%album%/%title%", D, |_| false).is_err());
        assert!(rename_plan(&tracks, "%ignore% %title%", D, |_| false).is_err());
    }

    #[test]
    fn rename_saves_and_undoes_with_lyrics_file() {
        let path = wav_file("rename");
        let dir = path.parent().unwrap().to_path_buf();
        let p = path.to_str().unwrap().to_string();
        std::fs::write(path.with_extension("lrc"), "[00:01.00]la").unwrap();
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path, title) VALUES (1, ?1, 'T')", [&p]).unwrap();
        let db = Mutex::new(conn);
        let t = TrackTags { title: Some("New Name".into()), track: Some(7), ..named(1, &p) };
        let plan = rename_plan(&[t], "%track% - %title%", D, |q| q.exists()).unwrap();
        assert!(apply_changes(&db, 9, &plan.changes).iter().all(|r| r.error.is_none()));
        let new = dir.join("07 - New Name.wav");
        assert!(new.exists() && !path.exists());
        assert!(dir.join("07 - New Name.lrc").exists());
        let in_db: String = db.lock().unwrap().query_row("SELECT file_path FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(in_db, new.to_string_lossy());

        assert!(undo_batch_in(&db, 9).unwrap().iter().all(|r| r.error.is_none()));
        assert!(path.exists() && !new.exists());
        assert!(path.with_extension("lrc").exists());
        let in_db: String = db.lock().unwrap().query_row("SELECT file_path FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(in_db, p);
        let _ = std::fs::remove_dir_all(dir);
    }

    const MB_REPLY: &str = r#"{"artists":[
        {"id":"1","score":100,"name":"A. R. Rahman","disambiguation":"Indian composer",
         "aliases":[{"name":"AR Rahman"},{"name":"A.R. Rahman"},{"name":"A. R. Rahman"}]},
        {"id":"2","score":40,"name":"Someone Else"}]}"#;

    #[test]
    fn musicbrainz_reply_is_parsed() {
        let got = parse_artists(MB_REPLY).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "A. R. Rahman");
        assert_eq!(got[0].disambiguation.as_deref(), Some("Indian composer"));
        assert_eq!(got[0].aliases, vec!["AR Rahman", "A.R. Rahman"]);
    }

    #[test]
    fn lookups_are_cached() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        let db = Mutex::new(conn);
        let first = lookup_with(&db, "A.R. Rahman", |_| Ok(MB_REPLY.into())).unwrap();
        // Same folded name: served from the cache, no fetch.
        let again = lookup_with(&db, "a r rahman", |_| Err("should not fetch".into())).unwrap();
        assert_eq!(first, again);
        // Failures aren't cached.
        assert!(lookup_with(&db, "Deva", |_| Err("offline".into())).is_err());
        assert!(lookup_with(&db, "Deva", |_| Ok(r#"{"artists":[]}"#.into())).unwrap().is_empty());
    }

    /// Real MusicBrainz request (network): `cargo test -p halo-backend -- --ignored musicbrainz_live`.
    #[test]
    #[ignore]
    fn musicbrainz_live() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        let found = lookup_artist(&Mutex::new(conn), "A.R. Rahman").unwrap();
        println!("{found:#?}");
        assert!(found.iter().any(|a| name_key(&a.name) == "arrahman"));
    }

    /// A minimal FLAC: STREAMINFO + PADDING, no audio frames, no tags.
    fn flac_file(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("halo-tag-editor-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("song.flac");
        let mut b = Vec::new();
        b.extend(b"fLaC");
        b.extend([0x00, 0x00, 0x00, 0x22]); // STREAMINFO, 34 bytes
        b.extend(4096u16.to_be_bytes()); // min block size
        b.extend(4096u16.to_be_bytes()); // max block size
        b.extend([0u8; 6]); // min / max frame size (unknown)
        // 44.1 kHz, mono, 16-bit, 0 samples.
        let packed: u64 = (44100u64 << 44) | (15u64 << 36);
        b.extend(packed.to_be_bytes());
        b.extend([0u8; 16]); // MD5
        b.extend([0x81, 0x00, 0x04, 0x00]); // last block: PADDING, 1024 bytes
        b.extend([0u8; 1024]);
        std::fs::write(&path, b).unwrap();
        path
    }

    #[test]
    fn flac_keeps_multi_values_and_bpm() {
        let path = flac_file("vorbis");
        let p = path.to_str().unwrap();
        write_fields(
            p,
            &[
                (Field::Composers, Value::List(vec!["Deva".into(), "Ilaiyaraaja".into()])),
                (Field::Lyricist, Value::List(vec!["Vairamuthu".into(), "Vaali".into()])),
                (Field::Bpm, Value::Number(Some(120))),
                (Field::SortAlbum, Value::Text(Some("Album, The".into()))),
            ],
        )
        .unwrap();
        let t = read_file(1, p);
        assert_eq!(t.error, None);
        // Vorbis comments repeat the field: two separate values.
        assert_eq!(t.composers, vec!["Deva", "Ilaiyaraaja"]);
        assert_eq!(t.lyricist, vec!["Vairamuthu", "Vaali"]);
        assert_eq!(t.bpm, Some(120));
        assert_eq!(t.sort_album.as_deref(), Some("Album, The"));
        // Clearing removes them.
        write_fields(p, &[(Field::Bpm, Value::Number(None)), (Field::Lyricist, Value::List(vec![]))]).unwrap();
        let t = read_file(1, p);
        assert_eq!((t.bpm, t.lyricist.len()), (None, 0));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_lofty_panic_becomes_an_error() {
        // lofty 0.21 panics writing a FLAC whose last block isn't PADDING.
        let path = flac_file("panic");
        let mut b = std::fs::read(&path).unwrap();
        b[4] = 0x80; // STREAMINFO is now the last block…
        b.truncate(4 + 4 + 34); // …and the padding is gone
        std::fs::write(&path, b).unwrap();
        let r = write_fields(path.to_str().unwrap(), &[(Field::Mood, Value::Text(Some("x".into())))]);
        assert!(r.is_err());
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
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path, album_art_path) VALUES (1, ?1, '/old/folder.jpg')", [&p]).unwrap();
        let db = Mutex::new(conn);
        let t = load_tracks(&db, &[1]).unwrap().remove(0);
        assert_eq!(t.art_path.as_deref(), Some("/old/folder.jpg"));

        let changes = cover_changes_in(&cache, std::slice::from_ref(&t), &img).unwrap();
        assert_eq!(changes[0].changes[0].old, Value::Pictures(vec![])); // no embedded cover yet
        assert!(apply_changes(&db, 5, &changes).iter().all(|r| r.error.is_none()));
        let embedded = cover_pictures(&p, &cache).unwrap();
        assert_eq!(embedded.len(), 1);
        assert_eq!(embedded[0].1, 3); // front cover
        assert_eq!(std::fs::read(&embedded[0].0).unwrap(), b"\x89PNG fake image");
        let embedded = embedded[0].0.clone();
        let shown: Option<String> = db.lock().unwrap().query_row("SELECT album_art_path FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(shown.as_deref(), Some(img.as_str()));
        // Same image again: nothing to do.
        let again = load_tracks(&db, &[1]).unwrap();
        assert!(cover_changes_in(&cache, &again, &embedded).unwrap().is_empty());

        assert!(undo_batch_in(&db, 5).unwrap().iter().all(|r| r.error.is_none()));
        assert!(cover_pictures(&p, &cache).unwrap().is_empty());
        let shown: Option<String> = db.lock().unwrap().query_row("SELECT album_art_path FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(shown.as_deref(), Some("/old/folder.jpg"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cover_replaces_a_media_typed_picture_in_place_and_undoes_exactly() {
        use lofty::picture::{MimeType, Picture, PictureType};
        let path = wav_file("cover-media");
        let dir = path.parent().unwrap().to_path_buf();
        let cache = dir.join("cache");
        let p = path.to_str().unwrap().to_string();
        // Like many downloads: the cover stored as "media" (6), then a back cover.
        {
            let mut tagged = Probe::open(&p).unwrap().read().unwrap();
            let kind = tagged.primary_tag_type();
            tagged.insert_tag(Tag::new(kind));
            let tag = tagged.primary_tag_mut().unwrap();
            tag.push_picture(Picture::new_unchecked(PictureType::Media, Some(MimeType::Png), None, b"old cover".to_vec()));
            tag.push_picture(Picture::new_unchecked(PictureType::CoverBack, Some(MimeType::Png), None, b"back".to_vec()));
            tagged.save_to_path(&p, lofty::config::WriteOptions::default()).unwrap();
        }
        let types = |p: &str| -> Vec<(u8, Vec<u8>)> {
            let t = Probe::open(p).unwrap().read().unwrap();
            t.primary_tag().unwrap().pictures().iter().map(|x| (x.pic_type().as_u8(), x.data().to_vec())).collect()
        };
        let before = types(&p);
        let img = dir.join("new.png");
        std::fs::write(&img, b"new cover").unwrap();
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path) VALUES (1, ?1)", [&p]).unwrap();
        let db = Mutex::new(conn);
        let t = load_tracks(&db, &[1]).unwrap();
        let changes = cover_changes_in(&cache, &t, img.to_str().unwrap()).unwrap();
        assert!(apply_changes(&db, 6, &changes).iter().all(|r| r.error.is_none()));
        // The new front cover took the old one's place; the back cover stayed.
        assert_eq!(types(&p), vec![(3, b"new cover".to_vec()), (4, b"back".to_vec())]);
        assert!(undo_batch_in(&db, 6).unwrap().iter().all(|r| r.error.is_none()));
        assert_eq!(types(&p), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A tiny valid WAV (0.01 s of silence, no tags).
    fn wav_file(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("halo-tag-editor-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("song.wav");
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

    #[test]
    fn write_read_and_undo_a_real_file() {
        let path = wav_file("roundtrip");
        let p = path.to_str().unwrap().to_string();
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn.execute("INSERT INTO tracks (id, file_path, title) VALUES (1, ?1, 'Old')", [&p]).unwrap();
        let db = Mutex::new(conn);

        // An untagged file gets a tag; only the listed fields are written.
        write_fields(&p, &[(Field::Title, Value::Text(Some("Old".into()))), (Field::Comment, Value::Text(Some("keep me".into())))]).unwrap();
        let before = load_tracks(&db, &[1]).unwrap().remove(0);
        assert_eq!(before.error, None);

        let e = BulkEdit {
            ops: vec![
                (Field::Title, Op::Set(Value::Text(Some("New".into())))),
                (Field::Composers, Op::List(ListOp::Replace(vec!["Deva; Ilaiyaraaja".into()]))),
                (Field::Year, Op::Set(Value::Number(Some(1995)))),
                (Field::Lyricist, Op::List(ListOp::Replace(vec!["Vairamuthu; Vaali".into()]))),
                (Field::Conductor, Op::Set(Value::Text(Some("Someone".into())))),
                (Field::Bpm, Op::Set(Value::Number(Some(96)))),
                (Field::OriginalDate, Op::Set(Value::Text(Some("1994".into())))),
                (Field::Mood, Op::Set(Value::Text(Some("Calm".into())))),
                (Field::Isrc, Op::Set(Value::Text(Some("INH109400001".into())))),
                (Field::SortTitle, Op::Set(Value::Text(Some("New, The".into())))),
                (Field::SortArtist, Op::Set(Value::Text(Some("Rahman, A. R.".into())))),
                (Field::SortAlbumArtist, Op::Set(Value::Text(Some("Various".into())))),
                (Field::SortAlbum, Op::Set(Value::Text(Some("Album, The".into())))),
            ],
        };
        let changes = plan(std::slice::from_ref(&before), &e, D);
        let results = apply_changes(&db, 42, &changes);
        assert!(results.iter().all(|r| r.error.is_none()), "{results:?}");

        let after = read_file(1, &p);
        assert_eq!(after.title.as_deref(), Some("New"));
        assert_eq!(after.composers, vec!["Deva", "Ilaiyaraaja"]);
        assert_eq!(after.year, Some(1995));
        assert_eq!(after.comment.as_deref(), Some("keep me"));
        assert_eq!(after.lyricist, vec!["Vairamuthu", "Vaali"]);
        assert_eq!(after.conductor.as_deref(), Some("Someone"));
        assert_eq!(after.bpm, Some(96));
        assert_eq!(after.original_date.as_deref(), Some("1994"));
        assert_eq!(after.mood.as_deref(), Some("Calm"));
        assert_eq!(after.isrc.as_deref(), Some("INH109400001"));
        assert_eq!(after.sort_title.as_deref(), Some("New, The"));
        assert_eq!(after.sort_artist.as_deref(), Some("Rahman, A. R."));
        assert_eq!(after.sort_album_artist.as_deref(), Some("Various"));
        assert_eq!(after.sort_album.as_deref(), Some("Album, The"));
        {
            let conn = db.lock().unwrap();
            assert_eq!(last_batch(&conn).unwrap(), Some(BatchInfo { batch_id: 42, files: 1 }));
            assert_eq!(track_ids_for(&conn, BrowseField::Composer, &["Ilaiyaraaja".into()]).unwrap(), vec![1]);
        }

        let undone = undo_batch_in(&db, 42).unwrap();
        assert!(undone.iter().all(|r| r.error.is_none()), "{undone:?}");
        let restored = read_file(1, &p);
        assert_eq!(restored, before);
        let conn = db.lock().unwrap();
        assert_eq!(last_batch(&conn).unwrap(), None);
        let title: String = conn.query_row("SELECT title FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(title, "Old");
        assert!(track_ids_for(&conn, BrowseField::Composer, &["Ilaiyaraaja".into()]).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

}
