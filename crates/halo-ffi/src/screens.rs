//! What the phone's screens show: texts, order and choices, ready to draw.

use std::sync::Mutex;

use halo_backend::commands::library::{self, Album, Track, TracksQuery};
use halo_backend::commands::player::{self, QueueTrack};
use halo_backend::commands::playlists::PlaylistTrack;
use halo_backend::commands::smart_playlists::SmartTrack;
use halo_backend::commands::{playlists as lists, search, sessions, smart_playlists as smart};
use halo_backend::library_sort::{self as sort, LibraryTab};
use halo_backend::{phone, platform, Backend};
use rusqlite::Connection;

use crate::playlists::{self, Empty, PlaylistView};
use crate::{clock, title};

type Db = Mutex<Connection>;

/// Albums in a row on Home.
const SHELF: usize = 12;

/// Songs that belong together.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Group {
    All,
    Album { name: String },
    Artist { name: String },
    Genre { name: String },
    RecentlyPlayed,
    MostPlayed,
    RecentlyAdded,
    Playlist { id: i64 },
    Smart { id: i64 },
}

/// Kinds of search results.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Kind {
    Songs,
    Albums,
    Artists,
    Playlists,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Tab {
    Songs,
    Albums,
    Artists,
    Genres,
}

impl From<Tab> for LibraryTab {
    fn from(t: Tab) -> Self {
        match t {
            Tab::Songs => LibraryTab::Songs,
            Tab::Albums => LibraryTab::Albums,
            Tab::Artists => LibraryTab::Artists,
            Tab::Genres => LibraryTab::Genres,
        }
    }
}

#[derive(Debug, uniffi::Record)]
pub struct Song {
    pub id: i64,
    /// This row: for playing from it, moving and removing it. A playlist can
    /// hold a song twice.
    pub key: i64,
    pub title: String,
    pub about: String,
    pub cover: Option<String>,
    pub length: String,
    pub stars: u8,
    /// "4 of 5 stars"
    pub stars_text: String,
    /// Its place on the album, in an album's list.
    pub number: Option<String>,
    /// "More for Low Tide"
    pub more: String,
    /// "Drag to move Low Tide"
    pub drag: String,
    /// Its file is gone.
    pub missing: bool,
}

#[derive(Debug, uniffi::Record)]
pub struct SortView {
    pub options: Vec<String>,
    pub chosen: u32,
    pub descending: bool,
    /// "Descending"
    pub direction: String,
}

#[derive(Debug, uniffi::Record)]
pub struct SongList {
    pub title: String,
    pub about: String,
    pub cover: Option<String>,
    pub songs: Vec<Song>,
    /// `None`: this list has its own order.
    pub sort: Option<SortView>,
    /// Shown when there are no songs.
    pub empty: Empty,
    pub playlist: Option<PlaylistView>,
}

/// An album, artist or genre.
#[derive(Debug, uniffi::Record)]
pub struct Tile {
    pub list: Group,
    pub title: String,
    pub about: String,
    pub cover: Option<String>,
}

#[derive(Debug, uniffi::Record)]
pub struct TileList {
    pub about: String,
    pub tiles: Vec<Tile>,
    pub sort: SortView,
}

#[derive(Debug, uniffi::Record)]
pub struct Shelf {
    pub title: String,
    /// "See all" opens it.
    pub all: Group,
    pub tiles: Vec<Tile>,
}

/// The song to go on with.
#[derive(Debug, uniffi::Record)]
pub struct Resume {
    pub title: String,
    pub about: String,
    pub cover: Option<String>,
}

#[derive(Debug, uniffi::Record)]
pub struct HomeView {
    pub greeting: String,
    pub resume: Option<Resume>,
    pub shelves: Vec<Shelf>,
    /// No songs at all yet.
    pub empty: bool,
    /// There are audiobooks among them: offer Halo Books.
    pub offer_books: bool,
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum Found {
    Song { id: i64 },
    Songs { list: Group },
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Hit {
    pub found: Found,
    pub title: String,
    pub about: String,
    pub cover: Option<String>,
    /// "More for Low Tide", "Play Low Tide"
    pub more: String,
    pub play: String,
}

#[derive(Debug, uniffi::Record)]
pub struct SearchView {
    pub top: Option<Hit>,
    pub more: Vec<Hit>,
    /// "More matches"
    pub more_title: String,
}

#[derive(Debug, uniffi::Record)]
pub struct Queued {
    /// For removing it; the same song can wait twice.
    pub entry: i64,
    pub song: i64,
    pub title: String,
    pub about: String,
    pub cover: Option<String>,
    /// "Remove Low Tide", "Drag to move Low Tide"
    pub remove: String,
    pub drag: String,
}

#[derive(Debug, uniffi::Record)]
pub struct UpNext {
    /// "7 songs, 30 min left"
    pub about: String,
    /// The next song's title, or "Nothing".
    pub first: String,
    pub songs: Vec<Queued>,
}

/// What a song's menu shows.
#[derive(Debug, uniffi::Record)]
pub struct SongMenu {
    pub id: i64,
    pub title: String,
    pub about: String,
    pub cover: Option<String>,
    pub stars: u8,
    pub album: Option<String>,
    pub artists: Vec<String>,
}

pub fn home(app: &Backend) -> Result<HomeView, String> {
    let shelves = library::get_home_shelves(SHELF, app.db())?;
    let resume = sessions::get_sessions(app)?.music.map(|m| Resume {
        title: title(m.title, &m.file_path),
        about: people(&m.artists),
        cover: m.album_art_path,
    });
    let shelf = |title: &str, all, albums: Vec<Album>| Shelf {
        title: title.into(),
        all,
        tiles: albums.into_iter().map(album_tile).collect(),
    };
    Ok(HomeView {
        greeting: platform::greeting(platform::local_hour()).into(),
        resume,
        empty: shelves.library_tracks == 0,
        offer_books: phone::offer_books(app)?,
        shelves: [
            shelf("Recently played", Group::RecentlyPlayed, shelves.recently_played),
            shelf("Most played", Group::MostPlayed, shelves.most_played),
            shelf("Recently added", Group::RecentlyAdded, shelves.recently_added),
        ]
        .into_iter()
        .filter(|s| !s.tiles.is_empty())
        .collect(),
    })
}

/// What the lists need of a song, wherever it was read from.
struct Entry {
    key: i64,
    id: i64,
    title: String,
    album: Option<String>,
    artists: Vec<String>,
    cover: Option<String>,
    ms: Option<i64>,
    stars: u8,
    number: Option<i64>,
    missing: bool,
}

impl From<Track> for Entry {
    fn from(t: Track) -> Self {
        Self {
            key: t.id,
            id: t.id,
            title: title(t.title, &t.file_path),
            album: t.album_name,
            artists: t.artists,
            cover: t.album_art_path,
            ms: t.duration_ms,
            stars: t.rating.clamp(0, 5) as u8,
            number: t.track_number.filter(|n| *n > 0),
            missing: false,
        }
    }
}

impl From<SmartTrack> for Entry {
    fn from(t: SmartTrack) -> Self {
        Self {
            key: t.id,
            id: t.id,
            title: title(t.title, &t.file_path),
            album: t.album_name,
            artists: t.artists,
            cover: t.album_art_path,
            ms: t.duration_ms,
            stars: t.rating.clamp(0, 5) as u8,
            number: None,
            missing: false,
        }
    }
}

impl From<PlaylistTrack> for Entry {
    fn from(t: PlaylistTrack) -> Self {
        Self {
            key: t.playlist_track_id,
            id: t.track_id,
            title: title(t.title, &t.file_path),
            album: t.album_name,
            artists: t.artists,
            cover: t.album_art_path,
            ms: t.duration_ms,
            stars: 0,
            number: None,
            missing: t.missing,
        }
    }
}

/// The songs of `list`, in the order they are shown and played.
fn entries(list: &Group, app: &Backend) -> Result<Vec<Entry>, String> {
    let tracks = match list {
        Group::Playlist { id } => return Ok(lists::get_playlist(*id, app.db())?.1.into_iter().map(Entry::from).collect()),
        Group::Smart { id } => return Ok(smart::get_smart_playlist_tracks(app.db(), *id)?.into_iter().map(Entry::from).collect()),
        _ => tracks(list, app)?,
    };
    Ok(tracks.into_iter().map(Entry::from).collect())
}

fn tracks(list: &Group, app: &Backend) -> Result<Vec<Track>, String> {
    let db = app.db();
    let in_order = |by: &str, direction: &str| (Some(by.to_string()), Some(direction.to_string()));
    let ask = |mut q: TracksQuery, (by, direction): (Option<String>, Option<String>)| {
        (q.sort, q.direction) = (by, direction);
        library::get_tracks(q, db)
    };
    let all = TracksQuery::default;
    match list {
        Group::All => {
            let s = sort::saved(LibraryTab::Songs, app).unwrap_or(sort::default_for(LibraryTab::Songs));
            library::get_tracks(sort::apply_to_query(&all(), s), db)
        }
        Group::Album { name } => ask(TracksQuery { album: Some(name.clone()), ..all() }, in_order("track_number", "asc")),
        Group::Artist { name } => ask(TracksQuery { artist: Some(name.clone()), ..all() }, in_order("title", "asc")),
        Group::Genre { name } => ask(TracksQuery { genre: Some(name.clone()), ..all() }, in_order("title", "asc")),
        Group::RecentlyAdded => ask(all(), in_order("added_at", "desc")),
        Group::RecentlyPlayed => library::get_recently_played(db),
        Group::MostPlayed => library::get_most_played(db),
        Group::Playlist { .. } | Group::Smart { .. } => Err("Playlists have their own songs.".into()),
    }
}

/// The ids to play, and where to start: at the row `from`, or at any when `shuffle`.
pub fn to_play(list: &Group, from: Option<i64>, shuffle: bool, app: &Backend) -> Result<(Vec<i64>, i64), String> {
    start_at(entries(list, app)?, from, shuffle)
}

fn start_at(entries: Vec<Entry>, from: Option<i64>, shuffle: bool) -> Result<(Vec<i64>, i64), String> {
    let there: Vec<Entry> = entries.into_iter().filter(|e| !e.missing).collect();
    if there.is_empty() {
        return Err("There are no songs to play here.".into());
    }
    let start = match from {
        Some(key) => there.iter().position(|e| e.key == key).ok_or(player::SONG_GONE)?,
        None if shuffle => fastrand::usize(..there.len()),
        None => 0,
    };
    Ok((there.iter().map(|e| e.id).collect(), start as i64))
}

pub fn songs(list: &Group, app: &Backend) -> Result<SongList, String> {
    let found = entries(list, app)?;
    let count = plural(found.len() as i64, "song", "songs");
    let time = span(found.iter().filter_map(|t| t.ms).sum());
    let mut playlist = None;
    let (title, about, cover) = match list {
        Group::Album { name } => {
            let album = library::get_albums(app.db())?.into_iter().find(|a| a.name == *name);
            let year = album.as_ref().and_then(|a| a.year).filter(|y| *y > 0).map(|y| y.to_string());
            let by = album.as_ref().map(|a| people(&a.album_artists)).filter(|p| !p.is_empty());
            let by = by.or_else(|| found.first().map(|t| people(&t.artists)));
            let parts: Vec<String> = [by, year, Some(count), Some(time)].into_iter().flatten().filter(|p| !p.is_empty()).collect();
            (name.clone(), parts.join(", "), album.and_then(|a| a.album_art_path))
        }
        Group::Artist { name } | Group::Genre { name } => {
            let cover = found.iter().find_map(|t| t.cover.clone());
            (name.clone(), format!("{count}, {time}"), cover)
        }
        Group::All => ("Songs".into(), count, None),
        Group::RecentlyPlayed => ("Recently played".into(), count, None),
        Group::MostPlayed => ("Most played".into(), count, None),
        Group::RecentlyAdded => ("Recently added".into(), count, None),
        Group::Playlist { id } => {
            let (p, tracks) = lists::get_playlist(*id, app.db())?;
            playlist = Some(playlists::manual_page(*id, &p.name, &tracks));
            (p.name, playlists::size(found.len(), found.iter().filter_map(|t| t.ms).sum()), None)
        }
        Group::Smart { id } => {
            let (p, _) = smart::get_smart_playlist(app.db(), *id)?;
            playlist = Some(playlists::smart_page(*id, &p.name));
            let about = halo_backend::smart_rules::subtitle(&p.name, &p.match_mode);
            // (Without songs the page says so itself.)
            let about = if found.is_empty() { about } else { format!("{about}, {count}, {time}") };
            (p.name, about, None)
        }
    };
    let sort = (*list == Group::All).then(|| sort_view(Tab::Songs, app));
    Ok(SongList { title, about, cover, sort, playlist, empty: playlists::empty(list), songs: found.into_iter().map(|t| song(t, list)).collect() })
}

fn song(t: Entry, list: &Group) -> Song {
    let artists = people(&t.artists);
    Song {
        id: t.id,
        key: t.key,
        about: match list {
            _ if t.missing => format!("File missing, {artists}"),
            Group::Artist { .. } => t.album.unwrap_or_default(),
            _ => artists,
        },
        cover: t.cover,
        length: t.ms.filter(|ms| *ms > 0).map(|ms| clock(ms as u64)).unwrap_or_default(),
        stars: t.stars,
        stars_text: format!("{} of 5 stars", t.stars),
        number: matches!(list, Group::Album { .. }).then(|| t.number.map(|n| n.to_string()).unwrap_or_default()),
        more: more(&t.title),
        drag: drag(&t.title),
        missing: t.missing,
        title: t.title,
    }
}

pub(crate) fn more(title: &str) -> String {
    format!("More for {title}")
}

fn drag(title: &str) -> String {
    format!("Drag to move {title}")
}

/// Albums, artists or genres (songs come from [`songs`]).
pub fn tiles(tab: Tab, app: &Backend) -> Result<TileList, String> {
    let db: &Db = app.db();
    let by = sort::saved(tab.into(), app).unwrap_or(sort::default_for(tab.into()));
    let count = |n: i64| plural(n, "song", "songs");
    let (about, tiles) = match tab {
        Tab::Songs => return Err("Songs are not tiles.".into()),
        Tab::Albums => {
            let mut all = library::get_albums(db)?;
            sort::albums(&mut all, by);
            (plural(all.len() as i64, "album", "albums"), all.into_iter().map(album_tile).collect())
        }
        Tab::Artists => {
            let mut all = library::get_artists(db)?;
            sort::named(&mut all, by);
            let about = plural(all.len() as i64, "artist", "artists");
            let tile = |a: library::Artist| Tile {
                list: Group::Artist { name: a.name.clone() },
                title: a.name,
                about: count(a.track_count),
                cover: a.album_art_path,
            };
            (about, all.into_iter().map(tile).collect())
        }
        Tab::Genres => {
            let mut all = library::get_genres(db)?;
            sort::named(&mut all, by);
            let about = plural(all.len() as i64, "genre", "genres");
            let tile = |g: library::Genre| Tile {
                list: Group::Genre { name: g.name.clone() },
                title: g.name,
                about: count(g.track_count),
                cover: None,
            };
            (about, all.into_iter().map(tile).collect())
        }
    };
    Ok(TileList { about, tiles, sort: sort_view(tab, app) })
}

fn album_tile(a: Album) -> Tile {
    Tile { list: Group::Album { name: a.name.clone() }, title: a.name, about: people(&a.album_artists), cover: a.album_art_path }
}

fn sort_view(tab: Tab, app: &Backend) -> SortView {
    let tab = tab.into();
    let now = sort::saved(tab, app).unwrap_or(sort::default_for(tab));
    let options = sort::options(tab);
    SortView {
        options: options.iter().map(|(_, l)| l.to_string()).collect(),
        chosen: options.iter().position(|(by, _)| *by == now.by).unwrap_or(0) as u32,
        descending: now.desc,
        direction: if now.desc { "Descending" } else { "Ascending" }.into(),
    }
}

/// The `option` was picked: again turns the order round.
pub fn set_sort(tab: Tab, option: u32, app: &Backend) -> Result<(), String> {
    let tab = tab.into();
    let now = sort::saved(tab, app).unwrap_or(sort::default_for(tab));
    let (by, _) = sort::options(tab).get(option as usize).ok_or("No such order")?;
    sort::save(tab, now.pick(*by), app)
}

/// `only`: one kind of result.
pub fn find(text: String, only: Option<Kind>, db: &Db) -> Result<SearchView, String> {
    let found = search::search_library(text, db)?;
    let best = found.top;
    let mut top = None;
    let mut more = Vec::new();
    let mut add = |hit: Hit, kind: Kind, at: search::TopHit| {
        if only.is_some_and(|o| o != kind) {
        } else if best == Some(at) {
            top = Some(hit);
        } else {
            more.push(hit);
        }
    };
    for (i, t) in found.tracks.into_iter().enumerate() {
        let hit = hit(Found::Song { id: t.track_id }, t.title, people(&t.artists), t.album_art_path);
        add(hit, Kind::Songs, search::TopHit::Track(i));
    }
    for (i, a) in found.albums.into_iter().enumerate() {
        let by = people(&a.artists);
        let about = if by.is_empty() { "Album".into() } else { format!("Album by {by}") };
        let hit = hit(Found::Songs { list: Group::Album { name: a.name.clone() } }, a.name, about, a.album_art_path);
        add(hit, Kind::Albums, search::TopHit::Album(i));
    }
    for (i, a) in found.artists.into_iter().enumerate() {
        let about = format!("Artist, {}", plural(a.track_count, "song", "songs"));
        let hit = hit(Found::Songs { list: Group::Artist { name: a.name.clone() } }, a.name, about, a.album_art_path);
        add(hit, Kind::Artists, search::TopHit::Artist(i));
    }
    for (i, p) in found.playlists.into_iter().enumerate() {
        let about = format!("Playlist, {}", plural(p.track_count, "song", "songs"));
        let covers = playlists::covers(lists::get_playlist(p.id, db)?.1.iter().map(|t| &t.album_art_path));
        let hit = hit(Found::Songs { list: Group::Playlist { id: p.id } }, p.name, about, covers.into_iter().next());
        add(hit, Kind::Playlists, search::TopHit::Playlist(i));
    }
    let more_title = if top.is_some() { "More matches" } else { "Matches" }.into();
    Ok(SearchView { top, more, more_title })
}

fn hit(found: Found, title: String, about: String, cover: Option<String>) -> Hit {
    Hit { found, about, cover, more: more(&title), play: format!("Play {title}"), title }
}

pub fn up_next(app: &Backend) -> Result<UpNext, String> {
    let next = sessions::music_up_next(app)?;
    let time = span(next.iter().filter_map(|t| t.duration_ms).sum());
    let about = match next.len() {
        0 => String::new(),
        n => format!("{}, {time} left", plural(n as i64, "song", "songs")),
    };
    let queued = |t: QueueTrack| {
        let title = title(t.title, &t.file_path);
        Queued {
            entry: t.queue_id,
            song: t.track_id,
            about: people(&t.artists),
            cover: t.album_art_path,
            remove: format!("Remove {title}"),
            drag: drag(&title),
            title,
        }
    };
    let songs: Vec<Queued> = next.into_iter().map(queued).collect();
    Ok(UpNext { about, first: songs.first().map_or("Nothing".into(), |s| s.title.clone()), songs })
}

pub fn menu(song: i64, db: &Db) -> Result<SongMenu, String> {
    let t = library::get_track(song, db)?;
    Ok(SongMenu {
        id: t.id,
        title: title(t.title, &t.file_path),
        about: people(&t.artists),
        cover: t.album_art_path,
        stars: t.rating.clamp(0, 5) as u8,
        album: t.album_name.filter(|a| !a.trim().is_empty()),
        artists: t.artists,
    })
}

/// The song's loudness in `bars` steps, 0–255. Empty: not known.
pub fn wave(peaks: &[u8], bars: u32) -> Vec<u8> {
    let bars = bars as usize;
    if peaks.is_empty() || bars == 0 {
        return Vec::new();
    }
    (0..bars)
        .map(|i| {
            let from = i * peaks.len() / bars;
            let to = ((i + 1) * peaks.len() / bars).max(from + 1).min(peaks.len());
            peaks[from.min(to - 1)..to].iter().copied().max().unwrap_or(0)
        })
        .collect()
}

pub(crate) fn people(names: &[String]) -> String {
    names.join(", ")
}

pub(crate) fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// How long some songs take together: "41 min", "2 h 4 min".
pub(crate) fn span(ms: i64) -> String {
    let min = (ms.max(0) + 30_000) / 60_000;
    match (min / 60, min % 60) {
        (0, 0) => "under 1 min".into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        let conn = Connection::open_in_memory().unwrap();
        halo_backend::db::migrations::run(&conn).unwrap();
        for (id, name, album) in [(1, "Lantern Street", "Festival"), (2, "Island Radio", "After Eleven")] {
            conn.execute("INSERT INTO tracks (id, file_path, title, album_name) VALUES (?1, ?2, ?3, ?4)", rusqlite::params![id, format!("/m/{id}.mp3"), name, album]).unwrap();
        }
        conn.execute("INSERT INTO artists (id, name) VALUES (1, 'Paper Lanterns')", []).unwrap();
        conn.execute("INSERT INTO track_artists (track_id, artist_id) VALUES (1, 1)", []).unwrap();
        Mutex::new(conn)
    }

    #[test]
    fn times_and_counts() {
        assert_eq!(span(29 * 60_000 + 38_000), "30 min");
        assert_eq!(span(124 * 60_000), "2 h 4 min");
        assert_eq!(span(60 * 60_000), "1 h");
        assert_eq!(span(0), "under 1 min");
        assert_eq!(plural(1, "song", "songs"), "1 song");
    }

    #[test]
    fn waves_fit_the_screen() {
        assert_eq!(wave(&[1, 9, 3, 4], 2), [9, 4]);
        assert_eq!(wave(&[5, 7], 4), [5, 5, 7, 7]);
        assert!(wave(&[], 10).is_empty());
        assert_eq!(wave(&[8; 1000], 64).len(), 64);
    }

    #[test]
    fn search_shows_the_best_hit_once() {
        let db = db();
        let all = find("lantern".into(), None, &db).unwrap();
        let top = all.top.unwrap();
        assert!(all.more.iter().all(|h| *h != top));
        assert_eq!(all.more.len(), 1);
        let artists = find("lantern".into(), Some(Kind::Artists), &db).unwrap();
        let hits: Vec<Hit> = artists.top.into_iter().chain(artists.more).collect();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].about, "Artist, 1 song");
    }

    #[test]
    fn search_finds_playlists() {
        let db = db();
        let Group::Playlist { id } = playlists::create("Lantern night", false, Some(2), &db).unwrap() else { panic!() };
        let found = find("lantern night".into(), Some(Kind::Playlists), &db).unwrap();
        let hit = found.top.into_iter().chain(found.more).next().unwrap();
        assert_eq!((hit.found, hit.about.as_str()), (Found::Songs { list: Group::Playlist { id } }, "Playlist, 1 song"));
    }

    #[test]
    fn playing_from_a_row() {
        let entry = |key, id, missing| Entry { key, id, title: String::new(), album: None, artists: vec![], cover: None, ms: None, stars: 0, number: None, missing };
        // The same song twice, and one whose file is gone.
        let list = || vec![entry(10, 1, false), entry(11, 2, true), entry(12, 1, false), entry(13, 3, false)];
        assert_eq!(start_at(list(), Some(12), false), Ok((vec![1, 1, 3], 1)));
        assert_eq!(start_at(list(), None, false), Ok((vec![1, 1, 3], 0)));
        assert_eq!(start_at(list(), Some(11), false), Err(player::SONG_GONE.into()));
        assert!(start_at(vec![entry(11, 2, true)], None, true).is_err());
    }

    #[test]
    fn a_songs_menu() {
        let m = menu(1, &db()).unwrap();
        assert_eq!((m.title.as_str(), m.about.as_str(), m.album.as_deref()), ("Lantern Street", "Paper Lanterns", Some("Festival")));
    }
}
