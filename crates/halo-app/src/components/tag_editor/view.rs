//! The tag editor window: title bar, then Browse (names) | Songs | Edit, with
//! the preview / progress / result dialogs on top.

use halo_backend::commands::tag_editor::{BrowseField, Field, FieldChange, TrackChange, WriteResult, PLACEHOLDERS};
use iced::widget::{button, column, container, mouse_area, pick_list, row, scrollable, stack, text, text_input};
use iced::{window, Alignment, Element, Length, Padding};

use super::{alias_matches, form, tm, MergeDraft, Msg, NameMode, NamesDraft, Online, ReplaceDraft, ReplaceIn, Stage, State};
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
    let mut head = row![text(count).size(theme::BODY).font(theme::MEDIUM).width(Length::Fill)]
        .spacing(4)
        .align_y(Alignment::Center);
    if st.picked.len() >= 2 && st.field.tag_field().is_some() {
        let names: Vec<String> = st.picked.iter().filter(|n| !n.is_empty()).cloned().collect();
        head = head.push(
            button(text(format!("Merge {} names…", names.len())).size(theme::SMALL))
                .padding(Padding::from([2.0, 8.0]))
                .style(theme::btn_outline)
                .on_press_maybe((names.len() >= 2).then(|| tm(Msg::StartMerge(names, Vec::new())))),
        );
    }
    let head = row![
        head,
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
    let mut col = column![head].spacing(8);
    if let Some(s) = suggestions(st) {
        col = col.push(s);
    }
    col.push(columns)
        .push(body)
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
    let action = |label: &'static str, msg: Option<Message>| {
        button(text(label).size(theme::SMALL))
            .padding(Padding::from([2.0, 8.0]))
            .style(theme::btn_ghost)
            .on_press_maybe(msg)
    };
    let head = column![
        text(title).size(theme::BODY).font(theme::MEDIUM),
        row![
            action("Find & replace", (sel > 0).then(|| tm(Msg::OpenReplace))),
            action("File names", (sel > 0).then(|| tm(Msg::OpenNames))),
            iced::widget::space().width(Length::Fill),
            action("Reset", (dirty > 0).then(|| tm(Msg::Form(form::Msg::ResetAll)))),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
    ]
    .spacing(2)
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

/// "Suggestions for <name>": similar library names and the MusicBrainz
/// lookup, each with Merge….
fn suggestions(st: &State) -> Option<Element<'_, Message>> {
    let s = st.suggest.as_ref()?;
    let k = t();
    let merge_btn = |label: &'static str, from: Vec<String>, extra: Vec<String>| {
        button(text(label).size(theme::SMALL))
            .padding(Padding::from([2.0, 8.0]))
            .style(theme::btn_outline)
            .on_press(tm(Msg::StartMerge(from, extra)))
    };
    let line = |left: Element<'static, Message>, right: Element<'static, Message>| -> Element<'static, Message> {
        row![container(left).width(Length::Fill), right].spacing(8).align_y(Alignment::Center).into()
    };
    let songs = |n: i64| crate::format::plural(n, "song", "songs");

    let mut col = column![
        text(format!("Suggestions for “{}”", s.name)).size(theme::SMALL).font(theme::MEDIUM).color(k.muted_fg)
    ]
    .spacing(6);
    for n in &s.similar {
        col = col.push(line(
            row![
                text(n.name.clone()).size(theme::BODY),
                text(format!("· {} · looks similar", songs(n.count))).size(theme::SMALL).color(k.muted_fg),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into(),
            merge_btn("Merge…", vec![s.name.clone(), n.name.clone()], Vec::new()).into(),
        ));
    }
    if s.similar.is_empty() {
        col = col.push(ui::muted("No similar names in your library.", theme::SMALL));
    }

    if st.field.is_person() {
        match &s.online {
            Online::Idle => {
                col = col.push(
                    button(row![icon_box(Icon::Search, 12.0, 14.0, 14.0), text("Look up on MusicBrainz").size(theme::SMALL)].spacing(6).align_y(Alignment::Center))
                        .padding(Padding::from([2.0, 8.0]))
                        .style(theme::btn_ghost)
                        .on_press(tm(Msg::LookUpOnline)),
                )
            }
            Online::Loading => col = col.push(ui::muted("Looking up on MusicBrainz…", theme::SMALL)),
            Online::Failed(e) => {
                col = col.push(
                    row![
                        text(e.clone()).size(theme::SMALL).color(theme::RED_400),
                        button(text("Try again").size(theme::SMALL)).padding(Padding::from([2.0, 8.0])).style(theme::btn_ghost).on_press(tm(Msg::LookUpOnline)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
            }
            Online::Found(found) if found.is_empty() => {
                col = col.push(ui::muted("MusicBrainz doesn't know this name.", theme::SMALL))
            }
            Online::Found(found) => {
                for a in found {
                    let about = a.disambiguation.as_ref().map(|d| format!(" · {d}")).unwrap_or_default();
                    let official: Element<'static, Message> = row![
                        text(a.name.clone()).size(theme::BODY),
                        text(format!("· MusicBrainz{about}")).size(theme::SMALL).color(k.muted_fg),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .into();
                    let right: Element<'static, Message> = if a.name == s.name {
                        ui::muted("Same spelling", theme::SMALL).into()
                    } else {
                        merge_btn("Use this spelling…", vec![s.name.clone()], vec![a.name.clone()]).into()
                    };
                    col = col.push(line(official, right));
                }
                for n in alias_matches(st, found) {
                    let official = found.first().map(|a| a.name.clone()).into_iter().collect::<Vec<_>>();
                    col = col.push(line(
                        row![
                            text(n.name.clone()).size(theme::BODY),
                            text(format!("· {} · same artist on MusicBrainz", songs(n.count))).size(theme::SMALL).color(k.muted_fg),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center)
                        .into(),
                        merge_btn("Merge…", vec![s.name.clone(), n.name.clone()], official).into(),
                    ));
                }
            }
        }
    }
    Some(
        container(col)
            .padding(Padding::from([10.0, 12.0]))
            .width(Length::Fill)
            .style(theme::muted_box(0.35, theme::R_LG))
            .into(),
    )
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
            let (old, new) = shown(fc, delims);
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

/// A change's old / new values as text; renames show just the file names.
fn shown(fc: &FieldChange, delims: &str) -> (String, String) {
    let base = |s: String| {
        std::path::Path::new(&s).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(s)
    };
    let (old, new) = (fc.old.display(delims), fc.new.display(delims));
    if fc.field == Field::FileName {
        (base(old), base(new))
    } else {
        (old, new)
    }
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
        Stage::Merge(d) => merge_dialog(st, d),
        Stage::Replace(d) => replace_dialog(st, d),
        Stage::Names(d) => names_dialog(st, d),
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

/// "Merge names": which names, and which spelling to keep.
fn merge_dialog<'a>(st: &'a State, d: &'a MergeDraft) -> Element<'a, Message> {
    let k = t();
    let count = |n: &str| st.names.iter().find(|x| x.name == n).map_or(0, |x| x.count);
    let mut names = column![].spacing(4);
    for n in &d.from {
        names = names.push(
            row![
                text(n.as_str()).size(theme::BODY),
                text(crate::format::plural(count(n), "song", "songs")).size(theme::SMALL).color(k.muted_fg),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    let mut chips = row![].spacing(6);
    for o in &d.options {
        chips = chips.push(
            button(text(o.as_str()).size(theme::SMALL))
                .padding(Padding::from([3.0, 10.0]))
                .style(theme::btn_chip(d.target == *o, theme::R_FULL))
                .on_press(tm(Msg::MergeTarget(o.clone()))),
        );
    }
    let mut body = column![
        ui::muted("These names become one. Only this name changes in each song; its other names stay.", theme::SMALL),
        names,
        text("Spelling to keep").size(theme::SMALL).font(theme::MEDIUM).color(k.muted_fg),
        chips.wrap(),
        text_input("Or type a spelling", &d.target)
            .on_input(|s| tm(Msg::MergeTarget(s)))
            .on_submit(tm(Msg::ConfirmMerge))
            .size(theme::BODY)
            .padding(Padding::from([4.0, 8.0]))
            .style(theme::input_muted),
    ]
    .spacing(10);
    if let Some(e) = &st.error {
        body = body.push(text(e.as_str()).size(theme::SMALL).color(theme::RED_400));
    }
    let ready = !d.loading && !d.target.trim().is_empty();
    let footer = row![
        iced::widget::space().width(Length::Fill),
        btn("Cancel".into(), theme::btn_outline, Some(tm(Msg::Dismiss))),
        btn(
            if d.loading { "Reading songs…".into() } else { "Preview changes".into() },
            theme::btn_primary,
            ready.then(|| tm(Msg::ConfirmMerge)),
        ),
    ]
    .spacing(8);
    ui::modal("Merge names", body, Some(footer.into()), 480.0, tm(Msg::Dismiss))
}

/// "Find & replace" in the selected songs, with a live count and examples.
fn replace_dialog<'a>(st: &'a State, d: &'a ReplaceDraft) -> Element<'a, Message> {
    let k = t();
    let input = |ph: &'static str, v: &'a str, f: fn(String) -> Msg| {
        text_input(ph, v)
            .on_input(move |s| tm(f(s)))
            .on_submit(tm(Msg::ConfirmReplace))
            .size(theme::BODY)
            .padding(Padding::from([4.0, 8.0]))
            .style(theme::input_muted)
    };
    let label = |s: &'static str| text(s).size(theme::SMALL).font(theme::MEDIUM).color(k.muted_fg);
    let within = pick_list(ReplaceIn::options(), Some(d.within), |w| tm(Msg::ReplaceWithin(w)))
        .text_size(theme::BODY)
        .padding(Padding::from([4.0, 8.0]))
        .width(Length::Fill)
        .style(theme::pick)
        .menu_style(theme::pick_menu);

    let n = st.selected.len();
    let summary: Element<'a, Message> = if d.fr.find.is_empty() {
        ui::muted("Type the text to find.", theme::SMALL).into()
    } else if d.result.is_empty() {
        ui::muted(format!("No matches in the {} selected.", crate::format::plural(n as i64, "song", "songs")), theme::SMALL).into()
    } else {
        let mut col = column![text(format!(
            "Changes {} of {} selected.",
            d.result.len(),
            crate::format::plural(n as i64, "song", "songs")
        ))
        .size(theme::SMALL)
        .font(theme::MEDIUM)]
        .spacing(4);
        let show = |s: String| if s.is_empty() { "(empty)".to_string() } else { s };
        for fc in d.result.iter().flat_map(|c| c.changes.iter()).take(5) {
            col = col.push(
                row![
                    text(fc.field.label()).size(theme::SMALL).color(k.muted_fg).width(96),
                    text(show(fc.old.display(&st.delims))).size(theme::SMALL).color(a(k.foreground, 0.6)),
                    text("→").size(theme::SMALL).color(k.muted_fg),
                    text(show(fc.new.display(&st.delims))).size(theme::SMALL).color(k.primary),
                ]
                .spacing(8)
                .wrap(),
            );
        }
        col.into()
    };
    let body = column![
        column![label("In"), within].spacing(4),
        column![label("Find"), input("Text to find", &d.fr.find, Msg::ReplaceFind)].spacing(4),
        column![label("Replace with"), input("Leave empty to remove it", &d.fr.with, Msg::ReplaceWith)].spacing(4),
        row![
            ui::check(d.fr.match_case, "Match case", tm(Msg::ReplaceCase(!d.fr.match_case))),
            ui::check(d.fr.whole_word, "Whole words only", tm(Msg::ReplaceWord(!d.fr.whole_word))),
        ]
        .spacing(16),
        // Fixed height: the dialog doesn't resize (and jump) as you type.
        container(summary)
            .padding(Padding::from([8.0, 10.0]))
            .width(Length::Fill)
            .height(Length::Fixed(140.0))
            .clip(true)
            .style(theme::muted_box(0.35, theme::R_MD)),
    ]
    .spacing(12);
    let footer = row![
        iced::widget::space().width(Length::Fill),
        btn("Cancel".into(), theme::btn_outline, Some(tm(Msg::Dismiss))),
        btn("Preview changes".into(), theme::btn_primary, (!d.result.is_empty()).then(|| tm(Msg::ConfirmReplace))),
    ]
    .spacing(8);
    ui::modal("Find & replace", body, Some(footer.into()), 520.0, tm(Msg::Dismiss))
}

/// "File names": fill tags from file names, or rename files from tags.
fn names_dialog<'a>(st: &'a State, d: &'a NamesDraft) -> Element<'a, Message> {
    let k = t();
    let mode = |m: NameMode, label: &'static str| {
        button(text(label).size(theme::SMALL))
            .padding(Padding::from([3.0, 10.0]))
            .style(theme::btn_segment(d.mode == m))
            .on_press(tm(Msg::NamesMode(m)))
    };
    let about = match d.mode {
        NameMode::TagsFromNames => {
            "Reads each selected song's file name. “01 - Song.mp3” with %track% - %title% sets track 1 and title “Song”. Add folders with /, e.g. %album%/%title%."
        }
        NameMode::Rename => {
            "Renames the selected song files in their own folders, keeping the extension. Their .lrc lyrics files are renamed too."
        }
    };
    let mut chips = row![].spacing(4);
    for (ph, _) in PLACEHOLDERS.iter().filter(|(p, _)| d.mode == NameMode::TagsFromNames || *p != "%ignore%") {
        chips = chips.push(
            button(text(*ph).size(theme::SMALL))
                .padding(Padding::from([2.0, 8.0]))
                .style(theme::btn_chip(false, theme::R_FULL))
                .on_press(tm(Msg::NamesInsert(ph))),
        );
    }
    let n = st.selected.len();
    let summary: Element<'a, Message> = match &d.result {
        Err(e) => text(e.as_str()).size(theme::SMALL).color(theme::RED_400).into(),
        Ok(plan) => {
            let mut col = column![text(format!(
                "Changes {} of {}.",
                plan.changes.len(),
                crate::format::plural(n as i64, "selected song", "selected songs")
            ))
            .size(theme::SMALL)
            .font(theme::MEDIUM)]
            .spacing(4);
            for fc in plan.changes.iter().flat_map(|c| c.changes.iter()).take(4) {
                let (old, new) = shown(fc, &st.delims);
                col = col.push(
                    row![
                        text(fc.field.label()).size(theme::SMALL).color(k.muted_fg).width(84),
                        text(if old.is_empty() { "(empty)".into() } else { old }).size(theme::SMALL).color(a(k.foreground, 0.6)),
                        text("→").size(theme::SMALL).color(k.muted_fg),
                        text(new).size(theme::SMALL).color(k.primary),
                    ]
                    .spacing(8)
                    .wrap(),
                );
            }
            if !plan.skipped.is_empty() {
                col = col.push(
                    text(format!("Skips {}:", crate::format::plural(plan.skipped.len() as i64, "song", "songs")))
                        .size(theme::SMALL)
                        .font(theme::MEDIUM)
                        .color(k.muted_fg),
                );
                for (file, why) in plan.skipped.iter().take(3) {
                    col = col.push(text(format!("{file} — {why}")).size(theme::SMALL).color(k.muted_fg));
                }
            }
            col.into()
        }
    };
    let ready = d.result.as_ref().is_ok_and(|p| !p.changes.is_empty());
    let body = column![
        row![mode(NameMode::TagsFromNames, "Tags from file names"), mode(NameMode::Rename, "Rename files")].spacing(4),
        ui::muted(about, theme::SMALL),
        text_input("Pattern", &d.pattern)
            .on_input(|s| tm(Msg::NamesPattern(s)))
            .on_submit(tm(Msg::ConfirmNames))
            .size(theme::BODY)
            .padding(Padding::from([4.0, 8.0]))
            .style(theme::input_muted),
        chips.wrap(),
        container(summary)
            .padding(Padding::from([8.0, 10.0]))
            .width(Length::Fill)
            .height(Length::Fixed(170.0))
            .clip(true)
            .style(theme::muted_box(0.35, theme::R_MD)),
    ]
    .spacing(12);
    let footer = row![
        iced::widget::space().width(Length::Fill),
        btn("Cancel".into(), theme::btn_outline, Some(tm(Msg::Dismiss))),
        btn("Preview changes".into(), theme::btn_primary, ready.then(|| tm(Msg::ConfirmNames))),
    ]
    .spacing(8);
    ui::modal("File names", body, Some(footer.into()), 560.0, tm(Msg::Dismiss))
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
