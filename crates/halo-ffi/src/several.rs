//! Several songs, picked in a list: what is said of them and done with them.

use std::sync::Mutex;

use halo_backend::commands::{player, stats};
use halo_backend::Backend;
use rusqlite::{Connection, OptionalExtension};

use crate::screens::{plural, span, Group};
use crate::playlists;

type Db = Mutex<Connection>;

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum SeveralAction {
    Play,
    /// In a random order, with shuffle on.
    Shuffle,
    PlayNext,
    Queue,
    AddTo { playlist: i64 },
    /// Into a playlist made for them.
    NewPlaylist { name: String },
    /// The number all of them have already takes it away.
    Stars { stars: u8 },
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct SeveralView {
    /// "3 songs, 12 min"
    pub title: String,
    /// The number all of them have, or 0.
    pub stars: u8,
    /// "Remove 3 songs?"
    pub remove: String,
}

struct Known {
    ms: i64,
    stars: i64,
    missing: bool,
}

/// What the library knows of them; `None`: no longer there.
fn known(songs: &[i64], db: &Db) -> Result<Vec<Option<Known>>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let mut ask = conn.prepare("SELECT COALESCE(duration_ms, 0), COALESCE(rating, 0), kind = 'missing' FROM tracks WHERE id = ?1").map_err(|e| e.to_string())?;
    songs.iter().map(|id| ask.query_row([id], |r| Ok(Known { ms: r.get(0)?, stars: r.get(1)?, missing: r.get(2)? })).optional().map_err(|e| e.to_string())).collect()
}

pub fn view(songs: &[i64], db: &Db) -> Result<SeveralView, String> {
    let known = known(songs, db)?;
    let count = count(songs.len());
    Ok(SeveralView {
        title: format!("{count}, {}", span(known.iter().flatten().map(|k| k.ms).sum())),
        stars: same_stars(&known),
        remove: format!("Remove {count}?"),
    })
}

fn same_stars(known: &[Option<Known>]) -> u8 {
    let mut stars = known.iter().flatten().map(|k| k.stars);
    let first = stars.next().unwrap_or(0);
    if stars.all(|s| s == first) { first.clamp(0, 5) as u8 } else { 0 }
}

fn count(n: usize) -> String {
    plural(n as i64, "song", "songs")
}

/// "Added", "3 songs added": what follows says where.
pub fn added(n: usize) -> String {
    if n == 1 { "Added".into() } else { format!("{} added", count(n)) }
}

/// Those whose files are there, in the same order.
fn playable(songs: Vec<i64>, db: &Db) -> Result<Vec<i64>, String> {
    let known = known(&songs, db)?;
    let there: Vec<i64> = songs.into_iter().zip(known).filter(|(_, k)| k.as_ref().is_some_and(|k| !k.missing)).map(|(id, _)| id).collect();
    if there.is_empty() { Err("The files of these songs are gone.".into()) } else { Ok(there) }
}

/// Returns what to tell, if the screen doesn't show it by itself.
pub fn act(songs: Vec<i64>, act: SeveralAction, app: &Backend) -> Result<Option<String>, String> {
    let b = || app.clone();
    let db = app.db();
    if songs.is_empty() {
        return Ok(None);
    }
    Ok(match act {
        SeveralAction::Play => {
            player::set_queue_and_play(b(), playable(songs, db)?, 0)?;
            None
        }
        SeveralAction::Shuffle => {
            let songs = playable(songs, db)?;
            let start = fastrand::usize(..songs.len()) as i64;
            player::set_shuffle(b(), true)?;
            player::set_queue_and_play(b(), songs, start)?;
            None
        }
        SeveralAction::PlayNext => {
            let songs = playable(songs, db)?;
            let said = if songs.len() == 1 { "Plays next".into() } else { format!("{} play next", count(songs.len())) };
            player::insert_next(b(), songs)?;
            Some(said)
        }
        SeveralAction::Queue => {
            let songs = playable(songs, db)?;
            let said = format!("{} to the queue", added(songs.len()));
            player::add_tracks_to_queue(b(), songs)?;
            Some(said)
        }
        SeveralAction::AddTo { playlist } => Some(playlists::add(playlist, songs, db)?),
        SeveralAction::NewPlaylist { name } => match playlists::create(&name, false, Vec::new(), db)? {
            Group::Playlist { id } => Some(playlists::add(id, songs, db)?),
            _ => None,
        },
        SeveralAction::Stars { stars } => {
            let stars = if same_stars(&known(&songs, db)?) == stars { 0 } else { stars };
            stats::set_ratings(app, &songs, stars.into())?;
            crate::refresh(app);
            let of = count(songs.len());
            Some(if stars == 0 { format!("No stars for {of}") } else { format!("{} for {of}", plural(stars.into(), "star", "stars")) })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Songs 1–5; the file of 3 is gone.
    fn fill(db: &Db) {
        let conn = db.lock().unwrap();
        for id in 1..=5 {
            conn.execute("INSERT INTO tracks (id, file_path, title, duration_ms) VALUES (?1, ?2, ?2, 180000)", rusqlite::params![id, format!("/m/{id}.mp3")]).unwrap();
        }
        conn.execute("UPDATE tracks SET kind = 'missing' WHERE id = 3", []).unwrap();
    }

    fn rows(db: &Db, sql: &str) -> Vec<(i64, i64)> {
        db.lock().unwrap().prepare(sql).unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
    }

    #[test]
    fn what_is_said_of_them() {
        let conn = Connection::open_in_memory().unwrap();
        halo_backend::db::migrations::run(&conn).unwrap();
        let db = Mutex::new(conn);
        fill(&db);
        let v = view(&[4, 1, 4], &db).unwrap();
        assert_eq!((v.title.as_str(), v.remove.as_str(), v.stars), ("3 songs, 9 min", "Remove 3 songs?", 0));
        assert_eq!(view(&[1], &db).unwrap().title, "1 song, 3 min");
        assert_eq!(view(&[99], &db).unwrap().title, "1 song, under 1 min", "one that is no longer there");
        assert_eq!(playable(vec![5, 3, 1, 5, 99], &db), Ok(vec![5, 1, 5]));
        assert!(playable(vec![3], &db).is_err());
        db.lock().unwrap().execute("UPDATE tracks SET rating = 4 WHERE id IN (1, 2)", []).unwrap();
        assert_eq!((view(&[1, 2], &db).unwrap().stars, view(&[1, 2, 4], &db).unwrap().stars), (4, 0));
    }

    #[test]
    fn what_is_done_with_them() {
        let dir = std::env::temp_dir().join(format!("halo-ffi-several-{}", std::process::id()));
        // (No sound card on some test machines.)
        let Ok(app) = Backend::start_with(halo_backend::AppPaths { data_dir: dir.join("d"), cache_dir: dir.join("c") }) else { return };
        fill(app.db());
        let told = |songs: &[i64], a| act(songs.to_vec(), a, &app).unwrap().unwrap_or_default();
        let queue = || rows(app.db(), "SELECT track_id, position FROM queue ORDER BY position");

        assert_eq!(told(&[2, 3, 1], SeveralAction::Queue), "2 songs added to the queue");
        assert_eq!(told(&[5], SeveralAction::Queue), "Added to the queue");
        assert_eq!(queue(), [(2, 0), (1, 1), (5, 2)], "in the list's order, without the missing one");
        // (Nothing plays: at the front.)
        assert_eq!(told(&[4, 5], SeveralAction::PlayNext), "2 songs play next");
        assert_eq!(queue(), [(4, 0), (5, 1), (2, 2), (1, 3), (5, 4)]);

        assert_eq!(told(&[1, 3, 1, 2], SeveralAction::NewPlaylist { name: " Long drive ".into() }), "4 songs added to Long drive");
        let in_list = || rows(app.db(), "SELECT track_id, position FROM playlist_tracks ORDER BY position");
        assert_eq!(in_list(), [(1, 0), (3, 1), (1, 2), (2, 3)]);
        let list = rows(app.db(), "SELECT playlist_id, id FROM playlist_tracks ORDER BY position");
        assert_eq!(told(&[5], SeveralAction::AddTo { playlist: list[0].0 }), "Added to Long drive");
        // The first of the two rows of song 1, and song 3.
        halo_backend::commands::playlists::remove_rows(&[list[1].1, list[0].1, 999], app.db()).unwrap();
        assert_eq!(in_list(), [(1, 0), (2, 1), (5, 2)]);
        assert!(act(vec![1], SeveralAction::NewPlaylist { name: "  ".into() }, &app).is_err());

        assert_eq!(told(&[1, 2], SeveralAction::Stars { stars: 4 }), "4 stars for 2 songs");
        assert_eq!(told(&[1, 2, 5], SeveralAction::Stars { stars: 4 }), "4 stars for 3 songs");
        assert_eq!(told(&[1, 2, 5], SeveralAction::Stars { stars: 4 }), "No stars for 3 songs");
        assert!(rows(app.db(), "SELECT id, rating FROM tracks").iter().all(|(_, r)| *r == 0));
        let _ = std::fs::remove_dir_all(dir);
    }
}
