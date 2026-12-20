//! Composer photos, fetched in the background only when a composer is shown.
//!
//! Sources, in order (the next is tried when one fails or has nothing):
//! 1. MusicBrainz: find the person, use the Wikimedia Commons photo its page
//!    links ("image" relation);
//! 2. Wikidata: the same person's image (P18), also on Commons;
//! 3. Deezer: artist search (exact name, most fans; its placeholder skipped).
//!
//! Images are centre-cropped to a 500 px square JPEG in
//! `<cache>/composer-images/` (named by content). `composer_images` remembers
//! each result: found → never fetched again; nothing found → retried after
//! 30 days; a network failure → nothing stored, retried next time. A photo the
//! user picks or removes is `manual` and never replaced. MusicBrainz requests
//! share `musicbrainz::mb_rate_limit` (≤ 1/s).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;

use rusqlite::{params, Connection};
use serde::Deserialize;

use super::musicbrainz::{mb_rate_limit, name_key, similarity, user_agent};
use crate::backend::{Backend, BackendEvent};

/// Settings → Library → "Download composer images" (on unless "false").
pub const PREF: &str = "images.composers.download";
/// Retry "nothing found" after this long.
const RETRY_NONE_SECS: i64 = 30 * 24 * 3600;
/// Side of the saved square image.
const SIZE: u32 = 500;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ── Parsing the sources' replies (no network) ─────────────────────────────────

/// A person MusicBrainz knows by this name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MbArtist {
    pub mbid: String,
    pub name: String,
    pub disambiguation: Option<String>,
}

/// People in a MusicBrainz artist search reply, best first: good matches
/// (score ≥ 90) of type Person, preferring ones described as composers /
/// music directors.
pub fn parse_mb_search(json: &str) -> Result<Vec<MbArtist>, String> {
    #[derive(Deserialize)]
    struct Reply {
        artists: Option<Vec<A>>,
        error: Option<String>,
    }
    #[derive(Deserialize)]
    struct A {
        id: String,
        name: String,
        score: Option<u32>,
        #[serde(rename = "type")]
        kind: Option<String>,
        disambiguation: Option<String>,
    }
    let r: Reply = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(e) = r.error {
        return Err(format!("MusicBrainz: {e}"));
    }
    let mut found: Vec<(bool, u32, MbArtist)> = r
        .artists
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.score.unwrap_or(0) >= 90 && a.kind.as_deref().is_none_or(|k| k == "Person"))
        .map(|a| {
            let d = a.disambiguation.filter(|d| !d.is_empty());
            let composer = d.as_deref().is_some_and(|d| {
                let d = d.to_lowercase();
                ["composer", "music director", "musician"].iter().any(|w| d.contains(w))
            });
            (composer, a.score.unwrap_or(0), MbArtist { mbid: a.id, name: a.name, disambiguation: d })
        })
        .collect();
    // Stable: composers first, then by score, keeping MusicBrainz's order.
    found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    Ok(found.into_iter().map(|(_, _, a)| a).collect())
}

/// From an artist lookup with `inc=url-rels`: the Commons file of its
/// "image" relation, and its Wikidata item id.
pub fn parse_mb_relations(json: &str) -> Result<(Option<String>, Option<String>), String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(e) = v["error"].as_str() {
        return Err(format!("MusicBrainz: {e}"));
    }
    let rels = v["relations"].as_array().cloned().unwrap_or_default();
    let url_of = |kind: &str| {
        rels.iter()
            .find(|r| r["type"].as_str() == Some(kind))
            .and_then(|r| r["url"]["resource"].as_str().map(String::from))
    };
    let commons = url_of("image").and_then(|u| {
        u.split_once("commons.wikimedia.org/wiki/File:").map(|(_, f)| f.to_string())
    });
    let qid = url_of("wikidata").and_then(|u| u.rsplit('/').next().map(String::from)).filter(|q| q.starts_with('Q'));
    Ok((commons, qid))
}

/// The image file (P18) of a Wikidata entity reply.
pub fn parse_wikidata_image(json: &str) -> Result<Option<String>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let entities = v["entities"].as_object().ok_or("Wikidata sent no entity.")?;
    Ok(entities
        .values()
        .next()
        .and_then(|e| e["claims"]["P18"][0]["mainsnak"]["datavalue"]["value"].as_str())
        .map(String::from))
}

/// A Commons file's image URL at `width` px (Special:FilePath redirects to
/// the scaled image). `file` may be URL-encoded already.
pub fn commons_url(file: &str, width: u32) -> String {
    let decoded = urlencoding::decode(file).map(|c| c.into_owned()).unwrap_or_else(|_| file.to_string());
    let name = decoded.replace(' ', "_");
    format!(
        "https://commons.wikimedia.org/wiki/Special:FilePath/{}?width={width}",
        urlencoding::encode(&name)
    )
}

/// A Deezer artist with a real photo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeezerArtist {
    pub name: String,
    pub fans: u64,
    pub picture: String,
    pub thumb: String,
    /// Same name, ignoring dots, spaces, case and accents.
    pub exact: bool,
}

/// Deezer's search also returns other, popular artists: only names this
/// alike are offered as suggestions (folded spelling, see
/// `musicbrainz::similarity`); the automatic pick needs the exact name.
const DEEZER_ALIKE: f32 = 0.8;

/// Deezer search results with photos whose name matches (see
/// `DEEZER_ALIKE`), the exact (folded) name matches first, then by fans.
/// Deezer's "no photo" placeholder (empty image id, `/artist//`) is skipped.
pub fn parse_deezer(json: &str, name: &str) -> Result<Vec<DeezerArtist>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if v.get("error").is_some() {
        return Err("Deezer answered with an error.".into());
    }
    let key = name_key(name);
    let mut out: Vec<(bool, DeezerArtist)> = v["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|a| {
            let picture = a["picture_xl"].as_str().or(a["picture_big"].as_str())?.to_string();
            if picture.contains("/artist//") || picture.is_empty() {
                return None;
            }
            let n = a["name"].as_str()?.to_string();
            if similarity(&n, name) < DEEZER_ALIKE {
                return None;
            }
            let thumb = a["picture_medium"].as_str().unwrap_or(&picture).to_string();
            let exact = name_key(&n) == key;
            Some((exact, DeezerArtist { name: n, fans: a["nb_fan"].as_u64().unwrap_or(0), picture, thumb, exact }))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.fans.cmp(&a.1.fans)));
    Ok(out.into_iter().map(|(_, a)| a).collect())
}

// ── Fetching ──────────────────────────────────────────────────────────────────

/// Where a found photo came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    MusicBrainz,
    Wikidata,
    Deezer,
}

impl Source {
    fn as_str(self) -> &'static str {
        match self {
            Source::MusicBrainz => "musicbrainz",
            Source::Wikidata => "wikidata",
            Source::Deezer => "deezer",
        }
    }
}

fn get(url: &str, musicbrainz: bool) -> Result<String, String> {
    if musicbrainz {
        mb_rate_limit();
    }
    match ureq::get(url).set("User-Agent", &user_agent()).timeout(Duration::from_secs(10)).call() {
        Ok(r) => r.into_string().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(code, r)) => {
            // MusicBrainz explains a 503 ("busy") in the body.
            let body = r.into_string().unwrap_or_default();
            Err(format!("HTTP {code} {}", body.chars().take(120).collect::<String>()))
        }
        Err(ureq::Error::Transport(e)) => Err(format!("Couldn't connect: {e}")),
    }
}

fn mb_search(name: &str) -> Result<Vec<MbArtist>, String> {
    let q = format!("artist:\"{}\" AND type:person", name.replace('"', ""));
    let url = format!("https://musicbrainz.org/ws/2/artist/?query={}&limit=5&fmt=json", urlencoding::encode(&q));
    parse_mb_search(&get(&url, true)?)
}

/// The Commons image file for a MusicBrainz person: its own "image" link,
/// else its Wikidata item's P18. With the source it came from.
fn mb_person_image(mbid: &str) -> Result<Option<(String, Source)>, String> {
    let url = format!("https://musicbrainz.org/ws/2/artist/{mbid}?inc=url-rels&fmt=json");
    let (commons, qid) = parse_mb_relations(&get(&url, true)?)?;
    if let Some(f) = commons {
        return Ok(Some((f, Source::MusicBrainz)));
    }
    let Some(q) = qid else { return Ok(None) };
    let url = format!("https://www.wikidata.org/wiki/Special:EntityData/{q}.json");
    Ok(parse_wikidata_image(&get(&url, false)?)?.map(|f| (f, Source::Wikidata)))
}

fn deezer_search(name: &str) -> Result<Vec<DeezerArtist>, String> {
    let url = format!("https://api.deezer.com/search/artist?q={}&limit=8", urlencoding::encode(name));
    parse_deezer(&get(&url, false)?, name)
}

/// Try the sources in order. `Ok(None)`: every source answered and none had
/// a photo; `Err`: no source could be asked (e.g. offline) — try again later.
fn find_image(name: &str) -> Result<Option<(String, Source)>, String> {
    let mut errors = Vec::new();
    match mb_search(name) {
        Ok(people) => {
            if let Some(best) = people.first() {
                match mb_person_image(&best.mbid) {
                    Ok(Some((file, src))) => return Ok(Some((commons_url(&file, SIZE), src))),
                    Ok(None) => {}
                    Err(e) => errors.push(e),
                }
            }
        }
        Err(e) => errors.push(e),
    }
    match deezer_search(name) {
        // Automatic: only the exact name (a wrong photo is worse than none).
        Ok(found) => Ok(found.into_iter().find(|a| a.exact).map(|a| (a.picture, Source::Deezer))),
        Err(e) if errors.is_empty() => Err(e),
        Err(e) => Err(format!("{}; {e}", errors.join("; "))),
    }
}

fn images_dir(app: &Backend) -> Result<PathBuf, String> {
    let dir = app.path().app_cache_dir()?.join("composer-images");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Centre-crop `bytes` to a `SIZE` square JPEG in `dir`, named by content.
fn save_square(bytes: &[u8], dir: &Path) -> Result<String, String> {
    use image::codecs::jpeg::JpegEncoder;
    let img = image::load_from_memory(bytes).map_err(|e| format!("Not an image: {e}"))?;
    let side = img.width().min(img.height());
    let square = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    let square = if side > SIZE { square.resize_exact(SIZE, SIZE, image::imageops::FilterType::Lanczos3) } else { square };
    let mut out = Vec::new();
    square
        .to_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, 85))
        .map_err(|e| e.to_string())?;
    use sha2::{Digest, Sha256};
    let name = format!("{}.jpg", hex::encode(Sha256::digest(&out)));
    let path = dir.join(name);
    if !path.exists() {
        std::fs::write(&path, &out).map_err(|e| e.to_string())?;
    }
    Ok(path.to_string_lossy().into_owned())
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let r = ureq::get(url)
        .set("User-Agent", &user_agent())
        .timeout(Duration::from_secs(15))
        .call()
        .map_err(|e| format!("Couldn't download the image: {e}"))?;
    let mut bytes = Vec::new();
    r.into_reader().take(15 * 1024 * 1024).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

// ── The cache table ───────────────────────────────────────────────────────────

fn store(conn: &Connection, name: &str, path: Option<&str>, source: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO composer_images (name_key, name, path, source, fetched_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(name_key) DO UPDATE SET name = excluded.name, path = excluded.path,
             source = excluded.source, fetched_at = excluded.fetched_at",
        params![name_key(name), name, path, source, now()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Does `name` still need a lookup? (No row, or "none found" long ago.)
fn needs_lookup(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT source, fetched_at FROM composer_images WHERE name_key = ?1",
        [name_key(name)],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
    )
    .map(|(source, at)| source == "none" && now() - at > RETRY_NONE_SECS)
    .unwrap_or(true)
}

/// Every known composer photo, by folded name (`None`: none / removed).
pub fn all(db: &Mutex<Connection>) -> Result<HashMap<String, Option<String>>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn.prepare("SELECT name_key, path FROM composer_images").map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<HashMap<_, _>, _>>().map_err(|e| e.to_string())
}

pub fn enabled(db: &Mutex<Connection>) -> bool {
    db.lock()
        .ok()
        .and_then(|c| c.query_row("SELECT value FROM app_state WHERE key = ?1", [PREF], |r| r.get::<_, String>(0)).ok())
        .as_deref()
        != Some("false")
}

// ── Background worker ─────────────────────────────────────────────────────────

/// Names queued or being looked up (no duplicates in the queue).
static PENDING: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static QUEUE: OnceLock<Mutex<mpsc::Sender<String>>> = OnceLock::new();

/// Look these composers up in the background (in order), unless the setting
/// is off or they're known already. Each result arrives as
/// `BackendEvent::ComposerImage`.
pub fn request(app: &Backend, names: Vec<String>) {
    if !enabled(app.db()) {
        return;
    }
    let wanted: Vec<String> = {
        let Ok(conn) = app.db().lock() else { return };
        names.into_iter().filter(|n| !n.trim().is_empty() && needs_lookup(&conn, n)).collect()
    };
    if wanted.is_empty() {
        return;
    }
    let tx = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<String>();
        let app = app.clone();
        std::thread::Builder::new()
            .name("composer-images".into())
            .spawn(move || worker(app, rx))
            .expect("spawn composer image worker");
        Mutex::new(tx)
    });
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let pending = pending.get_or_insert_with(HashSet::new);
    if let Ok(tx) = tx.lock() {
        for n in wanted {
            if pending.insert(name_key(&n)) {
                let _ = tx.send(n);
            }
        }
    }
}

fn worker(app: Backend, rx: mpsc::Receiver<String>) {
    for name in rx {
        let result = lookup_one(&app, &name);
        if let Some(p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            p.remove(&name_key(&name));
        }
        match result {
            Ok(path) => app.emit(BackendEvent::ComposerImage { name, path }),
            Err(e) => eprintln!("composer image for {name}: {e}"),
        }
    }
}

/// Find, download and remember one composer's photo.
fn lookup_one(app: &Backend, name: &str) -> Result<Option<String>, String> {
    // The setting may have been turned off, or another request answered it.
    if !enabled(app.db()) || !app.db().lock().map(|c| needs_lookup(&c, name)).unwrap_or(false) {
        return Err("skipped".into());
    }
    let found = find_image(name)?;
    let saved = match found {
        Some((url, source)) => {
            let path = save_square(&download(&url)?, &images_dir(app)?)?;
            Some((path, source))
        }
        None => None,
    };
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    // The user may have chosen a photo meanwhile: keep theirs.
    let manual = conn
        .query_row("SELECT 1 FROM composer_images WHERE name_key = ?1 AND source = 'manual'", [name_key(name)], |_| Ok(()))
        .is_ok();
    if manual {
        return Err("chosen by the user meanwhile".into());
    }
    match &saved {
        Some((path, source)) => store(&conn, name, Some(path), source.as_str())?,
        None => store(&conn, name, None, "none")?,
    }
    Ok(saved.map(|(p, _)| p))
}

// ── "Change image" ────────────────────────────────────────────────────────────

/// One photo offered in the Change image dialog.
#[derive(Debug, Clone)]
pub struct Suggestion {
    /// What it is, e.g. "MusicBrainz · A. R. Rahman (Indian composer)".
    pub label: String,
    pub thumb_url: String,
    pub full_url: String,
}

/// Photos to choose from: each top MusicBrainz match's photo, then Deezer's.
/// Sources that fail are left out; `Err` only when all failed.
pub fn suggestions(name: &str) -> Result<Vec<Suggestion>, String> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    match mb_search(name) {
        Ok(people) => {
            for p in people.iter().take(3) {
                if let Ok(Some((file, src))) = mb_person_image(&p.mbid) {
                    let about = p.disambiguation.as_ref().map(|d| format!(" ({d})")).unwrap_or_default();
                    let from = if src == Source::Wikidata { "Wikidata" } else { "MusicBrainz" };
                    out.push(Suggestion {
                        label: format!("{from} · {}{about}", p.name),
                        thumb_url: commons_url(&file, 200),
                        full_url: commons_url(&file, SIZE),
                    });
                }
            }
        }
        Err(e) => errors.push(e),
    }
    match deezer_search(name) {
        Ok(found) => out.extend(found.into_iter().take(6).map(|a| Suggestion {
            label: format!("Deezer · {}", a.name),
            thumb_url: a.thumb,
            full_url: a.picture,
        })),
        Err(e) => errors.push(e),
    }
    if out.is_empty() && !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(out)
}

/// Remember the user's choice (the DB lock is released before any event).
fn store_manual(app: &Backend, name: &str, path: Option<&str>) -> Result<(), String> {
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    store(&conn, name, path, "manual")
}

/// Use a picture from the web (a suggestion) as the composer's photo.
pub fn set_from_url(app: &Backend, name: &str, url: &str) -> Result<String, String> {
    let path = save_square(&download(url)?, &images_dir(app)?)?;
    store_manual(app, name, Some(&path))?;
    app.emit(BackendEvent::ComposerImage { name: name.to_string(), path: Some(path.clone()) });
    Ok(path)
}

/// Use a local image file as the composer's photo.
pub fn set_from_file(app: &Backend, name: &str, file: &str) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("Can't read the image: {e}"))?;
    let path = save_square(&bytes, &images_dir(app)?)?;
    store_manual(app, name, Some(&path))?;
    app.emit(BackendEvent::ComposerImage { name: name.to_string(), path: Some(path.clone()) });
    Ok(path)
}

/// No photo for this composer (and don't fetch one again).
pub fn remove(app: &Backend, name: &str) -> Result<(), String> {
    store_manual(app, name, None)?;
    app.emit(BackendEvent::ComposerImage { name: name.to_string(), path: None });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB_SEARCH: &str = r#"{"artists":[
        {"id":"x","score":100,"name":"Deva","type":"Person","disambiguation":"Brazilian singer"},
        {"id":"d","score":100,"name":"Deva","type":"Person","disambiguation":"Tamil film music director"},
        {"id":"g","score":100,"name":"Deva","type":"Group"},
        {"id":"w","score":60,"name":"Devan","type":"Person"}]}"#;

    #[test]
    fn musicbrainz_prefers_composer_people() {
        let got = parse_mb_search(MB_SEARCH).unwrap();
        assert_eq!(got.iter().map(|a| a.mbid.as_str()).collect::<Vec<_>>(), vec!["d", "x"]);
        assert!(parse_mb_search(r#"{"error":"The MusicBrainz web server is currently busy."}"#).unwrap_err().contains("busy"));
    }

    #[test]
    fn musicbrainz_relations_give_commons_file_and_wikidata() {
        let json = r#"{"relations":[
            {"type":"image","url":{"resource":"https://commons.wikimedia.org/wiki/File:A._R._Rahman.jpg"}},
            {"type":"wikidata","url":{"resource":"https://www.wikidata.org/wiki/Q108560"}},
            {"type":"official homepage","url":{"resource":"https://arrahman.com"}}]}"#;
        assert_eq!(parse_mb_relations(json).unwrap(), (Some("A._R._Rahman.jpg".into()), Some("Q108560".into())));
        assert_eq!(parse_mb_relations(r#"{"relations":[]}"#).unwrap(), (None, None));
    }

    #[test]
    fn wikidata_image_and_commons_url() {
        let json = r#"{"entities":{"Q108560":{"claims":{"P18":[{"mainsnak":{"datavalue":{"value":"AR Rahman At The ‘Marvel Anthem’ Launch.jpg"}}}]}}}}"#;
        let file = parse_wikidata_image(json).unwrap().unwrap();
        assert_eq!(
            commons_url(&file, 500),
            "https://commons.wikimedia.org/wiki/Special:FilePath/AR_Rahman_At_The_%E2%80%98Marvel_Anthem%E2%80%99_Launch.jpg?width=500"
        );
        // Already-encoded names (from MusicBrainz links) aren't encoded twice.
        assert_eq!(commons_url("A._R._Rahman%2C_2019.jpg", 200), "https://commons.wikimedia.org/wiki/Special:FilePath/A._R._Rahman%2C_2019.jpg?width=200");
        assert_eq!(parse_wikidata_image(r#"{"entities":{"Q1":{"claims":{}}}}"#).unwrap(), None);
    }

    #[test]
    fn deezer_skips_placeholders_and_prefers_exact_names() {
        let json = r#"{"data":[
            {"name":"A.R. Rahman","nb_fan":284971,"picture_xl":"https://e/artist/bd34/1000.jpg","picture_medium":"https://e/artist/bd34/250.jpg"},
            {"name":"A. R. Rahman","nb_fan":10497,"picture_xl":"https://e/artist/e6bf/1000.jpg"},
            {"name":"A.R.Rahman","nb_fan":6385,"picture_xl":"https://e/artist//1000.jpg"},
            {"name":"Rahman Hits","nb_fan":999999,"picture_xl":"https://e/artist/ff/1000.jpg"}]}"#;
        let got = parse_deezer(json, "A. R. Rahman").unwrap();
        let names: Vec<&str> = got.iter().map(|a| a.name.as_str()).collect();
        // Folded-name matches (by fans); placeholder and other artists gone.
        assert_eq!(names, vec!["A.R. Rahman", "A. R. Rahman"]);
        // A close spelling still counts; an unrelated popular artist doesn't.
        let json = r#"{"data":[{"name":"Shreya Ghoshal","nb_fan":5,"picture_xl":"https://e/artist/aa/1.jpg"},
            {"name":"Ilayaraja","nb_fan":3,"picture_xl":"https://e/artist/bb/1.jpg"}]}"#;
        let close = parse_deezer(json, "Ilaiyaraaja").unwrap();
        assert_eq!(close.iter().map(|a| (a.name.as_str(), a.exact)).collect::<Vec<_>>(), vec![("Ilayaraja", false)]);
        assert_eq!(got[0].thumb, "https://e/artist/bd34/250.jpg");
    }

    #[test]
    fn cache_rows_decide_what_is_looked_up() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        assert!(needs_lookup(&conn, "Deva"));
        store(&conn, "Deva", Some("/x.jpg"), "musicbrainz").unwrap();
        assert!(!needs_lookup(&conn, "deva")); // folded name
        store(&conn, "Ilaiyaraaja", None, "none").unwrap();
        assert!(!needs_lookup(&conn, "Ilaiyaraaja")); // tried recently
        conn.execute("UPDATE composer_images SET fetched_at = 0 WHERE source = 'none'", []).unwrap();
        assert!(needs_lookup(&conn, "Ilaiyaraaja")); // retried after 30 days
        store(&conn, "Vidyasagar", None, "manual").unwrap();
        assert!(!needs_lookup(&conn, "Vidyasagar")); // removed by the user: never
        let db = Mutex::new(conn);
        let map = all(&db).unwrap();
        assert_eq!(map.get(&name_key("Deva")), Some(&Some("/x.jpg".to_string())));
        assert!(enabled(&db));
        db.lock().unwrap().execute("INSERT INTO app_state (key, value) VALUES (?1, 'false')", [PREF]).unwrap();
        assert!(!enabled(&db));
    }

    #[test]
    fn images_are_saved_as_squares() {
        let dir = std::env::temp_dir().join(format!("halo-composer-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(900, 600)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let path = save_square(&png, &dir).unwrap();
        assert_eq!(image::image_dimensions(&path).unwrap(), (500, 500));
        assert!(save_square(b"not an image", &dir).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Real requests: `cargo test -p halo-backend -- --ignored composer_image_live`.
    #[test]
    #[ignore]
    fn composer_image_live() {
        let found = find_image("A. R. Rahman").unwrap();
        println!("{found:?}");
        assert!(found.is_some());
        let s = suggestions("A. R. Rahman").unwrap();
        for x in &s {
            println!("{} | {}", x.label, x.thumb_url);
        }
        assert!(!s.is_empty());
    }
}
