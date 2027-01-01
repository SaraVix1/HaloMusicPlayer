//! MP3s with the remains of an older tag between their tag and the sound.
//!
//! Before it writes, lofty looks at the file for what it is, and gives up when
//! the sound doesn't begin within 1024 bytes of the tag (`UnknownFormat`).
//! It reads such files (by their name), so Halo shows them but couldn't save.

use std::io::Cursor;

use lofty::config::WriteOptions;
use lofty::error::{ErrorKind, LoftyError};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};

/// Save `tagged` into `path`; leftovers that are in the way are dropped.
pub(crate) fn save(tagged: &TaggedFile, path: &str) -> Result<(), LoftyError> {
    let failed = match tagged.save_to_path(path, WriteOptions::default()) {
        Err(e) if matches!(e.kind(), ErrorKind::UnknownFormat) && tagged.file_type() == FileType::Mpeg => e,
        done => return done,
    };
    let mut bytes = std::fs::read(path)?;
    let tag = tags_end(&bytes);
    let Some(sound) = sound_start(&bytes, tag) else { return Err(failed) };
    bytes.drain(tag..sound);
    // In memory first: the file stays as it was unless this works.
    let mut file = Cursor::new(bytes);
    tagged.save_to(&mut file, WriteOptions::default())?;
    std::fs::write(path, file.into_inner())?;
    Ok(())
}

/// Where the ID3v2 tags at the start end (0: none). lofty reads them all as one.
fn tags_end(b: &[u8]) -> usize {
    let mut at = 0;
    while let Some(h) = b.get(at..at + 10).filter(|h| h.starts_with(b"ID3")) {
        let size = h[6..10].iter().fold(0, |n, x| n << 7 | usize::from(x & 0x7f));
        let footer = if h[5] & 0x10 != 0 { 10 } else { 0 };
        at = (at + 10 + size + footer).min(b.len());
    }
    at
}

/// The first of several MPEG frames in a row: one alone can be chance.
fn sound_start(b: &[u8], from: usize) -> Option<usize> {
    (from..b.len()).find(|&start| {
        let mut at = start;
        (0..4).all(|_| match frame_len(&b[at..]) {
            Some(len) if at + len < b.len() => {
                at += len;
                true
            }
            _ => false,
        })
    })
}

/// How long the MPEG frame at the start of `b` is, by its header.
fn frame_len(b: &[u8]) -> Option<usize> {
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

#[cfg(test)]
mod tests {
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

    #[test]
    fn saves_into_an_mp3_with_leftovers_of_an_older_tag() {
        let dir = std::env::temp_dir().join(format!("halo-tags-leftovers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.mp3");
        let p = file.to_str().unwrap();
        std::fs::write(p, sound()).unwrap();
        write(p, &title("Old")).unwrap();
        write(p, &[(Field::Album, Value::Text(Some("Kept".into())))]).unwrap();

        let clean = std::fs::read(p).unwrap();
        let (tag, _) = clean.split_at(clean.len() - sound().len());
        let junk = b"TIT2\0\0\0\x05\0\0\0Rest".repeat(200);
        std::fs::write(p, [tag, &junk, &sound()].concat()).unwrap();
        assert!(read(p).is_ok());

        write(p, &title("New")).unwrap();
        let t = read(p).unwrap();
        assert_eq!(t.get(Field::Title), Value::Text(Some("New".into())));
        assert_eq!(t.get(Field::Album), Value::Text(Some("Kept".into())));
        let after = std::fs::read(p).unwrap();
        assert!(after.ends_with(&sound()), "every frame is still there");
        assert!(!after.windows(4).any(|w| w == b"Rest"));

        // No sound to be found: an error, and the file as it was.
        let broken = [tag, &junk].concat();
        std::fs::write(p, &broken).unwrap();
        assert!(write(p, &title("New")).is_err());
        assert_eq!(std::fs::read(p).unwrap(), broken);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
