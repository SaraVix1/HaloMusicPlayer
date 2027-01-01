//! Files of every kind with their tags damaged in many ways (made with
//! ffmpeg; `cargo test -p halo-tags --test damaged -- --ignored --nocapture`):
//! each must read, and take a new title without its sound changing.

use std::path::{Path, PathBuf};
use std::process::Command;

use halo_tags::{read, write, Field, Value};

const KINDS: [&str; 9] = ["mp3", "flac", "m4a", "ogg", "opus", "wav", "aiff", "aac", "m4b"];
/// Random damages for each kind (`HALO_RANDOM`).
const RANDOM: usize = 90;

fn make(path: &Path) -> bool {
    let ext = path.extension().unwrap().to_str().unwrap();
    let cover = path.with_extension("png");
    let ok = Command::new("ffmpeg").args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=red:s=64x64:d=1", "-frames:v", "1"]).arg(&cover).status();
    if !ok.is_ok_and(|s| s.success()) {
        return false;
    }
    let mut c = Command::new("ffmpeg");
    c.args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=f=440:d=2"]);
    match ext {
        "m4a" => c.args(["-c:a", "aac", "-f", "mp4"]),
        // (With its index in front of the sound.)
        "m4b" => c.args(["-c:a", "aac", "-f", "mp4", "-movflags", "+faststart"]),
        "aac" => c.args(["-c:a", "aac", "-f", "adts", "-write_id3v2", "1"]),
        "wav" => c.args(["-write_id3v2", "1"]),
        "aiff" => c.args(["-write_id3v2", "1"]),
        _ => &mut c,
    };
    if !c.arg(path).status().is_ok_and(|s| s.success()) {
        return false;
    }
    let text = |s: &str| Value::Text(Some(s.into()));
    let mut fields = vec![
        (Field::Title, text("Old title")),
        (Field::Album, text("The album")),
        (Field::Artists, Value::List(vec!["Someone".into()])),
        (Field::Genres, Value::List(vec!["Film".into()])),
        (Field::Comment, text("A comment")),
        (Field::Year, Value::Number(Some(1988))),
        (Field::Track, Value::Number(Some(3))),
    ];
    if ext != "aac" {
        fields.push((Field::Cover, Value::Pictures(vec![(cover.to_string_lossy().into_owned(), 3)])));
    }
    write(path.to_str().unwrap(), &fields).is_ok()
}

/// The sound's own data, not decoded.
fn sound(path: &Path) -> Option<String> {
    let out = Command::new("ffmpeg").args(["-v", "quiet", "-i"]).arg(path).args(["-map", "0:a", "-c", "copy", "-f", "md5", "-"]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Where the tags are: from just before the first known text to the last.
fn tag_area(data: &[u8]) -> (usize, usize) {
    let find = |w: &[u8]| data.windows(w.len()).enumerate().filter(|(_, x)| *x == w).map(|(i, _)| i).collect::<Vec<_>>();
    let mut all: Vec<usize> = ["Old title", "The album", "Someone", "A comment", "1988", "IEND"].iter().flat_map(|t| find(t.as_bytes())).collect();
    all.sort();
    (all.first().unwrap().saturating_sub(60), (all.last().unwrap() + 24).min(data.len()))
}

fn damages(ext: &str, good: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut add = |n: &str, d: Vec<u8>| out.push((n.into(), d));
    let swap = |from: &[u8], to: &[u8]| {
        let mut d = good.to_vec();
        let at: Vec<usize> = d.windows(from.len()).enumerate().filter(|(_, w)| *w == from).map(|(i, _)| i).collect();
        at.iter().for_each(|i| d[*i..*i + to.len()].copy_from_slice(to));
        d
    };
    add("date of letters", swap(b"1988", b"abcd"));
    add("date cut by a space", swap(b"1988", b"19 8"));
    add("text that isn't UTF-8", swap(b"Old title", b"Old \xff\xfe\x80le"));
    add("album of zeros", swap(b"The album", &[0; 9]));
    add("picture without its start", swap(b"\x89PNG", b"\0\0\0\0"));
    add("junk at the end", [good, b"junk after the end"].concat());
    let id3 = b"ID3\x03\x00\x00\x00\x00\x00\x13TIT2\x00\x00\x00\x09\x00\x00\x00From ID3";
    if matches!(ext, "mp3" | "aac" | "flac" | "m4a" | "m4b") {
        add("another ID3 tag in front", [id3.as_slice(), good].concat());
        add("junk in front", [b"\0\0\0junk before the file".as_slice(), good].concat());
        add("many zeros in front", [vec![0; 3000], good.to_vec()].concat());
    }
    if matches!(ext, "m4a" | "m4b") {
        // Its places in the sound written with the junk there.
        let mut d = [b"junk".as_slice(), good].concat();
        let at = d.windows(4).position(|w| w == b"stco").unwrap() + 4;
        let count = u32::from_be_bytes(d[at + 4..at + 8].try_into().unwrap()) as usize;
        for p in d[at + 8..at + 8 + count * 4].chunks_mut(4) {
            let n = u32::from_be_bytes(p.try_into().unwrap()) + 4;
            p.copy_from_slice(&n.to_be_bytes());
        }
        add("junk in front, places right", d);
    }
    if ext == "mp3" {
        let size = |n: usize| [(n >> 21) as u8, (n >> 14 & 127) as u8, (n >> 7 & 127) as u8, (n & 127) as u8];
        let now = good[6..10].iter().fold(0, |n, b| n << 7 | *b as usize);
        for (n, s) in [("size too small", 30), ("size a bit short", now - 7), ("size too large", now + 700), ("size past the end", 0xfffffff)] {
            let mut d = good.to_vec();
            d[6..10].copy_from_slice(&size(s));
            add(n, d);
        }
        for v in [2, 5, 9] {
            let mut d = good.to_vec();
            d[3] = v;
            add(&format!("version {v}"), d);
        }
        for f in [0x80, 0x40, 0x10, 0xff] {
            let mut d = good.to_vec();
            d[5] = f;
            add(&format!("flags {f:x}"), d);
        }
        add("a broken APE tag at the end", [good, b"APETAGEX\xd0\x07\0\0\xff\xff\0\0\xff\0\0\0\0\0\0\x80\0\0\0\0\0\0\0\0"].concat());
    }
    let (from, to) = tag_area(good);
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |n: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng % n as u64) as usize
    };
    for i in 0..std::env::var("HALO_RANDOM").map_or(RANDOM, |n| n.parse().unwrap()) {
        let mut d = good.to_vec();
        for _ in 0..1 + next(3) {
            let at = from + next(to - from);
            let n = (1 + next(6)).min(to - at);
            (0..n).for_each(|k| d[at + k] = match i % 3 { 0 => 0, 1 => 0xff, _ => next(256) as u8 });
        }
        add(&format!("random {i}"), d);
    }
    out
}

/// How many of the seven fields and the cover are as they were.
fn kept(s: &str) -> usize {
    let Ok(t) = read(s) else { return 0 };
    let same = [
        t.title.as_deref() == Some("Old title"),
        t.album.as_deref() == Some("The album"),
        t.artists == ["Someone"],
        t.genres == ["Film"],
        t.comment.as_deref() == Some("A comment"),
        t.year == Some(1988),
        t.track == Some(3),
        halo_tags::read_cover(s).is_ok_and(|c| c.len() == 1),
    ];
    same.iter().filter(|s| **s).count()
}

/// Returns how much was kept, before and after the save (that changes the title).
fn check(p: &Path, heard: &str) -> Result<(usize, usize), String> {
    let s = p.to_str().unwrap();
    let before = sound(p);
    read(s).map_err(|e| format!("READ {e}"))?;
    let had = kept(s);
    let titled = usize::from(read(s).is_ok_and(|t| t.title.as_deref() == Some("Old title")));
    halo_tags::read_cover(s).map_err(|e| format!("COVER {e}"))?;
    let title = |t: &str| [(Field::Title, Value::Text(Some(t.into())))];
    let was = std::fs::read(p).unwrap();
    if let Err(e) = write(s, &title("New")) {
        let same = if std::fs::read(p).unwrap() == was { "" } else { ", FILE CHANGED" };
        return Err(format!("WRITE {e}{same}"));
    }
    match read(s).map(|t| t.title) {
        Ok(Some(t)) if t == "New" => {}
        other => return Err(format!("LOST {other:?}")),
    }
    let left = kept(s) + titled;
    write(s, &title("Newer")).map_err(|e| format!("WRITE AGAIN {e}"))?;
    let after = sound(p);
    if after.as_deref() != Some(heard) && after != before {
        return Err("SOUND changed".into());
    }
    if left < had {
        return Err(format!("FORGOT {had} -> {left}"));
    }
    Ok((had, left))
}

#[test]
#[ignore]
fn damaged_tags_never_stop_reading_or_saving() {
    let dir = std::env::temp_dir().join(format!("halo-tags-damaged-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::panic::set_hook(Box::new(|_| {}));
    let kinds: Vec<String> = std::env::var("HALO_KINDS").map_or(KINDS.map(String::from).to_vec(), |k| k.split(',').map(String::from).collect());
    let failed: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = kinds.iter().map(|ext| (ext, s.spawn(|| one_kind(&dir, ext)))).collect();
        runs.into_iter().flat_map(|(ext, r)| r.join().unwrap_or_else(|_| vec![format!("{ext}: the test itself failed")])).collect()
    });
    let _ = std::panic::take_hook();
    println!("{}", failed.join("\n"));
    let _ = std::fs::remove_dir_all(dir);
    assert!(failed.is_empty(), "{} failed", failed.len());
}

fn one_kind(dir: &Path, ext: &str) -> Vec<String> {
    let good = dir.join(format!("good-{ext}.{ext}"));
    if !make(&good) {
        return vec![format!("{ext}: couldn't be made")];
    }
    let heard = sound(&good).unwrap();
    let all = damages(ext, &std::fs::read(&good).unwrap());
    let n = all.len();
    let mut failed = Vec::new();
    let full = kept(good.to_str().unwrap());
    let mut few = Vec::new();
    let mut sum = 0;
    for (i, (what, data)) in all.into_iter().enumerate() {
        let p: PathBuf = dir.join(format!("{ext}-{i}.{ext}"));
        std::fs::write(&p, &data).unwrap();
        let done = check(&p, &heard);
        if let Ok((had, _)) = done {
            sum += had;
            if had + 3 < full {
                few.push(format!("{what} {had}"));
                if let Ok(keep) = std::env::var("HALO_KEEP") {
                    let _ = std::fs::write(Path::new(&keep).join(format!("few-{had}-{}.{ext}", what.replace(' ', "-"))), &data);
                }
            }
        }
        if let Err(e) = done {
            if let Ok(keep) = std::env::var("HALO_KEEP") {
                let _ = std::fs::write(Path::new(&keep).join(format!("{}.{ext}", what.replace(' ', "-"))), &data);
            }
            failed.push(format!("{ext:5} {what:28} {e}"));
        }
        let _ = std::fs::remove_file(p);
    }
    println!("{ext}: {} of {n} fine, {:.1} of {full} fields kept; few: {}", n - failed.len(), sum as f64 / n as f64, few.join(", "));
    failed
}
