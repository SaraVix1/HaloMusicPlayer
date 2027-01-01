//! WAV and AIFF: a row of chunks, some of them tags.

use super::{resume, Disk, Part};

/// The chunks there can be; after a damaged one it goes on at the next of these.
const KNOWN: [&[u8; 4]; 16] = [
    b"fmt ", b"data", b"LIST", b"id3 ", b"ID3 ", b"fact", b"bext", b"COMM", b"SSND", b"NAME", b"AUTH", b"ANNO", b"COMT", b"FVER", b"(c) ", b"MARK",
];
/// A chunk larger than this isn't a tag.
const TAG: u64 = 64 * 1024 * 1024;

pub(super) fn file(disk: &mut Disk, wav: bool) -> Option<Vec<Part>> {
    let head = disk.bytes(0, 12);
    let right = if wav { head.starts_with(b"RIFF") && head.ends_with(b"WAVE") } else { head.starts_with(b"FORM") && head.ends_with(b"AIFF") || head.ends_with(b"AIFC") };
    if !right || head.len() < 12 {
        return None;
    }
    let number = |b: &[u8]| {
        let b: [u8; 4] = b.try_into().unwrap_or_default();
        u64::from(if wav { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let bytes = |n: u64| if wav { (n as u32).to_le_bytes() } else { (n as u32).to_be_bytes() };
    let mut parts = Vec::new();
    let mut at = 12;
    while at + 8 <= disk.len {
        let h = disk.bytes(at, 8);
        let id: [u8; 4] = h[..4].try_into().ok()?;
        let size = number(&h[4..]);
        let end = at + 8 + size;
        let sound = matches!(&id, b"data" | b"SSND");
        let follows = |disk: &mut Disk, end: u64| {
            let e = end + end % 2;
            e >= disk.len || KNOWN.iter().any(|k| disk.bytes(e, 4) == **k) || end % 2 == 1 && KNOWN.iter().any(|k| disk.bytes(end, 4) == **k)
        };
        // (A sound cut short, or one that says 0 as it was still written, stays.)
        let known = KNOWN.contains(&&id);
        let id3 = (!known || matches!(&id, b"id3 " | b"ID3 ")).then(|| super::id3::header(&disk.bytes(at + 8, 10))).flatten().map_or(0, |e| e as u64);
        let end = match (known || id3 > 0) && end <= disk.len && (sound || follows(disk, end) || id3 > 0 && at + 8 + id3 <= end) {
            true => end,
            false if sound => disk.len,
            false => {
                // (A tag's frames can have the names of chunks: not in there.)
                let from = at + 4 + id3;
                let rest = disk.bytes(from, TAG);
                let mut names = rest.windows(8).enumerate().filter(|(_, w)| KNOWN.iter().any(|k| w.starts_with(*k)));
                let next = names.find(|(i, w)| {
                    let end = from + *i as u64 + 8 + number(&w[4..]);
                    w.starts_with(b"data") || w.starts_with(b"SSND") || end <= disk.len && follows(disk, end)
                });
                next.map_or(disk.len, |(i, _)| from + i as u64)
            }
        };
        let from = at + 8;
        let long = end.saturating_sub(from);
        let mut add = |id: [u8; 4], body: Vec<u8>| {
            if !body.is_empty() {
                let odd = vec![0; body.len() % 2];
                parts.push(Part::New([&id[..], &bytes(body.len() as u64), &body, &odd].concat()));
            }
        };
        match &id {
            b"id3 " | b"ID3 " if long < TAG => add(id, super::id3::one(&disk.bytes(from, long))),
            b"LIST" if long < TAG => {
                let body = disk.bytes(from, long);
                add(id, if body.starts_with(b"INFO") { info(&body) } else { body });
            }
            b"NAME" | b"AUTH" | b"ANNO" | b"(c) " if long < TAG => {
                let text = disk.bytes(from, long);
                add(id, String::from_utf8_lossy(&text).replace(['\u{fffd}', '\0'], "").into_bytes());
            }
            // (AIFF's comments: numbers and sizes, easily wrong.)
            b"COMT" => {}
            // It can be a tag that lost its name.
            _ if !KNOWN.contains(&&id) && long < TAG => {
                add(if wav { *b"id3 " } else { *b"ID3 " }, super::id3::one(&disk.bytes(from, long)));
            }
            _ if KNOWN.contains(&&id) => {
                parts.push(Part::New([&id[..], &bytes(long)].concat()));
                parts.push(Part::Old(from, long));
                parts.push(Part::New(vec![0; (long % 2) as usize]));
            }
            _ => {}
        }
        at = if disk.bytes(end, 1) == [0] { end + end % 2 } else { end };
    }
    let size: u64 = 4 + parts.iter().map(Part::len).sum::<u64>();
    parts.insert(0, Part::New([&head[..4], &bytes(size), &head[8..]].concat()));
    Some(parts)
}

/// Whether the chunks follow each other to the end.
pub(super) fn whole(b: &[u8], wav: bool) -> bool {
    let next = |at: usize| {
        let n: [u8; 4] = b.get(at + 4..at + 8)?.try_into().ok()?;
        let n = if wav { u32::from_le_bytes(n) } else { u32::from_be_bytes(n) } as usize;
        (KNOWN.iter().any(|k| b[at..].starts_with(*k)) && at + 8 + n <= b.len()).then_some((at + 8 + n + n % 2).min(b.len()))
    };
    let mut at = 12;
    while at < b.len() {
        match next(at) {
            Some(n) => at = n,
            None => return false,
        }
    }
    b.len() > 12
}

/// WAV's simple tag: "INFO", then texts, each with a name and its size.
fn info(b: &[u8]) -> Vec<u8> {
    let size = |at: usize| Some(u32::from_le_bytes(b.get(at + 4..at + 8)?.try_into().ok()?) as usize);
    let named = |at: usize| b.get(at..at + 4).is_some_and(|n| n.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
    let next = |at: usize| {
        let end = at + 8 + size(at).filter(|_| named(at))?;
        (end <= b.len()).then_some((end + end % 2).min(b.len()))
    };
    let mut out = b"INFO".to_vec();
    let mut at = 4;
    while let Some(start) = resume(at, b.len(), next) {
        let Some((n, end)) = size(start).zip(next(start)) else { break };
        let text = String::from_utf8_lossy(&b[start + 8..start + 8 + n]).replace(['\u{fffd}', '\0'], "");
        if !text.is_empty() {
            out.extend(&b[start..start + 4]);
            out.extend((text.len() as u32 + 1).to_le_bytes());
            out.extend(text.as_bytes());
            out.extend(vec![0; 1 + (text.len() + 1) % 2]);
        }
        at = end;
    }
    if out.len() == 4 { Vec::new() } else { out }
}
