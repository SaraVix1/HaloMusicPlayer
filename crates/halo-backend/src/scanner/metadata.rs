use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::Picture;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey};
use std::path::Path;
use std::sync::Mutex;

#[derive(Default)]
pub struct TrackMetadata {
    pub title: Option<String>,
    pub album_name: Option<String>,
    pub track_number: Option<i64>,
    pub disc_number: Option<i64>,
    pub duration_ms: Option<i64>,
    pub year: Option<i64>,
    pub bitrate: Option<i64>,
    pub sample_rate: Option<i64>,
    pub file_format: Option<String>,
    pub artists: Vec<String>,
    pub album_artists: Vec<String>,
    pub composers: Vec<String>,
    pub genres: Vec<String>,
    pub album_art: Option<Picture>,
    /// Size of the biggest picture in the tag (0 = none): marks oversized
    /// covers for the cover optimiser (`tracks.cover_bytes`).
    pub cover_bytes: Option<i64>,
    pub lyrics: Option<String>,
    /// Audiobook fields (`halo_tags::book`); narrators joined with "; ".
    pub narrator: Option<String>,
    pub series: Option<String>,
    pub series_part: Option<String>,
    pub description: Option<String>,
}

pub fn extract(path: &Path) -> Result<TrackMetadata, String> {
    let tagged_file = match Probe::open(path).map_err(|e| e.to_string())?.read() {
        Ok(f) => f,
        // A broken tag (e.g. an invalid date frame) fails the whole file: keep
        // the audio with the file name as its title rather than skip it.
        Err(e) => return extract_without_tags(path).map_err(|_| e.to_string()),
    };

    let properties = tagged_file.properties();
    let file_type = tagged_file.file_type();

    let mut meta = TrackMetadata {
        duration_ms: Some(properties.duration().as_millis() as i64),
        bitrate: properties.audio_bitrate().map(|b| b as i64),
        sample_rate: properties.sample_rate().map(|r| r as i64),
        file_format: Some(format!("{:?}", file_type)),
        ..Default::default()
    };

    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag());

    // No tag at all: no pictures either.
    meta.cover_bytes = Some(0);
    if let Some(tag) = tag {
        meta.title = tag.title().map(|s| s.to_string());
        meta.album_name = tag.album().map(|s| s.to_string());
        meta.track_number = tag.track().map(|n| n as i64);
        meta.disc_number = tag.disk().map(|n| n as i64);
        meta.year = tag.year().map(|y| y as i64);

        let collect_strings = |key: &ItemKey| -> Vec<String> {
            tag.get_strings(key).map(|s| s.to_string()).collect()
        };

        let mut artists = collect_strings(&ItemKey::TrackArtist);
        if artists.is_empty() {
            if let Some(a) = tag.artist() {
                artists.push(a.to_string());
            }
        }
        meta.artists = artists;

        meta.album_artists = collect_strings(&ItemKey::AlbumArtist);
        meta.composers = collect_strings(&ItemKey::Composer);

        let mut genres = collect_strings(&ItemKey::Genre);
        if genres.is_empty() {
            if let Some(g) = tag.genre() {
                genres.push(g.to_string());
            }
        }
        meta.genres = genres;

        if let Some(picture) = tag.pictures().first() {
            meta.album_art = Some(picture.clone());
        }
        meta.cover_bytes = Some(tag.pictures().iter().map(|p| p.data().len() as i64).max().unwrap_or(0));

        meta.lyrics = tag.get_string(&ItemKey::Lyrics).map(|s| s.to_string());

        let book = halo_tags::book::read(tag, path);
        meta.narrator = Some(book.narrator.join("; ")).filter(|s| !s.is_empty());
        meta.series = book.series;
        meta.series_part = book.series_part;
        meta.description = book.description;
    }

    Ok(meta)
}

/// Bits per sample ("bit depth"): 16, 24… Only lossless files have one; MP3, AAC,
/// Vorbis and Opus store none. Read from the file, not kept in the library, so
/// that songs scanned long ago have it too. The last answer is remembered: the
/// player asks several times a second.
pub fn bit_depth(path: &str) -> Option<u8> {
    static LAST: Mutex<Option<(String, Option<u8>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, bits)) = last.as_ref().filter(|(p, _)| p == path) {
        return *bits;
    }
    let bits = properties_only(Path::new(path)).ok().and_then(|f| f.properties().bit_depth()).filter(|b| *b > 0);
    *last = Some((path.to_string(), bits));
    bits
}

fn properties_only(path: &Path) -> Result<lofty::file::TaggedFile, String> {
    Probe::open(path)
        .map_err(|e| e.to_string())?
        .options(lofty::config::ParseOptions::new().read_tags(false))
        .read()
        .map_err(|e| e.to_string())
}

/// The audio properties only, titled by the file name (tags unreadable).
fn extract_without_tags(path: &Path) -> Result<TrackMetadata, String> {
    let file = properties_only(path)?;
    let properties = file.properties();
    Ok(TrackMetadata {
        title: path.file_stem().map(|s| s.to_string_lossy().trim().to_string()),
        duration_ms: Some(properties.duration().as_millis() as i64),
        bitrate: properties.audio_bitrate().map(|b| b as i64),
        sample_rate: properties.sample_rate().map(|r| r as i64),
        file_format: Some(format!("{:?}", file.file_type())),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(path: &Path, bits: u16) {
        let frame = bits / 8;
        let data = vec![0u8; 441 * frame as usize];
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend(&(36 + data.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(&16u32.to_le_bytes());
        b.extend(&1u16.to_le_bytes()); // PCM
        b.extend(&1u16.to_le_bytes()); // mono
        b.extend(&44_100u32.to_le_bytes());
        b.extend(&(44_100 * frame as u32).to_le_bytes());
        b.extend(&frame.to_le_bytes());
        b.extend(&bits.to_le_bytes());
        b.extend(b"data");
        b.extend(&(data.len() as u32).to_le_bytes());
        b.extend(&data);
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn bit_depth_comes_from_the_file() {
        let dir = std::env::temp_dir().join(format!("halo-bit-depth-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for bits in [16, 24] {
            let file = dir.join(format!("{bits}.wav"));
            wav(&file, bits);
            assert_eq!(bit_depth(&file.to_string_lossy()), Some(bits as u8));
        }
        // An MP3 (one silent frame, 128 kbps, 44.1 kHz, repeated) has none.
        let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
        frame.resize(417, 0);
        let mp3 = dir.join("a.mp3");
        std::fs::write(&mp3, frame.repeat(4)).unwrap();
        assert!(properties_only(&mp3).is_ok());
        assert_eq!(bit_depth(&mp3.to_string_lossy()), None);
        assert_eq!(bit_depth(&dir.join("gone.flac").to_string_lossy()), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
