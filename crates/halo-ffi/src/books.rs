//! Halo Books: the audiobooks, an app of their own on the phone. The rules are
//! the desktop's (`commands::{audiobooks, book_page, sessions}`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use halo_backend::audio::stretch::{MAX_SPEED, MIN_SPEED};
use halo_backend::audio::PlaybackStatus;
use halo_backend::commands::audiobooks::{self, Book, Chapter, Mode, Progress, Question};
use halo_backend::commands::book_page as page;
use halo_backend::commands::player::{self, FullPlayerState};
use halo_backend::commands::sessions;
use halo_backend::{phone, Backend};

use crate::library::{self, folder, Folder};
use crate::playlists::Choice;
use crate::screens::span;
use crate::sound::Dial;
use crate::{clock, Listener};

// ── Views ────────────────────────────────────────────────────────────────────

/// A book and where it is: the one that plays, or where it would go on.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BookNow {
    pub key: String,
    pub title: String,
    pub cover: Option<String>,
    /// From 0.
    pub chapter: u32,
    /// "Chapter 7: The Ferryman"
    pub chapter_title: String,
    /// In the chapter.
    pub ms: u64,
    pub length_ms: u64,
    pub is_playing: bool,
    /// "42%, 6 h 18 min left"
    pub left: String,
    pub speed: f32,
    /// "1.25× speed"
    pub speed_text: String,
    /// In temporary listening: "Back to file 12".
    pub back: Option<String>,
}

#[derive(Debug, uniffi::Record)]
pub struct BookTile {
    pub key: String,
    pub title: String,
    pub author: String,
    pub cover: Option<String>,
    /// "Finished", "42%, 6 h 18 min left", "9 h 2 min"
    pub about: String,
    /// How much was heard, 0 to 1. `None`: not started.
    pub heard: Option<f32>,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct ChapterRow {
    /// "7"
    pub number: String,
    pub title: String,
    pub length: String,
    pub done: bool,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct MarkRow {
    pub id: i64,
    pub label: String,
    /// "Remove The Ferryman · 12:30"
    pub remove: String,
}

#[derive(Debug, uniffi::Record)]
pub struct BookView {
    pub key: String,
    pub title: String,
    pub cover: Option<String>,
    pub author: String,
    /// "Read by Tom Hale"
    pub narrator: Option<String>,
    /// "The Coast, Book 2"
    pub series: Option<String>,
    pub description: Option<String>,
    pub chapters: Vec<ChapterRow>,
    pub marks: Vec<MarkRow>,
    /// Something was heard: it can be marked as unplayed.
    pub started: bool,
    pub now: BookNow,
}

/// "You are at file 30. Play file 10?"
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct JumpView {
    pub key: String,
    pub file: i64,
    pub at_ms: Option<i64>,
    pub title: String,
    pub text: String,
    pub temporary: String,
    pub temporary_about: String,
    pub regular: String,
    pub regular_about: String,
}

/// The buttons Android's controls get while a book plays.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BookKeys {
    pub key: String,
    pub back_s: u32,
    pub forward_s: u32,
    /// "Back 5 seconds"
    pub back: String,
    pub forward: String,
}

#[derive(Debug, uniffi::Record)]
pub struct BookSettings {
    pub folders: Vec<Folder>,
    pub back: Choice,
    pub forward: Choice,
    pub rewind: Choice,
    pub speed: Dial,
}

#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum BookTime {
    Back,
    Forward,
    Rewind,
}

impl BookTime {
    /// Its setting, and the seconds to choose from.
    fn all(self) -> (&'static str, &'static [i64]) {
        match self {
            BookTime::Back => (audiobooks::SKIP_BACK_PREF, &[3, 5, 10, 15, 30, 45, 60]),
            BookTime::Forward => (audiobooks::SKIP_FORWARD_PREF, &[3, 5, 10, 15, 30, 45, 60, 90]),
            BookTime::Rewind => (audiobooks::REWIND_PREF, &[0, 3, 5, 10, 15]),
        }
    }

    fn choice(self, now: i64) -> Choice {
        let all = self.all().1;
        let name = |s: &i64| if *s == 0 { "Off".into() } else { format!("{s} seconds") };
        // (A number from elsewhere shows as the nearest one.)
        let chosen = (0..all.len()).min_by_key(|i| (all[*i] - now).abs()).unwrap_or(0) as u32;
        Choice { options: all.iter().map(name).collect(), chosen }
    }
}

// ── What was read ────────────────────────────────────────────────────────────

/// The parts of a book that don't move while it plays: the position comes four
/// times a second, its files are not read again for that.
struct Read {
    book: Book,
    files: Arc<Vec<(i64, i64)>>,
    chapters: Arc<Vec<Chapter>>,
    progress: HashMap<i64, Progress>,
}

#[derive(Default)]
struct Kept {
    /// The last few.
    books: Vec<Arc<Read>>,
    /// Those from before: only how far they are heard is read again.
    heard_on: Vec<Arc<Read>>,
    /// Counts what was forgotten: what was being read meanwhile isn't kept.
    round: u64,
    /// The book to go on with, once looked up.
    last: Option<Option<String>>,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { books: Vec::new(), heard_on: Vec::new(), round: 0, last: None });

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// The library changed.
pub fn forget() {
    let mut k = kept();
    *k = Kept { round: k.round + 1, ..Kept::default() };
}

/// A book's progress changed: its files and chapters are the same.
pub fn heard_on() {
    let mut k = kept();
    let mut old = std::mem::take(&mut k.books);
    old.extend(std::mem::take(&mut k.heard_on).into_iter().filter(|o| old.iter().all(|b| b.book.key != o.book.key)).collect::<Vec<_>>());
    old.truncate(3);
    *k = Kept { round: k.round + 1, heard_on: old, ..Kept::default() };
}

fn read(key: &str, app: &Backend) -> Result<Arc<Read>, String> {
    let (round, old) = {
        let k = kept();
        let find = |all: &[Arc<Read>]| all.iter().find(|r| r.book.key == key).cloned();
        if let Some(r) = find(&k.books) {
            return Ok(r);
        }
        (k.round, find(&k.heard_on))
    };
    let db = app.db();
    let book = audiobooks::get_book(key, db)?.ok_or("This book isn’t in your library.")?;
    let (files, chapters) = match old {
        Some(r) => (Arc::clone(&r.files), Arc::clone(&r.chapters)),
        None => (
            Arc::new(audiobooks::get_book_tracks(key.into(), db)?.iter().map(|t| (t.id, t.duration_ms.unwrap_or(0))).collect()),
            Arc::new(audiobooks::get_book_chapters(key.into(), db)?),
        ),
    };
    let fresh = Arc::new(Read { book, files, chapters, progress: audiobooks::get_book_progress(key.into(), db)? });
    let mut k = kept();
    if k.round != round {
        return Ok(fresh);
    }
    let books = &mut k.books;
    books.retain(|b| b.book.key != key);
    books.push(Arc::clone(&fresh));
    if books.len() > 3 {
        books.remove(0);
    }
    Ok(fresh)
}

// ── Where a book is ──────────────────────────────────────────────────────────

struct Place {
    file: i64,
    ms: i64,
    /// It is the player's: loaded, playing or paused.
    loaded: bool,
    playing: bool,
    temporary: bool,
}

fn place(r: &Read, s: &FullPlayerState) -> Place {
    if s.book.as_ref() == Some(&r.book.key) {
        if let Some(file) = s.player.track_id.filter(|id| r.files.iter().any(|f| f.0 == *id)) {
            return Place {
                file,
                ms: s.player.position_ms as i64,
                loaded: true,
                playing: s.player.status == PlaybackStatus::Playing,
                temporary: s.temporary,
            };
        }
    }
    let ids: Vec<i64> = r.files.iter().map(|f| f.0).collect();
    let (i, ms) = audiobooks::resume_point(&ids, &r.progress, r.book.resume_track_id, None, 0);
    Place { file: ids.get(i).copied().unwrap_or(0), ms, loaded: false, playing: false, temporary: false }
}

/// "Chapter 7: The Ferryman", or the title alone when it says so itself.
fn chapter_title(number: usize, title: &str) -> String {
    let title = title.trim();
    let first = title.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_lowercase();
    let says = ["chapter", "part", "episode", "ep", "book", "prologue", "epilogue", "introduction", "intro", "kapitel", "chapitre"].contains(&first.as_str())
        || title.chars().any(|c| c.is_ascii_digit());
    match (title.is_empty(), says) {
        (true, _) => format!("Chapter {number}"),
        (_, true) => title.into(),
        _ => format!("Chapter {number}: {title}"),
    }
}

fn left(heard: i64, total: i64) -> String {
    match heard {
        h if h <= 0 => span(total),
        h if h >= total => "Finished".into(),
        h => format!("{}%, {} left", page::percent(h, total), span(total - h)),
    }
}

/// "1.25×"
#[uniffi::export]
pub fn speed_text(speed: f32) -> String {
    let text = format!("{speed:.2}");
    format!("{}×", text.trim_end_matches('0').trim_end_matches('.'))
}

/// The next of the round speeds.
#[uniffi::export]
pub fn speed_step(speed: f32, faster: bool) -> f32 {
    page::speed_step(speed, faster)
}

fn live(p: &Place) -> Option<(i64, i64)> {
    (p.loaded && !p.temporary).then_some((p.file, p.ms))
}

fn show(r: &Read, p: &Place, speed: f32) -> BookNow {
    let i = audiobooks::chapter_at(&r.chapters, p.file, p.ms).unwrap_or(0);
    let (title, start, end) = r.chapters.get(i).map_or(("", 0, 0), |c| (c.title.as_str(), c.start_ms, c.end_ms));
    let heard = page::listened_now(r.files.iter().copied(), &r.progress, live(p));
    let back = || page::back_to_place(r.files.iter().position(|f| Some(f.0) == r.book.resume_track_id));
    BookNow {
        key: r.book.key.clone(),
        title: r.book.title.clone(),
        cover: r.book.album_art_path.clone(),
        chapter: i as u32,
        chapter_title: chapter_title(i + 1, title),
        ms: (p.ms - start).clamp(0, (end - start).max(0)) as u64,
        length_ms: (end - start).max(0) as u64,
        is_playing: p.playing,
        left: left(heard, r.book.duration_ms),
        speed,
        speed_text: format!("{} speed", speed_text(speed)),
        back: p.temporary.then(back),
    }
}

fn state(app: &Backend) -> Result<FullPlayerState, String> {
    player::get_player_state(app.clone())
}

fn speed_of(key: &str, s: &FullPlayerState, p: &Place, app: &Backend) -> Result<f32, String> {
    if p.loaded { Ok(s.player.speed) } else { audiobooks::get_book_speed(key.into(), app.db()) }
}

/// What the bar of Halo Books shows: the book that plays, or the last one.
pub fn now(s: &FullPlayerState, app: &Backend) -> Result<Option<BookNow>, String> {
    let key = match &s.book {
        Some(key) => key.clone(),
        None => {
            let known = kept().last.clone();
            let last = match known {
                Some(last) => last,
                None => {
                    let last = sessions::get_sessions(app)?.book.map(|b| b.key);
                    kept().last = Some(last.clone());
                    last
                }
            };
            match last {
                Some(key) => key,
                None => return Ok(None),
            }
        }
    };
    let r = read(&key, app)?;
    let p = place(&r, s);
    Ok(Some(show(&r, &p, speed_of(&key, s, &p, app)?)))
}

/// Android's controls for the book that plays: a chapter is what a song is there.
pub fn keys(key: &str, app: &Backend) -> Result<BookKeys, String> {
    let set = audiobooks::get_settings(app.db())?;
    let (b, f) = (set.skip_back_s, set.skip_forward_s);
    Ok(BookKeys { key: key.into(), back_s: b as u32, forward_s: f as u32, back: format!("Back {b} seconds"), forward: format!("Forward {f} seconds") })
}

// ── Pages ────────────────────────────────────────────────────────────────────

/// Every book, or those with all the words of `text` in title, people or series.
pub fn list(text: &str, app: &Backend) -> Result<Vec<BookTile>, String> {
    let words: Vec<String> = text.to_lowercase().split_whitespace().map(String::from).collect();
    let found = |b: &Book| {
        let all = [&b.title, &b.author].into_iter().chain(&b.narrator).chain(&b.series).map(|s| s.to_lowercase()).collect::<Vec<_>>().join("\n");
        words.iter().all(|w| all.contains(w))
    };
    let tile = |b: Book| BookTile {
        about: left(b.listened_ms, b.duration_ms),
        heard: (b.listened_ms > 0).then(|| (b.listened_ms as f32 / b.duration_ms.max(1) as f32).min(1.0)),
        key: b.key,
        title: b.title,
        author: b.author,
        cover: b.album_art_path,
    };
    Ok(audiobooks::get_books(app.db())?.into_iter().filter(found).map(tile).collect())
}

pub fn view(key: &str, app: &Backend) -> Result<BookView, String> {
    let s = state(app)?;
    let r = read(key, app)?;
    let p = place(&r, &s);
    let now = show(&r, &p, speed_of(key, &s, &p, app)?);
    let row = |(i, c): (usize, &Chapter)| ChapterRow {
        number: (i + 1).to_string(),
        title: if c.title.trim().is_empty() { format!("Chapter {}", i + 1) } else { c.title.clone() },
        length: clock((c.end_ms - c.start_ms).max(0) as u64),
        done: page::chapter_done(&r.chapters, i, &r.progress, live(&p)),
    };
    let mark = |m: audiobooks::Bookmark| {
        let label = if m.label.is_empty() { clock(m.position_ms.max(0) as u64) } else { m.label };
        MarkRow { id: m.id, remove: format!("Remove {label}"), label }
    };
    Ok(BookView {
        chapters: r.chapters.iter().enumerate().map(row).collect(),
        marks: audiobooks::get_bookmarks(key.into(), app.db())?.into_iter().map(mark).collect(),
        started: page::listened_now(r.files.iter().copied(), &r.progress, live(&p)) > 0,
        key: r.book.key.clone(),
        title: r.book.title.clone(),
        cover: r.book.album_art_path.clone(),
        author: r.book.author.clone(),
        narrator: r.book.narrator.as_ref().map(|n| format!("Read by {n}")),
        series: page::series(&r.book),
        description: r.book.description.clone(),
        now,
    })
}

pub fn settings(app: &Backend) -> Result<BookSettings, String> {
    let s = audiobooks::get_settings(app.db())?;
    Ok(BookSettings {
        folders: s.folders.iter().map(|f| folder(f)).collect(),
        back: BookTime::Back.choice(s.skip_back_s),
        forward: BookTime::Forward.choice(s.skip_forward_s),
        rewind: BookTime::Rewind.choice(s.rewind_s),
        speed: speed_dial(s.default_speed),
    })
}

/// 0.5× to 3×, in hundredths.
fn speed_dial(at: f32) -> Dial {
    Dial { at, min: MIN_SPEED, max: MAX_SPEED, step: 0.01 }
}

#[uniffi::export]
pub fn speed_range(at: f32) -> Dial {
    speed_dial(at)
}

/// Folders to choose from: those with songs that aren't chosen yet.
pub fn other_folders(app: &Backend) -> Result<Vec<Folder>, String> {
    Ok(library::not_in(&audiobooks::get_settings(app.db())?.folders))
}

// ── What the buttons do ──────────────────────────────────────────────────────

#[derive(Debug, uniffi::Enum)]
pub enum BookAction {
    /// Goes on with it, or pauses it.
    Toggle { key: String },
    /// The chapter after or before; the last place in it.
    Step { key: String, forward: bool },
    /// The seconds from the settings.
    Skip { key: String, forward: bool },
    /// In the chapter it is in.
    Seek { key: String, ms: u64 },
    /// From 0. May ask first ([`JumpView`]).
    PlayChapter { key: String, chapter: u32 },
    PlayMark { key: String, id: i64 },
    /// The answer: `regular`: the progress moves there.
    Jump { to: JumpView, regular: bool },
    /// Ends temporary listening.
    BackToPlace { key: String },
    Mark { key: String },
    Unmark { id: i64 },
    SetSpeed { key: String, speed: f32 },
    Unplayed { key: String },
    /// Halo Books is there, or not.
    Turn { on: bool },
    /// "Not now"
    Decline,
    AddFolder { path: String },
    RemoveFolder { path: String },
    /// `option`: of the [`Choice`].
    SetTime { time: BookTime, option: u32 },
    SetFirstSpeed { speed: f32 },
}

/// Where the book is now; playing it from there when it isn't the player's yet.
fn at(key: &str, app: &Backend) -> Result<(Arc<Read>, Place), String> {
    let r = read(key, app)?;
    let p = place(&r, &state(app)?);
    Ok((r, p))
}

fn go(key: String, file: i64, ms: i64, app: &Backend) -> Result<(), String> {
    audiobooks::play_book(app.clone(), key, Some(file), Some(ms), Mode::Progress)
}

fn ask_or_play(key: String, file: i64, at_ms: Option<i64>, app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    if let Some(q) = audiobooks::play_or_ask(app, key, file, at_ms)? {
        listener.ask(jump(&q));
    }
    Ok(())
}

fn jump(q: &Question) -> JumpView {
    let t = page::jump_texts(q);
    JumpView {
        key: q.key.clone(),
        file: q.track_id,
        at_ms: q.at_ms,
        title: t.title.into(),
        text: t.text,
        temporary: t.temporary.into(),
        temporary_about: t.temporary_about,
        regular: t.regular.into(),
        regular_about: t.regular_about,
    }
}

/// `scan`: looks in the folders for new songs, aside.
pub fn act(app: &Backend, action: BookAction, listener: &Arc<dyn Listener>, scan: impl Fn() -> Result<(), String>) -> Result<(), String> {
    match action {
        BookAction::Toggle { key } => {
            // (Nothing of the book is read before: the tap is meant for now.)
            let s = state(app)?;
            match s.player.status {
                _ if s.book.as_ref() != Some(&key) || s.player.track_id.is_none() => audiobooks::play_book(app.clone(), key, None, None, Mode::Progress),
                PlaybackStatus::Playing => phone::pause(app),
                _ => phone::play(app),
            }
        }
        BookAction::Step { key, forward } => {
            if !at(&key, app)?.1.loaded {
                audiobooks::play_book(app.clone(), key, None, None, Mode::Progress)?;
            }
            if forward { player::next_track(app.clone()) } else { player::previous_track(app.clone()) }
        }
        BookAction::Skip { key, forward } => {
            let (r, p) = at(&key, app)?;
            let set = audiobooks::get_settings(app.db())?;
            let by = if forward { set.skip_forward_s } else { -set.skip_back_s } * 1000;
            let length = r.files.iter().find(|f| f.0 == p.file).map_or(i64::MAX, |f| f.1);
            let to = page::skip_target(p.ms, by, length);
            if p.loaded { player::seek_to(app.clone(), to as u64) } else { go(key, p.file, to, app) }
        }
        BookAction::Seek { key, ms } => {
            let (r, p) = at(&key, app)?;
            let start = audiobooks::chapter_at(&r.chapters, p.file, p.ms).map_or(0, |i| r.chapters[i].start_ms);
            let to = start + ms as i64;
            if p.loaded { player::seek_to(app.clone(), to as u64) } else { go(key, p.file, to, app) }
        }
        BookAction::PlayChapter { key, chapter } => {
            let r = read(&key, app)?;
            let i = chapter as usize;
            let file = r.chapters.get(i).ok_or("No such chapter")?.track_id;
            ask_or_play(key, file, page::chapter_start(&r.chapters, i), app, listener)
        }
        BookAction::PlayMark { key, id } => {
            let mark = audiobooks::get_bookmarks(key.clone(), app.db())?.into_iter().find(|m| m.id == id).ok_or("No such bookmark")?;
            ask_or_play(key, mark.track_id, Some(mark.position_ms), app, listener)
        }
        BookAction::Jump { to, regular } => {
            let mode = if regular { Mode::Progress } else { Mode::Temporary };
            audiobooks::play_book(app.clone(), to.key, Some(to.file), to.at_ms, mode)
        }
        BookAction::BackToPlace { key } => audiobooks::play_book(app.clone(), key, None, None, Mode::Progress),
        BookAction::Mark { key } => {
            let (r, p) = at(&key, app)?;
            audiobooks::add_bookmark(p.file, p.ms, page::bookmark_label(&r.chapters, p.file, p.ms), app.db())?;
            listener.done("Bookmark added".into());
            changed(app, listener)
        }
        BookAction::Unmark { id } => {
            audiobooks::delete_bookmark(id, app.db())?;
            changed(app, listener)
        }
        BookAction::SetSpeed { key, speed } => {
            // (Many while the slider moves: nothing that was read changes.)
            audiobooks::set_book_speed(app, key, page::round_speed(speed))?;
            listener.books(audiobooks::get_settings(app.db())?.enabled);
            player::emit_state(app);
            Ok(())
        }
        BookAction::Unplayed { key } => {
            audiobooks::reset_book(key, app.db())?;
            listener.done("Marked as unplayed".into());
            changed(app, listener)
        }
        BookAction::Turn { on } => {
            audiobooks::set_enabled(app, on)?;
            phone::answer_offer(app)?;
            changed(app, listener)?;
            listener.library();
            if phone::add_books_folder(app)? { scan() } else { Ok(()) }
        }
        BookAction::Decline => phone::answer_offer(app).map(|()| listener.library()),
        BookAction::AddFolder { path } => {
            let mut folders = audiobooks::get_settings(app.db())?.folders;
            folders.push(path);
            audiobooks::set_folders(app, folders)?;
            changed(app, listener)?;
            scan()
        }
        BookAction::RemoveFolder { path } => {
            let mut folders = audiobooks::get_settings(app.db())?.folders;
            folders.retain(|f| *f != path);
            audiobooks::set_folders(app, folders)?;
            changed(app, listener)
        }
        BookAction::SetTime { time, option } => {
            let (key, all) = time.all();
            audiobooks::set_seconds(key, *all.get(option as usize).ok_or("No such time")?, app.db())?;
            changed(app, listener)
        }
        BookAction::SetFirstSpeed { speed } => {
            audiobooks::set_default_speed(page::round_speed(speed), app.db())?;
            changed(app, listener)
        }
    }
}

fn changed(app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    forget();
    listener.books(audiobooks::get_settings(app.db())?.enabled);
    player::emit_state(app);
    Ok(())
}

/// The app's icon was opened by `package`. Was that the phone itself, for what
/// plays? OnePlus' and Oppo's island opens the first icon, whatever the
/// notification says (HAZARDS). `None`: Android doesn't say who.
#[uniffi::export]
pub fn opened_for_playing(package: Option<String>) -> bool {
    let Some(p) = package else { return true };
    // These open what the user picked.
    if ["launcher", "sidebar", "search"].iter().any(|w| p.contains(w)) {
        return false;
    }
    p == "android" || p.contains(".systemui") || ["com.oplus.", "com.coloros.", "com.oneplus."].iter().any(|w| p.starts_with(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_of(finished: bool) -> Read {
        let ch = |track_id, start_ms, end_ms, title: &str| Chapter { track_id, start_ms, end_ms, title: title.into() };
        Read {
            book: Book {
                key: "/b/Salt".into(), title: "The Salt Road".into(), author: "Ada Wren".into(), album_art_path: None, tracks: 2,
                duration_ms: 10_000_000, listened_ms: 0, finished_tracks: 0, last_listened_at: None, resume_track_id: Some(1),
                narrator: None, series: None, series_part: None, description: None,
            },
            files: Arc::new(vec![(1, 6_000_000), (2, 4_000_000)]),
            chapters: Arc::new(vec![ch(1, 0, 2_000_000, "Lamplight"), ch(1, 2_000_000, 6_000_000, "The Ferryman"), ch(2, 0, 4_000_000, "Part 3")]),
            progress: HashMap::from([(1, Progress { position_ms: 3_000_000, finished })]),
        }
    }

    #[test]
    fn a_book_at_its_place() {
        let r = read_of(false);
        let p = Place { file: 1, ms: 3_000_000, loaded: false, playing: false, temporary: false };
        let n = show(&r, &p, 1.25);
        assert_eq!((n.chapter, n.chapter_title.as_str(), n.ms, n.length_ms), (1, "Chapter 2: The Ferryman", 1_000_000, 4_000_000));
        assert_eq!((n.left.as_str(), n.speed_text.as_str(), n.back), ("30%, 1 h 57 min left", "1.25× speed", None));
        // Playing on counts at once; elsewhere for a moment doesn't.
        let p = Place { file: 2, ms: 1_000_000, loaded: true, playing: true, temporary: false };
        assert_eq!(show(&r, &p, 1.0).left, "40%, 1 h 40 min left");
        let n = show(&r, &Place { temporary: true, ..p }, 1.0);
        assert_eq!((n.left.as_str(), n.back.as_deref()), ("30%, 1 h 57 min left", Some("Back to file 1")));
    }

    #[test]
    fn chapter_names_say_chapter_once() {
        let names = [(7, "The Ferryman"), (2, "Chapter 2"), (3, "03 - Brine"), (1, "Prologue"), (4, " ")].map(|(n, t)| chapter_title(n, t));
        assert_eq!(names, ["Chapter 7: The Ferryman", "Chapter 2", "03 - Brine", "Prologue", "Chapter 4"]);
    }

    #[test]
    fn texts() {
        assert_eq!([1.0, 1.25, 0.5, 1.1, 3.0].map(speed_text), ["1×", "1.25×", "0.5×", "1.1×", "3×"]);
        assert_eq!([(0, 3_600_000), (3_600_000, 3_600_000), (1_800_000, 3_600_000)].map(|(h, t)| left(h, t)), ["1 h", "Finished", "50%, 30 min left"]);
        let c = BookTime::Rewind.choice(5);
        assert_eq!((c.options[0].as_str(), c.options[c.chosen as usize].as_str()), ("Off", "5 seconds"));
        assert_eq!(BookTime::Back.choice(20).chosen, 3, "the nearest");
    }

    #[test]
    fn who_opens_what_plays() {
        let by = |p: &str| opened_for_playing(Some(p.into()));
        for p in ["com.android.systemui", "com.oplus.systemui.plugins", "com.oplus.cloud", "android"] {
            assert!(by(p), "{p}");
        }
        assert!(opened_for_playing(None));
        for p in ["com.android.launcher", "net.oneplus.launcher", "com.oplus.launcher", "com.coloros.smartsidebar", "com.google.android.googlequicksearchbox", "com.android.vending"] {
            assert!(!by(p), "{p}");
        }
    }
}
