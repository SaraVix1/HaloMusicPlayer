//! The right-hand side panel, two tabs: **Up next** (≡ in the now-playing
//! bar) and **Lyrics** (the lyrics button / Ctrl+L). It floats over the page
//! or, pinned, docks beside it and narrows it; its left edge resizes it.
//! Open / tab / pin / width are saved as `panel.*` prefs.
//!
//! Up next: Now playing, then what plays next in real play order (the
//! shuffle order when shuffle is on): drag ⠿ to reorder, ✕ to remove,
//! double-click to play, Clear keeps only the playing track.

use std::time::{Duration, Instant};

use halo_backend::commands::player::{self, QueueTrack, UpNext};
use halo_backend::commands::ui::{get_pref, set_pref};
use halo_backend::Backend;
use iced::widget::{button, center, column, container, mouse_area, row, text, tooltip::Position, Space};
use iced::{event, mouse, Alignment, Element, Length, Padding, Subscription, Task};

use crate::app::{bg, fire, Halo, Message, PlayerCmd};
use crate::components::lyrics;
use crate::format::plural;
use crate::icons::{icon, Icon};
use crate::theme::{self, a, t};
use crate::ui::{self, art, icon_box, tip};
use crate::widgets::{line, surface};

pub const DEFAULT_WIDTH: f32 = 360.0;
pub const MIN_WIDTH: f32 = 300.0;
pub const MAX_WIDTH: f32 = 560.0;
/// The page keeps at least this much room beside a docked panel.
const PAGE_MIN: f32 = 480.0;
/// The sidebar's width (`sidebar::view`).
const SIDEBAR_W: f32 = 64.0;
/// The grab strip on the panel's left edge.
const GRIP_W: f32 = 6.0;
const ROW_H: f32 = 56.0;
const SLIDE: Duration = Duration::from_millis(180);
const SCROLL_KEY: &str = "queue-panel";

const PREF_OPEN: &str = "panel.open";
const PREF_TAB: &str = "panel.tab";
const PREF_DOCKED: &str = "panel.docked";
const PREF_WIDTH: &str = "panel.width";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    UpNext,
    Lyrics,
}

impl Tab {
    fn key(self) -> &'static str {
        match self {
            Tab::UpNext => "up_next",
            Tab::Lyrics => "lyrics",
        }
    }
}

pub struct State {
    pub open: bool,
    pub tab: Tab,
    /// Pinned beside the page instead of over it.
    pub docked: bool,
    /// Wanted width; drawn clamped to the window (`width`).
    pub width: f32,
    resizing: bool,
    /// Slide animation: when it started and towards which end.
    anim: Option<Instant>,
    data: UpNext,
    loaded: bool,
    error: Option<String>,
    drag: Option<usize>,
    over: Option<usize>,
}

impl Default for State {
    fn default() -> Self {
        State {
            open: false,
            tab: Tab::UpNext,
            docked: false,
            width: DEFAULT_WIDTH,
            resizing: false,
            anim: None,
            data: UpNext::default(),
            loaded: false,
            error: None,
            drag: None,
            over: None,
        }
    }
}

impl State {
    /// The panel as it was left (`panel.*` prefs).
    pub fn from_prefs(backend: &Backend) -> State {
        let pref = |k: &str| get_pref(k.into(), backend.db()).ok().flatten();
        State {
            open: pref(PREF_OPEN).as_deref() == Some("true"),
            tab: if pref(PREF_TAB).as_deref() == Some("lyrics") { Tab::Lyrics } else { Tab::UpNext },
            docked: pref(PREF_DOCKED).as_deref() == Some("true"),
            width: pref(PREF_WIDTH).and_then(|w| w.parse().ok()).unwrap_or(DEFAULT_WIDTH),
            ..State::default()
        }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// ≡: Up next, or close when it is showing.
    Toggle,
    /// Lyrics button / Ctrl+L: Lyrics, or close when it is showing.
    ToggleLyrics,
    Tab(Tab),
    Close,
    Pin,
    ResizeStart,
    ResizeMove(f32),
    ResizeEnd,
    Tick,
    Loaded(Result<UpNext, String>),
    DragStart(usize),
    DragOver(usize),
    DragEnd,
    Remove(i64),
    Clear,
}

fn qm(m: Msg) -> Message {
    Message::SidePanel(m)
}

pub fn toggle_message() -> Message {
    qm(Msg::Toggle)
}

pub fn toggle_lyrics_message() -> Message {
    qm(Msg::ToggleLyrics)
}

/// The panel is open on this tab.
pub fn shows(app: &Halo, tab: Tab) -> bool {
    app.side_panel.open && app.side_panel.tab == tab
}

/// 0 (hidden) … 1 (fully in), eased.
fn progress(st: &State) -> f32 {
    let p = match st.anim {
        Some(start) => (start.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.0),
        None => 1.0,
    };
    let eased = 1.0 - (1.0 - p).powi(3); // ease-out cubic
    if st.open { eased } else { 1.0 - eased }
}

fn animating(st: &State) -> bool {
    st.anim.is_some_and(|s| s.elapsed() < SLIDE)
}

/// Widest the panel may be in a window this wide.
fn max_width(window_w: f32) -> f32 {
    (window_w - SIDEBAR_W - PAGE_MIN).clamp(MIN_WIDTH, MAX_WIDTH)
}

/// The width drawn: the wanted one, kept within 300–560 px and the window.
pub fn width(app: &Halo) -> f32 {
    app.side_panel.width.clamp(MIN_WIDTH, max_width(app.main_size.width))
}

/// Is the page (beside the sidebar and a pinned panel) too narrow for a header
/// with full buttons?
pub fn narrow_page(app: &Halo) -> bool {
    let panel = if app.side_panel.docked && app.side_panel.open { width(app) } else { 0.0 };
    app.main_size.width - SIDEBAR_W - panel < 720.0
}

fn save(backend: &Backend, key: &'static str, value: String) -> Task<Message> {
    fire(backend, move |b| set_pref(key.into(), value, b.db()))
}

fn save_open(app: &Halo) -> Task<Message> {
    let st = &app.side_panel;
    Task::batch([
        save(&app.backend, PREF_OPEN, st.open.to_string()),
        save(&app.backend, PREF_TAB, st.tab.key().into()),
    ])
}

/// Open on `tab` (from closed: slide in). Opening Up next reloads it;
/// opening Lyrics fetches them if they still need fetching and re-centres.
pub fn open_tab(app: &mut Halo, tab: Tab) -> Task<Message> {
    let st = &mut app.side_panel;
    if !st.open {
        st.open = true;
        st.anim = Some(Instant::now());
    }
    st.tab = tab;
    st.drag = None;
    let shown = match tab {
        Tab::UpNext => reload(app),
        Tab::Lyrics => lyrics::on_shown(app),
    };
    Task::batch([shown, save_open(app)])
}

fn close(app: &mut Halo) -> Task<Message> {
    let st = &mut app.side_panel;
    if !st.open {
        return Task::none();
    }
    st.open = false;
    st.anim = Some(Instant::now());
    st.drag = None;
    save_open(app)
}

fn toggle(app: &mut Halo, tab: Tab) -> Task<Message> {
    if shows(app, tab) { close(app) } else { open_tab(app, tab) }
}

/// Esc: closes the floating panel (a docked one stays).
pub fn on_escape(app: &mut Halo) -> Option<Task<Message>> {
    let st = &app.side_panel;
    (st.open && !st.docked).then(|| close(app))
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let st = &mut app.side_panel;
    match m {
        Msg::Toggle => toggle(app, Tab::UpNext),
        Msg::ToggleLyrics => toggle(app, Tab::Lyrics),
        Msg::Tab(tab) => open_tab(app, tab),
        Msg::Close => close(app),
        Msg::Pin => {
            st.docked = !st.docked;
            save(&app.backend, PREF_DOCKED, st.docked.to_string())
        }
        Msg::ResizeStart => {
            st.resizing = true;
            Task::none()
        }
        Msg::ResizeMove(x) => {
            if st.resizing {
                // The panel's right edge is the window's.
                st.width = (app.main_size.width - x).clamp(MIN_WIDTH, max_width(app.main_size.width));
            }
            Task::none()
        }
        Msg::ResizeEnd => {
            if !st.resizing {
                return Task::none();
            }
            st.resizing = false;
            let w = st.width.round();
            st.width = w;
            Task::batch([save(&app.backend, PREF_WIDTH, w.to_string()), lyrics::recentre(app)])
        }
        Msg::Tick => {
            if !animating(st) {
                st.anim = None;
            }
            Task::none()
        }
        Msg::Loaded(r) => {
            st.loaded = true;
            match r {
                Ok(d) => {
                    st.data = d;
                    st.error = None;
                }
                Err(e) => st.error = Some(e),
            }
            Task::none()
        }
        Msg::DragStart(i) => {
            st.drag = Some(i);
            st.over = Some(i);
            Task::none()
        }
        Msg::DragOver(i) => {
            if st.drag.is_some() {
                st.over = Some(i);
            }
            Task::none()
        }
        Msg::DragEnd => {
            let (Some(from), Some(to)) = (st.drag.take(), st.over.take()) else {
                return Task::none();
            };
            if from == to || from >= st.data.upcoming.len() || to >= st.data.upcoming.len() {
                return Task::none();
            }
            // Show the new order at once; the reload confirms it.
            let item = st.data.upcoming.remove(from);
            st.data.upcoming.insert(to, item);
            edit(app, move |b| player::move_up_next(b, from, to))
        }
        Msg::Remove(queue_id) => {
            st.data.upcoming.retain(|q| q.queue_id != queue_id);
            edit(app, move |b| player::remove_from_queue(b, queue_id))
        }
        Msg::Clear => {
            st.data.upcoming.clear();
            edit(app, player::clear_up_next)
        }
    }
}

/// Run a queue edit off the UI thread, then reload.
fn edit(app: &Halo, f: impl FnOnce(halo_backend::Backend) -> Result<(), String> + Send + 'static) -> Task<Message> {
    bg(
        &app.backend,
        move |b| {
            f(b.clone())?;
            player::get_up_next(&b)
        },
        |r| qm(Msg::Loaded(r)),
    )
}

fn reload(app: &Halo) -> Task<Message> {
    bg(&app.backend, |b| player::get_up_next(&b), |r| qm(Msg::Loaded(r)))
}

/// Player state changed in a way that changes Up next (track, queue
/// length, shuffle), or the app started: reload if Up next is showing.
pub fn on_player_changed(app: &Halo) -> Task<Message> {
    if shows(app, Tab::UpNext) { reload(app) } else { Task::none() }
}

pub fn subscription(app: &Halo) -> Option<Subscription<Message>> {
    let st = &app.side_panel;
    let mut subs = vec![];
    if animating(st) || st.anim.is_some() {
        subs.push(iced::time::every(Duration::from_millis(16)).map(|_| qm(Msg::Tick)));
    }
    if st.drag.is_some() {
        subs.push(event::listen_with(|e, _, _| match e {
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(qm(Msg::DragEnd)),
            _ => None,
        }));
    }
    if st.resizing {
        subs.push(event::listen_with(|e, _, _| match e {
            iced::Event::Mouse(mouse::Event::CursorMoved { position }) => Some(qm(Msg::ResizeMove(position.x))),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(qm(Msg::ResizeEnd)),
            _ => None,
        }));
    }
    (!subs.is_empty()).then(|| Subscription::batch(subs))
}

fn visible(app: &Halo) -> bool {
    app.side_panel.open || animating(&app.side_panel)
}

/// The panel clipped to its slide-in width (it grows from the right edge).
fn sliding(app: &Halo) -> Element<'_, Message> {
    let w = width(app);
    let shown = w * progress(&app.side_panel);
    let panel = container(panel(app)).width(w).height(Length::Fill);
    container(panel)
        .width(shown)
        .height(Length::Fill)
        .clip(true)
        .into()
}

/// Docked: the column beside the page (in the body row), or None.
pub fn docked(app: &Halo) -> Option<Element<'_, Message>> {
    (app.side_panel.docked && visible(app)).then(|| sliding(app))
}

/// Floating: the right-edge layer over the page, or None.
pub fn floating(app: &Halo) -> Option<Element<'_, Message>> {
    (!app.side_panel.docked && visible(app)).then(|| {
        row![Space::new().width(Length::Fill), sliding(app)].height(Length::Fill).into()
    })
}

fn tab_button<'a>(label: &'static str, tab: Tab, active: Tab) -> Element<'a, Message> {
    let on = tab == active;
    button(text(label).size(theme::TITLE).font(if on { theme::SEMIBOLD } else { theme::MEDIUM }))
        .padding(Padding::from([2.0, 0.0]))
        .style(move |_, s| button::Style {
            text_color: if on || matches!(s, button::Status::Hovered) { t().foreground } else { t().muted_fg },
            ..button::Style::default()
        })
        .on_press(qm(Msg::Tab(tab)))
        .into()
}

fn panel(app: &Halo) -> Element<'_, Message> {
    let st = &app.side_panel;
    let pin = tip(
        button(icon_box(if st.docked { Icon::PinOff } else { Icon::Pin }, 16.0, 32.0, 32.0))
            .padding(0)
            .style(theme::btn_mode(st.docked))
            .on_press(qm(Msg::Pin)),
        if st.docked { "Unpin (float over the page)" } else { "Pin beside the page" },
        Position::Left,
    );
    let close = tip(
        button(icon_box(Icon::X, 16.0, 32.0, 32.0))
            .padding(0)
            .style(theme::btn_mode(false))
            .on_press(qm(Msg::Close)),
        if st.docked { "Close" } else { "Close (Esc)" },
        Position::Left,
    );
    let header = row![
        tab_button("Up next", Tab::UpNext, st.tab),
        tab_button("Lyrics", Tab::Lyrics, st.tab),
        ui::fill(),
        pin,
        close,
    ]
    .spacing(16)
    .align_y(Alignment::Center);

    let body = match st.tab {
        Tab::UpNext => up_next(app),
        Tab::Lyrics => lyrics::view(app),
    };
    let content = container(column![header, body].spacing(12).height(Length::Fill))
        .padding(Padding::from([16.0, 16.0]).bottom(0.0).left(16.0 - GRIP_W))
        .width(Length::Fill)
        .height(Length::Fill);

    // Left edge: drag to resize.
    let resizing = st.resizing;
    let grip = mouse_area(container(Space::new()).width(GRIP_W).height(Length::Fill).style(move |_| {
        container::Style {
            background: resizing.then(|| a(t().primary, 0.6).into()),
            ..container::Style::default()
        }
    }))
    .on_press(qm(Msg::ResizeStart))
    .interaction(mouse::Interaction::ResizingHorizontally);

    container(row![grip, content])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(if st.docked { theme::frame } else { theme::side_panel })
        .into()
}

fn up_next(app: &Halo) -> Element<'_, Message> {
    let k = t();
    let st = &app.side_panel;
    let n = st.data.upcoming.len();

    // A book's files play in order: nothing to clear, drag or remove.
    let book = app.player.book.as_deref();
    let clear = button(text("Clear").size(theme::BODY))
        .padding(Padding::from([4.0, 8.0]))
        .style(theme::btn_text(k.muted_fg, k.foreground))
        .on_press_maybe((n > 0 && book.is_none()).then_some(qm(Msg::Clear)));
    let count = row![
        ui::muted(
            if st.data.shuffled {
                format!("{} · shuffled", plural(n as i64, "track", "tracks"))
            } else {
                plural(n as i64, "track", "tracks")
            },
            theme::SMALL
        ),
        ui::fill(),
        clear,
    ]
    .align_y(Alignment::Center);

    let now: Element<'_, Message> = match &st.data.current {
        Some(q) => {
            let playing = app.is_playing();
            column![
                ui::muted(if playing { "Now playing" } else { "Paused" }, theme::SMALL),
                row![
                    app.fades.cover(q.album_art_path.as_deref(), 48.0, theme::R_SM),
                    column![
                        line(title_of(q)).size(theme::BODY).font(theme::MEDIUM).color(k.primary).width(Length::Fill),
                        line(artists_of(q)).size(theme::SMALL).color(k.muted_fg).width(Length::Fill),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    icon(if playing { Icon::Pause } else { Icon::Play }, 14.0).color(k.primary),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            ]
            .spacing(8)
            .into()
        }
        None => Space::new().height(0).into(),
    };

    let list: Element<'_, Message> = if let Some(e) = &st.error {
        container(text(e.as_str()).size(theme::SMALL).color(k.destructive)).padding(8).into()
    } else if st.loaded && n == 0 {
        let note = if book.is_some() { "This is the last file of the book." } else { "Nothing up next. Add songs from their row's + button." };
        container(ui::muted(note, theme::BODY))
            .padding(Padding::from([16.0, 0.0]))
            .into()
    } else {
        let drag = st.drag;
        let over = st.over;
        crate::pages::common::vlist(SCROLL_KEY.into(), &app.pages.scroll, n, ROW_H, 8.0, move |i| {
            up_next_row(&st.data.upcoming[i], i, drag, over, book)
        })
    };

    let mut col = column![count].spacing(16).height(Length::Fill);
    if st.data.current.is_some() {
        col = col.push(now);
    }
    if n > 0 {
        col = col.push(ui::muted("Up next", theme::SMALL));
    }
    col.push(list).into()
}

fn title_of(q: &QueueTrack) -> String {
    q.title
        .clone()
        .unwrap_or_else(|| q.file_path.rsplit(['/', '\\']).next().unwrap_or(&q.file_path).to_string())
}

fn artists_of(q: &QueueTrack) -> String {
    if q.artists.is_empty() { "Unknown artist".into() } else { q.artists.join(", ") }
}

fn up_next_row<'a>(q: &'a QueueTrack, i: usize, drag: Option<usize>, over: Option<usize>, book: Option<&str>) -> Element<'a, Message> {
    let k = t();
    let dragged = drag == Some(i);
    let drop_here = drag.is_some() && over == Some(i) && drag != Some(i);
    let grip = mouse_area(center(icon(Icon::GripVertical, 14.0).color(a(k.muted_fg, 0.6))).width(20).height(40))
        .on_press(qm(Msg::DragStart(i)))
        .interaction(mouse::Interaction::Grab);
    let remove = tip(
        button(icon_box(Icon::X, 14.0, 28.0, 28.0))
            .padding(0)
            .style(theme::btn_icon)
            .on_press(qm(Msg::Remove(q.queue_id))),
        "Remove",
        Position::Left,
    );
    let play = match book {
        Some(key) => crate::pages::audiobooks::am(crate::pages::audiobooks::AMsg::Play(key.to_string(), Some(q.track_id))),
        None => Message::Player(PlayerCmd::PlayQueueIndex(q.position)),
    };
    let grip: Element<'a, Message> = if book.is_some() { Space::new().width(4).into() } else { grip.into() };
    let remove: Element<'a, Message> = if book.is_some() { Space::new().into() } else { remove };
    let content = row![
        grip,
        art(q.album_art_path.as_deref(), 40.0, theme::R_SM),
        column![
            line(title_of(q)).size(theme::BODY).width(Length::Fill),
            line(artists_of(q)).size(theme::SMALL).color(k.muted_fg).width(Length::Fill),
        ]
        .spacing(2)
        .width(Length::Fill),
        iced::widget::hover(Space::new().width(28).height(28), remove),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    // Drop line above the row the dragged one will take the place of.
    let line_el = container(Space::new())
        .width(Length::Fill)
        .height(2)
        .style(move |_| container::Style {
            background: drop_here.then(|| t().primary.into()),
            ..container::Style::default()
        });
    column![
        line_el,
        surface(content)
            .width(Length::Fill)
            .height(ROW_H - 2.0)
            .padding(Padding::from([0.0, 4.0]))
            .opacity(if dragged { 0.4 } else { 1.0 })
            .on_enter(qm(Msg::DragOver(i)))
            .on_double_click(play)
            .style(move |s| container::Style {
                background: s.hovered.then(|| a(t().muted, 0.35).into()),
                border: theme::no_border(theme::R_MD),
                ..container::Style::default()
            }),
    ]
    .into()
}
