//! Vorbis comments (FLAC, Ogg Vorbis, Opus) and FLAC's blocks.

use lofty::config::WriteOptions;
use lofty::file::FileType;
use lofty::ogg::VorbisComments;
use lofty::tag::{Tag, TagExt};

use super::{be32, resume, Disk, Part};

// ── Comments ─────────────────────────────────────────────────────────────────

/// Vendor, number of comments, comments ("KEY=value", each after its length):
/// those that are whole, in no more bytes than before.
fn comments(b: &[u8]) -> Vec<u8> {
    let text = |at: usize| {
        let n = le32(b.get(at..)?)?;
        b.get(at + 4..at + 4 + n)
    };
    // "KEY=" and not much else than text after it.
    let comment = |at: usize| {
        let c = text(at)?;
        let key = c.iter().position(|x| *x == b'=').filter(|n| (1..=64).contains(n))?;
        c[..key].iter().all(|x| x.is_ascii_graphic() || *x == b' ').then_some(c)
    };
    // (Its size is wrong when there are numbers in it: the next ones' sizes.)
    let odd = |c: &[u8]| c.iter().position(|x| *x < 0x20 && !matches!(x, b'\n' | b'\r' | b'\t'));
    let good = |at: usize| comment(at).filter(|c| odd(c).is_none());
    let vendor = text(0).filter(|v| v.len() < 1024 && !v.contains(&0)).unwrap_or_default();
    let mut at = if vendor.is_empty() && text(0).is_none_or(|v| !v.is_empty()) { 4 } else { 8 + vendor.len() };
    let mut out = Vec::new();
    let mut n = 0u32;
    while at + 4 < b.len() {
        let Some(mut c) = comment(at) else {
            at += 1;
            continue;
        };
        if let Some(i) = odd(c) {
            let end = (1..c.len()).find(|e| good(at + 4 + e).is_some()).unwrap_or(i).min(i + 1);
            c = &c[..end];
            if !c.contains(&b'=') {
                at += 1;
                continue;
            }
        }
        // (lofty reads only UTF-8: other text as it may have been meant.)
        let c = match std::str::from_utf8(c) {
            Ok(s) => s.to_string(),
            Err(_) => c.iter().map(|x| if x.is_ascii() { char::from(*x) } else { '?' }).collect(),
        };
        out.extend((c.len() as u32).to_le_bytes());
        out.extend(c.as_bytes());
        n += 1;
        at += 4 + c.len();
    }
    let vendor = std::str::from_utf8(vendor).unwrap_or_default().as_bytes();
    [&(vendor.len() as u32).to_le_bytes(), vendor, &n.to_le_bytes(), &out].concat()
}

fn le32(b: &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize)
}

// ── Ogg ──────────────────────────────────────────────────────────────────────

/// The page at `at`, if there is one: flags, place in the sound, sizes of its
/// pieces, content, where it ends.
struct Page<'a> {
    flags: u8,
    place: u64,
    sizes: &'a [u8],
    content: &'a [u8],
    end: usize,
    /// Its checksum is right.
    whole: bool,
}

impl Page<'_> {
    /// Headers are at 0, or at -1 when no packet ends on the page.
    fn sound(&self) -> bool {
        !matches!(self.place, 0 | u64::MAX)
    }
}

fn page(b: &[u8], at: usize) -> Option<Page<'_>> {
    let h = b.get(at..at + 27).filter(|h| h.starts_with(b"OggS"))?;
    let from = at + 27 + usize::from(h[26]);
    let sizes = b.get(at + 27..from)?;
    let end = from + sizes.iter().map(|s| usize::from(*s)).sum::<usize>();
    let content = b.get(from..end)?;
    let sum = checksum(&[&h[..22], &[0; 4], &h[26..]], &[sizes, content]);
    Some(Page { flags: h[5], place: u64::from_le_bytes(h[6..14].try_into().ok()?), sizes, content, end, whole: sum == h[22..26] })
}

/// A page's checksum, its pieces one after the other.
fn checksum(head: &[&[u8]], rest: &[&[u8]]) -> [u8; 4] {
    const TABLE: [u32; 256] = {
        let mut t = [0; 256];
        let mut i = 0;
        while i < 256 {
            let (mut c, mut n) = ((i as u32) << 24, 0);
            while n < 8 {
                c = if c >> 31 != 0 { c << 1 ^ 0x04c1_1db7 } else { c << 1 };
                n += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    let all = head.iter().chain(rest).flat_map(|p| p.iter());
    all.fold(0u32, |c, b| c << 8 ^ TABLE[usize::from((c >> 24) as u8 ^ b)]).to_le_bytes()
}

/// Writes pages, numbered.
struct Pages {
    out: Vec<u8>,
    serial: [u8; 4],
    number: u32,
}

impl Pages {
    fn put(&mut self, flags: u8, place: u64, sizes: &[u8], content: &[u8]) {
        let head = [&b"OggS\0"[..], &[flags], &place.to_le_bytes(), &self.serial, &self.number.to_le_bytes()].concat();
        let count = [sizes.len() as u8];
        let sum = checksum(&[&head, &[0; 4], &count], &[sizes, content]);
        for p in [&head[..], &sum, &count, sizes, content] {
            self.out.extend_from_slice(p);
        }
        self.number += 1;
    }

    /// These packets, on as many pages as they need.
    fn packets(&mut self, flags: u8, all: &[&[u8]]) {
        // (255: it goes on. One whose size is a multiple of it ends with 0.)
        let sizes: Vec<u8> = all.iter().flat_map(|p| std::iter::repeat_n(255, p.len() / 255).chain([(p.len() % 255) as u8])).collect();
        let content = all.concat();
        let (mut from, mut goes_on) = (0, false);
        for s in sizes.chunks(255) {
            let n: usize = s.iter().map(|s| usize::from(*s)).sum();
            let place = if s.iter().all(|s| *s == 255) { u64::MAX } else { 0 };
            self.put(flags | u8::from(goes_on), place, s, &content[from..from + n]);
            from += n;
            goes_on = s.ends_with(&[255]);
        }
    }
}

/// What is in front of an Ogg file's sound.
struct Front {
    serial: [u8; 4],
    /// The first packet: what the sound is.
    info: Vec<u8>,
    mark: &'static [u8],
    /// The comments, without their mark.
    comments: Vec<u8>,
    /// Vorbis: a third packet, needed to play it.
    setup: Option<Vec<u8>>,
    /// Where the sound's pages start.
    sound: usize,
}

impl Front {
    fn read(b: &[u8]) -> Option<Front> {
        const SETUP: &[u8] = b"\x05vorbis";
        let start = find(b, b"OggS", 0)?;
        let first = page(b, start)?;
        let info = first.content.to_vec();
        let (mark, count): (&[u8], _) = match () {
            _ if info.starts_with(b"OpusHead") => (b"OpusTags", 1),
            _ if info.starts_with(b"\x01vorbis") => (b"\x03vorbis", 2),
            _ if info.starts_with(b"Speex") => (b"", 1),
            _ => return None,
        };
        // Everything up to the sound, in one piece.
        let (mut content, mut ends, mut at) = (Vec::new(), Vec::new(), first.end);
        let mut right = true;
        while at < b.len() {
            if let Some(p) = page(b, at).filter(|p| p.whole || p.end == b.len() || b[p.end..].starts_with(b"OggS")) {
                if p.sound() && p.whole {
                    break;
                }
                let mut from = content.len();
                for s in p.sizes {
                    from += usize::from(*s);
                    if *s < 255 {
                        ends.push(from);
                    }
                }
                content.extend_from_slice(p.content);
                at = p.end;
                if right && ends.len() >= count {
                    break;
                }
                continue;
            }
            // A page whose header is damaged: it goes on to the next whole one.
            right = false;
            let mut next = at;
            let end = loop {
                match find(b, b"OggS", next + 1) {
                    Some(i) if page(b, i).is_some_and(|p| p.whole) => break i,
                    Some(i) => next = i,
                    None => return None,
                }
            };
            let raw = &b[at..end];
            let marked = [mark, SETUP].iter().filter(|m| !m.is_empty()).filter_map(|m| find(raw, m, 0)).min().filter(|i| *i < 27 + 256);
            // (As many sizes as a page of this length has, if nothing tells.)
            let from = marked.unwrap_or_else(|| 27 + raw.len().saturating_sub(27).div_ceil(256));
            content.extend_from_slice(raw.get(from..)?);
            at = end;
        }
        let setup = match count {
            2 => Some(if right { *ends.first()? } else { find(&content, SETUP, 0)? }),
            _ => None,
        };
        let end = if right { *ends.get(count - 1)? } else { content.len() };
        let setup_bytes = setup.map(|i| content[i..end].to_vec());
        if setup_bytes.as_ref().is_some_and(|s| !s.starts_with(SETUP)) {
            return None;
        }
        content.truncate(setup.unwrap_or(end));
        let comments = content.get(mark.len()..)?.to_vec();
        let serial = b[start + 14..start + 18].try_into().ok()?;
        Some(Front { serial, info, mark, comments, setup: setup_bytes, sound: at })
    }

    /// The pages in front of the sound, with these comments.
    fn write(&self, comments: &[u8]) -> Pages {
        let mut out = Pages { out: Vec::new(), serial: self.serial, number: 0 };
        // (The first packet has a page of its own.)
        out.packets(2, &[&self.info]);
        let end: &[u8] = if self.setup.is_some() { &[1] } else { &[] };
        let comments = [self.mark, comments, end].concat();
        let both: Vec<&[u8]> = [&comments[..]].into_iter().chain(self.setup.as_deref()).collect();
        out.packets(0, &both);
        out
    }
}

/// The comments put right, on new pages.
pub(super) fn ogg(disk: &mut Disk, look: u64) -> Option<Vec<Part>> {
    let front = Front::read(&disk.bytes(0, look))?;
    let at = front.sound as u64;
    Some(vec![Part::New(front.write(&comments(&front.comments)).out), Part::Old(at, disk.len - at)])
}

/// Ogg Vorbis, Opus or Speex with these comments. (lofty 0.21 writes a packet
/// wrong whose size is a multiple of 255.)
pub(super) fn save_ogg(old: &[u8], tag: &Tag) -> Option<Vec<u8>> {
    let front = Front::read(old)?;
    let before = &front.comments;
    let vendor = before.get(4..4 + le32(before)?).and_then(|v| std::str::from_utf8(v).ok()).unwrap_or_default();
    let mut comments = VorbisComments::from(tag.clone());
    comments.set_vendor(vendor.to_string());
    let mut new = Vec::new();
    comments.dump_to(&mut new, WriteOptions::default()).ok()?;
    let mut pages = front.write(&new);
    // The sound's pages get new numbers; what isn't a page stays as it is.
    let mut at = front.sound;
    while let Some(p) = page(old, at).filter(|_| old[at + 14..at + 18] == front.serial) {
        pages.put(p.flags, p.place, p.sizes, p.content);
        at = p.end;
    }
    pages.out.extend_from_slice(&old[at..]);
    Some(pages.out)
}

/// Whether `new` has all of the sound `old` has.
pub(super) fn same_ogg(old: &[u8], new: &[u8]) -> bool {
    let sound = |b: &[u8]| {
        let (mut out, mut at) = (Vec::new(), 0);
        while let Some(i) = find(b, b"OggS", at) {
            at = match page(b, i) {
                Some(p) if p.sound() && (p.whole || !out.is_empty()) => {
                    out.extend_from_slice(p.content);
                    p.end
                }
                _ => i + 1,
            };
        }
        out
    };
    sound(old) == sound(new)
}

fn find(b: &[u8], what: &[u8], from: usize) -> Option<usize> {
    b.get(from..)?.windows(what.len()).position(|w| w == what).map(|i| i + from)
}

// ── FLAC ─────────────────────────────────────────────────────────────────────

const INFO: u8 = 0;
const PADDING: u8 = 1;
const COMMENTS: u8 = 4;
const PICTURE: u8 = 6;
/// Room for later changes.
const ROOM: usize = 4096;

/// The blocks put right, with room (padding) at their end.
pub(super) fn flac(disk: &mut Disk, look: u64) -> Option<Vec<Part>> {
    let data = disk.bytes(0, look);
    let start = find(&data, b"fLaC", 0)?;
    let info = start + 8;
    // The first block is always there, and always as long.
    let sound = (info + 34..data.len()).find(|i| frame(&data[*i..]))?;
    let blocks = |at: usize| {
        let h = data.get(at..at + 4).filter(|_| at + 4 <= sound)?;
        let end = at + 4 + (be32(&[0, h[1], h[2], h[3]]));
        (h[0] & 0x7f <= 6 && end <= sound).then_some(end)
    };
    let mut out = [b"fLaC".as_slice(), &[INFO, 0, 0, 34], data.get(info..info + 34)?].concat();
    let mut at = info + 34;
    while at < sound {
        let whole = resume(at, sound, blocks) == Some(at);
        let end = match whole {
            true => blocks(at)?,
            false => resume(at + 1, sound, blocks).unwrap_or(sound),
        };
        // A damaged one may say that it is another kind, or the last.
        let kind = data[at] & 0x7f;
        let body = data.get(at + 4..end).unwrap_or_default();
        match kind {
            PADDING if whole => {}
            COMMENTS => put(&mut out, COMMENTS, &comments(body)),
            PICTURE => {
                if let Some(p) = picture(body) {
                    put(&mut out, PICTURE, &p);
                }
            }
            INFO => {}
            k if whole => put(&mut out, k, body),
            _ => {}
        }
        at = end;
    }
    room(&mut out);
    // An ID3 tag in front can hold what the comments don't.
    let id3 = super::id3::one(&data[..start]);
    let sound = sound as u64;
    Some(vec![Part::New([id3, out].concat()), Part::Old(sound, disk.len - sound)])
}

fn put(out: &mut Vec<u8>, kind: u8, body: &[u8]) {
    if body.len() < 1 << 24 {
        out.push(kind);
        out.extend(&(body.len() as u32).to_be_bytes()[1..]);
        out.extend(body);
    }
}

fn room(out: &mut Vec<u8>) {
    put(out, PADDING | 0x80, &[0; ROOM]);
}

/// Whether `new` has all of the sound `old` has.
pub(super) fn same_sound(old: &[u8], new: &[u8]) -> bool {
    let run = || {
        let mut at = find(old, b"fLaC", 0)? + 4;
        loop {
            let h = old.get(at..at + 4)?;
            at += 4 + be32(&[0, h[1], h[2], h[3]]);
            if h[0] & 0x80 != 0 {
                break;
            }
        }
        // (Else the blocks are damaged: `flac` looked for the sound.)
        frame(old.get(at..)?).then(|| new.ends_with(&old[at..]))
    };
    run().unwrap_or(true)
}

/// `old` with room after its blocks: without, lofty 0.21 panics, or marks a
/// wrong byte as the last block's, which damages the file.
pub(super) fn with_room(old: &[u8], kind: FileType) -> Vec<u8> {
    let run = || {
        let start = find(old, b"fLaC", 0).filter(|_| kind == FileType::Flac)?;
        let mut at = start + 4;
        loop {
            let h = old.get(at..at + 4)?;
            let end = at + 4 + be32(&[0, h[1], h[2], h[3]]);
            if h[0] & 0x80 == 0 {
                at = end;
                continue;
            }
            if h[0] & 0x7f == PADDING || end > old.len() {
                return None;
            }
            let mut out = old[..end].to_vec();
            out[at] &= 0x7f;
            room(&mut out);
            out.extend(&old[end..]);
            return Some(out);
        }
    };
    run().unwrap_or_else(|| old.to_vec())
}

/// A picture block that can be read: as it is, or made anew around the picture.
fn picture(b: &[u8]) -> Option<Vec<u8>> {
    let fine = || {
        let text = |at: usize| b.get(at + 4..at + 4 + be32(b.get(at..at + 4)?));
        let kind = be32(b.get(..4)?);
        let mime = text(4)?;
        let about = text(8 + mime.len())?;
        let at = 12 + mime.len() + about.len() + 16;
        let data = text(at)?;
        let good = kind <= 20 && mime.is_ascii() && std::str::from_utf8(about).is_ok() && at + 4 + data.len() == b.len() && !data.is_empty();
        good.then(|| b.to_vec())
    };
    fine().or_else(|| {
        let (at, mime) = super::id3::picture(b)?;
        let n = |n: usize| (n as u32).to_be_bytes();
        let data = &b[at..];
        Some([&n(3)[..], &n(mime.len()), mime.as_bytes(), &n(0), &[0; 16], &n(data.len()), data].concat())
    })
}

/// Whether one of FLAC's sound frames starts here: its header has a checksum.
fn frame(b: &[u8]) -> bool {
    let Some(h) = b.get(..16).filter(|h| h[0] == 0xff && h[1] & 0xfe == 0xf8) else { return false };
    if h[2] >> 4 == 0 || h[2] & 15 == 15 || h[3] >> 4 > 10 || h[3] & 1 != 0 {
        return false;
    }
    // The frame's number, written like a UTF-8 character.
    let number = match h[4].leading_ones() as usize {
        0 => 1,
        n @ 2..=7 => n,
        _ => return false,
    };
    let size = match h[2] >> 4 {
        6 => 1,
        7 => 2,
        _ => 0,
    };
    let rate = match h[2] & 15 {
        12 => 1,
        13 | 14 => 2,
        _ => 0,
    };
    let end = 4 + number + size + rate;
    let sum = h[..end].iter().fold(0u8, |c, b| (0..8).fold(c ^ b, |c, _| if c & 0x80 != 0 { c << 1 ^ 7 } else { c << 1 }));
    h.get(end) == Some(&sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{read, write, Field, Value};

    /// Whatever the size of the tags, multiples of 255 too.
    #[test]
    fn titles_of_every_length_can_be_saved_in_opus() {
        let page = |flags: u8, place: u64, number: u32, content: &[u8]| {
            let sizes: Vec<u8> = std::iter::repeat_n(255, content.len() / 255).chain([(content.len() % 255) as u8]).collect();
            let mut p = Pages { out: Vec::new(), serial: *b"halo", number };
            p.put(flags, place, &sizes, content);
            p.out
        };
        let sound = [&[0xfc][..], &[7; 300]].concat();
        let file = [
            page(2, 0, 0, b"OpusHead\x01\x02\x38\x01\x80\xbb\0\0\0\0\0"),
            page(0, 0, 1, b"OpusTags\x04\0\0\0Halo\0\0\0\0"),
            page(4, 96_000, 2, &sound),
        ]
        .concat();
        let path = std::env::temp_dir().join(format!("halo-tags-lengths-{}.opus", std::process::id()));
        let p = path.to_str().unwrap();
        for n in 1..=600 {
            std::fs::write(p, &file).unwrap();
            let title = "x".repeat(n);
            write(p, &[(Field::Title, Value::Text(Some(title.clone())))]).unwrap_or_else(|e| panic!("{n}: {e}"));
            assert_eq!(read(p).unwrap().title, Some(title));
            let new = std::fs::read(p).unwrap();
            assert!(new.ends_with(&sound), "{n}: the sound changed");
            // Every page is whole, numbered, and has the right checksum.
            let (mut at, mut number) = (0, 0u32);
            while at < new.len() {
                let p = super::page(&new, at).unwrap();
                assert!(p.whole && new[at + 18..at + 22] == number.to_le_bytes(), "{n}");
                (at, number) = (p.end, number + 1);
            }
        }
        std::fs::remove_file(path).unwrap();
    }
}
