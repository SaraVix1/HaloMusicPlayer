//! Settings → Appearance: Light / Dark / System theme, song list view,
//! "Accent from album art", the renderer (GPU / Software) and the Window
//! section (corners, title-bar buttons).

use halo_backend::commands::ui;
use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Padding, Task};

use super::{done, msg, section_header, setting_row, Msg as SMsg};
use crate::app::{bg, Halo, Message};
use crate::icons::{icon, Icon};
use crate::chrome::{self, ButtonStyle, Corners, Side};
use crate::renderer::{self, Renderer};
use crate::theme::{self, t};

#[derive(Debug, Clone)]
pub enum Msg {
    Theme(&'static str),
    AccentFromArt(bool),
    Renderer(Renderer),
    Corners(Corners),
    ButtonStyle(ButtonStyle),
    Side(Side),
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    match m {
        Msg::Theme(th) => {
            app.set_theme_pref(th.to_string());
            bg(
                &app.backend,
                move |b| ui::set_theme(th.to_string(), b.clone(), b.db()),
                done,
            )
        }
        Msg::AccentFromArt(on) => {
            app.accent_from_art = on;
            let save = bg(
                &app.backend,
                move |b| ui::set_pref(crate::app::ACCENT_PREF.into(), on.to_string(), b.db()),
                done,
            );
            Task::batch([save, app.refresh_accent()])
        }
        Msg::Corners(c) => {
            app.chrome.corners = c;
            save_chrome(app, chrome::CORNERS_PREF, c.as_pref().into())
        }
        Msg::ButtonStyle(b) => {
            app.chrome.style = b;
            save_chrome(app, chrome::STYLE_PREF, b.as_pref().into())
        }
        Msg::Side(side) => {
            app.chrome.side = side;
            save_chrome(app, chrome::SIDE_PREF, side.as_pref().into())
        }
        Msg::Renderer(r) => {
            app.renderer = r;
            bg(&app.backend, move |b| ui::set_pref(renderer::PREF.into(), r.as_pref().into(), b.db()), done)
        }
    }
}

fn save_chrome(app: &Halo, key: &'static str, value: String) -> Task<Message> {
    bg(&app.backend, move |b| ui::set_pref(key.into(), value, b.db()), done)
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    let theme_seg = segmented(
        [("light", "Light", Icon::Sun), ("dark", "Dark", Icon::Moon), ("system", "System", Icon::Monitor)]
            .into_iter()
            .map(|(value, label, ic)| {
                (label, Some(ic), app.theme_pref == value, msg(SMsg::Appearance(Msg::Theme(value))))
            })
            .collect(),
    );
    let render_seg = segmented(
        [(Renderer::Gpu, "GPU"), (Renderer::Software, "Software")]
            .into_iter()
            .map(|(r, label)| (label, None, app.renderer == r, msg(SMsg::Appearance(Msg::Renderer(r)))))
            .collect(),
    );
    let render_desc = if app.renderer == renderer::at_launch() {
        "GPU: smooth animations, more memory. Software: about a third of the memory, more CPU while things animate. Applies the next time Halo starts."
    } else {
        "Restart Halo to switch renderers."
    };
    let corners_seg = segmented(
        [(Corners::Square, "Square"), (Corners::Rounded, "Rounded")]
            .into_iter()
            .map(|(c, label)| (label, None, app.chrome.corners == c, msg(SMsg::Appearance(Msg::Corners(c)))))
            .collect(),
    );
    let corners_desc = if app.chrome.corners == chrome::corners_at_launch() {
        "Square or rounded window corners. Applies the next time Halo starts."
    } else {
        "Restart Halo to change the corners."
    };
    let side_seg = segmented(
        Side::ALL
            .into_iter()
            .map(|sd| (sd.label(), None, app.chrome.side == sd, msg(SMsg::Appearance(Msg::Side(sd)))))
            .collect(),
    );
    column![
        section_header("Appearance", "Colour scheme and visual style."),
        setting_row("Theme", "Choose how Halo looks.", theme_seg),
        setting_row(
            "Song lists",
            "How Library shows songs. Album pages always use the list.",
            song_view(app),
        ),
        setting_row(
            "Accent from album art",
            "Tint buttons, progress and highlights with the current cover's colour. Off: Halo blue.",
            crate::ui::toggle(
                app.accent_from_art,
                msg(SMsg::Appearance(Msg::AccentFromArt(!app.accent_from_art))),
            ),
        ),
        setting_row("Renderer", render_desc, render_seg),
        section_header("Window", "The main window's corners and title-bar buttons."),
        setting_row("Corners", corners_desc, corners_seg),
        style_list(app),
        setting_row("Button position", "Automatic: right, except on macOS. Back / forward move to the other side.", side_seg),
    ]
    .into()
}

/// Cards / List: the same preference as the ☰ / ▦ toggle in Library.
fn song_view(app: &Halo) -> Element<'_, Message> {
    use crate::pages::library::{LMsg, SongsView};
    let cur = app.pages.library.songs_view;
    segmented(
        [(SongsView::Cards, "Cards", Icon::LayoutGrid), (SongsView::List, "List", Icon::List)]
            .into_iter()
            .map(|(v, label, ic)| {
                (label, Some(ic), cur == v, Message::Page(crate::pages::Msg::Library(LMsg::SongsView(v))))
            })
            .collect(),
    )
}

/// Segmented control: one `(label, icon, active, on_press)` per option.
pub(super) fn segmented<'a>(items: Vec<(&'static str, Option<Icon>, bool, Message)>) -> Element<'a, Message> {
    let mut seg = row![].spacing(0);
    for (label, ic, active, on_press) in items {
        let mut content = row![].spacing(6).align_y(Alignment::Center);
        if let Some(ic) = ic {
            content = content.push(icon(ic, 14.0));
        }
        seg = seg.push(
            button(content.push(text(label).size(theme::BODY)))
                .padding(Padding::from([6.0, 12.0]))
                .style(move |_, s| {
                    let k = t();
                    button::Style {
                        background: active.then(|| k.muted.into()),
                        text_color: if active || matches!(s, button::Status::Hovered) {
                            k.foreground
                        } else {
                            k.muted_fg
                        },
                        border: theme::no_border(theme::R_XS),
                        ..Default::default()
                    }
                })
                .on_press(on_press),
        );
    }
    container(seg).padding(2).style(theme::bordered(theme::R_MD)).into()
}

/// "Button style": one row per look, each showing the real buttons.
fn style_list(app: &Halo) -> Element<'_, Message> {
    let mut list = column![].spacing(6);
    for b in ButtonStyle::ALL {
        let selected = app.chrome.style == b;
        let name = match b {
            ButtonStyle::Auto => "Automatic — follows your system".to_string(),
            ButtonStyle::Minimal => "Minimal — round highlight on hover".to_string(),
            other => other.label().to_string(),
        };
        // The preview sits on a title-bar coloured chip so it reads like the real thing.
        let chip = container(crate::components::title_bar::preview(b))
            .height(36)
            .width(170)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(theme::frame_chip);
        let check: Element<'_, Message> = if selected {
            icon(Icon::Check, 16.0).color(t().primary).into()
        } else {
            iced::widget::Space::new().width(16).into()
        };
        list = list.push(
            button(row![chip, text(name).size(theme::BODY), iced::widget::Space::new().width(iced::Length::Fill), check].spacing(14).align_y(Alignment::Center))
                .width(iced::Length::Fill)
                .padding(Padding::from([8.0, 12.0]))
                .style(move |_, st| {
                    let k = t();
                    let hot = matches!(st, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: (selected || hot).then(|| theme::a(k.muted, if selected { 0.7 } else { 0.4 }).into()),
                        text_color: k.foreground,
                        border: theme::border(if selected { k.primary } else { iced::Color::TRANSPARENT }, 1.0, theme::R_MD),
                        ..Default::default()
                    }
                })
                .on_press(msg(SMsg::Appearance(Msg::ButtonStyle(b)))),
        );
    }
    column![
        column![
            text("Button style").size(theme::BODY).font(theme::MEDIUM),
            crate::ui::muted("Pick a look for the window buttons. It changes right away.", theme::SMALL),
        ]
        .spacing(2)
        .padding(Padding::from([12.0, 0.0])),
        list,
        crate::ui::hline_alpha(0.5),
    ]
    .spacing(0)
    .padding(Padding::ZERO.bottom(12.0))
    .into()
}
