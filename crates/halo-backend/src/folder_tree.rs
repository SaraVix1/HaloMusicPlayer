//! Your music folders as a tree, with the songs, length and cover of each:
//! for the Folders tab (desktop + phone).

use std::collections::BTreeMap;
use std::sync::Mutex;

use rusqlite::Connection;

use crate::commands::library::{norm_path, FolderTrack};
use crate::commands::ui;

/// What the Folders tab starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The music folders; the rest is inside them.
    Tree,
    /// Every folder that has songs of its own, in one list ([`flat`]).
    Flat,
}

const VIEW: &str = "library.folder_view";

impl View {
    pub fn saved(db: &Mutex<Connection>) -> View {
        match ui::get_pref(VIEW.into(), db) {
            Ok(Some(v)) if v == "flat" => View::Flat,
            _ => View::Tree,
        }
    }

    pub fn save(self, db: &Mutex<Connection>) -> Result<(), String> {
        let v = match self {
            View::Tree => "tree",
            View::Flat => "flat",
        };
        ui::set_pref(VIEW.into(), v.into(), db)
    }
}

/// One folder: totals include every subfolder.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolderNode {
    pub path: String,
    pub name: String,
    pub children: Vec<FolderNode>,
    /// Songs directly in this folder.
    pub direct: usize,
    /// Songs here and below.
    pub songs: usize,
    pub duration_ms: i64,
    /// A cover from a song inside (its own songs first, then subfolders).
    pub art: Option<String>,
}

fn name_of(path: &str) -> String {
    path.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(path).to_string()
}

fn relative_segments(file: &str, folder: &str) -> Vec<String> {
    let f = norm_path(folder);
    let p = norm_path(file);
    let rest = if p.to_lowercase().starts_with(&(f.to_lowercase() + "/")) { p[f.len() + 1..].to_string() } else { p };
    rest.split('/').filter(|s| !s.is_empty()).map(String::from).collect()
}

#[derive(Default)]
struct Build {
    path: String,
    children: BTreeMap<String, Build>,
    tracks: Vec<FolderTrack>,
}

fn finish(b: Build) -> FolderNode {
    let mut children: Vec<FolderNode> = b.children.into_values().map(finish).collect();
    children.sort_by_key(|c| c.name.to_lowercase());
    let mut tracks = b.tracks;
    tracks.sort_by_key(|t| t.file_path.to_lowercase());
    let art = tracks
        .iter()
        .find_map(|t| t.album_art_path.clone().filter(|p| !p.is_empty()))
        .or_else(|| children.iter().find_map(|c| c.art.clone()));
    FolderNode {
        name: name_of(&b.path),
        path: b.path,
        direct: tracks.len(),
        songs: tracks.len() + children.iter().map(|c| c.songs).sum::<usize>(),
        duration_ms: tracks.iter().filter_map(|t| t.duration_ms).sum::<i64>()
            + children.iter().map(|c| c.duration_ms).sum::<i64>(),
        art,
        children,
    }
}

/// The folder tree (one root per music folder) from the flat rows.
pub fn tree(rows: &[FolderTrack]) -> Vec<FolderNode> {
    let mut roots: BTreeMap<i64, Build> = BTreeMap::new();
    let mut order: Vec<i64> = vec![];
    for r in rows {
        let root = roots.entry(r.folder_id).or_insert_with(|| {
            order.push(r.folder_id);
            Build { path: r.folder_path.clone(), ..Build::default() }
        });
        let segs = relative_segments(&r.file_path, &r.folder_path);
        if segs.is_empty() {
            continue;
        }
        let mut node = root;
        for seg in &segs[..segs.len() - 1] {
            let p = format!("{}/{seg}", node.path.trim_end_matches(['/', '\\']));
            node = node.children.entry(seg.clone()).or_insert_with(|| Build { path: p, ..Build::default() });
        }
        node.tracks.push(r.clone());
    }
    order.into_iter().filter_map(|id| roots.remove(&id)).map(finish).collect()
}

/// A folder with songs of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatFolder {
    pub path: String,
    pub name: String,
    /// The folder it is in: several are called "CD 1". Empty for a music folder.
    pub parent: String,
    /// Directly in it.
    pub songs: usize,
    pub art: Option<String>,
}

/// Every folder with songs of its own, by name.
pub fn flat(roots: &[FolderNode]) -> Vec<FlatFolder> {
    fn walk(n: &FolderNode, parent: &str, found: &mut Vec<FlatFolder>) {
        if n.direct > 0 {
            found.push(FlatFolder { path: n.path.clone(), name: n.name.clone(), parent: parent.into(), songs: n.direct, art: n.art.clone() });
        }
        n.children.iter().for_each(|c| walk(c, &n.name, found));
    }
    let mut found = vec![];
    roots.iter().for_each(|r| walk(r, "", &mut found));
    found.sort_by_cached_key(|e| (e.name.to_lowercase(), e.path.to_lowercase()));
    found
}

/// The folder at `path` and the chain of folders above it (root first).
pub fn find<'a>(roots: &'a [FolderNode], path: &str) -> Option<Vec<&'a FolderNode>> {
    let want = norm_path(path);
    fn walk<'a>(n: &'a FolderNode, want: &str, chain: &mut Vec<&'a FolderNode>) -> bool {
        chain.push(n);
        let p = norm_path(&n.path);
        if p == want {
            return true;
        }
        if want.starts_with(&(p + "/")) {
            for c in &n.children {
                if walk(c, want, chain) {
                    return true;
                }
            }
        }
        chain.pop();
        false
    }
    let mut chain = vec![];
    roots.iter().any(|r| walk(r, &want, &mut chain)).then_some(chain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ft(folder_id: i64, root: &str, file: &str, ms: i64, art: Option<&str>) -> FolderTrack {
        FolderTrack {
            id: 0,
            folder_id,
            folder_path: root.into(),
            file_path: file.into(),
            title: None,
            duration_ms: Some(ms),
            album_art_path: art.map(Into::into),
        }
    }

    fn sample() -> Vec<FolderNode> {
        tree(&[
            ft(1, "/m", "/m/b.mp3", 60_000, None),
            ft(1, "/m", "/m/Raja/1980s/x.mp3", 120_000, Some("/art/x.jpg")),
            ft(1, "/m", "/m/Raja/y.mp3", 180_000, None),
            ft(1, "/m", "/m/arr/z.mp3", 60_000, Some("/art/z.jpg")),
        ])
    }

    #[test]
    fn tree_counts_durations_and_covers() {
        let roots = sample();
        assert_eq!(roots.len(), 1);
        let m = &roots[0];
        assert_eq!((m.name.as_str(), m.direct, m.songs, m.duration_ms), ("m", 1, 4, 420_000));
        // Children sorted case-insensitively.
        let names: Vec<&str> = m.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["arr", "Raja"]);
        let raja = &m.children[1];
        assert_eq!((raja.direct, raja.songs, raja.duration_ms), (1, 2, 300_000));
        // No cover of its own: taken from the 1980s subfolder.
        assert_eq!(raja.art.as_deref(), Some("/art/x.jpg"));
        assert_eq!(raja.children[0].path, "/m/Raja/1980s");
        // Root: its own song has no cover, so the first child's ("arr").
        assert_eq!(m.art.as_deref(), Some("/art/z.jpg"));
    }

    #[test]
    fn flat_lists_the_folders_with_songs() {
        let all = flat(&sample());
        let read: Vec<_> = all.iter().map(|e| (e.name.as_str(), e.parent.as_str(), e.songs)).collect();
        assert_eq!(read, [("1980s", "Raja", 1), ("arr", "m", 1), ("m", "", 1), ("Raja", "m", 1)]);
    }

    #[test]
    fn find_returns_the_chain_from_the_root() {
        let roots = sample();
        let chain = find(&roots, "/m/Raja/1980s/").unwrap();
        let names: Vec<&str> = chain.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["m", "Raja", "1980s"]);
        assert!(find(&roots, "/m/Rajax").is_none());
        assert!(find(&roots, "/elsewhere").is_none());
    }
}
