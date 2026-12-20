//! Audiobook tags that have no common lofty accessor: narrator, series
//! (movement name / number) and description.
//!
//! | Field         | MP3 (ID3v2)        | MP4 / M4B                  | FLAC / Ogg / Opus / APE |
//! |---------------|--------------------|----------------------------|-------------------------|
//! | Narrator      | `TXXX:NARRATOR`    | `©nrt` (also reads the `----:com.apple.iTunes:NARRATOR` freeform) | `NARRATOR` |
//! | Series        | `MVNM`             | `©mvn`                     | `MOVEMENTNAME`          |
//! | Series number | `MVIN`             | `©mvi`                     | `MOVEMENT`              |
//! | Description   | `TXXX:DESCRIPTION` | `desc`                     | `DESCRIPTION`           |
//!
//! lofty's generic `Tag` has no slot for ID3v2 user text (`TXXX`) frames, so
//! those are read and written on the MP3's own `Id3v2Tag`; a later generic save
//! keeps them. `Tag::push` refuses keys lofty doesn't know for a format, so the
//! others go in with `push_unchecked` (they are written and read back as is).

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::AudioFile;
use lofty::id3::v2::Id3v2Tag;
use lofty::tag::{ItemKey, ItemValue, Tag, TagExt, TagItem, TagType};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BookTags {
    pub narrator: Vec<String>,
    pub series: Option<String>,
    pub series_part: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookField {
    Narrator,
    Series,
    SeriesPart,
    Description,
}

const MP4_NARRATOR: &str = "\u{a9}nrt";
const MP4_NARRATOR_FREEFORM: &str = "----:com.apple.iTunes:NARRATOR";
const ID3_NARRATOR: &str = "NARRATOR";
const ID3_DESCRIPTION: &str = "DESCRIPTION";

/// The generic-tag key of a field in a tag format; `None` = an ID3v2 user
/// text frame (or a format with no place for it).
fn key(f: BookField, t: TagType) -> Option<ItemKey> {
    match (f, t) {
        (BookField::Series, _) => Some(ItemKey::Movement),
        (BookField::SeriesPart, _) => Some(ItemKey::MovementNumber),
        (BookField::Narrator, TagType::Mp4Ilst) => Some(ItemKey::Unknown(MP4_NARRATOR.into())),
        (BookField::Narrator, TagType::VorbisComments | TagType::Ape) => Some(ItemKey::Unknown("NARRATOR".into())),
        (BookField::Description, TagType::Mp4Ilst) => Some(ItemKey::Description),
        (BookField::Description, TagType::VorbisComments | TagType::Ape) => Some(ItemKey::Unknown("DESCRIPTION".into())),
        _ => None,
    }
}

fn id3_description(f: BookField) -> Option<&'static str> {
    match f {
        BookField::Narrator => Some(ID3_NARRATOR),
        BookField::Description => Some(ID3_DESCRIPTION),
        _ => None,
    }
}

fn clean(s: &str) -> Option<String> {
    Some(s.trim()).filter(|s| !s.is_empty()).map(String::from)
}

/// An MP3's ID3v2 tag (`None` for other files or when it can't be read).
fn read_id3(path: &Path) -> Option<Id3v2Tag> {
    let mut f = std::fs::File::open(path).ok()?;
    let mp3 = lofty::mpeg::MpegFile::read_from(&mut f, ParseOptions::new().read_properties(false)).ok()?;
    mp3.id3v2().cloned()
}

/// The book fields of a file, from its primary tag (`tag`) and, for MP3s,
/// its ID3v2 user text frames.
pub fn read(tag: &Tag, path: &Path) -> BookTags {
    let one = |k: &ItemKey| tag.get_string(k).and_then(clean);
    let mut b = BookTags {
        series: one(&ItemKey::Movement),
        series_part: one(&ItemKey::MovementNumber),
        ..Default::default()
    };
    let t = tag.tag_type();
    if t == TagType::Id3v2 {
        if let Some(id3) = read_id3(path) {
            b.narrator = id3.get_user_text(ID3_NARRATOR).and_then(clean).into_iter().collect();
            b.description = id3.get_user_text(ID3_DESCRIPTION).and_then(clean);
        }
        return b;
    }
    if let Some(k) = key(BookField::Narrator, t) {
        b.narrator = tag.get_strings(&k).filter_map(clean).collect();
        if b.narrator.is_empty() && t == TagType::Mp4Ilst {
            b.narrator = tag.get_strings(&ItemKey::Unknown(MP4_NARRATOR_FREEFORM.into())).filter_map(clean).collect();
        }
    }
    if let Some(k) = key(BookField::Description, t) {
        b.description = one(&k);
    }
    b
}

/// An ID3v2 user text frame to write after the generic save (see `write_id3`).
pub type Id3Pending = (&'static str, Option<String>);

/// Set `f` to `values` (empty = remove) in `tag`. Vorbis comments repeat a
/// narrator field per name; elsewhere several names are joined with "; ",
/// which the scanner splits again. For an ID3v2 tag the narrator and
/// description are returned for `write_id3` instead.
pub fn set(tag: &mut Tag, f: BookField, values: &[String]) -> Result<Option<Id3Pending>, String> {
    let values: Vec<String> = values.iter().filter_map(|v| clean(v)).collect();
    let joined = Some(values.join("; ")).filter(|s| !s.is_empty());
    let t = tag.tag_type();
    let Some(k) = key(f, t) else {
        return match (t, id3_description(f)) {
            (TagType::Id3v2, Some(d)) => Ok(Some((d, joined))),
            _ => Err(format!("{} can't be saved in this kind of file.", label(f))),
        };
    };
    tag.remove_key(&k);
    if f == BookField::Narrator && t == TagType::Mp4Ilst {
        tag.remove_key(&ItemKey::Unknown(MP4_NARRATOR_FREEFORM.into()));
    }
    let items = match (f, t) {
        (BookField::Narrator, TagType::VorbisComments) => values,
        _ => joined.into_iter().collect(),
    };
    for v in items {
        tag.push_unchecked(TagItem::new(k.clone(), ItemValue::Text(v)));
    }
    Ok(None)
}

/// Write ID3v2 user text frames into the MP3 at `path` (after its other tags
/// were saved).
pub fn write_id3(path: &str, pending: &[Id3Pending]) -> Result<(), String> {
    if pending.is_empty() {
        return Ok(());
    }
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mp3 = lofty::mpeg::MpegFile::read_from(&mut f, ParseOptions::new().read_properties(false))
        .map_err(|_| "Narrator and description can only be saved in MP3 files with ID3 tags.".to_string())?;
    drop(f);
    let mut tag = mp3.id3v2().cloned().unwrap_or_default();
    for (d, v) in pending {
        tag.remove_user_text(d);
        if let Some(v) = v {
            tag.insert_user_text((*d).to_string(), v.clone());
        }
    }
    tag.save_to_path(path, WriteOptions::default()).map_err(|e| format!("Failed to save tags: {e}"))
}

pub fn label(f: BookField) -> &'static str {
    match f {
        BookField::Narrator => "Narrator",
        BookField::Series => "Series",
        BookField::SeriesPart => "Series number",
        BookField::Description => "Description",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lofty::file::TaggedFileExt;
    use lofty::probe::Probe;
    use std::process::Command;

    /// A one-second file of `ext` made by ffmpeg (skips the test without it).
    fn sample(dir: &Path, ext: &str) -> Option<String> {
        let path = dir.join(format!("a.{ext}"));
        let codec: &[&str] = match ext {
            "m4b" => &["-c:a", "aac", "-f", "mp4"],
            "ogg" => &["-c:a", "libvorbis"],
            _ => &[],
        };
        let ok = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=d=1"])
            .args(codec)
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        ok.then(|| path.to_string_lossy().to_string())
    }

    fn write_all(path: &str, b: &BookTags) {
        let mut tagged = Probe::open(path).unwrap().read().unwrap();
        if tagged.primary_tag().is_none() {
            let kind = tagged.primary_tag_type();
            tagged.insert_tag(Tag::new(kind));
        }
        let tag = tagged.primary_tag_mut().unwrap();
        let mut pending = Vec::new();
        for (f, v) in [
            (BookField::Narrator, b.narrator.clone()),
            (BookField::Series, b.series.clone().into_iter().collect()),
            (BookField::SeriesPart, b.series_part.clone().into_iter().collect()),
            (BookField::Description, b.description.clone().into_iter().collect()),
        ] {
            pending.extend(set(tag, f, &v).unwrap());
        }
        tagged.save_to_path(path, WriteOptions::default()).unwrap();
        write_id3(path, &pending).unwrap();
    }

    fn read_back(path: &str) -> BookTags {
        let tagged = Probe::open(path).unwrap().read().unwrap();
        read(tagged.primary_tag().unwrap(), Path::new(path))
    }

    #[test]
    fn book_tags_round_trip_in_each_format() {
        let dir = std::env::temp_dir().join(format!("halo-book-tags-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["mp3", "m4b", "flac", "ogg"] {
            let Some(path) = sample(&dir, ext) else {
                eprintln!("ffmpeg not available: skipping {ext}");
                continue;
            };
            let b = BookTags {
                narrator: vec!["Kate Reading".into(), "Michael Kramer".into()],
                series: Some("The Wheel of Time".into()),
                series_part: Some("2".into()),
                description: Some("The second book.".into()),
            };
            write_all(&path, &b);
            let got = read_back(&path);
            let names: Vec<String> = got.narrator.iter().flat_map(|n| n.split(';')).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            assert_eq!(names, b.narrator, "{ext}");
            assert_eq!((got.series.as_deref(), got.series_part.as_deref()), (Some("The Wheel of Time"), Some("2")), "{ext}");
            assert_eq!(got.description, b.description, "{ext}");

            // A later ordinary save (title) keeps them; removing clears them.
            let mut tagged = Probe::open(&path).unwrap().read().unwrap();
            lofty::tag::Accessor::set_title(tagged.primary_tag_mut().unwrap(), "Chapter 1".into());
            tagged.save_to_path(&path, WriteOptions::default()).unwrap();
            assert_eq!(read_back(&path).description, b.description, "{ext} after another save");
            write_all(&path, &BookTags::default());
            assert_eq!(read_back(&path), BookTags::default(), "{ext} cleared");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
