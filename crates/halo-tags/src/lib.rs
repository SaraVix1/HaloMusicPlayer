//! halo-tags: read and write the tags of music and audiobook files.
//!
//! Plain [lofty](https://docs.rs/lofty): no database, no UI. Halo uses it for
//! its small tag editor and the cover optimiser; Halo Tagsmith is meant to
//! share it.
//!
//! - [`Field`] / [`Value`]: the fields this crate reads and writes.
//! - [`Tags`]: one file's fields; [`read`] them, [`write`] only the ones given.
//! - Covers: [`read_cover`], and [`Field::Cover`] in [`write`] (replaces the
//!   cover in place, other pictures stay).
//! - [`book`]: narrator, series and description, which lofty has no common
//!   accessor for.
//!
//! lofty can panic on unusual files; every entry point here runs it under
//! `catch_unwind`, so a panic becomes that file's error.

pub mod book;
mod mend;

use std::path::Path;

use lofty::file::{FileType, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, ItemValue, Tag, TagItem, TagType};
use serde::{Deserialize, Serialize};

use book::BookField;

// ── Fields and values ─────────────────────────────────────────────────────────

/// A tag field. The names are stored (serde) in Halo's undo history: don't
/// rename them.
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
    /// Audiobooks ([`book`]): narrator(s), series name and number, description.
    Narrator,
    Series,
    SeriesPart,
    Description,
    /// The embedded cover: the front-cover pictures, or if there are none the
    /// first picture (see [`cover_slots`]). [`Value::Pictures`]; not in `ALL`
    /// (not read by [`read`]: use [`read_cover`]).
    Cover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number,
    List,
}

impl Field {
    /// Every text / number / list field, in form order.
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
            Field::Cover => "Cover",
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
/// several delimited names, e.g. "A, B": splitting is up to the app).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Text(Option<String>),
    Number(Option<u32>),
    List(Vec<String>),
    /// Cover pictures: (image file, ID3 picture type), in tag order.
    Pictures(Vec<(String, u8)>),
}

/// One file's fields, as read from its primary tag (else its first tag).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tags {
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
}

impl Tags {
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
            // Covers aren't read with the tags (`read_cover`).
            Field::Cover => Value::Pictures(Vec::new()),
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
            Field::Cover => {}
        }
    }
}

// ── Reading and writing ───────────────────────────────────────────────────────

/// Run a lofty call, turning a panic (lofty can panic on unusual files) into
/// an error for that one file.
pub fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err("The tag library couldn't handle this file.".into()))
}

/// The file as lofty knows it. Damaged tags don't stop it: what can still be
/// read is there (see [`mend`]).
pub fn open(path: &Path) -> Result<TaggedFile, String> {
    guarded(|| mend::open(path)).map(|o| o.tagged)
}

/// Whether the file's tags can be read as they are. (For who reads from a
/// copy of only a part of the file: a damaged one needs all of it.)
pub fn healthy(path: &Path) -> bool {
    guarded(|| mend::open(path)).is_ok_and(|o| o.fine)
}

/// Read a file's fields (primary tag, else the first one; a file with no tag
/// reads as empty).
pub fn read(path: &str) -> Result<Tags, String> {
    guarded(|| read_inner(path))
}

fn read_inner(path: &str) -> Result<Tags, String> {
    let tagged = open(Path::new(path))?;
    let mut t = Tags::default();
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok(t);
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
    (t.track, t.track_total) = track(tag);
    (t.disc, t.disc_total) = disc(tag);
    let one = |k: ItemKey| tag.get_string(&k).map(String::from);
    t.comment = one(ItemKey::Comment);
    t.publisher = one(ItemKey::Label);
    t.copyright = one(ItemKey::CopyrightMessage);
    t.language = one(ItemKey::Language);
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
    let b = book::read(tag, Path::new(path));
    t.narrator = b.narrator;
    t.series = b.series;
    t.series_part = b.series_part;
    t.description = b.description;
    Ok(t)
}

/// The track number and how many there are. Vorbis comments (FLAC, OGG, Opus)
/// are plain text, and many programs write "1/7" there as in an MP3: lofty's
/// own `track()` finds no number in that.
pub fn track(tag: &Tag) -> (Option<u32>, Option<u32>) {
    pair(tag, &ItemKey::TrackNumber, &ItemKey::TrackTotal)
}

/// The disc number and how many there are, like [`track`].
pub fn disc(tag: &Tag) -> (Option<u32>, Option<u32>) {
    pair(tag, &ItemKey::DiscNumber, &ItemKey::DiscTotal)
}

/// (A total of its own counts before the one in "1/7".)
fn pair(tag: &Tag, number: &ItemKey, total: &ItemKey) -> (Option<u32>, Option<u32>) {
    let whole = |s: &str| s.trim().parse::<u32>().ok();
    let text = tag.get_string(number).unwrap_or_default();
    let (n, of) = text.split_once('/').unwrap_or((text, ""));
    (whole(n), tag.get_string(total).and_then(whole).or_else(|| whole(of)))
}

/// "1/7" as two fields, so that changing one of them keeps the other.
fn split_pair(tag: &mut Tag, number: ItemKey, total: ItemKey) {
    if !tag.get_string(&number).is_some_and(|s| s.contains('/')) {
        return;
    }
    let (n, of) = pair(tag, &number, &total);
    set_one(tag, number, &n.map(|n| n.to_string()));
    set_one(tag, total, &of.map(|n| n.to_string()));
}

/// Replace `key` with `items`, in the multi-value form the tag format keeps:
/// Vorbis comments repeat the field; ID3v2 and APE separate values with NUL
/// (pushing several ID3v2 items keeps only the last one!); MP4 and the rest
/// get one "; "-joined value, which a reader splits again.
pub fn set_items(tag: &mut Tag, key: ItemKey, items: &[String]) {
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

/// Tags that hold only a few short fields, and no cover. What doesn't fit is
/// left out without an error.
const SIMPLE: [TagType; 3] = [TagType::Id3v1, TagType::RiffInfo, TagType::AiffText];

/// The fields a simple tag has too, so that it doesn't go on with old values.
fn set_simple(tag: &mut Tag, f: Field, v: &Value) {
    let number = |n: &Option<u32>| Some(n.map(|n| n.to_string()).unwrap_or_default());
    match (f, v) {
        (Field::Title, Value::Text(t)) => set_one(tag, ItemKey::TrackTitle, t),
        (Field::Album, Value::Text(t)) => set_one(tag, ItemKey::AlbumTitle, t),
        (Field::Artists, Value::List(l)) => set_items(tag, ItemKey::TrackArtist, l),
        (Field::Genres, Value::List(l)) => set_items(tag, ItemKey::Genre, l),
        (Field::Comment, Value::Text(t)) => set_one(tag, ItemKey::Comment, t),
        (Field::Copyright, Value::Text(t)) => set_one(tag, ItemKey::CopyrightMessage, t),
        (Field::Track, Value::Number(n)) => set_one(tag, ItemKey::TrackNumber, &number(n)),
        (Field::Year, Value::Number(n)) => {
            tag.remove_key(&ItemKey::Year);
            set_one(tag, ItemKey::RecordingDate, &number(n));
            if tag.get_string(&ItemKey::RecordingDate).is_none() {
                set_one(tag, ItemKey::Year, &number(n));
            }
        }
        _ => {}
    }
}

/// Write `fields` (and nothing else) into the file at `path`. A file without
/// any tag, or with only a simple one, gets one of its format's primary type.
pub fn write(path: &str, fields: &[(Field, Value)]) -> Result<(), String> {
    guarded(|| write_inner(path, fields))
}

fn write_inner(path: &str, fields: &[(Field, Value)]) -> Result<(), String> {
    let mut id3_pending = Vec::new();
    mend::save(Path::new(path), |tagged| {
        id3_pending = change(tagged, fields)?;
        Ok(())
    })?;
    book::write_id3(path, &id3_pending)
}

/// Put `fields` into the tags; returns what `book::write_id3` has to add.
fn change(tagged: &mut TaggedFile, fields: &[(Field, Value)]) -> Result<Vec<book::Id3Pending>, String> {
    // (In FLAC an ID3 tag can only be removed.)
    let only_read = |t: &Tag| SIMPLE.contains(&t.tag_type()) || tagged.file_type() == FileType::Flac;
    if tagged.primary_tag().is_none() && tagged.first_tag().is_none_or(only_read) {
        let kind = tagged.primary_tag_type();
        let full = tagged.tags().iter().find(|t| !SIMPLE.contains(&t.tag_type())).or(tagged.first_tag());
        let mut tag = full.cloned().unwrap_or_else(|| Tag::new(kind));
        tag.re_map(kind);
        tagged.insert_tag(tag);
    }
    let tag = match tagged.primary_tag().is_some() {
        true => tagged.primary_tag_mut(),
        false => tagged.first_tag_mut(),
    }
    .ok_or("No tag found in file")?;

    let mut id3_pending = Vec::new();
    for (f, v) in fields {
        match f {
            Field::Track | Field::TrackTotal => split_pair(tag, ItemKey::TrackNumber, ItemKey::TrackTotal),
            Field::Disc | Field::DiscTotal => split_pair(tag, ItemKey::DiscNumber, ItemKey::DiscTotal),
            _ => {}
        }
        match (f, v) {
            (Field::Narrator, Value::List(l)) => id3_pending.extend(book::set(tag, BookField::Narrator, l)?),
            (Field::Series, Value::Text(t)) => id3_pending.extend(book::set(tag, BookField::Series, t.as_slice())?),
            (Field::SeriesPart, Value::Text(t)) => id3_pending.extend(book::set(tag, BookField::SeriesPart, t.as_slice())?),
            (Field::Description, Value::Text(t)) => {
                id3_pending.extend(book::set(tag, BookField::Description, t.as_slice())?)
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
                Some(n) if *n > 9999 => return Err("The year must have 4 digits.".into()),
                // (ID3 can't be read with a shorter one.)
                Some(n) if tag.tag_type() == TagType::Id3v2 => {
                    tag.remove_year();
                    set_one(tag, ItemKey::RecordingDate, &Some(format!("{n:04}")));
                }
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
            (Field::OriginalDate, Value::Text(t)) => {
                let fixed = match tag.tag_type() {
                    TagType::Id3v2 => t.as_deref().and_then(mend::correct_date),
                    _ => t.clone(),
                };
                set_one(tag, ItemKey::OriginalReleaseDate, &fixed)
            }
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
    for kind in SIMPLE {
        if let Some(tag) = tagged.tag_mut(kind) {
            fields.iter().for_each(|(f, v)| set_simple(tag, *f, v));
        }
    }
    Ok(id3_pending)
}

// ── Covers ────────────────────────────────────────────────────────────────────

/// The picture type of an image file, by extension (JPEG when unknown).
pub fn mime_of(path: &str) -> MimeType {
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
pub fn cover_slots(pics: &[Picture]) -> (usize, Vec<usize>) {
    let fronts: Vec<usize> =
        pics.iter().enumerate().filter(|(_, p)| p.pic_type() == PictureType::CoverFront).map(|(i, _)| i).collect();
    match (fronts.first(), pics.is_empty()) {
        (Some(&first), _) => (first, fronts),
        (None, false) => (0, vec![0]),
        (None, true) => (0, Vec::new()),
    }
}

/// Replace the cover pictures (see [`cover_slots`]) with `new` (image file,
/// picture type), in the same place. Other pictures (back cover, artist
/// photos…) stay where they are.
fn set_cover(tag: &mut Tag, new: &[(String, u8)]) -> Result<(), String> {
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

/// The file's cover pictures (see [`cover_slots`]), as they are.
pub fn read_cover(path: &str) -> Result<Vec<Picture>, String> {
    guarded(|| {
        let tagged = open(Path::new(path))?;
        let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else { return Ok(Vec::new()) };
        let pics = tag.pictures();
        Ok(cover_slots(pics).1.into_iter().map(|i| pics[i].clone()).collect())
    })
}

#[cfg(test)]
mod tests {
    use lofty::config::WriteOptions;
    use lofty::probe::Probe;

    use super::*;

    /// A tiny silent WAV in a fresh temp dir.
    fn wav(name: &str) -> (std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("halo-tags-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.wav");
        let (rate, samples) = (8000u32, 800u32);
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + samples * 2).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(samples * 2).to_le_bytes());
        b.resize(b.len() + samples as usize * 2, 0);
        std::fs::write(&p, b).unwrap();
        (dir, p.to_string_lossy().into_owned())
    }

    #[test]
    fn write_then_read_back() {
        let (dir, p) = wav("rw");
        assert_eq!(read(&p).unwrap(), Tags::default());
        let fields = vec![
            (Field::Title, Value::Text(Some("Song".into()))),
            (Field::Album, Value::Text(Some("Album".into()))),
            (Field::Artists, Value::List(vec!["A".into(), "B".into()])),
            (Field::AlbumArtists, Value::List(vec!["Various".into()])),
            (Field::Composers, Value::List(vec!["Ilaiyaraaja".into()])),
            (Field::Genres, Value::List(vec!["Film".into()])),
            (Field::Year, Value::Number(Some(1990))),
            (Field::Track, Value::Number(Some(3))),
        ];
        write(&p, &fields).unwrap();
        let t = read(&p).unwrap();
        for (f, v) in &fields {
            assert_eq!(&t.get(*f), v, "{f:?}");
        }
        // Only the given fields are written; clearing removes.
        write(&p, &[(Field::Year, Value::Number(None)), (Field::Title, Value::Text(None))]).unwrap();
        let t2 = read(&p).unwrap();
        assert_eq!((t2.year, t2.title.as_deref(), t2.album.as_deref()), (None, None, Some("Album")));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A WAV with only an INFO tag: what INFO can't hold must not be lost.
    #[test]
    fn a_simple_tag_gets_a_full_one_beside_it() {
        use lofty::tag::TagExt;
        let (dir, p) = wav("info");
        let mut info = Tag::new(TagType::RiffInfo);
        info.set_title("Old".into());
        info.set_artist("Singer".into());
        info.set_year(1990);
        info.set_track(4);
        info.save_to_path(&p, WriteOptions::default()).unwrap();
        let before = read(&p).unwrap();
        assert_eq!((before.title.as_deref(), before.year, before.track), (Some("Old"), Some(1990), Some(4)));

        let img = dir.join("c.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\nnew").unwrap();
        let fields = [
            (Field::Title, Value::Text(Some("New".into()))),
            (Field::Year, Value::Number(Some(1992))),
            (Field::AlbumArtists, Value::List(vec!["Various".into()])),
            (Field::Cover, Value::Pictures(vec![(img.to_string_lossy().into_owned(), PictureType::CoverFront.as_u8())])),
        ];
        write(&p, &fields).unwrap();
        let t = read(&p).unwrap();
        assert_eq!((t.title.as_deref(), t.year, t.track), (Some("New"), Some(1992), Some(4)));
        assert_eq!((t.artists, t.album_artists), (vec!["Singer".to_string()], vec!["Various".to_string()]));
        assert_eq!(read_cover(&p).unwrap().len(), 1);
        // The INFO tag goes along.
        let tagged = Probe::open(&p).unwrap().read().unwrap();
        let info = tagged.tag(TagType::RiffInfo).unwrap();
        assert_eq!((info.title().as_deref(), info.year(), info.track()), (Some("New"), Some(1992), Some(4)));
        write(&p, &[(Field::Year, Value::Number(None))]).unwrap();
        let tagged = Probe::open(&p).unwrap().read().unwrap();
        assert_eq!(tagged.tag(TagType::RiffInfo).unwrap().year(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cover_is_replaced_in_place() {
        let (dir, p) = wav("cover");
        let img = dir.join("c.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\nnew").unwrap();
        let back = dir.join("b.png");
        std::fs::write(&back, b"\x89PNG\r\n\x1a\nback").unwrap();
        let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
        let (front, back_t) = (PictureType::CoverFront.as_u8(), PictureType::CoverBack.as_u8());
        write(&p, &[(Field::Cover, Value::Pictures(vec![(s(&back), back_t)]))]).unwrap();
        // No front cover yet: the first picture counts as the cover.
        assert_eq!(read_cover(&p).unwrap().len(), 1);
        write(&p, &[(Field::Cover, Value::Pictures(vec![(s(&img), front), (s(&back), back_t)]))]).unwrap();
        let c = read_cover(&p).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].data(), b"\x89PNG\r\n\x1a\nnew");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A minimal FLAC: STREAMINFO + PADDING, no audio frames, no tags.
    fn flac(name: &str) -> (std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("halo-tags-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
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
        (dir, path.to_string_lossy().into_owned())
    }

    #[test]
    fn a_track_number_with_its_total() {
        use lofty::tag::TagExt;
        let (dir, p) = flac("pairs");
        let numbers = || {
            let t = read(&p).unwrap();
            [t.track, t.track_total, t.disc, t.disc_total]
        };
        let put = |items: &[(ItemKey, &str)]| {
            let mut tag = Tag::new(TagType::VorbisComments);
            for (k, v) in items {
                tag.insert_text(k.clone(), v.to_string());
            }
            tag.save_to_path(&p, WriteOptions::default()).unwrap();
        };
        put(&[(ItemKey::TrackNumber, "01/07"), (ItemKey::DiscNumber, " 2 / 3 ")]);
        assert_eq!(numbers(), [Some(1), Some(7), Some(2), Some(3)]);
        // Another field leaves them as they are; a new number keeps the total,
        // and a new total the number.
        write(&p, &[(Field::Title, Value::Text(Some("Song".into())))]).unwrap();
        assert_eq!(numbers(), [Some(1), Some(7), Some(2), Some(3)]);
        write(&p, &[(Field::Track, Value::Number(Some(4))), (Field::DiscTotal, Value::Number(Some(5)))]).unwrap();
        assert_eq!(numbers(), [Some(4), Some(7), Some(2), Some(5)]);
        // Cleared means gone, also out of the pair.
        put(&[(ItemKey::TrackNumber, "1/7"), (ItemKey::DiscNumber, "1/2")]);
        write(&p, &[(Field::TrackTotal, Value::Number(None)), (Field::Disc, Value::Number(None))]).unwrap();
        assert_eq!(numbers(), [Some(1), None, None, Some(2)]);
        // A total of its own counts; what is no number is none.
        put(&[(ItemKey::TrackNumber, "3/9"), (ItemKey::TrackTotal, "12"), (ItemKey::DiscNumber, "A/")]);
        assert_eq!(numbers(), [Some(3), Some(12), None, None]);
        put(&[(ItemKey::TrackNumber, "5")]);
        assert_eq!(numbers(), [Some(5), None, None, None]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn flac_keeps_multi_values_and_bpm() {
        let (dir, p) = flac("vorbis");
        write(
            &p,
            &[
                (Field::Composers, Value::List(vec!["Deva".into(), "Ilaiyaraaja".into()])),
                (Field::Lyricist, Value::List(vec!["Vairamuthu".into(), "Vaali".into()])),
                (Field::Bpm, Value::Number(Some(120))),
                (Field::SortAlbum, Value::Text(Some("Album, The".into()))),
            ],
        )
        .unwrap();
        let t = read(&p).unwrap();
        // Vorbis comments repeat the field: two separate values.
        assert_eq!(t.composers, vec!["Deva", "Ilaiyaraaja"]);
        assert_eq!(t.lyricist, vec!["Vairamuthu", "Vaali"]);
        assert_eq!(t.bpm, Some(120));
        assert_eq!(t.sort_album.as_deref(), Some("Album, The"));
        // Clearing removes them.
        write(&p, &[(Field::Bpm, Value::Number(None)), (Field::Lyricist, Value::List(vec![]))]).unwrap();
        let t = read(&p).unwrap();
        assert_eq!((t.bpm, t.lyricist.len()), (None, 0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_flac_without_room_can_be_saved() {
        // lofty 0.21 panics writing a FLAC whose last block isn't PADDING.
        let (dir, p) = flac("no-room");
        let mut b = std::fs::read(&p).unwrap();
        b[4] = 0x80; // STREAMINFO is now the last block…
        b.truncate(4 + 4 + 34); // …and the padding is gone
        std::fs::write(&p, b).unwrap();
        write(&p, &[(Field::Mood, Value::Text(Some("x".into())))]).unwrap();
        assert_eq!(read(&p).unwrap().mood.as_deref(), Some("x"));
        assert!(read("/no/such/file.mp3").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// (lofty can only remove an ID3 tag from a FLAC.)
    #[test]
    fn a_flac_with_only_an_id3_tag_gets_its_own() {
        let (dir, p) = flac("id3");
        let mut b = b"ID3\x03\0\0\0\0\0\x0eTIT2\0\0\0\x04\0\0\0Old".to_vec();
        b.extend(std::fs::read(&p).unwrap());
        std::fs::write(&p, b).unwrap();
        assert_eq!(read(&p).unwrap().title.as_deref(), Some("Old"));
        write(&p, &[(Field::Album, Value::Text(Some("Album".into())))]).unwrap();
        let t = read(&p).unwrap();
        assert_eq!((t.title.as_deref(), t.album.as_deref()), (Some("Old"), Some("Album")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wrong_file_name_ending_is_no_problem() {
        let (dir, p) = wav("ending");
        let other = dir.join("song.flac");
        std::fs::copy(&p, &other).unwrap();
        let p = other.to_str().unwrap();
        write(p, &[(Field::Title, Value::Text(Some("New".into())))]).unwrap();
        assert_eq!(read(p).unwrap().title.as_deref(), Some("New"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn labels_and_kinds() {
        assert_eq!(Field::Artists.kind(), Kind::List);
        assert_eq!(Field::Year.kind(), Kind::Number);
        assert_eq!(Field::Title.kind(), Kind::Text);
        assert!(!Field::ALL.contains(&Field::Cover));
    }
}
