//! Lyrics: the library copy (tags / saved) and `.lrc` files beside the song,
//! synced before plain; online from two open services, LRCLIB and lrc.red,
//! asked together (each can be switched off in Settings → Lyrics). The
//! automatic fetch only takes a result whose title (and version: live, remix…),
//! duration and an artist (or composer) match the song; composer names are
//! never sent in its query (providers often credit the composer as the artist,
//! so they still count when checking a result). A fetched text keeps its
//! source in a `[re:Halo; source=…]` first line, so the panel can credit it
//! (lrc.red asks for that) after a restart.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::backend::Backend;

#[derive(Debug, Clone, Serialize)]
pub struct LyricsLine {
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LyricsResult {
    pub source: String,
    pub synced: bool,
    pub lines: Vec<LyricsLine>,
}

impl LyricsResult {
    /// There is something to show.
    pub fn found(&self) -> bool {
        self.source != "none" && self.source != "not_found" && !self.lines.is_empty()
    }

    /// Never looked for online yet.
    pub fn never_searched(&self) -> bool {
        self.source == "none"
    }

    /// As text to edit: LRC when synced.
    pub fn as_text(&self) -> String {
        if !self.found() {
            return String::new();
        }
        let line = |l: &LyricsLine| if self.synced { format!("[{}]{}", lrc_time(l.time_ms), l.text) } else { l.text.clone() };
        self.lines.iter().map(line).collect::<Vec<_>>().join("\n")
    }
}

/// The synced line at `ms`, of lines that start at `starts`. `None`: before the first.
pub fn line_at(starts: impl DoubleEndedIterator<Item = u64> + ExactSizeIterator, ms: u64) -> Option<usize> {
    starts.enumerate().rev().find(|(_, at)| *at <= ms).map(|(i, _)| i)
}

fn lrc_time(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{:02}:{:02}.{:02}", secs / 60, secs % 60, (ms % 1000) / 10)
}

/// Where lyrics came from, for people.
pub fn source_label(source: &str) -> &str {
    match source {
        "database" => "From tag / saved",
        "lrc_file" => "From .lrc file",
        "lrclib" => "From LRCLIB",
        "lrcred" => "From lrc.red",
        other => other,
    }
}

pub fn provider_label(provider: &str) -> &str {
    match provider {
        "lrclib" => "LRCLIB",
        "lrcred" => "lrc.red",
        other => other,
    }
}

/// What a source is, for the settings.
pub fn source_about(id: &str) -> &'static str {
    match id {
        "lrclib" => "Open community database (lrclib.net), no account or key. Synced and plain lyrics.",
        _ => "Apple Music catalogue (lrc.red), matched by title and length. Synced lyrics, shown with a link back to lrc.red.",
    }
}

/// lrc.red's lyrics are credited with a link back to its site.
pub const LRCRED_URL: &str = "https://lrc.red";

#[derive(Debug, Clone, Serialize)]
pub struct LyricsCandidate {
    pub provider: String,
    pub label: String,   // track · artist as returned by the source; may be empty
    pub synced: bool,
    /// Title, duration and an artist / composer match the song.
    pub matched: bool,
    pub snippet: String, // first 3 non-empty lines, timestamps stripped
    pub lyrics: String,
}

// ── LRC / plain helpers ───────────────────────────────────────────────────────

fn parse_timestamp_ms(ts: &str) -> Option<u64> {
    let (minutes, rest) = ts.trim().split_once(':')?;
    let minutes: u64 = minutes.trim().parse().ok()?;
    let (secs_str, frac_str) =
        if let Some((s, f)) = rest.split_once('.') { (s, f) } else { (rest, "0") };
    let seconds: u64 = secs_str.parse().ok()?;
    let millis: u64 = match frac_str.len() {
        0 => 0,
        1 => frac_str.parse::<u64>().ok()? * 100,
        2 => frac_str.parse::<u64>().ok()? * 10,
        _ => frac_str[..3].parse::<u64>().ok()?,
    };
    Some(minutes * 60_000 + seconds * 1_000 + millis)
}

/// A line's text without enhanced-LRC word tags: "<00:36.04>vaa" → "vaa".
fn strip_word_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        let tail = &rest[i..];
        match tail.find('>') {
            Some(j) if is_word_tag(&tail[1..j]) => {
                out.push_str(&rest[..i]);
                rest = &tail[j + 1..];
            }
            _ => {
                out.push_str(&rest[..=i]);
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "mm:ss", "mm:ss.xx" or "mm:ss.xxx".
fn is_word_tag(t: &str) -> bool {
    let Some((m, rest)) = t.split_once(':') else { return false };
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let secs = rest.split_once('.').map_or(rest, |(s, f)| if digits(f) { s } else { "x" });
    digits(m) && digits(secs)
}

fn parse_lrc(text: &str) -> Vec<LyricsLine> {
    let mut lines: Vec<LyricsLine> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if !line.starts_with('[') { continue; }
        let Some(bracket_end) = line.find(']') else { continue };
        let timestamp = &line[1..bracket_end];
        let content = strip_word_tags(&line[bracket_end + 1..]);
        if content.is_empty() { continue; }
        if let Some(ms) = parse_timestamp_ms(timestamp) {
            lines.push(LyricsLine { time_ms: ms, text: content });
        }
    }
    lines.sort_by_key(|l| l.time_ms);
    lines
}

fn is_lrc(text: &str) -> bool {
    text.lines().take(20).any(|l| {
        let t = l.trim();
        t.starts_with('[') && t.contains(':') && t.contains(']')
    })
}

/// Synced: LRC with at least one timed line.
fn is_synced(text: &str) -> bool {
    is_lrc(text) && !parse_lrc(text).is_empty()
}

fn plain_to_lines(text: &str) -> Vec<LyricsLine> {
    text.lines().map(|l| LyricsLine { time_ms: 0, text: l.to_string() }).collect()
}

/// First line of a fetched text: where it came from.
const HEADER_PREFIX: &str = "[re:Halo; source=";

/// `source` is a provider id ("lrclib", "lrcred").
fn with_header(source: &str, lyrics: &str) -> String {
    format!("{HEADER_PREFIX}{source}]\n{lyrics}")
}

/// The source named by the header (if any) and the text without it.
fn split_header(text: &str) -> (Option<&str>, &str) {
    let t = text.trim_start();
    let Some(rest) = t.strip_prefix(HEADER_PREFIX) else { return (None, text) };
    let Some((source, body)) = rest.split_once(']') else { return (None, text) };
    (Some(source), body.trim_start_matches(['\r', '\n']))
}

fn build_result(text: &str, source: &str) -> LyricsResult {
    if is_lrc(text) {
        let lines = parse_lrc(text);
        let synced = !lines.is_empty();
        LyricsResult { source: source.to_string(), synced, lines }
    } else {
        LyricsResult { source: source.to_string(), synced: false, lines: plain_to_lines(text) }
    }
}

/// 3-line plaintext preview, LRC timestamps stripped.
fn make_snippet(lyrics: &str) -> String {
    lyrics
        .lines()
        .filter_map(|raw| {
            let l = raw.trim();
            let content = if l.starts_with('[') {
                l.find(']').map(|e| l[e + 1..].trim()).unwrap_or(l)
            } else {
                l
            };
            let content = strip_word_tags(content);
            if content.is_empty() { None } else { Some(content) }
        })
        .take(3)
        .collect::<Vec<_>>()
        .join("\n")
}

// ── Matching ──────────────────────────────────────────────────────────────────

/// Words after " - " that mark a version, not a different song.
const VERSION_WORDS: [&str; 10] =
    ["remaster", "version", "edit", "mix", "live", "mono", "stereo", "from", "feat", "ft."];

/// Lower-case letters and digits only (any script), so "D.Imman" = "D. Imman".
fn compact(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A title without "(…)" / "[…]", a version suffix after " - " or "feat. …".
fn norm_title(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let lower = out.to_lowercase();
    let mut cut = lower.len();
    if let Some(i) = lower.find(" - ") {
        let rest = &lower[i + 3..];
        if VERSION_WORDS.iter().any(|w| rest.contains(w)) {
            cut = i;
        }
    }
    for w in [" feat. ", " feat ", " ft. "] {
        if let Some(i) = lower.find(w) {
            cut = cut.min(i);
        }
    }
    compact(&lower[..cut])
}

/// The song's artists in tag order, without anyone who is also its composer
/// (case / punctuation ignored). These go into queries.
pub fn search_artists(artists: &[String], composers: &[String]) -> Vec<String> {
    let comp: Vec<String> = composers.iter().map(|c| compact(c)).filter(|c| !c.is_empty()).collect();
    artists
        .iter()
        .filter(|a| {
            let k = compact(a);
            !k.is_empty() && !comp.contains(&k)
        })
        .cloned()
        .collect()
}

/// What a lookup knows about the song.
#[derive(Debug, Clone, Default)]
pub struct SongInfo {
    pub title: String,
    pub album: String,
    /// Tag order.
    pub artists: Vec<String>,
    pub composers: Vec<String>,
    pub duration_secs: u64,
}

impl SongInfo {
    fn query_artists(&self) -> Vec<String> {
        search_artists(&self.artists, &self.composers)
    }
}

/// One result from a provider, before it becomes a `LyricsCandidate`.
#[derive(Debug, Clone, Default)]
struct Found {
    title: String,
    artist: String,
    duration_secs: Option<u64>,
    lyrics: String,
}

const DURATION_SLACK: u64 = 3;

/// Words that make a different recording of the same song. Lyrics of the
/// studio cut are wrong for the live one (or the remix), so a "Yellow (Live)"
/// never matches "Yellow".
const VERSION_MARKS: [&str; 8] =
    ["live", "remix", "acoustic", "instrumental", "karaoke", "cover", "unplugged", "demo"];

/// The version words in a title, sorted and without repeats.
fn version_marks(title: &str) -> Vec<&'static str> {
    let lower = title.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).collect();
    VERSION_MARKS.iter().copied().filter(|m| words.contains(m)).collect()
}

/// Same title, duration within 3 s and one of the song's artists or composers
/// in the provider's artist credit. Unknown durations / no names on the song
/// don't count against a result.
fn is_match(song: &SongInfo, f: &Found) -> bool {
    let t = norm_title(&song.title);
    if t.is_empty() || norm_title(&f.title) != t || version_marks(&song.title) != version_marks(&f.title) {
        return false;
    }
    if let Some(d) = f.duration_secs.filter(|d| *d > 0) {
        if song.duration_secs > 0 && song.duration_secs.abs_diff(d) > DURATION_SLACK {
            return false;
        }
    }
    let names: Vec<String> = song
        .artists
        .iter()
        .chain(&song.composers)
        .map(|n| compact(n))
        .filter(|n| n.len() >= 2)
        .collect();
    if names.is_empty() {
        return true;
    }
    let credit = compact(&f.artist);
    !credit.is_empty() && names.iter().any(|n| credit.contains(n.as_str()))
}

/// Provider order when two matches are equally good.
const PROVIDERS: [&str; 2] = ["lrclib", "lrcred"];

fn provider_rank(p: &str) -> usize {
    PROVIDERS.iter().position(|x| *x == p).unwrap_or(PROVIDERS.len())
}

/// Seconds between the song and a result; unknown lengths rank last.
fn duration_gap(song: &SongInfo, f: &Found) -> u64 {
    match f.duration_secs.filter(|d| *d > 0) {
        Some(d) if song.duration_secs > 0 => song.duration_secs.abs_diff(d),
        _ => u64::MAX,
    }
}

/// The automatic pick: a match, synced before plain, the closest length (the
/// services list radio edits and remixes next to the original), then
/// provider order.
fn best_match<'a>(song: &SongInfo, found: &'a [(String, Found)]) -> Option<&'a (String, Found)> {
    found
        .iter()
        .filter(|(_, f)| is_match(song, f))
        .min_by_key(|(p, f)| (!is_synced(&f.lyrics), duration_gap(song, f), provider_rank(p)))
}

// ── HTTP ──────────────────────────────────────────────────────────────────────

const APP_URL: &str = "https://github.com/SaraVix1/HaloMusicPlayer";

/// Contact address lrc.red asks every app to send in its User-Agent (with a
/// link to the app). Halo's project alias (forwards to the maintainer), never a
/// person's own address. Compiled in from `HALO_LYRICS_CONTACT` (env var or
/// `build.env`, see build.rs; a repo secret in release builds), so it isn't
/// in the source. Without it lrc.red is not contacted at all.
const LRCRED_CONTACT: &str = match option_env!("HALO_LYRICS_CONTACT") {
    Some(c) => c,
    None => "",
};

fn lrcred_available() -> bool {
    !LRCRED_CONTACT.is_empty()
}

fn user_agent(contact: Option<&str>) -> String {
    let v = env!("CARGO_PKG_VERSION");
    match contact {
        Some(c) => format!("Halo Music Player/{v} ({APP_URL}; {c})"),
        None => format!("Halo Music Player/{v} ({APP_URL})"),
    }
}

fn agent(ua: &str) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(10))
        .user_agent(ua)
        .build()
}

/// When a source said "slow down" (429 / 503), it isn't asked again until then,
/// so skipping through tracks doesn't hammer it.
fn cooldowns() -> &'static Mutex<HashMap<&'static str, Instant>> {
    static C: OnceLock<Mutex<HashMap<&'static str, Instant>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// One GET. `Ok(None)` for an HTTP error status (no result); `Err` when the
/// source can't be reached or asked us to wait.
fn call(source: &'static str, req: ureq::Request) -> Result<Option<ureq::Response>, String> {
    if let Some(until) = cooldowns().lock().ok().and_then(|c| c.get(source).copied()) {
        if Instant::now() < until {
            return Err(format!("{source} is busy"));
        }
    }
    match req.call() {
        Ok(resp) => Ok(Some(resp)),
        Err(ureq::Error::Status(429 | 503, resp)) => {
            let wait = resp.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(30);
            if let Ok(mut c) = cooldowns().lock() {
                c.insert(source, Instant::now() + Duration::from_secs(wait.clamp(5, 300)));
            }
            Err(format!("{source} is busy"))
        }
        Err(ureq::Error::Status(_, _)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn get_json(source: &'static str, req: ureq::Request) -> Result<Option<Value>, String> {
    Ok(call(source, req)?.and_then(|r| r.into_json::<Value>().ok()))
}

fn get_text(source: &'static str, req: ureq::Request) -> Result<Option<String>, String> {
    Ok(call(source, req)?.and_then(|r| r.into_string().ok()))
}

fn non_empty(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

// ── LRCLIB (lrclib.net, open API, no key; synced + plain) ─────────────────────

#[derive(Debug, Clone, Deserialize)]
struct LrclibTrack {
    #[serde(rename = "trackName")]
    track_name: Option<String>,
    #[serde(rename = "artistName")]
    artist_name: Option<String>,
    duration: Option<f64>,
    #[serde(rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
    #[serde(rename = "plainLyrics")]
    plain_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
}

impl LrclibTrack {
    fn found(self) -> Option<Found> {
        if self.instrumental {
            return None;
        }
        let lyrics = non_empty(self.synced_lyrics.as_deref()).or_else(|| non_empty(self.plain_lyrics.as_deref()))?;
        Some(Found {
            title: self.track_name.unwrap_or_default(),
            artist: self.artist_name.unwrap_or_default(),
            duration_secs: self.duration.map(|d| d.round() as u64),
            lyrics,
        })
    }
}

fn query_lrclib(song: &SongInfo, artist: &str) -> Result<Vec<Found>, String> {
    let agent = agent(&user_agent(None));
    let mut out = Vec::new();
    // 1. Exact lookup (LRCLIB itself allows ±2 s on the duration).
    if !artist.is_empty() && song.duration_secs > 0 {
        let req = agent
            .get("https://lrclib.net/api/get")
            .query("track_name", &song.title)
            .query("artist_name", artist)
            .query("album_name", &song.album)
            .query("duration", &song.duration_secs.to_string());
        if let Some(v) = get_json("lrclib", req)? {
            if let Some(f) = serde_json::from_value::<LrclibTrack>(v).ok().and_then(LrclibTrack::found) {
                out.push(f);
            }
        }
    }
    // 2. Search with the artists, then by title only (songs credited to the
    //    composer); results are checked by `is_match`.
    let mut searches = vec![];
    if !artist.is_empty() {
        searches.push(agent.get("https://lrclib.net/api/search").query("track_name", &song.title).query("artist_name", artist));
    }
    searches.push(agent.get("https://lrclib.net/api/search").query("track_name", &song.title));
    // 3. Free text, for titles the fielded search can't find. Only with a known
    //    length: without it too many other songs would come back.
    let free_text = song.duration_secs > 0;
    for req in searches {
        if let Some(Value::Array(items)) = get_json("lrclib", req)? {
            for v in items.into_iter().take(20) {
                if let Some(f) = serde_json::from_value::<LrclibTrack>(v).ok().and_then(LrclibTrack::found) {
                    out.push(f);
                }
            }
        }
    }
    if out.is_empty() && free_text {
        let q = format!("{} {}", song.title, artist);
        let req = agent.get("https://lrclib.net/api/search").query("q", q.trim());
        if let Some(Value::Array(items)) = get_json("lrclib", req)? {
            out.extend(
                items
                    .into_iter()
                    .take(20)
                    .filter_map(|v| serde_json::from_value::<LrclibTrack>(v).ok().and_then(LrclibTrack::found)),
            );
        }
    }
    Ok(out)
}

// ── lrc.red (open API, no key; Apple Music catalogue by ISRC; synced) ─────────
//
// Terms (lrc.red/api): a User-Agent naming the app with a link and a contact
// address, and a link back to lrc.red wherever its lyrics show (the panel's
// status line, the full-screen player).

#[derive(Debug, Clone, Deserialize)]
struct LrcRedHit {
    isrc: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
    /// Seconds.
    duration: Option<f64>,
}

/// The hits that can be the song (same title and version), the closest length
/// first, at most three.
fn rank_lrcred_hits(song: &SongInfo, hits: Vec<LrcRedHit>) -> Vec<LrcRedHit> {
    let t = norm_title(&song.title);
    let marks = version_marks(&song.title);
    let gap = |h: &LrcRedHit| match h.duration.filter(|d| *d > 0.0) {
        Some(d) if song.duration_secs > 0 => song.duration_secs.abs_diff(d.round() as u64),
        _ => u64::MAX,
    };
    let mut hits: Vec<LrcRedHit> = hits
        .into_iter()
        .filter(|h| {
            h.isrc.chars().all(|c| c.is_ascii_alphanumeric())
                && !h.isrc.is_empty()
                && norm_title(&h.title) == t
                && version_marks(&h.title) == marks
        })
        .collect();
    hits.sort_by_key(|h| gap(h));
    hits.truncate(3);
    hits
}

fn lrcred_search(agent: &ureq::Agent, q: &str) -> Result<Vec<LrcRedHit>, String> {
    let req = agent.get("https://lrc.red/search.json").query("q", q);
    let hits = get_json("lrcred", req)?.map(|v| v["hits"].clone()).unwrap_or(Value::Null);
    Ok(serde_json::from_value(hits).unwrap_or_default())
}

/// Only the timed lines, word tags removed: "[00:35.17]<00:35.17>Munbe …".
fn clean_lrc(text: &str) -> String {
    text.lines()
        .filter_map(|raw| {
            let l = raw.trim();
            let end = l.find(']').filter(|_| l.starts_with('['))?;
            parse_timestamp_ms(&l[1..end])?;
            let content = strip_word_tags(&l[end + 1..]);
            (!content.is_empty()).then(|| format!("{}{content}", &l[..=end]))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn query_lrcred(song: &SongInfo, artist: &str) -> Result<Vec<Found>, String> {
    if !lrcred_available() {
        return Ok(vec![]);
    }
    let agent = agent(&user_agent(Some(LRCRED_CONTACT)));
    let q = format!("{} {}", song.title, artist);
    let mut hits = rank_lrcred_hits(song, lrcred_search(&agent, q.trim())?);
    // The title alone, like LRCLIB's: only with a known length, which is what
    // keeps other artists' songs of the same name out.
    if hits.is_empty() && !artist.is_empty() && song.duration_secs > 0 {
        hits = rank_lrcred_hits(song, lrcred_search(&agent, &song.title)?);
    }
    let mut out = Vec::new();
    for h in hits {
        let req = agent.get(&format!("https://lrc.red/s/{}.lrc", h.isrc));
        let Some(text) = get_text("lrcred", req)? else { continue };
        let lyrics = clean_lrc(&text);
        if lyrics.is_empty() {
            continue;
        }
        out.push(Found { title: h.title, artist: h.artist, duration_secs: h.duration.map(|d| d.round() as u64), lyrics });
    }
    Ok(out)
}

// ── Sources: on / off ─────────────────────────────────────────────────────────

/// A lyrics source as Settings → Lyrics lists it.
#[derive(Debug, Clone, Serialize)]
pub struct LyricsSource {
    pub id: &'static str,
    pub name: &'static str,
    pub enabled: bool,
    /// False when this build can't contact it (lrc.red without a contact address).
    pub available: bool,
}

fn source_pref(id: &str) -> String {
    format!("lyrics.source.{id}")
}

fn source_enabled(db: &Mutex<Connection>, id: &str) -> bool {
    super::ui::get_pref(source_pref(id), db).ok().flatten().as_deref() != Some("false")
}

/// Every source and whether it is switched on (on unless turned off).
pub fn get_sources(db: &Mutex<Connection>) -> Vec<LyricsSource> {
    [("lrclib", "LRCLIB"), ("lrcred", "lrc.red")]
        .into_iter()
        .map(|(id, name)| LyricsSource {
            id,
            name,
            enabled: source_enabled(db, id),
            available: id != "lrcred" || lrcred_available(),
        })
        .collect()
}

pub fn set_source_enabled(db: &Mutex<Connection>, id: String, enabled: bool) -> Result<(), String> {
    if !PROVIDERS.contains(&id.as_str()) {
        return Err(format!("Unknown lyrics source: {id}"));
    }
    super::ui::set_pref(source_pref(&id), enabled.to_string(), db)
}

/// The sources that may be contacted: switched on, and usable in this build.
fn active_sources(db: &Mutex<Connection>) -> Vec<&'static str> {
    PROVIDERS
        .iter()
        .copied()
        .filter(|id| source_enabled(db, id) && (*id != "lrcred" || lrcred_available()))
        .collect()
}

// ── All sources ───────────────────────────────────────────────────────────────

/// Asks the given sources at the same time. `Err` only when none of them
/// could be reached (offline): then nothing is remembered as "not found".
fn query_all(song: &SongInfo, artist: &str, sources: &[&str]) -> Result<Vec<(String, Found)>, String> {
    type Query = fn(&SongInfo, &str) -> Result<Vec<Found>, String>;
    let queries: Vec<(&str, Query)> = sources
        .iter()
        .filter_map(|id| match *id {
            "lrclib" => Some(("lrclib", query_lrclib as Query)),
            "lrcred" => Some(("lrcred", query_lrcred as Query)),
            _ => None,
        })
        .collect();
    let results: Vec<(&str, Result<Vec<Found>, String>)> = std::thread::scope(|s| {
        let handles: Vec<_> = queries
            .iter()
            .map(|(name, q)| {
                let name = *name;
                (name, s.spawn(move || q(song, artist)))
            })
            .collect();
        handles
            .into_iter()
            .map(|(name, h)| (name, h.join().unwrap_or_else(|_| Err(format!("{name}: internal error")))))
            .collect()
    });
    let mut errors = Vec::new();
    let mut found = Vec::new();
    for (name, r) in results {
        match r {
            Ok(v) => found.extend(v.into_iter().map(|f| (name.to_string(), f))),
            Err(e) => errors.push(e),
        }
    }
    if !queries.is_empty() && errors.len() == queries.len() {
        return Err(format!("Couldn't reach the lyrics services ({})", errors[0]));
    }
    // Drop repeats (the same words from two lookups, timestamps aside).
    let mut seen = std::collections::HashSet::new();
    found.retain(|(_, f)| seen.insert((is_synced(&f.lyrics), compact(&make_snippet(&f.lyrics)))));
    Ok(found)
}

// ── Commands ──────────────────────────────────────────────────────────────────

fn mark_searched(db: &Mutex<Connection>, track_id: i64) {
    if let Ok(conn) = db.lock() {
        let _ = conn.execute(
            "UPDATE tracks SET lyrics = '' WHERE id = ?1 AND (lyrics IS NULL OR lyrics = '')",
            [track_id],
        );
    }
}

fn names(conn: &Connection, sql: &str, track_id: i64) -> Vec<String> {
    conn.prepare(sql)
        .and_then(|mut s| s.query_map([track_id], |r| r.get::<_, String>(0))?.collect())
        .unwrap_or_default()
}

/// Title, album, artists / composers (tag order) and duration of a song.
pub fn song_info(db: &Mutex<Connection>, track_id: i64) -> Result<SongInfo, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let (title, album, duration_ms): (Option<String>, Option<String>, Option<i64>) = conn
        .query_row(
            "SELECT title, album_name, duration_ms FROM tracks WHERE id = ?1",
            [track_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| e.to_string())?;
    let artists = names(
        &conn,
        "SELECT a.name FROM track_artists ta JOIN artists a ON a.id = ta.artist_id
         WHERE ta.track_id = ?1 ORDER BY ta.rowid",
        track_id,
    );
    let composers = names(
        &conn,
        "SELECT c.name FROM track_composers tc JOIN composers c ON c.id = tc.composer_id
         WHERE tc.track_id = ?1 ORDER BY tc.rowid",
        track_id,
    );
    Ok(SongInfo {
        title: title.unwrap_or_default(),
        album: album.unwrap_or_default(),
        artists,
        composers,
        duration_secs: duration_ms.unwrap_or(0).max(0) as u64 / 1000,
    })
}

/// Automatic fetch: the best matching result of the switched-on sources, saved
/// to the library with its source. Blocking (network) — run it off the UI thread.
pub fn fetch_lyrics_online(app: Backend, track_id: i64) -> Result<LyricsResult, String> {
    let db = app.state::<Mutex<Connection>>();
    let song = song_info(db, track_id)?;
    if song.title.trim().is_empty() {
        return Ok(LyricsResult { source: "none".into(), synced: false, lines: vec![] });
    }
    let sources = active_sources(db);
    if sources.is_empty() {
        // Nothing was asked, so nothing is remembered as "not found".
        return Ok(LyricsResult { source: "off".into(), synced: false, lines: vec![] });
    }
    let artist = song.query_artists().join(" ");
    let found = query_all(&song, &artist, &sources)?;
    match best_match(&song, &found) {
        Some((provider, f)) => {
            let conn = db.lock().map_err(|e| e.to_string())?;
            conn.execute(
                "UPDATE tracks SET lyrics = ?1 WHERE id = ?2",
                rusqlite::params![with_header(provider, &f.lyrics), track_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(build_result(&f.lyrics, provider))
        }
        None => {
            mark_searched(db, track_id);
            Ok(LyricsResult { source: "not_found".into(), synced: false, lines: vec![] })
        }
    }
}

/// The artist text the manual search starts with: the song's artists in tag
/// order, composers left out — unless nobody else sings: an empty box would
/// look as if the artist were unknown.
pub fn search_artist_text(artists: &[String], composers: &[String]) -> String {
    let singers = search_artists(artists, composers);
    if singers.is_empty() { artists.join(", ") } else { singers.join(", ") }
}

/// Manual search: every result of the switched-on sources for the typed values,
/// matches first (synced before plain), so the user can pick one.
/// Blocking (network) — run it off the UI thread.
pub fn search_lyrics_providers(
    app: Backend,
    track_id: i64,
    title: String,
    artist: String,
    album: String,
) -> Result<Vec<LyricsCandidate>, String> {
    if title.trim().is_empty() {
        return Ok(vec![]);
    }
    let db = app.state::<Mutex<Connection>>();
    let stored = song_info(db, track_id).unwrap_or_default();
    let typed: Vec<String> =
        artist.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    // Check results against what was typed and the song's own credits.
    let mut artists = typed.clone();
    artists.extend(stored.artists.iter().cloned());
    let song = SongInfo {
        title: title.trim().to_string(),
        album: album.trim().to_string(),
        artists,
        composers: stored.composers.clone(),
        duration_secs: stored.duration_secs,
    };
    let sources = active_sources(db);
    if sources.is_empty() {
        return Err("All lyrics sources are switched off. Turn one on in Settings → Lyrics.".into());
    }
    let found = query_all(&song, &typed.join(" "), &sources)?;
    let mut candidates: Vec<LyricsCandidate> = found
        .into_iter()
        .map(|(provider, f)| {
            let matched = is_match(&song, &f);
            let label = match (f.title.is_empty(), f.artist.is_empty()) {
                (false, false) => format!("{} · {}", f.title, f.artist),
                (false, true) => f.title.clone(),
                _ => f.artist.clone(),
            };
            LyricsCandidate {
                synced: is_synced(&f.lyrics),
                matched,
                snippet: make_snippet(&f.lyrics),
                // Saved as picked, with its source (the panel credits it).
                lyrics: with_header(&provider, &f.lyrics),
                provider,
                label,
            }
        })
        .collect();
    candidates.sort_by_key(|c| {
        (!c.matched, !c.synced, provider_rank(&c.provider))
    });
    Ok(candidates)
}

// ── DB / file commands ────────────────────────────────────────────────────────

/// Local lyrics, synced before plain: the library copy (tags / saved), then
/// the `.lrc` file beside the song, for each.
pub fn get_lyrics(app: Backend, track_id: i64) -> Result<LyricsResult, String> {
    let db = app.state::<Mutex<Connection>>();
    let row: Option<(Option<String>, String)> = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT lyrics, file_path FROM tracks WHERE id = ?1",
            [track_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .ok()
    };
    let Some((db_lyrics, file_path)) = row else {
        return Ok(LyricsResult { source: "none".into(), synced: false, lines: vec![] });
    };
    // "" = already searched, nothing found; NULL = never searched
    let already_searched = db_lyrics.as_deref().is_some_and(|s| s.trim().is_empty());
    let lrc_file = std::fs::read_to_string(Path::new(&file_path).with_extension("lrc")).ok();
    Ok(pick_local(db_lyrics.as_deref(), lrc_file.as_deref()).unwrap_or_else(|| LyricsResult {
        source: if already_searched { "not_found" } else { "none" }.into(),
        synced: false,
        lines: vec![],
    }))
}

/// The library copy keeps the source it was fetched from in its first line.
fn pick_local(db: Option<&str>, lrc_file: Option<&str>) -> Option<LyricsResult> {
    let db = db.filter(|s| !s.trim().is_empty()).map(|s| {
        let (source, body) = split_header(s);
        (body, source.unwrap_or("database"))
    });
    let file = lrc_file.filter(|s| !s.trim().is_empty()).map(|s| (s, "lrc_file"));
    let both = [db, file];
    both.iter()
        .flatten()
        .find(|(s, _)| is_synced(s))
        .or_else(|| both.iter().flatten().next())
        .map(|(s, src)| build_result(s, src))
}

pub fn save_lyrics(
    db: &Mutex<Connection>,
    track_id: i64,
    lyrics: String,
) -> Result<(), String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let text: Option<&str> = if lyrics.trim().is_empty() { None } else { Some(&lyrics) };
    conn.execute(
        "UPDATE tracks SET lyrics = ?1 WHERE id = ?2",
        rusqlite::params![text, track_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_being_sung() {
        let at = |ms| line_at([1_000, 5_000, 5_000, 9_000].into_iter(), ms);
        assert_eq!((at(0), at(1_000), at(5_100), at(60_000)), (None, Some(0), Some(2), Some(3)));
    }

    #[test]
    fn lyrics_to_edit() {
        let lines = vec![LyricsLine { time_ms: 61_250, text: "Rain".into() }];
        let l = |source: &str, synced| LyricsResult { source: source.into(), synced, lines: lines.clone() };
        assert_eq!(l("database", true).as_text(), "[01:01.25]Rain");
        assert_eq!(l("database", false).as_text(), "Rain");
        assert_eq!(l("not_found", false).as_text(), "");
    }

    #[test]
    fn parse_timestamp_hundredths() {
        assert_eq!(parse_timestamp_ms("00:12.50"), Some(12_500));
    }

    #[test]
    fn parse_timestamp_milliseconds() {
        assert_eq!(parse_timestamp_ms("01:23.456"), Some(83_456));
    }

    #[test]
    fn parse_lrc_sorts_and_skips_empty() {
        let lrc = "[00:05.00]Second\n[00:01.00]First\n[00:03.00]\n";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "First");
        assert_eq!(lines[0].time_ms, 1_000);
        assert_eq!(lines[1].text, "Second");
    }

    #[test]
    fn is_lrc_detects_format() {
        assert!(is_lrc("[00:01.00]Hello"));
        assert!(!is_lrc("Just plain\nlyrics here"));
    }

    #[test]
    fn make_snippet_strips_timestamps() {
        let lrc = "[00:01.00]First\n[00:02.00]Second\n[00:03.00]Third\n[00:04.00]Fourth\n";
        let s = make_snippet(lrc);
        assert_eq!(s, "First\nSecond\nThird");
    }

    fn v(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn composers_are_left_out_of_queries_in_tag_order() {
        let artists = v(&["Sujatha M", "D. Imman", "S. P. Balasubrahmanyam"]);
        assert_eq!(
            search_artists(&artists, &v(&["D.Imman"])),
            v(&["Sujatha M", "S. P. Balasubrahmanyam"])
        );
        // The composer sings alone: only the title is sent.
        assert!(search_artists(&v(&["D. Imman"]), &v(&["d. imman"])).is_empty());
        assert_eq!(search_artist_text(&v(&["B", "A"]), &[]), "B, A");
        // The search form still names them.
        assert_eq!(search_artist_text(&v(&["Sean Roldan"]), &v(&["Sean Roldan"])), "Sean Roldan");
        assert_eq!(search_artist_text(&v(&["A", "B"]), &v(&["B"])), "A");
    }

    #[test]
    fn titles_ignore_versions_and_punctuation() {
        assert_eq!(norm_title("Verasa Pogayile"), norm_title("verasa pogayile!"));
        assert_eq!(norm_title("Yellow (Remastered 2011)"), norm_title("Yellow"));
        assert_eq!(norm_title("Yellow - Live at Wembley"), norm_title("Yellow"));
        assert_eq!(norm_title("Song feat. Someone"), norm_title("Song"));
        // A " - " that isn't a version stays part of the title.
        assert_ne!(norm_title("Love - Hate"), norm_title("Love"));
        assert_eq!(norm_title("வெரசா போகையில"), compact("வெரசா போகையில"));
    }

    fn song() -> SongInfo {
        SongInfo {
            title: "Verasa Pogayile".into(),
            album: "Jilla".into(),
            artists: v(&["Sujatha M"]),
            composers: v(&["D. Imman"]),
            duration_secs: 257,
        }
    }

    fn found(title: &str, artist: &str, d: Option<u64>, lyrics: &str) -> Found {
        Found { title: title.into(), artist: artist.into(), duration_secs: d, lyrics: lyrics.into() }
    }

    #[test]
    fn matches_need_title_duration_and_a_credit() {
        let s = song();
        // Credited to the composer, spelt differently: still the song.
        assert!(is_match(&s, &found("Verasa Pogayile", "D.Imman - MassTamilan.com", Some(259), "x")));
        assert!(is_match(&s, &found("Verasa Pogayile", "Sujatha M, Someone", Some(255), "x")));
        // Duration off by more than 3 s.
        assert!(!is_match(&s, &found("Verasa Pogayile", "D. Imman", Some(180), "x")));
        // Unknown duration doesn't count against it.
        assert!(is_match(&s, &found("Verasa Pogayile", "D. Imman", None, "x")));
        // Someone else's song of the same name.
        assert!(!is_match(&s, &found("Verasa Pogayile", "Other Band", Some(257), "x")));
        // Another title.
        assert!(!is_match(&s, &found("Pogayile", "D. Imman", Some(257), "x")));
    }

    #[test]
    fn versions_must_agree() {
        let mut s = song();
        s.title = "Yellow".into();
        s.artists = v(&["Coldplay"]);
        s.composers = vec![];
        s.duration_secs = 269;
        assert!(is_match(&s, &found("Yellow", "Coldplay", Some(269), "x")));
        assert!(is_match(&s, &found("Yellow (Remastered 2011)", "Coldplay", Some(268), "x")));
        // Lyrics of another recording are worse than none.
        assert!(!is_match(&s, &found("Yellow (Live)", "Coldplay", Some(269), "x")));
        assert!(!is_match(&s, &found("Yellow - Acoustic", "Coldplay", Some(269), "x")));
        assert!(!is_match(&s, &found("Yellow (Karaoke Version)", "Coldplay", Some(269), "x")));
        s.title = "Yellow (Live)".into();
        assert!(!is_match(&s, &found("Yellow", "Coldplay", Some(269), "x")));
        assert!(is_match(&s, &found("Yellow - Live", "Coldplay", Some(269), "x")));
        // "live" as an ordinary word of the title is the same on both sides.
        s.title = "Live and Let Die".into();
        assert!(is_match(&s, &found("Live and Let Die", "Coldplay", Some(269), "x")));
    }

    #[test]
    fn best_match_prefers_synced_then_closest_then_provider_order() {
        let s = song();
        let all = vec![
            ("lrcred".to_string(), found("Verasa Pogayile", "D. Imman", Some(256), "plain")),
            ("lrcred".to_string(), found("Verasa Pogayile", "D. Imman", Some(255), "[00:01.00]synced, 2 s off")),
            ("lrclib".to_string(), found("Verasa Pogayile", "D. Imman", Some(257), "[00:01.00]synced, exact")),
            ("lrclib".to_string(), found("Verasa Pogayile", "D. Imman", Some(180), "[00:01.00]wrong one")),
            ("lrclib".to_string(), found("Verasa Pogayile", "D. Imman", Some(257), "plain lrclib")),
        ];
        let (p, f) = best_match(&s, &all).unwrap();
        assert_eq!((p.as_str(), f.lyrics.as_str()), ("lrclib", "[00:01.00]synced, exact"));
        // Equally close: LRCLIB first.
        let tie = [
            ("lrcred".to_string(), found("Verasa Pogayile", "D. Imman", Some(257), "[00:01.00]a")),
            ("lrclib".to_string(), found("Verasa Pogayile", "D. Imman", Some(257), "[00:01.00]b")),
        ];
        assert_eq!(best_match(&s, &tie).unwrap().0, "lrclib");
        // Plain only: the closest length still wins.
        let plain = [all[0].clone(), all[4].clone()];
        assert_eq!(best_match(&s, &plain).unwrap().1.duration_secs, Some(257));
        // A result with no length ranks after one that has it.
        let unknown = [
            ("lrclib".to_string(), found("Verasa Pogayile", "D. Imman", None, "[00:01.00]no length")),
            ("lrcred".to_string(), found("Verasa Pogayile", "D. Imman", Some(259), "[00:01.00]3 s off")),
        ];
        assert_eq!(best_match(&s, &unknown).unwrap().0, "lrcred");
    }

    #[test]
    fn word_tags_are_stripped() {
        let lrc = "[ti:Munbe Vaa]\n[length:05:59]\n\n[00:35.17]<00:35.17>Munbe <00:36.04>vaa <00:36.40>en <00:36.86>anbe <00:37.74>vaa <00:38.22>\n[00:38.53]<00:38.53>Oone <00:39.46>vaa";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Munbe vaa en anbe vaa");
        assert_eq!(lines[0].time_ms, 35_170);
        assert_eq!(lines[1].text, "Oone vaa");
        assert_eq!(make_snippet(lrc), "Munbe vaa en anbe vaa\nOone vaa");
        // Not tags: kept.
        assert_eq!(strip_word_tags("a < b and c > d <3 <ok>"), "a < b and c > d <3 <ok>");
        assert_eq!(
            clean_lrc("[ti:x]\n[00:35.17]<00:35.17>Munbe <00:36.04>vaa\n[00:40.00]\n[00:41.00]<00:41.00>"),
            "[00:35.17]Munbe vaa"
        );
    }

    #[test]
    fn lrcred_hits_are_the_song_closest_first() {
        let s = SongInfo { duration_secs: 260, ..song() };
        let hit = |isrc: &str, title: &str, d: Option<f64>| LrcRedHit {
            isrc: isrc.into(),
            title: title.into(),
            artist: "D. Imman".into(),
            duration: d,
        };
        let ranked = rank_lrcred_hits(
            &s,
            vec![
                hit("A", "Verasa Pogayile (Live)", Some(260.0)),
                hit("B", "Verasa Pogayile", Some(250.0)),
                hit("C", "Verasa Pogayile (From \"Jilla\")", Some(259.0)),
                hit("D", "Other Song", Some(260.0)),
                hit("E", "Verasa Pogayile", None),
                hit("../x", "Verasa Pogayile", Some(260.0)),
            ],
        );
        let ids: Vec<&str> = ranked.iter().map(|h| h.isrc.as_str()).collect();
        assert_eq!(ids, ["C", "B", "E"]);
    }

    #[test]
    fn fetched_text_keeps_its_source() {
        let t = with_header("lrcred", "[00:01.00]Hello");
        assert_eq!(split_header(&t), (Some("lrcred"), "[00:01.00]Hello"));
        assert_eq!(split_header("[00:01.00]Hello"), (None, "[00:01.00]Hello"));
        let r = pick_local(Some(&t), None).unwrap();
        assert_eq!((r.source.as_str(), r.synced, r.lines.len()), ("lrcred", true, 1));
        // Plain text after a header is still plain.
        let p = pick_local(Some(&with_header("lrclib", "One\nTwo")), None).unwrap();
        assert_eq!((p.source.as_str(), p.synced, p.lines.len()), ("lrclib", false, 2));
        // Edited / tagged text has no header.
        assert_eq!(pick_local(Some("[00:01.00]Hi"), None).unwrap().source, "database");
    }

    #[test]
    fn local_lyrics_synced_before_plain_library_first() {
        let synced = "[00:01.00]Hello";
        assert_eq!(pick_local(Some("plain"), Some(synced)).unwrap().source, "lrc_file");
        assert_eq!(pick_local(Some(synced), Some("[00:02.00]Other")).unwrap().source, "database");
        assert_eq!(pick_local(Some("plain"), Some("also plain")).unwrap().source, "database");
        assert_eq!(pick_local(Some(""), Some("file plain")).unwrap().source, "lrc_file");
        assert!(pick_local(Some(""), None).is_none());
    }

    #[test]
    fn sources_switch_on_and_off() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        let db = Mutex::new(conn);
        let on = |db: &Mutex<Connection>| get_sources(db).iter().filter(|s| s.enabled).map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(on(&db), ["lrclib", "lrcred"]); // on unless turned off
        set_source_enabled(&db, "lrclib".into(), false).unwrap();
        assert_eq!(on(&db), ["lrcred"]);
        assert!(!active_sources(&db).contains(&"lrclib"));
        set_source_enabled(&db, "lrcred".into(), false).unwrap();
        assert!(active_sources(&db).is_empty()); // nothing is contacted
        set_source_enabled(&db, "lrclib".into(), true).unwrap();
        assert_eq!(active_sources(&db), ["lrclib"]);
        assert!(set_source_enabled(&db, "netease".into(), true).is_err());
        // No sources: no queries, no error.
        assert!(query_all(&song(), "", &[]).unwrap().is_empty());
    }

    /// Hits the real services: `cargo test -p halo-backend live_providers -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_providers() {
        for s in [
            song(),
            SongInfo {
                title: "Yellow".into(),
                album: "Parachutes".into(),
                artists: v(&["Coldplay"]),
                composers: vec![],
                duration_secs: 269,
            },
        ] {
            let artist = s.query_artists().join(" ");
            let found = query_all(&s, &artist, &PROVIDERS).unwrap();
            for (p, f) in &found {
                println!(
                    "{} | {p:7} | {} · {} | {:?}s | synced {} | match {}",
                    s.title, f.title, f.artist, f.duration_secs, is_synced(&f.lyrics), is_match(&s, f)
                );
            }
            let best = best_match(&s, &found).map(|(p, f)| (p.clone(), is_synced(&f.lyrics)));
            println!("{} → best {:?}\n", s.title, best);
            assert!(best.is_some());
        }
    }
}
