//! Opens a file's tags whatever state they are in.
//!
//! lofty gives up on the whole file over one bad item: a date of letters, a
//! text in the wrong encoding, a size that is off. Here such a file is looked
//! at again with its tags put right (never on the disk: only a save writes):
//! each item is kept, corrected, or as a last resort left out.
//!
//! - [`id3`]: ID3v2 tags (MP3, AAC; inside WAV, AIFF; in front of FLAC)
//! - [`vorbis`]: Vorbis comments in FLAC, Ogg and Opus, FLAC's blocks
//! - [`mp4`]: M4A / M4B
//! - [`chunks`]: WAV and AIFF

mod chunks;
mod id3;
mod mp4;
mod vorbis;

use std::collections::HashSet;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

use lofty::config::{ParseOptions, ParsingMode, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{Accessor, TagItem};

use crate::guarded;

pub(crate) use id3::correct as correct_date;

/// How far into a damaged file to look for the sound (covers can be large).
const LOOK: u64 = 32 * 1024 * 1024;

/// A piece of the file as it should be.
#[derive(Clone)]
pub(crate) enum Part {
    New(Vec<u8>),
    /// From the file: where, how long.
    Old(u64, u64),
}

impl Part {
    fn len(&self) -> u64 {
        match self {
            Part::New(b) => b.len() as u64,
            Part::Old(_, n) => *n,
        }
    }
}

/// The file as it should be, without writing it.
pub(crate) struct View {
    file: File,
    parts: Vec<Part>,
    at: u64,
}

impl View {
    fn new(path: &Path, parts: Option<Vec<Part>>) -> std::io::Result<Self> {
        let file = File::open(path)?;
        let parts = match parts {
            Some(p) => p,
            None => vec![Part::Old(0, file.metadata()?.len())],
        };
        Ok(View { file, parts, at: 0 })
    }
}

impl Read for View {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut start = 0;
        for p in &self.parts {
            let inside = self.at - start;
            if inside < p.len() {
                let n = buf.len().min((p.len() - inside).min(1 << 30) as usize);
                let n = match p {
                    Part::New(b) => {
                        buf[..n].copy_from_slice(&b[inside as usize..inside as usize + n]);
                        n
                    }
                    Part::Old(from, _) => {
                        self.file.seek(SeekFrom::Start(from + inside))?;
                        self.file.read(&mut buf[..n])?
                    }
                };
                self.at += n as u64;
                return Ok(n);
            }
            start += p.len();
        }
        Ok(0)
    }
}

impl Seek for View {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let len: u64 = self.parts.iter().map(Part::len).sum();
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => len.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        // (Past the end is fine; reading there gives nothing.)
        self.at = at.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?.min(u64::MAX / 2);
        Ok(self.at)
    }
}

/// The file on the disk, for those who put it right.
struct Disk {
    file: File,
    len: u64,
}

impl Disk {
    fn open(path: &Path) -> std::io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Disk { file, len })
    }

    /// Up to `n` bytes from `at` on.
    fn bytes(&mut self, at: u64, n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        if self.file.seek(SeekFrom::Start(at)).is_ok() {
            let _ = (&mut self.file).take(n).read_to_end(&mut out);
        }
        out
    }
}

/// What to do about a file that can't be read or saved as it is.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    AsItIs,
    /// With its tags put right.
    Mended,
    /// Also without the tags at its end.
    NoTail,
    /// AAC with its sound blanked: lofty looks for the next frame inside the
    /// sound of the last one, and refuses what looks like one by chance.
    Quiet,
}

/// A way to open the file that works.
pub(crate) struct Opened {
    pub tagged: TaggedFile,
    /// `None`: the file as it is.
    parts: Option<Vec<Part>>,
    way: Way,
    /// Nothing is wrong with it: lofty reads it, with its tags.
    pub fine: bool,
    /// Opened without looking at its tags.
    bare: bool,
}

/// What kind of file it is by its name and, if that isn't right, by its content.
fn kinds(path: &Path) -> Vec<FileType> {
    let named = FileType::from_path(path);
    let real = File::open(path).ok().and_then(|f| Probe::new(std::io::BufReader::new(f)).guess_file_type().ok()?.file_type());
    let mut out: Vec<FileType> = named.into_iter().collect();
    if let Some(r) = real.filter(|r| !out.contains(r)) {
        out.push(r);
    }
    out
}

fn mended(path: &Path, kind: FileType, way: Way) -> Option<Vec<Part>> {
    let run = || {
        let mut disk = Disk::open(path).map_err(|e| e.to_string())?;
        Ok(match kind {
            FileType::Aac if way == Way::Quiet => id3::quiet(&mut disk),
            _ if way == Way::Quiet => None,
            FileType::Mpeg | FileType::Aac => id3::file(&mut disk, kind, way == Way::NoTail),
            // (Most often the tags are in the first bit.)
            FileType::Flac => vorbis::flac(&mut disk, 1 << 20).or_else(|| vorbis::flac(&mut disk, LOOK)),
            FileType::Vorbis | FileType::Opus | FileType::Speex => vorbis::ogg(&mut disk, 1 << 20).or_else(|| vorbis::ogg(&mut disk, LOOK)),
            FileType::Mp4 => mp4::file(&mut disk),
            FileType::Wav | FileType::Aiff => chunks::file(&mut disk, kind == FileType::Wav),
            _ => None,
        })
    };
    guarded(run).ok().flatten()
}

fn parse(view: View, kind: FileType, options: ParseOptions) -> Result<TaggedFile, String> {
    guarded(|| {
        let reader = std::io::BufReader::new(view);
        Probe::with_file_type(reader, kind).options(options).read().map_err(|e| e.to_string())
    })
}

/// Every way to open the file that works, the best first; each is only tried
/// when asked for. `Err`: what was wrong with the file as it is.
pub(crate) fn ways(path: &Path) -> impl Iterator<Item = Result<Opened, String>> + '_ {
    let relaxed = || ParseOptions::new().parsing_mode(ParsingMode::Relaxed);
    let tries = [
        (Way::AsItIs, ParseOptions::new(), false),
        (Way::Mended, ParseOptions::new(), false),
        (Way::NoTail, ParseOptions::new(), false),
        (Way::Quiet, ParseOptions::new(), false),
        (Way::Mended, relaxed(), false),
        (Way::AsItIs, relaxed(), false),
        (Way::NoTail, relaxed().read_properties(false), false),
        // Nothing of its tags can be read: as if it had none.
        (Way::Mended, relaxed().read_tags(false), true),
        (Way::AsItIs, relaxed().read_tags(false), true),
    ];
    let kinds = match File::open(path) {
        Ok(_) => Ok(kinds(path)),
        Err(e) => Err(e.to_string()),
    };
    let (kinds, gone) = match kinds {
        Ok(k) if k.is_empty() => (k, Some("No format could be determined from the provided file".to_string())),
        Ok(k) => (k, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let tries = tries.into_iter().flat_map(move |t| kinds.clone().into_iter().map(move |k| (k, t)));
    gone.into_iter().map(Err).chain(tries.enumerate().filter_map(move |(i, (kind, (way, options, bare)))| {
        let parts = match way {
            Way::AsItIs => None,
            _ => Some(mended(path, kind, way)?),
        };
        let view = match View::new(path, parts.clone()) {
            Ok(v) => v,
            Err(e) => return Some(Err(e.to_string())),
        };
        Some(parse(view, kind, options).map(|tagged| Opened { tagged, parts, way, fine: i == 0, bare }))
    }))
}

/// The file with its tags, the best way that works.
pub(crate) fn open(path: &Path) -> Result<Opened, String> {
    let mut first = None;
    for way in ways(path) {
        match way {
            Ok(o) => return Ok(with_more(path, o)),
            Err(e) => first = first.or(Some(e)),
        }
    }
    Err(first.unwrap_or_else(|| "It isn't a music file.".into()))
}

/// lofty can read a damaged file and leave things out without a word: all of
/// the tag, a full date in an ID3v2.3 year frame, or items that ended up in
/// the text of the one before.
fn with_more(path: &Path, o: Opened) -> Opened {
    let main = |t: &TaggedFile| t.primary_tag().or_else(|| t.first_tag()).cloned();
    // (Kinds of items: one that swallowed others has many values.)
    let has = |t: &TaggedFile| {
        main(t).map_or(0, |t| t.items().map(|i| i.key()).collect::<HashSet<_>>().len() + usize::from(t.picture_count() > 0))
    };
    let odd = |i: &TagItem| i.value().text().is_some_and(|t| t.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')));
    let lacks = |t: &TaggedFile| {
        main(t).is_none_or(|t| t.title().is_none() || t.album().is_none() || t.artist().is_none() || t.year().is_none() || t.items().any(odd))
    };
    if o.parts.is_some() || !lacks(&o.tagged) {
        return o;
    }
    let again = || {
        let kind = o.tagged.file_type();
        let parts = mended(path, kind, Way::Mended)?;
        let tagged = parse(View::new(path, Some(parts.clone())).ok()?, kind, ParseOptions::new()).ok()?;
        let year = |t: &TaggedFile| main(t).is_some_and(|t| t.year().is_some());
        (has(&tagged) > has(&o.tagged) || year(&tagged) && !year(&o.tagged)).then_some(Opened { tagged, parts: Some(parts), way: Way::Mended, fine: false, bare: false })
    };
    again().unwrap_or(o)
}

/// An MP3's ID3v2 tag itself, for what lofty's general tag doesn't carry.
pub(crate) fn id3v2(path: &Path) -> Option<lofty::id3::v2::Id3v2Tag> {
    [Way::AsItIs, Way::Mended, Way::NoTail].into_iter().find_map(|way| {
        let parts = match way {
            Way::AsItIs => None,
            _ => Some(mended(path, FileType::Mpeg, way)?),
        };
        let mut view = std::io::BufReader::new(View::new(path, parts).ok()?);
        let options = ParseOptions::new().read_properties(false);
        let mp3 = guarded(|| lofty::mpeg::MpegFile::read_from(&mut view, options).map_err(|e| e.to_string())).ok()?;
        mp3.id3v2().cloned()
    })
}

/// Change the file's tags with `change`, and save it. The file is only
/// written once all of it is ready: on an error it is as it was.
pub(crate) fn save(path: &Path, mut change: impl FnMut(&mut TaggedFile) -> Result<(), String>) -> Result<(), String> {
    let old = std::fs::read(path).map_err(|e| format!("Cannot read the file: {e}"))?;
    let mut first = None;
    let mut had = false;
    // (lofty reads all ID3 tags of a file, but replaces only the first.)
    let best = id3::several(&old) || open(path).map(|o| o.parts.is_some()).unwrap_or(true);
    for (i, way) in ways(path).enumerate() {
        let o = match way {
            Ok(o) => o,
            Err(e) => {
                first.get_or_insert(format!("Cannot read tags: {e}"));
                continue;
            }
        };
        // (Something would get lost: see `with_more`.)
        if i == 0 && best {
            continue;
        }
        // Without its tags only when none could be read.
        let none = o.bare || o.tagged.tags().is_empty();
        if none && had {
            break;
        }
        had |= !none;
        let run = || {
            let mut o = o;
            let kind = o.tagged.file_type();
            change(&mut o.tagged)?;
            // The tags a save doesn't replace would be read again after it.
            let parts = match (&o.parts, kind) {
                (Some(p), FileType::Mpeg | FileType::Aac) => Some(p[1..].to_vec()),
                (p, _) => p.clone(),
            };
            let mut file = Cursor::new(match parts {
                Some(p) => gather(&old, &p),
                None => vorbis::with_room(&old, kind),
            });
            let ogg = match kind {
                FileType::Vorbis | FileType::Opus | FileType::Speex => o.tagged.primary_tag().and_then(|t| vorbis::save_ogg(file.get_ref(), t)),
                _ => None,
            };
            let new = match ogg {
                Some(new) => new,
                None => {
                    o.tagged.save_to(&mut file, WriteOptions::default()).map_err(|e| format!("Failed to save tags: {e}"))?;
                    id3::credits(&o.tagged, &mut file)?;
                    file.into_inner()
                }
            };
            reads_the_same(&o.tagged, &new, kind)?;
            let new = match &o.parts {
                Some(p) if o.way == Way::Quiet => id3::loud(new, p, &old)?,
                _ => new,
            };
            let same = match kind {
                FileType::Mpeg | FileType::Aac => id3::same_sound(&old, &new, kind),
                FileType::Flac => vorbis::same_sound(&old, &new),
                FileType::Vorbis | FileType::Opus | FileType::Speex => vorbis::same_ogg(&old, &new),
                _ => true,
            };
            if same { Ok(new) } else { Err("The sound would change.".into()) }
        };
        match guarded(run) {
            Ok(new) => return put(path, &new, &old).map_err(|e| format!("Failed to save tags: {e}")),
            Err(e) => {
                first.get_or_insert(e);
            }
        }
    }
    Err(first.unwrap_or_else(|| "Failed to save tags".into()))
}

fn gather(old: &[u8], parts: &[Part]) -> Vec<u8> {
    let mut out = Vec::new();
    for p in parts {
        match p {
            Part::New(b) => out.extend_from_slice(b),
            Part::Old(from, n) => out.extend_from_slice(&old[*from as usize..(*from + *n) as usize]),
        }
    }
    out
}

/// Whether the saved file reads as it should, by lofty alone.
fn reads_the_same(saved: &TaggedFile, new: &[u8], kind: FileType) -> Result<(), String> {
    let again = Probe::with_file_type(Cursor::new(new), kind).read().map_err(|e| format!("The saved file can't be read: {e}"))?;
    if matches!(kind, FileType::Wav | FileType::Aiff) && !chunks::whole(new, kind == FileType::Wav) {
        return Err("The saved file isn't whole.".into());
    }
    let title = |t: &TaggedFile| {
        let tag = t.primary_tag().or_else(|| t.first_tag())?;
        tag.title().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    };
    if title(saved) != title(&again) {
        return Err("The saved file doesn't have the new tags.".into());
    }
    Ok(())
}

/// Write `new` over the file; what was there comes back if that fails (a full disk).
fn put(path: &Path, new: &[u8], old: &[u8]) -> std::io::Result<()> {
    let write = |bytes: &[u8]| {
        let mut f = std::fs::OpenOptions::new().write(true).open(path)?;
        f.write_all(bytes)?;
        f.set_len(bytes.len() as u64)
    };
    write(new).inspect_err(|_| {
        let _ = write(old);
    })
}

/// Where a row of items goes on after a damaged one: the first place from
/// `from` on from which `next` leads to exactly `end`.
fn resume(from: usize, end: usize, next: impl Fn(usize) -> Option<usize>) -> Option<usize> {
    (from..end).find(|&start| {
        let mut at = start;
        while at < end {
            match next(at) {
                Some(n) if n > at => at = n,
                _ => return false,
            }
        }
        at == end
    })
}

fn be32(b: &[u8]) -> usize {
    b[..4].iter().fold(0, |n, b| n << 8 | usize::from(*b))
}
