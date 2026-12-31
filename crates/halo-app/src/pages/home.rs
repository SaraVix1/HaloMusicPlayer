//! Home: a greeting with a search button, then rows of album covers —
//! Recently played, Most played, Recently added — each with "See all".
//! The start page; an empty library shows a prompt to add a music folder.

use halo_backend::commands::folders::{self, Suggestion};
use halo_backend::commands::library::{self, Album, HomeShelves};
use halo_backend::commands::sessions::{self, Sessions};
use iced::widget::{button, column, container, responsive, row, text};
use iced::{Alignment, Element, Padding, Task};

use super::albums::album_card;
use super::common::{self, note};
use super::Msg;
use crate::app::{bg, Halo, Message};
use crate::components::palette;
use crate::icons::{icon, Icon};
use crate::route::Route;
use crate::theme::{self, t};
use crate::ui;
use crate::widgets::line;

/// Albums fetched per row; a row shows as many as fit the window.
const SHELF_LIMIT: usize = 12;
/// Card width bounds and gap (as the Albums grid).
const CARD_MIN: f32 = 160.0;
const CARD_MAX: f32 = 200.0;
const GAP: f32 = 24.0;
const PX: f32 = 24.0;
/// Built-in "Recently Added" smart playlist (migration 005).
const RECENTLY_ADDED_PLAYLIST: i64 = 1;

#[derive(Default)]
pub struct HomeState {
    pub shelves: HomeShelves,
    /// What the resume cards offer.
    pub sessions: Sessions,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
    /// "Add this folder to your library?" (songs played from outside).
    pub suggestion: Option<Suggestion>,
    /// The first look after starting uses the lower play threshold.
    checked_since_launch: bool,
}

/// What the suggestion note's buttons do.
#[derive(Debug, Clone)]
pub enum SMsg {
    Add,
    NotNow,
    Never,
    Done(Result<(), String>),
}

fn sm(m: SMsg) -> Message {
    Message::Page(Msg::HomeSuggestion(m))
}

pub fn load(app: &mut Halo) -> Task<Message> {
    let shelves = {
        let st = &mut app.pages.home;
        st.loading = !st.loaded;
        bg(
            &app.backend,
            |b| library::get_home_shelves(SHELF_LIMIT, b.db()),
            |r| Message::Page(Msg::HomeLoaded(r)),
        )
    };
    Task::batch([shelves, load_sessions(app), load_suggestion(app)])
}

pub fn load_sessions(app: &Halo) -> Task<Message> {
    if !matches!(app.route(), Route::Home) {
        return Task::none();
    }
    bg(&app.backend, |b| sessions::get_sessions(&b), |r| Message::Page(Msg::Sessions(r)))
}

pub fn on_sessions(app: &mut Halo, r: Result<Sessions, String>) {
    match r {
        Ok(s) => app.pages.home.sessions = s,
        Err(e) => eprintln!("resume cards: {e}"),
    }
}

/// A resume card's play button.
#[derive(Debug, Clone)]
pub enum Resume {
    Music,
    Book(String),
}

pub fn resume(app: &Halo, r: Resume) -> Task<Message> {
    crate::app::fire(&app.backend, move |b| match r {
        Resume::Music => sessions::resume_music(&b),
        Resume::Book(key) => sessions::resume_book(&b, key),
    })
}

/// "Resume music" and "Resume audiobook", beside each other: a cover, what it
/// is, and one play button. Only what can be resumed is shown.
fn resume_cards(app: &Halo) -> Option<Element<'_, Message>> {
    let s = &app.pages.home.sessions;
    let mut cards = row![].spacing(GAP);
    // The active one follows the player, so it is never a step behind.
    let cur = app.player.current_track.as_ref();
    if let Some(m) = &s.music {
        let live = cur.filter(|_| app.player.book.is_none());
        let title = live.map_or(&m.title, |t| &t.title).clone();
        let path = live.map_or(m.file_path.as_str(), |t| t.file_path.as_str());
        let title = title.unwrap_or_else(|| file_name(path));
        let artists = live.map_or(&m.artists, |t| &t.artists).join(", ");
        let art = live.map_or(m.album_art_path.as_deref(), |t| t.album_art_path.as_deref());
        cards = cards.push(resume_card("Resume music", title, artists, art, live.is_some() && app.is_playing(), Resume::Music));
    }
    if let Some(b) = &s.book {
        let active = app.player.book.as_ref() == Some(&b.key) && !app.player.temporary;
        let file = cur.filter(|_| active).and_then(|t| t.title.clone()).unwrap_or_else(|| b.file.clone());
        cards = cards.push(resume_card(
            "Resume audiobook",
            b.title.clone(),
            file,
            b.album_art_path.as_deref(),
            active && app.is_playing(),
            Resume::Book(b.key.clone()),
        ));
    }
    (s.music.is_some() || s.book.is_some()).then(|| cards.into())
}

/// The file's name, for a song without a title.
fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

fn resume_card<'a>(
    label: &'static str,
    title: String,
    detail: String,
    art: Option<&str>,
    playing: bool,
    resume: Resume,
) -> Element<'a, Message> {
    let k = t();
    let glyph: Element<'a, Message> = if playing {
        icon(Icon::Pause, 16.0).into()
    } else {
        container(icon(Icon::Play, 16.0)).padding(Padding::ZERO.left(2.0)).into()
    };
    let play = button(iced::widget::center(glyph).width(40).height(40))
        .padding(0)
        .style(theme::btn_play)
        .on_press(Message::Page(Msg::Resume(resume)));
    let texts = column![
        text(label).size(theme::SMALL).color(k.primary).font(theme::MEDIUM),
        line(title).size(theme::BODY).font(theme::SEMIBOLD).width(iced::Length::Fill),
        line(detail).size(theme::SMALL).color(k.muted_fg).width(iced::Length::Fill),
    ]
    .spacing(4)
    .width(iced::Length::Fill);
    container(row![ui::art(art, 64.0, theme::R_MD), texts, play].spacing(16).align_y(Alignment::Center))
        .width(iced::Length::Fill)
        .padding(12)
        .style(theme::muted_box(0.5, theme::R_LG))
        .into()
}

/// Ask whether to nudge about a folder (the first time after launch with the lower threshold).
pub fn load_suggestion(app: &mut Halo) -> Task<Message> {
    let at_launch = !app.pages.home.checked_since_launch;
    app.pages.home.checked_since_launch = true;
    bg(
        &app.backend,
        move |b| folders::get_folder_suggestion(at_launch, b.db()),
        |r| Message::Page(Msg::Suggestion(r)),
    )
}

/// A song finished: it may have been the third from an outside folder.
pub fn on_track_changed(app: &mut Halo) -> Task<Message> {
    if matches!(app.route(), Route::Home) {
        Task::batch([load_sessions(app), load_suggestion(app)])
    } else {
        Task::none()
    }
}

pub fn on_suggestion(app: &mut Halo, r: Result<Option<Suggestion>, String>) {
    match r {
        Ok(s) => app.pages.home.suggestion = s,
        Err(e) => eprintln!("folder suggestion: {e}"),
    }
}

pub fn update_suggestion(app: &mut Halo, m: SMsg) -> Task<Message> {
    let Some(folder) = app.pages.home.suggestion.as_ref().map(|s| s.folder.clone()) else {
        return Task::none();
    };
    match m {
        SMsg::Add => {
            app.pages.home.suggestion = None;
            bg(&app.backend, move |b| folders::add_suggested_folder(b, folder), |r| sm(SMsg::Done(r)))
        }
        SMsg::NotNow => {
            app.pages.home.suggestion = None;
            bg(&app.backend, move |b| folders::snooze_folder_suggestion(folder, b.db()), |r| sm(SMsg::Done(r)))
        }
        SMsg::Never => {
            app.pages.home.suggestion = None;
            bg(&app.backend, move |b| folders::mute_folder_suggestion(folder, b.db()), |r| sm(SMsg::Done(r)))
        }
        SMsg::Done(r) => match r {
            Ok(()) => Task::none(),
            Err(e) => Task::done(Message::Error(e)),
        },
    }
}

/// The dismissible note on Home.
fn suggestion_note(s: &Suggestion) -> Element<'_, Message> {
    let k = t();
    let text_col = column![
        text("Add this folder to your library?").size(theme::BODY).font(theme::MEDIUM),
        ui::muted(
            format!(
                "You played {} from {}. Songs played from outside your library aren't kept.",
                crate::format::plural(s.plays, "song", "songs"),
                s.folder
            ),
            theme::SMALL,
        ),
    ]
    .spacing(2)
    .width(iced::Length::Fill);
    let btn = |label: &'static str, style: fn(&iced::Theme, button::Status) -> button::Style, m: SMsg| {
        button(text(label).size(theme::BODY).font(theme::MEDIUM))
            .padding(Padding::from([6.0, 14.0]))
            .style(style)
            .on_press(sm(m))
    };
    container(
        row![
            icon(Icon::FolderOpen, 20.0).color(k.primary),
            text_col,
            btn("Add folder", theme::btn_primary, SMsg::Add),
            btn("Not now", theme::btn_outline, SMsg::NotNow),
            btn("Never for this folder", theme::btn_outline, SMsg::Never),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([12.0, 16.0]))
    .width(iced::Length::Fill)
    .style(theme::muted_box(0.5, theme::R_LG))
    .into()
}

pub fn on_loaded(app: &mut Halo, r: Result<HomeShelves, String>) {
    let st = &mut app.pages.home;
    st.loading = false;
    st.loaded = true;
    match r {
        Ok(s) => {
            st.shelves = s;
            st.error = None;
        }
        Err(e) => st.error = Some(e),
    }
}

/// "Good morning" 5–11, "Good afternoon" 12–16, otherwise "Good evening".
pub fn greeting(hour: Option<u8>) -> &'static str {
    match hour {
        Some(5..=11) => "Good morning",
        Some(12..=16) => "Good afternoon",
        Some(_) => "Good evening",
        None => "Welcome back",
    }
}

/// How many cards fit in `width`, and how wide each one is.
fn columns(width: f32) -> (usize, f32) {
    let n = (((width + GAP) / (CARD_MIN + GAP)).floor() as usize).max(1);
    let w = ((width - GAP * (n as f32 - 1.0)) / n as f32).clamp(0.0, CARD_MAX);
    (n, w)
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    let hello = greeting(halo_backend::platform::local_hour());
    let st = &app.pages.home;
    responsive(move |size| {
        let (n, side) = columns(size.width - PX * 2.0);
        let header = row![ui::h1(hello), ui::fill(), search_button()]
            .align_y(Alignment::Center)
            .spacing(16);
        let mut col = column![header].spacing(40);
        if let Some(sug) = &st.suggestion {
            col = col.push(suggestion_note(sug));
        }
        if let Some(cards) = resume_cards(app) {
            col = col.push(cards);
        }
        if st.loading {
            col = col.push(note("Loading…"));
        } else if let Some(e) = &st.error {
            col = col.push(common::error_text(e));
        } else if st.loaded && st.shelves.library_tracks == 0 {
            col = col.push(common::library_empty());
        } else {
            let s = &st.shelves;
            for (title, albums, all) in [
                ("Recently played", &s.recently_played, Route::RecentlyPlayed),
                ("Most played", &s.most_played, Route::MostPlayed),
                ("Recently added", &s.recently_added, Route::SmartPlaylist(RECENTLY_ADDED_PLAYLIST)),
            ] {
                if !albums.is_empty() {
                    col = col.push(shelf(title, albums, all, n, side));
                }
            }
        }
        common::scroll_page(app.route().scroll_key(), &app.pages.scroll, container(col).padding(PX))
    })
    .into()
}

/// Wide search button that opens the Ctrl+K palette.
fn search_button<'a>() -> Element<'a, Message> {
    let content = row![
        icon(Icon::Search, 14.0),
        text("Search").size(theme::BODY),
        ui::hspace(24.0),
        ui::kbd("Ctrl+K"),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    button(content)
        .padding(Padding::from([6.0, 12.0]))
        .style(theme::btn_outline)
        .on_press(Message::Palette(palette::Msg::Open))
        .into()
}

/// Title + "See all", then one row of up to `n` album cards.
fn shelf<'a>(title: &'a str, albums: &'a [Album], all: Route, n: usize, side: f32) -> Element<'a, Message> {
    let k = t();
    let see_all = button(
        row![text("See all").size(theme::BODY), icon(Icon::ArrowRight, 14.0)]
            .spacing(4)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([4.0, 8.0]))
    .style(theme::btn_text(k.muted_fg, k.foreground))
    .on_press(Message::Navigate(all));
    let head = row![
        text(title).size(theme::TITLE).font(theme::SEMIBOLD),
        ui::fill(),
        see_all,
    ]
    .align_y(Alignment::Center);

    let mut cards = row![].spacing(GAP);
    for al in albums.iter().take(n) {
        cards = cards.push(container(album_card(al, side)).width(side));
    }
    column![head, cards].spacing(12).into()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_by_hour() {
        assert_eq!(greeting(Some(5)), "Good morning");
        assert_eq!(greeting(Some(11)), "Good morning");
        assert_eq!(greeting(Some(12)), "Good afternoon");
        assert_eq!(greeting(Some(16)), "Good afternoon");
        assert_eq!(greeting(Some(17)), "Good evening");
        assert_eq!(greeting(Some(2)), "Good evening");
        assert_eq!(greeting(None), "Welcome back");
    }

    #[test]
    fn columns_fit_width() {
        // 1100 px: 5 × 160 + 4 × 20 = 880 fits, 6 × 160 + 5 × 20 = 1060 fits.
        let (n, w) = columns(1100.0);
        assert_eq!(n, 6);
        assert!(w >= CARD_MIN && w <= CARD_MAX);
        assert_eq!(columns(100.0).0, 1);
        // Very wide: cards stop growing at CARD_MAX.
        assert_eq!(columns(5000.0).1, columns(5000.0).1.min(CARD_MAX));
    }
}
