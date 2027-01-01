//! What the phone's screens show: texts, order and choices, ready to draw.

use std::sync::Mutex;

use halo_backend::commands::library::{self, Album, Track, TracksQuery};
use halo_backend::commands::player::{self, QueueTrack};
use halo_backend::commands::playlists::PlaylistTrack;
use halo_backend::commands::smart_playlists::SmartTrack;
use halo_backend::commands::musicbrainz::name_key;
use halo_backend::commands::{folders, playlists as lists, search, sessions, smart_playlists as smart};
use halo_backend::folder_tree::{self, FolderNode, View};
use halo_backend::library_sort::{self as sort, LibraryTab, SortBy};
use halo_backend::scanner::copies;
use halo_backend::{phone, platform, Backend};
use rusqlite::Connection;

use crate::library::FolderQuestion;
use crate::playlists::{self, Empty, PlaylistView};
use crate::strip::{places, Mark, Place};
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
    Composer { name: String },
    AlbumArtist { name: String },
    Year { year: i64 },
    /// A folder of the music: its songs, and the folders in it.
    Folder { path: String },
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
    Composers,
    AlbumArtists,
    Years,
    Folders,
}

impl From<Tab> for LibraryTab {
    fn from(t: Tab) -> Self {
        match t {
            Tab::Songs => LibraryTab::Songs,
            Tab::Albums => LibraryTab::Albums,
            Tab::Artists => LibraryTab::Artists,
            Tab::Genres => LibraryTab::Genres,
            Tab::Composers => LibraryTab::Composers,
            Tab::AlbumArtists => LibraryTab::AlbumArtists,
            Tab::Years => LibraryTab::Years,
            Tab::Folders => LibraryTab::Folders,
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
    /// An album's.
    pub composers: Option<Credits>,
    /// The folders in this folder.
    pub folders: Vec<Tile>,
    /// The Library's songs only.
    pub places: Vec<Place>,
}

/// Who wrote an album.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Credits {
    pub names: Vec<String>,
    /// "+2 more"
    pub more: Option<String>,
}

/// An album, artist, genre, folder …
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
    /// `None`: always in the same order.
    pub sort: Option<SortView>,
    /// Shown when there are none.
    pub empty: Empty,
    pub places: Vec<Place>,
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
    /// No songs at all yet: what to do about it.
    pub empty: Option<Empty>,
    /// That is because no folder is chosen.
    pub no_folders: bool,
    /// A folder Halo doesn't know, with songs that were played.
    pub question: Option<FolderQuestion>,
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
    /// Its tags can be changed: not those of a copy Halo only keeps for now.
    pub editable: bool,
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
    let no_folders = folders::get_folders(app.db())?.is_empty();
    Ok(HomeView {
        greeting: platform::greeting(platform::local_hour()).into(),
        resume,
        empty: (shelves.library_tracks == 0).then(|| {
            let about = if no_folders {
                "Choose the folders your music is in."
            } else {
                "Copy songs to one of your music folders, then look again. You can choose other folders in Settings, Library."
            };
            Empty { title: "No music yet".into(), about: about.into() }
        }),
        no_folders,
        question: crate::library::question(app)?,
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
        Group::Composer { name } => ask(TracksQuery { composer: Some(name.clone()), ..all() }, in_order("title", "asc")),
        Group::AlbumArtist { name } => ask(TracksQuery { album_artist: Some(name.clone()), ..all() }, in_order("title", "asc")),
        Group::Year { year } => ask(TracksQuery { year: Some(*year), ..all() }, in_order("title", "asc")),
        Group::Folder { path } => library::get_dir_tracks(path.clone(), false, db),
        Group::RecentlyAdded => ask(all(), in_order("added_at", "desc")),
        Group::RecentlyPlayed => library::get_recently_played(db),
        Group::MostPlayed => library::get_most_played(db),
        Group::Playlist { .. } | Group::Smart { .. } => Err("Playlists have their own songs.".into()),
    }
}

/// The ids to play, and where to start: at the row `from`, or at any when `shuffle`.
/// A folder as a whole plays with all the folders in it, unless those stand beside it ([`View::Flat`]).
pub fn to_play(list: &Group, from: Option<i64>, shuffle: bool, app: &Backend) -> Result<(Vec<i64>, i64), String> {
    let songs = match list {
        Group::Folder { path } if from.is_none() => {
            let own = if View::saved(app.db()) == View::Flat { entries(list, app)? } else { Vec::new() };
            if own.is_empty() { library::get_dir_tracks(path.clone(), true, app.db())?.into_iter().map(Entry::from).collect() } else { own }
        }
        _ => entries(list, app)?,
    };
    start_at(songs, from, shuffle)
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

/// What was typed above a list, and is in its rows then.
struct Typed(Vec<String>);

impl Typed {
    fn new(text: &str) -> Self {
        Self(text.split_whitespace().map(name_key).filter(|w| !w.is_empty()).collect())
    }

    /// All of its words are somewhere in `texts`.
    fn is_in<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let keys: Vec<String> = texts.into_iter().map(name_key).collect();
        self.0.iter().all(|w| keys.iter().any(|k| k.contains(w.as_str())))
    }

    fn nothing(text: &str, what: &str) -> Empty {
        Empty { title: "Nothing found".into(), about: format!("No {what} has “{}” in it.", text.trim()) }
    }
}

/// The Library's songs: those with `text`, or all.
pub fn library_songs(text: &str, app: &Backend) -> Result<SongList, String> {
    let by = sort::saved(LibraryTab::Songs, app).unwrap_or(sort::default_for(LibraryTab::Songs)).by;
    let typed = Typed::new(text);
    let mut found = tracks(&Group::All, app)?;
    found.retain(|t| {
        // (Without a title, the file's name is shown.)
        let name = t.title.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| title(None, &t.file_path));
        typed.is_in(t.artists.iter().chain(&t.album_name).chain([&name]).map(String::as_str))
    });
    let marks: Vec<Mark> = found.iter().map(|t| song_mark(t, by)).collect();
    let empty = if typed.0.is_empty() { playlists::empty(&Group::All) } else { Typed::nothing(text, "title, artist or album") };
    Ok(SongList {
        title: "Songs".into(),
        about: plural(found.len() as i64, "song", "songs"),
        cover: None,
        sort: Some(sort_view(Tab::Songs, app)),
        empty,
        playlist: None,
        composers: None,
        folders: Vec::new(),
        places: places(&marks),
        songs: found.into_iter().map(|t| song(t.into(), &Group::All)).collect(),
    })
}

fn song_mark(t: &Track, by: SortBy) -> Mark {
    match by {
        SortBy::Artist => Mark::Name(t.artists.first().cloned()),
        SortBy::Album => Mark::Name(t.album_name.clone()),
        SortBy::Duration => Mark::Length(t.duration_ms),
        SortBy::Year => Mark::Year(t.year),
        SortBy::Added => Mark::Added(Some(t.added_at.clone())),
        SortBy::Plays => Mark::Plays(t.play_count),
        SortBy::Rating => Mark::Stars(t.rating),
        SortBy::Title | SortBy::Name | SortBy::Count | SortBy::TrackNumber => Mark::Name(t.title.clone()),
    }
}

pub fn songs(list: &Group, app: &Backend) -> Result<SongList, String> {
    let found = entries(list, app)?;
    let count = plural(found.len() as i64, "song", "songs");
    let time = span(found.iter().filter_map(|t| t.ms).sum());
    let mut playlist = None;
    let mut composers = None;
    let mut below = Vec::new();
    let (title, about, cover) = match list {
        Group::Album { name } => {
            let album = library::get_albums(app.db())?.into_iter().find(|a| a.name == *name);
            let year = album.as_ref().and_then(|a| a.year).filter(|y| *y > 0).map(|y| y.to_string());
            let by = album.as_ref().map(|a| people(&a.album_artists)).filter(|p| !p.is_empty());
            let by = by.or_else(|| found.first().map(|t| people(&t.artists)));
            let parts: Vec<String> = [by, year, Some(count), Some(time)].into_iter().flatten().filter(|p| !p.is_empty()).collect();
            composers = credits(&library::album_credits(name, app.db())?);
            (name.clone(), parts.join(", "), album.and_then(|a| a.album_art_path))
        }
        Group::Composer { name } => {
            let photo = crate::composers::known(name, app)?;
            (name.clone(), format!("{count}, {time}"), Some(photo).filter(|p| !p.is_empty()))
        }
        Group::Year { year } => (year.to_string(), format!("{count}, {time}"), found.iter().find_map(|t| t.cover.clone())),
        Group::Folder { path } => {
            let roots = folder_tree::tree(&library::get_folder_tracks(app.db())?);
            match folder_tree::find(&roots, path).and_then(|chain| chain.last().copied()) {
                // (Its folders are in the same list as itself.)
                Some(f) if View::saved(app.db()) == View::Flat && f.direct > 0 => (f.name.clone(), format!("{count}, {time}"), f.art.clone()),
                Some(f) => {
                    below = f.children.iter().map(folder_tile).collect();
                    (f.name.clone(), folder_about(f), f.art.clone())
                }
                None => (path.rsplit('/').next().unwrap_or(path).into(), count, None),
            }
        }
        Group::Artist { name } | Group::Genre { name } | Group::AlbumArtist { name } => {
            let cover = found.iter().find_map(|t| t.cover.clone());
            (name.clone(), format!("{count}, {time}"), cover)
        }
        Group::All => return library_songs("", app),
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
    let songs = found.into_iter().map(|t| song(t, list)).collect();
    Ok(SongList { title, about, cover, sort: None, places: Vec::new(), playlist, composers, folders: below, empty: playlists::empty(list), songs })
}

fn credits(c: &library::AlbumCredits) -> Option<Credits> {
    let (names, more) = library::AlbumCredits::line(&c.composers)?;
    Some(Credits { names: names.to_vec(), more: (more > 0).then(|| format!("+{more} more")) })
}

fn folder_about(f: &FolderNode) -> String {
    format!("{}, {}", plural(f.songs as i64, "song", "songs"), span(f.duration_ms))
}

fn folder_tile(f: &FolderNode) -> Tile {
    Tile { list: Group::Folder { path: f.path.clone() }, title: f.name.clone(), about: folder_about(f), cover: f.art.clone() }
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

fn flat_tile(f: folder_tree::FlatFolder) -> Tile {
    let songs = plural(f.songs as i64, "song", "songs");
    let about = if f.parent.is_empty() { songs } else { format!("{}, {songs}", f.parent) };
    Tile { list: Group::Folder { path: f.path }, title: f.name, about, cover: f.art }
}

/// Albums, artists, folders … with `text`, or all. (Songs come from [`library_songs`].)
pub fn tiles(tab: Tab, text: &str, app: &Backend) -> Result<TileList, String> {
    let db: &Db = app.db();
    let by = sort::saved(tab.into(), app).unwrap_or(sort::default_for(tab.into()));
    let count = |n: i64| plural(n, "song", "songs");
    let named = |name: &str, songs: i64| Mark::named(by.by, name, songs);
    let ((one, many), mut tiles): (_, Vec<(Mark, Tile)>) = match tab {
        Tab::Songs => return Err("Songs are not tiles.".into()),
        Tab::Albums => {
            let mut all = library::get_albums(db)?;
            sort::albums(&mut all, by);
            let mark = |a: &Album| match by.by {
                SortBy::Artist => Mark::Name(a.album_artists.first().cloned()),
                SortBy::Year => Mark::Year(a.year),
                SortBy::Added => Mark::Added(a.added.clone()),
                _ => Mark::Name(Some(a.name.clone())),
            };
            (("album", "albums"), all.into_iter().map(|a| (mark(&a), album_tile(a))).collect())
        }
        Tab::Artists => {
            let mut all = library::get_artists(db)?;
            sort::named(&mut all, by);
            let tile = |a: library::Artist| (named(&a.name, a.track_count), Tile {
                list: Group::Artist { name: a.name.clone() },
                title: a.name,
                about: count(a.track_count),
                cover: a.album_art_path,
            });
            (("artist", "artists"), all.into_iter().map(tile).collect())
        }
        Tab::Genres => {
            let mut all = library::get_genres(db)?;
            sort::named(&mut all, by);
            let tile = |g: library::Genre| (named(&g.name, g.track_count), Tile {
                list: Group::Genre { name: g.name.clone() },
                title: g.name,
                about: count(g.track_count),
                cover: None,
            });
            (("genre", "genres"), all.into_iter().map(tile).collect())
        }
        Tab::Composers => {
            let mut all = library::get_composers(db)?;
            sort::named(&mut all, by);
            let photos = halo_backend::commands::composer_images::all(db)?;
            let tile = |c: library::Composer| (named(&c.name, c.track_count), Tile {
                list: Group::Composer { name: c.name.clone() },
                about: count(c.track_count),
                cover: photos.get(&name_key(&c.name)).cloned().flatten(),
                title: c.name,
            });
            (("composer", "composers"), all.into_iter().map(tile).collect())
        }
        Tab::AlbumArtists => {
            let mut all = library::get_album_artists(db)?;
            sort::named(&mut all, by);
            let tile = |a: library::AlbumArtist| (named(&a.name, a.track_count), Tile {
                list: Group::AlbumArtist { name: a.name.clone() },
                title: a.name,
                about: format!("{}, {}", plural(a.album_count, "album", "albums"), count(a.track_count)),
                cover: a.album_art_path,
            });
            (("album artist", "album artists"), all.into_iter().map(tile).collect())
        }
        Tab::Years => {
            let mut all = library::get_years(db)?;
            sort::years(&mut all, by);
            let tile = |y: library::YearStat| {
                let mark = if by.by == SortBy::Count { Mark::Songs(y.track_count) } else { Mark::Decade(y.year) };
                (mark, Tile { list: Group::Year { year: y.year }, title: y.year.to_string(), about: count(y.track_count), cover: None })
            };
            (("year", "years"), all.into_iter().map(tile).collect())
        }
        Tab::Folders => {
            let roots = folder_tree::tree(&library::get_folder_tracks(db)?);
            let marked = |t: Tile| (Mark::Name(Some(t.title.clone())), t);
            match View::saved(db) {
                View::Tree => (("music folder", "music folders"), roots.iter().map(folder_tile).map(marked).collect()),
                View::Flat => (("folder", "folders"), folder_tree::flat(&roots).into_iter().map(flat_tile).map(marked).collect()),
            }
        }
    };
    let sort = (!sort::options(tab.into()).is_empty()).then(|| sort_view(tab, app));
    let typed = Typed::new(text);
    // (Under an album there are its artists.)
    tiles.retain(|(_, t)| typed.is_in([t.title.as_str()].into_iter().chain((tab == Tab::Albums).then_some(t.about.as_str()))));
    let empty = match tab {
        _ if typed.0.is_empty() => no_tiles(tab),
        Tab::Albums => Typed::nothing(text, "album or its artist"),
        _ => Typed::nothing(text, "name here"),
    };
    let (marks, tiles): (Vec<Mark>, Vec<Tile>) = tiles.into_iter().unzip();
    Ok(TileList { about: plural(tiles.len() as i64, one, many), places: places(&marks), tiles, sort, empty })
}

fn no_tiles(tab: Tab) -> Empty {
    let (title, about) = match tab {
        Tab::Songs | Tab::Albums | Tab::Artists => ("No songs yet", "Choose the folders your music is in with Settings, Library."),
        Tab::Genres => ("No genres yet", "None of your songs has a genre in its tags."),
        Tab::Composers => ("No composers yet", "None of your songs has a composer in its tags."),
        Tab::AlbumArtists => ("No album artists yet", "None of your songs has an album artist in its tags."),
        Tab::Years => ("No years yet", "None of your songs has a year in its tags."),
        Tab::Folders => ("No folders yet", "Choose the folders your music is in with Settings, Library."),
    };
    Empty { title: title.into(), about: about.into() }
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
    // (A song from outside the library has no album or artist page.)
    let inside = t.folder_id.is_some();
    Ok(SongMenu {
        id: t.id,
        title: title(t.title, &t.file_path),
        about: people(&t.artists),
        cover: t.album_art_path,
        stars: t.rating.clamp(0, 5) as u8,
        album: t.album_name.filter(|a| inside && !a.trim().is_empty()),
        artists: if inside { t.artists } else { Vec::new() },
        editable: !copies::is_copy(&t.file_path),
    })
}

/// "FLAC · 2304 kbps · 24 bit · 96 kHz": what is known of it (an MP3 has no bits). A number stays on its unit's line.
pub fn quality(file: &str, kbps: Option<i64>, bits: Option<u8>, hz: Option<i64>) -> String {
    let known = |n: Option<i64>| n.filter(|n| *n > 0);
    let kind = std::path::Path::new(file).extension().map(|e| e.to_string_lossy().to_uppercase());
    let rate = known(kbps).map(|n| format!("{n}\u{a0}kbps"));
    let depth = bits.map(|n| format!("{n}\u{a0}bit"));
    // 44.1, 22.05, 48
    let sound = known(hz).map(|n| format!("{}\u{a0}kHz", (n as f64 / 10.0).round() / 100.0));
    [kind, rate, depth, sound].into_iter().flatten().collect::<Vec<_>>().join(" · ")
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
        conn.execute("INSERT INTO folders (id, path) VALUES (1, '/m')", []).unwrap();
        for (id, name, album) in [(1, "Lantern Street", "Festival"), (2, "Island Radio", "After Eleven")] {
            conn.execute("INSERT INTO tracks (id, file_path, title, album_name, folder_id) VALUES (?1, ?2, ?3, ?4, 1)", rusqlite::params![id, format!("/m/{id}.mp3"), name, album]).unwrap();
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
    fn what_the_player_says_of_the_file() {
        assert_eq!(quality("/m/a.mp3", Some(320), None, Some(44_100)), "MP3 · 320\u{a0}kbps · 44.1\u{a0}kHz");
        assert_eq!(quality("/m/a.flac", Some(2_304), Some(24), Some(96_000)), "FLAC · 2304\u{a0}kbps · 24\u{a0}bit · 96\u{a0}kHz");
        assert_eq!(quality("/m/a.ogg", Some(0), None, Some(22_050)), "OGG · 22.05\u{a0}kHz");
        assert_eq!(quality("/m/a.mp3", None, None, None), "MP3");
    }

    #[test]
    fn waves_fit_the_screen() {
        assert_eq!(wave(&[1, 9, 3, 4], 2), [9, 4]);
        assert_eq!(wave(&[5, 7], 4), [5, 5, 7, 7]);
        assert!(wave(&[], 10).is_empty());
        assert_eq!(wave(&[8; 1000], 64).len(), 64);
    }

    #[test]
    fn typing_narrows_a_list() {
        let has = |text: &str| Typed::new(text).is_in(["Köhler’s Song", "A.R. Rahman", "Low Tide"]);
        assert!(has("") && has("  ") && has("?!"));
        assert!(has("kohler") && has("RAHMAN tide") && has("ar rahman") && has("lowt"));
        assert!(!has("rahman high"));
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
        let Group::Playlist { id } = playlists::create("Lantern night", false, vec![2], &db).unwrap() else { panic!() };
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
    fn composers_of_an_album() {
        let c = |names: &[&str]| library::AlbumCredits { composers: names.iter().map(|n| n.to_string()).collect(), album_artists: vec![] };
        assert_eq!(credits(&c(&[])), None);
        assert_eq!(credits(&c(&["Deva"])).unwrap().more, None);
        let many = credits(&c(&["A", "B", "C", "D", "E"])).unwrap();
        assert_eq!((many.names.len(), many.more.as_deref()), (3, Some("+2 more")));
    }

    #[test]
    fn the_librarys_other_tabs() {
        let dir = std::env::temp_dir().join(format!("halo-ffi-tabs-{}", std::process::id()));
        // (No sound card on some test machines.)
        let Ok(app) = Backend::start_with(halo_backend::AppPaths { data_dir: dir.join("d"), cache_dir: dir.join("c") }) else { return };
        {
            let conn = app.db().lock().unwrap();
            conn.execute_batch(
                "INSERT INTO folders (id, path) VALUES (1, '/m'), (2, '/dl');
                 INSERT INTO tracks (id, file_path, title, folder_id, year, duration_ms) VALUES
                   (1, '/m/a.mp3', 'A', 1, 1992, 60000), (2, '/m/Tamil/b.mp3', 'B', 1, 1992, 60000),
                   (3, '/m/Tamil/Raja/c.mp3', 'C', 1, 1980, 60000), (4, '/dl/d.mp3', 'D', 2, NULL, 60000);
                 INSERT INTO composers (id, name) VALUES (1, 'Ilaiyaraaja'), (2, 'A. R. Rahman');
                 INSERT INTO track_composers (track_id, composer_id) VALUES (1, 2), (2, 1), (3, 1);
                 INSERT INTO composer_images (name_key, name, path, source, fetched_at) VALUES ('arrahman', 'AR Rahman', '/p.jpg', 'manual', 0);",
            )
            .unwrap();
        }
        let names = |t: &TileList| t.tiles.iter().map(|t| t.title.clone()).collect::<Vec<_>>();
        let composers = tiles(Tab::Composers, "", &app).unwrap();
        assert_eq!(names(&composers), ["A. R. Rahman", "Ilaiyaraaja"]);
        assert_eq!((composers.tiles[0].cover.as_deref(), composers.tiles[1].about.as_str()), (Some("/p.jpg"), "2 songs"));
        set_sort(Tab::Composers, 1, &app).unwrap();
        assert_eq!(names(&tiles(Tab::Composers, "", &app).unwrap()), ["Ilaiyaraaja", "A. R. Rahman"], "most songs first");
        assert_eq!(names(&tiles(Tab::Years, "", &app).unwrap()), ["1992", "1980"]);

        // What the strip shows follows the order, and typing narrows a list.
        let strip = |t: &TileList| t.places.iter().map(|p| (p.at, p.short.clone())).collect::<Vec<_>>();
        assert_eq!(strip(&tiles(Tab::Years, "", &app).unwrap()), [(0, "1990s".into()), (1, "1980s".into())]);
        assert_eq!(strip(&tiles(Tab::Composers, "", &app).unwrap())[0], (0, "2".into()), "by number of songs");
        let typed = tiles(Tab::Composers, "ar rah", &app).unwrap();
        assert_eq!((names(&typed), typed.about.as_str()), (vec!["A. R. Rahman".to_string()], "1 composer"));
        let none = tiles(Tab::Composers, "zzz", &app).unwrap();
        assert!(none.tiles.is_empty() && none.places.is_empty() && none.empty.about.contains("zzz"));
        let every = library_songs("", &app).unwrap();
        assert_eq!(every.places.first().map(|p| p.at), Some(0));
        assert_eq!(library_songs(&every.songs[0].title, &app).unwrap().songs[0].id, every.songs[0].id);

        let roots = tiles(Tab::Folders, "", &app).unwrap();
        assert_eq!((names(&roots), roots.sort.is_none(), roots.tiles[1].about.as_str()), (vec!["dl".to_string(), "m".into()], true, "3 songs, 3 min"));
        let tamil = Group::Folder { path: "/m/Tamil".into() };
        let page = songs(&tamil, &app).unwrap();
        assert_eq!((page.title.as_str(), page.songs.len(), page.folders.len(), page.about.as_str()), ("Tamil", 1, 1, "2 songs, 2 min"));
        assert_eq!(to_play(&tamil, None, false, &app).unwrap().0.len(), 2, "with the folders in it");
        assert_eq!(to_play(&tamil, Some(2), false, &app).unwrap().0, [2], "a row: this folder's own songs");
        assert!(songs(&Group::Folder { path: "/gone".into() }, &app).unwrap().songs.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn folders_with_songs_in_one_list() {
        let dir = std::env::temp_dir().join(format!("halo-ffi-flat-{}", std::process::id()));
        // (No sound card on some test machines.)
        let Ok(app) = Backend::start_with(halo_backend::AppPaths { data_dir: dir.join("d"), cache_dir: dir.join("c") }) else { return };
        app.db()
            .lock()
            .unwrap()
            .execute_batch(
                "INSERT INTO folders (id, path) VALUES (1, '/m');
                 INSERT INTO tracks (id, file_path, title, folder_id, duration_ms) VALUES
                   (1, '/m/Tamil/b.mp3', 'B', 1, 60000), (2, '/m/Tamil/Raja/c.mp3', 'C', 1, 60000), (3, '/m/Tamil/Raja/d.mp3', 'D', 1, 60000);",
            )
            .unwrap();
        let shown = || crate::library::settings(&app).unwrap().folder_view.chosen;
        assert_eq!((shown(), tiles(Tab::Folders, "", &app).unwrap().tiles.len()), (0, 1), "the tree at first");
        crate::library::show_folders(1, &app).unwrap();
        assert_eq!(shown(), 1);
        let all = tiles(Tab::Folders, "", &app).unwrap();
        let read: Vec<_> = all.tiles.iter().map(|t| (t.title.as_str(), t.about.as_str())).collect();
        assert_eq!((all.about.as_str(), read), ("2 folders", vec![("Raja", "Tamil, 2 songs"), ("Tamil", "m, 1 song")]));

        let tamil = Group::Folder { path: "/m/Tamil".into() };
        let page = songs(&tamil, &app).unwrap();
        assert_eq!((page.songs.len(), page.folders.len(), page.about.as_str()), (1, 0, "1 song, 1 min"));
        assert_eq!(to_play(&tamil, None, false, &app).unwrap().0, [1], "what its page shows");
        // Left open from before, and without songs of its own: as it was.
        let m = Group::Folder { path: "/m".into() };
        assert_eq!((songs(&m, &app).unwrap().folders.len(), to_play(&m, None, false, &app).unwrap().0.len()), (1, 3));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_songs_menu() {
        let m = menu(1, &db()).unwrap();
        assert_eq!((m.title.as_str(), m.about.as_str(), m.album.as_deref()), ("Lantern Street", "Paper Lanterns", Some("Festival")));
        let db = db();
        db.lock().unwrap().execute("UPDATE tracks SET folder_id = NULL, kind = 'temp'", []).unwrap();
        let m = menu(1, &db).unwrap();
        assert_eq!((m.about.as_str(), m.album, m.artists.len()), ("Paper Lanterns", None, 0), "from outside the library");
    }
}
