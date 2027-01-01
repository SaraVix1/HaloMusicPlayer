//! "Open with Halo Music": songs another app hands over. They play, but aren't
//! added to the library. Android gives a song's real path, or a copy of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use halo_backend::commands::player;
use halo_backend::open_files::{self, is_playable};
use halo_backend::scanner::copies;
use halo_backend::Backend;

use crate::Listener;

/// One song as Android hands it over.
#[derive(Debug, uniffi::Record)]
pub struct Handed {
    /// The song's own file, when Halo may read it.
    pub path: Option<String>,
    /// Else a copy, at a place from [`copy_place`]. Neither: it couldn't be read.
    pub copy: Option<String>,
    /// What the other app calls it.
    pub name: String,
    /// "audio/mpeg"
    pub kind: String,
}

/// A new file for Android to copy a song to.
pub fn copy_place() -> Result<String, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = copies::place().ok_or("Halo isn’t ready yet.")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = format!("arriving-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    Ok(dir.join(name).to_string_lossy().into_owned())
}

/// Plays them, in their order, and shows the player.
pub fn play(files: Vec<Handed>, app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    let asked = files.len();
    let songs: Vec<PathBuf> = files.into_iter().filter_map(|f| song(f, copies::place())).collect();
    if songs.is_empty() {
        return Err(unplayable(asked, asked));
    }
    let playing = open_files::play_dropped(app, &songs).map_err(|_| unplayable(asked, asked))?;
    listener.show_player(player::get_player_state(app.clone())?.book.is_some());
    if playing < asked {
        listener.done(unplayable(asked - playing, asked));
    }
    Ok(())
}

fn song(f: Handed, copies: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = f.path.map(PathBuf::from) {
        return (is_playable(&path) && path.is_file()).then_some(path);
    }
    copies::keep(Path::new(&f.copy?), &f.name, &f.kind, copies?).ok()?
}

fn unplayable(n: usize, of: usize) -> String {
    match (n, of) {
        (1, 1) => "Halo can’t play this file.".into(),
        (n, of) if n == of => "Halo can’t play these files.".into(),
        (n, _) => format!("Halo can’t play {n} of these files."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_by_path_or_copy() {
        let dir = std::env::temp_dir().join(format!("halo-opened-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str| {
            let f = dir.join(name);
            std::fs::write(&f, name).unwrap();
            f.to_string_lossy().into_owned()
        };
        let handed = |path: Option<String>, copy: Option<String>, name: &str, kind: &str| Handed { path, copy, name: name.into(), kind: kind.into() };
        let own = file("a.mp3");
        assert_eq!(song(handed(Some(own.clone()), None, "a.mp3", ""), None), Some(own.into()));
        assert_eq!(song(handed(Some(file("a.txt")), None, "a.txt", ""), None), None);
        assert_eq!(song(handed(Some("/gone.mp3".into()), None, "gone.mp3", ""), None), None);
        let copy = song(handed(None, Some(file("arriving-1")), "Roja", "audio/mpeg"), Some(&dir)).unwrap();
        assert_eq!(copy.file_name().unwrap(), "Roja.mp3");
        assert_eq!(song(handed(None, Some(file("arriving-2")), "PTT.opus", "audio/ogg"), Some(&dir)), None);
        assert_eq!(song(handed(None, None, "x.mp3", ""), Some(&dir)), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_cannot_be_played() {
        assert_eq!(unplayable(1, 1), "Halo can’t play this file.");
        assert_eq!(unplayable(3, 3), "Halo can’t play these files.");
        assert_eq!(unplayable(1, 3), "Halo can’t play 1 of these files.");
    }
}
