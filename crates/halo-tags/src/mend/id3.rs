//! ID3v2 tags: each frame is tried by itself. Dates lofty refuses are
//! corrected, text in a wrong encoding is read as well as it can be, a cover
//! is found by its picture's first bytes.

use std::borrow::Cow;
use std::io::Cursor;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::id3::v2::{Frame as Item, FrameId, KeyValueFrame};
use lofty::tag::{ItemKey, Tag, TagExt, TagType};
use lofty::TextEncoding;

use super::{be32, Disk, Part, LOOK};
use crate::guarded;

/// A file with tags in front of its sound: first the mended tag (may be
/// empty), then the sound. `no_tail`: without APE and Lyrics3 tags at its end.
pub(super) fn file(disk: &mut Disk, kind: FileType, no_tail: bool) -> Option<Vec<Part>> {
    let frame: fn(&[u8]) -> Option<usize> = if kind == FileType::Aac { adts } else { mpeg };
    // Most often all is within the tag and the first bit of sound.
    let head = disk.bytes(0, 10);
    let first = header(&head).unwrap_or(0) as u64 + 64 * 1024;
    let mut data = disk.bytes(0, first.min(LOOK));
    let sound = match split(&data, frame) {
        Some(s) => s,
        None => {
            data = disk.bytes(0, LOOK);
            split(&data, frame)?
        }
    };
    let tag = one(&data[..sound]);
    let end = if no_tail { tail(disk) } else { disk.len };
    Some(vec![Part::New(tag), Part::Old(sound as u64, end.saturating_sub(sound as u64))])
}

/// [`file`] for AAC, its frames blank but for their headers.
pub(super) fn quiet(disk: &mut Disk) -> Option<Vec<Part>> {
    let mut parts = file(disk, FileType::Aac, false)?;
    let Part::Old(from, len) = parts.pop()? else { return None };
    let mut b = disk.bytes(from, len);
    let mut at = 0;
    while let Some(n) = adts(&b[at..]) {
        // (The last one may be cut short.)
        let end = (at + n).min(b.len());
        b[at + 7..end].fill(0);
        at = end;
    }
    let rest = b.len() - at;
    b.truncate(at);
    parts.push(Part::New(b));
    parts.push(Part::Old(from + len - rest as u64, rest as u64));
    Some(parts)
}

/// `new`, saved from what [`quiet`] gave, with the sound of `old` in it again.
pub(super) fn loud(mut new: Vec<u8>, parts: &[Part], old: &[u8]) -> Result<Vec<u8>, String> {
    let run = || {
        let [_, Part::New(blank), Part::Old(end, _)] = parts else { return None };
        let end = *end as usize;
        let at = new.windows(blank.len()).position(|w| w == blank)?;
        new[at..at + blank.len()].copy_from_slice(old.get(end - blank.len()..end)?);
        Some(new)
    };
    run().ok_or_else(|| "The sound isn't where it should be.".into())
}

/// Whether `new` has all of the sound `old` has: lofty cuts off as much as
/// the tag says it is long, also when that is wrong. (Tags at the end may differ.)
pub(super) fn same_sound(old: &[u8], new: &[u8], kind: FileType) -> bool {
    let frame: fn(&[u8]) -> Option<usize> = if kind == FileType::Aac { adts } else { mpeg };
    let Some(from) = split(old, frame) else { return true };
    let Some(to) = split(new, frame) else { return false };
    let (old, new) = (&old[from..], &new[to..]);
    let late = old.len().saturating_sub(1 << 20);
    let tag = |w: &[u8]| w == b"APETAGEX" || w == b"LYRICSBE";
    let mut end = old[late..].windows(8).position(tag).map_or(old.len(), |i| late + i);
    if old.len() >= 128 && old[old.len() - 128..].starts_with(b"TAG") {
        end = end.min(old.len() - 128);
    }
    new.get(..end) == Some(&old[..end])
}

/// Whether the file starts with more than one tag.
pub(super) fn several(b: &[u8]) -> bool {
    let Some(rest) = header(b).and_then(|e| b.get(e..)) else { return false };
    let room = rest.iter().take_while(|b| **b == 0).count();
    header(&rest[room..]).is_some()
}

/// Where the tags at the end of the file start.
fn tail(disk: &mut Disk) -> u64 {
    let from = disk.len.saturating_sub(1 << 20);
    let b = disk.bytes(from, 1 << 20);
    let at = b.windows(8).position(|w| w == b"APETAGEX" || w == b"LYRICSBE");
    at.map_or(disk.len, |i| from + i as u64)
}

/// Where the tag at the start of `b` ends, by its header.
pub(super) fn header(b: &[u8]) -> Option<usize> {
    let h = b.get(..10).filter(|h| h.starts_with(b"ID3") && h[6..].iter().all(|b| *b < 0x80))?;
    Some(10 + synchsafe(&h[6..]) + if h[5] & 0x10 != 0 { 10 } else { 0 })
}

/// Where the sound starts: after the tags if their sizes are right, else
/// wherever several frames follow each other.
fn split(b: &[u8], frame: impl Fn(&[u8]) -> Option<usize>) -> Option<usize> {
    let sounds = |at: usize| row(b, at, &frame);
    let mut at = 0;
    while let Some(end) = b.get(at..).and_then(header).filter(|e| at + e < b.len()) {
        at += end;
        at += b[at..].iter().take_while(|b| **b == 0).count();
    }
    if sounds(at) {
        return Some(at);
    }
    // (Right after a tag whose size is right first: a cover can hold anything.)
    let found = (at..b.len()).take(64 * 1024).find(|i| sounds(*i)).or_else(|| (0..b.len()).find(|i| sounds(*i)))?;
    // The tag's size may reach into the sound: frames before that lead here?
    let leads = |start: &usize| {
        let mut i = *start;
        while i < found {
            match frame(&b[i..]) {
                Some(n) => i += n,
                None => return false,
            }
        }
        i == found
    };
    (0..found).find(leads).or(Some(found))
}

/// Several frames in a row: one alone can be chance.
fn row(b: &[u8], start: usize, frame: impl Fn(&[u8]) -> Option<usize>) -> bool {
    let mut at = start;
    (0..4).all(|_| match b.get(at..).and_then(&frame) {
        Some(len) if at + len < b.len() => {
            at += len;
            true
        }
        _ => false,
    })
}

/// The tags in front of the sound: version, flags, what is in them. A tag
/// goes on to the next one or the sound, whatever its size says.
fn tags(b: &[u8]) -> Vec<(u8, u8, &[u8])> {
    let starts = |i: &usize| b[*i..].starts_with(b"ID3") && b.len() > *i + 10;
    let mut out = Vec::new();
    let mut at = (0..b.len()).find(starts);
    while let Some(start) = at {
        let from = start + 10;
        let said = header(&b[start..]).map(|e| start + e).filter(|e| *e <= b.len());
        // Its size is right when nothing, or another tag, follows.
        let right = said.filter(|e| {
            let rest = &b[*e..];
            let room = rest.iter().take_while(|b| **b == 0).count();
            rest.len() == room || rest[room..].starts_with(b"ID3")
        });
        let next = (right.unwrap_or(from)..b.len()).find(starts);
        let end = right.or(next).unwrap_or(b.len());
        out.push((b[start + 3], b[start + 5], &b[from.min(end)..end]));
        at = next;
    }
    // Its first bytes may be what is damaged.
    if out.is_empty() && frames(4, b).iter().chain(&frames(3, b)).filter(|f| f.sure).count() > 1 {
        out.push((if frames(4, b).len() > frames(3, b).len() { 4 } else { 3 }, 0, b));
    }
    out
}

/// A whole tag with these frames; nothing without any.
fn whole(version: u8, frames: &[u8]) -> Vec<u8> {
    if frames.is_empty() {
        return Vec::new();
    }
    let mut out = vec![b'I', b'D', b'3', version, 0, 0];
    out.extend(to_synchsafe(frames.len()));
    out.extend(frames);
    out
}

/// The tag in `b`, put right (inside WAV, AIFF; in front of FLAC).
pub(super) fn one(b: &[u8]) -> Vec<u8> {
    tags(b).into_iter().flat_map(|(version, flags, body)| mend(version, flags, body)).collect()
}

/// A tag whose frames can all be read: corrected, or left out.
fn mend(version: u8, flags: u8, body: &[u8]) -> Vec<u8> {
    // Try what the tag says it is, then the others: most frames wins.
    let plain = unsync(body);
    let skip = |b: &[u8]| match flags & 0x40 != 0 && b.len() > 4 {
        true if version == 4 => synchsafe(b),
        true => be32(b) + 4,
        false => 0,
    };
    // (A version there isn't is most likely the usual 2.3.)
    let first = if matches!(version, 2..=4) { version } else { 3 };
    let mut best: (usize, u8, Vec<Frame>) = (0, first, Vec::new());
    let bodies = if flags & 0x80 != 0 { vec![&plain[..], body] } else { vec![body, &plain[..]] };
    for v in [first, 4, 3, 2] {
        for b in &bodies {
            for from in [skip(b), 0] {
                let found = frames(v, b.get(from..).unwrap_or_default());
                let n = found.iter().filter(|f| f.sure).count();
                if n > best.0 {
                    best = (n, v, found);
                }
            }
        }
    }
    let (_, v, found) = best;
    let mut out = Vec::new();
    let has = |id: &[u8]| found.iter().any(|f| f.id == id);
    for f in &found {
        // (A text whose size is wrong has the next frames in it.)
        let torn = !f.sure && (f.id[0] == b'T' || f.id.starts_with(b"COM") || f.id.starts_with(b"U"));
        let good = date(v, f, &has).unwrap_or_else(|| match !torn && fits(v, &f.bytes(v)) {
            true => f.bytes(v),
            false => rescue(v, f).filter(|b| fits(v, b)).unwrap_or_default(),
        });
        out.extend(good);
    }
    whole(v, &out)
}

struct Frame<'a> {
    id: &'a [u8],
    flags: [u8; 2],
    body: Cow<'a, [u8]>,
    /// Its size is right: another frame, or nothing, follows.
    sure: bool,
}

impl Frame<'_> {
    fn bytes(&self, version: u8) -> Vec<u8> {
        make(version, self.id, self.flags, &self.body)
    }
}

fn make(version: u8, id: &[u8], flags: [u8; 2], body: &[u8]) -> Vec<u8> {
    let n = body.len();
    let mut out = id.to_vec();
    match version {
        2 => out.extend(&(n as u32).to_be_bytes()[1..]),
        4 => out.extend(to_synchsafe(n)),
        _ => out.extend((n as u32).to_be_bytes()),
    }
    if version != 2 {
        out.extend(flags);
    }
    out.extend(body);
    out
}

/// The frames in `b`; after a damaged one it goes on at the next.
fn frames(version: u8, b: &[u8]) -> Vec<Frame<'_>> {
    let (id_len, head) = if version == 2 { (3, 6) } else { (4, 10) };
    let named = |at: usize| {
        let id = |h: &[u8]| h[0].is_ascii_uppercase() && h[..id_len].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        // (After a name of three letters: a size, not a fourth letter.)
        b.get(at..at + head).is_some_and(|h| id(h) && (version != 2 || h[3] < 0x20))
    };
    // Only room from here on, and not the middle of it: no frame ends there.
    let used = b.len() - b.iter().rev().take_while(|c| **c == 0).count();
    let empty = |at: usize| at >= used && at <= used + 4;
    let sizes = |at: usize| {
        let s = &b[at + id_len..];
        // Some programs write 2.4 sizes as in 2.3, and the other way round.
        match version {
            2 => vec![usize::from(s[0]) << 16 | usize::from(s[1]) << 8 | usize::from(s[2])],
            4 if s[..4].iter().all(|b| *b < 0x80) => vec![synchsafe(s), be32(s)],
            3 if s[..4].iter().all(|b| *b < 0x80) => vec![be32(s), synchsafe(s)],
            _ => vec![be32(s)],
        }
    };
    let end_of = |at: usize| {
        sizes(at).into_iter().filter(|n| *n > 0).map(|n| at + head + n).find(|e| *e <= b.len() && (named(*e) || empty(*e)))
    };
    let mut out = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let end = if named(at) { end_of(at) } else { None };
        let sure = end.is_some();
        // Its size may be right, and the next one's name damaged.
        let said = named(at).then(|| at + head + sizes(at).into_iter().next().unwrap_or(0));
        let end = end.unwrap_or_else(|| {
            if b[at..].iter().all(|c| *c == 0) {
                return b.len();
            }
            (at + 1..b.len()).find(|i| named(*i) && end_of(*i).is_some()).unwrap_or(b.len())
        });
        if named(at) && end > at + head {
            let flags = if version == 2 { [0, 0] } else { [b[at + 8], b[at + 9]] };
            let body = Cow::Borrowed(&b[at + head..said.filter(|e| !sure && *e > at + head + 1).unwrap_or(end).min(end)]);
            // 2.4: a length before the content, zeros put after each 0xff.
            // (Bits that mean nothing: the flags are damaged.)
            let known = if version == 4 { [0x70, 0x4f] } else { [0xe0, 0xe0] };
            let (flags, body) = match flags {
                [a, f] if !sure || a & !known[0] != 0 || f & !known[1] != 0 => ([0, 0], body),
                [_, f @ 1..=3] if version == 4 && body.len() > 4 => {
                    let inner = &body[if f & 1 != 0 { 4 } else { 0 }..];
                    ([0, 0], Cow::Owned(if f & 2 != 0 { unsync(inner) } else { inner.to_vec() }))
                }
                _ => (flags, body),
            };
            out.push(Frame { id: &b[at..at + id_len], flags, body, sure });
        }
        at = end;
    }
    out
}

/// Whether lofty reads these frames, and can write them again.
fn fits(version: u8, frames: &[u8]) -> bool {
    guarded(|| {
        let err = |e: lofty::error::LoftyError| e.to_string();
        let read = |mut b: Vec<u8>| {
            b.extend([0; 64]);
            let file = lofty::mpeg::MpegFile::read_from(&mut Cursor::new(b), ParseOptions::new().read_properties(false)).map_err(err)?;
            file.id3v2().cloned().ok_or("no tag".to_string())
        };
        let tag = read(whole(version, frames))?;
        let (mut one, mut two) = (Vec::new(), Vec::new());
        tag.clone().dump_to(&mut one, WriteOptions::default()).map_err(err)?;
        Tag::from(tag).dump_to(&mut two, WriteOptions::default()).map_err(err)?;
        // (Nothing left to write is fine: it isn't read then either.)
        [one, two].into_iter().filter(|b| !b.is_empty()).try_for_each(|b| read(b).map(|_| ()))
    })
    .is_ok()
}

// ── Dates ────────────────────────────────────────────────────────────────────

/// A date frame with a date lofty reads and keeps; `None`: not a date frame.
fn date(version: u8, f: &Frame, has: &impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
    let ours: &[&[u8]] = match version {
        2 => &[b"TYE", b"TOR"],
        3 => &[b"TYER", b"TDRC", b"TORY", b"TDOR"],
        _ => &[b"TYER", b"TORY", b"TDRC", b"TDOR", b"TDRL", b"TDEN", b"TDTG"],
    };
    // (The second flag byte marks compressed, encrypted… frames.)
    if !ours.contains(&f.id) || f.flags[1] != 0 {
        return None;
    }
    let text = decode(&f.body);
    let Some(date) = correct(text.split('\0').find(|t| !t.trim().is_empty()).unwrap_or_default()) else { return Some(Vec::new()) };
    let put = |id: &[u8], text: &str| make(version, id, [0, 0], &[b"\0", text.as_bytes()].concat());
    if version == 2 {
        return Some(put(f.id, &date[..4]));
    }
    // 2.3 keeps day and month in a frame of their own.
    if version == 4 || !matches!(f.id, b"TYER" | b"TDRC") || date.len() == 4 {
        return Some(put(f.id, &date));
    }
    let mut out = put(f.id, &date[..4]);
    if date.len() >= 10 && !has(b"TDAT") {
        out.extend(put(b"TDAT", &format!("{}{}", &date[8..10], &date[5..7])));
        if date.len() >= 16 && !has(b"TIME") {
            out.extend(put(b"TIME", &format!("{}{}", &date[11..13], &date[14..16])));
        }
    }
    Some(out)
}

/// `YYYY[-MM[-DD[THH[:MM[:SS]]]]]`
fn well_formed(s: &str) -> bool {
    const SHAPE: &[u8] = b"9999-99-99T99:99:99";
    [4, 7, 10, 13, 16, 19].contains(&s.len()) && s.bytes().zip(SHAPE).all(|(b, p)| if *p == b'9' { b.is_ascii_digit() } else { b == *p })
}

/// What can be kept of a date: all of it if it is fine, else as much as makes
/// sense ("2024-10-2", "12/05/1988", "May 1988"), or nothing without a year.
pub(crate) fn correct(s: &str) -> Option<String> {
    let s = s.trim();
    let within = |r: std::ops::Range<usize>, min: u8, max: u8| s.get(r).is_none_or(|p| p.parse::<u8>().is_ok_and(|n| (min..=max).contains(&n)));
    if well_formed(s) && within(5..7, 1, 12) && within(8..10, 1, 31) && within(11..13, 0, 23) && within(14..16, 0, 59) && within(17..19, 0, 59) {
        return Some(s.to_string());
    }
    let year = |p: &&str| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit());
    let mut parts = s.split(['-', '/', '.', 'T', ' ']);
    let Some(y) = parts.next().filter(year) else {
        // Somewhere else in it.
        return s.split(|c: char| !c.is_ascii_digit()).find(year).filter(|y| *y != "0000").map(String::from);
    };
    let mut out = y.to_string();
    for max in [12, 31] {
        let n = parts.next().filter(|p| p.len() <= 2).and_then(|p| p.parse::<u8>().ok());
        let Some(n) = n.filter(|n| (1..=max).contains(n)) else { break };
        out.push_str(&format!("-{n:02}"));
    }
    Some(out)
}

// ── Text and covers ──────────────────────────────────────────────────────────

/// What can be kept of a frame lofty refuses.
fn rescue(version: u8, f: &Frame) -> Option<Vec<u8>> {
    let put = |body: &[u8]| Some(make(version, f.id, [0, 0], body));
    // Empty values in a row aren't text any more.
    let whole_text = |s: &str| {
        let s = s.trim_start_matches('\0');
        s.split("\0\0").next().unwrap_or_default().trim_end_matches('\0').to_string()
    };
    match f.id {
        b"APIC" | b"PIC" => {
            let (at, mime) = picture(&f.body)?;
            // (The type is the byte before the description, if that is empty.)
            let kind = at.checked_sub(2).map(|i| f.body[i]).filter(|k| (1..=20).contains(k)).unwrap_or(3);
            let head = match version {
                2 => [b"\0".as_slice(), if mime == "image/png" { b"PNG".as_slice() } else { b"JPG" }, &[kind, 0]].concat(),
                _ => [b"\0", mime.as_bytes(), &[0, kind, 0]].concat(),
            };
            put(&[&head, &f.body[at..]].concat())
        }
        b"COMM" | b"USLT" | b"COM" | b"ULT" => {
            let lang = f.body.get(1..4)?;
            let lang = if lang.iter().all(u8::is_ascii_alphabetic) { lang } else { b"eng" };
            let text = decode(&[&f.body[..1], &f.body[4..]].concat());
            let (about, text) = text.split_once('\0').unwrap_or(("", &text));
            let text = whole_text(text);
            let (enc, parts) = encode(version, &[about, &text]);
            (!text.trim().is_empty()).then(|| put(&[&[enc], lang, &parts].concat()))?
        }
        [b'T', ..] => {
            let text = whole_text(&decode(&f.body));
            let (enc, parts) = encode(version, &text.split('\0').collect::<Vec<_>>());
            (!text.trim().is_empty()).then(|| put(&[&[enc], &parts[..]].concat()))?
        }
        _ => None,
    }
}

/// Where a picture starts in `b`, and its kind.
pub(super) fn picture(b: &[u8]) -> Option<(usize, &'static str)> {
    let kind = |w: &[u8]| match w {
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        _ => None,
    };
    b.windows(4).enumerate().find_map(|(i, w)| Some((i, kind(w)?)))
}

/// A frame's text (its first byte: the encoding), as well as it can be read.
fn decode(b: &[u8]) -> String {
    let Some((enc, text)) = b.split_first() else { return String::new() };
    let wide = |little: bool, t: &[u8]| {
        let unit = |c: &[u8]| if little { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) };
        String::from_utf16_lossy(&t.as_chunks::<2>().0.iter().map(|c| unit(c)).collect::<Vec<_>>())
    };
    let latin = |t: &[u8]| t.iter().map(|b| char::from(*b)).collect::<String>();
    let s = match (enc, text) {
        (1, [0xfe, 0xff, t @ ..]) | (2, t) => wide(false, t),
        (_, [0xff, 0xfe, t @ ..]) | (1, t) => wide(true, t),
        (0, t) => latin(t),
        // Old programs put other encodings where UTF-8 should be.
        (_, t) => match String::from_utf8_lossy(t) {
            s if s.contains('\u{fffd}') && !s.chars().any(|c| !c.is_ascii() && c != '\u{fffd}') => latin(t),
            s => s.into_owned(),
        },
    };
    s.chars().filter(|c| *c == '\0' || *c == '\n' || *c == '\t' || !c.is_control() && *c != '\u{feff}').collect()
}

/// An encoding this version has, and the texts in it with zeros between.
fn encode(version: u8, parts: &[&str]) -> (u8, Vec<u8>) {
    if version == 4 {
        return (3, parts.join("\0").into_bytes());
    }
    let wide = |s: &&str| [0xfeff].into_iter().chain(s.encode_utf16()).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    (1, parts.iter().map(wide).collect::<Vec<_>>().join(&[0u8, 0][..]))
}

// ── Bytes ────────────────────────────────────────────────────────────────────

/// Without the zeros put after each 0xff, if the whole tag has them.
fn unsync(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut after = false;
    for &x in b {
        if !(after && x == 0) {
            out.push(x);
        }
        after = x == 0xff;
    }
    out
}

fn synchsafe(b: &[u8]) -> usize {
    b[..4].iter().fold(0, |n, b| n << 7 | usize::from(b & 0x7f))
}

fn to_synchsafe(n: usize) -> [u8; 4] {
    [21, 14, 7, 0].map(|s| (n >> s & 0x7f) as u8)
}

/// How long the AAC (ADTS) frame at the start of `b` is, by its header.
fn adts(b: &[u8]) -> Option<usize> {
    let h = b.get(..7)?;
    let ok = h[0] == 0xff && h[1] & 0xf6 == 0xf0 && (h[2] >> 2) & 0xf < 13;
    let len = (usize::from(h[3]) & 3) << 11 | usize::from(h[4]) << 3 | usize::from(h[5]) >> 5;
    (ok && len >= 7).then_some(len)
}

/// How long the MPEG frame at the start of `b` is, by its header.
fn mpeg(b: &[u8]) -> Option<usize> {
    let &[0xff, h1, h2, _, ..] = b else { return None };
    let (version, layer) = (h1 >> 3 & 3, h1 >> 1 & 3);
    let (rate, hz) = (usize::from(h2 >> 4), usize::from(h2 >> 2 & 3));
    if h1 & 0xe0 != 0xe0 || version == 1 || layer == 0 || rate == 0 || rate == 15 || hz == 3 {
        return None;
    }
    let (first, padding) = (version == 3, usize::from(h2 >> 1 & 1));
    const KBPS: [[usize; 14]; 5] = [
        [32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
        [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
        [32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
        [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    // (Layer: 3 is I, 2 is II, 1 is III. Version: 3 is 1, 2 is 2, 0 is 2.5.)
    let table = match (first, layer) {
        (true, 3) => 0,
        (true, 2) => 1,
        (true, _) => 2,
        (false, 3) => 3,
        (false, _) => 4,
    };
    let bits = KBPS[table][rate - 1] * 1000;
    let hz = [44_100, 48_000, 32_000][hz] / [4, 1, 2, 1][usize::from(version)];
    Some(match (first, layer) {
        (_, 3) => (12 * bits / hz + padding) * 4,
        (false, 1) => 72 * bits / hz + padding,
        _ => 144 * bits / hz + padding,
    })
}

/// lofty reads these credits (an IPLS or TIPL frame) into its general tag, but
/// leaves them out when it saves one.
const CREDITS: [(ItemKey, &str); 5] = [
    (ItemKey::Producer, "producer"),
    (ItemKey::Arranger, "arranger"),
    (ItemKey::Engineer, "engineer"),
    (ItemKey::MixDj, "DJ-mix"),
    (ItemKey::MixEngineer, "mix"),
];

/// Puts the credits of `tagged` into the just saved `file`, if it has any.
pub(super) fn credits(tagged: &TaggedFile, file: &mut Cursor<Vec<u8>>) -> Result<(), String> {
    let Some(tag) = tagged.tag(TagType::Id3v2) else { return Ok(()) };
    let mut pairs: Vec<(String, String)> =
        CREDITS.iter().flat_map(|(k, name)| tag.get_strings(k).map(|v| (name.to_string(), v.to_string()))).collect();
    if pairs.is_empty() {
        return Ok(());
    }
    let wrong = |e: lofty::error::LoftyError| format!("Failed to save tags: {e}");
    let options = ParseOptions::new().read_properties(false);
    file.set_position(0);
    let now = match tagged.file_type() {
        FileType::Mpeg => lofty::mpeg::MpegFile::read_from(file, options).map_err(wrong)?.id3v2().cloned(),
        FileType::Aac => lofty::aac::AacFile::read_from(file, options).map_err(wrong)?.id3v2().cloned(),
        FileType::Wav => lofty::iff::wav::WavFile::read_from(file, options).map_err(wrong)?.id3v2().cloned(),
        FileType::Aiff => lofty::iff::aiff::AiffFile::read_from(file, options).map_err(wrong)?.id3v2().cloned(),
        _ => None,
    };
    let Some(mut now) = now else { return Ok(()) };
    let id = || FrameId::Valid("TIPL".into());
    // (Other roles are still there.)
    for f in now.remove(&id()) {
        if let Item::KeyValue(f) = f {
            pairs.extend(f.key_value_pairs);
        }
    }
    now.insert(Item::KeyValue(KeyValueFrame::new(id(), TextEncoding::UTF8, pairs)));
    file.set_position(0);
    now.save_to(file, WriteOptions::default()).map_err(wrong)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{read, write, Field, Value};

    /// 128 kbps, 44.1 kHz, silent.
    fn sound() -> Vec<u8> {
        let mut frame = vec![0xff, 0xfb, 0x90, 0x00];
        frame.resize(417, 0);
        frame.repeat(20)
    }

    fn title(t: &str) -> [(Field, Value); 1] {
        [(Field::Title, Value::Text(Some(t.into())))]
    }

    fn text(version: u8, id: &[u8], s: &[u8]) -> Vec<u8> {
        make(version, id, [0, 0], &[b"\0", s].concat())
    }

    fn tag(version: u8, flags: u8, body: &[u8]) -> Vec<u8> {
        [&[b'I', b'D', b'3', version, 0, flags], &to_synchsafe(body.len())[..], body].concat()
    }

    /// The file reads with this title and album, takes a new title, and keeps
    /// the album and its sound. Returns the year.
    fn survives(name: &str, file: &[u8]) -> Option<u32> {
        let path = std::env::temp_dir().join(format!("halo-tags-mend-{name}-{}.mp3", std::process::id()));
        let p = path.to_str().unwrap();
        std::fs::write(p, file).unwrap();
        let t = read(p).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((t.title.as_deref(), t.album.as_deref()), (Some("Old"), Some("Kept")), "{name}");
        write(p, &title("New")).unwrap_or_else(|e| panic!("{name}: {e}"));
        let after = read(p).unwrap();
        assert_eq!((after.title.as_deref(), after.album.as_deref(), after.year), (Some("New"), Some("Kept"), t.year), "{name}");
        assert!(std::fs::read(p).unwrap().ends_with(&sound()), "{name}: every frame is still there");
        std::fs::remove_file(path).unwrap();
        t.year
    }

    #[test]
    fn a_damaged_tag_reads_and_saves() {
        let frames = |v: u8, more: &[u8]| {
            let (t, a): (&[u8], &[u8]) = if v == 2 { (b"TT2", b"TAL") } else { (b"TIT2", b"TALB") };
            [&text(v, t, b"Old"), more, &text(v, a, b"Kept")].concat()
        };
        let room = [0; 64];
        for (name, v, flags, body, year) in [
            // "Timestamp segment contains non-digit characters"
            ("letters-4", 4, 0, frames(4, &text(4, b"TDRC", b"abcd-ef")), None),
            ("letters-3", 3, 0, frames(3, &text(3, b"TYER", b"www.")), None),
            ("date-of-words", 4, 0, frames(4, &text(4, b"TDRC", b"May 1988")), Some(1988)),
            ("release-date", 4, 0, frames(4, &text(4, b"TDRL", b"x")), None),
            ("version-2", 2, 0, frames(2, &text(2, b"TYE", b"19x8")), None),
            ("unsync", 3, 0x80, frames(3, &text(3, b"TYER", b"abcd")), None),
            ("footer-flag", 4, 0x10, frames(4, &text(4, b"TDRC", b"abcd")), None),
            ("extended-4", 4, 0x40, [&[0, 0, 0, 6, 1, 0][..], &frames(4, &text(4, b"TDRC", b"abcd"))].concat(), None),
            ("extended-3", 3, 0x40, [&[0, 0, 0, 6, 0, 0, 0, 0, 0, 0][..], &frames(3, &text(3, b"TYER", b"abcd"))].concat(), None),
            ("bad-encoding", 4, 0, frames(4, &make(4, b"TPE1", [0, 0], b"\x09Someone")), None),
            ("not-utf-8", 4, 0, frames(4, &make(4, b"TPE1", [0, 0], b"\x03caf\xe9")), None),
            ("size-past-the-end", 4, 0, frames(4, b"TPE1\0\x7f\x7f\x7f\0\0\x03Someone"), None),
            ("no-version", 9, 0, frames(3, &[]), None),
        ] {
            let tag = tag(v, flags, &[&body[..], &room].concat());
            // (A footer, if it says that there is one.)
            let footer = if flags & 0x10 != 0 { [&b"3DI"[..], &tag[3..10]].concat() } else { Vec::new() };
            assert_eq!(survives(name, &[&tag[..], &footer, &sound()].concat()), year, "{name}");
        }
        // Two tags, the second one damaged.
        let first = tag(4, 0, &frames(4, &[]));
        let second = tag(4, 0, &text(4, b"TDRC", b"abcd"));
        survives("two-tags", &[first, second, sound()].concat());
    }

    #[test]
    fn saves_into_an_mp3_with_leftovers_of_an_older_tag() {
        let frames = [text(4, b"TIT2", b"Old"), text(4, b"TALB", b"Kept")].concat();
        let junk = b"TIT2\0\0\0\x05\0\0\0Rest".repeat(200);
        survives("leftovers", &[tag(4, 0, &frames), junk, sound()].concat());
    }

    /// A song from the web: an advert in every field, also in a date, which
    /// made lofty refuse the file ("Timestamp segment contains non-digit
    /// characters"). Its credits stay too.
    #[test]
    fn an_advert_for_a_date() {
        let path = std::env::temp_dir().join(format!("halo-tags-mend-advert-{}.mp3", std::process::id()));
        let p = path.to_str().unwrap();
        let wide = |s: &str| [&[0xff, 0xfe][..], &s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()].concat();
        let make = |id: &[u8], encoding: u8, body: &[u8]| {
            [id, &(body.len() as u32 + 1).to_be_bytes()[..], &[0, 0, encoding], body].concat()
        };
        let body = [
            make(b"IPLS", 0, b"engineer\0Anna\0violin\0Ben\0mix\0Cleo\0"),
            make(b"TALB", 0, b"Snegithiye - Advert.com"),
            make(b"TBPM", 1, &wide("Advert.Com")),
            make(b"TDRL", 1, &wide("Advert.Com")),
            make(b"TIT2", 0, b"Radhai - Advert.com"),
            make(b"TYER", 1, &wide("2000")),
        ]
        .concat();
        std::fs::write(p, [tag(3, 0, &body), sound()].concat()).unwrap();
        assert!(!crate::healthy(&path));
        let t = read(p).unwrap();
        assert_eq!((t.title.as_deref(), t.year), (Some("Radhai - Advert.com"), Some(2000)));
        for new in ["New", "Newer"] {
            write(p, &title(new)).unwrap();
            let t = read(p).unwrap();
            assert_eq!((t.title.as_deref(), t.album.as_deref(), t.year), (Some(new), Some("Snegithiye - Advert.com"), Some(2000)));
            assert!(crate::healthy(&path) && std::fs::read(p).unwrap().ends_with(&sound()));
            let id3 = super::super::id3v2(&path).unwrap();
            let Some(Item::KeyValue(f)) = id3.get(&FrameId::Valid("TIPL".into())) else { panic!("no credits") };
            let mut all: Vec<_> = f.key_value_pairs.iter().map(|(k, v)| format!("{k} {v}")).collect();
            all.sort();
            assert_eq!(all, ["engineer Anna", "mix Cleo", "violin Ben"]);
        }
        std::fs::remove_file(path).unwrap();
    }

    /// A second tag's album isn't replaced by lofty, which then reads it again.
    #[test]
    fn several_tags_become_one() {
        let path = std::env::temp_dir().join(format!("halo-tags-mend-several-{}.mp3", std::process::id()));
        let p = path.to_str().unwrap();
        let (a, b) = (tag(3, 0, &text(3, b"TIT2", b"Old")), tag(3, 0, &text(3, b"TALB", b"Kept")));
        std::fs::write(p, [a, b, sound()].concat()).unwrap();
        assert!(!crate::healthy(&path) || read(p).unwrap().album.is_some());
        write(p, &[(Field::Album, Value::Text(Some("New".into())))]).unwrap();
        let t = read(p).unwrap();
        assert_eq!((t.title.as_deref(), t.album.as_deref()), (Some("Old"), Some("New")));
        assert!(!several(&std::fs::read(p).unwrap()));
        std::fs::remove_file(path).unwrap();
    }

    /// Healthy, but with what looks like a (wrong) frame's start in its sound.
    #[test]
    fn aac_with_sound_like_a_frame_start() {
        let frame = |n: u8| {
            let mut f = vec![0xff, 0xf1, 0x50, 0x80, (300 >> 3) as u8, ((300 & 7) << 5) as u8 | 0x1f, 0xfc];
            f.resize(300, n);
            f[100..103].copy_from_slice(&[0xff, 0xf1, 0x3c]);
            f
        };
        let sound: Vec<u8> = (0..200).flat_map(frame).collect();
        let mut old = b"TAGOld one".to_vec();
        old.resize(128, 0);
        for (name, file, first) in [
            ("plain", sound.clone(), None),
            ("old", [&sound[..], &old].concat(), Some("Old one")),
            ("cut", sound[..sound.len() - 50].to_vec(), None),
            ("zeros", [&[0; 2048][..], &sound].concat(), None),
        ] {
            let path = std::env::temp_dir().join(format!("halo-tags-mend-aac-{name}-{}.aac", std::process::id()));
            let p = path.to_str().unwrap();
            std::fs::write(p, &file).unwrap();
            assert!(!crate::healthy(&path), "lofty reads it: `quiet` can go");
            assert_eq!(read(p).unwrap().title.as_deref(), first, "{name}");
            assert!(crate::open(&path).unwrap().properties().duration().as_secs() >= 4, "{name}");
            for t in ["New", "Newer"] {
                write(p, &title(t)).unwrap();
                assert_eq!(read(p).unwrap().title.as_deref(), Some(t), "{name}");
            }
            let now = std::fs::read(p).unwrap();
            let heard = &sound[..file.len().min(sound.len())];
            assert!(now.windows(heard.len()).any(|w| w == heard), "{name}: the sound changed");
            std::fs::remove_file(path).unwrap();
        }
    }

    /// Nothing that is sound: whatever happens, the file isn't made worse.
    #[test]
    fn a_failed_save_leaves_the_file_as_it_was() {
        let path = std::env::temp_dir().join(format!("halo-tags-mend-no-sound-{}.mp3", std::process::id()));
        let p = path.to_str().unwrap();
        let broken = [&tag(4, 0, &text(4, b"TIT2", b"Old"))[..], &b"nothing of this is sound ".repeat(200)].concat();
        std::fs::write(p, &broken).unwrap();
        assert!(write(p, &title("New")).is_err());
        assert_eq!(std::fs::read(p).unwrap(), broken);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn dates() {
        for (from, to) in [
            ("1988", Some("1988")),
            ("1988-05-12", Some("1988-05-12")),
            ("2024-10-2", Some("2024-10-02")),
            ("1988-13-40", Some("1988")),
            ("12/05/1988", Some("1988")),
            ("May 1988", Some("1988")),
            ("0000", None),
            ("unknown", None),
            ("", None),
        ] {
            assert_eq!(correct(from).as_deref().filter(|d| *d != "0000"), to, "{from}");
        }
    }
}
