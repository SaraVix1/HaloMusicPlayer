//! Cover-art helpers for the tag editor: extract a song's embedded cover,
//! load one from a URL, search MusicBrainz / Cover Art Archive, and crop +
//! resize + compress (`process_art`). Writing tags lives in `halo_tags` (via `tag_editor`).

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

    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("album-art");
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

    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("album-art");
    std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

    crate::scanner::art::cache_picture(&picture, &cache_dir)
}

pub fn search_cover_art(artist: String, album: String) -> Result<Vec<CoverSuggestion>, String> {
    let query = format!("artist:{artist} release:{album}");

    let body: serde_json::Value = ureq::get("https://musicbrainz.org/ws/2/release")
        .query("query", &query)
        .query("limit", "8")
        .query("fmt", "json")
        .set("User-Agent", "HaloMusicPlayer/0.1 (https://github.com/halo)")
        .timeout(Duration::from_secs(10))
        .call()
        .map_err(|e| format!("MusicBrainz error: {e}"))?
        .into_json()
        .map_err(|e| e.to_string())?;

    let releases = body["releases"]
        .as_array()
        .ok_or_else(|| "No releases in response".to_string())?;

    let suggestions: Vec<CoverSuggestion> = releases
        .iter()
        .filter_map(|r| {
            let mbid = r["id"].as_str()?;
            let title = r["title"].as_str().unwrap_or("Unknown").to_string();
            let date = r["date"]
                .as_str()
                .map(|d| d.chars().take(4).collect::<String>());
            Some(CoverSuggestion {
                thumbnail_url: format!(
                    "https://coverartarchive.org/release/{mbid}/front-250"
                ),
                full_url: format!("https://coverartarchive.org/release/{mbid}/front"),
                title,
                date,
            })
        })
        .take(8)
        .collect();

    Ok(suggestions)
}

// ── Image processing ─────────────────────────────────────────────────────────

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

    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("album-art");
    std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

    crate::scanner::art::cache_picture(&picture, &cache_dir)
}
