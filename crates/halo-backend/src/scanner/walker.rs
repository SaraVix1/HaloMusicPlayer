use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// The music files under `root`, and whether the walk read everything (`false`
/// when some folder couldn't be read — then absent files prove nothing).
pub fn walk_checked(root: &Path, extensions: &[String]) -> (Vec<PathBuf>, bool) {
    let mut clean = true;
    let files = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(|entry| match entry {
            Ok(e) => Some(e),
            Err(_) => {
                clean = false;
                None
            }
        })
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| {
            let ext = entry
                .path()
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_lowercase())?;
            if extensions.iter().any(|e| e == &ext) {
                Some(entry.into_path())
            } else {
                None
            }
        })
        .collect();
    (files, clean)
}

pub fn walk(root: &Path, extensions: &[String]) -> Vec<PathBuf> {
    walk_checked(root, extensions).0
}
