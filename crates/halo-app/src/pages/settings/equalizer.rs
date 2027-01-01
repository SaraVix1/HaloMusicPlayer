//! Settings → Equalizer: bass and treble (music) or voice clarity (audiobooks)
//! with "Hold to hear the original", the per-device profile bar, and the
//! equalizer: its switch and, while it is on, built-in preset chips (active
//! highlighted), user presets (chips with ×, "Save current curve as…") and ten
//! vertical ±12 dB band sliders with a dB axis. Last the sound enhancements
//! (stereo expander + width, dynamic EQ). What is dragged is heard at once and
//! saved when let go.

use halo_backend::audio::eq::{Clarity, Sound, MAX_TONE_DB, STEREO_WIDTH_MAX};
use halo_backend::commands::eq::{self, match_preset, same_curve, DeviceEqProfile, EqConfig, UserPreset, BAND_LABELS, FLAT, PRESETS};
use halo_backend::Backend;
use iced::widget::{button, column, container, mouse_area, row, slider, stack, text, text_input, vertical_slider, Space};
use iced::{Alignment, Element, Length, Padding, Task};

use super::{done, err, label, msg, outline_btn, setting_row, Msg as SMsg};
use crate::app::{bg, Halo, Message};
use crate::icons::{icon, Icon};
use crate::theme::{self, a, t};
use crate::ui::{self, hline, toggle};

pub struct State {
    /// Whose equalizer is shown.
    pub sound: Sound,
    pub eq: EqConfig,
    pub user_presets: Vec<UserPreset>,
    pub device: Option<DeviceEqProfile>,
    pub saving_device: bool,
    pub preset_name: String,
    pub saving_preset: bool,
    /// "Hold to hear the original" is held.
    pub comparing: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            sound: Sound::Music,
            eq: EqConfig {
                bypass: false,
                bands: [0.0; 10],
                stereo: false,
                stereo_width: 1.0,
                dynamic: false,
                tone: [0.0; 2],
                clarity: Clarity::Off,
            },
            user_presets: vec![],
            device: None,
            saving_device: false,
            preset_name: String::new(),
            saving_preset: false,
            comparing: false,
        }
    }
}

type Loaded = (Sound, Option<EqConfig>, Vec<UserPreset>, Option<DeviceEqProfile>);

#[derive(Debug, Clone)]
pub enum Msg {
    Show(Sound),
    Loaded(Box<Loaded>),
    Eq(Result<EqConfig, String>),
    Device(Option<DeviceEqProfile>),
    /// Bass is 0, treble 1.
    Tone(usize, f32),
    ToneCommit,
    Clarity(Clarity),
    Compare(bool),
    Bypass,
    Preset(&'static str),
    Band(usize, f32),
    BandCommit(usize),
    Stereo(bool),
    Width(f32),
    WidthCommit,
    Dynamic(bool),
    LoadUser(i64),
    DeleteUser(i64),
    UserDeleted(i64, Result<(), String>),
    PresetName(String),
    SaveUser,
    UserSaved(Result<UserPreset, String>),
    SaveDevice,
    DeviceSaved(Result<DeviceEqProfile, String>),
    DeleteDevice,
    DeviceDeleted(Result<Option<EqConfig>, String>),
}

fn em(m: Msg) -> Message {
    msg(SMsg::Eq(m))
}

/// Opens with the equalizer of what is active.
pub fn load(app: &mut Halo) -> Task<Message> {
    // (Left while it was held.)
    app.pages.settings.eq.comparing = false;
    eq::compare(app.backend.player(), false);
    load_sound(&app.backend, None)
}

fn load_sound(b: &Backend, sound: Option<Sound>) -> Task<Message> {
    bg(
        b,
        move |b| {
            let of = sound.unwrap_or_else(|| eq::current(b.db()));
            (
                of,
                eq::get_eq(b.db(), of).ok(),
                eq::list_user_presets(b.db()).unwrap_or_default(),
                eq::get_current_device(b.db(), of).ok(),
            )
        },
        |r| em(Msg::Loaded(Box::new(r))),
    )
}

/// `eq-state-changed` (output device switched and its profile applied).
pub fn on_changed(app: &mut Halo) -> Task<Message> {
    load_sound(&app.backend, Some(app.pages.settings.eq.sound))
}

fn refresh_device(b: &Backend, of: Sound) -> Task<Message> {
    bg(b, move |b| eq::get_current_device(b.db(), of).ok(), |d| em(Msg::Device(d)))
}

/// Saves a change, also in the output's profile if it has one.
fn save(b: &Backend, of: Sound, set: impl FnOnce(&Backend) -> Result<(), String> + Send + 'static) -> Task<Message> {
    bg(b, move |b| set(&b).and_then(|()| eq::keep_profile(b.db(), b.player(), of)), done)
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let st = &mut app.pages.settings.eq;
    let b = &app.backend;
    let of = st.sound;
    match m {
        Msg::Show(sound) => load_sound(b, Some(sound)),
        Msg::Loaded(r) => {
            let (sound, cfg, presets, dev) = *r;
            st.sound = sound;
            if let Some(c) = cfg {
                st.eq = c;
            }
            st.user_presets = presets;
            st.device = dev;
            Task::none()
        }
        Msg::Eq(r) => match r {
            Ok(c) => {
                st.eq = c;
                Task::none()
            }
            Err(e) => Task::done(err(e)),
        },
        Msg::Device(d) => {
            st.device = d;
            Task::none()
        }
        Msg::Tone(i, db) => {
            st.eq.tone[i] = db;
            b.player().sounds.of(of).set_tone(st.eq.tone);
            Task::none()
        }
        Msg::ToneCommit => {
            let tone = st.eq.tone;
            save(b, of, move |b| eq::set_eq_tone(b.db(), b.player(), of, tone))
        }
        Msg::Clarity(clarity) => {
            st.eq.clarity = clarity;
            save(b, of, move |b| eq::set_eq_clarity(b.db(), b.player(), of, clarity))
        }
        Msg::Compare(on) => {
            st.comparing = on;
            eq::compare(b.player(), on);
            Task::none()
        }
        Msg::Bypass => {
            let next = !st.eq.bypass;
            st.eq.bypass = next;
            save(b, of, move |b| eq::set_eq_bypass(b.db(), b.player(), of, next))
        }
        Msg::Preset(p) => bg(
            b,
            move |b| {
                let cfg = eq::set_eq_preset(b.db(), b.player(), of, p.to_string())?;
                eq::keep_profile(b.db(), b.player(), of).map(|()| cfg)
            },
            |r| em(Msg::Eq(r)),
        ),
        Msg::Band(i, g) => {
            st.eq.bands[i] = g;
            b.player().sounds.of(of).set_gain_db(i, g);
            Task::none()
        }
        Msg::BandCommit(i) => {
            let g = st.eq.bands[i];
            save(b, of, move |b| eq::set_eq_band(b.db(), b.player(), of, i, g))
        }
        Msg::Stereo(on) => {
            st.eq.stereo = on;
            let w = st.eq.stereo_width;
            bg(b, move |b| eq::set_eq_stereo(b.db(), b.player(), of, on, w), done)
        }
        Msg::Width(w) => {
            st.eq.stereo_width = w;
            b.player().sounds.of(of).set_stereo_width(w);
            Task::none()
        }
        Msg::WidthCommit => {
            let (on, w) = (st.eq.stereo, st.eq.stereo_width);
            bg(b, move |b| eq::set_eq_stereo(b.db(), b.player(), of, on, w), done)
        }
        Msg::Dynamic(on) => {
            st.eq.dynamic = on;
            bg(b, move |b| eq::set_eq_dynamic(b.db(), b.player(), of, on), done)
        }
        Msg::LoadUser(id) => bg(
            b,
            move |b| {
                let cfg = eq::load_user_preset(b.db(), b.player(), of, id)?;
                eq::keep_profile(b.db(), b.player(), of).map(|()| cfg)
            },
            |r| em(Msg::Eq(r)),
        ),
        Msg::DeleteUser(id) => bg(
            b,
            move |b| eq::delete_user_preset(b.db(), id),
            move |r| em(Msg::UserDeleted(id, r)),
        ),
        Msg::UserDeleted(id, r) => match r {
            Ok(()) => {
                st.user_presets.retain(|p| p.id != id);
                Task::none()
            }
            Err(e) => Task::done(err(e)),
        },
        Msg::PresetName(s) => {
            st.preset_name = s;
            Task::none()
        }
        Msg::SaveUser => {
            let name = st.preset_name.trim().to_string();
            if name.is_empty() || st.saving_preset {
                return Task::none();
            }
            st.saving_preset = true;
            bg(
                b,
                move |b| eq::save_user_preset(b.db(), b.player(), of, name),
                |r| em(Msg::UserSaved(r)),
            )
        }
        Msg::UserSaved(r) => {
            st.saving_preset = false;
            match r {
                Ok(p) => {
                    if let Some(x) = st.user_presets.iter_mut().find(|x| x.id == p.id) {
                        *x = p;
                    } else {
                        st.user_presets.push(p);
                        st.user_presets.sort_by_key(|p| p.name.to_lowercase());
                    }
                    st.preset_name.clear();
                    Task::none()
                }
                Err(e) => Task::done(err(e)),
            }
        }
        Msg::SaveDevice => {
            st.saving_device = true;
            bg(
                b,
                move |b| eq::save_device_eq_profile(b.db(), b.player(), of),
                |r| em(Msg::DeviceSaved(r)),
            )
        }
        Msg::DeviceSaved(r) => {
            st.saving_device = false;
            match r {
                Ok(d) => {
                    st.device = Some(d);
                    Task::none()
                }
                Err(e) => Task::done(err(e)),
            }
        }
        Msg::DeleteDevice => {
            let Some(d) = &st.device else { return Task::none() };
            let name = d.device_name.clone();
            bg(b, move |b| eq::delete_device_eq_profile(b.db(), b.player(), of, name), |r| em(Msg::DeviceDeleted(r)))
        }
        Msg::DeviceDeleted(r) => {
            match r {
                Ok(Some(c)) => st.eq = c,
                Ok(None) => {}
                Err(e) => return Task::done(err(e)),
            }
            refresh_device(b, of)
        }
    }
}

fn fmt_gain(g: f32) -> String {
    if g == 0.0 {
        "0".into()
    } else if g > 0.0 {
        format!("+{g:.1}")
    } else {
        format!("{g:.1}")
    }
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    let k = t();
    let st = &app.pages.settings.eq;
    let cfg = &st.eq;
    let active_preset = match_preset(&cfg.bands);

    // ── Header with bypass toggle ─────────────────────────────────────────────
    let header = column![
        row![
            column![
                text("Equalizer").size(theme::BODY).font(theme::SEMIBOLD),
                row![
                    ui::muted("10-band graphic equalizer. ", theme::BODY),
                    text(format!("Current: {}", active_preset.unwrap_or("Custom")))
                        .size(theme::BODY)
                        .color(a(k.foreground, 0.7)),
                ],
            ]
            .spacing(2)
            .width(Length::Fill),
            row![
                ui::muted(if cfg.bypass { "Off" } else { "On" }, theme::BODY),
                toggle(!cfg.bypass, em(Msg::Bypass)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .align_y(Alignment::Center),
        ui::vspace(10.0),
        hline(),
    ]
    .padding(Padding::ZERO.bottom(if cfg.bypass { 0.0 } else { 24.0 }));

    let mut col = column![].spacing(0);
    // Music and audiobooks each have their own.
    if app.pages.audiobooks.settings.as_ref().is_some_and(|s| s.enabled) {
        let pick = |label, sound| (label, None, st.sound == sound, em(Msg::Show(sound)));
        col = col
            .push(super::appearance::segmented(vec![pick("Music", Sound::Music), pick("Audiobooks", Sound::Book)]))
            .push(ui::vspace(20.0));
    }
    col = col.push(simple(st)).push(ui::vspace(24.0));

    // ── Device profile ────────────────────────────────────────────────────────
    if let Some(d) = &st.device {
        col = col.push(
            container(
                row![
                    ui::muted("Device", theme::BODY),
                    crate::widgets::line(d.device_name.as_str())
                        .size(theme::BODY)
                        .font(theme::MEDIUM)
                        .width(Length::Fill),
                    outline_btn(
                        None,
                        if st.saving_device { "Saving…" } else { "Save profile" },
                        (!st.saving_device).then(|| em(Msg::SaveDevice)),
                    ),
                    crate::ui::tip(
                        button(ui::icon_box(Icon::X, 14.0, 28.0, 28.0))
                            .padding(0)
                            .style(theme::btn_text(k.muted_fg, k.destructive))
                            .on_press(em(Msg::DeleteDevice)),
                        "Remove device profile",
                        iced::widget::tooltip::Position::Top,
                    ),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([8.0, 12.0]))
            .style(|_| iced::widget::container::Style {
                background: Some(a(t().muted, 0.3).into()),
                border: theme::border(t().border, 1.0, theme::R_MD),
                ..Default::default()
            }),
        );
        col = col.push(ui::vspace(20.0));
    }

    col = col.push(header);
    if !cfg.bypass {
        col = equalizer(col, st);
    }

    // ── Sound enhancements ───────────────────────────────────────────────────
    if !cfg.bypass {
        col = col.push(ui::vspace(24.0)).push(hline());
    }
    col = col
        .push(ui::vspace(24.0))
        .push(label("Sound enhancements"))
        .push(setting_row(
            "Stereo expander",
            "Widen the stereo image for a more spacious sound.",
            toggle(cfg.stereo, em(Msg::Stereo(!cfg.stereo))),
        ));
    if cfg.stereo {
        col = col.push(setting_row(
            "Width",
            "Higher values push the stereo field wider. Neutral is 1.0×.",
            row![
                slider(0.0..=STEREO_WIDTH_MAX, cfg.stereo_width, |w| em(Msg::Width(w)))
                    .step(0.1_f32)
                    .on_release(em(Msg::WidthCommit))
                    .width(Length::Fill)
                    .style(theme::slider_style),
                container(
                    text(format!("{:.1}×", cfg.stereo_width))
                        .size(theme::BODY)
                        .color(k.muted_fg)
                )
                .width(40)
                .align_x(Alignment::End),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(224),
        ));
    }
    if !cfg.bypass {
        col = col.push(setting_row(
            "Dynamic EQ",
            "Eases the EQ effect on loud passages and applies it fully when quiet, so boosts stay clean.",
            toggle(cfg.dynamic, em(Msg::Dynamic(!cfg.dynamic))),
        ));
    }
    col.into()
}

/// What most people need: two sliders, or for audiobooks one choice.
fn simple(st: &State) -> Element<'_, Message> {
    let k = t();
    let cfg = &st.eq;
    let mut col = column![];
    col = match st.sound {
        Sound::Music => col.push(tone_row("Bass", 0, cfg.tone[0])).push(tone_row("Treble", 1, cfg.tone[1])),
        Sound::Book => col.push(setting_row(
            "Voice clarity",
            "Less rumble, clearer words.",
            super::appearance::segmented(Clarity::ALL.map(|c| (c.name(), None, cfg.clarity == c, em(Msg::Clarity(c)))).into()),
        )),
    };
    // Held, not clicked: no button does that.
    let (held, can) = (st.comparing, cfg.changes());
    let hold = container(
        text(if held { "Original sound" } else { "Hold to hear the original" })
            .size(theme::BODY)
            .font(theme::MEDIUM)
            .color(if held { k.primary_fg } else { a(k.foreground, if can { 1.0 } else { 0.5 }) }),
    )
    .center_x(200)
    .center_y(32)
    .style(move |_| container::Style {
        background: held.then(|| t().primary.into()),
        border: theme::border(if held { t().primary } else { t().border }, 1.0, theme::R_MD),
        ..Default::default()
    });
    let hold: Element<'_, Message> = if can || held {
        mouse_area(hold)
            .on_press(em(Msg::Compare(true)))
            .on_release(em(Msg::Compare(false)))
            .on_exit(if held { em(Msg::Compare(false)) } else { Message::Noop })
            .interaction(iced::mouse::Interaction::Pointer)
            .into()
    } else {
        hold.into()
    };
    col.push(ui::vspace(12.0)).push(hold).into()
}

/// A slider with its middle at 0: the coloured part begins there.
fn tone_row(name: &'static str, i: usize, db: f32) -> Element<'static, Message> {
    const WIDTH: f32 = 280.0;
    const KNOB: f32 = 12.0;
    let room = WIDTH - KNOB;
    let at = |db: f32| KNOB / 2.0 + room * (db + MAX_TONE_DB) / (2.0 * MAX_TONE_DB);
    let (from, to) = (at(db.min(0.0)), at(db.max(0.0)));
    let bar = |w: f32, color: fn(&theme::Tokens) -> iced::Color| {
        container(Space::new().width(w).height(4)).style(move |_| container::Style { background: Some(color(&t()).into()), border: theme::no_border(theme::R_FULL), ..Default::default() })
    };
    let rail = stack![bar(WIDTH, |k| k.muted), row![Space::new().width(from), bar(to - from, |k| k.primary)]];
    let knob = slider(-MAX_TONE_DB..=MAX_TONE_DB, db, move |v| em(Msg::Tone(i, v)))
        .step(0.5_f32)
        .default(0.0_f32)
        .on_release(em(Msg::ToneCommit))
        .width(WIDTH)
        .style(|th, status| {
            let mut s = theme::slider_style(th, status);
            s.rail.backgrounds = (iced::Color::TRANSPARENT.into(), iced::Color::TRANSPARENT.into());
            s
        });
    setting_row(
        name,
        "",
        row![
            stack![container(rail).center_y(16), knob],
            container(text(fmt_gain(db)).size(theme::BODY).color(if db == 0.0 { t().muted_fg } else { t().foreground })).width(40).align_x(Alignment::End),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
}

/// What shows while the equalizer is on.
fn equalizer<'a>(mut col: iced::widget::Column<'a, Message>, st: &'a State) -> iced::widget::Column<'a, Message> {
    let k = t();
    let cfg = &st.eq;
    let active_preset = match_preset(&cfg.bands);
    let is_flat = cfg.bands.iter().all(|g| *g == 0.0);
    let active_user = st
        .user_presets
        .iter()
        .find(|p| same_curve(&p.bands, &cfg.bands))
        .map(|p| p.id);

    // ── Built-in presets ──────────────────────────────────────────────────────
    let mut chips = row![].spacing(6);
    for (p, _) in PRESETS {
        let active = Some(p) == active_preset;
        chips = chips.push(
            button(text(p).size(theme::BODY))
                .padding(Padding::from([4.0, 12.0]))
                .style(move |_, s| {
                    let k = t();
                    let hovered = matches!(s, button::Status::Hovered);
                    if active {
                        button::Style {
                            background: Some(k.primary.into()),
                            text_color: k.primary_fg,
                            border: theme::border(k.primary, 1.0, theme::R_FULL),
                            ..Default::default()
                        }
                    } else {
                        button::Style {
                            background: Some(a(k.muted, 0.4).into()),
                            text_color: if hovered { k.foreground } else { k.muted_fg },
                            border: theme::border(
                                if hovered { a(k.foreground, 0.3) } else { k.border },
                                1.0,
                                theme::R_FULL,
                            ),
                            ..Default::default()
                        }
                    }
                })
                .on_press(em(Msg::Preset(p))),
        );
    }
    col = col.push(
        column![
            row![
                label("Presets"),
                ui::fill(),
                button(text("Reset to flat").size(theme::SMALL))
                    .padding(0)
                    .style(theme::btn_icon)
                    .on_press_maybe((!is_flat).then(|| em(Msg::Preset(FLAT)))),
            ]
            .align_y(Alignment::Center),
            chips.wrap().vertical_spacing(6),
        ]
        .spacing(8),
    );
    col = col.push(ui::vspace(20.0));

    // ── User presets ──────────────────────────────────────────────────────────
    let mut user = column![label("My Presets")].spacing(8);
    if !st.user_presets.is_empty() {
        let mut r = row![].spacing(6);
        for p in &st.user_presets {
            let active = Some(p.id) == active_user;
            let fg = if active { k.primary_fg } else { k.muted_fg };
            r = r.push(
                container(
                    row![
                        button(text(p.name.as_str()).size(theme::BODY))
                            .padding(0)
                            .style(theme::btn_text(fg, if active { k.primary_fg } else { k.foreground }))
                            .on_press(em(Msg::LoadUser(p.id))),
                        button(icon(Icon::X, 12.0))
                            .padding(Padding::ZERO.left(4.0))
                            .style(theme::btn_text(
                                if active { a(k.primary_fg, 0.8) } else { k.muted_fg },
                                if active { k.primary_fg } else { k.destructive },
                            ))
                            .on_press(em(Msg::DeleteUser(p.id))),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([2.0, 6.0]).left(12.0))
                .style(move |_| {
                    let k = t();
                    iced::widget::container::Style {
                        background: Some(if active { k.primary } else { a(k.muted, 0.4) }.into()),
                        border: theme::border(if active { k.primary } else { k.border }, 1.0, theme::R_FULL),
                        ..Default::default()
                    }
                }),
            );
        }
        user = user.push(r.wrap().vertical_spacing(6));
    }
    let can_save = !st.preset_name.trim().is_empty() && !st.saving_preset;
    user = user.push(
        row![
            text_input("Save current curve as…", &st.preset_name)
                .on_input(|s| em(Msg::PresetName(s)))
                .on_submit(em(Msg::SaveUser))
                .size(theme::BODY)
                .padding(Padding::from([4.0, 12.0]))
                .width(176)
                .style(theme::input),
            outline_btn(None, "Save", can_save.then(|| em(Msg::SaveUser))),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    );
    col = col.push(user).push(ui::vspace(24.0));

    // ── Band sliders with dB axis ─────────────────────────────────────────────
    let axis = column![
        Space::new().height(16),
        column![
            text("+12").size(theme::SMALL).color(k.muted_fg),
            Space::new().height(Length::Fill),
            text("+6").size(theme::SMALL).color(k.muted_fg),
            Space::new().height(Length::Fill),
            text("0").size(theme::SMALL).color(k.muted_fg),
            Space::new().height(Length::Fill),
            text("−6").size(theme::SMALL).color(k.muted_fg),
            Space::new().height(Length::Fill),
            text("−12").size(theme::SMALL).color(k.muted_fg),
        ]
        .height(120)
        .align_x(Alignment::End),
    ]
    .width(32)
    .align_x(Alignment::End);
    let mut bands = row![axis].spacing(12);
    for (i, &g) in cfg.bands.iter().enumerate() {
        let vs = vertical_slider(-12.0..=12.0_f32, g, move |v| em(Msg::Band(i, v)))
            .step(0.5_f32)
            .height(120)
            .style(theme::slider_style)
            .on_release(em(Msg::BandCommit(i)));
        bands = bands.push(
            column![
                text(fmt_gain(g))
                    .size(theme::SMALL)
                    .color(if g == 0.0 { k.muted_fg } else { k.foreground })
                    .height(16),
                vs,
                text(BAND_LABELS[i]).size(theme::SMALL).color(k.muted_fg),
            ]
            .spacing(4)
            .width(36)
            .align_x(Alignment::Center),
        );
    }
    col.push(bands)
}
