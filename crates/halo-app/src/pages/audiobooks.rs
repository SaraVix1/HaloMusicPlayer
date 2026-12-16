//! Audiobooks: the books page (Continue listening + a grid of books), a book's
//! page (details and chapters) and the audiobook player view.
//!
//! The data comes from `halo_backend::commands::audiobooks`; a book is the
//! audiobook tracks of one album, played as the queue, each file a chapter.

use std::collections::HashMap;

use halo_backend::audio::stretch::{MAX_SPEED, MIN_SPEED};
use halo_backend::commands::audiobooks::{self, Book, Bookmark, Chapter, Progress, Settings};
use halo_backend::commands::library::Track;
use iced::widget::{button, center, column, container, row, slider, text, Space};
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
    /// The book whose page / player view is open.
    pub detail: Option<Detail>,
    /// Seek-bar position while dragging (player view).
    pub scrub: Option<u64>,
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
    /// Play a book from where you stopped (or from this file) and open the player.
    Play(String, Option<i64>),
    Played(Result<(), String>),
    /// "Mark as unplayed".
    Unplayed(String),
    UnplayedDone(String, Result<(), String>),
    Scrub(u64),
    Commit,
    /// Back (false) / forward (true) by the configured seconds.
    Skip(bool),
    /// Play a book at a place: (book, file, position in ms) — chapters and bookmarks.
    PlayAt(String, i64, i64),
    PrevChapter,
    NextChapter,
    SetSpeed(String, f32),
    /// The speed slider is being dragged / was let go (then it is saved).
    DragSpeed(String, f32),
    SaveSpeed(String),
    SpeedSet(Result<f32, String>),
    AddBookmark(String),
    DeleteBookmark(String, i64),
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

/// The playing file changed: reload an open book page's progress.
pub fn on_track_changed(app: &mut Halo) -> Task<Message> {
    match app.route().clone() {
        Route::Audiobook(k) | Route::AudiobookPlayer(k) => load_detail(app, &k),
        _ => Task::none(),
    }
}

pub fn on_enter(app: &mut Halo) -> Task<Message> {
    match app.route().clone() {
        Route::Audiobooks => load_books(app),
        Route::Audiobook(k) | Route::AudiobookPlayer(k) => Task::batch([load_books(app), load_detail(app, &k)]),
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
            Task::none()
        }
        AMsg::Play(key, from) => {
            let open = app.update(Message::Navigate(Route::AudiobookPlayer(key.clone())));
            let k = key.clone();
            let play = bg(
                &app.backend,
                move |b| audiobooks::play_book(b, k, from, None),
                |r| am(AMsg::Played(r)),
            );
            Task::batch([open, play])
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
        AMsg::Scrub(v) => {
            app.pages.audiobooks.scrub = Some(v);
            Task::none()
        }
        AMsg::Commit => match app.pages.audiobooks.scrub.take() {
            Some(v) => app.update(Message::Player(PlayerCmd::Seek(v))),
            None => Task::none(),
        },
        AMsg::PlayAt(key, track, ms) => {
            let open = app.update(Message::Navigate(Route::AudiobookPlayer(key.clone())));
            let play = bg(
                &app.backend,
                move |b| audiobooks::play_book(b, key, Some(track), Some(ms)),
                |r| am(AMsg::Played(r)),
            );
            Task::batch([open, play])
        }
        AMsg::PrevChapter | AMsg::NextChapter => {
            let forward = matches!(m, AMsg::NextChapter);
            let cur = current_track_id(app);
            let pos = app.player.player.position_ms as i64;
            let nav = app
                .pages
                .audiobooks
                .detail
                .as_ref()
                .zip(cur)
                .map(|(d, id)| chapter_nav(&d.chapters, id, pos, forward))
                .unwrap_or(if forward { ChapterNav::NextFile } else { ChapterNav::PreviousFile });
            match nav {
                ChapterNav::Seek(ms) => app.update(Message::Player(PlayerCmd::Seek(ms.max(0) as u64))),
                ChapterNav::NextFile => app.update(Message::Player(PlayerCmd::Next)),
                ChapterNav::PreviousFile => app.update(Message::Player(PlayerCmd::Previous)),
            }
        }
        AMsg::SetSpeed(key, speed) => {
            if let Some(d) = app.pages.audiobooks.detail.as_mut().filter(|d| d.key == key) {
                d.speed = speed;
            }
            bg(&app.backend, move |b| audiobooks::set_book_speed(&b, key, speed), |r| am(AMsg::SpeedSet(r)))
        }
        AMsg::DragSpeed(key, speed) => {
            if let Some(d) = app.pages.audiobooks.detail.as_mut().filter(|d| d.key == key) {
                d.speed = round_speed(speed);
                // Heard while dragging (the slider is only shown for the playing book).
                app.backend.player().set_speed(d.speed);
            }
            Task::none()
        }
        AMsg::SaveSpeed(key) => {
            match app.pages.audiobooks.detail.as_ref().filter(|d| d.key == key).map(|d| d.speed) {
                Some(speed) => update(app, AMsg::SetSpeed(key, speed)),
                None => Task::none(),
            }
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

/// Where the chapter buttons go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChapterNav {
    /// Seek to this position in the current file.
    Seek(i64),
    NextFile,
    PreviousFile,
}

/// Previous / next chapter from `pos_ms` in file `track_id`. Previous within
/// the first 3 s of a chapter goes to the one before; later it restarts the
/// chapter. A chapter in another file means changing file.
pub fn chapter_nav(chapters: &[Chapter], track_id: i64, pos_ms: i64, forward: bool) -> ChapterNav {
    let Some(i) = audiobooks::chapter_at(chapters, track_id, pos_ms) else {
        return if forward { ChapterNav::NextFile } else { ChapterNav::PreviousFile };
    };
    if forward {
        match chapters.get(i + 1) {
            Some(c) if c.track_id == track_id => ChapterNav::Seek(c.start_ms),
            _ => ChapterNav::NextFile,
        }
    } else if pos_ms - chapters[i].start_ms > 3000 {
        ChapterNav::Seek(chapters[i].start_ms)
    } else {
        match i.checked_sub(1).and_then(|j| chapters.get(j)) {
            Some(c) if c.track_id == track_id => ChapterNav::Seek(c.start_ms),
            _ => ChapterNav::PreviousFile,
        }
    }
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

pub fn book_view<'a>(app: &'a Halo, key: &'a str) -> Element<'a, Message> {
    let k = t();
    let st = &app.pages.audiobooks;
    let Some(book) = book_of(app, key) else {
        return container(if st.books.loaded { common::note("This book isn't in your library.") } else { common::note("Loading…") })
            .padding(24)
            .into();
    };
    let mut buttons = row![button(
        row![icon(Icon::Play, 14.0), text(if book.listened_ms > 0 { "Resume" } else { "Play" }).size(theme::BODY).font(theme::MEDIUM)]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([8.0, 16.0]))
    .style(theme::btn_primary)
    .on_press(am(AMsg::Play(book.key.clone(), None)))]
    .spacing(12);
    if book.listened_ms > 0 {
        buttons = buttons.push(
            button(text("Mark as unplayed").size(theme::BODY).font(theme::MEDIUM))
                .padding(Padding::from([8.0, 16.0]))
                .style(theme::btn_outline)
                .on_press(am(AMsg::Unplayed(book.key.clone()))),
        );
    }
    let mut meta = column![
        text(book.title.as_str()).size(theme::TITLE).font(theme::SEMIBOLD),
    ]
    .spacing(4);
    if !book.author.is_empty() {
        meta = meta.push(text(book.author.as_str()).size(theme::BODY).color(k.muted_fg));
    }
    meta = meta
        .push(muted(
            format!(
                "{} · {}",
                plural(
                    st.detail.as_ref().filter(|d| d.key == key && !d.chapters.is_empty()).map(|d| d.chapters.len() as i64).unwrap_or(book.tracks),
                    "chapter",
                    "chapters"
                ),
                hm(book.duration_ms)
            ),
            theme::SMALL,
        ))
        .push(Space::new().height(Length::Fill));
    if book.listened_ms > 0 {
        meta = meta.push(
            row![
                container(bar(fraction(book.listened_ms, book.duration_ms), 4.0)).width(240),
                muted(progress_line(book), theme::SMALL),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
    }
    meta = meta.push(Space::new().height(12)).push(buttons);
    let head = row![book_cover(book, 168.0, theme::R_LG), meta.height(168)].spacing(24);

    let mut page = column![head].spacing(24).padding(24);
    page = page.push(chapters(app, key, false)).push(bookmarks_list(app, key));
    common::scroll_page(app.route().scroll_key(), page)
}

/// The chapter list: the chapter marks inside an `.m4b`, or one row per file.
/// Hidden for a book with a single chapter.
fn chapters<'a>(app: &'a Halo, key: &str, compact: bool) -> Element<'a, Message> {
    let k = t();
    let Some(d) = app.pages.audiobooks.detail.as_ref().filter(|d| d.key == key) else {
        return common::note("Loading…");
    };
    if let Some(e) = &d.error {
        return common::error_text(e);
    }
    if d.loading {
        return common::note("Loading…");
    }
    if d.chapters.len() < 2 {
        return Space::new().into();
    }
    let cur = current_track_id(app);
    let pos = app.player.player.position_ms as i64;
    let now = cur.and_then(|id| audiobooks::chapter_at(&d.chapters, id, pos));
    let mut list = column![text("Chapters").size(theme::BODY).font(theme::SEMIBOLD)].spacing(2);
    for (i, c) in d.chapters.iter().enumerate() {
        let playing = now == Some(i);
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
                    let total = c.end_ms.max(1);
                    container(bar(fraction(p.position_ms, total), 3.0)).width(48).into()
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
            container(num).width(28).align_x(Alignment::Center),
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
        list = list.push(
            surface(r)
                .width(Length::Fill)
                .padding(Padding::from([if compact { 6.0 } else { 8.0 }, 8.0]))
                .on_press(on_press)
                .interaction(iced::mouse::Interaction::Pointer)
                .style(|s| theme::list_row(false, s.hovered)),
        );
    }
    list.into()
}

/// The book's bookmarks (nothing when there are none).
fn bookmarks_list<'a>(app: &'a Halo, key: &str) -> Element<'a, Message> {
    let k = t();
    let Some(d) = app.pages.audiobooks.detail.as_ref().filter(|d| d.key == key && !d.bookmarks.is_empty()) else {
        return Space::new().into();
    };
    let mut list = column![text("Bookmarks").size(theme::BODY).font(theme::SEMIBOLD)].spacing(2);
    for b in &d.bookmarks {
        let label = if b.label.is_empty() { duration(Some(b.position_ms)) } else { b.label.clone() };
        let r = row![
            container(icon(Icon::Bookmark, 13.0).color(k.muted_fg)).width(28).align_x(Alignment::Center),
            line(label).size(theme::BODY).width(Length::Fill),
            button(icon(Icon::X, 14.0))
                .padding(4)
                .style(theme::btn_text(k.muted_fg, k.destructive))
                .on_press(am(AMsg::DeleteBookmark(key.to_string(), b.id))),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        list = list.push(
            surface(r)
                .width(Length::Fill)
                .padding(Padding::from([6.0, 8.0]))
                .on_press(am(AMsg::PlayAt(key.to_string(), b.track_id, b.position_ms)))
                .interaction(iced::mouse::Interaction::Pointer)
                .style(|s| theme::list_row(false, s.hovered)),
        );
    }
    list.into()
}

/// The speed in hundredths, inside the supported range.
fn round_speed(v: f32) -> f32 {
    ((v * 100.0).round() / 100.0).clamp(MIN_SPEED, MAX_SPEED)
}

/// Any speed from 0.5× to 3×: a slider, − / + in steps of 0.01, and the value
/// (click it for 1×). `on_drag` follows the slider, `on_release` saves it.
pub fn speed_control<'a>(
    value: f32,
    on_drag: impl Fn(f32) -> Message + 'a,
    on_release: Message,
    on_set: impl Fn(f32) -> Message,
) -> Element<'a, Message> {
    let step = |ic: Icon, delta: f32, enabled: bool| {
        button(icon(ic, 14.0))
            .padding(6)
            .style(theme::btn_icon)
            .on_press_maybe(enabled.then(|| on_set(round_speed(value + delta))))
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
        step(Icon::Minus, -0.01, value > MIN_SPEED),
        slider(MIN_SPEED..=MAX_SPEED, value, on_drag)
            .step(0.01_f32)
            .on_release(on_release)
            .width(220)
            .style(theme::slider_style),
        step(Icon::Plus, 0.01, value < MAX_SPEED),
        shown,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

// ── Player view ───────────────────────────────────────────────────────────────

pub fn player_view<'a>(app: &'a Halo, key: &'a str) -> Element<'a, Message> {
    let k = t();
    let st = &app.pages.audiobooks;
    let Some(book) = book_of(app, key) else {
        return container(common::note("Loading…")).padding(24).into();
    };
    let d = st.detail.as_ref().filter(|d| d.key == key);
    let cur_id = current_track_id(app);
    let in_book = d.zip(cur_id).is_some_and(|(d, id)| d.tracks.iter().any(|t| t.id == id));

    let side = ((app.main_size.height - 420.0).min(app.main_size.width - 320.0)).clamp(140.0, 320.0);
    let cover = book_cover(book, side, theme::R_LG);

    // Chapter line: "Chapter 2 of 12 · title".
    let chapter_line = d
        .and_then(|d| {
            let id = cur_id?;
            let i = audiobooks::chapter_at(&d.chapters, id, app.player.player.position_ms as i64)?;
            (d.chapters.len() > 1).then(|| format!("Chapter {} of {} · {}", i + 1, d.chapters.len(), d.chapters[i].title))
        })
        .unwrap_or_default();

    let titles = column![
        text(book.title.as_str()).size(theme::TITLE).font(theme::SEMIBOLD),
        text(book.author.as_str()).size(theme::BODY).color(k.muted_fg),
        text(chapter_line).size(theme::SMALL).color(a(k.muted_fg, 0.9)),
    ]
    .spacing(2)
    .align_x(Alignment::Center);

    let controls: Element<'_, Message> = if in_book {
        let pos = st.scrub.unwrap_or(app.player.player.position_ms);
        let dur = app.player.player.duration_ms.unwrap_or(0);
        let seek = slider(0.0..=(dur.max(1) as f64), (pos as f64).min(dur.max(1) as f64), |v| am(AMsg::Scrub(v as u64)))
            .on_release(am(AMsg::Commit))
            .width(Length::Fill)
            .style(theme::slider_style);
        let time = |ms: u64| text(duration(Some(ms as i64))).size(theme::SMALL).color(k.muted_fg).width(56);
        let seek_row = row![time(pos).align_x(Alignment::End), seek, time(dur)].spacing(8).align_y(Alignment::Center);

        let step = |ic: Icon, label: i64, forward: bool| {
            button(
                column![icon(ic, 22.0), text(label.to_string()).size(theme::SMALL)]
                    .spacing(0)
                    .align_x(Alignment::Center),
            )
            .padding(Padding::from([4.0, 8.0]))
            .style(theme::btn_icon)
            .on_press(am(AMsg::Skip(forward)))
        };
        let chapter_btn = |ic: Icon, m: AMsg, tip_text: &'static str| {
            crate::ui::tip(
                button(icon(ic, 18.0)).padding(8).style(theme::btn_icon).on_press(am(m)),
                tip_text,
                iced::widget::tooltip::Position::Top,
            )
        };
        let play_icon: Element<'_, Message> = if app.is_playing() {
            icon(Icon::Pause, 22.0).into()
        } else {
            container(icon(Icon::Play, 22.0)).padding(Padding::ZERO.left(2.0)).into()
        };
        let bookmark = crate::ui::tip(
            button(icon(Icon::BookmarkPlus, 18.0)).padding(8).style(theme::btn_icon).on_press(am(AMsg::AddBookmark(book.key.clone()))),
            "Bookmark this place",
            iced::widget::tooltip::Position::Top,
        );
        let transport = row![
            chapter_btn(Icon::SkipBack, AMsg::PrevChapter, "Previous chapter"),
            step(Icon::RotateCcw, st.skip_back_s(), false),
            button(center(play_icon).width(56).height(56)).padding(0).style(theme::btn_play).on_press(Message::Player(PlayerCmd::TogglePlay)),
            step(Icon::RotateCw, st.skip_forward_s(), true),
            chapter_btn(Icon::SkipForward, AMsg::NextChapter, "Next chapter"),
            bookmark,
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let key = book.key.clone();
        let speeds = speed_control(
            d.map_or(app.player.player.speed, |d| d.speed),
            move |v| am(AMsg::DragSpeed(key.clone(), v)),
            am(AMsg::SaveSpeed(book.key.clone())),
            |v| am(AMsg::SetSpeed(book.key.clone(), v)),
        );
        column![
            seek_row,
            container(transport).width(Length::Fill).align_x(Alignment::Center),
            container(speeds).width(Length::Fill).align_x(Alignment::Center),
        ]
        .spacing(12)
        .into()
    } else {
        container(
            button(
                row![icon(Icon::Play, 14.0), text(if book.listened_ms > 0 { "Resume" } else { "Play" }).size(theme::BODY).font(theme::MEDIUM)]
                    .spacing(8)
                    .align_y(Alignment::Center),
            )
            .padding(Padding::from([10.0, 24.0]))
            .style(theme::btn_primary)
            .on_press(am(AMsg::Play(book.key.clone(), None))),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .into()
    };

    let top = column![
        container(cover).width(Length::Fill).align_x(Alignment::Center),
        titles,
        controls,
    ]
    .spacing(18)
    .align_x(Alignment::Center)
    .max_width(640);
    let page = column![
        container(top).width(Length::Fill).align_x(Alignment::Center),
        container(column![chapters(app, key, true), bookmarks_list(app, key)].spacing(16)).max_width(640).width(Length::Fill),
    ]
    .spacing(24)
    .padding(24)
    .align_x(Alignment::Center);
    common::scroll_page(app.route().scroll_key(), page)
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
    fn chapter_buttons_move_between_marks_and_files() {
        // File 1 has chapters at 0 / 60 s / 120 s; file 2 is one chapter.
        let c = vec![ch(1, 0, 60_000, "A"), ch(1, 60_000, 120_000, "B"), ch(1, 120_000, 180_000, "C"), ch(2, 0, 30_000, "D")];
        // Next inside a file seeks to the next mark; from the last mark of a file it changes file.
        assert_eq!(chapter_nav(&c, 1, 10_000, true), ChapterNav::Seek(60_000));
        assert_eq!(chapter_nav(&c, 1, 130_000, true), ChapterNav::NextFile);
        assert_eq!(chapter_nav(&c, 2, 1_000, true), ChapterNav::NextFile);
        // Previous restarts a chapter you are well into, else goes to the one before.
        assert_eq!(chapter_nav(&c, 1, 100_000, false), ChapterNav::Seek(60_000));
        assert_eq!(chapter_nav(&c, 1, 61_000, false), ChapterNav::Seek(0));
        assert_eq!(chapter_nav(&c, 1, 1_000, false), ChapterNav::PreviousFile);
        assert_eq!(chapter_nav(&c, 2, 1_000, false), ChapterNav::PreviousFile);
        // Unknown file: plain next / previous.
        assert_eq!(chapter_nav(&c, 9, 0, true), ChapterNav::NextFile);
        assert_eq!(chapter_nav(&c, 9, 0, false), ChapterNav::PreviousFile);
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
    fn progress_text() {
        assert_eq!(progress_line(&book(0, 3_600_000, None)), "1h");
        assert_eq!(progress_line(&book(1_800_000, 3_600_000, Some("x"))), "30m left");
        assert_eq!(progress_line(&book(3_600_000, 3_600_000, Some("x"))), "Finished");
    }
}
