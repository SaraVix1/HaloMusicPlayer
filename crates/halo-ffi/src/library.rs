//! Settings, Library: the music folders and how songs are read; and Home's
//! question about a folder Halo doesn't know.

use std::path::Path;
use std::sync::Mutex;

use halo_backend::commands::{audiobooks, composer_images, folders, scan, ui};
use halo_backend::folder_tree::View;
use halo_backend::{phone, Backend};

use crate::playlists::Choice;
use crate::screens::plural;

/// A folder of the phone.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Folder {
    pub path: String,
    /// In the phone's storage: "Music/Tamil"
    pub name: String,
    /// "Remove Music/Tamil"
    pub remove: String,
}

pub(crate) fn folder(path: &str) -> Folder {
    let name = phone::folder_name(path);
    Folder { path: path.into(), remove: format!("Remove {name}"), name }
}

#[derive(Debug, uniffi::Record)]
pub struct LibrarySettings {
    pub folders: Vec<Folder>,
    /// What the Folders tab shows.
    pub folder_view: Choice,
    pub folder_view_about: String,
    /// "12 missing songs"; `None`: none are.
    pub missing: Option<String>,
    pub photos: bool,
    /// The characters that separate several names: ",;|:&"
    pub separators: String,
    /// "Between names: , ; | : &"
    pub separators_about: String,
}

pub fn settings(app: &Backend) -> Result<LibrarySettings, String> {
    let separators = scan::get_scan_settings(app.db())?.delimiters;
    let missing = scan::missing_count(app.db())?;
    let view = View::saved(app.db());
    Ok(LibrarySettings {
        folder_view: Choice {
            options: VIEWS.iter().map(|(_, name, _)| name.to_string()).collect(),
            chosen: VIEWS.iter().position(|(v, ..)| *v == view).unwrap_or(0) as u32,
        },
        folder_view_about: VIEWS.iter().find(|(v, ..)| *v == view).map(|(.., about)| about.to_string()).unwrap_or_default(),
        folders: folders::get_folders(app.db())?.iter().map(|f| folder(&f.path)).collect(),
        missing: (missing > 0).then(|| plural(missing, "missing song", "missing songs")),
        photos: composer_images::enabled(app.db()),
        separators_about: spaced(&separators),
        separators,
    })
}

const VIEWS: [(View, &str, &str); 2] = [
    (View::Tree, "Tree", "Folders inside folders, like in a file manager"),
    (View::Flat, "Flat list", "All folders with songs, in one list"),
];

pub fn show_folders(option: u32, app: &Backend) -> Result<(), String> {
    let (view, ..) = VIEWS.get(option as usize).ok_or("No such view")?;
    view.save(app.db())
}

fn spaced(separators: &str) -> String {
    if separators.is_empty() {
        return "None: each tag is one name".into();
    }
    separators.chars().map(String::from).collect::<Vec<_>>().join("  ")
}

/// Folders with songs that could be added, on all storages.
pub fn other_folders(app: &Backend) -> Result<Vec<Folder>, String> {
    let mut taken: Vec<String> = folders::get_folders(app.db())?.into_iter().map(|f| f.path).collect();
    let books = audiobooks::get_settings(app.db())?;
    if books.enabled {
        taken.extend(books.folders);
    }
    Ok(not_in(&taken))
}

/// The folders with songs that are in none of `taken`.
pub(crate) fn not_in(taken: &[String]) -> Vec<Folder> {
    let inside = |f: &Path| taken.iter().any(|c| f.starts_with(c));
    phone::storages().iter().flat_map(|s| phone::audio_folders(s, 3)).filter(|f| !inside(f)).map(|f| folder(&f.to_string_lossy())).collect()
}

/// Its songs leave Halo; the files stay.
pub fn remove(path: &str, app: &Backend) -> Result<(), String> {
    match folders::get_folders(app.db())?.into_iter().find(|f| f.path == path) {
        Some(f) => folders::remove_folder(f.id, app.clone(), app.db()),
        None => Ok(()),
    }
}

/// Deletes what Halo knows of missing songs. What was done, in words.
pub fn clean_up(app: &Backend) -> Result<String, String> {
    let gone = scan::clean_up_missing(app.clone())? as i64;
    let left = scan::missing_count(app.db())?;
    Ok(cleaned(gone, left))
}

fn cleaned(gone: i64, left: i64) -> String {
    let kept = format!("{} kept: in “Up next” or a playlist", plural(left, "song", "songs"));
    match (gone, left) {
        (0, 0) => "No songs are missing".into(),
        (0, _) => kept,
        (_, 0) => format!("Removed {}", plural(gone, "song", "songs")),
        _ => format!("Removed {}, {kept}", plural(gone, "song", "songs")),
    }
}

pub fn turn_photos(on: bool, app: &Backend) -> Result<(), String> {
    ui::set_pref(composer_images::PREF.into(), on.to_string(), app.db())
}

/// Did they change? Then the tags are to be read again.
pub fn set_separators(text: &str, app: &Backend) -> Result<bool, String> {
    let mut s = scan::get_scan_settings(app.db())?;
    let new = separators(text);
    let changed = new != s.delimiters;
    if changed {
        s.delimiters = new;
        scan::set_scan_settings(s, app.db())?;
    }
    Ok(changed)
}

/// Letters, digits and spaces are in names: they separate nothing.
fn separators(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().filter(|c| !c.is_alphanumeric() && !c.is_whitespace()) {
        if !out.contains(c) {
            out.push(c);
        }
    }
    out
}

// ── "Add this folder?" ───────────────────────────────────────────────────────

/// Home asks about it.
#[derive(Debug, uniffi::Record)]
pub struct FolderQuestion {
    pub path: String,
    /// "Add Movies/Songs to your library?"
    pub title: String,
    pub about: String,
}

#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum FolderAnswer {
    Add,
    /// Asks again after a week.
    NotNow,
    Never,
}

/// A song from it was played before Halo was opened this time.
static SINCE_LAST_TIME: Mutex<Option<String>> = Mutex::new(None);

/// Halo was opened: one song played before is now enough to ask.
pub fn opened(app: &Backend) -> Result<(), String> {
    let asked = folders::get_folder_suggestion(true, app.db())?.map(|s| s.folder);
    *SINCE_LAST_TIME.lock().unwrap_or_else(|e| e.into_inner()) = asked;
    Ok(())
}

pub fn question(app: &Backend) -> Result<Option<FolderQuestion>, String> {
    let before = SINCE_LAST_TIME.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let now = match folders::get_folder_suggestion(false, app.db())? {
        Some(s) => Some(s),
        None => folders::get_folder_suggestion(true, app.db())?.filter(|s| Some(&s.folder) == before.as_ref()),
    };
    Ok(now.map(|s| FolderQuestion {
        title: format!("Add {} to your library?", phone::folder_name(&s.folder)),
        about: format!("You played {} from this folder. Songs from outside your library don’t stay in Halo.", plural(s.plays, "song", "songs")),
        path: s.folder,
    }))
}

/// `Add`: the folder is added; its songs are still to be looked for.
pub fn answer(path: String, answer: FolderAnswer, app: &Backend) -> Result<(), String> {
    match answer {
        FolderAnswer::Add => folders::add_folder(path, app.clone(), app.db()).map(|_| ()),
        FolderAnswer::NotNow => folders::snooze_folder_suggestion(path, app.db()),
        FolderAnswer::Never => folders::mute_folder_suggestion(path, app.db()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_marks_separate_names() {
        assert_eq!(separators(", ;, a1&"), ",;&");
        assert_eq!(separators("  "), "");
        assert_eq!(spaced(",;"), ",  ;");
    }

    #[test]
    fn cleaning_up_in_words() {
        assert_eq!(cleaned(12, 0), "Removed 12 songs");
        assert_eq!(cleaned(1, 2), "Removed 1 song, 2 songs kept: in “Up next” or a playlist");
        assert_eq!(cleaned(0, 1), "1 song kept: in “Up next” or a playlist");
    }
}
