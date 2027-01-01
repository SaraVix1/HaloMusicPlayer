//! Halo's backend as the Android app sees it. Kotlin draws the screens and
//! passes on what Android and the user do; everything else is decided in Rust.
//!
//! [`Halo`] is the one object. [`Halo::send`] never waits: a thread here does
//! what it says, in order, and the [`Listener`] hears what came of it. The
//! other calls read the library and belong on a background thread.

#[cfg(target_os = "android")]
mod android;
mod details;
mod lastfm;
mod lyrics;
mod playlists;
mod screens;
mod sleep;
mod sound;
mod words;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use halo_backend::audio::output::{self, Route};
use halo_backend::audio::PlaybackStatus;
use halo_backend::commands::player::FullPlayerState;
use halo_backend::commands::{eq, folders, library, lyrics as words_of, player, playlists as lists, scan, search, sessions, sleep_timer, stats};
use halo_backend::looks::{self, Colors, Mode, Pick, Switch};
use halo_backend::phone::{self, PhoneEvent};
use halo_backend::{AppPaths, Backend, BackendEvent};
use halo_core::queue::RepeatMode;

use details::Details;
use lastfm::LastfmView;
use lyrics::{LyricsHits, LyricsQuery, LyricsView, SourceView};
use playlists::{PlaylistsView, RuleDraft, RulesStart, Shown};
use screens::{Group, HomeView, Kind, SearchView, SongList, SongMenu, Tab, TileList, UpNext};
use sleep::Sleeping;
use sound::{Preset, SoundView};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum Problem {
    #[error("{0}")]
    Told(String),
}

impl From<String> for Problem {
    fn from(s: String) -> Self {
        Problem::Told(s)
    }
}

/// The app's own directories.
#[derive(uniffi::Record)]
pub struct Places {
    pub files: String,
    pub cache: String,
}

/// What the sound goes to: its name, and the sample rate it works at.
#[derive(uniffi::Record)]
pub struct Output {
    pub name: String,
    /// `None`: Android doesn't say.
    pub sample_rate: Option<u32>,
}

impl From<Output> for Route {
    fn from(o: Output) -> Self {
        Route { name: o.name, sample_rate: o.sample_rate.unwrap_or(48_000) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Repeat {
    Off,
    All,
    One,
}

/// What the user or Android wants.
#[derive(uniffi::Enum)]
pub enum Action {
    /// From the row `from` on ([`screens::Song::key`]), or from the start.
    PlayList { list: Group, from: Option<i64> },
    /// In a new random order, with shuffle on.
    ShuffleList { list: Group },
    /// Now, with what was up next still after it.
    PlaySong { id: i64 },
    /// Goes on with the music where it stopped, or pauses it.
    Resume,
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    Seek { ms: u64 },
    Shuffle { on: bool },
    ToggleShuffle,
    /// Off, all, one, off …
    NextRepeat,
    PlayNext { id: i64 },
    AddToQueue { id: i64 },
    Unqueue { entry: i64 },
    /// Places in "Up next", from 0.
    MoveUpNext { from: u32, to: u32 },
    ClearUpNext,
    /// Makes a playlist: with `song` in it, or opens it.
    NewPlaylist { name: String, smart: bool, song: Option<i64> },
    AddToPlaylist { playlist: i64, song: i64 },
    RenamePlaylist { id: i64, name: String },
    DeletePlaylist { list: Group },
    /// `key`: the row ([`screens::Song::key`]).
    RemoveFromPlaylist { key: i64 },
    /// `to`: the new place, from 0.
    MoveInPlaylist { key: i64, to: u32 },
    SaveRules { id: i64, draft: RuleDraft },
    SaveLyrics { song: i64, text: String },
    /// Plays `song` from a line of its lyrics.
    PlayFrom { song: i64, ms: u64 },
    TurnLyrics { source: String, on: bool },
    TurnEqualizer { on: bool },
    /// `band`: from 0, the lowest.
    SetBand { band: u32, db: f32 },
    PickPreset { preset: Preset },
    /// All bands to 0.
    ResetBands,
    SavePreset { name: String },
    DeletePreset { id: i64 },
    TurnDynamic { on: bool },
    /// 1: as recorded.
    SetWidth { times: f32 },
    SetCrossfade { seconds: f32 },
    /// The output that plays now gets a sound of its own.
    TurnProfile { on: bool },
    /// `minutes`: `None` stops at the end of the song.
    Sleep { minutes: Option<u32>, fade: bool },
    CancelSleep,
    ConnectLastfm,
    /// Also while waiting for the browser.
    LeaveLastfm,
    Love { song: i64, on: bool },
    ResetStats,
    /// The same number again takes them away.
    Stars { song: i64, stars: u8 },
    SortBy { tab: Tab, option: u32 },
    /// The search led somewhere.
    Searched { text: String },
    PickLook { pick: Pick },
    PickMode { mode: Mode },
    Turn { switch: Switch, on: bool },
    AddFolder { path: String },
    RemoveFolder { id: i64 },
    Scan,
    /// The user let Halo read the music. `storage`: the shared storage. Looks
    /// for new songs; the first time, in the usual folders.
    MusicAllowed { storage: String },
    SoundTaken,
    SoundBorrowed,
    SoundReturned,
    Unplugged,
    SoundGoesTo { output: Output },
}

#[uniffi::remote(Enum)]
pub enum Pick {
    Automatic,
    Material,
    Modern,
}

#[uniffi::remote(Enum)]
pub enum Mode {
    System,
    Light,
    Dark,
}

#[uniffi::remote(Enum)]
pub enum Switch {
    CoverColors,
    WallpaperColors,
    PureBlack,
}

type Phone = looks::Phone;
type Look = looks::Look;

#[uniffi::remote(Record)]
pub struct Phone {
    pub maker: String,
    pub dark: bool,
    pub wallpaper: Option<u32>,
}

#[uniffi::remote(Record)]
pub struct Colors {
    pub back: u32,
    pub on_back: u32,
    pub quiet: u32,
    pub card: u32,
    pub high: u32,
    pub main: u32,
    pub on_main: u32,
    pub soft: u32,
    pub on_soft: u32,
    pub second: u32,
    pub on_second: u32,
    pub third: u32,
    pub on_third: u32,
    pub track: u32,
    pub line: u32,
    pub error: u32,
    pub on_error: u32,
}

#[uniffi::remote(Record)]
pub struct Look {
    pub material: bool,
    pub dark: bool,
    pub pick: Pick,
    pub mode: Mode,
    pub why: String,
    pub cover_colors: bool,
    pub wallpaper_colors: bool,
    pub pure_black: bool,
    pub colors: Colors,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Playing {
    pub song: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// A picture file.
    pub cover: Option<String>,
    pub length_ms: u64,
    pub stars: u8,
    /// "FLAC"
    pub format: String,
    /// "More for Low Tide"
    pub more: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlayerView {
    /// Nothing is loaded without it.
    pub now: Option<Playing>,
    pub is_playing: bool,
    pub position_ms: u64,
    pub speed: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// "This song"
    pub repeat_text: String,
}

#[derive(uniffi::Record)]
pub struct FolderView {
    pub id: i64,
    pub path: String,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Scanning {
    /// "5 of 20 songs"
    pub count: String,
    /// "Looking for new songs: 5 of 20 songs"
    pub text: String,
}

/// Called from Halo's threads, never the screen's.
#[uniffi::export(with_foreign)]
pub trait Listener: Send + Sync {
    /// For the screen: also as the position moves.
    fn player(&self, view: PlayerView);
    /// For Android's media controls, which count the position on by
    /// themselves: only when something else changed or the position jumped.
    fn controls(&self, view: PlayerView);
    fn library(&self);
    /// Another look, or other colours.
    fn look(&self);
    /// `None`: done.
    fn scanning(&self, now: Option<Scanning>);
    /// "Up next" changed.
    fn queue(&self);
    /// Something was done that the screen doesn't show by itself.
    fn done(&self, text: String);
    /// Show this new playlist; `rules`: with its rule editor.
    fn open(&self, list: Group, rules: bool);
    /// The equalizer, or what the sound goes to.
    fn sound(&self);
    /// The sleep timer started or ended.
    fn sleep(&self);
    /// Signed in or out, or a heart.
    fn lastfm(&self);
    /// Show this page in the browser.
    fn browse(&self, link: String);
    fn problem(&self, text: String);
}

#[derive(uniffi::Object)]
pub struct Halo {
    backend: Backend,
    todo: Mutex<Sender<Action>>,
}

#[uniffi::export]
impl Halo {
    /// Slow: opens the library. Once for the app.
    #[uniffi::constructor]
    pub fn new(places: Places, output: Output, listener: Arc<dyn Listener>) -> Result<Arc<Self>, Problem> {
        output::set_route(output.into());
        let backend = Backend::start_with(AppPaths {
            data_dir: PathBuf::from(places.files),
            cache_dir: PathBuf::from(places.cache),
        })?;
        listen(&backend, Arc::clone(&listener))?;
        let todo = work(&backend, listener)?;
        backend.handle_launch_files(Vec::new());
        Ok(Arc::new(Self { backend, todo: Mutex::new(todo) }))
    }

    pub fn send(&self, action: Action) {
        if let Ok(todo) = self.todo.lock() {
            let _ = todo.send(action);
        }
    }

    pub fn player(&self) -> Result<PlayerView, Problem> {
        Ok(view(&player::get_player_state(self.backend.clone())?))
    }

    /// The look for this phone, in the colours of the playing song.
    pub fn look(&self, phone: Phone) -> Result<Look, Problem> {
        let cover = player::get_player_state(self.backend.clone())?.current_track.and_then(|t| t.album_art_path);
        Ok(looks::look(&phone, cover.as_deref(), self.backend.db())?)
    }

    pub fn home(&self) -> Result<HomeView, Problem> {
        Ok(screens::home(&self.backend)?)
    }

    pub fn songs(&self, list: Group) -> Result<SongList, Problem> {
        Ok(screens::songs(&list, &self.backend)?)
    }

    pub fn tiles(&self, tab: Tab) -> Result<TileList, Problem> {
        Ok(screens::tiles(tab, &self.backend)?)
    }

    pub fn find(&self, text: String, only: Option<Kind>) -> Result<SearchView, Problem> {
        Ok(screens::find(text, only, self.backend.db())?)
    }

    pub fn recent_searches(&self) -> Vec<String> {
        search::recent_searches(self.backend.db())
    }

    pub fn up_next(&self) -> Result<UpNext, Problem> {
        Ok(screens::up_next(&self.backend)?)
    }

    pub fn menu(&self, song: i64) -> Result<SongMenu, Problem> {
        Ok(screens::menu(song, self.backend.db())?)
    }

    pub fn playlists(&self, shown: Shown) -> Result<PlaylistsView, Problem> {
        Ok(playlists::all(shown, self.backend.db())?)
    }

    pub fn rules(&self, id: i64) -> Result<RulesStart, Problem> {
        Ok(playlists::start_rules(id, self.backend.db())?)
    }

    /// "37 songs match right now"
    pub fn count_rules(&self, draft: RuleDraft) -> Result<String, Problem> {
        Ok(playlists::count_rules(&draft, self.backend.db())?)
    }

    /// The lyrics the phone has; asks nobody.
    pub fn lyrics(&self, song: i64) -> Result<LyricsView, Problem> {
        Ok(lyrics::local(song, &self.backend)?)
    }

    /// Looks for them online: only while they are shown. Slow.
    pub fn find_lyrics(&self, song: i64) -> Result<LyricsView, Problem> {
        Ok(lyrics::online(song, &self.backend)?)
    }

    pub fn lyrics_query(&self, song: i64) -> Result<LyricsQuery, Problem> {
        Ok(lyrics::query(song, &self.backend)?)
    }

    /// Everything the sources have for `query`. Slow.
    pub fn search_lyrics(&self, song: i64, query: LyricsQuery) -> Result<LyricsHits, Problem> {
        Ok(lyrics::search(song, query, &self.backend)?)
    }

    /// The lyrics as text to edit.
    pub fn lyrics_text(&self, song: i64) -> Result<String, Problem> {
        Ok(words_of::get_lyrics(self.backend.clone(), song)?.as_text())
    }

    pub fn lyric_sources(&self) -> Vec<SourceView> {
        lyrics::sources(&self.backend)
    }

    pub fn sound(&self) -> Result<SoundView, Problem> {
        Ok(sound::view(&self.backend)?)
    }

    /// `None`: no sleep timer runs.
    pub fn sleeping(&self) -> Result<Option<Sleeping>, Problem> {
        Ok(sleep::view(&self.backend)?)
    }

    pub fn lastfm(&self) -> LastfmView {
        lastfm::view(&self.backend)
    }

    /// Does Last.fm have it as loved? `None`: not signed in. Slow.
    pub fn loved(&self, song: i64) -> Option<bool> {
        lastfm::loved(song, &self.backend)
    }

    /// Reads the file.
    pub fn details(&self, song: i64) -> Result<Details, Problem> {
        Ok(details::view(song, &self.backend)?)
    }

    /// Slow the first time for a song: reads all of it.
    pub fn wave(&self, song: i64, bars: u32) -> Result<Vec<u8>, Problem> {
        Ok(screens::wave(&player::get_waveform(self.backend.db(), song)?, bars))
    }

    pub fn folders(&self) -> Result<Vec<FolderView>, Problem> {
        let all = folders::get_folders(self.backend.db())?;
        Ok(all.into_iter().map(|f| FolderView { id: f.id, path: f.path }).collect())
    }
}

/// Does what [`Halo::send`] was told, one after the other.
fn work(backend: &Backend, listener: Arc<dyn Listener>) -> Result<Sender<Action>, String> {
    let (tx, rx) = channel::<Action>();
    let app = backend.clone();
    std::thread::Builder::new()
        .name("halo-todo".into())
        .spawn(move || {
            while let Ok(action) = rx.recv() {
                let queue = matches!(
                    action,
                    Action::PlayNext { .. } | Action::AddToQueue { .. } | Action::Unqueue { .. } | Action::MoveUpNext { .. } | Action::ClearUpNext
                );
                // One bad file must not take the controls away.
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(&app, action, &listener)));
                let done = done.unwrap_or_else(|_| Err("Something went wrong in Halo.".into()));
                if let Err(e) = done {
                    listener.problem(e);
                }
                if queue {
                    listener.queue();
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

fn act(app: &Backend, action: Action, listener: &Arc<dyn Listener>) -> Result<(), String> {
    let b = || app.clone();
    match action {
        Action::PlayList { list, from } => {
            let (ids, start) = screens::to_play(&list, from, false, app)?;
            player::set_queue_and_play(b(), ids, start)
        }
        Action::ShuffleList { list } => {
            let (ids, start) = screens::to_play(&list, None, true, app)?;
            player::set_shuffle(b(), true)?;
            player::set_queue_and_play(b(), ids, start)
        }
        Action::PlaySong { id } => player::play_now(b(), id),
        Action::Resume => sessions::resume_music(app),
        Action::Play => phone::play(app),
        Action::Pause => phone::pause(app),
        Action::Toggle => {
            if app.player().snapshot().status == PlaybackStatus::Playing {
                phone::pause(app)
            } else {
                phone::play(app)
            }
        }
        Action::Next => player::next_track(b()),
        Action::Previous => player::previous_track(b()),
        // Android stops players it may want to go on with later: keep the place.
        Action::Stop => phone::pause(app),
        Action::Seek { ms } => player::seek_to(b(), ms),
        Action::Shuffle { on } => player::set_shuffle(b(), on),
        Action::ToggleShuffle => player::set_shuffle(b(), !player::get_player_state(b())?.shuffle),
        Action::NextRepeat => {
            let next = match player::get_player_state(b())?.repeat {
                RepeatMode::Off => RepeatMode::All,
                RepeatMode::All => RepeatMode::One,
                RepeatMode::One => RepeatMode::Off,
            };
            player::set_repeat(b(), next)
        }
        Action::PlayNext { id } => player::insert_next(b(), vec![id]).map(|_| listener.done("Plays next".into())),
        Action::AddToQueue { id } => player::add_to_queue(b(), id).map(|()| listener.done("Added to the queue".into())),
        Action::Unqueue { entry } => player::remove_from_queue(b(), entry),
        Action::MoveUpNext { from, to } => player::move_up_next(b(), from as usize, to as usize),
        Action::ClearUpNext => player::clear_up_next(b()),
        Action::NewPlaylist { name, smart, song } => {
            let list = playlists::create(&name, smart, song, app.db())?;
            listener.library();
            match (song, &list) {
                (Some(_), Group::Playlist { id }) => listener.done(playlists::added(*id, app.db())?),
                _ => listener.open(list, smart),
            }
            Ok(())
        }
        Action::AddToPlaylist { playlist, song } => {
            listener.done(playlists::add(playlist, song, app.db())?);
            listener.library();
            Ok(())
        }
        Action::RenamePlaylist { id, name } => playlists::rename(id, &name, app.db()).map(|()| listener.library()),
        Action::DeletePlaylist { list } => playlists::delete(&list, app.db()).map(|()| listener.library()),
        Action::RemoveFromPlaylist { key } => lists::remove_from_playlist(key, app.db()).map(|()| listener.library()),
        Action::MoveInPlaylist { key, to } => {
            let moved = lists::reorder_playlist_track(key, to.into(), app.db());
            // (Also when it failed: the screen has moved it already.)
            listener.library();
            moved
        }
        Action::SaveRules { id, draft } => playlists::save_rules(id, &draft, app.db()).map(|()| listener.library()),
        Action::SaveLyrics { song, text } => words_of::save_lyrics(app.db(), song, text).map(|()| listener.library()),
        Action::PlayFrom { song, ms } => {
            if player::get_player_state(b())?.current_track.map(|t| t.track_id) != Some(song) {
                player::play_now(b(), song)?;
            }
            player::seek_to(b(), ms)
        }
        Action::TurnLyrics { source, on } => words_of::set_source_enabled(app.db(), source, on).map(|()| listener.library()),
        Action::TurnEqualizer { on } => sound::turn(on, app).map(|()| listener.sound()),
        Action::SetBand { band, db } => sound::set_band(band, db, app).map(|()| listener.sound()),
        Action::PickPreset { preset } => sound::choose(preset, app).map(|()| listener.sound()),
        Action::ResetBands => sound::choose(Preset::BuiltIn { name: eq::FLAT.into() }, app).map(|()| listener.sound()),
        Action::SavePreset { name } => sound::save(name, app).map(|()| listener.sound()),
        Action::DeletePreset { id } => eq::delete_user_preset(app.db(), id).map(|()| listener.sound()),
        Action::TurnDynamic { on } => eq::set_eq_dynamic(app.db(), app.player(), on).map(|()| listener.sound()),
        Action::SetWidth { times } => sound::set_width(times, app).map(|()| listener.sound()),
        Action::SetCrossfade { seconds } => player::set_crossfade_ms(b(), (seconds * 1000.0) as i64).map(|()| listener.sound()),
        Action::TurnProfile { on } => sound::own_output(on, app).map(|()| listener.sound()),
        Action::Sleep { minutes, fade } => sleep::start(minutes, fade, app),
        Action::CancelSleep => sleep_timer::cancel_sleep_timer(b()).map(|()| listener.done("Sleep timer cancelled".into())),
        Action::ConnectLastfm => lastfm::connect(app, listener),
        Action::LeaveLastfm => lastfm::log_out(app, listener),
        Action::Love { song, on } => lastfm::love(song, on, app, listener),
        Action::ResetStats => {
            stats::reset_all_stats(app.db())?;
            player::emit_state(app);
            listener.library();
            listener.done("Statistics reset".into());
            Ok(())
        }
        Action::Stars { song, stars } => {
            let same = library::get_track(song, app.db())?.rating == i64::from(stars);
            stats::set_rating(b(), song, if same { 0 } else { stars.into() })?;
            player::emit_state(app);
            listener.library();
            Ok(())
        }
        Action::SortBy { tab, option } => {
            screens::set_sort(tab, option, app)?;
            listener.library();
            Ok(())
        }
        Action::Searched { text } => search::remember_search(&text, app.db()),
        Action::PickLook { pick } => looks::set_pick(pick, app.db()).map(|()| listener.look()),
        Action::PickMode { mode } => looks::set_mode(mode, app.db()).map(|()| listener.look()),
        Action::Turn { switch, on } => looks::set_switch(switch, on, app.db()).map(|()| listener.look()),
        Action::AddFolder { path } => {
            folders::add_folder(path, b(), app.db())?;
            scan_aside(app, listener)
        }
        Action::RemoveFolder { id } => folders::remove_folder(id, b(), app.db()),
        Action::Scan => scan_aside(app, listener),
        Action::MusicAllowed { storage } => {
            if folders::get_folders(app.db())?.is_empty() {
                for path in phone::usual_folders(Path::new(&storage)) {
                    folders::add_folder(path, b(), app.db())?;
                }
            }
            scan_aside(app, listener)
        }
        Action::SoundTaken => phone::handle(app, PhoneEvent::SoundTaken),
        Action::SoundBorrowed => phone::handle(app, PhoneEvent::SoundBorrowed),
        Action::SoundReturned => phone::handle(app, PhoneEvent::SoundReturned),
        Action::Unplugged => phone::handle(app, PhoneEvent::Unplugged),
        Action::SoundGoesTo { output } => phone::handle(app, PhoneEvent::Route(output.into())).map(|()| listener.sound()),
    }
}

/// On a thread of its own: the player's buttons keep working meanwhile.
fn scan_aside(app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    let (app, listener) = (app.clone(), Arc::clone(listener));
    std::thread::Builder::new()
        .name("halo-scan".into())
        .spawn(move || {
            if let Err(e) = scan::scan_library(app.clone(), false) {
                listener.problem(e);
                listener.scanning(None);
            }
            // (The end of a scan that went well comes through `listen`, after
            // the last of its progress.)
            listener.library();
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Passes on what the backend reports.
fn listen(backend: &Backend, listener: Arc<dyn Listener>) -> Result<(), String> {
    let mut events = backend.take_events().ok_or("Halo is already running")?;
    std::thread::Builder::new()
        .name("halo-events".into())
        .spawn(move || {
            let mut shown: Option<(PlayerView, Instant)> = None;
            let mut place = None;
            while let Some(event) = events.blocking_recv() {
                match event {
                    BackendEvent::PlayerState(s) => {
                        let v = view(&s);
                        let now = Some((s.current_index, s.queue_length, s.shuffle, v.now.as_ref().map(|n| n.song)));
                        if place != now {
                            place = now;
                            listener.queue();
                        }
                        let cover = |v: &PlayerView| v.now.as_ref().and_then(|n| n.cover.clone());
                        if shown.as_ref().map(|(old, _)| cover(old)) != Some(cover(&v)) {
                            listener.look();
                        }
                        if !shown.as_ref().is_some_and(|(old, at)| goes_on(old, at.elapsed(), &v)) {
                            shown = Some((v.clone(), Instant::now()));
                            listener.controls(v.clone());
                        }
                        listener.player(v);
                    }
                    BackendEvent::LibraryChanged => listener.library(),
                    BackendEvent::EqStateChanged(_) => listener.sound(),
                    BackendEvent::SleepTimer(_) => listener.sleep(),
                    BackendEvent::ScanProgress(p) => {
                        listener.scanning((!p.done).then(|| {
                            let count = format!("{} of {} songs", p.current, p.total);
                            Scanning { text: format!("Looking for new songs: {count}"), count }
                        }));
                    }
                    _ => {}
                }
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Off by more than this, the position jumped.
const JUMP_MS: u64 = 1000;

/// Is `new` just `old`, played on for `since`?
fn goes_on(old: &PlayerView, since: Duration, new: &PlayerView) -> bool {
    let on = if old.is_playing { (since.as_millis() as f32 * old.speed) as u64 } else { 0 };
    let expected = old.position_ms + on;
    let same = PlayerView { position_ms: old.position_ms, ..new.clone() } == *old;
    same && expected.abs_diff(new.position_ms) <= JUMP_MS
}

fn view(s: &FullPlayerState) -> PlayerView {
    PlayerView {
        now: s.current_track.as_ref().map(|t| (t, title(t.title.clone(), &t.file_path))).map(|(t, title)| Playing {
            song: t.track_id,
            more: screens::more(&title),
            title,
            artist: screens::people(&t.artists),
            album: t.album_name.clone().unwrap_or_default(),
            cover: t.album_art_path.clone(),
            length_ms: t.duration_ms.and_then(|ms| u64::try_from(ms).ok()).filter(|ms| *ms > 0).or(s.player.duration_ms).unwrap_or(0),
            stars: t.rating.clamp(0, 5) as u8,
            format: Path::new(&t.file_path).extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default(),
        }),
        is_playing: s.player.status == PlaybackStatus::Playing,
        position_ms: s.player.position_ms,
        speed: s.player.speed,
        shuffle: s.shuffle,
        repeat: match s.repeat {
            RepeatMode::Off => Repeat::Off,
            RepeatMode::All => Repeat::All,
            RepeatMode::One => Repeat::One,
        },
        repeat_text: match s.repeat {
            RepeatMode::Off => "Off",
            RepeatMode::All => "All",
            RepeatMode::One => "This song",
        }
        .into(),
    }
}

/// A position or length as people read it: 3:07, 1:02:45.
#[uniffi::export]
pub fn clock(ms: u64) -> String {
    let (h, m, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// "1:36 of 4:12"
#[uniffi::export]
pub fn clock_of(ms: u64, length_ms: u64) -> String {
    format!("{} of {}", clock(ms), clock(length_ms))
}

/// The title, or the file's name without one.
fn title(title: Option<String>, file: &str) -> String {
    title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
        Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(position_ms: u64, is_playing: bool) -> PlayerView {
        PlayerView { now: None, is_playing, position_ms, speed: 1.0, shuffle: false, repeat: Repeat::Off, repeat_text: String::new() }
    }

    #[test]
    fn controls_hear_only_of_changes_and_jumps() {
        let s = Duration::from_secs(10);
        assert!(goes_on(&at(5_000, true), s, &at(15_200, true)));
        assert!(!goes_on(&at(5_000, true), s, &at(60_000, true)), "a seek");
        assert!(!goes_on(&at(5_000, true), s, &at(15_000, false)), "paused");
        assert!(goes_on(&at(5_000, false), s, &at(5_000, false)));
        let fast = |p| PlayerView { speed: 2.0, ..at(p, true) };
        assert!(goes_on(&fast(0), s, &fast(20_000)), "a book at 2x");
    }

    #[test]
    fn texts() {
        assert_eq!(clock(187_900), "3:07");
        assert_eq!(clock(3_765_000), "1:02:45");
    }

    #[test]
    fn songs_without_a_title_show_their_file() {
        assert_eq!(title(None, "/m/01 Intro.mp3"), "01 Intro");
        assert_eq!(title(Some(" ".into()), "/m/a.b.flac"), "a.b");
        assert_eq!(title(Some("Roja".into()), "/m/x.mp3"), "Roja");
    }
}
