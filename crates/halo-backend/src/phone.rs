//! What a phone does to playback: calls, other apps' sound, headphones pulled.
//!
//! The Android app only reports what happened; what Halo does about it is
//! decided here.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::audio::output::{self, Route};
use crate::audio::PlaybackStatus;
use crate::backend::{Backend, BackendEvent};
use crate::commands::{eq, player};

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

/// Where a phone's music usually is: offered on the first start.
pub fn usual_folders(storage: &Path) -> Vec<String> {
    ["Music", "Download"]
        .iter()
        .map(|f| storage.join(f))
        .filter(|f| f.is_dir())
        .map(|f| f.to_string_lossy().into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
