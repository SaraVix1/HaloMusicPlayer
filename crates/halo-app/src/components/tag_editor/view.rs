//! The "Edit tags…" dialog: cover, the fields, an album's songs, then Save
//! (and Undo of the last save); the saving / result dialogs.

use halo_backend::commands::tag_editor::{Field, WriteResult};
use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length, Padding};

use super::{label, narrow, tm, Form, Msg, Row, Stage, State};
use crate::app::{Halo, Message};
use crate::theme::{self, t};
use crate::ui::{self, spin, spin_angle, Spinner};

const WIDTH: f32 = 560.0;
/// The album's song list scrolls past this height.
const SONGS_H: f32 = 240.0;

fn btn<'a>(label: String, style: fn(&iced::Theme, button::Status) -> button::Style, msg: Option<Message>) -> Element<'a, Message> {
    button(text(label).size(theme::BODY).font(theme::MEDIUM))
        .padding(Padding::from([5.0, 12.0]))
        .style(style)
        .on_press_maybe(msg)
        .into()
}

fn input<'a>(placeholder: &str, value: &str, on: impl Fn(String) -> Message + 'a) -> iced::widget::TextInput<'a, Message> {
    text_input(placeholder, value)
        .on_input(on)
        .on_submit(tm(Msg::Save))
        .size(theme::BODY)
        .padding(Padding::from([4.0, 8.0]))
        .style(theme::input_muted)
}

fn field<'a>(st: &'a Form, f: Field, r: &'a Row) -> Element<'a, Message> {
    let k = t();
    let head = text(label(f, st.books))
        .size(theme::SMALL)
        .font(theme::MEDIUM)
        .color(if r.dirty() { k.primary } else { k.muted_fg });
    let placeholder = if r.mixed { "Different on each song — leave empty to keep" } else { "" };
    column![head, input(placeholder, &r.text, move |v| tm(Msg::Input(f, v)))]
        .spacing(4)
        .width(Length::Fill)
        .into()
}

/// The fields, two to a line where they fit (numbers share a line).
fn fields(st: &Form) -> Element<'_, Message> {
    let mut col = column![].spacing(10);
    let mut pending: Option<Element<'_, Message>> = None;
    for (f, r) in &st.rows {
        let el = field(st, *f, r);
        let half = narrow(*f) || matches!(f, Field::Series | Field::Genres | Field::Composers);
        match (half, pending.take()) {
            (true, Some(first)) => col = col.push(row![first, el].spacing(10)),
            (true, None) => pending = Some(el),
            (false, first) => {
                if let Some(first) = first {
                    col = col.push(first);
                }
                col = col.push(el);
            }
        }
    }
    if let Some(last) = pending {
        col = col.push(last);
    }
    col.into()
}

/// An album's songs: track # and title each.
fn songs(st: &Form) -> Option<Element<'_, Message>> {
    if !st.target.many() || st.songs.is_empty() {
        return None;
    }
    let k = t();
    let what = if st.books { "Chapters" } else { "Songs" };
    let mut list = column![].spacing(6);
    for (i, s) in st.songs.iter().enumerate() {
        list = list.push(
            row![
                input("#", &s.track, move |v| tm(Msg::SongTrack(i, v))).width(56),
                input(st.tracks[i].file_name(), &s.title, move |v| tm(Msg::SongTitle(i, v))).width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    Some(
        column![
            text(format!("{what} ({})", st.songs.len())).size(theme::SMALL).font(theme::MEDIUM).color(k.muted_fg),
            scrollable(list.padding(Padding::ZERO.right(12.0)))
                .direction(theme::vscroll())
                .style(theme::scroll)
                .height(Length::Shrink)
                .height(if st.songs.len() > 6 { Length::Fixed(SONGS_H) } else { Length::Shrink }),
        ]
        .spacing(6)
        .into(),
    )
}

/// What the dialog needs besides its fields: title, the line under them, buttons, margins.
const AROUND: f32 = 216.0;

fn editing<'a>(st: &'a State, form: &'a Form, window_h: f32) -> Element<'a, Message> {
    if st.loading {
        let body = row![spin(Spinner::Loader, 16.0, spin_angle(), t().muted_fg), ui::muted("Reading tags…", theme::BODY)]
            .spacing(8)
            .align_y(Alignment::Center);
        return ui::modal(form.title(), body, None, WIDTH, tm(Msg::Close));
    }
    let mut body = column![super::cover::section(st), fields(form)].spacing(16);
    if let Some(s) = songs(form) {
        body = body.push(s);
    }
    if let Some(e) = &st.error {
        body = body.push(text(e.as_str()).size(theme::SMALL).color(theme::RED_400));
    }
    let body = scrollable(body.padding(Padding::ZERO.right(16.0)))
        .direction(theme::vscroll())
        .style(theme::scroll)
        .height(Length::Shrink);
    // (A column gives its first child all it asks for: the buttons would fall off a low window.)
    let body = container(body).max_height((window_h - AROUND).max(120.0));

    let undo: Element<'_, Message> = match &form.last_batch {
        Some(b) => button(text(format!("Undo last edit ({})", crate::format::plural(b.files, "file", "files"))).size(theme::SMALL))
            .padding(Padding::from([4.0, 8.0]))
            .style(theme::btn_ghost)
            .on_press(tm(Msg::Undo))
            .into(),
        None => iced::widget::space().into(),
    };
    let more = row![
        ui::muted("Need more?", theme::SMALL),
        button(text("Try Halo Tagsmith").size(theme::SMALL).font(theme::MEDIUM))
            .padding(Padding::from([2.0, 4.0]))
            .style(theme::btn_link)
            .on_press(tm(Msg::Tagsmith)),
    ]
    .align_y(Alignment::Center);
    let body = column![body, more].spacing(12);
    let footer = row![
        container(undo).width(Length::Fill),
        btn("Cancel".into(), theme::btn_outline, Some(tm(Msg::Close))),
        btn("Save".into(), theme::btn_primary, super::dirty(st).then(|| tm(Msg::Save))),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    ui::modal(form.title(), body, Some(footer.into()), WIDTH, tm(Msg::Close))
}

fn failures(failed: &[WriteResult]) -> Element<'_, Message> {
    let mut col = column![].spacing(4);
    for f in failed.iter().take(50) {
        let name = std::path::Path::new(&f.file_path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        col = col.push(text(format!("{name}: {}", f.error.as_deref().unwrap_or(""))).size(theme::SMALL).color(theme::RED_400));
    }
    scrollable(col).direction(theme::vscroll()).style(theme::scroll).height(Length::Shrink).into()
}

/// A dialog that can't be closed (files are being written).
fn blocking<'a>(title: &'a str, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    use iced::widget::{center, opaque, stack};
    let card = container(column![text(title).size(theme::BODY).font(theme::MEDIUM), body.into()].spacing(16))
        .padding(16)
        .width(420)
        .style(theme::dialog);
    stack![
        opaque(container(iced::widget::space()).width(Length::Fill).height(Length::Fill).style(theme::backdrop(0.10))),
        center(opaque(card)),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// The editor's dialog, drawn over the main window like Halo's other dialogs.
pub fn overlay(app: &Halo) -> Option<Element<'_, Message>> {
    let st = &app.tag_editor;
    let form = st.form.as_ref()?;
    let k = t();
    let busy = |what: &'static str| {
        let line = row![spin(Spinner::Loader, 16.0, spin_angle(), k.muted_fg), ui::muted(what, theme::BODY)]
            .spacing(8)
            .align_y(Alignment::Center);
        blocking(if what.starts_with("Writing") { "Saving tags" } else { "Undoing" }, line)
    };
    Some(match &st.stage {
        Stage::Editing => editing(st, form, app.main_size.height),
        Stage::Cover(mode) => super::cover::dialog(st, *mode),
        Stage::Saving => busy("Writing the tags into the files…"),
        Stage::Undoing => busy("Putting the old tags back…"),
        Stage::Done { undo, ok, failed } => {
            let what = if *undo { "Restored" } else { "Saved" };
            let mut body = column![text(format!("{what} {}.", crate::format::plural(*ok as i64, "file", "files"))).size(theme::BODY)].spacing(8);
            if !failed.is_empty() {
                body = body.push(
                    text(format!("{} couldn't be written:", crate::format::plural(failed.len() as i64, "file", "files")))
                        .size(theme::BODY)
                        .color(theme::RED_400),
                );
                body = body.push(failures(failed));
            }
            let mut footer = row![iced::widget::space().width(Length::Fill)].spacing(8);
            if *undo {
                footer = footer.push(btn("OK".into(), theme::btn_primary, Some(tm(Msg::Dismiss))));
            } else {
                if *ok > 0 && form.last_batch.is_some() {
                    footer = footer.push(btn("Undo".into(), theme::btn_outline, Some(tm(Msg::Undo))));
                }
                footer = footer.push(btn("Done".into(), theme::btn_primary, Some(tm(Msg::Close))));
            }
            let title = if *undo { "Undo finished" } else { "Tags saved" };
            ui::modal(title, body, Some(footer.into()), 480.0, tm(if *undo { Msg::Dismiss } else { Msg::Close }))
        }
    })
}
