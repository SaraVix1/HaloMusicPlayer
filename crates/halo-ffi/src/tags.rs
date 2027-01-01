//! "Edit tags" for a song, an album or a book, and the tools for its cover.
//! The rules are the desktop's (`halo_backend::commands::tag_form`).
//!
//! Kotlin keeps what is typed as one list of texts, in the form's order: the
//! fields, then each song's number and title.

use std::time::{Duration, Instant};

use halo_backend::commands::metadata_editor as art;
use halo_backend::commands::tag_editor::{self as te, Field, Kind};
use halo_backend::commands::tag_form::{self, Form, Target};
use halo_backend::Backend;

use crate::files::{plain, Job};
use crate::playlists::Empty;
use crate::screens::plural;

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum TagTarget {
    Song { id: i64 },
    Album { name: String },
    /// An audiobook, by its key.
    Book { key: String },
}

#[derive(Debug, uniffi::Record)]
pub struct TagField {
    pub label: String,
    pub hint: String,
    pub digits: bool,
    /// Short: two of them fit beside each other.
    pub short: bool,
    /// Several lines.
    pub long: bool,
}

#[derive(Debug, uniffi::Record)]
pub struct TagForm {
    pub title: String,
    pub cover: Option<String>,
    /// "For the album “Roja”"
    pub cover_about: String,
    pub fields: Vec<TagField>,
    /// "Songs (12)"; empty: just one song.
    pub songs_title: String,
    pub songs: u32,
    pub number_label: String,
    pub title_label: String,
    /// What the fields, then each song's number and title show at first.
    pub texts: Vec<String>,
    /// The songs: to be given back, so that a new album name doesn't lose them.
    pub ids: Vec<i64>,
    /// "Undo last edit (12 files)"
    pub undo: Option<String>,
    pub batch: Option<i64>,
    /// A file that can't be read.
    pub problem: Option<String>,
    /// To look for a cover with.
    pub artist: String,
    pub album: String,
}

#[derive(Debug, uniffi::Record)]
pub struct CoverHits {
    pub hits: Vec<CoverHit>,
    /// Shown when there are none, and why.
    pub empty: Empty,
}

#[derive(Debug, uniffi::Record)]
pub struct CoverHit {
    pub title: String,
    /// "A. R. Rahman · 1992"
    pub about: String,
    /// A small picture, already here.
    pub small: String,
    /// The large one's address.
    pub link: String,
}

/// The part of a picture to keep, each from 0 to 1.
#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct Cut {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

fn read(target: TagTarget, ids: Vec<i64>, app: &Backend) -> Result<Form, String> {
    let mut form = Form::new(match target {
        TagTarget::Song { id } => Target::Song(id),
        TagTarget::Album { name } => Target::Album(name.trim().to_string()),
        TagTarget::Book { key } => Target::Book(key),
    });
    form.ids = ids;
    form.read(app)
}

pub fn form(target: TagTarget, ids: Vec<i64>, app: &Backend) -> Result<TagForm, String> {
    Ok(view(&read(target, ids, app)?))
}

fn view(f: &Form) -> TagForm {
    let (artist, album) = f.search_words();
    TagForm {
        title: f.title().into(),
        cover: f.tracks.iter().find_map(|t| t.art_path.clone()),
        cover_about: f.cover_label().map(|l| format!("For {l}")).unwrap_or_default(),
        fields: f
            .rows
            .iter()
            .map(|(field, row)| TagField {
                label: tag_form::label(*field, f.books).into(),
                hint: if row.mixed { "They differ. Type to change all" } else { "" }.into(),
                digits: field.kind() == Kind::Number,
                short: field.kind() == Kind::Number || *field == Field::SeriesPart,
                long: *field == Field::Description,
            })
            .collect(),
        songs_title: if f.songs.is_empty() { String::new() } else { format!("{} ({})", if f.books { "Chapters" } else { "Songs" }, f.songs.len()) },
        songs: f.songs.len() as u32,
        number_label: tag_form::label(Field::Track, f.books).into(),
        title_label: tag_form::label(Field::Title, f.books).into(),
        texts: f.texts(),
        ids: f.ids.clone(),
        undo: f.last_batch.as_ref().map(|b| format!("Undo last edit ({})", plural(b.files, "file", "files"))),
        batch: f.last_batch.as_ref().map(|b| b.batch_id),
        problem: f.problem().map(|p| plain(&p)),
        artist,
        album,
    }
}

/// Would saving `now` change what was there at the `start`?
#[uniffi::export]
pub fn tags_changed(start: Vec<String>, now: Vec<String>) -> bool {
    start.len() != now.len() || start.iter().zip(&now).any(|(a, b)| a.trim() != b.trim())
}

pub(crate) fn plan(target: TagTarget, ids: Vec<i64>, texts: &[String], cover: Option<String>, app: &Backend) -> Result<Job, String> {
    let mut form = read(target, ids, app)?;
    form.set_texts(texts)?;
    let mut changes = form.plan()?;
    if let Some(cover) = cover {
        changes = te::merge(changes, te::cover_changes(app, &form.tracks, &cover)?);
    }
    Ok(Job::Save(changes))
}

pub(crate) fn undo(batch: i64, app: &Backend) -> Result<Job, String> {
    let changes = te::batch_changes(&*app.db().lock().map_err(|e| e.to_string())?, batch)?;
    Ok(Job::Undo(batch, changes))
}

// ── The cover ─────────────────────────────────────────────────────────────────

/// The picture in the song's own file.
pub fn own_cover(song: i64, app: &Backend) -> Result<String, String> {
    art::extract_track_art(song, app.clone(), app.db()).map_err(|_| "There is no cover in the song’s file.".into())
}

pub fn from_link(link: &str, app: &Backend) -> Result<String, String> {
    let link = link.trim();
    if !(link.starts_with("http://") || link.starts_with("https://")) || link.contains(char::is_whitespace) {
        return Err("A web address starts with https://".into());
    }
    art::fetch_art_from_url(link.into(), app.clone()).map_err(|_| "No picture came from there. Check the address and your connection.".into())
}

/// So long the small pictures may take.
const SLOW: Duration = Duration::from_secs(4);

/// Covers for an album, with their small pictures.
pub fn search(artist: String, album: String, app: &Backend) -> CoverHits {
    let empty = |title: &str, about: &str| Empty { title: title.into(), about: about.into() };
    if artist.trim().is_empty() && album.trim().is_empty() {
        return CoverHits { hits: Vec::new(), empty: empty("What to look for?", "Type the artist, the album or both.") };
    }
    let Ok(found) = art::search_cover_art(artist, album) else {
        return CoverHits { hits: Vec::new(), empty: empty("No answer", "Check your connection, or try again in a moment.") };
    };
    // (Many releases have no picture: those stay out.)
    let (tx, rx) = std::sync::mpsc::channel();
    for (i, s) in found.iter().enumerate() {
        let (url, app, tx) = (s.thumbnail_url.clone(), app.clone(), tx.clone());
        std::thread::spawn(move || tx.send((i, art::fetch_art_from_url(url, app).ok())));
    }
    drop(tx);
    let mut small = vec![None; found.len()];
    let start = Instant::now();
    loop {
        // Once there is something to choose from, slow ones aren't waited for.
        let left = if small.iter().any(Option::is_some) { SLOW.saturating_sub(start.elapsed()) } else { Duration::from_secs(15) };
        match rx.recv_timeout(left) {
            Ok((i, picture)) => small[i] = picture,
            Err(_) => break,
        }
    }
    let hit = |(s, small): (art::CoverSuggestion, Option<String>)| {
        let about = s.artist.into_iter().chain(s.date).collect::<Vec<_>>().join(" · ");
        Some(CoverHit { title: s.title, about, small: small?, link: s.full_url })
    };
    let hits = found.into_iter().zip(small).filter_map(hit).collect();
    CoverHits { hits, empty: empty("No covers found", "Try other words, or a picture from this phone.") }
}

/// The large picture of a hit: of the sizes there are, the nearest above what
/// a cover keeps.
pub fn large(link: &str, app: &Backend) -> Result<String, String> {
    // (The Cover Art Archive has sizes of its own; other links name theirs.)
    let sizes: &[&str] = if link.contains("//coverartarchive.org/") { &["-1200", "", "-500"] } else { &[""] };
    sizes
        .iter()
        .find_map(|size| art::fetch_art_from_url(format!("{link}{size}"), app.clone()).ok())
        .ok_or_else(|| "This picture didn’t come. Try another one.".into())
}

/// The cover to save: a part of the picture, or all of it.
pub fn cut(picture: String, part: Option<Cut>, app: &Backend) -> Result<String, String> {
    art::cut_art(picture, part.map(|c| [c.left, c.top, c.width, c.height]), app.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_are_no_change() {
        let t = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(!tags_changed(t(&["Roja", ""]), t(&["Roja ", " "])));
        assert!(tags_changed(t(&["Roja", ""]), t(&["Roja", "1992"])));
    }

    #[test]
    fn only_web_addresses() {
        let dir = std::env::temp_dir().join(format!("halo-ffi-tags-{}", std::process::id()));
        let app = Backend::start_with(halo_backend::AppPaths { data_dir: dir.join("d"), cache_dir: dir.join("c") });
        // (No sound card on some test machines.)
        let Ok(app) = app else { return };
        assert!(from_link("file:///etc/passwd", &app).is_err());
        assert!(from_link("hello world", &app).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
