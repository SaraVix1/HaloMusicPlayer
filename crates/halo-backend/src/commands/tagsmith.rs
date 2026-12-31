//! Halo Tagsmith, the bigger tag editor of the family: find the installed
//! one, open a folder in it, and read what it changed afterwards.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use rusqlite::Connection;

use crate::commands::updater;
use crate::{busy, scanner, Backend};

/// Its download page.
pub const PAGE: &str = "https://github.com/SaraVix1/HaloTagSmith/releases/latest";

/// The installed Tagsmith, if any.
pub fn find() -> Option<PathBuf> {
    let home = dirs::home_dir();
    if cfg!(windows) {
        // The setup .exe installs for the user, the .msi for everyone.
        return ["LOCALAPPDATA", "ProgramFiles", "ProgramW6432"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|d| PathBuf::from(d).join("Halo Tagsmith").join("halo-tagsmith.exe"))
            .find(|p| p.is_file());
    }
    if cfg!(target_os = "macos") {
        return [Some(PathBuf::from("/Applications")), home.map(|h| h.join("Applications"))]
            .into_iter()
            .flatten()
            .map(|d| d.join("Halo Tagsmith.app/Contents/MacOS/halo-tagsmith"))
            .find(|p| p.is_file());
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let bins: Vec<PathBuf> = std::env::split_paths(&path).chain([PathBuf::from("/usr/bin")]).collect();
    let mut images: Vec<PathBuf> = home.iter().flat_map(|h| [h.join("Applications"), h.join(".local/bin")]).collect();
    // Beside Halo's own AppImage.
    images.extend(std::env::var_os("APPIMAGE").and_then(|a| Path::new(&a).parent().map(Path::to_path_buf)));
    find_in(&bins, &images)
}

/// `halo-tagsmith` in `bins`, else the newest `halo-tagsmith*.AppImage` in `images`.
fn find_in(bins: &[PathBuf], images: &[PathBuf]) -> Option<PathBuf> {
    bins.iter().map(|d| d.join("halo-tagsmith")).find(|p| runs(p)).or_else(|| {
        images
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flatten()
            .flatten()
            .filter(|e| {
                let name = e.file_name().to_string_lossy().to_lowercase();
                name.starts_with("halo-tagsmith") && name.ends_with(".appimage") && runs(&e.path())
            })
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
            .map(|e| e.path())
    })
}

/// A program the user may run.
fn runs(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    p.is_file()
}

/// The folder to open for these files: theirs; for an album in several folders
/// (CD 1, CD 2) the one that holds them all, unless that is a whole library
/// folder: then the one with most of the files.
fn folder_for(files: &[PathBuf], library: &[PathBuf]) -> Option<PathBuf> {
    let mut count: HashMap<&Path, usize> = HashMap::new();
    for dir in files.iter().filter_map(|f| f.parent()) {
        *count.entry(dir).or_default() += 1;
    }
    let most = count.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(d, _)| *d)?;
    if count.len() == 1 {
        return Some(most.to_path_buf());
    }
    let all = most.ancestors().find(|a| count.keys().all(|d| d.starts_with(a)));
    let whole = |a: &Path| library.iter().any(|l| l.starts_with(a)) || a.parent().is_none();
    Some(all.filter(|a| !whole(a)).unwrap_or(most).to_path_buf())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    /// With this folder (`None`: just started).
    Folder(Option<PathBuf>),
    /// It isn't installed: show [`PAGE`].
    NotInstalled,
}

/// Open the folder of these songs in Tagsmith (no songs: just start it).
pub fn open(app: &Backend, track_ids: &[i64]) -> Result<Opened, String> {
    let Some(program) = find() else { return Ok(Opened::NotInstalled) };
    let folder = if track_ids.is_empty() {
        None
    } else {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        let mut st = conn.prepare("SELECT file_path FROM tracks WHERE id = ?1").map_err(|e| e.to_string())?;
        let files: Vec<PathBuf> =
            track_ids.iter().filter_map(|id| st.query_row([id], |r| r.get::<_, String>(0)).ok()).map(PathBuf::from).collect();
        let library: Vec<PathBuf> = scanner::managed_folders(&conn)?.into_iter().map(|f| f.1).collect();
        folder_for(&files, &library)
    };
    if let Some(f) = folder.as_ref().filter(|f| !f.is_dir()) {
        return Err(format!("The folder {} isn't there any more.", f.display()));
    }
    let mut c = Command::new(&program);
    let mut child = updater::as_started(c.args(&folder))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Halo Tagsmith couldn't be started: {e}"))?;
    // Nobody waits for it; this only lets the system forget it once it ends.
    std::thread::spawn(move || child.wait());
    Ok(Opened::Folder(folder))
}

/// Back from Tagsmith: when files in `folder` changed, read them again (a scan
/// of their library folder, which skips the unchanged ones).
pub fn refresh(app: &Backend, folder: &Path) -> Result<bool, String> {
    if busy::is_busy() || !folder.is_dir() {
        return Ok(false);
    }
    let (id, options) = {
        let conn = app.db().lock().map_err(|e| e.to_string())?;
        let root = scanner::managed_folders(&conn)?
            .into_iter()
            .filter(|(_, root)| folder.starts_with(root))
            .max_by_key(|(_, root)| root.components().count());
        // Songs played from outside the library aren't scanned.
        let Some((id, _)) = root else { return Ok(false) };
        let (delimiters, extensions) = scanner::read_scan_options(&conn).map_err(|e| e.to_string())?;
        (id, scanner::ScanOptions { override_metadata: false, delimiters, extensions })
    };
    let files = scanner::walker::walk_checked(folder, &options.extensions).0;
    if !changed(app.db(), folder, &files)? {
        return Ok(false);
    }
    scanner::run_scan_folders(app.clone(), options, Some(&[id]))?;
    Ok(true)
}

/// Do the files in `folder` differ from what the library knows of it?
fn changed(db: &Mutex<Connection>, folder: &Path, files: &[PathBuf]) -> Result<bool, String> {
    let known: HashMap<String, Option<i64>> = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        let mut st = conn
            .prepare("SELECT file_path, CAST(strftime('%s', modified_at) AS INTEGER) FROM tracks WHERE kind IN ('music', 'audiobook')")
            .map_err(|e| e.to_string())?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        rows.filter(|r| r.as_ref().map_or(true, |(p, _)| Path::new(p).starts_with(folder)))
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?
    };
    let time = |p: &Path| {
        let t = p.metadata().ok()?.modified().ok()?;
        Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
    };
    Ok(files.len() != known.len()
        || files.iter().any(|f| match known.get(f.to_string_lossy().as_ref()) {
            None => true,
            Some(old) => old.is_some_and(|o| time(f).is_some_and(|t| t != o)),
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[&str]) -> String {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        folder_for(&files, &["/music".into(), "/books/Long".into()]).unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn the_folder_of_songs() {
        assert_eq!(folder(&["/music/A/1.mp3"]), "/music/A");
        assert_eq!(folder(&["/music/A/1.mp3", "/music/A/2.mp3"]), "/music/A");
        // Discs: the album's folder, not the first disc's.
        assert_eq!(folder(&["/music/A/CD 1/1.mp3", "/music/A/CD 2/1.mp3"]), "/music/A");
        assert_eq!(folder(&["/music/A/1.mp3", "/music/A/Bonus/1.mp3"]), "/music/A");
        // Spread over the library: where most of it is, never the whole library.
        assert_eq!(folder(&["/music/A/1.mp3", "/music/B/1.mp3", "/music/B/2.mp3"]), "/music/B");
        assert_eq!(folder(&["/music/A/1.mp3", "/other/B/1.mp3", "/other/B/2.mp3"]), "/other/B");
        // Songs that lie in the library folder itself: that is their folder.
        assert_eq!(folder(&["/music/1.mp3"]), "/music");
        assert_eq!(folder(&["/books/Long/1.mp3", "/books/Long/2.mp3"]), "/books/Long");
        assert_eq!(folder_for(&[], &[]), None);
    }

    #[cfg(unix)]
    #[test]
    fn finds_a_program_that_runs() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("halo-tagsmith-find-{}", std::process::id()));
        let (bin, apps) = (dir.join("bin"), dir.join("apps"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&apps).unwrap();
        let put = |p: &Path, mode| {
            std::fs::write(p, "").unwrap();
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let look = || find_in(std::slice::from_ref(&bin), std::slice::from_ref(&apps));
        assert_eq!(look(), None);
        let image = apps.join("halo-tagsmith_0.1.1_x86_64.AppImage");
        put(&image, 0o644);
        put(&apps.join("Halo_0.1.9.AppImage"), 0o755);
        assert_eq!(look(), None, "downloaded, but not allowed to run");
        put(&image, 0o755);
        assert_eq!(look(), Some(image));
        put(&bin.join("halo-tagsmith"), 0o755);
        assert_eq!(look(), Some(bin.join("halo-tagsmith")), "the installed one first");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn notices_changed_files() {
        let dir = std::env::temp_dir().join(format!("halo-tagsmith-changed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("1.mp3");
        std::fs::write(&file, "x").unwrap();
        let time = file.metadata().unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        let set = |conn: &Connection, t: i64| {
            conn.execute(
                "INSERT OR REPLACE INTO tracks (id, file_path, modified_at) VALUES (1, ?1, datetime(?2, 'unixepoch'))",
                rusqlite::params![file.to_string_lossy(), t],
            )
            .unwrap();
        };
        set(&conn, time);
        let db = Mutex::new(conn);
        let is = |files: &[PathBuf]| changed(&db, &dir, files).unwrap();
        assert!(!is(std::slice::from_ref(&file)));
        assert!(is(&[]), "a file went away");
        assert!(is(&[file.clone(), dir.join("2.mp3")]), "a new file");
        set(&db.lock().unwrap(), time - 5);
        assert!(is(std::slice::from_ref(&file)), "saved since");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
