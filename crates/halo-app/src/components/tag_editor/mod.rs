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

use halo_backend::commands::tag_editor::{self as te, Field, Kind, TrackChange, TrackTags, WriteResult};
pub use halo_backend::commands::tag_form::{label, Form, Row, Target};
use iced::{Subscription, Task};

use crate::app::{bg, Halo, Message};
use crate::components::tagsmith;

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
    /// Open: what it edits.
    pub form: Option<Form>,
    pub loading: bool,
    /// Bumped per open: a late load for an earlier target is dropped.
    seq: u64,
    pub stage: Stage,
    pub cover: cover::Cover,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// "Edit tags" on a book's page.
    OpenBook(String),
    Loaded(u64, Result<Form, String>),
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
    app.tag_editor.form.is_some()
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
    app.tag_editor = State { form: Some(Form::new(target)), loading: true, seq, ..State::default() };
    load(app)
}

/// (Re)read the target's files.
fn load(app: &mut Halo) -> Task<Message> {
    let st = &mut app.tag_editor;
    let Some(form) = st.form.clone() else { return Task::none() };
    st.loading = true;
    let seq = st.seq;
    bg(&app.backend, move |b| form.read(&b), move |r| tm(Msg::Loaded(seq, r)))
}

/// Anything to save (fields, songs or a new cover).
pub fn dirty(st: &State) -> bool {
    st.form.as_ref().is_some_and(Form::dirty) || cover::pending(st).is_some()
}

/// Covers change for the whole target: its key.
pub fn cover_scope(st: &State) -> Option<String> {
    match &st.form.as_ref()?.target {
        Target::Song(id) => Some(format!("song:{id}")),
        Target::Album(name) => Some(format!("album:{}", name.to_lowercase())),
        Target::Book(key) => Some(format!("book:{key}")),
    }
}

/// The songs the dialog edits (what the cover tools work on).
pub fn selection(st: &State) -> Vec<&TrackTags> {
    st.form.iter().flat_map(|f| &f.tracks).collect()
}

fn write(app: &mut Halo, changes: Vec<TrackChange>) -> Task<Message> {
    if changes.is_empty() {
        // The values were already there: nothing to write.
        app.tag_editor = State::default();
        return Task::none();
    }
    app.tag_editor.stage = Stage::Saving;
    bg(&app.backend, move |b| te::save(&b, &changes), |r| tm(Msg::Saved(r)))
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
            if seq != st.seq || st.form.is_none() {
                return Task::none();
            }
            st.loading = false;
            match r {
                Ok(form) => {
                    st.error = form.problem();
                    st.form = Some(form);
                }
                Err(e) => st.error = Some(e),
            }
            Task::none()
        }
        Msg::Input(f, s) => {
            if let Some((_, r)) = st.form.as_mut().and_then(|x| x.rows.iter_mut().find(|(g, _)| *g == f)) {
                r.text = s;
            }
            st.error = None;
            Task::none()
        }
        Msg::SongTitle(i, s) => {
            if let Some(r) = st.form.as_mut().and_then(|x| x.songs.get_mut(i)) {
                r.title = s;
            }
            Task::none()
        }
        Msg::SongTrack(i, s) => {
            if let Some(r) = st.form.as_mut().and_then(|x| x.songs.get_mut(i)) {
                r.track = s;
            }
            st.error = None;
            Task::none()
        }
        Msg::Save => {
            if !matches!(st.stage, Stage::Editing) || st.loading || !dirty(st) {
                return Task::none();
            }
            let Some(form) = &st.form else { return Task::none() };
            let changes = match form.plan() {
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
                    let tracks = form.tracks.clone();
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
            if let Some(f) = st.form.as_mut() {
                f.last_batch = None;
            }
            st.cover.new_path = None;
            st.cover.scope = None;
            load(app)
        }
        Msg::Undo => {
            let Some(b) = st.form.as_ref().and_then(|f| f.last_batch.clone()) else { return Task::none() };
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
            let ids = st.form.as_ref().map(|f| f.ids.clone()).unwrap_or_default();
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
