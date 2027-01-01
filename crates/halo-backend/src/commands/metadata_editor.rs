//! Cover-art helpers for the tag editor: extract a song's embedded cover,
//! load one from a URL, search MusicBrainz / Cover Art Archive, and crop +
//! resize + compress (`process_art`). Writing tags lives in `halo_tags` (via `tag_editor`).

use super::musicbrainz::{mb_rate_limit, name_key, user_agent};
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use rusqlite::Connection;
use serde::Serialize;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use crate::backend::Backend;

// ── Shared types ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct CoverSuggestion {
    pub thumbnail_url: String,
    pub full_url: String,
    pub title: String,
    pub artist: Option<String>,
    pub date: Option<String>,
}

// ── Commands ──────────────────────────────────────────────────────────────────

pub fn extract_track_art(
    track_id: i64,
    app: Backend,
    db: &Mutex<Connection>,
) -> Result<String, String> {
    let file_path: String = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT file_path FROM tracks WHERE id = ?1",
            [track_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?
    };

    let path = Path::new(&file_path);
    let tagged_file = Probe::open(path)
        .map_err(|e| format!("Cannot open file: {e}"))?
        .read()
        .map_err(|e| format!("Cannot read tags: {e}"))?;

    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag())
        .ok_or_else(|| "No tag found in file".to_string())?;

    let picture = tag
        .pictures()
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| tag.pictures().first())
        .ok_or_else(|| "No embedded art found".to_string())?;

    let cache_dir = app.path().art_dir();
    std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

    crate::scanner::art::cache_picture(picture, &cache_dir)
}

pub fn fetch_art_from_url(url: String, app: Backend) -> Result<String, String> {
    let response = ureq::get(&url)
        .set("User-Agent", "HaloMusicPlayer/0.1")
        .timeout(Duration::from_secs(10))
        .call()
        .map_err(|e| format!("Failed to fetch URL: {e}"))?;

    let content_type = response
        .header("content-type")
        .unwrap_or("image/jpeg")
        .to_string();
    let mime = if content_type.contains("png") {
        MimeType::Png
    } else if content_type.contains("gif") {
        MimeType::Gif
    } else if content_type.contains("bmp") {
        MimeType::Bmp
    } else {
        MimeType::Jpeg
    };

    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(20 * 1024 * 1024) // 20 MB safety cap
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;

    if bytes.is_empty() {
        return Err("Empty response from URL".to_string());
    }

    let picture = Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, bytes);

    let cache_dir = app.path().art_dir();
    std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

    crate::scanner::art::cache_picture(&picture, &cache_dir)
}

/// What is known of the two, with Lucene's own characters taken out.
fn cover_query(artist: &str, album: &str) -> String {
    let words = |field: &str, text: &str| {
        let text: String = text.chars().map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' }).collect();
        // (In small letters: "AND", "OR" and "NOT" are commands.)
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        (!text.is_empty()).then(|| format!("{field}:({text})"))
    };
    [words("artist", artist), words("release", album)].into_iter().flatten().collect::<Vec<_>>().join(" AND ")
}

/// Covers for an album, from two places at once: Apple's music catalogue (iTunes)
/// and MusicBrainz, which can be too busy to answer for hours (HAZARDS).
pub fn search_cover_art(artist: String, album: String) -> Result<Vec<CoverSuggestion>, String> {
    let (a, b) = (artist.clone(), album.clone());
    let apple = std::thread::spawn(move || apple_covers(&a, &b));
    let mut others = musicbrainz_covers(&artist, &album);
    let found = apple.join().unwrap_or_else(|_| Err("iTunes: no answer".into()));
    // (503: busy, or asked too soon. Worth waiting for only when nothing else was found.)
    for _ in 0..5 {
        let busy = matches!(others.as_ref().map_err(|e| &**e), Err(ureq::Error::Status(503, _)));
        if !busy || found.as_ref().is_ok_and(|f| !f.is_empty()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1500));
        others = musicbrainz_covers(&artist, &album);
    }
    both(found, others.map_err(|e| format!("MusicBrainz: {e}")))
}

/// What came, Apple's first: each of those has a picture. Only when nothing
/// did, a place that gave no answer counts.
fn both(apple: Result<Vec<CoverSuggestion>, String>, others: Result<Vec<CoverSuggestion>, String>) -> Result<Vec<CoverSuggestion>, String> {
    let mut all = Vec::new();
    let mut silent = false;
    for from in [apple, others] {
        match from {
            Ok(covers) => all.extend(covers),
            Err(e) => {
                eprintln!("cover search: {e}");
                silent = true;
            }
        }
    }
    if all.is_empty() && silent {
        return Err("The cover search got no answer. Check your connection, or try again in a moment.".into());
    }
    Ok(all)
}

fn musicbrainz_covers(artist: &str, album: &str) -> Result<Vec<CoverSuggestion>, Box<ureq::Error>> {
    mb_rate_limit();
    let body: serde_json::Value = ureq::get("https://musicbrainz.org/ws/2/release")
        .query("query", &cover_query(artist, &plain_album(album)))
        .query("limit", "8")
        .query("fmt", "json")
        .set("User-Agent", &user_agent())
        .timeout(Duration::from_secs(10))
        .call()
        .map_err(Box::new)?
        .into_json()
        .map_err(|e| Box::new(e.into()))?;
    let cover = |r: &serde_json::Value| {
        let mbid = r["id"].as_str()?;
        Some(CoverSuggestion {
            thumbnail_url: format!("https://coverartarchive.org/release/{mbid}/front-250"),
            full_url: format!("https://coverartarchive.org/release/{mbid}/front"),
            title: r["title"].as_str().unwrap_or("Unknown").to_string(),
            artist: r["artist-credit"][0]["name"].as_str().map(String::from),
            date: r["date"].as_str().filter(|d| !d.is_empty()).map(|d| d.chars().take(4).collect()),
        })
    };
    Ok(body["releases"].as_array().into_iter().flatten().filter_map(cover).take(8).collect())
}

/// The album's name without what is added to it: "Roja (Tamil) [Some Site]",
/// "Roja - SomeSite.com".
fn plain_album(album: &str) -> String {
    let mut depth = 0;
    let bare: String = album
        .chars()
        .filter(|c| match c {
            '(' | '[' => { depth += 1; false }
            ')' | ']' => { depth = (depth - 1).max(0); false }
            _ => depth == 0,
        })
        .collect();
    let site = |w: &&str| {
        let end = w.rsplit_once('.').map(|(_, end)| end.to_lowercase());
        end.is_some_and(|e| ["com", "in", "net", "org", "info", "co", "dev", "io", "me"].contains(&e.as_str()))
    };
    let name = bare.split_whitespace().filter(|w| !site(w)).collect::<Vec<_>>().join(" ");
    let name = name.trim_matches(|c: char| c.is_whitespace() || "-–|_".contains(c));
    if name.is_empty() { album.trim().to_string() } else { name.to_string() }
}

fn apple_covers(artist: &str, album: &str) -> Result<Vec<CoverSuggestion>, String> {
    let (artist, album) = (artist.trim(), plain_album(album));
    if artist.is_empty() {
        return Ok(best(apple_search(&album, true)?, &album));
    }
    let mut found = apple_search(format!("{artist} {album}").trim(), false)?;
    // The artist may be the song's singer, and the album known under its composer.
    if !found.iter().any(|c| fit(&c.title, &album) == Fit::Same) {
        found.extend(apple_search(&album, true)?);
    }
    Ok(best(found, &album))
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Same,
    Part,
    Other,
}

/// How a found title goes with the album's (plain) name.
fn fit(title: &str, album: &str) -> Fit {
    let plain = plain_album(title);
    let plain = plain.trim_end_matches(" - EP").trim_end_matches(" - Single");
    let name = name_key(album);
    if name.is_empty() || name_key(plain) == name {
        Fit::Same
    } else if name_key(title).contains(&name) {
        Fit::Part
    } else {
        Fit::Other
    }
}

/// The best eight, each once; the artist's other albums only when nothing fits.
fn best(mut covers: Vec<CoverSuggestion>, album: &str) -> Vec<CoverSuggestion> {
    let mut seen = std::collections::HashSet::new();
    covers.retain(|c| seen.insert(c.full_url.clone()));
    covers.sort_by_cached_key(|c| fit(&c.title, album));
    if covers.first().is_some_and(|c| fit(&c.title, album) != Fit::Other) {
        covers.retain(|c| fit(&c.title, album) != Fit::Other);
    }
    covers.truncate(8);
    covers
}

/// `albums`: looks for the words in the albums' names only.
fn apple_search(words: &str, albums: bool) -> Result<Vec<CoverSuggestion>, String> {
    let ask = ureq::get("https://itunes.apple.com/search")
        .query("term", words)
        .query("entity", "album")
        .query("limit", "12")
        .set("User-Agent", concat!("HaloMusicPlayer/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(10));
    let ask = if albums { ask.query("attribute", "albumTerm") } else { ask };
    let body = ask.call().map_err(|e| format!("iTunes: {e}"))?.into_string().map_err(|e| format!("iTunes: {e}"))?;
    parse_apple(&body)
}

fn parse_apple(json: &str) -> Result<Vec<CoverSuggestion>, String> {
    let body: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("iTunes: {e}"))?;
    let albums = body["results"].as_array().ok_or("iTunes: no results in the answer")?;
    let cover = |r: &serde_json::Value| {
        // The address names the size: any other one can be asked for.
        let (at, _) = r["artworkUrl100"].as_str()?.rsplit_once("/100x100")?;
        let text = |key: &str| r[key].as_str().map(String::from);
        Some(CoverSuggestion {
            thumbnail_url: format!("{at}/300x300bb.jpg"),
            full_url: format!("{at}/1200x1200bb.jpg"),
            title: text("collectionName")?,
            artist: text("artistName"),
            date: text("releaseDate").map(|d| d.chars().take(4).collect()),
        })
    };
    Ok(albums.iter().filter_map(cover).collect())
}

// ── Image processing ─────────────────────────────────────────────────────────

/// [`process_art`] with the part to keep as [left, top, width, height], each
/// from 0 to 1. `None`: the full picture.
pub fn cut_art(source_path: String, part: Option<[f32; 4]>, app: Backend) -> Result<String, String> {
    let [x, y, w, h] = match part {
        None => [0; 4],
        Some(part) => cut_pixels(part, image::image_dimensions(&source_path).map_err(|e| format!("Cannot open image: {e}"))?),
    };
    process_art(source_path, x, y, w, h, app)
}

fn cut_pixels([left, top, width, height]: [f32; 4], (w, h): (u32, u32)) -> [u32; 4] {
    let at = |from: f32, all: u32| ((from.clamp(0.0, 1.0) * all as f32).round() as u32).min(all.saturating_sub(1));
    let (x, y) = (at(left, w), at(top, h));
    let long = |part: f32, all: u32, from: u32| ((part.clamp(0.0, 1.0) * all as f32).round() as u32).clamp(1, (all - from).max(1));
    [x, y, long(width, w, x), long(height, h, y)]
}

/// Crop, resize to fit within 750×750 (aspect ratio preserved), and compress to a JPEG under 500 KB.
/// Pass crop_w = 0 / crop_h = 0 to skip cropping (only resize + compress).
pub fn process_art(
    source_path: String,
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
    app: Backend,
) -> Result<String, String> {
    use image::codecs::jpeg::JpegEncoder;
    use image::{ExtendedColorType, ImageEncoder};

    let img =
        image::open(&source_path).map_err(|e| format!("Cannot open image: {e}"))?;

    let cropped = if crop_w > 0 && crop_h > 0 {
        let mut tmp = img;
        tmp.crop(crop_x, crop_y, crop_w, crop_h)
    } else {
        img
    };

    let resized = if cropped.width() > 750 || cropped.height() > 750 {
        cropped.resize(750, 750, image::imageops::FilterType::Lanczos3)
    } else {
        cropped
    };

    let rgb = resized.to_rgb8();
    // New covers: ≤ 750 px and under 500 KB, at the best quality that fits
    // (the same limit the cover optimiser applies to existing ones).
    let max_bytes: usize = super::cover_optimizer::LIMIT - 1;
    let mut final_bytes = Vec::new();

    for &quality in &[92u8, 88, 84, 80, 75, 70, 60, 50, 40] {
        let mut buf = Vec::new();
        JpegEncoder::new_with_quality(&mut buf, quality)
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )
            .map_err(|e| e.to_string())?;
        final_bytes = buf;
        if final_bytes.len() <= max_bytes {
            break;
        }
    }

    let picture = Picture::new_unchecked(
        PictureType::CoverFront,
        Some(MimeType::Jpeg),
        None,
        final_bytes,
    );

    let cache_dir = app.path().art_dir();
    std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

    crate::scanner::art::cache_picture(&picture, &cache_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_query_keeps_words_together() {
        assert_eq!(cover_query("A. R. Rahman", "Roja (OST): AND more"), "artist:(a r rahman) AND release:(roja ost and more)");
        assert_eq!(cover_query("", "Roja"), "release:(roja)");
        assert_eq!(cover_query("?", ""), "");
    }

    #[test]
    fn an_albums_plain_name() {
        for (album, plain) in [
            ("Roja (Tamil) [MassTamilan.com]", "Roja"),
            ("Roja - MassTamilan.dev", "Roja"),
            ("Mr.Local", "Mr.Local"),
            ("(What's the Story) Morning Glory?", "Morning Glory?"),
            ("[Untitled]", "[Untitled]"),
            ("Ex) Odd", "Ex Odd"),
            ("", ""),
        ] {
            assert_eq!(plain_album(album), plain);
        }
    }

    const APPLE: &str = r#"{"resultCount":3, "results":[
        {"artistName":"A.R. Rahman", "collectionName":"Roja (Original Motion Picture Soundtrack)", "releaseDate":"1993-01-01T08:00:00Z",
         "artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/a/1.jpg/100x100bb.jpg"},
        {"artistName":"A.R. Rahman", "collectionName":"Dil Se", "artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/b/2.jpg/100x100bb.jpg"},
        {"artistName":"A.R. Rahman", "collectionName":"Roja, no picture"}]}"#;

    #[test]
    fn apples_answer() {
        let all = parse_apple(APPLE).unwrap();
        assert_eq!(all.len(), 2, "only those with a picture");
        assert_eq!(all[0].full_url, "https://is1-ssl.mzstatic.com/image/thumb/a/1.jpg/1200x1200bb.jpg");
        assert_eq!((all[0].artist.as_deref(), all[0].date.as_deref(), all[1].date.as_deref()), (Some("A.R. Rahman"), Some("1993"), None));
        assert_eq!(best(all.clone(), "ROJA").len(), 1, "not the artist's other albums");
        assert_eq!(best(all.clone(), "Bombay").len(), 2, "better than nothing");
        assert_eq!(best([all.clone(), all].concat(), "").len(), 2, "each once");
        assert!(parse_apple(r#"{"errorMessage":"no"}"#).is_err() && parse_apple("busy").is_err());
    }

    #[test]
    fn the_albums_own_name_counts_most() {
        for (title, how) in [
            ("Roja (Original Motion Picture Soundtrack) - EP", Fit::Same),
            ("Na Cheli Rojave (From \"Roja (Telugu)\") - Single", Fit::Part),
            ("Dil Se", Fit::Other),
        ] {
            assert_eq!(fit(title, "roja"), how, "{title}");
        }
    }

    #[test]
    fn one_silent_place_is_no_failure() {
        let some = || Ok(parse_apple(APPLE).unwrap());
        let busy = || Err("busy".to_string());
        assert_eq!(both(some(), busy()).unwrap().len(), 2);
        assert_eq!(both(busy(), some()).unwrap().len(), 2);
        assert!(both(Ok(Vec::new()), busy()).is_err(), "the other may know it");
        assert!(both(Ok(Vec::new()), Ok(Vec::new())).unwrap().is_empty());
    }

    /// Asks the real ones: `cargo test -p halo-backend covers_online -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn covers_online() {
        for (artist, album) in [("A.R. Rahman", "Roja"), ("S. P. Balasubrahmanyam", "Roja (Tamil) [MassTamilan]"), ("", "Thalapathi"), ("The Beatles", ""), ("Nobody", "qqzzxx")] {
            let start = std::time::Instant::now();
            let got = search_cover_art(artist.into(), album.into());
            println!("{artist} / {album}: {:?}", start.elapsed());
            for c in got.iter().flatten() {
                println!("  {} | {:?} | {:?} | {}", c.title, c.artist, c.date, &c.full_url[..40]);
            }
        }
    }

    #[test]
    fn a_cut_stays_inside_the_picture() {
        assert_eq!(cut_pixels([0.25, 0.0, 0.5, 1.0], (2000, 1000)), [500, 0, 1000, 1000]);
        assert_eq!(cut_pixels([0.9, 1.2, 0.5, -1.0], (100, 100)), [90, 99, 10, 1]);
    }
}
