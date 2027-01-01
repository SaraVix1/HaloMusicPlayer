//! Changing song files. Android guards them and asks the user once for each
//! batch: what is to be done waits here until the answer comes
//! ([`crate::Action::MayWrite`]). A "no" changes nothing.

use std::sync::{Arc, Mutex};

use halo_backend::commands::cover_optimizer as covers;
use halo_backend::commands::tag_editor::{self as te, EditField, Field, TrackChange, Value, WriteResult};
use halo_backend::Backend;

use crate::screens::plural;
use crate::Listener;

/// What came of changing files.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Written {
    /// "Saved 12 files"
    pub text: String,
    /// The save that "Undo" takes back.
    pub undo: Option<i64>,
    /// All that was typed is in the files: the editor can close.
    pub saved: bool,
    /// An album has another name now, and nothing is left under the old one.
    pub moved: Option<Moved>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Moved {
    pub from: String,
    pub to: String,
}

pub(crate) enum Job {
    Save(Vec<TrackChange>),
    Undo(i64, Vec<TrackChange>),
    Shrink(Vec<(i64, String)>),
    Restore(Vec<String>),
}

impl Job {
    fn paths(&self) -> Vec<String> {
        match self {
            Job::Save(c) | Job::Undo(_, c) => c.iter().map(|c| c.file_path.clone()).collect(),
            Job::Shrink(songs) => songs.iter().map(|(_, p)| p.clone()).collect(),
            Job::Restore(paths) => paths.clone(),
        }
    }
}

static WAITING: Mutex<Option<Job>> = Mutex::new(None);

fn waiting() -> std::sync::MutexGuard<'static, Option<Job>> {
    WAITING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Works out what to do, then asks. On a thread of its own, as reading the
/// files of an album takes a moment.
pub(crate) fn ask(listener: &Arc<dyn Listener>, now: &'static str, job: impl FnOnce() -> Result<Job, String> + Send + 'static) -> Result<(), String> {
    let l = Arc::clone(listener);
    aside(listener, now, move || {
        let job = job()?;
        let paths = job.paths();
        if paths.is_empty() {
            return Err("There is nothing to change.".into());
        }
        *waiting() = Some(job);
        l.may_write(paths);
        Ok(())
    })
}

/// Android's answer.
pub(crate) fn answered(yes: bool, app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    // (Nothing waits: Halo was closed meanwhile.)
    let Some(job) = waiting().take() else { return Ok(()) };
    if !yes {
        listener.done("Nothing was changed".into());
        return Ok(());
    }
    let (app, l) = (app.clone(), Arc::clone(listener));
    let now = match job {
        Job::Save(_) => "Saving…",
        Job::Undo(..) => "Putting the old tags back…",
        Job::Shrink(_) => "Shrinking covers…",
        Job::Restore(_) => "Putting the original covers back…",
    };
    aside(listener, now, move || {
        let done = run(job, &app, &l)?;
        l.written(done);
        Ok(())
    })
}

fn run(job: Job, app: &Backend, listener: &Arc<dyn Listener>) -> Result<Written, String> {
    Ok(match job {
        Job::Save(changes) => {
            let results = te::save(app, &changes);
            let (ok, text) = files("Saved", &results);
            let ids: Vec<i64> = changes.iter().map(|c| c.track_id).collect();
            let undo = if ok == 0 { None } else { te::last_batch_for(&*app.db().lock().map_err(|e| e.to_string())?, &ids)?.map(|b| b.batch_id) };
            Written { text, undo, saved: ok == results.len(), moved: moved(app, &changes, false)? }
        }
        Job::Undo(batch, changes) => {
            let (_, text) = files("Restored", &te::undo_batch(app, batch)?);
            Written { text, undo: None, saved: false, moved: moved(app, &changes, true)? }
        }
        Job::Shrink(songs) => {
            let total = songs.len();
            let before = covers::status(app.db())?.saved;
            let (n, failed) = covers::shrink_these(app, &songs, |i| listener.writing(Some(format!("Shrinking {} of {total}", i + 1))))?;
            let gained = covers::status(app.db())?.saved - before;
            let text = match n {
                0 => "No cover was shrunk".into(),
                n => format!("Shrunk {} · {} saved", plural(n as i64, "cover", "covers"), megabytes(gained)),
            };
            let text = with_failed(text, "shrunk", &failed);
            Written { text, undo: None, saved: false, moved: None }
        }
        Job::Restore(_) => {
            let (n, failed) = covers::restore_all(app)?;
            let text = with_failed(format!("Restored {}", plural(n as i64, "cover", "covers")), "restored", &failed);
            Written { text, undo: None, saved: false, moved: None }
        }
    })
}

/// One after the other, as the screen shows `now`.
fn aside(listener: &Arc<dyn Listener>, now: &'static str, work: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<(), String> {
    static ONE: Mutex<()> = Mutex::new(());
    let l = Arc::clone(listener);
    std::thread::Builder::new()
        .name("halo-files".into())
        .spawn(move || {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            l.writing(Some(now.into()));
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            l.writing(None);
            if let Err(e) = done.unwrap_or_else(|_| Err("Something went wrong in Halo.".into())) {
                l.problem(e);
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// How many went well, and that in words.
fn files(what: &str, results: &[WriteResult]) -> (usize, String) {
    let failed: Vec<String> = results
        .iter()
        .filter_map(|r| {
            let name = std::path::Path::new(&r.file_path).file_name().unwrap_or_default().to_string_lossy();
            r.error.as_ref().map(|e| format!("{name}: {}", plain(e)))
        })
        .collect();
    let ok = results.len() - failed.len();
    (ok, with_failed(format!("{what} {}", plural(ok as i64, "file", "files")), "written", &failed))
}

fn with_failed(text: String, what: &str, failed: &[String]) -> String {
    match failed {
        [] => text,
        [one] => format!("{text}. One couldn’t be {what}: {}", plain(one)),
        [first, ..] => format!("{text}. {} couldn’t be {what}. {}", failed.len(), plain(first)),
    }
}

/// Android's refusal, without its code.
pub(crate) fn plain(e: &str) -> String {
    [
        ("Permission denied", "Android doesn’t let Halo change it"),
        ("Operation not permitted", "Android doesn’t let Halo change it"),
        ("No such file", "the file is gone"),
    ]
    .iter()
    .find_map(|(code, words)| e.find(code).map(|at| format!("{}{words}", &e[..at])))
    .unwrap_or_else(|| e.into())
}

/// The album whose songs all went from one name to another. `back`: undone.
fn moved(app: &Backend, changes: &[TrackChange], back: bool) -> Result<Option<Moved>, String> {
    let names = changes.iter().flat_map(|c| &c.changes).find_map(|c| match (c.field, &c.old, &c.new) {
        (EditField::Tag(Field::Album), Value::Text(Some(old)), Value::Text(Some(new))) => Some((old.trim().to_string(), new.trim().to_string())),
        _ => None,
    });
    let Some((old, new)) = names else { return Ok(None) };
    let (from, to) = if back { (new, old) } else { (old, new) };
    let left = te::album_track_ids(&*app.db().lock().map_err(|e| e.to_string())?, &from)?;
    Ok(left.is_empty().then_some(Moved { from, to }))
}

pub(crate) fn megabytes(bytes: i64) -> String {
    match bytes.max(0) as f64 / 1e6 {
        mb if mb < 10.0 => format!("{mb:.1} MB"),
        mb if mb < 1000.0 => format!("{mb:.0} MB"),
        mb => format!("{:.1} GB", mb / 1000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(path: &str, error: Option<&str>) -> WriteResult {
        WriteResult { track_id: 1, file_path: path.into(), error: error.map(Into::into) }
    }

    #[test]
    fn a_result_in_words() {
        assert_eq!(files("Saved", &[result("/m/a.mp3", None)]), (1, "Saved 1 file".into()));
        let some = [result("/m/a.mp3", None), result("/m/b.mp3", Some("Can't write: Permission denied (os error 13)"))];
        assert_eq!(files("Saved", &some), (1, "Saved 1 file. One couldn’t be written: b.mp3: Can't write: Android doesn’t let Halo change it".into()));
        assert_eq!((megabytes(1_240_000), megabytes(120_400_000), megabytes(2_500_000_000)), ("1.2 MB".into(), "120 MB".into(), "2.5 GB".into()));
    }
}
