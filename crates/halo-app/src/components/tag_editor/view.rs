//! The tag editor window: title bar, then Browse (names) | Songs | Edit, with
//! the preview / progress / result dialogs on top.

use halo_backend::commands::tag_editor::{BrowseField, Field, TrackChange, WriteResult};
use iced::widget::{button, column, container, mouse_area, pick_list, row, scrollable, stack, text, text_input};
use iced::{window, Alignment, Element, Length, Padding};

use super::{form, tm, Msg, Stage, State};
use crate::app::{Halo, Message};
use crate::icons::Icon;
use crate::pages::common;
use crate::theme::{self, a, t};
use crate::ui::{self, icon_box};
use crate::widgets::surface::surface;

const NAME_ROW: f32 = 32.0;
const SONG_ROW: f32 = 40.0;
const YEAR_W: f32 = 40.0;
const NAMES_KEY: &str = "tag-editor-names";
const SONGS_KEY: &str = "tag-editor-songs";
/// The preview lists at most this many files (the rest are summarised).
const PREVIEW_MAX: usize = 300;

fn title_bar(id: window::Id) -> Element<'static, Message> {
    let ctl = |i: Icon, size: f32, msg: Msg, close: bool| {
        button(icon_box(i, size, 44.0, 32.0))
            .padding(0)
            .style(move |th, st| if close { theme::btn_close(th, st) } else { theme::btn_muted_square(0.0)(th, st) })
            .on_press(tm(msg))
    };
    let drag = mouse_area(
        container(text("Tag editor").size(theme::BODY).font(theme::SEMIBOLD))
            .padding(Padding::from([0.0, 16.0]))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .on_press(Message::DragWindow(id))
    .on_double_click(tm(Msg::ToggleMaximize));
    container(
        row![
            drag,
            ctl(Icon::Minus, 14.0, Msg::Minimize, false),
            ctl(Icon::Square, 11.0, Msg::ToggleMaximize, false),
            ctl(Icon::X, 14.0, Msg::Close, true),
        ]
        .height(32)
        .align_y(Alignment::Center),
    )
    .style(theme::frame)
    .into()
}

fn empty_label(field: BrowseField) -> &'static str {
    match field {
        BrowseField::Composer => "(no composer)",
        BrowseField::Artist => "(no artist)",
        BrowseField::AlbumArtist => "(no album artist)",
        BrowseField::Album => "(no album)",
        BrowseField::Genre => "(no genre)",
        BrowseField::Year => "(no year)",
        BrowseField::Folder => "(no folder)",
    }
}

/// Folders show their last two path parts; the rest show the name.
fn short_name(field: BrowseField, name: &str) -> String {
    if field != BrowseField::Folder {
        return name.to_string();
    }
    let parts: Vec<&str> = name.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    match parts.len() {
        0 => name.to_string(),
        1 => parts[0].to_string(),
        n => format!("{}/{}", parts[n - 2], parts[n - 1]),
    }
}

fn names_panel<'a>(app: &'a Halo, st: &'a State) -> Element<'a, Message> {
    let k = t();
    let picker = pick_list(&BrowseField::ALL[..], Some(st.field), |f| tm(Msg::Field(f)))
        .text_size(theme::BODY)
        .padding(Padding::from([4.0, 8.0]))
        .width(Length::Fill)
        .style(theme::pick)
        .menu_style(theme::pick_menu);
    let filter = text_input("Filter names", &st.name_filter)
        .on_input(|s| tm(Msg::NameFilter(s)))
        .size(theme::BODY)
        .padding(Padding::from([4.0, 8.0]))
        .style(theme::input_muted);

    let needle = st.name_filter.trim().to_lowercase();
    let visible: Vec<usize> = st
        .names
        .iter()
        .enumerate()
        .filter(|(_, n)| needle.is_empty() || n.name.to_lowercase().contains(&needle))
        .map(|(i, _)| i)
        .collect();
    let field = st.field;
    let list: Element<'a, Message> = if st.names_loading && st.names.is_empty() {
        container(ui::muted("Loading…", theme::SMALL)).padding(8).into()
    } else if visible.is_empty() {
        container(ui::muted("No names match.", theme::SMALL)).padding(8).into()
    } else {
        common::vlist(NAMES_KEY.into(), &app.pages.scroll, visible.len(), NAME_ROW, 8.0, move |i| {
            let n = &st.names[visible[i]];
            let picked = st.picked.contains(&n.name);
            let label: Element<'_, Message> = if n.name.is_empty() {
                ui::trunc(empty_label(field), theme::BODY).color(k.muted_fg).into()
            } else {
                ui::trunc(short_name(field, &n.name), theme::BODY).into()
            };
            let name = n.name.clone();
            surface(
                row![label, text(n.count.to_string()).size(theme::SMALL).color(k.muted_fg)]
                    .spacing(8)
                    .align_y(Alignment::Center),
            )
            .padding(Padding::from([0.0, 10.0]))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |s| theme::list_row(picked, s.hovered))
            .on_press(tm(Msg::PickName(name)))
            .into()
        })
    };
    let hint = ui::muted("Ctrl-click to pick several.", theme::SMALL);
    container(column![picker, filter, list, hint].spacing(8).padding(Padding::from([12.0, 12.0])))
        .width(260)
        .height(Length::Fill)
        .style(theme::frame)
        .into()
}

fn cell<'a>(s: impl Into<std::borrow::Cow<'a, str>>, portion: u16, muted: bool) -> Element<'a, Message> {
    let mut c = ui::trunc(s, theme::BODY);
    if muted {
        c = c.color(t().muted_fg);
    }
    container(c).width(Length::FillPortion(portion)).into()
}

fn songs_panel<'a>(app: &'a Halo, st: &'a State) -> Element<'a, Message> {
    let k = t();
    let n = st.tracks.len();
    let count = if st.tracks_loading {
        "Reading tags…".to_string()
    } else {
        format!("{} · {} selected", crate::format::plural((n) as i64, "song", "songs"), st.selected.len())
    };
    let small = |label: &'static str, msg: Msg, enabled: bool| {
        button(text(label).size(theme::SMALL))
            .padding(Padding::from([2.0, 8.0]))
            .style(theme::btn_ghost)
            .on_press_maybe(enabled.then(|| tm(msg)))
    };
    let head = row![
        text(count).size(theme::BODY).font(theme::MEDIUM).width(Length::Fill),
        small("Select all", Msg::SelectAll, n > 0),
        small("Select none", Msg::SelectNone, !st.selected.is_empty()),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    let header = |s: &'static str, p: u16| {
        container(text(s).size(theme::SMALL).font(theme::MEDIUM).color(k.muted_fg)).width(Length::FillPortion(p))
    };
    let columns = row![
        header("Title", 5),
        header("Artist", 4),
        header("Album", 4),
        header("Composer", 4),
        container(text("Year").size(theme::SMALL).font(theme::MEDIUM).color(k.muted_fg)).width(YEAR_W),
    ]
        .spacing(12)
        .padding(Padding::from([0.0, 10.0]));

    let body: Element<'a, Message> = if st.picked.is_empty() {
        container(ui::muted("Pick a name on the left to see its songs.", theme::BODY))
            .padding(16)
            .into()
    } else {
        let d = st.delims.as_str();
        common::vlist(SONGS_KEY.into(), &app.pages.scroll, n, SONG_ROW, 8.0, move |i| {
            let tr = &st.tracks[i];
            let selected = st.selected.contains(&i);
            let title = tr.title.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| tr.file_name().to_string());
            let first = column![
                ui::trunc(title, theme::BODY),
                ui::trunc(tr.error.as_ref().map_or_else(|| tr.file_name().to_string(), |e| format!("Can't read: {e}")), theme::SMALL)
                    .color(if tr.error.is_some() { theme::RED_400 } else { k.muted_fg }),
            ]
            .width(Length::FillPortion(5));
            let year = tr.year.map(|y| y.to_string()).unwrap_or_default();
            surface(
                row![
                    first,
                    cell(tr.get(Field::Artists).display(d), 4, false),
                    cell(tr.album.clone().unwrap_or_default(), 4, false),
                    cell(tr.get(Field::Composers).display(d), 4, false),
                    container(text(year).size(theme::BODY).color(k.muted_fg)).width(YEAR_W),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([0.0, 10.0]))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |s| theme::list_row(selected, s.hovered))
            .on_press(tm(Msg::ClickRow(i)))
            .into()
        })
    };
    column![head, columns, body]
        .spacing(8)
        .padding(Padding::from([12.0, 12.0]))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn edit_panel(st: &State) -> Element<'_, Message> {
    let k = t();
    let dirty = st.form.dirty_count();
    let sel = st.selected.len();
    let title = if sel == 0 {
        "Nothing selected".to_string()
    } else {
        format!("Edit {}", crate::format::plural((sel) as i64, "song", "songs"))
    };
    let head = row![
        text(title).size(theme::BODY).font(theme::MEDIUM).width(Length::Fill),
        button(text("Reset").size(theme::SMALL))
            .padding(Padding::from([2.0, 8.0]))
            .style(theme::btn_ghost)
            .on_press_maybe((dirty > 0).then(|| tm(Msg::Form(form::Msg::ResetAll)))),
    ]
    .align_y(Alignment::Center)
    .padding(Padding::from([0.0, 16.0]));

    let mut footer = column![].spacing(8);
    if let Some(e) = &st.error {
        footer = footer.push(text(e.as_str()).size(theme::SMALL).color(theme::RED_400));
    }
    let undo: Element<'_, Message> = match &st.last_batch {
        Some(b) => button(text(format!("Undo last edit ({})", crate::format::plural((b.files as usize) as i64, "file", "files"))).size(theme::SMALL))
            .padding(Padding::from([4.0, 8.0]))
            .style(theme::btn_ghost)
            .on_press(tm(Msg::Undo))
            .into(),
        None => iced::widget::space().into(),
    };
    let preview_label = match dirty {
        0 => "Preview changes".to_string(),
        n => format!("Preview changes ({n})"),
    };
    footer = footer.push(
        row![
            container(undo).width(Length::Fill),
            button(text(preview_label).size(theme::BODY).font(theme::MEDIUM))
                .padding(Padding::from([5.0, 12.0]))
                .style(theme::btn_primary)
                .on_press_maybe((dirty > 0 && sel > 0).then(|| tm(Msg::Preview))),
        ]
        .align_y(Alignment::Center),
    );

    let body: Element<'_, Message> = if sel == 0 {
        container(ui::muted("Select songs to edit their tags.", theme::BODY))
            .padding(16)
            .height(Length::Fill)
            .into()
    } else {
        form::view(&st.form)
    };
    container(
        column![
            head,
            body,
            container(footer).padding(Padding::from([12.0, 16.0])).width(Length::Fill),
        ]
        .spacing(8)
        .padding(Padding::ZERO.top(12.0)),
    )
    .width(340)
    .height(Length::Fill)
    .style(move |_| iced::widget::container::Style {
        background: Some(k.sidebar.into()),
        ..Default::default()
    })
    .into()
}

// ── Dialogs ───────────────────────────────────────────────────────────────────

fn change_list<'a>(changes: &'a [TrackChange], delims: &'a str) -> Element<'a, Message> {
    let k = t();
    let mut col = column![].spacing(12);
    for c in changes.iter().take(PREVIEW_MAX) {
        let name = std::path::Path::new(&c.file_path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| c.file_path.clone());
        let mut file = column![ui::trunc(name, theme::BODY).font(theme::MEDIUM)].spacing(2);
        for fc in &c.changes {
            let old = fc.old.display(delims);
            let new = fc.new.display(delims);
            let show = |s: String| if s.is_empty() { "(empty)".to_string() } else { s };
            file = file.push(
                row![
                    text(fc.field.label()).size(theme::SMALL).color(k.muted_fg).width(96),
                    text(show(old)).size(theme::SMALL).color(a(k.foreground, 0.6)),
                    text("→").size(theme::SMALL).color(k.muted_fg),
                    text(show(new)).size(theme::SMALL).color(k.primary),
                ]
                .spacing(8)
                .wrap(),
            );
        }
        col = col.push(file);
    }
    if changes.len() > PREVIEW_MAX {
        col = col.push(ui::muted(format!("…and {} more files.", changes.len() - PREVIEW_MAX), theme::SMALL));
    }
    scrollable(col.padding(Padding::ZERO.right(12.0)))
        .direction(theme::vscroll())
        .style(theme::scroll)
        .height(Length::Fixed(380.0))
        .into()
}

fn failures(failed: &[WriteResult]) -> Element<'_, Message> {
    let mut col = column![].spacing(4);
    for f in failed.iter().take(50) {
        let name = std::path::Path::new(&f.file_path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        col = col.push(
            text(format!("{name}: {}", f.error.as_deref().unwrap_or("")))
                .size(theme::SMALL)
                .color(theme::RED_400),
        );
    }
    scrollable(col).direction(theme::vscroll()).style(theme::scroll).height(Length::Shrink).into()
}

fn btn<'a>(label: String, style: fn(&iced::Theme, button::Status) -> button::Style, msg: Option<Message>) -> Element<'a, Message> {
    button(text(label).size(theme::BODY).font(theme::MEDIUM))
        .padding(Padding::from([5.0, 12.0]))
        .style(style)
        .on_press_maybe(msg)
        .into()
}

fn dialog(st: &State) -> Option<Element<'_, Message>> {
    let k = t();
    Some(match &st.stage {
        Stage::Editing => return None,
        Stage::Preview(changes) if changes.is_empty() => ui::modal(
            "Nothing to change",
            ui::muted("The selected songs already have these values.", theme::BODY),
            Some(row![iced::widget::space().width(Length::Fill), btn("OK".into(), theme::btn_primary, Some(tm(Msg::CancelPreview)))].into()),
            420.0,
            tm(Msg::CancelPreview),
        ),
        Stage::Preview(changes) => {
            let n = changes.len();
            let body = column![
                ui::muted(
                    format!(
                        "These tags will be written into {}. You can undo this afterwards.",
                        crate::format::plural((n) as i64, "file", "files")
                    ),
                    theme::SMALL,
                ),
                change_list(changes, &st.delims),
            ]
            .spacing(12);
            let footer = row![
                iced::widget::space().width(Length::Fill),
                btn("Cancel".into(), theme::btn_outline, Some(tm(Msg::CancelPreview))),
                btn(format!("Save {}", crate::format::plural((n) as i64, "file", "files")), theme::btn_primary, Some(tm(Msg::Save))),
            ]
            .spacing(8);
            ui::modal("Preview changes", body, Some(footer.into()), 640.0, tm(Msg::CancelPreview))
        }
        Stage::Saving { changes, done, .. } => {
            let total = changes.len().max(1);
            let bar = container(ui::progress(*done as f32 / total as f32, 6.0, k.primary, 3.0))
                .width(Length::Fill)
                .style(theme::muted_box(1.0, 3.0));
            let body = column![
                text(format!("Writing {} of {}…", done, changes.len())).size(theme::BODY),
                bar,
            ]
            .spacing(12);
            blocking("Saving tags", body)
        }
        Stage::Undoing => blocking("Undoing", ui::muted("Putting the old tags back…", theme::BODY)),
        Stage::Done { undo, ok, failed } => {
            let what = if *undo { "Restored" } else { "Saved" };
            let mut body = column![text(format!("{what} {}.", crate::format::plural((*ok) as i64, "file", "files"))).size(theme::BODY)].spacing(8);
            if !failed.is_empty() {
                body = body.push(
                    text(format!("{} couldn't be written:", crate::format::plural((failed.len()) as i64, "file", "files")))
                        .size(theme::BODY)
                        .color(theme::RED_400),
                );
                body = body.push(failures(failed));
            }
            let footer = row![iced::widget::space().width(Length::Fill), btn("OK".into(), theme::btn_primary, Some(tm(Msg::Dismiss)))];
            ui::modal(if *undo { "Undo finished" } else { "Tags saved" }, body, Some(footer.into()), 480.0, tm(Msg::Dismiss))
        }
    })
}

/// A dialog without a close button: work in progress.
fn blocking<'a>(title: &'a str, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    use iced::widget::{center, opaque};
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

pub fn view(app: &Halo, id: window::Id) -> Element<'_, Message> {
    let st = &app.tag_editor;
    let body = row![names_panel(app, st), songs_panel(app, st), edit_panel(st)].height(Length::Fill);
    let shell = column![title_bar(id), body].width(Length::Fill).height(Length::Fill);
    let mut layers = stack![container(shell).style(theme::page)].width(Length::Fill).height(Length::Fill);
    if let Some(d) = dialog(st) {
        layers = layers.push(d);
    }
    layers.push(crate::app::resize_handles(id)).into()
}
