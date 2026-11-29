//! Tag editor page (sidebar → Tag editor): bulk-edit tags across many songs.
//!
//! - `mod.rs`  — state, messages, opening / closing the window, loading,
//!   selection, preview → chunked save → undo
//! - `form.rs` — the edit panel (one row per field, "(keep)" for mixed values,
//!   Replace / Add / Remove for multi-name fields)
//! - `view.rs` — the page: names | songs | edit panels, and its dialogs
//!   (drawn in the main window's dialog layer)
//!
//! Nothing is written until the preview is confirmed. Files are written in
//! chunks off the UI thread; each batch can be undone (backend
//! `tag_editor::undo_batch`). The window reloads on `LibraryChanged`.

pub mod cover;
pub mod crop;
pub mod form;
pub mod view;

use std::collections::BTreeSet;

use halo_backend::commands::tag_editor::{
    self as te, BatchInfo, BrowseField, BulkEdit, Field, FindReplace, Kind, NameCount, NamePlan, Op,
    OnlineArtist, TrackChange, TrackTags, WriteResult,
};
use iced::keyboard::{self, Modifiers};
use iced::{event, Subscription, Task};

use crate::app::{bg, Halo, Message};
use crate::route::Route;

pub use form::Form;

/// Files written per background call (progress updates between chunks).
const CHUNK: usize = 20;

/// Suggestions shown for the one picked name.
#[derive(Debug, Clone)]
pub struct Suggest {
    pub name: String,
    /// Library names that look like it.
    pub similar: Vec<NameCount>,
    pub online: Online,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Online {
    Idle,
    Loading,
    Found(Vec<OnlineArtist>),
    Failed(String),
}

/// The "Merge names" dialog.
#[derive(Debug, Clone)]
pub struct MergeDraft {
    /// Names that become one.
    pub from: Vec<String>,
    /// Spellings offered to keep (the names, plus MusicBrainz's).
    pub options: Vec<String>,
    pub target: String,
    pub loading: bool,
}

/// Where find & replace looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceIn {
    Every,
    One(Field),
}

impl ReplaceIn {
    /// "Every text field", then each text / name field.
    pub fn options() -> Vec<ReplaceIn> {
        std::iter::once(ReplaceIn::Every)
            .chain(Field::ALL.iter().filter(|f| f.kind() != Kind::Number).map(|f| ReplaceIn::One(*f)))
            .collect()
    }

    fn fields(self) -> Vec<Field> {
        match self {
            ReplaceIn::Every => Field::ALL.iter().copied().filter(|f| f.kind() != Kind::Number).collect(),
            ReplaceIn::One(f) => vec![f],
        }
    }
}

impl std::fmt::Display for ReplaceIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReplaceIn::Every => f.write_str("Every text field"),
            ReplaceIn::One(field) => f.write_str(field.label()),
        }
    }
}

/// The find & replace dialog; `result` is recomputed as you type.
#[derive(Debug, Clone)]
pub struct ReplaceDraft {
    pub within: ReplaceIn,
    pub fr: FindReplace,
    pub result: Vec<TrackChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameMode {
    /// Fill tags from the file names.
    TagsFromNames,
    /// Rename the files from their tags.
    Rename,
}

/// The "File names" dialog; `result` is recomputed as you type.
#[derive(Debug, Clone)]
pub struct NamesDraft {
    pub mode: NameMode,
    pub pattern: String,
    pub result: Result<NamePlan, String>,
}

/// Starting pattern for both modes.
const DEFAULT_PATTERN: &str = "%track% - %title%";

#[derive(Debug, Clone)]
pub enum Stage {
    Editing,
    Merge(MergeDraft),
    Replace(ReplaceDraft),
    Names(NamesDraft),
    /// A cover dialog (web address, online search, crop).
    Cover(cover::Mode),
    /// The exact changes, waiting for "Save".
    Preview(Vec<TrackChange>),
    Saving {
        batch_id: i64,
        changes: Vec<TrackChange>,
        done: usize,
        failed: Vec<WriteResult>,
    },
    Undoing,
    Done {
        undo: bool,
        ok: usize,
        failed: Vec<WriteResult>,
    },
}

pub struct State {
    pub field: BrowseField,
    pub names: Vec<NameCount>,
    pub names_loading: bool,
    pub name_filter: String,
    /// Picked names in the left panel (empty string = "no value").
    pub picked: BTreeSet<String>,
    pub tracks: Vec<TrackTags>,
    pub tracks_loading: bool,
    load_seq: u64,
    /// Selected rows (indices into `tracks`) and the Shift-click anchor.
    pub selected: BTreeSet<usize>,
    anchor: Option<usize>,
    mods: Modifiers,
    pub form: Form,
    pub delims: String,
    pub stage: Stage,
    pub last_batch: Option<BatchInfo>,
    pub error: Option<String>,
    pub suggest: Option<Suggest>,
    /// After a merge, pick the kept spelling once the names reload.
    after_pick: Option<String>,
    /// Select only this song once the songs load ("Edit Tags…" on a song).
    pending_select: Option<i64>,
    /// Scroll the names and songs lists to the top on the next load.
    pub scroll_top: bool,
    pub cover: cover::Cover,
}

impl Default for State {
    fn default() -> Self {
        Self {
            field: BrowseField::Composer,
            names: Vec::new(),
            names_loading: false,
            name_filter: String::new(),
            picked: BTreeSet::new(),
            tracks: Vec::new(),
            tracks_loading: false,
            load_seq: 0,
            selected: BTreeSet::new(),
            anchor: None,
            mods: Modifiers::empty(),
            form: Form::default(),
            delims: ",;|:&".into(),
            stage: Stage::Editing,
            last_batch: None,
            error: None,
            suggest: None,
            after_pick: None,
            pending_select: None,
            scroll_top: false,
            cover: cover::Cover::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Mods(Modifiers),

    Field(BrowseField),
    NameFilter(String),
    Names(BrowseField, Result<(Vec<NameCount>, String), String>),
    PickName(String),
    Tracks(u64, Result<Vec<TrackTags>, String>),
    LastBatch(Option<BatchInfo>),

    ClickRow(usize),
    SelectAll,
    SelectNone,

    Form(form::Msg),
    Preview,
    CancelPreview,
    Save,
    Chunk(Vec<WriteResult>),
    Finished,
    Undo,
    Undone(Result<Vec<WriteResult>, String>),
    Dismiss,

    LookUpOnline,
    Online(String, Result<Vec<OnlineArtist>, String>),
    /// Open the merge dialog: names to merge, extra spellings to offer.
    StartMerge(Vec<String>, Vec<String>),
    MergeTarget(String),
    ConfirmMerge,
    MergePlanned(Result<Vec<TrackChange>, String>),

    OpenReplace,
    ReplaceWithin(ReplaceIn),
    ReplaceFind(String),
    ReplaceWith(String),
    ReplaceCase(bool),
    ReplaceWord(bool),
    ConfirmReplace,

    OpenNames,
    NamesMode(NameMode),
    NamesPattern(String),
    /// Append a placeholder to the pattern.
    NamesInsert(&'static str),
    ConfirmNames,

    Cover(cover::Msg),
    Crop(crop::Msg),
    /// The form's changes plus the per-file cover changes.
    CoverPlanned(Vec<TrackChange>, Result<Vec<TrackChange>, String>),
}

fn tm(m: Msg) -> Message {
    Message::TagEditor(m)
}

pub fn is_open(app: &Halo) -> bool {
    matches!(app.route(), Route::TagEditor)
}

/// Show the tag editor page, optionally browsing straight to `filter` (e.g.
/// "Edit Tags…" on an album or artist) and selecting just the song `select`.
pub fn open(app: &mut Halo, filter: Option<(BrowseField, String)>, select: Option<i64>) -> Task<Message> {
    let st = &mut app.tag_editor;
    if let Some((field, name)) = filter {
        if st.field != field {
            st.names.clear();
        }
        st.field = field;
        st.picked = BTreeSet::from([name]);
        st.selected.clear();
        st.name_filter.clear();
    }
    st.pending_select = select;
    st.scroll_top = true;
    if matches!(app.route(), Route::TagEditor) {
        // Already showing: just reload for the new filter.
        on_enter(app)
    } else {
        app.update(Message::Navigate(Route::TagEditor))
    }
}

/// The tag editor on one song: its album (or "no album"), that song selected.
pub fn open_song(app: &mut Halo, track_id: i64, album: Option<String>) -> Task<Message> {
    let album = album.map(|a| a.trim().to_string()).unwrap_or_default();
    open(app, Some((BrowseField::Album, album)), Some(track_id))
}

/// Ctrl+Enter on the tag editor page: preview the changes.
pub fn on_ctrl_enter(app: &mut Halo) -> Task<Message> {
    if is_open(app) && matches!(app.tag_editor.stage, Stage::Editing) {
        update(app, Msg::Preview)
    } else {
        Task::none()
    }
}

/// A tag editor dialog is open (on the tag editor page).
pub fn has_dialog(app: &Halo) -> bool {
    is_open(app) && !matches!(app.tag_editor.stage, Stage::Editing)
}

/// Escape closes the open dialog, except while files are being written.
pub fn on_escape(app: &mut Halo) -> bool {
    if !is_open(app) {
        return false;
    }
    let st = &mut app.tag_editor;
    match st.stage {
        Stage::Editing | Stage::Saving { .. } | Stage::Undoing => false,
        Stage::Cover(cover::Mode::Crop) if st.cover.crop.as_ref().is_some_and(|c| c.processing) => false,
        _ => {
            st.stage = Stage::Editing;
            st.after_pick = None;
            true
        }
    }
}

/// The page is shown (or the library changed while it is): (re)load the
/// names; the songs follow once they have (`Msg::Names`).
pub fn on_enter(app: &mut Halo) -> Task<Message> {
    if matches!(app.tag_editor.stage, Stage::Saving { .. } | Stage::Undoing) {
        return Task::none();
    }
    Task::batch([load_names(app), load_last_batch(app)])
}

fn load_names(app: &mut Halo) -> Task<Message> {
    let field = app.tag_editor.field;
    app.tag_editor.names_loading = true;
    bg(
        &app.backend,
        move |b| {
            let conn = b.db().lock().map_err(|e| e.to_string())?;
            Ok((te::list_names(&conn, field)?, te::delimiters(&conn)))
        },
        move |r| tm(Msg::Names(field, r)),
    )
}

fn load_tracks(app: &mut Halo) -> Task<Message> {
    let st = &mut app.tag_editor;
    st.load_seq += 1;
    let seq = st.load_seq;
    if st.picked.is_empty() {
        st.tracks.clear();
        st.selected.clear();
        st.tracks_loading = false;
        st.form.sync(&[], &st.delims);
        return Task::none();
    }
    st.tracks_loading = true;
    let (field, names) = (st.field, st.picked.iter().cloned().collect::<Vec<_>>());
    bg(
        &app.backend,
        move |b| {
            let ids = {
                let conn = b.db().lock().map_err(|e| e.to_string())?;
                te::track_ids_for(&conn, field, &names)?
            };
            te::load_tracks(b.db(), &ids)
        },
        move |r| tm(Msg::Tracks(seq, r)),
    )
}

fn load_last_batch(app: &Halo) -> Task<Message> {
    bg(
        &app.backend,
        |b| b.db().lock().ok().and_then(|c| te::last_batch(&c).ok().flatten()),
        |r| tm(Msg::LastBatch(r)),
    )
}

/// Indices of the names the filter shows. Matches ignore case, dots, spaces
/// and accents: "ar rahman" finds "A. R. Rahman".
pub fn visible_names(st: &State) -> Vec<usize> {
    let needle = st.name_filter.trim().to_lowercase();
    let key = te::name_key(&needle);
    st.names
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            needle.is_empty()
                || n.name.to_lowercase().contains(&needle)
                || (!key.is_empty() && te::name_key(&n.name).contains(&key))
        })
        .map(|(i, _)| i)
        .collect()
}

/// Scroll a list back to the top (and forget its old position).
fn scroll_top(app: &mut Halo, key: &str) -> Task<Message> {
    // A list that never scrolled is already at the top (and its viewport
    // isn't known yet: recording 0 would make it draw almost no rows).
    let Some(viewport) = app.pages.scroll.viewport(key) else { return Task::none() };
    app.pages.scroll.set(key.to_string(), 0.0, viewport);
    app.pages.scroll.restore(key)
}

/// The selected songs, in list order.
pub fn selection(st: &State) -> Vec<&TrackTags> {
    st.selected.iter().filter_map(|i| st.tracks.get(*i)).collect()
}

fn sync_form(st: &mut State) {
    let sel: Vec<TrackTags> = selection(st).into_iter().cloned().collect();
    st.form.sync(&sel, &st.delims);
    // A new cover belongs to the song / album it was chosen for.
    if st.cover.scope.is_some() && st.cover.scope != cover_scope(st) {
        st.cover.new_path = None;
        st.cover.scope = None;
    }
}

/// Covers can change for one song, or for songs that are all from one album:
/// the key of that song / album, or `None`.
pub fn cover_scope(st: &State) -> Option<String> {
    let sel = selection(st);
    match sel.as_slice() {
        [] => None,
        [one] => Some(format!("song:{}", one.id)),
        [first, rest @ ..] => {
            let album = |t: &TrackTags| t.album.as_deref().map(str::trim).unwrap_or("").to_lowercase();
            let a = album(first);
            (!a.is_empty() && rest.iter().all(|t| album(t) == a)).then(|| format!("album:{a}"))
        }
    }
}

/// How the cover's target reads in the panel: “Song” / the album “X”.
pub fn cover_label(st: &State) -> Option<String> {
    cover_scope(st)?;
    let sel = selection(st);
    Some(match sel.as_slice() {
        [one] => format!("“{}”", one.title.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| one.file_name().to_string())),
        [first, ..] => format!("the album “{}”", first.album.clone().unwrap_or_default().trim()),
        [] => String::new(),
    })
}

/// Put the cover changes into the form's plan (one entry per file).
fn merge_changes(mut plan: Vec<TrackChange>, extra: Vec<TrackChange>) -> Vec<TrackChange> {
    for c in extra {
        match plan.iter_mut().find(|p| p.track_id == c.track_id) {
            Some(p) => p.changes.extend(c.changes),
            None => plan.push(c),
        }
    }
    plan
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let st = &mut app.tag_editor;
    match m {
        Msg::Mods(m) => {
            st.mods = m;
            Task::none()
        }

        Msg::Field(f) => {
            if st.field == f {
                return Task::none();
            }
            st.field = f;
            st.picked.clear();
            st.name_filter.clear();
            st.names.clear();
            st.suggest = None;
            st.scroll_top = true;
            Task::batch([load_names(app), scroll_top(app, view::NAMES_KEY)])
        }
        Msg::NameFilter(s) => {
            st.name_filter = s;
            // The matches may sit above the old scroll position.
            scroll_top(app, view::NAMES_KEY)
        }
        Msg::Names(field, r) => {
            if field != st.field {
                return Task::none();
            }
            st.names_loading = false;
            match r {
                Ok((names, delims)) => {
                    st.names = names;
                    st.delims = delims;
                    // Drop picks that no longer exist (e.g. merged away).
                    let exist: BTreeSet<&String> = st.names.iter().map(|n| &n.name).collect();
                    if let Some(t) = st.after_pick.take().filter(|t| exist.contains(t)) {
                        st.picked = BTreeSet::from([t]);
                    }
                    st.picked.retain(|p| exist.contains(p));
                    refresh_suggest(st);
                    return load_tracks(app);
                }
                Err(e) => st.error = Some(e),
            }
            Task::none()
        }
        Msg::PickName(name) => {
            let cmd = st.mods.command() || st.mods.control();
            if cmd {
                if !st.picked.remove(&name) {
                    st.picked.insert(name);
                }
            } else {
                st.picked = BTreeSet::from([name]);
            }
            // A new set of names selects all of its songs, from the top.
            st.selected.clear();
            st.scroll_top = true;
            refresh_suggest(st);
            load_tracks(app)
        }
        Msg::Tracks(seq, r) => {
            if seq != st.load_seq {
                return Task::none();
            }
            st.tracks_loading = false;
            match r {
                Ok(tracks) => {
                    // Keep the same songs selected across reloads.
                    let keep: BTreeSet<i64> = selection(st).iter().map(|t| t.id).collect();
                    st.tracks = tracks;
                    st.selected = st
                        .tracks
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| keep.contains(&t.id))
                        .map(|(i, _)| i)
                        .collect();
                    let top = std::mem::take(&mut st.scroll_top);
                    if let Some(id) = st.pending_select.take() {
                        st.selected = st.tracks.iter().position(|t| t.id == id).into_iter().collect();
                    }
                    if st.selected.is_empty() {
                        // A fresh pick selects every song, ready to edit.
                        st.selected = (0..st.tracks.len()).collect();
                    }
                    st.anchor = None;
                    sync_form(st);
                    if top {
                        return scroll_top(app, view::SONGS_KEY);
                    }
                }
                Err(e) => st.error = Some(e),
            }
            Task::none()
        }
        Msg::LastBatch(b) => {
            st.last_batch = b;
            Task::none()
        }

        Msg::ClickRow(i) => {
            let (cmd, shift) = (st.mods.command() || st.mods.control(), st.mods.shift());
            match (shift, st.anchor) {
                (true, Some(a)) => {
                    let (lo, hi) = (a.min(i), a.max(i));
                    if !cmd {
                        st.selected.clear();
                    }
                    st.selected.extend(lo..=hi);
                }
                _ if cmd => {
                    if !st.selected.remove(&i) {
                        st.selected.insert(i);
                    }
                    st.anchor = Some(i);
                }
                _ => {
                    st.selected = BTreeSet::from([i]);
                    st.anchor = Some(i);
                }
            }
            sync_form(st);
            Task::none()
        }
        Msg::SelectAll => {
            st.selected = (0..st.tracks.len()).collect();
            sync_form(st);
            Task::none()
        }
        Msg::SelectNone => {
            st.selected.clear();
            sync_form(st);
            Task::none()
        }

        Msg::Form(m) => {
            let sel: Vec<TrackTags> = selection(st).into_iter().cloned().collect();
            st.form.update(m, &sel, &st.delims);
            Task::none()
        }
        Msg::Preview => {
            let edit = match st.form.bulk_edit() {
                Ok(e) => e,
                Err(e) => {
                    st.error = Some(e);
                    return Task::none();
                }
            };
            let sel: Vec<TrackTags> = selection(st).into_iter().cloned().collect();
            st.error = None;
            let plan = te::plan(&sel, &edit, &st.delims);
            match cover::pending(st).map(String::from) {
                // Reading each file's current cover (for undo) takes a moment.
                Some(new) => bg(
                    &app.backend,
                    move |b| te::cover_changes(&b, &sel, &new),
                    move |r| tm(Msg::CoverPlanned(plan, r)),
                ),
                None => {
                    st.stage = Stage::Preview(plan);
                    Task::none()
                }
            }
        }
        Msg::CoverPlanned(plan, r) => {
            match r {
                Ok(extra) => st.stage = Stage::Preview(merge_changes(plan, extra)),
                Err(e) => st.error = Some(e),
            }
            Task::none()
        }
        Msg::Cover(m) => cover::update(app, m),
        Msg::Crop(m) => crop::update(app, m),
        Msg::CancelPreview => {
            st.stage = Stage::Editing;
            st.after_pick = None;
            Task::none()
        }
        Msg::Save => {
            let Stage::Preview(changes) = std::mem::replace(&mut st.stage, Stage::Editing) else {
                return Task::none();
            };
            let batch_id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            st.stage = Stage::Saving { batch_id, changes, done: 0, failed: Vec::new() };
            next_chunk(app)
        }
        Msg::Chunk(results) => {
            if let Stage::Saving { done, failed, .. } = &mut st.stage {
                *done += results.len();
                failed.extend(results.into_iter().filter(|r| r.error.is_some()));
            }
            next_chunk(app)
        }
        Msg::Finished => {
            if let Stage::Saving { changes, failed, .. } = std::mem::replace(&mut st.stage, Stage::Editing) {
                let ok = changes.len() - failed.len();
                st.stage = Stage::Done { undo: false, ok, failed };
                st.form.clear_edits();
                st.cover.new_path = None;
                st.cover.scope = None;
            }
            // Our LibraryChanged arrived while saving and was skipped: reload.
            on_enter(app)
        }
        Msg::Undo => {
            let Some(b) = st.last_batch.clone() else { return Task::none() };
            st.stage = Stage::Undoing;
            bg(&app.backend, move |b2| te::undo_batch(&b2, b.batch_id), |r| tm(Msg::Undone(r)))
        }
        Msg::Undone(r) => {
            st.stage = match r {
                Ok(results) => {
                    let failed: Vec<WriteResult> = results.iter().filter(|r| r.error.is_some()).cloned().collect();
                    Stage::Done { undo: true, ok: results.len() - failed.len(), failed }
                }
                Err(e) => {
                    st.error = Some(e);
                    Stage::Editing
                }
            };
            on_enter(app)
        }
        Msg::Dismiss => {
            st.stage = Stage::Editing;
            Task::none()
        }

        Msg::LookUpOnline => {
            let Some(s) = st.suggest.as_mut() else { return Task::none() };
            s.online = Online::Loading;
            let name = s.name.clone();
            bg(
                &app.backend,
                {
                    let name = name.clone();
                    move |b| te::lookup_artist(b.db(), &name)
                },
                move |r| tm(Msg::Online(name, r)),
            )
        }
        Msg::Online(name, r) => {
            if let Some(s) = st.suggest.as_mut().filter(|s| s.name == name) {
                s.online = match r {
                    Ok(found) => Online::Found(found),
                    Err(e) => Online::Failed(e),
                };
            }
            Task::none()
        }
        Msg::StartMerge(from, extra) => {
            let count = |n: &String| st.names.iter().find(|x| &x.name == n).map_or(0, |x| x.count);
            // Keep the most-used spelling unless MusicBrainz offered one.
            let target = extra
                .first()
                .cloned()
                // On a tie the first name (the one you picked) wins.
                .or_else(|| from.iter().rev().max_by_key(|n| count(n)).cloned())
                .unwrap_or_default();
            let mut options = from.clone();
            for e in extra {
                if !options.contains(&e) {
                    options.push(e);
                }
            }
            st.error = None;
            st.stage = Stage::Merge(MergeDraft { from, options, target, loading: false });
            Task::none()
        }
        Msg::MergeTarget(t) => {
            if let Stage::Merge(d) = &mut st.stage {
                d.target = t;
            }
            Task::none()
        }
        Msg::ConfirmMerge => {
            let Stage::Merge(d) = &mut st.stage else { return Task::none() };
            if d.target.trim().is_empty() {
                return Task::none();
            }
            d.loading = true;
            let (field, from, to) = (st.field, d.from.clone(), d.target.trim().to_string());
            st.after_pick = Some(to.clone());
            bg(
                &app.backend,
                move |b| te::merge_changes(b.db(), field, &from, &to),
                |r| tm(Msg::MergePlanned(r)),
            )
        }
        Msg::OpenReplace => {
            st.error = None;
            st.stage = Stage::Replace(ReplaceDraft {
                within: ReplaceIn::Every,
                fr: FindReplace::default(),
                result: Vec::new(),
            });
            Task::none()
        }
        Msg::ReplaceWithin(_)
        | Msg::ReplaceFind(_)
        | Msg::ReplaceWith(_)
        | Msg::ReplaceCase(_)
        | Msg::ReplaceWord(_) => {
            let Stage::Replace(d) = &mut st.stage else { return Task::none() };
            match m {
                Msg::ReplaceWithin(w) => d.within = w,
                Msg::ReplaceFind(s) => d.fr.find = s,
                Msg::ReplaceWith(s) => d.fr.with = s,
                Msg::ReplaceCase(b) => d.fr.match_case = b,
                Msg::ReplaceWord(b) => d.fr.whole_word = b,
                _ => {}
            }
            let (within, fr) = (d.within, d.fr.clone());
            let result = replace_result(st, within, &fr);
            if let Stage::Replace(d) = &mut st.stage {
                d.result = result;
            }
            Task::none()
        }
        Msg::ConfirmReplace => {
            if let Stage::Replace(d) = &st.stage {
                if !d.result.is_empty() {
                    st.stage = Stage::Preview(d.result.clone());
                }
            }
            Task::none()
        }
        Msg::OpenNames => {
            let result = names_result(st, NameMode::TagsFromNames, DEFAULT_PATTERN);
            st.error = None;
            st.stage = Stage::Names(NamesDraft { mode: NameMode::TagsFromNames, pattern: DEFAULT_PATTERN.into(), result });
            Task::none()
        }
        Msg::NamesMode(_) | Msg::NamesPattern(_) | Msg::NamesInsert(_) => {
            let Stage::Names(d) = &mut st.stage else { return Task::none() };
            match m {
                Msg::NamesMode(mode) => d.mode = mode,
                Msg::NamesPattern(p) => d.pattern = p,
                Msg::NamesInsert(ph) => d.pattern.push_str(ph),
                _ => {}
            }
            let (mode, pattern) = (d.mode, d.pattern.clone());
            let result = names_result(st, mode, &pattern);
            if let Stage::Names(d) = &mut st.stage {
                d.result = result;
            }
            Task::none()
        }
        Msg::ConfirmNames => {
            if let Stage::Names(NamesDraft { result: Ok(plan), .. }) = &st.stage {
                if !plan.changes.is_empty() {
                    st.stage = Stage::Preview(plan.changes.clone());
                }
            }
            Task::none()
        }
        Msg::MergePlanned(r) => {
            match r {
                Ok(changes) => st.stage = Stage::Preview(changes),
                Err(e) => {
                    st.after_pick = None;
                    if let Stage::Merge(d) = &mut st.stage {
                        d.loading = false;
                    }
                    st.error = Some(e);
                }
            }
            Task::none()
        }
    }
}

/// What the find & replace would change in the selected songs.
fn replace_result(st: &State, within: ReplaceIn, fr: &FindReplace) -> Vec<TrackChange> {
    if fr.find.is_empty() {
        return Vec::new();
    }
    let ops = within.fields().into_iter().map(|f| (f, Op::Replace(fr.clone()))).collect();
    let sel: Vec<TrackTags> = selection(st).into_iter().cloned().collect();
    te::plan(&sel, &BulkEdit { ops }, &st.delims)
}

/// What the file-name operation would do to the selected songs.
fn names_result(st: &State, mode: NameMode, pattern: &str) -> Result<NamePlan, String> {
    let sel: Vec<TrackTags> = selection(st).into_iter().cloned().collect();
    match mode {
        NameMode::TagsFromNames => te::tags_from_names(&sel, pattern, &st.delims),
        NameMode::Rename => te::rename_plan(&sel, pattern, &st.delims, |p| p.exists()),
    }
}

/// Suggestions for the picked name, when exactly one is picked in a field
/// that can be merged.
fn refresh_suggest(st: &mut State) {
    let name = match (st.picked.len(), st.picked.first()) {
        (1, Some(n)) if !n.is_empty() && st.field.tag_field().is_some() => n.clone(),
        _ => {
            st.suggest = None;
            return;
        }
    };
    let online = match &st.suggest {
        Some(s) if s.name == name => s.online.clone(),
        _ => Online::Idle,
    };
    let similar = te::similar_names(&st.names, &name, 6);
    st.suggest = Some(Suggest { name, similar, online });
}

/// Library names (other than the picked one) that MusicBrainz lists as the
/// same artist's spellings.
pub fn alias_matches<'a>(st: &'a State, found: &[OnlineArtist]) -> Vec<&'a NameCount> {
    let Some(s) = &st.suggest else { return Vec::new() };
    let keys: BTreeSet<String> = found
        .iter()
        .flat_map(|a| std::iter::once(&a.name).chain(a.aliases.iter()))
        .map(|n| te::name_key(n))
        .collect();
    st.names
        .iter()
        .filter(|n| n.name != s.name && !n.name.is_empty() && keys.contains(&te::name_key(&n.name)))
        .collect()
}

/// Write the next chunk of the batch, or finish it.
fn next_chunk(app: &mut Halo) -> Task<Message> {
    let Stage::Saving { batch_id, changes, done, .. } = &app.tag_editor.stage else {
        return Task::none();
    };
    if *done >= changes.len() {
        return bg(&app.backend, |b| te::finish_batch(&b), |_| tm(Msg::Finished));
    }
    let chunk: Vec<TrackChange> = changes[*done..(*done + CHUNK).min(changes.len())].to_vec();
    let batch_id = *batch_id;
    bg(&app.backend, move |b| te::apply_changes(b.db(), batch_id, &chunk), |r| tm(Msg::Chunk(r)))
}

pub fn subscription(app: &Halo) -> Option<Subscription<Message>> {
    if !is_open(app) {
        return None;
    }
    let keys = event::listen_with(|e, status, _| match e {
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(tm(Msg::Mods(m))),
        // Ctrl+A selects every song, unless a text field used it.
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
            if status == event::Status::Ignored
                && (modifiers.command() || modifiers.control())
                && matches!(&key, keyboard::Key::Character(c) if c.eq_ignore_ascii_case("a")) =>
        {
            Some(tm(Msg::SelectAll))
        }
        _ => None,
    });
    // Spinners animate from the clock: redraw while one shows.
    let spin = cover::busy(&app.tag_editor)
        .then(|| iced::time::every(std::time::Duration::from_millis(16)).map(|_| Message::Noop));
    Some(Subscription::batch(std::iter::once(keys).chain(spin)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_filter_ignores_dots_spaces_and_case() {
        let mut st = State {
            names: ["A. R. Rahman", "Deva", "AR Reihana", ""]
                .iter()
                .map(|n| NameCount { name: n.to_string(), count: 1 })
                .collect(),
            name_filter: "ar rahman".into(),
            ..Default::default()
        };
        assert_eq!(visible_names(&st), vec![0]);
        st.name_filter = "a.r.".into();
        assert_eq!(visible_names(&st), vec![0, 2]);
        st.name_filter = "  ".into();
        assert_eq!(visible_names(&st).len(), 4);
        st.name_filter = "zzz".into();
        assert!(visible_names(&st).is_empty());
    }
}
