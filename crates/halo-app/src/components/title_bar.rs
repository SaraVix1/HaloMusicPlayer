//! Custom title bar: back / forward, a drag region with the app name, and the
//! window buttons (mini player / minimise / maximise / close).
//!
//! The buttons follow Settings → Appearance → Window: three looks (Windows
//! squares, macOS circles, flat round) and left or right side. Back / forward sit on the
//! opposite side.

use iced::border::Radius;
use iced::widget::{button, container, mouse_area, row, text, tooltip::Position, Space};
use iced::{window, Alignment, Border, Color, Element, Length, Padding};

use crate::app::{Halo, Message};
use crate::chrome::{self, ButtonStyle};
use crate::icons::Icon;
use crate::theme::{self, a, t};
use crate::ui::{icon_box, tip};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Min,
    Max,
    Close,
}

pub fn view(app: &Halo, id: window::Id) -> Element<'_, Message> {
    let can_back = app.history.can_back();
    let can_fwd = app.history.can_forward();
    let ch = app.chrome;
    let style = ch.resolved_style();
    let left = ch.buttons_left();
    let radius = app.corner_radius();

    let nav = |i: Icon, enabled: bool, msg: Message, label: &'static str| -> Element<'_, Message> {
        let b = button(icon_box(i, 14.0, 28.0, 24.0))
            .padding(0)
            .style(move |th, st| {
                if enabled {
                    theme::btn_muted_square(theme::R_XS)(th, st)
                } else {
                    button::Style {
                        text_color: a(t().muted_fg, 0.3),
                        ..button::Style::default()
                    }
                }
            })
            .on_press_maybe(enabled.then_some(msg));
        tip(b, label, Position::Bottom)
    };

    // Back / forward: the side opposite the window buttons.
    let nav_row = row![
        nav(Icon::ArrowLeft, can_back, Message::Back, "Back"),
        nav(Icon::ArrowRight, can_fwd, Message::Forward, "Forward"),
    ]
    .spacing(2)
    .padding(Padding::from([0.0, 8.0]))
    .align_y(Alignment::Center);

    let drag = mouse_area(
        container(text(halo_backend::APP_NAME).size(theme::BODY).font(theme::SEMIBOLD))
            .padding(Padding::from([0.0, 12.0]))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .on_press(Message::DragWindow(id))
    .on_double_click(Message::ToggleMaximize);

    // ── Window buttons ────────────────────────────────────────────────────────
    let mut kinds = [Kind::Min, Kind::Max, Kind::Close];
    if chrome::close_first(style, left) {
        // Close, then minimise, then maximise.
        kinds.sort_by_key(|k| match k {
            Kind::Close => 0,
            Kind::Min => 1,
            Kind::Max => 2,
        });
    }
    let last = kinds.len() - 1;
    let mut group = row![].align_y(Alignment::Center);
    for (n, kind) in kinds.iter().enumerate() {
        // The outermost button follows the window's rounded corner.
        let outer = if left { n == 0 } else { n == last };
        group = group.push(window_button(*kind, style, if outer { radius } else { 0.0 }, left, false));
    }
    group = match style {
        ButtonStyle::Windows => group,
        ButtonStyle::Mac => group.spacing(8).padding(Padding::from([0.0, 12.0])),
        ButtonStyle::Soft | ButtonStyle::Colour | ButtonStyle::Minimal => group.spacing(4).padding(Padding::from([0.0, 8.0])),
        _ => group.spacing(6).padding(Padding::from([0.0, 8.0])),
    };

    let mini: Option<Element<'_, Message>> = Some({
        tip(
            button(icon_box(Icon::PictureInPicture2, 13.0, 28.0, 24.0))
                .padding(0)
                .style(theme::btn_muted_square(theme::R_XS))
                .on_press(Message::OpenMini),
            "Mini player (Ctrl+M)",
            Position::Bottom,
        )
    });
    // The mini-player button sits on the inner side of the group.
    let mut controls = row![].align_y(Alignment::Center);
    match (left, mini) {
        (true, Some(m)) => controls = controls.push(group).push(m),
        (false, Some(m)) => controls = controls.push(m).push(group),
        (_, None) => controls = controls.push(group),
    }

    let bar = if left {
        row![controls, drag, nav_row]
    } else {
        row![nav_row, drag, controls]
    }
    .height(32)
    .width(Length::Fill)
    .align_y(Alignment::Center);

    // Over the blurred art in full-screen now playing, the bar is see-through.
    let fullscreen = app.fullscreen.open;
    container(bar)
        .style(move |th| {
            let mut s = if fullscreen { theme::clear(th) } else { theme::frame(th) };
            if radius > 0.0 && !fullscreen {
                s.border = Border {
                    radius: Radius { top_left: radius, top_right: radius, bottom_right: 0.0, bottom_left: 0.0 },
                    ..Border::default()
                };
            }
            s
        })
        .into()
}

fn window_button<'a>(kind: Kind, style: ButtonStyle, corner: f32, left: bool, preview: bool) -> Element<'a, Message> {
    let (ic, size, msg, label) = match kind {
        Kind::Min => (Icon::Minus, 14.0, Message::Minimize, "Minimize"),
        Kind::Max => (Icon::Square, 11.0, Message::ToggleMaximize, "Maximize"),
        Kind::Close => (Icon::X, 14.0, Message::CloseMain, "Close"),
    };
    let close = kind == Kind::Close;
    let b = match style {
        ButtonStyle::Mac => {
            let color = match kind {
                Kind::Close => theme::MAC_CLOSE,
                Kind::Min => theme::MAC_MIN,
                Kind::Max => theme::MAC_MAX,
            };
            button(Space::new().width(12).height(12)).padding(0).style(move |_, st| button::Style {
                background: Some(
                    match still(st, preview) {
                        button::Status::Hovered | button::Status::Pressed => a(color, 0.8),
                        _ => color,
                    }
                    .into(),
                ),
                border: Border { radius: 6.0.into(), ..Border::default() },
                ..button::Style::default()
            })
        }
        ButtonStyle::Soft => button(icon_box(ic, size - 2.0, 28.0, 24.0)).padding(0).style(move |_, st| {
            let k = t();
            let hot = matches!(still(st, preview), button::Status::Hovered | button::Status::Pressed);
            let (bg, fg): (Color, Color) = match (hot, close) {
                (true, true) => (k.destructive, theme::WHITE),
                (true, false) => (k.muted, k.foreground),
                (false, _) => (a(k.muted, 0.5), k.muted_fg),
            };
            button::Style {
                background: Some(bg.into()),
                text_color: fg,
                border: Border { radius: 7.0.into(), ..Border::default() },
                ..button::Style::default()
            }
        }),
        ButtonStyle::Minimal => button(icon_box(ic, size - 1.0, 28.0, 28.0)).padding(0).style(move |_, st| {
            let k = t();
            let hot = matches!(still(st, preview), button::Status::Hovered | button::Status::Pressed);
            let (bg, fg): (Option<Color>, Color) = match (hot, close) {
                (true, true) => (Some(a(k.destructive, 0.75)), theme::WHITE),
                (true, false) => (Some(k.muted), k.foreground),
                (false, _) => (None, k.muted_fg),
            };
            button::Style {
                background: bg.map(Into::into),
                text_color: fg,
                border: Border { radius: 14.0.into(), ..Border::default() },
                ..button::Style::default()
            }
        }),
        ButtonStyle::Colour => {
            let color = match kind {
                Kind::Close => theme::MAC_CLOSE,
                Kind::Min => theme::MAC_MIN,
                Kind::Max => theme::MAC_MAX,
            };
            button(icon_box(ic, size, 28.0, 24.0)).padding(0).style(move |_, st| {
                let hot = matches!(still(st, preview), button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: hot.then(|| a(color, 0.18).into()),
                    text_color: color,
                    border: Border { radius: 7.0.into(), ..Border::default() },
                    ..button::Style::default()
                }
            })
        }
        ButtonStyle::Round => button(icon_box(ic, size - 2.0, 22.0, 22.0)).padding(0).style(move |_, st| {
            let k = t();
            let hot = matches!(still(st, preview), button::Status::Hovered | button::Status::Pressed);
            let (bg, fg): (Color, Color) = match (hot, close) {
                (true, true) => (k.destructive, theme::WHITE),
                (true, false) => (k.muted, k.foreground),
                (false, _) => (a(k.muted, 0.5), k.muted_fg),
            };
            button::Style {
                background: Some(bg.into()),
                text_color: fg,
                border: Border { radius: 11.0.into(), ..Border::default() },
                ..button::Style::default()
            }
        }),
        _ => button(icon_box(ic, size, 44.0, 32.0)).padding(0).style(move |th, st| {
            let st = still(st, preview);
            let mut s = if close { theme::btn_close(th, st) } else { theme::btn_muted_square(0.0)(th, st) };
            if corner > 0.0 {
                s.border.radius = if left {
                    Radius { top_left: corner, top_right: 0.0, bottom_right: 0.0, bottom_left: 0.0 }
                } else {
                    Radius { top_left: 0.0, top_right: corner, bottom_right: 0.0, bottom_left: 0.0 }
                };
            }
            s
        }),
    };
    if preview {
        // A static picture for the settings list: no press, no tooltip, never "hovered".
        b.into()
    } else {
        tip(b.on_press(msg), label, Position::Bottom)
    }
}

/// In a settings preview the buttons always look idle.
fn still(st: button::Status, preview: bool) -> button::Status {
    if preview {
        button::Status::Active
    } else {
        st
    }
}

/// The min / max / close buttons in `style`, as a non-interactive picture
/// (Settings → Appearance → Window → Button style). `Auto` shows this OS's look.
pub fn preview<'a>(style: ButtonStyle) -> Element<'a, Message> {
    let style = style.resolve(chrome::current_os());
    let mut group = row![].align_y(Alignment::Center);
    let order = if style == ButtonStyle::Mac {
        [Kind::Close, Kind::Min, Kind::Max]
    } else {
        [Kind::Min, Kind::Max, Kind::Close]
    };
    for kind in order {
        group = group.push(window_button(kind, style, 0.0, false, true));
    }
    match style {
        ButtonStyle::Windows => group,
        ButtonStyle::Mac => group.spacing(8),
        _ => group.spacing(if matches!(style, ButtonStyle::Round) { 6 } else { 4 }),
    }
    .into()
}
