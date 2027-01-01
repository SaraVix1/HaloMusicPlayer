//! Lyrics on the phone: what the song has, looking online, choosing others.

use halo_backend::commands::lyrics::{self, LyricsResult};
use halo_backend::Backend;

use crate::playlists::Empty;
use crate::screens::people;
use crate::title;

#[derive(Debug, uniffi::Record)]
pub struct LyricLine {
    pub start_ms: u64,
    pub text: String,
}

#[derive(Debug, uniffi::Record)]
pub struct LyricsView {
    pub song: i64,
    pub title: String,
    pub about: String,
    pub cover: Option<String>,
    pub lines: Vec<LyricLine>,
    /// The lines follow the song.
    pub synced: bool,
    /// "Synced, from LRCLIB"
    pub source: String,
    /// A site to name and link to.
    pub credit: Option<Credit>,
    /// Nothing here, and never looked for: ask [`crate::Halo::find_lyrics`],
    /// with this text shown meanwhile.
    pub looking: Option<String>,
    pub empty: Option<Empty>,
    /// Looking again may help.
    pub again: bool,
    /// All sources are switched off.
    pub off: bool,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Credit {
    pub name: String,
    pub link: String,
}

/// What to search other lyrics with.
#[derive(Debug, uniffi::Record)]
pub struct LyricsQuery {
    pub title: String,
    pub artist: String,
    pub album: String,
}

#[derive(Debug, uniffi::Record)]
pub struct LyricsHit {
    pub title: String,
    /// "Fits this song, Synced, LRCLIB"
    pub about: String,
    pub start: String,
    pub text: String,
}

#[derive(Debug, uniffi::Record)]
pub struct LyricsHits {
    pub hits: Vec<LyricsHit>,
    pub empty: Option<Empty>,
}

#[derive(Debug, uniffi::Record)]
pub struct SourceView {
    pub id: String,
    pub name: String,
    pub about: String,
    pub on: bool,
    /// Not without its key in this build.
    pub available: bool,
}

fn from(source: &str) -> &str {
    match source {
        "database" => "saved with the song",
        "lrc_file" => "from the .lrc file",
        "lrclib" => "from LRCLIB",
        "lrcred" => "from lrc.red",
        other => other,
    }
}

fn empty(title: &str, about: &str) -> Option<Empty> {
    Some(Empty { title: title.into(), about: about.into() })
}

fn view(song: i64, found: Result<LyricsResult, String>, app: &Backend) -> Result<LyricsView, String> {
    let t = halo_backend::commands::library::get_track(song, app.db())?;
    let mut v = LyricsView {
        song,
        title: title(t.title, &t.file_path),
        about: people(&t.artists),
        cover: t.album_art_path,
        lines: vec![],
        synced: false,
        source: String::new(),
        credit: None,
        looking: None,
        empty: None,
        again: false,
        off: false,
    };
    match found {
        Ok(l) if l.found() => {
            v.synced = l.synced;
            v.source = format!("{}, {}", if l.synced { "Synced" } else { "Not synced" }, from(&l.source));
            v.credit = (l.source == "lrcred").then(|| Credit { name: "lrc.red".into(), link: lyrics::LRCRED_URL.into() });
            v.lines = l.lines.into_iter().map(|l| LyricLine { start_ms: l.time_ms, text: l.text }).collect();
        }
        Ok(l) if l.never_searched() => v.looking = Some("Looking for lyrics…".into()),
        Ok(l) if l.source == "off" => {
            v.off = true;
            v.empty = empty("No lyrics", "Online lyrics sources are switched off.");
        }
        Ok(_) => v.empty = empty("No lyrics found", "Search with other words, or write them yourself."),
        Err(_) => {
            v.again = true;
            v.empty = empty("Can’t look for lyrics", "The lyrics services can’t be reached. Check the internet connection.");
        }
    }
    Ok(v)
}

/// What the phone has; asks nobody.
pub fn local(song: i64, app: &Backend) -> Result<LyricsView, String> {
    view(song, lyrics::get_lyrics(app.clone(), song), app)
}

/// Looks online, and keeps what it finds. Slow.
pub fn online(song: i64, app: &Backend) -> Result<LyricsView, String> {
    let mut v = view(song, lyrics::fetch_lyrics_online(app.clone(), song), app)?;
    // (A song without a title can't be looked for.)
    if v.looking.take().is_some() {
        v.empty = empty("No lyrics found", "Search with other words, or write them yourself.");
    }
    Ok(v)
}

pub fn query(song: i64, app: &Backend) -> Result<LyricsQuery, String> {
    let s = lyrics::song_info(app.db(), song)?;
    Ok(LyricsQuery { artist: lyrics::search_artist_text(&s.artists, &s.composers), title: s.title, album: s.album })
}

pub fn search(song: i64, q: LyricsQuery, app: &Backend) -> Result<LyricsHits, String> {
    if q.title.trim().is_empty() {
        return Err("Type the song’s title first.".into());
    }
    let found = lyrics::search_lyrics_providers(app.clone(), song, q.title, q.artist, q.album)?;
    let hit = |c: lyrics::LyricsCandidate| {
        let parts = [c.matched.then_some("Fits this song"), Some(if c.synced { "Synced" } else { "Not synced" }), Some(lyrics::provider_label(&c.provider))];
        LyricsHit {
            about: parts.into_iter().flatten().collect::<Vec<_>>().join(", "),
            title: c.label,
            start: c.snippet,
            text: c.lyrics,
        }
    };
    let hits: Vec<LyricsHit> = found.into_iter().map(hit).collect();
    let empty = if hits.is_empty() { empty("Nothing found", "Try other words, or leave the album out.") } else { None };
    Ok(LyricsHits { hits, empty })
}

pub fn sources(app: &Backend) -> Vec<SourceView> {
    let source = |s: lyrics::LyricsSource| SourceView {
        id: s.id.into(),
        name: s.name.into(),
        about: if s.available { lyrics::source_about(s.id) } else { "Not in this build" }.into(),
        on: s.enabled && s.available,
        available: s.available,
    };
    lyrics::get_sources(app.db()).into_iter().map(source).collect()
}

/// The line being sung at `ms`, of lines that start at `starts`.
#[uniffi::export]
pub fn lyric_line(starts: Vec<u64>, ms: u64) -> Option<u32> {
    lyrics::line_at(starts.into_iter(), ms).map(|i| i as u32)
}
