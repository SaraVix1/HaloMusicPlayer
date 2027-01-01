//! What a phone does to playback: calls, other apps' sound, headphones pulled.
//!
//! The Android app only reports what happened; what Halo does about it is
//! decided here.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::audio::output::{self, Route};
use crate::audio::PlaybackStatus;
use crate::backend::{Backend, BackendEvent};
use crate::commands::{audiobooks, eq, folders, player};

#[derive(Clone, Debug, PartialEq)]
pub enum PhoneEvent {
    /// Another app plays from now on.
    SoundTaken,
    /// Another app needs the sound for a moment (a call, a voice message).
    SoundBorrowed,
    /// The sound is ours again.
    SoundReturned,
    /// Headphones pulled or Bluetooth gone: the speaker would be next.
    Unplugged,
    /// The sound goes elsewhere now.
    Route(Route),
}

/// Paused by [`PhoneEvent::SoundBorrowed`]: go on when the sound is back.
static GO_ON: AtomicBool = AtomicBool::new(false);

/// Whether to pause (`Some(false)`) or play (`Some(true)`), and what to
/// remember for [`PhoneEvent::SoundReturned`].
fn decide(event: &PhoneEvent, playing: bool, go_on: bool) -> (Option<bool>, bool) {
    let pause = playing.then_some(false);
    match event {
        PhoneEvent::SoundBorrowed => (pause, playing || go_on),
        PhoneEvent::SoundTaken | PhoneEvent::Unplugged => (pause, false),
        PhoneEvent::SoundReturned => ((go_on && !playing).then_some(true), false),
        PhoneEvent::Route(_) => (None, go_on),
    }
}

pub fn handle(app: &Backend, event: PhoneEvent) -> Result<(), String> {
    let (play, go_on) = decide(&event, is_playing(app), GO_ON.load(Ordering::Relaxed));
    if let PhoneEvent::Route(route) = event {
        // Its equalizer right away: a change made now is meant for this output.
        let name = route.name.clone();
        output::set_route(route);
        let followed = app.db().lock().ok().and_then(|conn| eq::follow_device(&conn, &name, &app.player().eq_state));
        if let Some(cfg) = followed {
            app.emit(BackendEvent::EqStateChanged(cfg));
        }
    }
    let done = match play {
        Some(on) => set_playing(app, on),
        None => Ok(()),
    };
    GO_ON.store(go_on, Ordering::Relaxed);
    done
}

fn is_playing(app: &Backend) -> bool {
    app.player().snapshot().status == PlaybackStatus::Playing
}

fn set_playing(app: &Backend, on: bool) -> Result<(), String> {
    if is_playing(app) == on {
        return Ok(());
    }
    player::toggle_play_pause(app.clone())
}

/// The user pressed play or pause: an interruption no longer decides.
pub fn play(app: &Backend) -> Result<(), String> {
    GO_ON.store(false, Ordering::Relaxed);
    set_playing(app, true)
}

pub fn pause(app: &Backend) -> Result<(), String> {
    GO_ON.store(false, Ordering::Relaxed);
    set_playing(app, false)
}

/// The usual folders were added (once: removed, they stay away).
const MUSIC_ADDED: &str = "library.phone_folders";

/// The first time: looks for music where it usually is.
pub fn add_usual_folders(app: &Backend) -> Result<(), String> {
    let Some(storage) = storage() else { return Ok(()) };
    if saved(app, MUSIC_ADDED)? {
        return Ok(());
    }
    let mut found = !folders::get_folders(app.db())?.is_empty();
    if !found {
        for path in usual_folders(&storage) {
            folders::add_folder(path, app.clone(), app.db())?;
            found = true;
        }
    }
    if found { save(app, MUSIC_ADDED) } else { Ok(()) }
}

/// Where a phone's music usually is: offered on the first start.
fn usual_folders(storage: &Path) -> Vec<String> {
    ["Music", "Download"]
        .iter()
        .map(|f| storage.join(f))
        .filter(|f| f.is_dir())
        .map(|f| f.to_string_lossy().into_owned())
        .collect()
}

// ── Audiobooks ───────────────────────────────────────────────────────────────

/// The shared storage, once the app may read it.
static STORAGE: Mutex<Option<PathBuf>> = Mutex::new(None);
/// SD cards and the like.
static CARDS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

pub fn set_storage(path: &Path, cards: Vec<PathBuf>) {
    if let (Ok(mut s), Ok(mut c)) = (STORAGE.lock(), CARDS.lock()) {
        *s = Some(path.to_path_buf());
        *c = cards;
    }
}

/// The phone's own storage, then its cards.
pub fn storages() -> Vec<PathBuf> {
    storage().into_iter().chain(CARDS.lock().map(|c| c.clone()).unwrap_or_default()).collect()
}

/// A folder as people know it: "Music/Tamil", "SD card/Music".
pub fn folder_name(path: &str) -> String {
    name_in(path, storage().as_deref(), &CARDS.lock().map(|c| c.clone()).unwrap_or_default())
}

fn name_in(path: &str, storage: Option<&Path>, cards: &[PathBuf]) -> String {
    let inside = |root: &Path| Path::new(path).strip_prefix(root).ok().map(|p| p.to_string_lossy().into_owned());
    if let Some(name) = storage.and_then(inside).filter(|p| !p.is_empty()) {
        return name;
    }
    match cards.iter().find_map(|c| inside(c)) {
        Some(name) if name.is_empty() => "SD card".into(),
        Some(name) => format!("SD card/{name}"),
        None => path.into(),
    }
}

pub fn storage() -> Option<PathBuf> {
    STORAGE.lock().ok()?.clone()
}

/// Android's own folder for books was added (once: removed, it stays away).
const FOLDER_ADDED: &str = "audiobooks.phone_folder";
/// The offer to turn audiobooks on was answered.
const OFFERED: &str = "audiobooks.offered";

fn saved(app: &Backend, key: &str) -> Result<bool, String> {
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    Ok(player::read_string(&conn, key).is_some())
}

fn save(app: &Backend, key: &str) -> Result<(), String> {
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    player::write_string(&conn, key, "1")
}

/// With audiobooks on, Android's "Audiobooks" folder is looked in too. Was it added now?
pub fn add_books_folder(app: &Backend) -> Result<bool, String> {
    let now = audiobooks::get_settings(app.db())?;
    let Some(folder) = storage().map(|s| s.join("Audiobooks")).filter(|f| f.is_dir()) else { return Ok(false) };
    if !now.enabled || saved(app, FOLDER_ADDED)? {
        return Ok(false);
    }
    let mut folders = now.folders;
    folders.push(folder.to_string_lossy().into_owned());
    audiobooks::set_folders(app, folders)?;
    save(app, FOLDER_ADDED)?;
    Ok(true)
}

/// Offer to turn audiobooks on: there are some, and nobody answered yet.
pub fn offer_books(app: &Backend) -> Result<bool, String> {
    if audiobooks::get_settings(app.db())?.enabled || saved(app, OFFERED)? {
        return Ok(false);
    }
    if storage().is_some_and(|s| has_audio(&s.join("Audiobooks"), 3)) {
        return Ok(true);
    }
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    audiobooks::any_books(&conn)
}

pub fn answer_offer(app: &Backend) -> Result<(), String> {
    save(app, OFFERED)
}

fn is_audio(path: &Path) -> bool {
    const KINDS: [&str; 11] = ["mp3", "m4a", "m4b", "flac", "ogg", "opus", "aac", "wav", "wma", "aiff", "aif"];
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The folders in `path` that can hold songs (hidden ones and apps' own can't), by name.
fn folders_in(path: &Path) -> Vec<PathBuf> {
    let Ok(all) = std::fs::read_dir(path) else { return Vec::new() };
    let mut found: Vec<PathBuf> = all
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    found.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    found
}

fn has_audio(path: &Path, deep: usize) -> bool {
    std::fs::read_dir(path).is_ok_and(|all| all.flatten().any(|e| is_audio(&e.path())))
        || (deep > 0 && folders_in(path).iter().any(|f| has_audio(f, deep - 1)))
}

/// The folders under the shared storage with songs in them or below, the outer
/// ones first: to choose where books are. `deep`: levels of folders to offer.
pub fn audio_folders(storage: &Path, deep: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for f in folders_in(storage).into_iter().filter(|f| *f != storage.join("Android")) {
        if has_audio(&f, 4) {
            let below = if deep > 1 { audio_folders(&f, deep - 1) } else { Vec::new() };
            found.push(f);
            found.extend(below);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_have_short_names() {
        let (phone, cards) = (Path::new("/storage/emulated/0"), [PathBuf::from("/storage/1A2B-3C4D")]);
        let name = |p| name_in(p, Some(phone), &cards);
        assert_eq!(name("/storage/emulated/0/Music/Tamil"), "Music/Tamil");
        assert_eq!(name("/storage/1A2B-3C4D/Music"), "SD card/Music");
        assert_eq!(name("/storage/1A2B-3C4D"), "SD card");
        assert_eq!(name("/storage/FFFF/x"), "/storage/FFFF/x");
    }

    #[test]
    fn folders_with_songs_can_hold_books() {
        let root = std::env::temp_dir().join(format!("halo-test-folders-{}", std::process::id()));
        for f in ["Audiobooks/Dune/01.MP3", "Audiobooks/Emma/cd1/a.m4b", "Pictures/x.jpg", "Android/media/y.mp3", ".trash/z.mp3", "Music/s.flac"] {
            let f = root.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        }
        let found = audio_folders(&root, 2);
        let names: Vec<_> = found.iter().map(|f| f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names, ["Audiobooks", "Audiobooks/Dune", "Audiobooks/Emma", "Music"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_call_pauses_and_goes_on() {
        assert_eq!(decide(&PhoneEvent::SoundBorrowed, true, false), (Some(false), true));
        assert_eq!(decide(&PhoneEvent::SoundReturned, false, true), (Some(true), false));
    }

    #[test]
    fn a_call_while_paused_starts_nothing() {
        assert_eq!(decide(&PhoneEvent::SoundBorrowed, false, false), (None, false));
        assert_eq!(decide(&PhoneEvent::SoundReturned, false, false), (None, false));
    }

    #[test]
    fn another_player_or_pulled_headphones_pause_for_good() {
        for e in [PhoneEvent::SoundTaken, PhoneEvent::Unplugged] {
            assert_eq!(decide(&e, true, false), (Some(false), false));
            // Also in the middle of a call.
            assert_eq!(decide(&e, false, true), (None, false));
        }
    }

    #[test]
    fn a_new_route_changes_nothing_else() {
        let r = PhoneEvent::Route(Route { name: "Buds".into(), sample_rate: 48_000 });
        assert_eq!(decide(&r, true, false), (None, false));
        assert_eq!(decide(&r, false, true), (None, true));
    }
}
