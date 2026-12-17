//! Lyrics, the side panel's second tab (`side_panel.rs`): synced (LRC)
//! lyrics with the active line highlighted and kept centred, click-to-seek;
//! plain lyrics; manual edit (plain / LRC); and a search of the three
//! providers with candidate cards. Local lyrics load on every track change;
//! the online fetch only runs while the lyrics are shown (this tab, or
//! full-screen now playing), see `on_shown`.

use std::time::Duration;

use halo_backend::commands::lyrics::{self, LyricsCandidate, LyricsLine, LyricsResult};
use iced::widget::{
    button, center, column, container, row, scrollable, text, text_editor, text_input, Space,
};
use iced::{Alignment, Element, Length, Padding, Subscription, Task};

use crate::app::{bg, Halo, Message, PlayerCmd};
use crate::components::side_panel::{self, Tab};
use crate::icons::{icon, Icon};
use crate::route::{Route, SettingsTab};
use crate::theme::{self, a, t};
use crate::ui::{self, badge, spin, spin_angle, Spinner};
use crate::widgets::{line, surface};

const SCROLL_ID: &str = "lyrics-scroll";
/// Lines: `TITLE` text, this line height, this gap.
const LINE_HEIGHT: f32 = 1.5;
const LINE_GAP: f32 = 12.0;
const TOP_PAD: f32 = 24.0;
const BOTTOM_PAD: f32 = 200.0;
/// Average glyph width in ems, for guessing where lines wrap.
const EM_PER_CHAR: f32 = 0.55;

#[derive(Default)]
pub struct State {
    track_id: Option<i64>,
    lyrics: Option<LyricsResult>,
    loading: bool,
    fetching: bool,
    /// Nothing local and never searched: fetch once the lyrics are shown.
    needs_online: bool,
    not_found: bool,
    error: Option<String>,
    editing: bool,
    draft: text_editor::Content,
    saving: bool,
    searching: bool,
    form: [String; 3],
    candidates: Vec<LyricsCandidate>,
    search_done: bool,
    active: Option<usize>,
    /// Lines view: viewport and content heights (from scrolling), 0 = unknown.
    viewport: f32,
    content: f32,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Local(i64, Result<LyricsResult, String>),
    Online(i64, Result<LyricsResult, String>),
    FetchOnline,
    EnterSearch,
    Cancel,
    Form(usize, String),
    Search,
    Candidates(i64, Result<Vec<LyricsCandidate>, String>),
    Use(usize),
    StartEdit,
    Edit(text_editor::Action),
    Save,
    Saved(Result<(), String>),
    Seek(u64),
    Scrolled(f32, f32),
    /// lrc.red's lyrics are credited with a link back to its site.
    OpenLrcRed,
}

fn lm(m: Msg) -> Message {
    Message::Lyrics(m)
}

fn source_label(s: &str) -> &str {
    match s {
        "database" => "From tag / saved",
        "lrc_file" => "From .lrc file",
        "lrclib" => "From LRCLIB",
        "lrcred" => "From lrc.red",
        other => other,
    }
}

const LRCRED_URL: &str = "https://lrc.red";

/// A small "lrc.red" link (credit wherever its lyrics show).
pub fn lrcred_link<'a>() -> Element<'a, Message> {
    button(text("lrc.red").size(theme::SMALL))
        .padding(0)
        .style(theme::btn_link)
        .on_press(lm(Msg::OpenLrcRed))
        .into()
}

/// The current lyrics came from lrc.red.
pub fn is_from_lrcred(app: &Halo) -> bool {
    has_lyrics(&app.lyrics.lyrics) && app.lyrics.lyrics.as_ref().is_some_and(|l| l.source == "lrcred")
}

fn provider_label(s: &str) -> &str {
    match s {
        "lrclib" => "LRCLIB",
        "lrcred" => "lrc.red",
        other => other,
    }
}

fn lrc_time(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{:02}:{:02}.{:02}", secs / 60, secs % 60, (ms % 1000) / 10)
}

fn has_lyrics(l: &Option<LyricsResult>) -> bool {
    l.as_ref()
        .is_some_and(|l| l.source != "none" && l.source != "not_found" && !l.lines.is_empty())
}

fn reset_search(st: &mut State) {
    st.candidates.clear();
    st.search_done = false;
    st.not_found = false;
    st.error = None;
}

/// The lyrics are on screen: the panel's Lyrics tab or full screen.
pub fn shown(app: &Halo) -> bool {
    side_panel::shows(app, Tab::Lyrics) || app.fullscreen.open
}

fn load_local(app: &mut Halo, id: i64) -> Task<Message> {
    let st = &mut app.lyrics;
    st.loading = true;
    st.fetching = false;
    st.needs_online = false;
    st.editing = false;
    st.searching = false;
    st.active = None;
    st.content = 0.0;
    reset_search(st);
    bg(
        &app.backend,
        move |b| lyrics::get_lyrics(b, id),
        move |r| lm(Msg::Local(id, r)),
    )
}

fn fetch_online(app: &mut Halo, id: i64) -> Task<Message> {
    let st = &mut app.lyrics;
    st.fetching = true;
    st.needs_online = false;
    st.not_found = false;
    st.error = None;
    bg(
        &app.backend,
        move |b| lyrics::fetch_lyrics_online(b, id),
        move |r| lm(Msg::Online(id, r)),
    )
}

/// What the full-screen now-playing view shows beside the cover.
pub enum Excerpt<'a> {
    Loading,
    /// Synced lyrics: `lines[range]` around the `active` line (None: the
    /// song hasn't reached the first line yet).
    Synced {
        lines: &'a [LyricsLine],
        range: std::ops::Range<usize>,
        active: Option<usize>,
    },
    Plain(&'a [LyricsLine]),
    None,
}

/// Lines shown before / after the active synced line.
pub const EXCERPT_BEFORE: usize = 2;
pub const EXCERPT_AFTER: usize = 3;

pub fn excerpt(app: &Halo) -> Excerpt<'_> {
    let st = &app.lyrics;
    if st.loading || (st.fetching && !has_lyrics(&st.lyrics)) {
        return Excerpt::Loading;
    }
    match st.lyrics.as_ref().filter(|_| has_lyrics(&st.lyrics)) {
        Some(l) if l.synced => Excerpt::Synced {
            lines: &l.lines,
            range: excerpt_range(l.lines.len(), st.active, EXCERPT_BEFORE, EXCERPT_AFTER),
            active: st.active,
        },
        Some(l) => Excerpt::Plain(&l.lines),
        None => Excerpt::None,
    }
}

/// Indices around `active`: `before` lines above, `after` below, clipped to
/// `0..len`. Before the first line: the first `after + 1` lines.
pub fn excerpt_range(len: usize, active: Option<usize>, before: usize, after: usize) -> std::ops::Range<usize> {
    match active {
        Some(i) => i.saturating_sub(before).min(len)..(i + after + 1).min(len),
        None => 0..(after + 1).min(len),
    }
}

/// The lyrics just came on screen (tab opened, panel resized, full screen
/// opened): fetch them if that is still to do, and re-centre the active line.
pub fn on_shown(app: &mut Halo) -> Task<Message> {
    let fetch = match app.lyrics.track_id {
        Some(id) if app.lyrics.needs_online && !app.lyrics.fetching && shown(app) => fetch_online(app, id),
        _ => Task::none(),
    };
    Task::batch([fetch, recentre(app)])
}

/// Scroll the active synced line back to the middle (the panel or the
/// window changed size, so lines wrap differently).
pub fn recentre(app: &mut Halo) -> Task<Message> {
    app.lyrics.active = None;
    on_position(app)
}

/// The current track changed.
pub fn on_track(app: &mut Halo, id: Option<i64>) -> Task<Message> {
    app.lyrics.track_id = id;
    match id {
        Some(id) => load_local(app, id),
        None => {
            let st = &mut app.lyrics;
            st.lyrics = None;
            st.needs_online = false;
            st.editing = false;
            st.searching = false;
            reset_search(st);
            Task::none()
        }
    }
}

/// Guessed height of each line at `width` (wrapping), before scaling.
fn line_heights(lines: &[LyricsLine], width: f32) -> Vec<f32> {
    let char_w = theme::TITLE * EM_PER_CHAR;
    let row_h = theme::TITLE * LINE_HEIGHT;
    lines
        .iter()
        .map(|ln| {
            let chars = ln.text.chars().filter(|c| !is_mark(*c)).count() as f32;
            let rows = ((chars * char_w) / width.max(1.0)).ceil().max(1.0);
            rows * row_h
        })
        .collect()
}

/// Combining marks (Indic vowel signs and the like) add no width.
fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0951..=0x0957 | 0x0962..=0x0963
        | 0x0981..=0x0983 | 0x09BC..=0x09D7 | 0x0A01..=0x0A03 | 0x0A3C..=0x0A51 | 0x0A81..=0x0A83
        | 0x0ABC..=0x0ACD | 0x0B01..=0x0B03 | 0x0B3C..=0x0B57 | 0x0B82 | 0x0BBE..=0x0BCD | 0x0BD7
        | 0x0C00..=0x0C04 | 0x0C3E..=0x0C56 | 0x0C81..=0x0C83 | 0x0CBC..=0x0CD6 | 0x0D00..=0x0D03
        | 0x0D3B..=0x0D57 | 0x200B..=0x200D)
}

/// Scroll offset that puts line `i` in the middle of a `vp`-high viewport.
/// The guessed line heights are scaled to the real content height when it
/// is known, so wrapping guesses don't add up along the song.
fn centre_offset(heights: &[f32], i: usize, vp: f32, content: f32) -> f32 {
    let gaps = LINE_GAP * heights.len().saturating_sub(1) as f32;
    let guessed: f32 = heights.iter().sum::<f32>();
    let real = content - TOP_PAD - BOTTOM_PAD - gaps;
    let scale = if content > 0.0 && guessed > 0.0 && real > 0.0 { real / guessed } else { 1.0 };
    let above: f32 = heights[..i].iter().sum::<f32>() * scale + LINE_GAP * i as f32;
    (TOP_PAD + above + heights[i] * scale / 2.0 - vp / 2.0).max(0.0)
}

/// Player position update: move the active synced line and keep it centred.
pub fn on_position(app: &mut Halo) -> Task<Message> {
    let panel_w = side_panel::width(app);
    let on_screen = side_panel::shows(app, Tab::Lyrics);
    let st = &mut app.lyrics;
    let Some(l) = st.lyrics.as_ref().filter(|l| l.synced && !l.lines.is_empty()) else {
        return Task::none();
    };
    let pos = app.player.player.position_ms;
    let idx = l.lines.iter().rposition(|ln| ln.time_ms <= pos);
    if idx == st.active {
        return Task::none();
    }
    st.active = idx;
    if !on_screen || st.editing || st.searching {
        return Task::none();
    }
    let Some(i) = idx else {
        return iced::widget::operation::snap_to(SCROLL_ID, scrollable::RelativeOffset::START);
    };
    // Panel: 6 px grip + 10 + 16 padding around the text column.
    let text_w = panel_w - 6.0 - 10.0 - 16.0;
    let vp = if st.viewport > 0.0 { st.viewport } else { app.main_size.height - 88.0 - 32.0 - 100.0 };
    let y = centre_offset(&line_heights(&l.lines, text_w), i, vp, st.content);
    iced::widget::operation::scroll_to(
        SCROLL_ID,
        scrollable::AbsoluteOffset { x: None, y: Some(y) },
    )
}

/// Seek to a lyric line (also used by the full-screen view).
pub fn seek(ms: u64) -> Message {
    lm(Msg::Seek(ms))
}

pub fn subscription(app: &Halo) -> Option<Subscription<Message>> {
    let st = &app.lyrics;
    (side_panel::shows(app, Tab::Lyrics) && (st.loading || st.fetching || st.saving))
        .then(|| iced::time::every(Duration::from_millis(16)).map(|_| Message::Noop))
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let current = app.player.current_track.as_ref().map(|t| t.track_id);
    let st = &mut app.lyrics;
    match m {
        Msg::Local(id, r) => {
            if st.track_id != Some(id) {
                return Task::none();
            }
            st.loading = false;
            let res = r.unwrap_or(LyricsResult {
                source: "none".into(),
                synced: false,
                lines: vec![],
            });
            // Fetch online only when never searched ("" sentinel = searched),
            // and only once the lyrics are shown.
            st.needs_online = res.source == "none";
            st.lyrics = Some(res);
            on_shown(app)
        }
        Msg::Online(id, r) => {
            if st.track_id != Some(id) {
                return Task::none();
            }
            st.fetching = false;
            match r {
                Ok(res) => {
                    if res.source == "none" || res.source == "not_found" {
                        st.not_found = true;
                    }
                    st.lyrics = Some(res);
                }
                Err(e) => st.error = Some(e),
            }
            st.active = None;
            st.content = 0.0;
            on_position(app)
        }
        Msg::FetchOnline => match current {
            Some(id) => fetch_online(app, id),
            None => Task::none(),
        },
        Msg::EnterSearch => {
            let tr = app.player.current_track.as_ref();
            st.form = [
                tr.and_then(|t| t.title.clone()).unwrap_or_default(),
                tr.map(|t| lyrics::search_artist_text(&t.artists, &t.composers)).unwrap_or_default(),
                tr.and_then(|t| t.album_name.clone()).unwrap_or_default(),
            ];
            st.searching = true;
            reset_search(st);
            Task::none()
        }
        Msg::Cancel => {
            st.editing = false;
            st.searching = false;
            reset_search(st);
            st.active = None;
            on_position(app)
        }
        Msg::Form(i, v) => {
            st.form[i] = v;
            Task::none()
        }
        Msg::Search => {
            let Some(id) = current else { return Task::none() };
            if st.form[0].trim().is_empty() || st.fetching {
                return Task::none();
            }
            st.fetching = true;
            st.candidates.clear();
            st.search_done = false;
            st.not_found = false;
            st.error = None;
            let [t_, a_, al] = st.form.clone();
            bg(
                &app.backend,
                move |b| lyrics::search_lyrics_providers(b, id, t_, a_, al),
                move |r| lm(Msg::Candidates(id, r)),
            )
        }
        Msg::Candidates(id, r) => {
            if st.track_id != Some(id) {
                return Task::none();
            }
            st.fetching = false;
            match r {
                Ok(c) => {
                    st.not_found = c.is_empty();
                    st.candidates = c;
                    st.search_done = true;
                }
                Err(e) => st.error = Some(e),
            }
            Task::none()
        }
        Msg::Use(i) => {
            let (Some(id), Some(c)) = (current, st.candidates.get(i)) else {
                return Task::none();
            };
            let text = c.lyrics.clone();
            bg(
                &app.backend,
                move |b| lyrics::save_lyrics(b.db(), id, text),
                |r| lm(Msg::Saved(r)),
            )
        }
        Msg::StartEdit => {
            let raw = st
                .lyrics
                .as_ref()
                .filter(|_| has_lyrics(&st.lyrics))
                .map(|l| {
                    l.lines
                        .iter()
                        .map(|ln| {
                            if l.synced {
                                format!("[{}]{}", lrc_time(ln.time_ms), ln.text)
                            } else {
                                ln.text.clone()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            st.draft = text_editor::Content::with_text(&raw);
            st.editing = true;
            Task::none()
        }
        Msg::Edit(action) => {
            st.draft.perform(action);
            Task::none()
        }
        Msg::Save => {
            let Some(id) = current else { return Task::none() };
            st.saving = true;
            let text = st.draft.text();
            bg(
                &app.backend,
                move |b| lyrics::save_lyrics(b.db(), id, text),
                |r| lm(Msg::Saved(r)),
            )
        }
        Msg::Saved(r) => {
            st.saving = false;
            match r {
                Ok(()) => match current {
                    // Reload (leaves edit / search mode).
                    Some(id) => load_local(app, id),
                    None => Task::none(),
                },
                Err(e) => {
                    // Keep editing open on error.
                    st.error = Some(e);
                    Task::none()
                }
            }
        }
        Msg::Seek(ms) => app.update(Message::Player(PlayerCmd::Seek(ms))),
        Msg::OpenLrcRed => Task::perform(
            async { tokio::task::spawn_blocking(|| crate::open_url(LRCRED_URL)).await },
            |_| Message::Noop,
        ),
        Msg::Scrolled(vp, content) => {
            let changed = (content - st.content).abs() > 0.5 || (vp - st.viewport).abs() > 0.5;
            st.viewport = vp;
            st.content = content;
            // New measurements (first layout, other width / height): centre
            // again with them. Scrolling by hand changes neither.
            if changed { recentre(app) } else { Task::none() }
        }
    }
}

fn hbtn<'a>(i: Icon, label: &'static str, msg: Option<Message>) -> Element<'a, Message> {
    ui::tip(
        button(ui::icon_box(i, 14.0, 26.0, 26.0))
            .padding(0)
            .style(theme::btn_muted_square(theme::R_XS))
            .on_press_maybe(msg),
        label,
        iced::widget::tooltip::Position::Bottom,
    )
}

fn pill<'a>(content: impl Into<Element<'a, Message>>, primary: bool) -> button::Button<'a, Message> {
    button(content).padding(Padding::from([8.0, 16.0])).style(move |th, s| {
        let mut st = if primary { theme::btn_primary(th, s) } else { theme::btn_outline(th, s) };
        if !primary {
            st.background = matches!(s, button::Status::Hovered).then(|| t().muted.into());
            st.border.color = t().border;
        }
        st.border.radius = theme::radius(theme::R_FULL);
        st
    })
}

/// The Lyrics tab: a line with where they came from and the actions, then
/// the lines / editor / search.
pub fn view(app: &Halo) -> Element<'_, Message> {
    let k = t();
    let st = &app.lyrics;
    let track = app.player.current_track.as_ref();
    let has = has_lyrics(&st.lyrics);

    // ── Tool row ──────────────────────────────────────────────────────────────
    let status: Element<'_, Message> = if st.editing {
        ui::muted("Editing", theme::SMALL).into()
    } else if st.searching {
        ui::muted("Search lyrics", theme::SMALL).into()
    } else if has {
        let l = st.lyrics.as_ref().unwrap();
        let what = if l.synced { "Synced" } else { "Plain" };
        if l.source == "lrcred" {
            row![
                line(format!("{what} · From ")).size(theme::SMALL).color(k.muted_fg),
                lrcred_link()
            ]
            .align_y(Alignment::Center)
            .into()
        } else {
            line(format!("{} · {}", what, source_label(&l.source))).size(theme::SMALL).color(k.muted_fg).into()
        }
    } else {
        Space::new().into()
    };
    let mut actions = row![].spacing(4).align_y(Alignment::Center);
    if track.is_some() && !st.editing && !st.searching {
        let fetch_icon: Element<'_, Message> = if st.fetching {
            center(spin(Spinner::Loader, 14.0, spin_angle(), a(k.muted_fg, 0.4)))
                .width(26)
                .height(26)
                .into()
        } else {
            hbtn(Icon::CloudDownload, "Fetch lyrics online", Some(lm(Msg::FetchOnline)))
        };
        actions = actions
            .push(fetch_icon)
            .push(hbtn(Icon::Search, "Search all providers", Some(lm(Msg::EnterSearch))))
            .push(hbtn(Icon::Pencil, "Edit lyrics", Some(lm(Msg::StartEdit))));
    }
    if st.editing || st.searching {
        actions = actions.push(hbtn(Icon::X, "Cancel", Some(lm(Msg::Cancel))));
    }
    if st.editing {
        let save: Element<'_, Message> = if st.saving {
            center(spin(Spinner::Loader, 14.0, spin_angle(), k.primary)).width(26).height(26).into()
        } else {
            ui::tip(
                button(ui::icon_box(Icon::Check, 14.0, 26.0, 26.0))
                    .padding(0)
                    .style(theme::btn_text(k.primary, a(k.primary, 0.8)))
                    .on_press(lm(Msg::Save)),
                "Save",
                iced::widget::tooltip::Position::Bottom,
            )
        };
        actions = actions.push(save);
    }
    let tools = row![container(status).width(Length::Fill), actions]
        .spacing(8)
        .align_y(Alignment::Center)
        .height(26);

    // ── Body ──────────────────────────────────────────────────────────────────
    let body: Element<'_, Message> = if track.is_none() {
        center(ui::muted("Nothing playing.", theme::BODY)).into()
    } else if st.loading {
        center(spin(Spinner::Loader, 20.0, spin_angle(), k.muted_fg)).into()
    } else if st.editing {
        column![
            row![
                ui::muted("Plain text or LRC (", theme::SMALL),
                text("[00:12.50]Line").size(theme::SMALL).font(theme::MONO).color(k.muted_fg),
                ui::muted(")", theme::SMALL),
            ],
            text_editor(&st.draft)
                .on_action(|a| lm(Msg::Edit(a)))
                .placeholder("Paste lyrics here...")
                .font(theme::MONO)
                .size(theme::SMALL)
                .padding(12)
                .height(Length::Fill)
                .style(theme::editor),
        ]
        .spacing(8)
        .padding(Padding::from([0.0, 10.0]).bottom(16.0))
        .height(Length::Fill)
        .into()
    } else if st.searching {
        search_view(app)
    } else if !has {
        let mut col = column![].spacing(12).align_x(Alignment::Center);
        if st.fetching {
            col = col
                .push(spin(Spinner::Loader, 20.0, spin_angle(), k.muted_fg))
                .push(ui::muted("Searching for lyrics…", theme::BODY));
        } else {
            let nf = st.not_found || st.lyrics.as_ref().is_some_and(|l| l.source == "not_found");
            let off = st.lyrics.as_ref().is_some_and(|l| l.source == "off");
            col = col.push(ui::muted(
                if off {
                    "Online lyrics sources are switched off."
                } else if nf {
                    "No lyrics found online."
                } else {
                    "No lyrics found."
                },
                theme::BODY,
            ));
            if off {
                col = col.push(
                    button(text("Open Settings → Lyrics").size(theme::SMALL))
                        .padding(0)
                        .style(theme::btn_link)
                        .on_press(Message::Navigate(Route::Settings(Some(SettingsTab::Lyrics)))),
                );
            }
            if let Some(e) = &st.error {
                col = col.push(
                    container(text(e.as_str()).size(theme::SMALL).color(k.destructive).center()).max_width(280),
                );
            }
            col = col.push(
                column![
                    pill(
                        row![icon(Icon::Search, 14.0), text("Search all providers").size(theme::BODY)]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        false,
                    )
                    .on_press(lm(Msg::EnterSearch)),
                    button(text("Add lyrics manually").size(theme::SMALL))
                        .padding(0)
                        .style(theme::btn_link)
                        .on_press(lm(Msg::StartEdit)),
                ]
                .spacing(8)
                .align_x(Alignment::Center),
            );
        }
        center(container(col).padding(16)).into()
    } else {
        lines_view(app)
    };

    column![
        container(tools).padding(Padding::from([0.0, 10.0])),
        container(body).width(Length::Fill).height(Length::Fill)
    ]
    .spacing(4)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn lines_view(app: &Halo) -> Element<'_, Message> {
    let k = t();
    let st = &app.lyrics;
    let l = st.lyrics.as_ref().unwrap();
    let mut col = column![].spacing(LINE_GAP).width(Length::Fill);
    for (i, ln) in l.lines.iter().enumerate() {
        let active = l.synced && Some(i) == st.active;
        let past = l.synced && st.active.is_some_and(|a_| i < a_);
        let color = if !l.synced || active {
            k.foreground
        } else if past {
            a(k.muted_fg, 0.5)
        } else {
            k.muted_fg
        };
        let txt = text(ln.text.as_str())
            .size(theme::TITLE)
            .font(if active || !l.synced { theme::SEMIBOLD } else { theme::MEDIUM })
            .line_height(LINE_HEIGHT)
            .color(color)
            .width(Length::Fill);
        let el: Element<'_, Message> = if l.synced {
            let ms = ln.time_ms;
            surface(txt)
                .width(Length::Fill)
                .on_press(lm(Msg::Seek(ms)))
                .interaction(iced::mouse::Interaction::Pointer)
                .into()
        } else {
            txt.into()
        };
        col = col.push(el);
    }
    col = col.push(Space::new().height(BOTTOM_PAD - LINE_GAP));
    scrollable(container(col).padding(Padding::from([TOP_PAD, 16.0]).left(10.0)).width(Length::Fill))
        .id(SCROLL_ID)
        .on_scroll(|vp| lm(Msg::Scrolled(vp.bounds().height, vp.content_bounds().height)))
        .direction(theme::vscroll())
        .style(theme::scroll)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn search_view(app: &Halo) -> Element<'_, Message> {
    let k = t();
    let st = &app.lyrics;
    let mut form = column![].spacing(12);
    for (i, label) in ["Title", "Artist", "Album (optional)"].into_iter().enumerate() {
        form = form.push(
            column![
                ui::muted(label, theme::SMALL),
                text_input("", &st.form[i])
                    .on_input(move |v| lm(Msg::Form(i, v)))
                    .on_submit(lm(Msg::Search))
                    .size(theme::BODY)
                    .padding(Padding::from([8.0, 12.0]))
                    .style(theme::input_muted),
            ]
            .spacing(4),
        );
    }
    let can = !st.fetching && !st.form[0].trim().is_empty();
    let lead: Element<'_, Message> = if st.fetching {
        spin(Spinner::Loader, 14.0, spin_angle(), k.primary_fg).into()
    } else {
        icon(Icon::Search, 14.0).into()
    };
    form = form.push(
        pill(
            row![
                lead,
                text(if st.fetching { "Searching…" } else { "Search all providers" }).size(theme::BODY)
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            true,
        )
        .on_press_maybe(can.then(|| lm(Msg::Search))),
    );

    let mut col = column![form].spacing(16);
    if let Some(e) = &st.error {
        col = col.push(text(e.as_str()).size(theme::SMALL).color(k.destructive));
    }
    if st.search_done && st.candidates.is_empty() && st.error.is_none() {
        col = col.push(ui::muted("No results found — try different values.", theme::BODY));
    }
    if !st.candidates.is_empty() {
        let n = st.candidates.len();
        let mut list = column![ui::muted(
            format!("{n} result{} — pick one to use:", if n != 1 { "s" } else { "" }),
            theme::SMALL,
        )]
        .spacing(12);
        for (i, c) in st.candidates.iter().enumerate() {
            let mut tags = row![badge(provider_label(&c.provider).to_string())]
                .spacing(8)
                .align_y(Alignment::Center);
            if c.synced {
                tags = tags.push(text("Synced").size(theme::SMALL).font(theme::MEDIUM).color(k.primary));
            }
            if c.matched {
                tags = tags.push(text("Match").size(theme::SMALL).font(theme::MEDIUM).color(k.foreground));
            }
            let snippet = if c.snippet.is_empty() {
                "(no preview)".to_string()
            } else {
                format!("{}…", c.snippet)
            };
            let mut card = column![tags].spacing(8);
            if !c.label.is_empty() {
                card = card.push(line(c.label.as_str()).size(theme::SMALL).color(a(k.foreground, 0.8)).width(Length::Fill));
            }
            card = card.push(
                text(snippet).size(theme::SMALL).font(theme::MONO).line_height(1.625).color(k.muted_fg),
            );
            card = card.push(
                container(
                    button(text("Use this").size(theme::SMALL))
                        .padding(Padding::from([6.0, 12.0]))
                        .style(|th, s| {
                            let mut st = theme::btn_primary(th, s);
                            st.border.radius = theme::radius(theme::R_FULL);
                            st
                        })
                        .on_press(lm(Msg::Use(i))),
                )
                .width(Length::Fill)
                .align_x(Alignment::End),
            );
            list = list.push(container(card).padding(12).style(theme::bordered(theme::R_LG)));
        }
        col = col.push(list);
    }
    scrollable(container(col).padding(Padding::from([8.0, 16.0]).left(10.0).bottom(16.0)))
        .direction(theme::vscroll())
        .style(theme::scroll)
        .height(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::{centre_offset, excerpt_range, LINE_GAP, TOP_PAD};

    #[test]
    fn excerpt_range_around_active_line() {
        // Before the first line: the first four lines.
        assert_eq!(excerpt_range(10, None, 2, 3), 0..4);
        // Start: nothing above line 0.
        assert_eq!(excerpt_range(10, Some(0), 2, 3), 0..4);
        // Middle: two above, three below.
        assert_eq!(excerpt_range(10, Some(5), 2, 3), 3..9);
        // End: clipped at the last line.
        assert_eq!(excerpt_range(10, Some(9), 2, 3), 7..10);
        // Short song.
        assert_eq!(excerpt_range(2, None, 2, 3), 0..2);
        assert_eq!(excerpt_range(0, None, 2, 3), 0..0);
    }

    #[test]
    fn centring_scales_guessed_heights_to_the_real_content() {
        let h = [30.0, 30.0, 30.0];
        // Unknown content height: the guesses as they are.
        let y = centre_offset(&h, 2, 100.0, 0.0);
        assert_eq!(y, TOP_PAD + 60.0 + 2.0 * LINE_GAP + 15.0 - 50.0);
        // Lines really twice as tall (they wrap): offsets double too.
        let content = TOP_PAD + super::BOTTOM_PAD + 180.0 + 2.0 * LINE_GAP;
        let y = centre_offset(&h, 2, 100.0, content);
        assert_eq!(y, TOP_PAD + 120.0 + 2.0 * LINE_GAP + 30.0 - 50.0);
        // Near the top: never negative.
        assert_eq!(centre_offset(&h, 0, 400.0, 0.0), 0.0);
    }
}
