//! Mini player window: one always-on-top window you can resize freely
//! (280×30 up to 480×600). What it shows depends on its size:
//!
//! - **Strip** (height < 76): the classic one-liner. Left: 6px volume fill
//!   bar (drag to set). Middle: art + two-line looping marquee that
//!   cross-fades to prev / play / next + time / seek / time when the pointer
//!   moves past the art. Right: 12px expand button. A 2px red progress bar
//!   runs along the bottom.
//! - **Card** (76 ≤ height < 150): cover on the left; title, artist · album,
//!   and transport + seek (+ volume when wide) on the right.
//! - **Full** (height ≥ 150): big cover on top, title, artist · album, seek,
//!   shuffle / prev / play / next / repeat, volume.
//!
//! Drag anywhere to move; thin invisible edges resize; double-click restores
//! the main window (so do the expand button and Ctrl+M). Size and position are
//! saved (`commands::mini`).

use std::time::Duration;

use halo_backend::commands::mini as prefs;
use halo_core::queue::RepeatMode;
use iced::widget::{
    button, center, column, container, mouse_area, row, slider, stack, svg, text, tooltip::Position, vertical_slider,
    Space,
};
use iced::{window, Alignment, Element, Length, Padding, Point, Size, Subscription, Task};

use crate::app::{Halo, Message, PlayerCmd};
use crate::format::duration_u;
use crate::icons::{icon, Icon};
use crate::theme::{self, a, t};
use crate::widgets::line;

const DRAG_THRESHOLD: f32 = 4.0;
/// Smallest / largest window (logical px).
const W: f32 = prefs::MINI_W as f32;
const H: f32 = prefs::MINI_H as f32;
const MAX_W: f32 = prefs::MAX_W as f32;
const MAX_H: f32 = prefs::MAX_H as f32;
/// Heights where the layout changes.
pub const CARD_AT: f32 = 76.0;
pub const FULL_AT: f32 = 150.0;

/// What the window shows at its current size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Strip,
    Card,
    Full,
}

/// The layout for a window of `h` logical px tall (width doesn't change the
/// layout, only how much room it has).
pub fn layout_for(h: f32) -> Layout {
    if h < CARD_AT {
        Layout::Strip
    } else if h < FULL_AT {
        Layout::Card
    } else {
        Layout::Full
    }
}

#[derive(Default)]
pub struct State {
    hovered: bool,
    scrub: Option<u64>,
    expand_press: Option<Point>,
    expand_last: Point,
    expand_dragged: bool,
    move_token: u64,
    pending_pos: Option<Point>,
    /// Waiting for the main window's scale factor before opening.
    opening: bool,
    /// Scale factor the window was opened with: positions are stored in
    /// physical pixels (as the Tauri build did) but iced works in logical.
    scale: f32,
    /// Current window size (logical px); drives the layout.
    pub size: Size,
    size_token: u64,
    pending_size: Option<Size>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Move(Point),
    Leave,
    Drag,
    Restore,
    Volume(f32),
    Scrub(u64),
    Commit,
    ExpandPress,
    ExpandMove(Point),
    ExpandRelease,
    SavePos(u64),
    SaveSize(u64),
    /// Second half of [`open`]: the main window's scale factor arrived.
    OpenWith(f32),
}

fn mm(m: Msg) -> Message {
    Message::Mini(m)
}

fn bottom_right(win: Size, monitor: Size) -> Point {
    // 8px from the right edge; 56px clears most taskbars / docks.
    Point::new(monitor.width - win.width - 8.0, monitor.height - win.height - 56.0)
}

/// Open the mini window (or focus it if it's already open). The saved
/// position is in physical pixels, so first fetch the display scale factor
/// (from the main window) and open in [`open_with`].
pub fn open(app: &mut Halo) -> Task<Message> {
    if let Some(id) = app.mini_id {
        return window::gain_focus(id);
    }
    if app.mini.opening {
        return Task::none();
    }
    app.mini.opening = true;
    match app.main_id {
        Some(main) => window::scale_factor(main).map(|s| mm(Msg::OpenWith(s))),
        None => Task::done(mm(Msg::OpenWith(1.0))),
    }
}

fn open_with(app: &mut Halo, scale: f32) -> Task<Message> {
    if let Some(id) = app.mini_id {
        return window::gain_focus(id);
    }
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let aot = prefs::always_on_top(app.backend.db());
    let phys = |v: f32| (v * scale).round() as i32;
    let (w, h) = prefs::read_size(app.backend.db());
    let size = Size::new(w as f32, h as f32);
    let position = match prefs::open_position_physical(app.backend.db(), phys(size.width), phys(size.height), phys(8.0)) {
        Some((x, y)) => window::Position::Specific(Point::new(x as f32 / scale, y as f32 / scale)),
        None if cfg!(target_os = "macos") => window::Position::Centered,
        None => window::Position::SpecificWith(bottom_right),
    };
    let settings = window::Settings {
        size,
        min_size: Some(Size::new(W, H)),
        max_size: Some(Size::new(MAX_W, MAX_H)),
        position,
        resizable: true,
        decorations: false,
        // Lets GTK/Wayland honour a 30px tall window. Linux only: on Windows
        // a transparent wgpu surface can leave the window invisible.
        transparent: cfg!(target_os = "linux"),
        level: if aot { window::Level::AlwaysOnTop } else { window::Level::Normal },
        exit_on_close_request: false,
        icon: crate::app_icon(),
        #[cfg(windows)]
        platform_specific: window::settings::PlatformSpecific {
            skip_taskbar: true,
            corner_preference: window::settings::platform::CornerPreference::DoNotRound,
            ..Default::default()
        },
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: halo_backend::APP_IDENTIFIER.into(),
            ..Default::default()
        },
        ..window::Settings::default()
    };
    let (id, task) = window::open(settings);
    app.mini_id = Some(id);
    app.mini = State {
        scale,
        size,
        ..State::default()
    };
    // Wayland may map the window after `open`; re-apply always-on-top a few
    // times (the old Tauri build retried at ~100ms–2s for the same reason).
    let level = if aot { window::Level::AlwaysOnTop } else { window::Level::Normal };
    let retries = [100u64, 250, 500, 1000, 2000].map(move |ms| {
        Task::perform(tokio::time::sleep(Duration::from_millis(ms)), move |_| ())
            .then(move |_| window::set_level::<Message>(id, level))
    });
    Task::batch([task.then(window::gain_focus)].into_iter().chain(retries))
}

/// Mini window resized: remember the size and re-lay-out (saved debounced).
pub fn on_resized(app: &mut Halo, size: Size) -> Task<Message> {
    let st = &mut app.mini;
    st.size = size;
    st.size_token += 1;
    st.pending_size = Some(size);
    let token = st.size_token;
    Task::perform(tokio::time::sleep(Duration::from_millis(300)), move |_| mm(Msg::SaveSize(token)))
}

/// Mini window moved: save its position (debounced 300ms).
pub fn on_moved(app: &mut Halo, pos: Point) -> Task<Message> {
    app.mini.move_token += 1;
    app.mini.pending_pos = Some(pos);
    let token = app.mini.move_token;
    Task::perform(tokio::time::sleep(Duration::from_millis(300)), move |_| mm(Msg::SavePos(token)))
}

pub fn subscription(_app: &Halo) -> Option<Subscription<Message>> {
    None
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let st = &mut app.mini;
    match m {
        Msg::Move(p) => {
            if !st.hovered && p.x > strip_art(st.size.height) {
                st.hovered = true;
            }
            Task::none()
        }
        Msg::Leave => {
            st.hovered = false;
            Task::none()
        }
        Msg::Drag => match app.mini_id {
            Some(id) => window::drag(id),
            None => Task::none(),
        },
        Msg::Restore => app.restore_main(),
        Msg::Volume(v) => app.update(Message::Player(PlayerCmd::SetVolume(v.clamp(0.0, 1.0)))),
        Msg::Scrub(ms) => {
            st.scrub = Some(ms);
            Task::none()
        }
        Msg::Commit => match st.scrub.take() {
            Some(ms) => app.update(Message::Player(PlayerCmd::Seek(ms))),
            None => Task::none(),
        },
        Msg::ExpandPress => {
            st.expand_press = Some(st.expand_last);
            st.expand_dragged = false;
            Task::none()
        }
        Msg::ExpandMove(p) => {
            st.expand_last = p;
            let Some(start) = st.expand_press else { return Task::none() };
            if !st.expand_dragged
                && ((p.x - start.x).abs() > DRAG_THRESHOLD || (p.y - start.y).abs() > DRAG_THRESHOLD)
            {
                st.expand_dragged = true;
                st.expand_press = None;
                return match app.mini_id {
                    Some(id) => window::drag(id),
                    None => Task::none(),
                };
            }
            Task::none()
        }
        Msg::ExpandRelease => {
            let was_pressed = st.expand_press.take().is_some();
            if was_pressed && !st.expand_dragged {
                return app.restore_main();
            }
            Task::none()
        }
        Msg::SavePos(token) => {
            if token != st.move_token {
                return Task::none();
            }
            let Some(p) = st.pending_pos.take() else { return Task::none() };
            let scale = if st.scale > 0.0 { st.scale } else { 1.0 };
            let (x, y) = ((p.x * scale).round() as i32, (p.y * scale).round() as i32);
            // Like the Tauri build: a window dropped partly off-screen or
            // under the taskbar snaps back into the work area (Windows).
            let (w, h) = ((st.size.width * scale).round() as i32, (st.size.height * scale).round() as i32);
            let (cx, cy) = match prefs::work_area_near(x + w / 2, y + h / 2) {
                Some(area) => prefs::clamp_into(x, y, w, h, area),
                None => (x, y),
            };
            let save = crate::app::fire(&app.backend, move |b| prefs::save_position(b.db(), cx, cy));
            match app.mini_id {
                Some(id) if (cx, cy) != (x, y) => Task::batch([
                    window::move_to(id, Point::new(cx as f32 / scale, cy as f32 / scale)),
                    save,
                ]),
                _ => save,
            }
        }
        Msg::SaveSize(token) => {
            if token != st.size_token {
                return Task::none();
            }
            let Some(sz) = st.pending_size.take() else { return Task::none() };
            crate::app::fire(&app.backend, move |b| prefs::save_size(b.db(), sz.width as f64, sz.height as f64))
        }
        Msg::OpenWith(scale) => {
            st.opening = false;
            open_with(app, scale)
        }
    }
}

static SVG_TRIANGLE: std::sync::LazyLock<svg::Handle> = std::sync::LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 6 8"><path d="M0 0 L6 4 L0 8 Z" fill="currentColor"/></svg>"#
            .as_slice(),
    )
});

/// The strip's cover side: grows with the window height (30 → 54 px).
fn strip_art(h: f32) -> f32 {
    h.clamp(H, 54.0)
}

/// What the layouts show about the current song and playback.
struct Info {
    title: String,
    album: String,
    composer: Option<String>,
    artist: String,
    art: Option<String>,
    has_track: bool,
    playing: bool,
    duration: u64,
    pos: u64,
    /// Playing an audiobook: back / forward skip seconds.
    book: bool,
}

fn info(app: &Halo) -> Info {
    let p = &app.player;
    let track = p.current_track.as_ref();
    Info {
        title: track.and_then(|t| t.title.clone()).unwrap_or_else(|| "No track playing".into()),
        album: track.and_then(|t| t.album_name.clone()).unwrap_or_default(),
        composer: track.map(|t| t.composers.join(", ")).filter(|s| !s.is_empty()),
        artist: track
            .map(|t| t.artists.join(", "))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "—".into()),
        art: track.and_then(|t| t.album_art_path.clone()),
        has_track: track.is_some(),
        playing: app.is_playing(),
        duration: p.player.duration_ms.unwrap_or(0),
        pos: app.mini.scrub.unwrap_or(p.player.position_ms),
        book: track.is_some_and(|t| t.book_key.is_some()),
    }
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    let size = app.mini.size;
    let layout = layout_for(size.height);
    let body = match layout {
        Layout::Strip => strip_view(app, size),
        Layout::Card => card_view(app, size),
        Layout::Full => full_view(app, size),
    };
    let body: Element<'_, Message> = if layout == Layout::Strip {
        body // has its own hover / drag handling
    } else {
        mouse_area(container(body).width(Length::Fill).height(Length::Fill).style(theme::page))
            .on_press(mm(Msg::Drag))
            .on_double_click(mm(Msg::Restore))
            .into()
    };
    // Thin invisible resize edges (thinner on the strip, which has little room).
    match app.mini_id {
        Some(id) => stack![body, crate::app::edge_handles(id, if layout == Layout::Strip { 3.0 } else { 5.0 })]
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        None => body,
    }
}

// ── Shared pieces ─────────────────────────────────────────────────────────────

fn time_label<'a>(s: String, right: bool) -> Element<'a, Message> {
    let tx = text(s).size(theme::SMALL).color(t().muted_fg).width(34);
    if right { tx.align_x(iced::alignment::Horizontal::Right).into() } else { tx.into() }
}

/// prev / play-pause / next.
fn transport<'a>(app: &Halo, i: &Info, icon_px: f32, play_px: f32) -> Element<'a, Message> {
    let p = &app.player;
    let skip = |ic: Icon, c: PlayerCmd| {
        button(icon(ic, icon_px))
            .padding(0)
            .style(theme::btn_icon)
            .on_press_maybe(i.has_track.then_some(Message::Player(c)))
    };
    // An audiobook: skip seconds (the Settings → Audiobooks lengths) instead of changing file.
    let ab = &app.pages.audiobooks;
    let seconds = |ic: Icon, forward: bool, secs: i64| -> Element<'a, Message> {
        use crate::pages::audiobooks::{am, AMsg};
        crate::ui::tip(
            button(
                row![icon(ic, icon_px), text(secs.to_string()).size(theme::SMALL)].spacing(2).align_y(Alignment::Center),
            )
            .padding(0)
            .style(theme::btn_icon)
            .on_press(am(AMsg::Skip(forward))),
            format!("{} {secs} s", if forward { "Forward" } else { "Back" }),
            Position::Bottom,
        )
    };
    let play_icon: Element<'a, Message> = if i.playing {
        icon(Icon::Pause, play_px * 0.5).into()
    } else {
        container(icon(Icon::Play, play_px * 0.5)).padding(Padding::ZERO.left(2.0)).into()
    };
    let play_enabled = i.has_track || p.player.status != halo_backend::audio::PlaybackStatus::Stopped;
    row![
        if i.book { seconds(Icon::RotateCcw, false, ab.skip_back_s()) } else { skip(Icon::SkipBack, PlayerCmd::Previous).into() },
        button(center(play_icon).width(play_px).height(play_px))
            .padding(0)
            .style(theme::btn_play)
            .on_press_maybe(play_enabled.then_some(Message::Player(PlayerCmd::TogglePlay))),
        if i.book { seconds(Icon::RotateCw, true, ab.skip_forward_s()) } else { skip(Icon::SkipForward, PlayerCmd::Next).into() },
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

/// time · seek bar · time.
fn seek_row<'a>(app: &Halo, i: &Info) -> Element<'a, Message> {
    let max = i.duration.max(1) as f64;
    let seek: Element<'a, Message> = if i.has_track && i.duration > 0 {
        slider(0.0..=max, (i.pos as f64).min(max), move |v| mm(Msg::Scrub(v as u64)))
            .on_release(mm(Msg::Commit))
            .width(Length::Fill)
            .style(theme::slider_style)
            .into()
    } else {
        slider(0.0..=1.0_f64, 0.0, |_| Message::Noop).width(Length::Fill).style(theme::slider_style).into()
    };
    row![
        time_label(duration_u(Some(i.pos)), true),
        seek,
        time_label(duration_u(app.player.player.duration_ms), false)
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// The 6px volume fill bar down the left edge (drag to set), shared by every layout.
fn volume_bar<'a>(app: &Halo) -> Element<'a, Message> {
    vertical_slider(0.0..=1.0_f32, app.player.player.volume, |v| mm(Msg::Volume(v)))
        .step(0.01_f32)
        .width(6)
        .height(Length::Fill)
        .style(|_, _| {
            let k = t();
            iced::widget::slider::Style {
                rail: iced::widget::slider::Rail {
                    backgrounds: (k.primary.into(), k.muted.into()),
                    width: 6.0,
                    border: theme::no_border(0.0),
                },
                handle: iced::widget::slider::Handle {
                    shape: iced::widget::slider::HandleShape::Rectangle { width: 0, border_radius: 0.0.into() },
                    background: iced::Color::TRANSPARENT.into(),
                    border_width: 0.0,
                    border_color: iced::Color::TRANSPARENT,
                },
            }
        })
        .into()
}

/// 🔈 and a horizontal volume slider (Full layout only; the other layouts use [`volume_bar`]).
fn volume_row<'a>(app: &Halo) -> Element<'a, Message> {
    let v = app.player.player.volume;
    row![
        icon(if v > 0.0 { Icon::Volume2 } else { Icon::VolumeX }, 13.0).color(t().muted_fg),
        slider(0.0..=1.0_f32, v, |v| mm(Msg::Volume(v))).step(0.01_f32).width(Length::Fill).style(theme::slider_style),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// Small "back to the full window" button (card and full layouts).
fn expand_btn<'a>() -> Element<'a, Message> {
    crate::ui::tip(
        button(crate::ui::icon_box::<Message>(Icon::PictureInPicture2, 13.0, 24.0, 24.0))
            .padding(0)
            .style(theme::btn_icon)
            .on_press(mm(Msg::Restore)),
        "Restore full window (Ctrl+M)",
        Position::Bottom,
    )
}

/// The old strip's two lines: "title · movie (album)", then "composer · artist" (artist alone when there
/// is no composer). `fill` lets the second part of each line take the rest of the width and scroll;
/// otherwise both parts shrink to their text (centered views), each at most half of `text_w`.
fn name_lines<'a>(i: &Info, title_size: f32, text_w: f32, fill: bool) -> Element<'a, Message> {
    let k = t();
    let dot = || text("·").size(theme::SMALL).color(a(k.muted_fg, 0.6));
    let first_w = if fill { text_w * 0.6 } else { text_w * 0.5 };
    let second = |s: String, w: f32| -> Element<'a, Message> {
        let l = line(s).size(theme::SMALL).color(k.muted_fg);
        if fill { l.width(Length::Fill).looping().into() } else { l.max_width(w).into() }
    };
    let mut l1 = row![line(i.title.clone())
        .size(title_size)
        .font(theme::SEMIBOLD)
        .color(if i.has_track { k.foreground } else { a(k.foreground, 0.4) })
        .max_width(first_w)]
    .spacing(4)
    .align_y(Alignment::Center);
    if !i.album.is_empty() {
        l1 = l1.push(dot()).push(second(i.album.clone(), text_w * 0.5));
    }
    let mut l2 = row![].spacing(4).align_y(Alignment::Center);
    match (&i.composer, i.artist != "—") {
        (Some(c), has_artist) => {
            l2 = l2.push(line(c.clone()).size(theme::SMALL).color(k.muted_fg).max_width(first_w));
            if has_artist {
                l2 = l2.push(dot()).push(second(i.artist.clone(), text_w * 0.5));
            }
        }
        (None, true) => l2 = l2.push(second(i.artist.clone(), text_w)),
        (None, false) => {}
    }
    let lines = column![l1.width(if fill { Length::Fill } else { Length::Shrink }), l2.width(if fill { Length::Fill } else { Length::Shrink })].spacing(2);
    if fill { lines.width(Length::Fill).into() } else { lines.align_x(Alignment::Center).into() }
}

// ── Card (76 ≤ height < 150) ──────────────────────────────────────────────────

fn card_view<'a>(app: &Halo, size: Size) -> Element<'a, Message> {
    let i = info(app);
    let pad = 8.0;
    let side = (size.height - 2.0 * pad).clamp(40.0, size.width * 0.42);
    let cover = app.fades.cover(i.art.as_deref(), side, theme::R_MD);
    let text_w = (size.width - side - 6.0 - 2.0 * pad - 12.0 - 30.0).max(60.0);
    let names = name_lines(&i, theme::BODY, text_w, true);
    let controls = row![transport(app, &i, 15.0, 24.0), seek_row(app, &i)].spacing(10).align_y(Alignment::Center);
    let text_col = column![
        row![names, expand_btn()].spacing(6).align_y(Alignment::Start),
        Space::new().height(Length::Fill),
        controls,
    ]
    .spacing(2)
    .height(Length::Fill)
    .width(Length::Fill);
    row![volume_bar(app), row![cover, text_col].spacing(12).padding(pad).height(Length::Fill).width(Length::Fill)]
        .height(Length::Fill)
        .into()
}

// ── Full (height ≥ 150) ───────────────────────────────────────────────────────

fn full_view<'a>(app: &Halo, size: Size) -> Element<'a, Message> {
    let p = &app.player;
    let i = info(app);
    let side = (size.width - 24.0).min(size.height - 220.0).clamp(60.0, 440.0);
    let cover = app.fades.cover(i.art.as_deref(), side, theme::R_LG);
    let centered = |el: Element<'a, Message>| -> Element<'a, Message> { container(el).width(Length::Fill).align_x(Alignment::Center).into() };
    let names = name_lines(&i, theme::BODY, size.width - 40.0, false);
    let mode = |ic: Icon, active: bool, label: &'static str, m: Message| {
        crate::ui::tip(
            button(center(icon(ic, 14.0)).width(28).height(28)).padding(0).style(theme::btn_mode(active)).on_press(m),
            label,
            Position::Top,
        )
    };
    let controls = row![
        mode(Icon::Shuffle, p.shuffle, "Shuffle", Message::Player(PlayerCmd::SetShuffle(!p.shuffle))),
        transport(app, &i, 16.0, 30.0),
        mode(
            if p.repeat == RepeatMode::One { Icon::Repeat1 } else { Icon::Repeat },
            p.repeat != RepeatMode::Off,
            "Repeat",
            Message::Player(PlayerCmd::CycleRepeat)
        ),
    ]
    .spacing(14)
    .align_y(Alignment::Center);
    let col = column![
        row![Space::new().width(Length::Fill), expand_btn()].height(24),
        centered(cover),
        centered(names),
        seek_row(app, &i),
        centered(controls.into()),
        volume_row(app),
    ]
    .spacing(8)
    .padding(Padding::new(6.0).bottom(12.0).left(12.0).right(12.0))
    .width(Length::Fill)
    .height(Length::Fill);
    col.into()
}

// ── Strip (height < 76) ───────────────────────────────────────────────────────

fn strip_view<'a>(app: &Halo, size: Size) -> Element<'a, Message> {
    let k = t();
    let st = &app.mini;
    let i = info(app);
    let h = size.height;
    let art = strip_art(h);
    let text_w = (size.width * 0.42).clamp(120.0, 240.0);

    let vol = volume_bar(app);

    // ── Default layer: art + two marquee lines ───────────────────────────────
    let dot = || text("·").size(theme::SMALL).color(a(k.muted_fg, 0.6));
    let mut l1 = row![line(i.title.clone())
        .size(theme::SMALL)
        .font(theme::MEDIUM)
        .line_height_px(13.0)
        .color(if i.has_track { k.foreground } else { a(k.foreground, 0.4) })
        .max_width(text_w)]
    .spacing(4)
    .align_y(Alignment::Center);
    if !i.album.is_empty() {
        l1 = l1.push(dot()).push(
            line(i.album.clone())
                .size(theme::SMALL)
                .line_height_px(13.0)
                .color(k.muted_fg)
                .width(Length::Fill)
                .looping(),
        );
    }
    let l2: Element<'a, Message> = match i.composer.clone() {
        Some(c) => {
            let mut r = row![line(c)
                .size(theme::SMALL)
                .line_height_px(11.0)
                .color(k.muted_fg)
                .max_width(text_w)]
            .spacing(4)
            .align_y(Alignment::Center);
            if i.artist != "—" {
                r = r.push(dot()).push(
                    line(i.artist.clone())
                        .size(theme::SMALL)
                        .line_height_px(11.0)
                        .color(k.muted_fg)
                        .width(Length::Fill)
                        .looping(),
                );
            }
            r.into()
        }
        None => line(i.artist.clone())
            .size(theme::SMALL)
            .line_height_px(11.0)
            .color(k.muted_fg)
            .width(Length::Fill)
            .looping()
            .into(),
    };
    let default_layer = row![
        app.fades.cover(i.art.as_deref(), art, 0.0),
        column![l1, l2].spacing(1).width(Length::Fill).padding(Padding::ZERO.bottom(2.0)),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .height(Length::Fill);

    // ── Control layer ─────────────────────────────────────────────────────────
    let control_layer = row![transport(app, &i, 13.0, 20.0), seek_row(app, &i)]
        .spacing(8)
        .padding(Padding::ZERO.left(6.0))
        .align_y(Alignment::Center)
        .height(Length::Fill);

    // Hover gate: only once the pointer moves past the art.
    let content: Element<'a, Message> = if st.hovered {
        control_layer.into()
    } else {
        default_layer.into()
    };
    let content = mouse_area(container(content).width(Length::Fill).height(Length::Fill))
        .on_move(|p| mm(Msg::Move(p)))
        .on_exit(mm(Msg::Leave))
        .on_press(mm(Msg::Drag))
        .on_double_click(mm(Msg::Restore));

    // ── Expand button (12px) ──────────────────────────────────────────────────
    let expand = mouse_area(
        crate::widgets::surface(
            center(
                svg(SVG_TRIANGLE.clone())
                    .width(6)
                    .height(8)
                    .style(|_, s| iced::widget::svg::Style {
                        color: Some(if matches!(s, iced::widget::svg::Status::Hovered) {
                            t().foreground
                        } else {
                            t().muted_fg
                        }),
                    }),
            )
            .width(12)
            .height(Length::Fill),
        )
        .style(|s| iced::widget::container::Style {
            background: Some(a(t().muted, if s.hovered { 0.7 } else { 0.4 }).into()),
            ..Default::default()
        }),
    )
    .on_press(mm(Msg::ExpandPress))
    .on_move(|p| mm(Msg::ExpandMove(p)))
    .on_release(mm(Msg::ExpandRelease));
    let expand = crate::ui::tip(expand, "Restore full window (Ctrl+M)", Position::Top);

    let strip = row![vol, content, expand].height(Length::Fill).width(Length::Fill);

    // ── Red progress bar (default layer only) ────────────────────────────────
    let mut layers = stack![container(strip).style(theme::page)];
    if !st.hovered {
        let pct = if i.duration > 0 { (i.pos as f32 / i.duration as f32).clamp(0.0, 1.0) } else { 0.0 };
        let bar = crate::ui::progress(pct, 2.0, theme::RED_500, 0.0);
        layers = layers.push(
            column![
                Space::new().height(Length::Fill),
                row![
                    Space::new().width(6.0 + art),
                    container(bar).width(Length::Fill).height(2).style(|_| iced::widget::container::Style {
                        background: Some(a(theme::RED_900, 0.3).into()),
                        ..Default::default()
                    }),
                ],
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        );
    }
    layers.width(Length::Fill).height(Length::Fill).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_follows_the_height() {
        assert_eq!(layout_for(30.0), Layout::Strip);
        assert_eq!(layout_for(CARD_AT - 0.5), Layout::Strip);
        assert_eq!(layout_for(CARD_AT), Layout::Card);
        assert_eq!(layout_for(FULL_AT - 0.5), Layout::Card);
        assert_eq!(layout_for(FULL_AT), Layout::Full);
        assert_eq!(layout_for(600.0), Layout::Full);
    }

    #[test]
    fn strip_art_grows_with_the_window() {
        assert_eq!(strip_art(30.0), 30.0);
        assert_eq!(strip_art(48.0), 48.0);
        assert_eq!(strip_art(75.0), 54.0); // capped
    }
}
