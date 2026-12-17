//! The edit panel: one row per tag field for the selected songs. A field the
//! songs agree on shows its value; one they differ on shows "(keep)". Only
//! fields you change ("dirty") are written. Multi-name fields can Replace the
//! names, Add some, or Remove some (names separated by ";").

use halo_backend::commands::tag_editor::{BulkEdit, Field, Kind, ListOp, Op, TrackTags, Value};
use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length, Padding};

use super::{tm, Msg as TMsg};
use crate::app::Message;
use crate::icons::Icon;
use crate::theme::{self, t};
use crate::ui::{icon_box, tip};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListMode {
    #[default]
    Replace,
    Add,
    Remove,
}

impl ListMode {
    fn label(self) -> &'static str {
        match self {
            ListMode::Replace => "Set",
            ListMode::Add => "Add",
            ListMode::Remove => "Remove",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Row {
    /// What the input shows.
    pub text: String,
    /// The value the selected songs share ("" when mixed or empty).
    pub orig: String,
    /// The selected songs have different values.
    pub mixed: bool,
    /// Changed by the user: will be written.
    pub dirty: bool,
    pub mode: ListMode,
}

/// Which fields the form shows, by how many of the selected files are audiobooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Books {
    /// Songs only: the music fields.
    #[default]
    None,
    /// Songs and audiobooks: the music fields plus an Audiobook section.
    Some,
    /// Audiobooks only: book labels and fields, music-only fields hidden.
    All,
}

#[derive(Debug, Clone)]
pub struct Form {
    pub rows: Vec<(Field, Row)>,
    /// How many songs the form describes.
    pub count: usize,
    pub books: Books,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            rows: Field::ALL.iter().map(|f| (*f, Row::default())).collect(),
            count: 0,
            books: Books::None,
        }
    }
}

/// A field's label; an all-audiobook form names the main ones after the book.
pub fn label(f: Field, books: Books) -> &'static str {
    match (books, f) {
        (Books::All, Field::Album) => "Book title",
        (Books::All, Field::Title) => "Chapter title",
        (Books::All, Field::Artists) => "Author",
        _ => f.label(),
    }
}

/// Fields only music has, hidden from an all-audiobook form (unless edited).
const MUSIC_ONLY: [Field; 9] = [
    Field::AlbumArtists,
    Field::Composers,
    Field::Lyricist,
    Field::Conductor,
    Field::Bpm,
    Field::OriginalDate,
    Field::Mood,
    Field::Isrc,
    Field::SortAlbumArtist,
];

/// Fields only audiobooks have, hidden from a songs-only form (unless edited).
const BOOK_ONLY: [Field; 4] = [Field::Narrator, Field::Series, Field::SeriesPart, Field::Description];

#[derive(Debug, Clone)]
pub enum Msg {
    Input(Field, String),
    Mode(Field, ListMode),
    /// Clear the field on every selected song.
    Clear(Field),
    /// Back to "keep" / the shared value.
    Reset(Field),
    ResetAll,
}

fn fm(m: Msg) -> Message {
    tm(TMsg::Form(m))
}

impl Form {
    fn row_mut(&mut self, f: Field) -> &mut Row {
        &mut self.rows.iter_mut().find(|(g, _)| *g == f).expect("every field has a row").1
    }

    pub fn row(&self, f: Field) -> &Row {
        &self.rows.iter().find(|(g, _)| *g == f).expect("every field has a row").1
    }

    pub fn dirty_count(&self) -> usize {
        self.rows.iter().filter(|(_, r)| r.dirty).count()
    }

    /// Recompute the shared / mixed values for a new selection. Edits the user
    /// already made are kept (they apply to whatever is selected).
    pub fn sync(&mut self, sel: &[TrackTags], delims: &str) {
        self.count = sel.len();
        let books = sel.iter().filter(|t| t.audiobook).count();
        self.books = match books {
            0 => Books::None,
            n if n == sel.len() => Books::All,
            _ => Books::Some,
        };
        for (f, r) in &mut self.rows {
            let mut values = sel.iter().map(|t| t.get(*f).display(delims));
            let first = values.next().unwrap_or_default();
            r.mixed = values.any(|v| v != first);
            r.orig = if r.mixed { String::new() } else { first };
            if !r.dirty {
                r.text = if r.mode == ListMode::Replace { r.orig.clone() } else { String::new() };
            }
        }
    }

    pub fn clear_edits(&mut self) {
        for (_, r) in &mut self.rows {
            r.dirty = false;
            r.mode = ListMode::Replace;
            r.text = r.orig.clone();
        }
    }

    pub fn update(&mut self, m: Msg, sel: &[TrackTags], delims: &str) {
        match m {
            Msg::Input(f, v) => {
                let v = if f.kind() == Kind::Number { v.chars().filter(char::is_ascii_digit).collect() } else { v };
                let r = self.row_mut(f);
                r.dirty = match r.mode {
                    ListMode::Replace if r.mixed => !v.is_empty(),
                    ListMode::Replace => v != r.orig,
                    _ => !v.trim().is_empty(),
                };
                r.text = v;
            }
            Msg::Mode(f, mode) => {
                let r = self.row_mut(f);
                r.mode = mode;
                r.dirty = false;
                r.text = if mode == ListMode::Replace { r.orig.clone() } else { String::new() };
            }
            Msg::Clear(f) => {
                let r = self.row_mut(f);
                r.mode = ListMode::Replace;
                r.text.clear();
                r.dirty = r.mixed || !r.orig.is_empty();
            }
            Msg::Reset(f) => {
                let r = self.row_mut(f);
                r.dirty = false;
                r.mode = ListMode::Replace;
                r.text = r.orig.clone();
            }
            Msg::ResetAll => {
                self.clear_edits();
                self.sync(sel, delims);
            }
        }
    }

    /// The edits as backend operations, or what's wrong with them.
    pub fn bulk_edit(&self) -> Result<BulkEdit, String> {
        let mut ops = Vec::new();
        for (f, r) in self.rows.iter().filter(|(_, r)| r.dirty) {
            let text = r.text.trim();
            let op = match f.kind() {
                Kind::Text => Op::Set(Value::Text(Some(text.to_string()))),
                Kind::Number => Op::Set(Value::Number(if text.is_empty() {
                    None
                } else {
                    Some(text.parse().map_err(|_| format!("{} must be a whole number.", label(*f, self.books)))?)
                })),
                Kind::List => {
                    let names: Vec<String> =
                        text.split(';').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
                    Op::List(match r.mode {
                        ListMode::Replace => ListOp::Replace(names),
                        ListMode::Add => ListOp::Add(names),
                        ListMode::Remove => ListOp::Remove(names),
                    })
                }
            };
            ops.push((*f, op));
        }
        Ok(BulkEdit { ops })
    }
}

// ── View ──────────────────────────────────────────────────────────────────────

fn field_row(form: &Form, f: Field) -> Element<'_, Message> {
    let k = t();
    let r = form.row(f);
    let label_color = if r.dirty { k.primary } else { k.muted_fg };
    let mut head = row![text(label(f, form.books)).size(theme::SMALL).font(theme::MEDIUM).color(label_color).width(Length::Fill)]
        .spacing(2)
        .align_y(Alignment::Center);

    if f.kind() == Kind::List {
        for mode in [ListMode::Replace, ListMode::Add, ListMode::Remove] {
            head = head.push(
                button(text(mode.label()).size(theme::SMALL))
                    .padding(Padding::from([1.0, 6.0]))
                    .style(theme::btn_segment(r.mode == mode))
                    .on_press(fm(Msg::Mode(f, mode))),
            );
        }
    }
    let small_icon = |i: Icon, label: &'static str, m: Msg| -> Element<'_, Message> {
        tip(
            button(icon_box(i, 12.0, 20.0, 20.0)).padding(0).style(theme::btn_ghost).on_press(fm(m)),
            label,
            iced::widget::tooltip::Position::Left,
        )
    };
    if r.dirty {
        head = head.push(small_icon(Icon::History, "Undo this change", Msg::Reset(f)));
    } else if r.mode == ListMode::Replace && (r.mixed || !r.orig.is_empty()) {
        head = head.push(small_icon(Icon::Eraser, "Clear on all selected songs", Msg::Clear(f)));
    }

    let placeholder = match (r.mode, r.dirty, r.mixed) {
        (ListMode::Add, ..) => "Names to add, separated by ;",
        (ListMode::Remove, ..) => "Names to remove, separated by ;",
        (_, true, _) if r.text.is_empty() => "(will be cleared)",
        (_, false, true) if f.kind() == Kind::Number => "(keep)",
        (_, false, true) => "(keep — different values)",
        _ => "",
    };
    let input = text_input(placeholder, &r.text)
        .on_input(move |v| fm(Msg::Input(f, v)))
        .on_submit(tm(TMsg::Preview))
        .size(theme::BODY)
        .padding(Padding::from([4.0, 8.0]))
        .style(theme::input_muted);
    column![head, input].spacing(4).width(Length::Fill).into()
}

fn pair<'a>(a: Element<'a, Message>, b: Element<'a, Message>) -> Element<'a, Message> {
    row![a, b].spacing(10).into()
}

fn section<'a>(title: &'a str) -> Element<'a, Message> {
    container(text(title).size(theme::BODY).font(theme::MEDIUM))
        .padding(Padding::ZERO.top(8.0))
        .into()
}

/// The scrollable list of fields, under `top` (the Cover section).
pub fn view<'a>(form: &'a Form, top: Element<'a, Message>) -> Element<'a, Message> {
    let fr = |f| field_row(form, f);
    let fields = match form.books {
        Books::All => {
            let mut c = column![
                top,
                fr(Field::Album),
                fr(Field::Title),
                fr(Field::Artists),
                fr(Field::Narrator),
                pair(fr(Field::Series), fr(Field::SeriesPart)),
                fr(Field::Genres),
                pair(fr(Field::Year), fr(Field::Language)),
                pair(fr(Field::Track), fr(Field::TrackTotal)),
                pair(fr(Field::Disc), fr(Field::DiscTotal)),
                fr(Field::Description),
                fr(Field::Comment),
                fr(Field::Publisher),
                fr(Field::Copyright),
                section("Sorting"),
                fr(Field::SortTitle),
                fr(Field::SortArtist),
                fr(Field::SortAlbum),
            ];
            // A music-only field edited before the selection changed still gets written: show it.
            let edited: Vec<Field> = MUSIC_ONLY.into_iter().filter(|f| form.row(*f).dirty).collect();
            if !edited.is_empty() {
                c = c.push(section("Other changes"));
                for f in edited {
                    c = c.push(fr(f));
                }
            }
            c
        }
        books => {
            let mut c = column![
                top,
                fr(Field::Title),
                fr(Field::Artists),
                fr(Field::Album),
                fr(Field::AlbumArtists),
                fr(Field::Composers),
                fr(Field::Genres),
                pair(fr(Field::Year), fr(Field::Language)),
                pair(fr(Field::Track), fr(Field::TrackTotal)),
                pair(fr(Field::Disc), fr(Field::DiscTotal)),
                fr(Field::Comment),
                fr(Field::Publisher),
                fr(Field::Copyright),
                section("Credits"),
                fr(Field::Lyricist),
                fr(Field::Conductor),
                section("Music"),
                pair(fr(Field::Bpm), fr(Field::OriginalDate)),
                pair(fr(Field::Mood), fr(Field::Isrc)),
            ];
            if books == Books::Some || BOOK_ONLY.iter().any(|f| form.row(*f).dirty) {
                c = c.push(section("Audiobook")).push(fr(Field::Narrator)).push(pair(fr(Field::Series), fr(Field::SeriesPart))).push(fr(Field::Description));
            }
            c.push(section("Sorting"))
                .push(fr(Field::SortTitle))
                .push(fr(Field::SortArtist))
                .push(fr(Field::SortAlbumArtist))
                .push(fr(Field::SortAlbum))
        }
    }
    .spacing(12)
    .padding(Padding::from([4.0, 16.0]).right(20.0));
    container(
        scrollable(fields)
            .direction(theme::vscroll())
            .style(theme::scroll)
            .height(Length::Fill),
    )
    .height(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = ",;|:&";

    fn songs() -> Vec<TrackTags> {
        let mk = |id: i64, album: &str, comps: &[&str]| TrackTags {
            id,
            album: Some(album.into()),
            composers: comps.iter().map(|s| s.to_string()).collect(),
            year: Some(1990),
            ..Default::default()
        };
        vec![mk(1, "X", &["Deva"]), mk(2, "Y", &["Deva"])]
    }

    #[test]
    fn audiobooks_get_the_book_form() {
        let book = |id| TrackTags { id, audiobook: true, narrator: vec!["Reader".into()], ..Default::default() };
        let mut f = Form::default();
        f.sync(&songs(), D);
        assert_eq!(f.books, Books::None);
        f.sync(&[book(1), book(2)], D);
        assert_eq!(f.books, Books::All);
        assert_eq!(label(Field::Album, f.books), "Book title");
        assert_eq!(label(Field::Artists, f.books), "Author");
        assert_eq!(f.row(Field::Narrator).text, "Reader");
        let mut mixed = songs();
        mixed.push(book(3));
        f.sync(&mixed, D);
        assert_eq!(f.books, Books::Some);
        assert_eq!(label(Field::Album, f.books), "Album");
        assert!(f.row(Field::Narrator).mixed);
        f.update(Msg::Input(Field::Series, "Saga".into()), &mixed, D);
        assert_eq!(f.bulk_edit().unwrap().ops, vec![(Field::Series, Op::Set(Value::Text(Some("Saga".into()))))]);
    }

    #[test]
    fn shared_values_show_and_mixed_ones_keep() {
        let mut f = Form::default();
        f.sync(&songs(), D);
        assert_eq!(f.row(Field::Composers).text, "Deva");
        assert!(!f.row(Field::Composers).mixed);
        assert!(f.row(Field::Album).mixed);
        assert_eq!(f.row(Field::Album).text, "");
        assert!(f.bulk_edit().unwrap().ops.is_empty());
    }

    #[test]
    fn only_changed_fields_become_ops() {
        let mut f = Form::default();
        let s = songs();
        f.sync(&s, D);
        f.update(Msg::Input(Field::Year, "19x95".into()), &s, D); // digits only
        f.update(Msg::Mode(Field::Composers, ListMode::Add), &s, D);
        f.update(Msg::Input(Field::Composers, " Ilaiyaraaja ;  ".into()), &s, D);
        // Typing the shared value back is no change.
        f.update(Msg::Input(Field::Title, String::new()), &s, D);
        let ops = f.bulk_edit().unwrap().ops;
        assert_eq!(
            ops,
            vec![
                (Field::Composers, Op::List(ListOp::Add(vec!["Ilaiyaraaja".into()]))),
                (Field::Year, Op::Set(Value::Number(Some(1995)))),
            ]
        );
    }

    #[test]
    fn clear_and_reset() {
        let mut f = Form::default();
        let s = songs();
        f.sync(&s, D);
        f.update(Msg::Clear(Field::Album), &s, D); // mixed → clear on all
        assert_eq!(f.bulk_edit().unwrap().ops, vec![(Field::Album, Op::Set(Value::Text(Some(String::new()))))]);
        f.update(Msg::Reset(Field::Album), &s, D);
        assert!(f.bulk_edit().unwrap().ops.is_empty());
        // Edits survive a new selection.
        f.update(Msg::Input(Field::Comment, "hi".into()), &s, D);
        f.sync(&s[..1], D);
        assert_eq!(f.row(Field::Comment).text, "hi");
        assert_eq!(f.row(Field::Album).text, "X");
    }
}
