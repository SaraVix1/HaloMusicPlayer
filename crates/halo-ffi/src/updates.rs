//! Newer versions of Halo Music, from its releases on GitHub: what Home's card
//! and the Updates page show. Looking, downloading and checking are the
//! desktop's (`commands/updater.rs`); Android puts the file in place, after
//! asking (`Updates.kt`). A build for Google Play has none of it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use halo_backend::commands::updater::{self as up, NoteLine, Progress, Update};
use halo_backend::Backend;

use crate::files::megabytes;
use crate::Listener;

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum UpdateAction {
    /// Halo came to the front: look if it is time to.
    Opened,
    CheckNow,
    /// Download it, or install what is downloaded.
    Get,
    Stop,
    /// Not this version.
    Skip,
    SetAuto { on: bool },
    /// What came of installing. (When it worked, Android has ended Halo.)
    Answered { answer: Answer },
}

/// Android's, when it didn't put the new version in place.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum Answer {
    /// The user said no.
    No,
    NoRoom,
    /// This Halo was signed by somebody else.
    OtherKey,
    /// Play Protect or the phone's owner.
    Blocked,
    Failed,
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum NoteKind {
    Heading,
    Item,
    Text,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Note {
    pub kind: NoteKind,
    pub text: String,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct NewVersion {
    /// "Halo Music 0.1.12 is out"
    pub title: String,
    /// "You have 0.1.11. The download is 9.8 MB."
    pub about: String,
    pub notes: Vec<Note>,
    /// Of the download, 0 to 1.
    pub progress: Option<f32>,
    pub progress_text: Option<String>,
    /// "Update", "Install"
    pub button: String,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct UpdatesView {
    pub new: Option<NewVersion>,
    /// "You have the newest version."
    pub said: String,
    pub looking: bool,
    pub problem: Option<String>,
    pub auto: bool,
}

#[derive(Default)]
struct State {
    found: Option<Update>,
    step: Step,
    /// The last look found nothing.
    newest: bool,
    problem: Option<String>,
}

#[derive(Default, Clone)]
enum Step {
    #[default]
    Rest,
    Looking,
    Loading(Arc<Progress>),
    Ready(PathBuf),
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Changes the state, and has it shown.
fn with<T>(listener: &Arc<dyn Listener>, f: impl FnOnce(&mut State) -> T) -> T {
    let out = f(state().get_or_insert_with(State::default));
    listener.updates();
    out
}

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn view(app: &Backend) -> UpdatesView {
    words(state().get_or_insert_with(State::default), up::auto_check(app))
}

fn words(s: &State, auto: bool) -> UpdatesView {
    let progress = match (&s.step, &s.found) {
        (Step::Loading(p), Some(u)) => Some(p.fraction(u).min(1.0)),
        _ => None,
    };
    UpdatesView {
        new: s.found.as_ref().map(|u| NewVersion {
            title: format!("Halo Music {} is out", u.version),
            about: format!("You have {}. The download is {}.", up::THIS, megabytes(u.size() as i64)),
            notes: up::note_lines(&u.notes).into_iter().map(Note::from).collect(),
            progress,
            progress_text: progress.map(|p| format!("Downloading… {:.0}%", (p * 100.0).floor())),
            button: if matches!(s.step, Step::Ready(_)) { "Install" } else { "Update" }.into(),
        }),
        said: match (&s.step, &s.found) {
            (Step::Looking, _) => "Looking for a new version…",
            (_, Some(_)) => "A new version is out.",
            _ if s.newest => "You have the newest version.",
            _ => "New versions come from Halo's page on GitHub.",
        }
        .into(),
        looking: matches!(s.step, Step::Looking),
        problem: s.problem.clone(),
        auto,
    }
}

impl From<NoteLine> for Note {
    fn from(l: NoteLine) -> Self {
        let (kind, text) = match l {
            NoteLine::Heading(t) => (NoteKind::Heading, t),
            NoteLine::Item(t) => (NoteKind::Item, t),
            NoteLine::Text(t) => (NoteKind::Text, t),
        };
        Note { kind, text }
    }
}

pub(crate) fn act(app: &Backend, action: UpdateAction, listener: &Arc<dyn Listener>) -> Result<(), String> {
    match action {
        UpdateAction::Opened => {
            let free = state().as_ref().is_none_or(|s| s.found.is_none() && matches!(s.step, Step::Rest));
            if free {
                let (app, l) = (app.clone(), Arc::clone(listener));
                aside(move || {
                    if let Some(u) = usable(up::look_if_due(&app)) {
                        with(&l, |s| s.found = Some(u));
                    }
                });
            }
        }
        UpdateAction::CheckNow => {
            if start_looking(listener) {
                let l = Arc::clone(listener);
                aside(move || look(&l));
            }
        }
        UpdateAction::Get => {
            let step = state().as_ref().map(|s| s.step.clone()).unwrap_or_default();
            let (app, l) = (app.clone(), Arc::clone(listener));
            match step {
                Step::Ready(file) => aside(move || install(&file, &l)),
                Step::Rest => aside(move || get(&app, &l)),
                Step::Looking | Step::Loading(_) => {}
            }
        }
        UpdateAction::Stop => {
            if let Some(State { step: Step::Loading(p), .. }) = state().as_ref() {
                p.stop();
            }
        }
        UpdateAction::Skip => {
            let found = with(listener, |s| {
                s.problem = None;
                s.step = Step::Rest;
                s.found.take()
            });
            if let Some(u) = found {
                up::skip(app, u.version)?;
            }
        }
        UpdateAction::SetAuto { on } => {
            up::set_auto_check(app, on)?;
            listener.updates();
        }
        UpdateAction::Answered { answer } => with(listener, |s| s.problem = told(answer).map(Into::into)),
    }
    Ok(())
}

fn told(answer: Answer) -> Option<&'static str> {
    match answer {
        Answer::No => None,
        Answer::NoRoom => Some("The phone has too little free space for the new version."),
        Answer::OtherKey => Some("This Halo Music is a test build, so Android can't update it. To get new versions, uninstall it and install the one from Halo's page on GitHub. Its playlists and statistics are lost then."),
        Answer::Blocked => Some("The phone doesn't allow installing the new version."),
        Answer::Failed => Some("Android couldn't install the new version. Try again."),
    }
}

/// A release without an APK is nothing for a phone.
fn usable(found: Option<Update>) -> Option<Update> {
    found.filter(Update::can_install)
}

fn start_looking(listener: &Arc<dyn Listener>) -> bool {
    with(listener, |s| {
        let free = matches!(s.step, Step::Rest);
        if free {
            (s.step, s.problem) = (Step::Looking, None);
        }
        free
    })
}

fn look(listener: &Arc<dyn Listener>) {
    let found = up::look_now().map(usable);
    with(listener, |s| {
        s.step = Step::Rest;
        match found {
            Ok(found) => (s.newest, s.found) = (found.is_none(), found),
            Err(e) => s.problem = Some(e),
        }
    });
}

fn get(app: &Backend, listener: &Arc<dyn Listener>) {
    // Android ends an app that was just allowed to install others: then what was found is forgotten.
    if state().as_ref().is_none_or(|s| s.found.is_none()) {
        if !start_looking(listener) {
            return;
        }
        look(listener);
    }
    let p = Arc::new(Progress::default());
    let Some(u) = with(listener, |s| {
        if !matches!(s.step, Step::Rest) {
            return None;
        }
        let found = s.found.clone()?;
        (s.step, s.problem) = (Step::Loading(Arc::clone(&p)), None);
        Some(found)
    }) else {
        return;
    };
    let (l, own) = (Arc::clone(listener), Arc::downgrade(&p));
    aside(move || {
        while own.strong_count() > 0 {
            l.updates();
            std::thread::sleep(Duration::from_millis(300));
        }
    });
    let done = up::download(app, &u, &p);
    drop(p);
    let file = with(listener, |s| {
        // ("Not this version" in the meantime.)
        if s.found.as_ref() != Some(&u) {
            s.step = Step::Rest;
            return None;
        }
        let (step, problem) = match done {
            Ok(Some(file)) => (Step::Ready(file), None),
            Ok(None) => (Step::Rest, None),
            Err(e) => (Step::Rest, Some(e)),
        };
        (s.step, s.problem) = (step, problem);
        if let Step::Ready(file) = &s.step { Some(file.clone()) } else { None }
    });
    if let Some(file) = file {
        install(&file, listener);
    }
}

/// Android ends Halo for it: not in the middle of a scan or of writing tags.
fn install(file: &std::path::Path, listener: &Arc<dyn Listener>) {
    while halo_backend::busy::is_busy() {
        std::thread::sleep(Duration::from_millis(200));
    }
    // (Android emptied the cache.)
    if !file.exists() {
        return with(listener, |s| (s.step, s.problem) = (Step::Rest, Some("The download is gone. Try again.".into())));
    }
    with(listener, |s| s.problem = None);
    listener.install(file.to_string_lossy().into_owned());
}

fn aside(f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("halo-update".into()).spawn(f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_where_it_is() {
        let mut s = State::default();
        let v = words(&s, true);
        assert!(v.new.is_none() && v.auto && !v.looking);
        assert!(v.said.contains("GitHub"), "nobody has looked yet");
        s.step = Step::Looking;
        assert!(words(&s, true).looking);
        (s.step, s.newest) = (Step::Rest, true);
        assert_eq!(words(&s, false).said, "You have the newest version.");
    }

    #[test]
    fn a_no_is_no_problem() {
        assert_eq!(told(Answer::No), None);
        assert!([Answer::NoRoom, Answer::OtherKey, Answer::Blocked, Answer::Failed].iter().all(|a| told(*a).is_some()));
    }

    #[test]
    fn a_new_version_in_words() {
        let release = r####"{"tag_name": "v99.0.0", "draft": false, "prerelease": false, "html_url": "x", "body": "### New\n- **Widgets**",
            "assets": [{"name": "Halo_99.0.0_arm64.apk", "state": "uploaded", "size": 9800000, "browser_download_url": "https://x/a.apk", "digest": "sha256:DIGEST"}]}"####
            .replace("DIGEST", &"a".repeat(64));
        let mut s = State { found: up::phone_update(&release, "aarch64"), ..State::default() };
        let v = words(&s, true).new.unwrap();
        assert_eq!((v.title.as_str(), v.button.as_str(), v.progress), ("Halo Music 99.0.0 is out", "Update", None));
        assert_eq!(v.about, format!("You have {}. The download is 9.8 MB.", up::THIS));
        assert_eq!(v.notes[1], Note { kind: NoteKind::Item, text: "Widgets".into() });
        s.step = Step::Loading(Arc::default());
        assert_eq!(words(&s, true).new.unwrap().progress_text.as_deref(), Some("Downloading… 0%"));
        s.step = Step::Ready("x.apk".into());
        assert_eq!(words(&s, true).new.unwrap().button, "Install");
        assert_eq!(usable(up::phone_update(&release, "arm")), None, "no APK for it");
    }
}
