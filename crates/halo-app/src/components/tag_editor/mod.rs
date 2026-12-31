//! "Edit tags…": a small dialog for one song or one whole album.
//!
//! - `mod.rs`  — state, messages, opening / closing, loading, save → undo
//! - `view.rs` — the dialog: the fields, the album's songs, the result
//! - `cover.rs` / `crop.rs` — swapping the cover (file, embedded, web
//!   address, online search; every source ends in the crop view and
//!   `metadata_editor::process_art`: at most 750 px and 500 KB)
//!
//! A song shows title, artist, album, album artist, year, track #, genre and
//! composer. An album shows the fields its songs share (a field they differ
//! on stays empty and is left alone unless you type in it), then each song's
//! track # and title. When every file is an audiobook the dialog shows the
//! book fields instead (book title, author, narrator, series, description).
//!
//! Save writes only the changed fields into the files, mirrors them into the
//! library (backend `tag_editor::apply_changes` + `finish_batch`, which sends
//! `LibraryChanged`), and can be undone (`tag_editor::undo_batch`). Reading
//! and writing tags is the `halo_tags` crate, shared with Halo Tagsmith.

pub mod cover;
pub mod crop;
pub mod view;

use halo_backend::commands::audiobooks;
use halo_backend::commands::tag_editor::{self as te, BatchInfo, Field, Kind, TrackChange, TrackTags, WriteResult};
use iced::{Subscription, Task};

use crate::app::{bg, Halo, Message};
use crate::components::tagsmith;

/// What the dialog edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Song(i64),
    /// The album, by its name as the library shows it.
    Album(String),
    /// An audiobook (its folder key): its episodes, in the book's order.
    Book(String),
}

impl Target {
    /// Several files: shared fields plus a list of the songs / chapters.
    pub fn many(&self) -> bool {
        !matches!(self, Target::Song(_))
    }
}

/// One field's input.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    /// What the input shows.
    pub text: String,
    /// The value the songs share ("" when they differ).
    pub orig: String,
    /// The songs have different values: empty keeps each song's own.
    pub mixed: bool,
}

impl Row {
    /// Will be written.
    pub fn dirty(&self) -> bool {
        if self.mixed {
            !self.text.trim().is_empty()
        } else {
            self.text.trim() != self.orig.trim()
        }
    }
}

/// One song of an album: its own title and track number.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SongRow {
    pub title: String,
    pub track: String,
    orig_title: String,
    orig_track: String,
}

impl SongRow {
    fn dirty(&self) -> bool {
        self.title.trim() != self.orig_title.trim() || self.track.trim() != self.orig_track.trim()
    }
}

#[derive(Debug, Clone, Default)]
pub enum Stage {
    #[default]
    Editing,
    /// A cover tool's dialog (web address, online search, crop).
    Cover(cover::Mode),
    Saving,
    Undoing,
    Done {
        undo: bool,
        ok: usize,
        failed: Vec<WriteResult>,
    },
}

#[derive(Default)]
pub struct State {
    pub target: Option<Target>,
    /// The dialog's title ("Edit song" / "Edit album" / …).
    pub title: String,
    pub loading: bool,
    /// Bumped per open: a late load for an earlier target is dropped.
    seq: u64,
    pub tracks: Vec<TrackTags>,
    /// The songs first loaded: reloads use these, so renaming the album
    /// doesn't lose them.
    ids: Vec<i64>,
    pub delims: String,
    /// Every file is an audiobook: book labels and fields.
    pub books: bool,
    /// The fields shown, in order, with their inputs.
    pub rows: Vec<(Field, Row)>,
    /// Album: each song's title and track number (same order as `tracks`).
    pub songs: Vec<SongRow>,
    pub stage: Stage,
    pub cover: cover::Cover,
    pub error: Option<String>,
    /// The newest save that can be undone.
    pub last_batch: Option<BatchInfo>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// "Edit tags" on a book's page.
    OpenBook(String),
    Loaded(u64, Result<(Vec<TrackTags>, String, Option<BatchInfo>), String>),
    Input(Field, String),
    SongTitle(usize, String),
    SongTrack(usize, String),
    Save,
    CoverPlanned(Vec<TrackChange>, Result<Vec<TrackChange>, String>),
    Saved(Vec<WriteResult>),
    Undo,
    Undone(Result<Vec<WriteResult>, String>),
    Cover(cover::Msg),
    Crop(crop::Msg),
    /// Back to the fields (from a cover dialog or a result).
    Dismiss,
    Close,
    /// "Try Halo Tagsmith": the folder of these songs there.
    Tagsmith,
}

fn tm(m: Msg) -> Message {
    Message::TagEditor(m)
}

pub fn is_open(app: &Halo) -> bool {
    app.tag_editor.target.is_some()
}

/// "Edit tags…" on a song.
pub fn open_song(app: &mut Halo, track_id: i64) -> Task<Message> {
    open(app, Target::Song(track_id))
}

/// "Edit tags…" on an album.
pub fn open_album(app: &mut Halo, album: String) -> Task<Message> {
    open(app, Target::Album(album.trim().to_string()))
}

/// "Edit tags" on a book's page.
pub fn open_book(app: &mut Halo, key: String) -> Task<Message> {
    open(app, Target::Book(key))
}

fn open(app: &mut Halo, target: Target) -> Task<Message> {
    let seq = app.tag_editor.seq + 1;
    app.tag_editor = State { target: Some(target), loading: true, seq, ..State::default() };
    app.tag_editor.title = title(&app.tag_editor);
    load(app)
}

/// (Re)read the target's files.
fn load(app: &mut Halo) -> Task<Message> {
    let st = &mut app.tag_editor;
    let Some(target) = st.target.clone() else { return Task::none() };
    let known = st.ids.clone();
    st.loading = true;
    let seq = st.seq;
    bg(
        &app.backend,
        move |b| {
            let ids = match &target {
                _ if !known.is_empty() => known,
                Target::Song(id) => vec![*id],
                Target::Album(name) => te::album_track_ids(&*b.db().lock().map_err(|e| e.to_string())?, name)?,
                Target::Book(key) => audiobooks::get_book_tracks(key.clone(), b.db())?.into_iter().map(|t| t.id).collect(),
            };
            let (delims, last) = {
                let conn = b.db().lock().map_err(|e| e.to_string())?;
                (te::delimiters(&conn), te::last_batch_for(&conn, &ids)?)
            };
            if ids.is_empty() {
                return Err("These songs are no longer in the library.".to_string());
            }
            Ok((te::load_tracks(b.db(), &ids)?, delims, last))
        },
        move |r| tm(Msg::Loaded(seq, r)),
    )
}

fn title(st: &State) -> String {
    match (&st.target, st.books) {
        (Some(Target::Song(_)), false) => "Edit song".into(),
        (Some(Target::Song(_)), true) => "Edit chapter".into(),
        (Some(Target::Album(_)), false) => "Edit album".into(),
        (Some(Target::Album(_) | Target::Book(_)), true) => "Edit book".into(),
        (Some(Target::Book(_)), false) => "Edit folder".into(),
        (None, _) => String::new(),
    }
}

/// The fields the dialog shows, in order.
pub fn fields(album: bool, books: bool) -> Vec<Field> {
    match (album, books) {
        (false, false) => vec![
            Field::Title,
            Field::Artists,
            Field::Album,
            Field::AlbumArtists,
            Field::Year,
            Field::Track,
            Field::Genres,
            Field::Composers,
        ],
        (true, false) => vec![Field::Album, Field::AlbumArtists, Field::Artists, Field::Year, Field::Genres, Field::Composers],
        (false, true) => vec![
            Field::Title,
            Field::Album,
            Field::Artists,
            Field::Narrator,
            Field::Series,
            Field::SeriesPart,
            Field::Year,
            Field::Track,
            Field::Genres,
            Field::Description,
        ],
        (true, true) => vec![
            Field::Album,
            Field::Artists,
            Field::Narrator,
            Field::Series,
            Field::SeriesPart,
            Field::Year,
            Field::Genres,
            Field::Description,
        ],
    }
}

/// A field's label; books name the main ones after the book.
pub fn label(f: Field, books: bool) -> &'static str {
    match (books, f) {
        (true, Field::Album) => "Book title",
        (true, Field::Title) => "Chapter title",
        (true, Field::Artists) => "Author",
        (true, Field::Track) => "Chapter #",
        _ => f.label(),
    }
}

/// Fill the inputs from freshly read files.
fn fill(st: &mut State, tracks: Vec<TrackTags>) {
    let album = st.target.as_ref().is_some_and(Target::many);
    st.books = !tracks.is_empty() && tracks.iter().all(|t| t.audiobook);
    let readable: Vec<&TrackTags> = tracks.iter().filter(|t| t.error.is_none()).collect();
    st.rows = fields(album, st.books)
        .into_iter()
        .map(|f| {
            let shown: Vec<String> = readable.iter().map(|t| te::display(&t.get(f), &st.delims)).collect();
            let mixed = shown.windows(2).any(|w| w[0] != w[1]);
            let orig = if mixed { String::new() } else { shown.first().cloned().unwrap_or_default() };
            (f, Row { text: orig.clone(), orig, mixed })
        })
        .collect();
    st.songs = if album {
        tracks
            .iter()
            .map(|t| {
                let title = t.tags.title.clone().unwrap_or_default();
                let track = t.tags.track.map(|n| n.to_string()).unwrap_or_default();
                SongRow { title: title.clone(), track: track.clone(), orig_title: title, orig_track: track }
            })
            .collect()
    } else {
        Vec::new()
    };
    st.error = tracks.iter().find_map(|t| t.error.as_ref().map(|e| format!("{} can't be read: {e}", t.file_name())));
    st.tracks = tracks;
    st.title = title(st);
}

/// Anything to save (fields, songs or a new cover).
pub fn dirty(st: &State) -> bool {
    st.rows.iter().any(|(_, r)| r.dirty()) || st.songs.iter().any(SongRow::dirty) || cover::pending(st).is_some()
}

/// The changes the inputs make, per file.
fn plan(st: &State) -> Result<Vec<TrackChange>, String> {
    let shared: Vec<(Field, te::Value)> = st
        .rows
        .iter()
        .filter(|(_, r)| r.dirty())
        .map(|(f, r)| te::parse(*f, &r.text, &st.delims).map(|v| (*f, v)))
        .collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (i, t) in st.tracks.iter().enumerate() {
        let mut fields = shared.clone();
        if let Some(s) = st.songs.get(i).filter(|s| s.dirty()) {
            fields.push((Field::Title, te::parse(Field::Title, &s.title, &st.delims)?));
            let track = te::parse(Field::Track, &s.track, &st.delims)
                .map_err(|_| format!("The track number of “{}” must be a whole number.", t.file_name()))?;
            fields.push((Field::Track, track));
        }
        out.extend(te::track_change(t, &fields, &st.delims));
    }
    Ok(out)
}

/// Covers change for the whole target: its key.
pub fn cover_scope(st: &State) -> Option<String> {
    match st.target.as_ref()? {
        Target::Song(id) => Some(format!("song:{id}")),
        Target::Album(name) => Some(format!("album:{}", name.to_lowercase())),
        Target::Book(key) => Some(format!("book:{key}")),
    }
}

/// How the cover's target reads: “Title” / the album “X”.
pub fn cover_label(st: &State) -> Option<String> {
    Some(match st.target.as_ref()? {
        Target::Song(_) => {
            let t = st.tracks.first()?;
            format!("“{}”", t.tags.title.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| t.file_name().to_string()))
        }
        Target::Album(name) if st.books => format!("the book “{name}”"),
        Target::Album(name) => format!("the album “{name}”"),
        Target::Book(key) => format!("the book “{}”", audiobooks::book_title(key)),
    })
}

/// The songs the dialog edits (what the cover tools work on).
pub fn selection(st: &State) -> Vec<&TrackTags> {
    st.tracks.iter().collect()
}

fn batch_id() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn write(app: &mut Halo, changes: Vec<TrackChange>) -> Task<Message> {
    if changes.is_empty() {
        // The values were already there: nothing to write.
        app.tag_editor = State::default();
        return Task::none();
    }
    app.tag_editor.stage = Stage::Saving;
    let id = batch_id();
    bg(
        &app.backend,
        move |b| {
            let results = te::apply_changes(b.db(), id, &changes);
            if let Err(e) = te::finish_batch(&b) {
                eprintln!("tag editor: {e}");
            }
            results
        },
        |r| tm(Msg::Saved(r)),
    )
}

fn outcome(results: Vec<WriteResult>, undo: bool) -> Stage {
    let failed: Vec<WriteResult> = results.iter().filter(|r| r.error.is_some()).cloned().collect();
    Stage::Done { undo, ok: results.len() - failed.len(), failed }
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    if let Msg::OpenBook(key) = m {
        return open_book(app, key);
    }
    let st = &mut app.tag_editor;
    match m {
        Msg::OpenBook(_) => Task::none(),
        Msg::Loaded(seq, r) => {
            if seq != st.seq || st.target.is_none() {
                return Task::none();
            }
            st.loading = false;
            match r {
                Ok((tracks, delims, last)) => {
                    st.delims = delims;
                    st.last_batch = last;
                    st.ids = tracks.iter().map(|t| t.id).collect();
                    // After an album rename, name the album by its new name.
                    if let (Some(Target::Album(name)), Some(first)) = (&mut st.target, tracks.first()) {
                        let new = first.tags.album.as_deref().map(str::trim).unwrap_or_default();
                        if !new.is_empty() && tracks.iter().all(|t| t.tags.album.as_deref().map(str::trim) == Some(new)) {
                            *name = new.to_string();
                        }
                    }
                    fill(st, tracks);
                }
                Err(e) => st.error = Some(e),
            }
            Task::none()
        }
        Msg::Input(f, s) => {
            if let Some((_, r)) = st.rows.iter_mut().find(|(g, _)| *g == f) {
                r.text = s;
            }
            st.error = None;
            Task::none()
        }
        Msg::SongTitle(i, s) => {
            if let Some(r) = st.songs.get_mut(i) {
                r.title = s;
            }
            Task::none()
        }
        Msg::SongTrack(i, s) => {
            if let Some(r) = st.songs.get_mut(i) {
                r.track = s;
            }
            st.error = None;
            Task::none()
        }
        Msg::Save => {
            if !matches!(st.stage, Stage::Editing) || st.loading || !dirty(st) {
                return Task::none();
            }
            let changes = match plan(st) {
                Ok(c) => c,
                Err(e) => {
                    st.error = Some(e);
                    return Task::none();
                }
            };
            st.error = None;
            match cover::pending(st).map(String::from) {
                // Reading each file's current cover (for undo) takes a moment.
                Some(new) => {
                    st.stage = Stage::Saving;
                    let tracks = st.tracks.clone();
                    bg(
                        &app.backend,
                        move |b| te::cover_changes(&b, &tracks, &new),
                        move |r| tm(Msg::CoverPlanned(changes, r)),
                    )
                }
                None => write(app, changes),
            }
        }
        Msg::CoverPlanned(changes, r) => match r {
            Ok(extra) => write(app, te::merge(changes, extra)),
            Err(e) => {
                st.stage = Stage::Editing;
                st.error = Some(e);
                Task::none()
            }
        },
        Msg::Saved(results) => {
            st.stage = outcome(results, false);
            // Until the reload says which save is newest.
            st.last_batch = None;
            st.cover.new_path = None;
            st.cover.scope = None;
            load(app)
        }
        Msg::Undo => {
            let Some(b) = st.last_batch.clone() else { return Task::none() };
            st.stage = Stage::Undoing;
            bg(&app.backend, move |b2| te::undo_batch(&b2, b.batch_id), |r| tm(Msg::Undone(r)))
        }
        Msg::Undone(r) => {
            st.stage = match r {
                Ok(results) => outcome(results, true),
                Err(e) => {
                    st.error = Some(e);
                    Stage::Editing
                }
            };
            load(app)
        }
        Msg::Cover(m) => cover::update(app, m),
        Msg::Crop(m) => crop::update(app, m),
        Msg::Dismiss => {
            st.stage = Stage::Editing;
            Task::none()
        }
        Msg::Tagsmith => {
            let ids = st.ids.clone();
            // Both would write the same files: this one closes, unless
            // something would be lost.
            if app.tagsmith.installed && !dirty(st) {
                *st = State { seq: st.seq, ..State::default() };
            }
            Task::done(tagsmith::msg(tagsmith::Msg::Open(ids)))
        }
        Msg::Close => {
            if !matches!(st.stage, Stage::Saving | Stage::Undoing) {
                *st = State { seq: st.seq, ..State::default() };
            }
            Task::none()
        }
    }
}

/// Ctrl+Enter: save.
pub fn on_ctrl_enter(app: &mut Halo) -> Task<Message> {
    if is_open(app) && matches!(app.tag_editor.stage, Stage::Editing) {
        update(app, Msg::Save)
    } else {
        Task::none()
    }
}

/// The editor is open (it is a dialog).
pub fn has_dialog(app: &Halo) -> bool {
    is_open(app)
}

/// Escape: a cover dialog or a result goes back to the fields; the fields
/// close the editor. Not while files are being written.
pub fn on_escape(app: &mut Halo) -> bool {
    if !is_open(app) {
        return false;
    }
    let st = &mut app.tag_editor;
    match &st.stage {
        Stage::Saving | Stage::Undoing => {}
        Stage::Cover(cover::Mode::Crop) if st.cover.crop.as_ref().is_some_and(|c| c.processing) => {}
        Stage::Cover(_) => st.stage = Stage::Editing,
        Stage::Editing | Stage::Done { .. } => {
            let _ = update(app, Msg::Close);
        }
    }
    true
}

pub fn subscription(app: &Halo) -> Option<Subscription<Message>> {
    // Spinners animate from the clock: redraw while one shows.
    (is_open(app) && (cover::busy(&app.tag_editor) || matches!(app.tag_editor.stage, Stage::Saving | Stage::Undoing)))
        .then(|| iced::time::every(std::time::Duration::from_millis(16)).map(|_| Message::Noop))
}

/// Field kinds the inputs accept (numbers get a narrow box).
pub fn narrow(f: Field) -> bool {
    f.kind() == Kind::Number || f == Field::SeriesPart
}

#[cfg(test)]
mod tests {
    use super::*;
    use halo_backend::commands::tag_editor::Tags;

    fn track(id: i64, album: &str, artist: &str, title: &str, n: u32) -> TrackTags {
        TrackTags {
            id,
            file_path: format!("/m/{id}.mp3"),
            tags: Tags {
                album: Some(album.into()),
                artists: vec![artist.into()],
                title: Some(title.into()),
                track: Some(n),
                year: Some(1992),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn album_state() -> State {
        let mut st = State { target: Some(Target::Album("Roja".into())), delims: ",;|:&".into(), ..State::default() };
        fill(&mut st, vec![track(1, "Roja", "S. P. B.", "Kadhal Rojave", 1), track(2, "Roja", "Chitra", "Chinna Chinna Aasai", 2)]);
        st
    }

    #[test]
    fn an_album_shows_shared_values_and_leaves_mixed_ones() {
        let st = album_state();
        assert_eq!(st.title, "Edit album");
        let row = |f| &st.rows.iter().find(|(g, _)| *g == f).unwrap().1;
        assert_eq!((row(Field::Album).text.as_str(), row(Field::Album).mixed), ("Roja", false));
        assert_eq!((row(Field::Year).text.as_str(), row(Field::Year).mixed), ("1992", false));
        assert!(row(Field::Artists).mixed && row(Field::Artists).text.is_empty());
        assert!(!dirty(&st));
        assert_eq!(st.songs[1].title, "Chinna Chinna Aasai");
    }

    #[test]
    fn only_changed_fields_are_planned() {
        let mut st = album_state();
        // An untouched mixed field keeps each song's own artist.
        for (f, r) in st.rows.iter_mut() {
            if *f == Field::Year {
                r.text = "1993".into();
            }
        }
        st.songs[0].title = "Kadhal Rojave (Male)".into();
        let p = plan(&st).unwrap();
        assert_eq!(p.len(), 2);
        let fields = |i: usize| p[i].changes.iter().map(|c| c.field).collect::<Vec<_>>();
        assert_eq!(fields(0), vec![Field::Year.into(), Field::Title.into()]);
        assert_eq!(fields(1), vec![Field::Year.into()]);
        // A bad number is refused, not written.
        st.songs[1].track = "two".into();
        assert!(plan(&st).is_err());
    }

    #[test]
    fn books_get_book_fields_and_labels() {
        let mut st = State { target: Some(Target::Song(1)), ..State::default() };
        let mut t = track(1, "The Great Hunt", "Robert Jordan", "Chapter 1", 1);
        t.audiobook = true;
        fill(&mut st, vec![t]);
        assert!(st.books);
        assert_eq!(st.title, "Edit chapter");
        assert!(st.rows.iter().any(|(f, _)| *f == Field::Narrator));
        assert!(!st.rows.iter().any(|(f, _)| *f == Field::Composers));
        assert_eq!(label(Field::Album, st.books), "Book title");
        assert_eq!(label(Field::Artists, st.books), "Author");
    }

    #[test]
    fn a_song_shows_the_asked_fields() {
        let f = fields(false, false);
        for want in [
            Field::Title,
            Field::Artists,
            Field::Album,
            Field::AlbumArtists,
            Field::Year,
            Field::Track,
            Field::Genres,
            Field::Composers,
        ] {
            assert!(f.contains(&want), "{want:?}");
        }
    }
}
