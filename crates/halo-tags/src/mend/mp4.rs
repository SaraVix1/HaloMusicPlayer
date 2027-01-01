//! M4A / M4B. Places in the file are written down in it, so nothing may move:
//! what can't be read is turned into free room where it is.

use super::{be32, resume, Disk, Part, LOOK};

pub(super) fn file(disk: &mut Disk) -> Option<Vec<Part>> {
    // It starts with a small "ftyp" box; anything before that is junk.
    let head = disk.bytes(0, 1 << 20);
    let first = head.windows(8).position(|w| &w[4..] == b"ftyp" && (8..1024).contains(&be32(w))).unwrap_or(0) as u64;
    let (mut at, mut index, mut end) = (first, None, disk.len);
    let mut sounds = Vec::new();
    while at < disk.len {
        let h = disk.bytes(at, 16);
        let named = h.len() >= 8 && h[4..8].iter().all(|c| c.is_ascii_alphanumeric() || *c == b' ');
        let size = match h.get(..4).map(be32) {
            Some(0) if named => disk.len - at,
            Some(1) if named && h.len() == 16 => (be32(&h[8..]) as u64) << 32 | be32(&h[12..]) as u64,
            Some(n) if named && n >= 8 => n as u64,
            _ => 0,
        };
        // After the index, what isn't a box is junk. (A sound cut short stays.)
        if size == 0 || at + size > disk.len && &h[4..8] != b"mdat" {
            index.as_ref()?;
            end = at;
            break;
        }
        if &h[4..8] == b"moov" && size < LOOK * 4 {
            index = Some((at, disk.bytes(at, size)));
        }
        if &h[4..8] == b"mdat" {
            sounds.push(at..at.saturating_add(size));
        }
        at = at.saturating_add(size);
    }
    let (at, mut moov) = index?;
    let n = moov.len();
    rebuild(&mut moov);
    clean(&mut moov, 8, n);
    if first > 0 {
        shift(&mut moov, first, &sounds)?;
    }
    let after = at + n as u64;
    Some(vec![Part::Old(first, at - first), Part::New(moov), Part::Old(after, end - after)])
}

/// `junk` bytes in front of the file go. If its places in the sound were
/// written with them there, they get smaller; `None`: they fit neither way.
fn shift(moov: &mut [u8], junk: u64, sounds: &[std::ops::Range<u64>]) -> Option<()> {
    let inside = |n: u64| sounds.iter().any(|s| s.contains(&n));
    let number = |b: &[u8]| b.iter().fold(0u64, |n, b| n << 8 | u64::from(*b));
    for at in 4..moov.len() {
        let size = match moov.get(at..at + 4) {
            Some(b"stco") => 4,
            Some(b"co64") => 8,
            _ => continue,
        };
        let (from, end) = (at + 12, at - 4 + be32(&moov[at - 4..]));
        let places = moov.get(from..end).filter(|p| !p.is_empty() && p.len() % size == 0)?;
        // The first place is most often right where the sound starts.
        let first = places.chunks(size).map(number).min()?;
        let starts = |n: u64| sounds.iter().any(|s| [8, 16].contains(&n.saturating_sub(s.start)));
        let fits = |junk: u64| places.chunks(size).all(|p| inside(number(p) + junk));
        match (fits(junk), fits(0)) {
            (true, false) => continue,
            (true, true) if starts(first + junk) || !starts(first) => continue,
            (_, true) => {}
            (false, false) => return None,
        }
        for p in moov[from..end].chunks_mut(size) {
            let n = number(p) - junk;
            p.copy_from_slice(&n.to_be_bytes()[8 - size..]);
        }
    }
    Some(())
}

/// The box at `at`: its end, if it is one.
fn step(b: &[u8], at: usize, end: usize) -> Option<usize> {
    let n = be32(b.get(at..at + 8).filter(|_| at + 8 <= end)?);
    (n >= 8 && at + n <= end).then_some(at + n)
}

/// When the way to the tags is damaged, but not they: the boxes around them
/// are written anew, in the same place.
fn rebuild(b: &mut [u8]) {
    const AROUND: usize = 8 + 12 + 33 + 8;
    let tag = |b: &[u8], at: usize| {
        let next = step(b, at, b.len())?;
        item(&mut b[at..next].to_vec(), 0, next - at).then_some(next)
    };
    // Two tags in a row: where they start.
    let Some(first) = (8..b.len()).find(|at| tag(b, *at).is_some_and(|n| tag(b, n).is_some())) else { return };
    if first < 8 + AROUND || whole_way(b) {
        return;
    }
    // The boxes before them, as far as they go.
    let mut at = 8;
    while let Some(next) = step(b, at, b.len()).filter(|n| *n <= first - AROUND) {
        at = next;
    }
    let (end, gap) = (b.len(), first - AROUND - at);
    if gap > 0 && gap < 8 || gap > 4096 {
        return;
    }
    free(b, at, at + gap);
    let mut around = Vec::new();
    for (name, from) in [(b"udta", first - AROUND), (b"meta", first - AROUND + 8)] {
        around.extend(((end - from) as u32).to_be_bytes());
        around.extend(name);
    }
    around.extend([0, 0, 0, 0, 0, 0, 0, 33]);
    around.extend(b"hdlr\0\0\0\0\0\0\0\0mdirappl\0\0\0\0\0\0\0\0\0");
    around.extend(((end - first + 8) as u32).to_be_bytes());
    around.extend(b"ilst");
    b[first - AROUND..first].copy_from_slice(&around);
}

/// Whether moov / udta / meta / ilst are all there.
fn whole_way(b: &[u8]) -> bool {
    let inside = |from: usize, end: usize, name: &[u8]| {
        let mut at = from;
        while let Some(next) = step(b, at, end) {
            if &b[at + 4..at + 8] == name {
                return Some((at, next));
            }
            at = next;
        }
        None
    };
    let meta = inside(8, b.len(), b"udta").and_then(|(at, end)| inside(at + 8, end, b"meta"));
    meta.is_some_and(|(at, end)| inside(at + 12, end, b"ilst").or_else(|| inside(at + 8, end, b"ilst")).is_some())
}

/// The tags are in moov / udta / meta / ilst; each level is checked.
fn clean(b: &mut [u8], from: usize, end: usize) {
    each(b, from, end, |b, at, end| match &b[at + 4..at + 8] {
        b"udta" => {
            each(b, at + 8, end, |b, at, end| {
                if &b[at + 4..at + 8] != b"meta" {
                    return true;
                }
                // (Apple's has no version before its boxes.)
                let inside = if b.get(at + 12..at + 16) == Some(b"hdlr") { at + 8 } else { at + 12 };
                if inside > end {
                    return false;
                }
                each(b, inside, end, |b, at, end| {
                    if &b[at + 4..at + 8] == b"ilst" {
                        items(b, at + 8, end);
                    }
                    true
                });
                true
            });
            true
        }
        _ => true,
    });
}

/// Go over the boxes from `at` to `end`; what isn't one, or `good` refuses,
/// becomes free room.
fn each(b: &mut [u8], mut at: usize, end: usize, good: impl Fn(&mut [u8], usize, usize) -> bool) {
    while at < end {
        let next = match step(b, at, end).filter(|_| resume(at, end, |i| step(b, i, end)) == Some(at)) {
            Some(next) if good(b, at, next) => next,
            Some(next) => {
                free(b, at, next);
                next
            }
            None => {
                let next = (at + 8..end).find(|i| resume(*i, end, |i| step(b, i, end)) == Some(*i)).unwrap_or(end);
                free(b, at, next);
                next
            }
        };
        at = next;
    }
}

/// The tags from `from` to `end`: those that can be read, in a row, and the
/// room behind them (lofty 0.21 doesn't read on after room).
fn items(b: &mut [u8], from: usize, end: usize) {
    let (mut tags, mut at) = (Vec::new(), from);
    while at + 8 <= end {
        let next = step(b, at, end).filter(|n| item(&mut b[at..*n], 0, n - at));
        match next {
            Some(next) => {
                if &b[at + 4..at + 8] != b"free" {
                    tags.extend_from_slice(&b[at..next]);
                }
                at = next;
            }
            None => at += 1,
        }
    }
    let to = from + tags.len();
    // (Too little room for a box of its own: the last tag goes.)
    if to != end && to + 8 > end {
        return free(b, from, end);
    }
    b[from..to].copy_from_slice(&tags);
    free(b, to, end);
}

fn free(b: &mut [u8], at: usize, end: usize) {
    if end - at >= 8 {
        b[at..at + 4].copy_from_slice(&((end - at) as u32).to_be_bytes());
        b[at + 4..at + 8].copy_from_slice(b"free");
        b[at + 8..end].fill(0);
    }
}

/// One tag: boxes inside that fill it, and a value that is what it says.
fn item(b: &mut [u8], at: usize, end: usize) -> bool {
    if &b[at + 4..at + 8] == b"free" {
        return true;
    }
    if !b[at + 4..at + 8].iter().all(|c| c.is_ascii_alphanumeric() || *c == 0xa9 || *c == b'-' || *c == b' ') {
        return false;
    }
    let mut i = at + 8;
    let mut values = 0;
    while i < end {
        let Some(next) = step(b, i, end) else { return false };
        match &b[i + 4..i + 8] {
            b"data" => {
                if next < i + 16 {
                    return false;
                }
                let kind = be32(&b[i + 8..]);
                let value = &b[i + 16..next];
                if kind == 1 && std::str::from_utf8(value).is_err() {
                    b[i + 16..next].iter_mut().filter(|c| !c.is_ascii()).for_each(|c| *c = b'?');
                } else if kind > 0xff {
                    return false;
                }
                values += 1;
            }
            b"mean" | b"name" if next >= i + 12 && std::str::from_utf8(&b[i + 12..next]).is_ok() => {}
            _ => return false,
        }
        i = next;
    }
    values > 0
}
