//! Audiobooks: the books page (Continue listening + a grid of books), a book's
//! page (details and chapters) and the audiobook player view.
//!
//! The data comes from `halo_backend::commands::audiobooks`; a book is the
//! audiobook tracks of one album, played as the queue, each file a chapter.

use std::collections::HashMap;

use halo_backend::audio::stretch::{MAX_SPEED, MIN_SPEED};
use halo_backend::commands::audiobooks::{self, Book, Bookmark, Chapter, Mode, Progress, Question, Settings};
use halo_backend::commands::library::Track;
use iced::widget::{button, column, container, row, slider, text, Space};
use iced::{Alignment, Element, Length, Padding, Task};

use super::common::{self, GridSpec};
use super::library::{coll_grid, Coll};
use super::Msg;
use crate::app::{bg, Halo, Message, PlayerCmd};
use crate::format::{duration, plural};
use crate::icons::{icon, Icon};
use crate::route::{Route, SettingsTab};
use crate::theme::{self, a, t};
use crate::ui::{art_sized, muted, progress};
use crate::widgets::{line, surface};

const BOOKS: GridSpec = GridSpec {
    min_item_width: 160.0,
    row_height: 262.0,
    gap: 24.0,
    px: 24.0,
    padding_top: 0.0,
    padding_bottom: 24.0,
};

// ── State ─────────────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct AbState {
    /// Master switch and options; `None` until read (startup).
    pub settings: Option<Settings>,
    /// A scan was started from Settings → Audiobooks (show its progress there).
    pub scanned: bool,
    pub books: Coll<Book>,
    /// The book whose page is open.
    pub detail: Option<Detail>,
    /// Scroll its list to the playing chapter once it has loaded.
    pub reveal: bool,
}

pub struct Detail {
    pub key: String,
    pub loading: bool,
    pub error: Option<String>,
    pub tracks: Vec<Track>,
    pub progress: HashMap<i64, Progress>,
    /// Chapters in play order (the chapter marks of an `.m4b`, else one per file).
    pub chapters: Vec<Chapter>,
    pub bookmarks: Vec<Bookmark>,
    pub speed: f32,
    /// The description is shown in full.
    pub desc_open: bool,
}

/// What a book's page needs, loaded in one go.
#[derive(Debug, Clone)]
pub struct DetailData {
    pub tracks: Vec<Track>,
    pub progress: HashMap<i64, Progress>,
    pub chapters: Vec<Chapter>,
    pub bookmarks: Vec<Bookmark>,
    pub speed: f32,
}

impl AbState {
    pub fn enabled(&self) -> bool {
        self.settings.as_ref().map(|s| s.enabled).unwrap_or(true)
    }

    pub fn skip_back_s(&self) -> i64 {
        self.settings.as_ref().map(|s| s.skip_back_s).unwrap_or(audiobooks::DEFAULT_SKIP_BACK_S)
    }

    pub fn skip_forward_s(&self) -> i64 {
        self.settings.as_ref().map(|s| s.skip_forward_s).unwrap_or(audiobooks::DEFAULT_SKIP_FORWARD_S)
    }
}

#[derive(Debug, Clone)]
pub enum AMsg {
    BooksLoaded(Result<Vec<Book>, String>),
    DetailLoaded(String, Result<DetailData, String>),
    /// Play a book from where you stopped (or from this file) and open its page.
    Play(String, Option<i64>),
    Played(Result<(), String>),
    /// A file was picked: it plays, or the question to ask first.
    Asked(Result<Option<Question>, String>),
    /// The answer to the question.
    Jump(Question, Mode),
    /// "Mark as unplayed".
    Unplayed(String),
    UnplayedDone(String, Result<(), String>),
    /// Back (false) / forward (true) by the configured seconds.
    Skip(bool),
    /// Play a book at a place: (book, file, position in ms) — chapters and bookmarks.
    PlayAt(String, i64, i64),
    SetSpeed(String, f32),
    SpeedSet(Result<f32, String>),
    AddBookmark(String),
    DeleteBookmark(String, i64),
    /// Open the book's page at the playing chapter (the now-playing bar).
    Reveal(String),
    /// Show the whole description / only its first line.
    ToggleDescription,
    /// A bookmark was added / removed: reload the book's data.
    BookmarksChanged(String, Result<(), String>),
}

pub fn am(m: AMsg) -> Message {
    Message::Page(Msg::Audiobooks(m))
}

// ── Loading ───────────────────────────────────────────────────────────────────

/// Startup: read the master switch (sidebar entry) and options.
pub fn load_settings(backend: &halo_backend::Backend) -> Option<Settings> {
    audiobooks::get_settings(backend.db()).ok()
}

pub fn load_books(app: &mut Halo) -> Task<Message> {
    let st = &mut app.pages.audiobooks;
    if !st.books.loaded {
        st.books.loading = true;
    }
    bg(&app.backend, |b| audiobooks::get_books(b.db()), |r| am(AMsg::BooksLoaded(r)))
}

pub fn load_detail(app: &mut Halo, key: &str) -> Task<Message> {
    let st = &mut app.pages.audiobooks;
    if st.detail.as_ref().map(|d| d.key.as_str()) != Some(key) {
        st.detail = Some(Detail {
            key: key.to_string(),
            loading: true,
            error: None,
            tracks: vec![],
            progress: HashMap::new(),
            chapters: vec![],
            bookmarks: vec![],
            speed: audiobooks::DEFAULT_SPEED,
            desc_open: false,
        });
    }
    let k = key.to_string();
    bg(
        &app.backend,
        {
            let k = k.clone();
            move |b| {
                let db = b.db();
                Ok(DetailData {
                    tracks: audiobooks::get_book_tracks(k.clone(), db)?,
                    progress: audiobooks::get_book_progress(k.clone(), db)?,
                    chapters: audiobooks::get_book_chapters(k.clone(), db)?,
                    bookmarks: audiobooks::get_bookmarks(k.clone(), db)?,
                    speed: audiobooks::get_book_speed(k, db)?,
                })
            }
        },
        move |r| am(AMsg::DetailLoaded(k.clone(), r)),
    )
}

/// Go to a book's page, unless it is open already.
fn open_book(app: &mut Halo, key: &str) -> Task<Message> {
    if matches!(app.route(), Route::Audiobook(k) if k == key) {
        Task::none()
    } else {
        app.update(Message::Navigate(Route::Audiobook(key.to_string())))
    }
}

/// Play a book's file and open its page.
fn play(app: &mut Halo, key: String, from: Option<i64>, at_ms: Option<i64>, mode: Mode) -> Task<Message> {
    let open = open_book(app, &key);
    let play = bg(&app.backend, move |b| audiobooks::play_book(b, key, from, at_ms, mode), |r| am(AMsg::Played(r)));
    Task::batch([open, play])
}

/// A file, chapter or bookmark was picked: play it, or ask when it is a jump.
fn pick(app: &mut Halo, key: String, track: i64, at_ms: Option<i64>) -> Task<Message> {
    let open = open_book(app, &key);
    let play = bg(&app.backend, move |b| audiobooks::play_or_ask(&b, key, track, at_ms), |r| am(AMsg::Asked(r)));
    Task::batch([open, play])
}

/// The progress moved: reload what an open audiobook page shows.
pub fn on_progress(app: &mut Halo) -> Task<Message> {
    match app.route().clone() {
        Route::Audiobooks => load_books(app),
        Route::Audiobook(k) => Task::batch([load_books(app), load_detail(app, &k)]),
        _ => Task::none(),
    }
}

/// After "reveal": scroll the open book's list to the playing chapter.
fn reveal_playing(app: &mut Halo, key: &str) -> Task<Message> {
    let st = &mut app.pages.audiobooks;
    let Some(d) = st.detail.as_ref().filter(|d| st.reveal && d.key == key && !d.loading) else {
        return Task::none();
    };
    st.reveal = false;
    let Some(id) = app.player.current_track.as_ref().map(|t| t.track_id) else { return Task::none() };
    let Some(ch) = audiobooks::chapter_at(&d.chapters, id, app.player.player.position_ms as i64) else { return Task::none() };
    let Some(index) = lines(d).iter().position(|l| *l == Line::Chapter(ch)) else { return Task::none() };
    let scroll_key = app.route().scroll_key();
    let viewport = app.pages.scroll.viewport(&scroll_key).unwrap_or(400.0);
    let y = reveal_offset(index, viewport);
    app.pages.scroll.set(scroll_key.clone(), y, viewport);
    iced::widget::operation::scroll_to(
        iced::widget::Id::from(scroll_key),
        iced::widget::scrollable::AbsoluteOffset { x: None, y: Some(y) },
    )
}

/// The playing file changed: reload an open book page's progress.
pub fn on_track_changed(app: &mut Halo) -> Task<Message> {
    match app.route().clone() {
        Route::Audiobook(_) => on_progress(app),
        _ => Task::none(),
    }
}

pub fn on_enter(app: &mut Halo) -> Task<Message> {
    match app.route().clone() {
        Route::Audiobooks => load_books(app),
        Route::Audiobook(k) => Task::batch([load_books(app), load_detail(app, &k)]),
        _ => Task::none(),
    }
}

pub fn update(app: &mut Halo, m: AMsg) -> Task<Message> {
    match m {
        AMsg::BooksLoaded(r) => {
            app.pages.audiobooks.books.set(r);
            Task::none()
        }
        AMsg::DetailLoaded(key, r) => {
            if let Some(d) = app.pages.audiobooks.detail.as_mut().filter(|d| d.key == key) {
                d.loading = false;
                match r {
                    Ok(data) => {
                        d.tracks = data.tracks;
                        d.progress = data.progress;
                        d.chapters = data.chapters;
                        d.bookmarks = data.bookmarks;
                        d.speed = data.speed;
                        d.error = None;
                    }
                    Err(e) => d.error = Some(e),
                }
            }
            reveal_playing(app, &key)
        }
        AMsg::ToggleDescription => {
            if let Some(d) = app.pages.audiobooks.detail.as_mut() {
                d.desc_open = !d.desc_open;
            }
            Task::none()
        }
        AMsg::Reveal(key) => {
            app.pages.audiobooks.reveal = true;
            if matches!(app.route(), Route::Audiobook(k) if *k == key) {
                load_detail(app, &key)
            } else {
                app.update(Message::Navigate(Route::Audiobook(key)))
            }
        }
        AMsg::Play(key, None) => play(app, key, None, None, Mode::Progress),
        AMsg::Play(key, Some(track)) => pick(app, key, track, None),
        AMsg::PlayAt(key, track, ms) => pick(app, key, track, Some(ms)),
        AMsg::Jump(q, mode) => {
            app.pages.dialog = None;
            play(app, q.key, Some(q.track_id), q.at_ms, mode)
        }
        AMsg::Asked(r) => {
            match r {
                Ok(None) => {}
                Ok(Some(q)) => app.pages.dialog = Some(super::dialogs::Dialog::BookJump(q)),
                Err(e) => return Task::done(Message::Error(e)),
            }
            Task::none()
        }
        AMsg::Played(r) => match r {
            Ok(()) => Task::none(),
            Err(e) => Task::done(Message::Error(e)),
        },
        AMsg::Unplayed(key) => {
            let k = key.clone();
            bg(&app.backend, move |b| audiobooks::reset_book(k, b.db()), move |r| am(AMsg::UnplayedDone(key.clone(), r)))
        }
        AMsg::UnplayedDone(key, r) => match r {
            Ok(()) => Task::batch([load_books(app), load_detail(app, &key)]),
            Err(e) => Task::done(Message::Error(e)),
        },
        AMsg::SetSpeed(key, speed) => {
            if let Some(d) = app.pages.audiobooks.detail.as_mut().filter(|d| d.key == key) {
                d.speed = speed;
            }
            // The playing book: heard and shown at once (a quick second click builds on it).
            if app.player.current_track.as_ref().and_then(|t| t.book_key.as_deref()) == Some(key.as_str()) {
                app.player.player.speed = speed;
                app.backend.player().set_speed(speed);
            }
            bg(&app.backend, move |b| audiobooks::set_book_speed(&b, key, speed), |r| am(AMsg::SpeedSet(r)))
        }
        AMsg::SpeedSet(r) => match r {
            Ok(_) => Task::none(),
            Err(e) => Task::done(Message::Error(e)),
        },
        AMsg::AddBookmark(key) => {
            let Some(id) = current_track_id(app) else { return Task::none() };
            let pos = app.player.player.position_ms as i64;
            let label = app
                .pages
                .audiobooks
                .detail
                .as_ref()
                .map(|d| bookmark_label(&d.chapters, id, pos))
                .unwrap_or_default();
            let k = key.clone();
            bg(
                &app.backend,
                move |b| audiobooks::add_bookmark(id, pos, label, b.db()).map(|_| ()),
                move |r| am(AMsg::BookmarksChanged(k.clone(), r)),
            )
        }
        AMsg::DeleteBookmark(key, id) => {
            let k = key.clone();
            bg(&app.backend, move |b| audiobooks::delete_bookmark(id, b.db()), move |r| am(AMsg::BookmarksChanged(k.clone(), r)))
        }
        AMsg::BookmarksChanged(key, r) => match r {
            Ok(()) => load_detail(app, &key),
            Err(e) => Task::done(Message::Error(e)),
        },
        AMsg::Skip(forward) => {
            let pos = app.player.player.position_ms as i64;
            let dur = app.player.player.duration_ms.unwrap_or(i64::MAX as u64) as i64;
            let secs = if forward { app.pages.audiobooks.skip_forward_s() } else { -app.pages.audiobooks.skip_back_s() };
            let target = skip_target(pos, secs * 1000, dur);
            app.update(Message::Player(PlayerCmd::Seek(target as u64)))
        }
    }
}

/// `pos + delta` kept inside the file.
pub fn skip_target(pos_ms: i64, delta_ms: i64, duration_ms: i64) -> i64 {
    (pos_ms + delta_ms).clamp(0, duration_ms.max(0))
}

/// "Chapter title · 12:30" — the default name of a new bookmark.
pub fn bookmark_label(chapters: &[Chapter], track_id: i64, pos_ms: i64) -> String {
    let title = audiobooks::chapter_at(chapters, track_id, pos_ms).map(|i| chapters[i].title.clone());
    let at = duration(Some(pos_ms));
    match title {
        Some(t) if !t.is_empty() => format!("{t} · {at}"),
        _ => at,
    }
}

// ── Text helpers ──────────────────────────────────────────────────────────────

/// "5h 20m", "42m", "30s".
pub fn hm(ms: i64) -> String {
    let secs = (ms.max(0) / 1000) as u64;
    let (h, m) = (secs / 3600, (secs % 3600) / 60);
    match (h, m) {
        (0, 0) => format!("{secs}s"),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// A thin progress bar on a muted track.
fn bar<'a>(fraction: f32, height: f32) -> Element<'a, Message> {
    container(progress(fraction, height, t().primary, height / 2.0))
        .width(Length::Fill)
        .style(theme::muted_box(0.8, height / 2.0))
        .into()
}

fn fraction(listened: i64, total: i64) -> f32 {
    if total > 0 {
        (listened as f32 / total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn progress_line(b: &Book) -> String {
    if b.listened_ms <= 0 {
        hm(b.duration_ms)
    } else if b.listened_ms >= b.duration_ms && b.duration_ms > 0 {
        "Finished".to_string()
    } else {
        format!("{} left", hm(b.duration_ms - b.listened_ms))
    }
}

/// "42% completed · 5h 20m left", at the top of the book's page.
fn completed_line(listened: i64, total: i64) -> String {
    if listened >= total {
        return "100% completed".into();
    }
    format!("{}% completed · {} left", (listened * 100 / total.max(1)).clamp(0, 99), hm(total - listened))
}

/// Time listened in a book, with the playing file (`live`: track, position) at
/// its position right now: progress is only saved every few seconds.
fn listened_now(files: impl Iterator<Item = (i64, i64)>, progress: &HashMap<i64, Progress>, live: Option<(i64, i64)>) -> i64 {
    files
        .map(|(id, duration)| match (progress.get(&id), live) {
            (Some(p), _) if p.finished => duration,
            (_, Some((cur, pos))) if cur == id => pos.min(duration),
            (Some(p), _) => p.position_ms.min(duration),
            (None, _) => 0,
        })
        .sum()
}

// ── Books page ────────────────────────────────────────────────────────────────

pub fn books_view(app: &Halo) -> Element<'_, Message> {
    let st = &app.pages.audiobooks;
    if !st.enabled() {
        return common::empty_state(
            Icon::BookHeadphones,
            "Audiobooks are turned off",
            "Turn them on in Settings → Audiobooks.",
            Some(("Audiobook settings", Message::Navigate(Route::Settings(Some(SettingsTab::Audiobooks))))),
        );
    }
    let header = container(common::header(
        "Audiobooks",
        if st.books.items.is_empty() { Space::new().into() } else { common::count(st.books.items.len(), "book", "books") },
    ))
    .padding(Padding::from([24.0, 24.0]).bottom(16.0));

    let mut page = column![header].height(Length::Fill);
    if let Some(b) = continue_candidate(&st.books.items) {
        page = page.push(container(continue_card(b)).padding(Padding::from([0.0, 24.0]).bottom(8.0)));
    }
    let empty = common::empty_state(
        Icon::BookHeadphones,
        "No audiobooks yet",
        "Songs tagged Audiobook or Spoken Word, .m4b files, or songs in a folder you choose in Settings → Audiobooks.",
        Some(("Audiobook settings", Message::Navigate(Route::Settings(Some(SettingsTab::Audiobooks))))),
    );
    page.push(coll_grid(&st.books, empty, BOOKS, app.route().scroll_key(), &app.pages.scroll, Some(16.0), |b: &Book, w| {
        book_card(b, w.min(196.0))
    }))
    .into()
}

/// The book to offer under "Continue listening": the most recently listened
/// one that isn't finished (`get_books` sorts by last listened).
fn continue_candidate(books: &[Book]) -> Option<&Book> {
    books
        .iter()
        .find(|b| b.last_listened_at.is_some() && b.listened_ms > 0 && b.listened_ms < b.duration_ms)
}

fn book_cover<'a>(b: &Book, side: f32, radius: f32) -> Element<'a, Message> {
    art_sized(b.album_art_path.as_deref(), Length::Fixed(side), Length::Fixed(side), side, radius)
}

fn continue_card(b: &Book) -> Element<'_, Message> {
    let k = t();
    let body = column![
        text("Continue listening").size(theme::SMALL).color(k.primary).font(theme::MEDIUM),
        line(b.title.clone()).size(theme::BODY).font(theme::SEMIBOLD).width(Length::Fill),
        line(b.author.clone()).size(theme::SMALL).color(k.muted_fg).width(Length::Fill),
        Space::new().height(Length::Fill),
        row![
            bar(fraction(b.listened_ms, b.duration_ms), 4.0),
            muted(progress_line(b), theme::SMALL),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(2)
    .height(Length::Fill)
    .width(Length::Fill);
    let resume = button(row![icon(Icon::Play, 14.0), text("Resume").size(theme::BODY).font(theme::MEDIUM)].spacing(8).align_y(Alignment::Center))
        .padding(Padding::from([8.0, 16.0]))
        .style(theme::btn_primary)
        .on_press(am(AMsg::Play(b.key.clone(), None)));
    let inner = row![book_cover(b, 96.0, theme::R_MD), body, resume].spacing(16).align_y(Alignment::Center).height(96);
    surface(inner)
        .width(Length::Fill)
        .padding(theme::CARD_PAD)
        .on_press(Message::Navigate(Route::Audiobook(b.key.clone())))
        .interaction(iced::mouse::Interaction::Pointer)
        .style(|s| theme::card(s.hovered))
        .into()
}

fn book_card(b: &Book, side: f32) -> Element<'_, Message> {
    let k = t();
    let cover = art_sized(b.album_art_path.as_deref(), Length::Fill, Length::Fill, 160.0, theme::R_LG);
    let art_box = container(cover).width(Length::Fill).height((side - 2.0 * theme::CARD_PAD).max(0.0));
    let bar: Element<'_, Message> = if b.listened_ms > 0 {
        bar(fraction(b.listened_ms, b.duration_ms), 3.0)
    } else {
        Space::new().height(3).into()
    };
    let content = column![
        art_box,
        column![
            line(b.title.clone()).size(theme::BODY).font(theme::MEDIUM).width(Length::Fill),
            line(if b.author.is_empty() { plural(b.tracks, "chapter", "chapters") } else { b.author.clone() })
                .size(theme::SMALL)
                .color(k.muted_fg)
                .width(Length::Fill),
            line(progress_line(b)).size(theme::SMALL).color(a(k.muted_fg, 0.8)).width(Length::Fill),
        ],
        bar,
    ]
    .spacing(6);
    surface(content)
        .width(Length::Fill)
        .padding(theme::CARD_PAD)
        .on_press(Message::Navigate(Route::Audiobook(b.key.clone())))
        .interaction(iced::mouse::Interaction::Pointer)
        .style(|s| theme::card(s.hovered))
        .into()
}

// ── A book's page ─────────────────────────────────────────────────────────────

fn book_of<'a>(app: &'a Halo, key: &str) -> Option<&'a Book> {
    app.pages.audiobooks.books.items.iter().find(|b| b.key == key)
}

fn current_track_id(app: &Halo) -> Option<i64> {
    app.player.current_track.as_ref().map(|t| t.track_id)
}

/// Height of a row in a book's list (bookmarks and chapters).
const ROW_H: f32 = 36.0;

/// A row of a book's list.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Line {
    Heading(&'static str),
    Bookmark(usize),
    Chapter(usize),
}

/// Bookmarks first (there are few), then the chapters (hidden for a single one).
fn lines(d: &Detail) -> Vec<Line> {
    let mut v = Vec::new();
    if !d.bookmarks.is_empty() {
        v.push(Line::Heading("Bookmarks"));
        v.extend((0..d.bookmarks.len()).map(Line::Bookmark));
    }
    if d.chapters.len() > 1 {
        v.push(Line::Heading("Chapters"));
        v.extend((0..d.chapters.len()).map(Line::Chapter));
    }
    v
}

/// The scroll offset that puts row `index` a third of the way down the view.
fn reveal_offset(index: usize, viewport: f32) -> f32 {
    (index as f32 * ROW_H - viewport / 3.0).max(0.0)
}

/// Is the playing file part of this book?
fn plays_book(app: &Halo, d: Option<&Detail>) -> bool {
    d.zip(current_track_id(app)).is_some_and(|(d, id)| d.tracks.iter().any(|t| t.id == id))
}

pub fn book_view<'a>(app: &'a Halo, key: &'a str) -> Element<'a, Message> {
    let k = t();
    let st = &app.pages.audiobooks;
    let Some(book) = book_of(app, key) else {
        return container(if st.books.loaded { common::note("This book isn't in your library.") } else { common::note("Loading…") })
            .padding(24)
            .into();
    };
    let d = st.detail.as_ref().filter(|d| d.key == key);
    let playing = plays_book(app, d);

    let mut meta = column![line(book.title.clone()).size(theme::TITLE).font(theme::SEMIBOLD)].spacing(4);
    if let Some(credits) = credits(book) {
        meta = meta.push(line(credits).size(theme::BODY).color(k.muted_fg));
    }
    let chapter_count = d.filter(|d| !d.chapters.is_empty()).map(|d| d.chapters.len() as i64).unwrap_or(book.tracks);
    // While it plays: where you are (the controls are in the now-playing bar).
    let now = playing
        .then(|| {
            d.zip(current_track_id(app)).and_then(|(d, id)| {
                let i = audiobooks::chapter_at(&d.chapters, id, app.player.player.position_ms as i64)?;
                Some(format!("Chapter {} of {} · {}", i + 1, d.chapters.len(), d.chapters[i].title))
            })
        })
        .flatten();
    let summary = now.unwrap_or_else(|| format!("{} · {}", plural(chapter_count, "chapter", "chapters"), hm(book.duration_ms)));
    let summary = match series(book) {
        Some(s) => format!("{s} · {summary}"),
        None => summary,
    };
    let summary = if playing && app.player.temporary { format!("Temporary listening · {summary}") } else { summary };
    meta = meta.push(line(summary).size(theme::SMALL).color(k.muted_fg)).push(Space::new().height(Length::Fill));
    let live = if playing && !app.player.temporary { current_track_id(app).map(|id| (id, app.player.player.position_ms as i64)) } else { None };
    let listened = d.filter(|d| !d.tracks.is_empty()).map_or(book.listened_ms, |d| {
        listened_now(d.tracks.iter().map(|t| (t.id, t.duration_ms.unwrap_or(0))), &d.progress, live)
    });
    if book.listened_ms > 0 {
        meta = meta.push(
            row![
                container(bar(fraction(listened, book.duration_ms), 4.0)).width(240),
                muted(completed_line(listened, book.duration_ms), theme::SMALL),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
    }
    let label = |ic: Icon, s: &'static str| row![icon(ic, 14.0), text(s).size(theme::BODY).font(theme::MEDIUM)].spacing(8).align_y(Alignment::Center);
    let temporary = playing && app.player.temporary;
    let first = if temporary {
        let at = d.and_then(|d| d.tracks.iter().position(|t| Some(t.id) == book.resume_track_id));
        let back = at.map_or_else(|| "Back to my place".to_string(), |i| format!("Back to file {}", i + 1));
        button(row![icon(Icon::RotateCcw, 14.0), text(back).size(theme::BODY).font(theme::MEDIUM)].spacing(8).align_y(Alignment::Center))
            .padding(Padding::from([8.0, 16.0]))
            .style(theme::btn_primary)
            .on_press(am(AMsg::Play(book.key.clone(), None)))
    } else if playing {
        button(label(Icon::BookmarkPlus, "Add bookmark"))
            .padding(Padding::from([8.0, 16.0]))
            .style(theme::btn_outline)
            .on_press(am(AMsg::AddBookmark(book.key.clone())))
    } else {
        button(label(Icon::Play, if book.listened_ms > 0 { "Resume" } else { "Play" }))
            .padding(Padding::from([8.0, 16.0]))
            .style(theme::btn_primary)
            .on_press(am(AMsg::Play(book.key.clone(), None)))
    };
    let mut buttons = row![first].spacing(12);
    if book.listened_ms > 0 {
        buttons = buttons.push(
            button(text("Mark as unplayed").size(theme::BODY).font(theme::MEDIUM))
                .padding(Padding::from([8.0, 16.0]))
                .style(theme::btn_outline)
                .on_press(am(AMsg::Unplayed(book.key.clone()))),
        );
    }
    buttons = buttons.push(
        button(label(Icon::Pencil, "Edit tags"))
            .padding(Padding::from([8.0, 16.0]))
            .style(theme::btn_outline)
            .on_press(Message::TagEditor(crate::components::tag_editor::Msg::OpenBook(book.key.clone()))),
    );
    meta = meta.push(Space::new().height(12)).push(buttons);
    let head = row![book_cover(book, 168.0, theme::R_LG), meta.width(Length::Fill).height(168)]
        .spacing(24)
        .padding(Padding::from([24.0, 24.0]).bottom(12.0));
    let head: Element<'_, Message> = match book.description.as_deref() {
        Some(desc) => column![head, description(desc, d.is_some_and(|d| d.desc_open))].into(),
        None => head.into(),
    };

    let list: Element<'_, Message> = match d {
        None => container(common::note("Loading…")).padding([0, 24]).into(),
        Some(d) if d.error.is_some() => container(common::error_text(d.error.as_deref().unwrap_or_default())).padding([0, 24]).into(),
        Some(d) if d.loading && d.chapters.is_empty() => container(common::note("Loading…")).padding([0, 24]).into(),
        Some(d) => {
            let rows = lines(d);
            let key = key.to_string();
            common::vlist(app.route().scroll_key(), &app.pages.scroll, rows.len(), ROW_H, 24.0, move |i| {
                let r = match rows[i] {
                    Line::Heading(h) => container(text(h).size(theme::BODY).font(theme::SEMIBOLD))
                        .height(Length::Fill)
                        .padding(Padding::ZERO.left(8.0).bottom(4.0))
                        .align_y(Alignment::End)
                        .into(),
                    Line::Bookmark(b) => bookmark_row(d, &key, b),
                    Line::Chapter(c) => chapter_row(app, d, &key, c),
                };
                container(r).padding([0, 24]).height(Length::Fill).into()
            })
        }
    };
    column![head, list].into()
}

/// "by Author · read by Narrator" (either may be missing).
fn credits(book: &Book) -> Option<String> {
    let by = Some(book.author.as_str()).filter(|s| !s.is_empty()).map(|a| format!("by {a}"));
    let read = book.narrator.as_deref().map(|n| format!("read by {n}"));
    match (by, read) {
        (Some(a), Some(n)) => Some(format!("{a} · {n}")),
        (a, n) => a.or(n),
    }
}

/// "Series, Book 2" / "Series" / "Book 2".
fn series(book: &Book) -> Option<String> {
    let part = book.series_part.as_deref().map(|p| format!("Book {p}"));
    match (book.series.as_deref(), part) {
        (Some(s), Some(p)) => Some(format!("{s}, {p}")),
        (Some(s), None) => Some(s.to_string()),
        (None, p) => p,
    }
}

/// The book's description: its first line with "More", or all of it.
fn description(desc: &str, open: bool) -> Element<'_, Message> {
    let k = t();
    let toggle = button(text(if open { "Less" } else { "More" }).size(theme::SMALL).font(theme::MEDIUM))
        .padding(0)
        .style(theme::btn_text(k.muted_fg, k.foreground))
        .on_press(am(AMsg::ToggleDescription));
    let body: Element<'_, Message> = if open {
        column![
            container(
                iced::widget::scrollable(
                    container(text(desc).size(theme::BODY).color(k.muted_fg)).padding(Padding::ZERO.right(12.0))
                )
                .direction(theme::vscroll())
                .style(theme::scroll)
            )
            .max_height(160),
            toggle,
        ]
        .spacing(6)
        .into()
    } else {
        let first = desc.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
        row![line(first.to_string()).size(theme::BODY).color(k.muted_fg).width(Length::Fill), toggle]
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
    };
    container(body).padding(Padding::from([0.0, 24.0]).bottom(12.0)).into()
}

/// One chapter: the chapter marks inside an `.m4b`, or one row per file.
fn chapter_row<'a>(app: &'a Halo, d: &'a Detail, key: &str, i: usize) -> Element<'a, Message> {
    let k = t();
    let c = &d.chapters[i];
    let cur = current_track_id(app);
    let pos = app.player.player.position_ms as i64;
    let playing = cur.and_then(|id| audiobooks::chapter_at(&d.chapters, id, pos)) == Some(i);
    let file_chapters = d.chapters.iter().filter(|x| x.track_id == c.track_id).count();
    let p = d.progress.get(&c.track_id).copied();
    // Done: its file is finished, or the position has passed its end.
    let done = p.is_some_and(|p| p.finished || (file_chapters > 1 && p.position_ms >= c.end_ms))
        || (cur == Some(c.track_id) && file_chapters > 1 && pos >= c.end_ms);
    let status: Element<'_, Message> = if done {
        icon(Icon::Check, 14.0).color(k.muted_fg).into()
    } else {
        match p {
            Some(p) if file_chapters == 1 && p.position_ms > 0 && !playing => {
                container(bar(fraction(p.position_ms, c.end_ms.max(1)), 3.0)).width(48).into()
            }
            _ => Space::new().width(14).into(),
        }
    };
    let num: Element<'_, Message> = if playing {
        icon(Icon::Play, 12.0).color(k.primary).into()
    } else {
        text(format!("{}", i + 1)).size(theme::SMALL).color(k.muted_fg).into()
    };
    let r = row![
        container(num).width(36).align_x(Alignment::Center),
        line(c.title.clone())
            .size(theme::BODY)
            .font(if playing { theme::MEDIUM } else { theme::SANS })
            .color(if playing { k.primary } else { k.foreground })
            .width(Length::Fill),
        status,
        container(muted(duration(Some(c.end_ms - c.start_ms)), theme::SMALL)).width(56).align_x(Alignment::End),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    // A file with one chapter resumes where you were; a chapter inside a file starts at its mark.
    let on_press = if file_chapters > 1 {
        am(AMsg::PlayAt(key.to_string(), c.track_id, c.start_ms))
    } else {
        am(AMsg::Play(key.to_string(), Some(c.track_id)))
    };
    surface(container(r).height(Length::Fill).align_y(Alignment::Center))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from([0.0, 8.0]))
        .on_press(on_press)
        .interaction(iced::mouse::Interaction::Pointer)
        .style(move |s| theme::list_row(playing, s.hovered))
        .into()
}

fn bookmark_row<'a>(d: &'a Detail, key: &str, i: usize) -> Element<'a, Message> {
    let k = t();
    let b = &d.bookmarks[i];
    let label = if b.label.is_empty() { duration(Some(b.position_ms)) } else { b.label.clone() };
    let r = row![
        container(icon(Icon::Bookmark, 13.0).color(k.muted_fg)).width(36).align_x(Alignment::Center),
        line(label).size(theme::BODY).width(Length::Fill),
        button(icon(Icon::X, 14.0))
            .padding(4)
            .style(theme::btn_text(k.muted_fg, k.destructive))
            .on_press(am(AMsg::DeleteBookmark(key.to_string(), b.id))),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    surface(container(r).height(Length::Fill).align_y(Alignment::Center))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from([0.0, 8.0]))
        .on_press(am(AMsg::PlayAt(key.to_string(), b.track_id, b.position_ms)))
        .interaction(iced::mouse::Interaction::Pointer)
        .style(|s| theme::list_row(false, s.hovered))
        .into()
}

/// The speed in hundredths, inside the supported range.
fn round_speed(v: f32) -> f32 {
    ((v * 100.0).round() / 100.0).clamp(MIN_SPEED, MAX_SPEED)
}

/// The next speed on the 0.05 grid up (`forward`) or down, inside the range.
pub fn speed_step(v: f32, forward: bool) -> f32 {
    let h = (v * 100.0).round() as i32;
    let next = if forward { (h.div_euclid(5) + 1) * 5 } else { (h - 1).div_euclid(5) * 5 };
    round_speed(next as f32 / 100.0)
}

/// Any speed from 0.5× to 3×: a slider (0.01 steps), − / + in steps of 0.05,
/// and the value (click it for 1×). `on_drag` follows the slider, `on_release` saves it.
pub fn speed_control<'a>(
    value: f32,
    on_drag: impl Fn(f32) -> Message + 'a,
    on_release: Message,
    on_set: impl Fn(f32) -> Message,
) -> Element<'a, Message> {
    let step = |ic: Icon, forward: bool, enabled: bool| {
        button(icon(ic, 14.0))
            .padding(6)
            .style(theme::btn_icon)
            .on_press_maybe(enabled.then(|| on_set(speed_step(value, forward))))
    };
    let shown = crate::ui::tip(
        button(text(format!("{value:.2}×")).size(theme::BODY).font(theme::MEDIUM).width(48).align_x(Alignment::Center))
            .padding(Padding::from([4.0, 4.0]))
            .style(theme::btn_icon)
            .on_press(on_set(1.0)),
        "Back to 1×",
        iced::widget::tooltip::Position::Top,
    );
    row![
        step(Icon::Minus, false, value > MIN_SPEED),
        slider(MIN_SPEED..=MAX_SPEED, value, on_drag)
            .step(0.01_f32)
            .on_release(on_release)
            .width(140)
            .style(theme::slider_style),
        step(Icon::Plus, true, value < MAX_SPEED),
        shown,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_and_minutes() {
        assert_eq!(hm(0), "0s");
        assert_eq!(hm(45_000), "45s");
        assert_eq!(hm(60_000), "1m");
        assert_eq!(hm(42 * 60_000 + 30_000), "42m");
        assert_eq!(hm(3_600_000), "1h");
        assert_eq!(hm(5 * 3_600_000 + 20 * 60_000), "5h 20m");
    }

    #[test]
    fn skip_stays_inside_the_file() {
        assert_eq!(skip_target(100_000, 30_000, 600_000), 130_000);
        assert_eq!(skip_target(5_000, -15_000, 600_000), 0);
        assert_eq!(skip_target(595_000, 30_000, 600_000), 600_000);
    }

    fn ch(track: i64, start: i64, end: i64, title: &str) -> Chapter {
        Chapter { track_id: track, start_ms: start, end_ms: end, title: title.into() }
    }

    #[test]
    fn bookmark_names() {
        let c = vec![ch(1, 0, 60_000, "Intro"), ch(1, 60_000, 120_000, "")];
        assert_eq!(bookmark_label(&c, 1, 75_000), "1:15");
        assert_eq!(bookmark_label(&c, 1, 5_000), "Intro · 0:05");
        assert_eq!(bookmark_label(&[], 1, 3_725_000), "1:02:05");
    }

    #[test]
    fn speed_moves_in_hundredths_inside_the_range() {
        assert_eq!(round_speed(1.0 + 0.01), 1.01);
        assert_eq!(round_speed(1.01 - 0.01), 1.0);
        assert_eq!(round_speed(1.234_567), 1.23);
        assert_eq!(round_speed(0.5 - 0.01), 0.5);
        assert_eq!(round_speed(3.0 + 0.01), 3.0);
    }

    #[test]
    fn reveal_puts_the_row_a_third_down() {
        assert_eq!(reveal_offset(0, 300.0), 0.0);
        assert_eq!(reveal_offset(100, 300.0), 100.0 * ROW_H - 100.0);
    }

    #[test]
    fn speed_buttons_move_on_the_005_grid() {
        assert_eq!(speed_step(1.0, true), 1.05);
        assert_eq!(speed_step(1.0, false), 0.95);
        assert_eq!(speed_step(1.03, true), 1.05);
        assert_eq!(speed_step(1.03, false), 1.0);
        assert_eq!(speed_step(0.5, false), 0.5);
        assert_eq!(speed_step(3.0, true), 3.0);
    }

    fn book(listened: i64, total: i64, last: Option<&str>) -> Book {
        Book {
            key: "B".into(),
            title: "B".into(),
            author: String::new(),
            album_art_path: None,
            tracks: 1,
            duration_ms: total,
            listened_ms: listened,
            finished_tracks: 0,
            last_listened_at: last.map(String::from),
            resume_track_id: None,
            narrator: None,
            series: None,
            series_part: None,
            description: None,
        }
    }

    #[test]
    fn continue_listening_picks_the_latest_unfinished_book() {
        let books = vec![
            book(1000, 1000, Some("2026-12-06 10:00")), // finished
            book(0, 1000, None),                         // never started
            book(500, 1000, Some("2026-12-05 10:00")),   // the one
            book(200, 1000, Some("2026-12-01 10:00")),
        ];
        assert_eq!(continue_candidate(&books).map(|b| b.listened_ms), Some(500));
        assert!(continue_candidate(&books[..2]).is_none());
    }

    #[test]
    fn completed_text() {
        assert_eq!(completed_line(1_512_000, 3_600_000), "42% completed · 34m left");
        assert_eq!(completed_line(3_599_000, 3_600_000), "99% completed · 1s left");
        assert_eq!(completed_line(3_600_000, 3_600_000), "100% completed");
    }

    #[test]
    fn the_playing_file_counts_at_its_live_position() {
        let files = [(1, 100), (2, 100), (3, 100)];
        let saved = |position_ms, finished| Progress { position_ms, finished };
        let progress = HashMap::from([(1, saved(0, true)), (2, saved(20, false))]);
        let sum = |live| listened_now(files.into_iter(), &progress, live);
        assert_eq!(sum(None), 120);
        assert_eq!(sum(Some((2, 50))), 150);
        assert_eq!(sum(Some((3, 5))), 125, "not saved yet");
        assert_eq!(sum(Some((1, 30))), 120, "a completed file stays completed");
    }

    #[test]
    fn progress_text() {
        assert_eq!(progress_line(&book(0, 3_600_000, None)), "1h");
        assert_eq!(progress_line(&book(1_800_000, 3_600_000, Some("x"))), "30m left");
        assert_eq!(progress_line(&book(3_600_000, 3_600_000, Some("x"))), "Finished");
    }
}
