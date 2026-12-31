//! Halo's backend as the Android app sees it. Kotlin draws the screens and
//! passes on what Android and the user do; everything else is decided in Rust.
//!
//! [`Halo`] is the one object. [`Halo::send`] never waits: a thread here does
//! what it says, in order, and the [`Listener`] hears what came of it. The
//! other calls read the library and belong on a background thread.

#[cfg(target_os = "android")]
mod android;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use halo_backend::audio::output::{self, Route};
use halo_backend::audio::PlaybackStatus;
use halo_backend::commands::player::FullPlayerState;
use halo_backend::commands::{folders, library, player, scan};
use halo_backend::phone::{self, PhoneEvent};
use halo_backend::{AppPaths, Backend, BackendEvent};
use halo_core::queue::RepeatMode;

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
    PlaySongs { ids: Vec<i64>, start: u32 },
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

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Playing {
    pub song: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// A picture file.
    pub cover: Option<String>,
    pub length_ms: u64,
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
}

#[derive(uniffi::Record)]
pub struct Song {
    pub id: i64,
    pub title: String,
    /// Artist and album, for the line under the title.
    pub about: String,
    pub cover: Option<String>,
    pub length_ms: u64,
}

#[derive(uniffi::Record)]
pub struct FolderView {
    pub id: i64,
    pub path: String,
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
    /// `None`: done.
    fn scanning(&self, text: Option<String>);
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

    pub fn songs(&self) -> Result<Vec<Song>, Problem> {
        let tracks = library::get_tracks(library::TracksQuery::default(), self.backend.db())?;
        Ok(tracks
            .into_iter()
            .map(|t| Song {
                id: t.id,
                title: title(t.title, &t.file_path),
                about: about(&t.artists.join(", "), t.album_name.as_deref().unwrap_or_default()),
                cover: t.album_art_path,
                length_ms: t.duration_ms.unwrap_or(0).max(0) as u64,
            })
            .collect())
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
                // One bad file must not take the controls away.
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(&app, action, &listener)));
                let done = done.unwrap_or_else(|_| Err("Something went wrong in Halo.".into()));
                if let Err(e) = done {
                    listener.problem(e);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

fn act(app: &Backend, action: Action, listener: &Arc<dyn Listener>) -> Result<(), String> {
    let b = || app.clone();
    match action {
        Action::PlaySongs { ids, start } => player::set_queue_and_play(b(), ids, start.into()),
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
        Action::SoundGoesTo { output } => phone::handle(app, PhoneEvent::Route(output.into())),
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
            while let Some(event) = events.blocking_recv() {
                match event {
                    BackendEvent::PlayerState(s) => {
                        let v = view(&s);
                        if !shown.as_ref().is_some_and(|(old, at)| goes_on(old, at.elapsed(), &v)) {
                            shown = Some((v.clone(), Instant::now()));
                            listener.controls(v.clone());
                        }
                        listener.player(v);
                    }
                    BackendEvent::LibraryChanged => listener.library(),
                    BackendEvent::ScanProgress(p) => {
                        listener.scanning((!p.done).then(|| format!("{} of {} songs", p.current, p.total)));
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
        now: s.current_track.as_ref().map(|t| Playing {
            song: t.track_id,
            title: title(t.title.clone(), &t.file_path),
            artist: t.artists.join(", "),
            album: t.album_name.clone().unwrap_or_default(),
            cover: t.album_art_path.clone(),
            length_ms: s.player.duration_ms.unwrap_or(0),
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
    }
}

fn about(artist: &str, album: &str) -> String {
    let parts: Vec<&str> = [artist, album].into_iter().filter(|p| !p.is_empty()).collect();
    parts.join(" · ")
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
        PlayerView { now: None, is_playing, position_ms, speed: 1.0, shuffle: false, repeat: Repeat::Off }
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
        assert_eq!(about("Ilaiyaraaja", ""), "Ilaiyaraaja");
        assert_eq!(about("A", "B"), "A · B");
    }

    #[test]
    fn songs_without_a_title_show_their_file() {
        assert_eq!(title(None, "/m/01 Intro.mp3"), "01 Intro");
        assert_eq!(title(Some(" ".into()), "/m/a.b.flac"), "a.b");
        assert_eq!(title(Some("Roja".into()), "/m/x.mp3"), "Roja");
    }
}
