//! Signing in to Last.fm: in the browser, while Halo asks every few seconds
//! whether the user has allowed it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use halo_backend::commands::lastfm::{self, LastFmState, LastFmStatus};
use halo_backend::Backend;

use crate::Listener;

const ASK_EVERY: Duration = Duration::from_secs(3);
const ASK_FOR: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Debug, PartialEq)]
enum SignIn {
    No,
    Opening,
    Waiting { link: String },
    TimedOut,
}

/// How the sign-in stands; the number counts them, so that an old one ends.
static SIGN_IN: Mutex<(u32, SignIn)> = Mutex::new((0, SignIn::No));

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum LastfmStep {
    /// Offer to connect.
    Off,
    /// Wait for the user in the browser: offer to open it again, or to cancel.
    Waiting,
    /// Offer to log out.
    Connected,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct LastfmView {
    /// This build can use Last.fm.
    pub available: bool,
    pub step: LastfmStep,
    pub title: String,
    pub about: String,
    /// On its way to the browser: nothing to tap.
    pub busy: bool,
    pub link: Option<String>,
}

fn show(status: &LastFmStatus, sign_in: &SignIn) -> LastfmView {
    let view = |step, title: &str, about: &str| LastfmView {
        available: status.configured,
        step,
        title: title.into(),
        about: about.into(),
        busy: *sign_in == SignIn::Opening,
        link: None,
    };
    if status.connected {
        let who = status.username.as_deref().unwrap_or("you");
        return view(LastfmStep::Connected, &format!("Connected as {who}"), "The songs you play go to your Last.fm profile. Songs played offline are sent later.");
    }
    match sign_in {
        SignIn::Waiting { link } => LastfmView {
            link: Some(link.clone()),
            ..view(LastfmStep::Waiting, "Waiting for Last.fm…", "Tap “Yes, allow access” on the page in your browser, then come back. Halo connects by itself.")
        },
        SignIn::TimedOut => view(LastfmStep::Off, "Not connected", "Halo stopped waiting for Last.fm. Connect again to retry."),
        SignIn::No | SignIn::Opening => {
            view(LastfmStep::Off, "Not connected", "Keeps a list of the songs you play on your Last.fm profile. Opens Last.fm in your browser; your password stays with Last.fm.")
        }
    }
}

pub fn view(app: &Backend) -> LastfmView {
    show(&status(app), &SIGN_IN.lock().unwrap().1)
}

fn status(app: &Backend) -> LastFmStatus {
    lastfm::lastfm_get_status(app.state::<LastFmState>())
}

/// The song whose heart is known, for the widgets: they ask often.
static HEART: Mutex<Option<(i64, bool)>> = Mutex::new(None);

fn known(song: i64) -> Option<bool> {
    HEART.lock().unwrap().filter(|(id, _)| *id == song).map(|(_, on)| on)
}

/// `None`: there is no heart to show.
pub fn loved(song: i64, app: &Backend) -> Option<bool> {
    // (Last.fm can't be reached: as if it weren't loved.)
    let on = status(app).connected.then(|| lastfm::lastfm_is_loved(app.clone(), app.state::<LastFmState>(), song).unwrap_or(false))?;
    *HEART.lock().unwrap() = Some((song, on));
    Some(on)
}

/// As [`loved`], without waiting: not loved until Last.fm has answered
/// ([`Listener::widgets`]).
pub fn loved_later(song: i64, app: &Backend, listener: &Arc<dyn Listener>) -> Option<bool> {
    if !status(app).connected {
        return None;
    }
    if let Some(on) = known(song) {
        return Some(on);
    }
    *HEART.lock().unwrap() = Some((song, false));
    let (app, listener) = (app.clone(), Arc::clone(listener));
    let _ = std::thread::Builder::new().name("halo-heart".into()).spawn(move || {
        if loved(song, &app) == Some(true) {
            listener.widgets(false);
        }
    });
    Some(false)
}

/// The other way round than it is.
pub fn love_or_not(song: i64, app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    aside(app, listener, move |app, _| {
        let on = !known(song).or_else(|| loved(song, app)).unwrap_or(false);
        set_love(song, on, app)
    })
}

fn set_love(song: i64, on: bool, app: &Backend) -> Result<(), String> {
    lastfm::lastfm_love(app.clone(), app.state::<LastFmState>(), song, on)?;
    *HEART.lock().unwrap() = Some((song, on));
    Ok(())
}

/// Everything here asks Last.fm: on a thread of its own.
fn aside(app: &Backend, listener: &Arc<dyn Listener>, what: impl FnOnce(&Backend, &Arc<dyn Listener>) -> Result<(), String> + Send + 'static) -> Result<(), String> {
    let (app, listener) = (app.clone(), Arc::clone(listener));
    std::thread::Builder::new()
        .name("halo-lastfm".into())
        .spawn(move || {
            if let Err(e) = what(&app, &listener) {
                listener.problem(e);
            }
            listener.lastfm();
            listener.widgets(false);
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn love(song: i64, on: bool, app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    aside(app, listener, move |app, _| set_love(song, on, app))
}

/// A step of sign-in `n`; false: that one is over.
fn step(n: u32, to: SignIn) -> bool {
    let mut now = SIGN_IN.lock().unwrap();
    if now.0 == n {
        now.1 = to;
    }
    now.0 == n
}

fn new_sign_in(to: SignIn) -> u32 {
    let mut now = SIGN_IN.lock().unwrap();
    *now = (now.0 + 1, to);
    now.0
}

pub fn connect(app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    let n = new_sign_in(SignIn::Opening);
    listener.lastfm();
    aside(app, listener, move |app, listener| {
        let link = lastfm::lastfm_start_auth(app.state::<LastFmState>()).inspect_err(|_| {
            step(n, SignIn::No);
        })?;
        if !step(n, SignIn::Waiting { link: link.clone() }) {
            return Ok(());
        }
        listener.lastfm();
        listener.browse(link);
        let allowed = wait(ASK_EVERY, ASK_FOR, || SIGN_IN.lock().unwrap().0 == n, || {
            lastfm::lastfm_complete_auth(app.clone(), app.state::<LastFmState>()).ok()
        });
        match allowed {
            Some(name) => {
                step(n, SignIn::No);
                listener.done(format!("Connected to Last.fm as {name}"));
            }
            None => {
                step(n, SignIn::TimedOut);
            }
        }
        Ok(())
    })
}

/// Asks until there is an answer, the time is up or nobody waits any more. Asks
/// once more at the end: Android stops Halo while the browser is in front.
fn wait(every: Duration, how_long: Duration, wanted: impl Fn() -> bool, mut ask: impl FnMut() -> Option<String>) -> Option<String> {
    let start = Instant::now();
    loop {
        std::thread::sleep(every);
        if !wanted() {
            return None;
        }
        let over = start.elapsed() >= how_long;
        if let Some(name) = ask() {
            return Some(name);
        }
        if over {
            return None;
        }
    }
}

/// Also cancels a sign-in.
pub fn log_out(app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    new_sign_in(SignIn::No);
    let done = lastfm::lastfm_logout(app.clone(), app.state::<LastFmState>());
    listener.lastfm();
    listener.widgets(false);
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn what_each_step_offers() {
        let off = LastFmStatus { connected: false, username: None, pending: false, configured: true };
        let on = LastFmStatus { connected: true, username: Some("ann".into()), ..off.clone() };
        assert_eq!(show(&off, &SignIn::No).step, LastfmStep::Off);
        assert!(show(&off, &SignIn::Opening).busy);
        let waiting = show(&off, &SignIn::Waiting { link: "https://x".into() });
        assert_eq!((waiting.step, waiting.link.as_deref()), (LastfmStep::Waiting, Some("https://x")));
        let late = show(&off, &SignIn::TimedOut);
        assert!(late.step == LastfmStep::Off && late.about.contains("stopped waiting"));
        assert_eq!(show(&on, &SignIn::No).title, "Connected as ann");
    }

    #[test]
    fn waits_for_the_answer_but_not_for_ever() {
        let mut asked = 0;
        let third = wait(MS, 1000 * MS, || true, || { asked += 1; (asked == 3).then(|| "ann".into()) });
        assert_eq!((third.as_deref(), asked), (Some("ann"), 3));
        assert_eq!(wait(MS, 5 * MS, || true, || None), None);
        assert_eq!(wait(MS, 1000 * MS, || false, || Some("late".into())), None, "cancelled");
        // Halo was stopped until long after: the answer still counts.
        assert_eq!(wait(5 * MS, MS, || true, || Some("ann".into())).as_deref(), Some("ann"));
    }
}
