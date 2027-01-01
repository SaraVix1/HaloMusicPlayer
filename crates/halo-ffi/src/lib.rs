//! Halo's backend as the Android app sees it. Kotlin draws the screens and
//! passes on what Android and the user do; everything else is decided in Rust.
//!
//! [`Halo`] is the one object. [`Halo::send`] never waits: a thread here does
//! what it says, in order, and the [`Listener`] hears what came of it. The
//! other calls read the library and belong on a background thread.

#[cfg(target_os = "android")]
mod android;
mod books;
mod composers;
mod covers;
mod details;
mod files;
mod lastfm;
mod library;
mod lyrics;
mod opened;
mod playlists;
mod screens;
mod several;
mod sleep;
mod sound;
mod strip;
mod tabs;
mod tags;
mod updates;
mod widget;
mod words;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use halo_backend::audio::output::{self, Route};
use halo_backend::audio::PlaybackStatus;
use halo_backend::commands::player::FullPlayerState;
use halo_backend::commands::{audiobooks, composer_images, eq, folders, library as songs_of, lyrics as words_of, player, playlists as lists, scan, search, sessions, sleep_timer, stats};
use halo_backend::looks::{self, Colors, Mode, Pick, Switch};
use halo_backend::phone::{self, PhoneEvent};
use halo_backend::scanner::metadata;
use halo_backend::{AppPaths, Backend, BackendEvent};
use halo_core::queue::RepeatMode;

use sessions::QueueEdit;

use books::{BookAction, BookKeys, BookNow, BookSettings, BookTile, BookView, JumpView};
use covers::CoversView;
use details::Details;
use files::Written;
use lastfm::LastfmView;
use library::{Folder, FolderAnswer, LibrarySettings};
use opened::Handed;
use lyrics::{LyricsHits, LyricsQuery, LyricsView, SourceView};
use playlists::{PlaylistsView, RuleDraft, RulesStart, Shown};
use screens::{Group, HomeView, Kind, SearchView, SongList, SongMenu, Tab, TileList, UpNext};
use several::{SeveralAction, SeveralView};
use tabs::LibraryTabs;
use sleep::Sleeping;
use sound::{Preset, SoundView};
use tags::{CoverHits, Cut, TagForm, TagTarget};
use updates::{UpdateAction, UpdatesView};
use widget::{Press, WidgetsView};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum Problem {
    #[error("{0}")]
    Told(String),
}

impl From<String> for Problem {
    fn from(s: String) -> Self {
        Problem::Told(s)
    }
}

/// The app's own directories.
#[derive(uniffi::Record)]
pub struct Places {
    pub files: String,
    pub cache: String,
}

/// What the sound goes to: its name, and the sample rate it works at.
#[derive(uniffi::Record)]
pub struct Output {
    pub name: String,
    /// `None`: Android doesn't say.
    pub sample_rate: Option<u32>,
}

impl From<Output> for Route {
    fn from(o: Output) -> Self {
        Route { name: o.name, sample_rate: o.sample_rate.unwrap_or(48_000) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Repeat {
    Off,
    All,
    One,
}

/// What the user or Android wants.
#[derive(uniffi::Enum)]
pub enum Action {
    /// In Halo Books, or about it.
    Book { act: BookAction },
    /// From the row `from` on ([`screens::Song::key`]), or from the start.
    PlayList { list: Group, from: Option<i64> },
    /// In a new random order, with shuffle on.
    ShuffleList { list: Group },
    /// Now, with what was up next still after it.
    PlaySong { id: i64 },
    /// Goes on with the music where it stopped, or pauses it.
    Resume,
    /// About a newer version of Halo.
    Update { act: UpdateAction },
    /// A button of a widget.
    Widget { press: Press },
    // Android's controls: what plays, music or a book.
    Play,
    Pause,
    Stop,
    Shuffle { on: bool },
    ControlNext,
    ControlPrevious,
    /// As [`Listener::controls`] counts: in a book's chapter.
    ControlSeek { ms: u64 },
    /// A book's seconds.
    ControlSkip { forward: bool },
    // Halo's own player: the music, which comes back when a book plays.
    Toggle,
    Next,
    Previous,
    Seek { ms: u64 },
    ToggleShuffle,
    /// Off, all, one, off …
    NextRepeat,
    PlayNext { id: i64 },
    AddToQueue { id: i64 },
    Unqueue { entry: i64 },
    /// Places in "Up next", from 0.
    MoveUpNext { from: u32, to: u32 },
    ClearUpNext,
    /// With some songs, in this order.
    Several { songs: Vec<i64>, act: SeveralAction },
    /// Makes an empty playlist and opens it.
    NewPlaylist { name: String, smart: bool },
    RenamePlaylist { id: i64, name: String },
    DeletePlaylist { list: Group },
    /// `keys`: the rows ([`screens::Song::key`]).
    RemoveFromPlaylist { keys: Vec<i64> },
    /// `to`: the new place, from 0.
    MoveInPlaylist { key: i64, to: u32 },
    SaveRules { id: i64, draft: RuleDraft },
    SaveLyrics { song: i64, text: String },
    /// Plays `song` from a line of its lyrics.
    PlayFrom { song: i64, ms: u64 },
    TurnLyrics { source: String, on: bool },
    /// Of music, in dB.
    SetBass { db: f32 },
    SetTreble { db: f32 },
    /// Of audiobooks. `choice`: from 0.
    SetClarity { choice: u32 },
    /// As recorded while this is on.
    Compare { on: bool },
    /// `books`, here and below: the audiobooks' equalizer, not the music's.
    TurnEqualizer { books: bool, on: bool },
    /// `band`: from 0, the lowest.
    SetBand { books: bool, band: u32, db: f32 },
    PickPreset { books: bool, preset: Preset },
    /// All bands to 0.
    ResetBands { books: bool },
    SavePreset { books: bool, name: String },
    DeletePreset { id: i64 },
    TurnDynamic { books: bool, on: bool },
    /// 1: as recorded.
    SetWidth { books: bool, times: f32 },
    SetCrossfade { seconds: f32 },
    /// The output that plays now gets a sound of its own.
    TurnProfile { books: bool, on: bool },
    /// `minutes`: `None` stops at the end of the song.
    Sleep { minutes: Option<u32>, fade: bool },
    CancelSleep,
    ConnectLastfm,
    /// Also while waiting for the browser.
    LeaveLastfm,
    Love { song: i64, on: bool },
    ResetStats,
    /// The same number again takes them away.
    Stars { song: i64, stars: u8 },
    SortBy { tab: Tab, option: u32 },
    /// The Library starts with it the next time.
    OpenTab { tab: Tab },
    ShowTab { tab: Tab, on: bool },
    /// `to`: its new place among all the tabs.
    MoveTab { tab: Tab, to: u32 },
    /// The search led somewhere.
    Searched { text: String },
    PickLook { pick: Pick },
    PickMode { mode: Mode },
    Turn { switch: Switch, on: bool },
    /// `texts`: all of them, in the form's order. `cover`: a new one, from
    /// [`Halo::cut_cover`]. Asks Android first, as the next three do.
    SaveTags { target: TagTarget, ids: Vec<i64>, texts: Vec<String>, cover: Option<String> },
    UndoTags { batch: i64 },
    ShrinkCovers,
    RestoreCovers,
    /// The answer to [`Listener::may_write`].
    MayWrite { yes: bool },
    AddFolder { path: String },
    RemoveFolder { path: String },
    /// To Home's question.
    AnswerFolder { path: String, answer: FolderAnswer },
    /// Looks for new songs.
    Scan,
    /// Reads the tags of all songs again.
    ReadAgain,
    /// Forgets missing songs.
    CleanUp,
    TurnPhotos { on: bool },
    /// The Folders tab: one of [`LibrarySettings::folder_view`].
    ShowFolders { option: u32 },
    /// Between several names in one tag: ",;&".
    SetSeparators { text: String },
    /// Halo was opened, and the user lets it read the music. `storage`: the shared
    /// storage; `cards`: SD cards. Looks for new songs; the first time, in the
    /// usual folders.
    MusicAllowed { storage: String, cards: Vec<String> },
    SoundTaken,
    SoundBorrowed,
    SoundReturned,
    Unplugged,
    SoundGoesTo { output: Output },
}

#[uniffi::remote(Enum)]
pub enum Pick {
    Automatic,
    Material,
    Modern,
}

#[uniffi::remote(Enum)]
pub enum Mode {
    System,
    Light,
    Dark,
}

#[uniffi::remote(Enum)]
pub enum Switch {
    CoverColors,
    WallpaperColors,
    PureBlack,
}

type Phone = looks::Phone;
type Look = looks::Look;

#[uniffi::remote(Record)]
pub struct Phone {
    pub maker: String,
    pub dark: bool,
    pub wallpaper: Option<u32>,
}

#[uniffi::remote(Record)]
pub struct Colors {
    pub back: u32,
    pub on_back: u32,
    pub quiet: u32,
    pub card: u32,
    pub high: u32,
    pub main: u32,
    pub on_main: u32,
    pub soft: u32,
    pub on_soft: u32,
    pub second: u32,
    pub on_second: u32,
    pub third: u32,
    pub on_third: u32,
    pub track: u32,
    pub line: u32,
    pub error: u32,
    pub on_error: u32,
}

#[uniffi::remote(Record)]
pub struct Look {
    pub material: bool,
    pub dark: bool,
    pub pick: Pick,
    pub mode: Mode,
    pub why: String,
    pub cover_colors: bool,
    pub wallpaper_colors: bool,
    pub pure_black: bool,
    pub colors: Colors,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Playing {
    pub song: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// A picture file.
    pub cover: Option<String>,
    pub length_ms: u64,
    pub stars: u8,
    /// "FLAC · 912 kbps · 44.1 kHz"
    pub format: String,
    /// "More for Low Tide"
    pub more: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlayerView {
    /// Nothing is loaded without it.
    pub now: Option<Playing>,
    pub is_playing: bool,
    pub position_ms: u64,
    pub speed: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// "This song"
    pub repeat_text: String,
    /// A book plays (only for Android's controls).
    pub book: Option<BookKeys>,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Scanning {
    /// "5 of 20 songs"
    pub count: String,
    /// "Looking for new songs: 5 of 20 songs"
    pub text: String,
}

/// Called from Halo's threads, never the screen's.
#[uniffi::export(with_foreign)]
pub trait Listener: Send + Sync {
    /// For Halo's screens: the music, also as the position moves. While a book
    /// plays, the song that waits.
    fn player(&self, view: PlayerView);
    /// For Halo Books: the book that plays or was last heard.
    fn book(&self, view: Option<BookNow>);
    /// For Android's media controls: what plays, music or a book. They count
    /// the position on by themselves: only when something else changed or the
    /// position jumped.
    fn controls(&self, view: PlayerView);
    /// A book, its progress or a setting changed. `on`: Halo Books is there.
    fn books(&self, on: bool);
    /// How to play another file of a book.
    fn ask(&self, question: JumpView);
    fn library(&self);
    /// A composer's photo came or changed.
    fn photo(&self);
    /// A song another app handed over plays: show it. `book`: it is a book's.
    fn show_player(&self, book: bool);
    /// Another look, or other colours.
    fn look(&self);
    /// `None`: done.
    fn scanning(&self, now: Option<Scanning>);
    /// "Up next" changed.
    fn queue(&self);
    /// Something was done that the screen doesn't show by itself.
    fn done(&self, text: String);
    /// Show this new playlist; `rules`: with its rule editor.
    fn open(&self, list: Group, rules: bool);
    /// The equalizer, or what the sound goes to.
    fn sound(&self);
    /// The sleep timer started or ended.
    fn sleep(&self);
    /// Signed in or out, or a heart.
    fn lastfm(&self);
    /// Ask Android whether Halo may change these files.
    fn may_write(&self, paths: Vec<String>);
    /// Files are being read or changed: what to show meanwhile. `None`: done.
    fn writing(&self, now: Option<String>);
    fn written(&self, what: Written);
    /// Show this page in the browser.
    fn browse(&self, link: String);
    fn problem(&self, text: String);
    /// Something about a newer version changed.
    fn updates(&self);
    /// Hand this new version to Android, which asks the user.
    fn install(&self, file: String);
    /// The widgets have to be drawn again. `ring`: only how far the song is.
    fn widgets(&self, ring: bool);
}

#[derive(uniffi::Object)]
pub struct Halo {
    backend: Backend,
    todo: Mutex<Sender<Action>>,
    listener: Arc<dyn Listener>,
}

#[uniffi::export]
impl Halo {
    /// Slow: opens the library. Once for the app.
    #[uniffi::constructor]
    pub fn new(places: Places, output: Output, listener: Arc<dyn Listener>) -> Result<Arc<Self>, Problem> {
        output::set_route(output.into());
        let backend = Backend::start_with(AppPaths {
            data_dir: PathBuf::from(places.files),
            cache_dir: PathBuf::from(places.cache),
        })?;
        listen(&backend, Arc::clone(&listener))?;
        listener.books(audiobooks::get_settings(backend.db())?.enabled);
        let todo = work(&backend, Arc::clone(&listener))?;
        let app = backend.clone();
        let _ = std::thread::Builder::new().name("halo-tidy".into()).spawn(move || {
            halo_backend::commands::updater::tidy(&app);
            if let Err(e) = halo_backend::commands::cover_optimizer::tidy(&app) {
                eprintln!("tidy: {e}");
            }
        });
        backend.handle_launch_files(Vec::new());
        Ok(Arc::new(Self { backend, todo: Mutex::new(todo), listener }))
    }

    pub fn send(&self, action: Action) {
        if let Ok(todo) = self.todo.lock() {
            let _ = todo.send(action);
        }
    }

    pub fn player(&self) -> Result<PlayerView, Problem> {
        Ok(music(&player::get_player_state(self.backend.clone())?, &self.backend)?)
    }

    /// The look for this phone, in the colours of the song, or in `books` of
    /// the book, that plays or waits.
    pub fn look(&self, phone: Phone, books: bool) -> Result<Look, Problem> {
        let s = player::get_player_state(self.backend.clone())?;
        let cover = if books {
            books::now(&s, &self.backend)?.and_then(|b| b.cover)
        } else {
            music(&s, &self.backend)?.now.and_then(|n| n.cover)
        };
        Ok(looks::look(&phone, cover.as_deref(), self.backend.db())?)
    }

    /// For the widgets. `heart`: one of them has room for it.
    pub fn widgets(&self, phone: Phone, heart: bool) -> Result<WidgetsView, Problem> {
        Ok(widget::view(&phone, heart, &self.backend, &self.listener)?)
    }

    pub fn updates(&self) -> UpdatesView {
        updates::view(&self.backend)
    }

    pub fn home(&self) -> Result<HomeView, Problem> {
        Ok(screens::home(&self.backend)?)
    }

    /// `text`: what is searched for; empty: every book.
    pub fn books(&self, text: String) -> Result<Vec<BookTile>, Problem> {
        Ok(books::list(&text, &self.backend)?)
    }

    pub fn book(&self, key: String) -> Result<BookView, Problem> {
        Ok(books::view(&key, &self.backend)?)
    }

    /// The seconds of its buttons.
    pub fn book_keys(&self, key: String) -> Result<BookKeys, Problem> {
        Ok(books::keys(&key, &self.backend)?)
    }

    pub fn book_settings(&self) -> Result<BookSettings, Problem> {
        Ok(books::settings(&self.backend)?)
    }

    /// Slow: looks through the phone's folders.
    pub fn other_book_folders(&self) -> Result<Vec<Folder>, Problem> {
        Ok(books::other_folders(&self.backend)?)
    }

    pub fn songs(&self, list: Group) -> Result<SongList, Problem> {
        Ok(screens::songs(&list, &self.backend)?)
    }

    /// `text`: what is typed above the list; empty: all of them.
    pub fn library_songs(&self, text: String) -> Result<SongList, Problem> {
        Ok(screens::library_songs(&text, &self.backend)?)
    }

    pub fn tiles(&self, tab: Tab, text: String) -> Result<TileList, Problem> {
        Ok(screens::tiles(tab, &text, &self.backend)?)
    }

    pub fn library_tabs(&self) -> Result<LibraryTabs, Problem> {
        Ok(tabs::view(self.backend.db())?)
    }

    pub fn find(&self, text: String, only: Option<Kind>) -> Result<SearchView, Problem> {
        Ok(screens::find(text, only, self.backend.db())?)
    }

    pub fn recent_searches(&self) -> Vec<String> {
        search::recent_searches(self.backend.db())
    }

    /// What is said of some songs that are picked.
    pub fn several(&self, songs: Vec<i64>) -> Result<SeveralView, Problem> {
        Ok(several::view(&songs, self.backend.db())?)
    }

    pub fn up_next(&self) -> Result<UpNext, Problem> {
        Ok(screens::up_next(&self.backend)?)
    }

    pub fn menu(&self, song: i64) -> Result<SongMenu, Problem> {
        Ok(screens::menu(song, self.backend.db())?)
    }

    pub fn playlists(&self, shown: Shown) -> Result<PlaylistsView, Problem> {
        Ok(playlists::all(shown, self.backend.db())?)
    }

    pub fn rules(&self, id: i64) -> Result<RulesStart, Problem> {
        Ok(playlists::start_rules(id, self.backend.db())?)
    }

    /// "37 songs match right now"
    pub fn count_rules(&self, draft: RuleDraft) -> Result<String, Problem> {
        Ok(playlists::count_rules(&draft, self.backend.db())?)
    }

    /// The lyrics the phone has; asks nobody.
    pub fn lyrics(&self, song: i64) -> Result<LyricsView, Problem> {
        Ok(lyrics::local(song, &self.backend)?)
    }

    /// Looks for them online: only while they are shown. Slow.
    pub fn find_lyrics(&self, song: i64) -> Result<LyricsView, Problem> {
        Ok(lyrics::online(song, &self.backend)?)
    }

    pub fn lyrics_query(&self, song: i64) -> Result<LyricsQuery, Problem> {
        Ok(lyrics::query(song, &self.backend)?)
    }

    /// Everything the sources have for `query`. Slow.
    pub fn search_lyrics(&self, song: i64, query: LyricsQuery) -> Result<LyricsHits, Problem> {
        Ok(lyrics::search(song, query, &self.backend)?)
    }

    /// The lyrics as text to edit.
    pub fn lyrics_text(&self, song: i64) -> Result<String, Problem> {
        Ok(words_of::get_lyrics(self.backend.clone(), song)?.as_text())
    }

    pub fn lyric_sources(&self) -> Vec<SourceView> {
        lyrics::sources(&self.backend)
    }

    pub fn sound(&self, books: bool) -> Result<SoundView, Problem> {
        Ok(sound::view(sound::of(books), &self.backend)?)
    }

    /// `None`: no sleep timer runs.
    pub fn sleeping(&self) -> Result<Option<Sleeping>, Problem> {
        Ok(sleep::view(&self.backend)?)
    }

    pub fn lastfm(&self) -> LastfmView {
        lastfm::view(&self.backend)
    }

    /// Does Last.fm have it as loved? `None`: not signed in. Slow.
    pub fn loved(&self, song: i64) -> Option<bool> {
        lastfm::loved(song, &self.backend)
    }

    /// Reads the file.
    pub fn details(&self, song: i64) -> Result<Details, Problem> {
        Ok(details::view(song, &self.backend)?)
    }

    /// `ids`: from the form that was shown before, or none. Reads the files.
    pub fn tag_form(&self, target: TagTarget, ids: Vec<i64>) -> Result<TagForm, Problem> {
        Ok(tags::form(target, ids, &self.backend)?)
    }

    /// The picture in this song's file.
    pub fn own_cover(&self, song: i64) -> Result<String, Problem> {
        Ok(tags::own_cover(song, &self.backend)?)
    }

    /// The picture at a web address. Slow.
    pub fn linked_cover(&self, link: String) -> Result<String, Problem> {
        Ok(tags::from_link(&link, &self.backend)?)
    }

    /// Slow.
    pub fn find_covers(&self, artist: String, album: String) -> CoverHits {
        tags::search(artist, album, &self.backend)
    }

    /// `link`: of a hit. Slow.
    pub fn large_cover(&self, link: String) -> Result<String, Problem> {
        Ok(tags::large(&link, &self.backend)?)
    }

    /// Makes a cover of a picture. `part`: `None` keeps all of it.
    pub fn cut_cover(&self, picture: String, part: Option<Cut>) -> Result<String, Problem> {
        Ok(tags::cut(picture, part, &self.backend)?)
    }

    pub fn covers(&self) -> Result<CoversView, Problem> {
        Ok(covers::view(&self.backend)?)
    }

    /// Slow the first time for a song: reads all of it.
    pub fn wave(&self, song: i64, bars: u32) -> Result<Vec<u8>, Problem> {
        Ok(screens::wave(&player::get_waveform(self.backend.db(), song)?, bars))
    }

    pub fn library_settings(&self) -> Result<LibrarySettings, Problem> {
        Ok(library::settings(&self.backend)?)
    }

    /// Slow: looks through the phone's folders.
    pub fn other_music_folders(&self) -> Result<Vec<Folder>, Problem> {
        Ok(library::other_folders(&self.backend)?)
    }

    /// The photo of a composer on the screen; empty: none. One Halo doesn't have
    /// is looked for; [`Listener::photo`] tells when it came.
    pub fn composer_photo(&self, name: String) -> Result<String, Problem> {
        Ok(composers::photo(&name, &self.backend)?)
    }

    /// Slow.
    pub fn find_photos(&self, name: String) -> CoverHits {
        composers::search(&name, &self.backend)
    }

    /// `link`: of a hit. Slow.
    pub fn pick_photo(&self, name: String, link: String) -> Result<(), Problem> {
        Ok(composers::pick(&name, &link, &self.backend)?)
    }

    /// `file`: from [`Halo::cut_cover`].
    pub fn use_photo(&self, name: String, file: String) -> Result<(), Problem> {
        Ok(composers::use_picture(&name, &file, &self.backend)?)
    }

    pub fn no_photo(&self, name: String) -> Result<(), Problem> {
        Ok(composer_images::remove(&self.backend, &name)?)
    }

    /// Where to copy a song to that isn't a file Halo may read.
    pub fn copy_place(&self) -> Result<String, Problem> {
        Ok(opened::copy_place()?)
    }

    /// Plays what another app handed over. Slow.
    pub fn open(&self, files: Vec<Handed>) -> Result<(), Problem> {
        Ok(opened::play(files, &self.backend, &self.listener)?)
    }
}

/// Does what [`Halo::send`] was told, one after the other.
fn work(backend: &Backend, listener: Arc<dyn Listener>) -> Result<Sender<Action>, String> {
    let (tx, rx) = channel::<Action>();
    let app = backend.clone();
    std::thread::Builder::new()
        .name("halo-todo".into())
        .spawn(move || {
            while let Ok(action) = rx.recv() {
                let queue = matches!(
                    action,
                    Action::PlayNext { .. } | Action::AddToQueue { .. } | Action::Several { .. } | Action::Unqueue { .. } | Action::MoveUpNext { .. } | Action::ClearUpNext | Action::ToggleShuffle
                );
                // One bad file must not take the controls away.
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(&app, action, &listener)));
                let done = done.unwrap_or_else(|_| Err("Something went wrong in Halo.".into()));
                if let Err(e) = done {
                    listener.problem(e);
                }
                WAITING_STALE.store(true, Ordering::Relaxed);
                if queue {
                    listener.queue();
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

fn act(app: &Backend, action: Action, listener: &Arc<dyn Listener>) -> Result<(), String> {
    let b = || app.clone();
    match action {
        Action::Book { act } => books::act(app, act, listener, || scan_aside(app, listener, false)),
        Action::PlayList { list, from } => {
            let (ids, start) = screens::to_play(&list, from, false, app)?;
            player::set_queue_and_play(b(), ids, start)
        }
        Action::ShuffleList { list } => {
            let (ids, start) = screens::to_play(&list, None, true, app)?;
            player::set_shuffle(b(), true)?;
            player::set_queue_and_play(b(), ids, start)
        }
        Action::PlaySong { id } => player::play_now(b(), id),
        Action::Resume => sessions::resume_music(app),
        Action::Update { act } => updates::act(app, act, listener),
        Action::Widget { press } => widget::press(press, app, listener),
        Action::Play => phone::play(app),
        Action::Pause => phone::pause(app),
        Action::ControlNext => player::next_track(b()),
        Action::ControlPrevious => player::previous_track(b()),
        Action::ControlSeek { ms } => match player::get_player_state(b())?.book {
            Some(key) => books::act(app, BookAction::Seek { key, ms }, listener, || Ok(())),
            None => player::seek_to(b(), ms),
        },
        Action::ControlSkip { forward } => match player::get_player_state(b())?.book {
            Some(key) => books::act(app, BookAction::Skip { key, forward }, listener, || Ok(())),
            None => Ok(()),
        },
        Action::Toggle => {
            if sessions::take_over(app)? {
                Ok(())
            } else if app.player().snapshot().status == PlaybackStatus::Playing {
                phone::pause(app)
            } else {
                phone::play(app)
            }
        }
        Action::Next => sessions::take_over(app).and_then(|_| player::next_track(b())),
        Action::Previous => sessions::take_over(app).and_then(|_| player::previous_track(b())),
        // Android stops players it may want to go on with later: keep the place.
        Action::Stop => phone::pause(app),
        Action::Seek { ms } => sessions::take_over(app).and_then(|_| player::seek_to(b(), ms)),
        Action::Shuffle { on } => player::set_shuffle(b(), on),
        Action::ToggleShuffle => {
            player::set_shuffle(b(), !music(&player::get_player_state(b())?, app)?.shuffle)?;
            refresh(app);
            Ok(())
        }
        Action::NextRepeat => {
            let next = match music(&player::get_player_state(b())?, app)?.repeat {
                Repeat::Off => RepeatMode::All,
                Repeat::All => RepeatMode::One,
                Repeat::One => RepeatMode::Off,
            };
            player::set_repeat(b(), next)?;
            refresh(app);
            Ok(())
        }
        Action::PlayNext { id } => player::insert_next(b(), vec![id]).map(|_| listener.done("Plays next".into())),
        Action::AddToQueue { id } => player::add_to_queue(b(), id).map(|()| listener.done("Added to the queue".into())),
        Action::Unqueue { entry } => sessions::edit_music(app, QueueEdit::Remove(entry)),
        Action::MoveUpNext { from, to } => sessions::edit_music(app, QueueEdit::Move(from as usize, to as usize)),
        Action::ClearUpNext => sessions::edit_music(app, QueueEdit::Clear),
        Action::NewPlaylist { name, smart } => {
            let list = playlists::create(&name, smart, Vec::new(), app.db())?;
            listener.library();
            listener.open(list, smart);
            Ok(())
        }
        Action::Several { songs, act } => {
            let lists = matches!(act, SeveralAction::AddTo { .. } | SeveralAction::NewPlaylist { .. } | SeveralAction::Stars { .. });
            let said = several::act(songs, act, app)?;
            if lists {
                listener.library();
            }
            if let Some(said) = said {
                listener.done(said);
            }
            Ok(())
        }
        Action::RenamePlaylist { id, name } => playlists::rename(id, &name, app.db()).map(|()| listener.library()),
        Action::DeletePlaylist { list } => playlists::delete(&list, app.db()).map(|()| listener.library()),
        Action::RemoveFromPlaylist { keys } => {
            lists::remove_rows(&keys, app.db())?;
            listener.library();
            if keys.len() > 1 {
                listener.done(format!("{} removed", screens::plural(keys.len() as i64, "song", "songs")));
            }
            Ok(())
        }
        Action::MoveInPlaylist { key, to } => {
            let moved = lists::reorder_playlist_track(key, to.into(), app.db());
            // (Also when it failed: the screen has moved it already.)
            listener.library();
            moved
        }
        Action::SaveRules { id, draft } => playlists::save_rules(id, &draft, app.db()).map(|()| listener.library()),
        Action::SaveLyrics { song, text } => words_of::save_lyrics(app.db(), song, text).map(|()| listener.library()),
        Action::PlayFrom { song, ms } => {
            if music(&player::get_player_state(b())?, app)?.now.map(|t| t.song) == Some(song) {
                sessions::take_over(app)?;
            } else {
                player::play_now(b(), song)?;
            }
            player::seek_to(b(), ms)
        }
        Action::TurnLyrics { source, on } => words_of::set_source_enabled(app.db(), source, on).map(|()| listener.library()),
        Action::SetBass { db } => sound::set_tone(Some(db), None, app).map(|()| listener.sound()),
        Action::SetTreble { db } => sound::set_tone(None, Some(db), app).map(|()| listener.sound()),
        Action::SetClarity { choice } => sound::set_clarity(choice, app).map(|()| listener.sound()),
        Action::Compare { on } => { eq::compare(app.player(), on); Ok(()) }
        Action::TurnEqualizer { books, on } => sound::turn(sound::of(books), on, app).map(|()| listener.sound()),
        Action::SetBand { books, band, db } => sound::set_band(sound::of(books), band, db, app).map(|()| listener.sound()),
        Action::PickPreset { books, preset } => sound::choose(sound::of(books), preset, app).map(|()| listener.sound()),
        Action::ResetBands { books } => sound::choose(sound::of(books), Preset::BuiltIn { name: eq::FLAT.into() }, app).map(|()| listener.sound()),
        Action::SavePreset { books, name } => sound::save(sound::of(books), name, app).map(|()| listener.sound()),
        Action::DeletePreset { id } => eq::delete_user_preset(app.db(), id).map(|()| listener.sound()),
        Action::TurnDynamic { books, on } => eq::set_eq_dynamic(app.db(), app.player(), sound::of(books), on).map(|()| listener.sound()),
        Action::SetWidth { books, times } => sound::set_width(sound::of(books), times, app).map(|()| listener.sound()),
        Action::SetCrossfade { seconds } => player::set_crossfade_ms(b(), (seconds * 1000.0) as i64).map(|()| listener.sound()),
        Action::TurnProfile { books, on } => sound::own_output(sound::of(books), on, app).map(|()| listener.sound()),
        Action::Sleep { minutes, fade } => sleep::start(minutes, fade, app),
        Action::CancelSleep => sleep_timer::cancel_sleep_timer(b()).map(|()| listener.done("Sleep timer cancelled".into())),
        Action::ConnectLastfm => lastfm::connect(app, listener),
        Action::LeaveLastfm => lastfm::log_out(app, listener),
        Action::Love { song, on } => lastfm::love(song, on, app, listener),
        Action::ResetStats => {
            stats::reset_all_stats(app.db())?;
            player::emit_state(app);
            listener.library();
            listener.done("Statistics reset".into());
            Ok(())
        }
        Action::Stars { song, stars } => {
            let same = songs_of::get_track(song, app.db())?.rating == i64::from(stars);
            stats::set_rating(b(), song, if same { 0 } else { stars.into() })?;
            refresh(app);
            listener.library();
            Ok(())
        }
        Action::SortBy { tab, option } => {
            screens::set_sort(tab, option, app)?;
            listener.library();
            Ok(())
        }
        Action::OpenTab { tab } => tabs::opened(tab, app.db()),
        Action::ShowTab { tab, on } => tabs::show(tab, on, app.db()).map(|()| listener.library()),
        Action::MoveTab { tab, to } => tabs::move_to(tab, to, app.db()).map(|()| listener.library()),
        Action::Searched { text } => search::remember_search(&text, app.db()),
        Action::PickLook { pick } => looks::set_pick(pick, app.db()).map(|()| new_look(listener)),
        Action::PickMode { mode } => looks::set_mode(mode, app.db()).map(|()| new_look(listener)),
        Action::Turn { switch, on } => looks::set_switch(switch, on, app.db()).map(|()| new_look(listener)),
        Action::SaveTags { target, ids, texts, cover } => {
            let app = b();
            files::ask(listener, "Saving…", move || tags::plan(target, ids, &texts, cover, &app))
        }
        Action::UndoTags { batch } => {
            let app = b();
            files::ask(listener, "Putting the old tags back…", move || tags::undo(batch, &app))
        }
        Action::ShrinkCovers => {
            let app = b();
            files::ask(listener, "Shrinking covers…", move || covers::shrink(&app))
        }
        Action::RestoreCovers => {
            let app = b();
            files::ask(listener, "Putting the original covers back…", move || covers::restore(&app))
        }
        Action::MayWrite { yes } => files::answered(yes, app, listener),
        Action::AddFolder { path } => {
            folders::add_folder(path, b(), app.db())?;
            listener.library();
            scan_aside(app, listener, false)
        }
        Action::RemoveFolder { path } => {
            library::remove(&path, app)?;
            // (Songs that are in another of the folders too come back.)
            scan_aside(app, listener, false)
        }
        Action::AnswerFolder { path, answer } => {
            library::answer(path, answer, app)?;
            listener.library();
            if matches!(answer, FolderAnswer::Add) { scan_aside(app, listener, false) } else { Ok(()) }
        }
        Action::Scan => scan_aside(app, listener, false),
        Action::ReadAgain => scan_aside(app, listener, true),
        Action::CleanUp => library::clean_up(app).map(|t| listener.done(t)),
        Action::TurnPhotos { on } => library::turn_photos(on, app).map(|()| listener.library()),
        Action::ShowFolders { option } => library::show_folders(option, app).map(|()| listener.library()),
        Action::SetSeparators { text } => {
            let changed = library::set_separators(&text, app)?;
            listener.library();
            if changed { scan_aside(app, listener, true) } else { Ok(()) }
        }
        Action::MusicAllowed { storage, cards } => {
            phone::set_storage(Path::new(&storage), cards.into_iter().map(PathBuf::from).collect());
            phone::add_usual_folders(app)?;
            phone::add_books_folder(app)?;
            library::opened(app)?;
            scan_aside(app, listener, false)
        }
        Action::SoundTaken => phone::handle(app, PhoneEvent::SoundTaken),
        Action::SoundBorrowed => phone::handle(app, PhoneEvent::SoundBorrowed),
        Action::SoundReturned => phone::handle(app, PhoneEvent::SoundReturned),
        Action::Unplugged => phone::handle(app, PhoneEvent::Unplugged),
        Action::SoundGoesTo { output } => phone::handle(app, PhoneEvent::Route(output.into())).map(|()| listener.sound()),
    }
}

/// All tags are being read again, not only those of new songs.
static READING_ALL: AtomicBool = AtomicBool::new(false);

/// On a thread of its own: the player's buttons keep working meanwhile. `all`:
/// reads the songs Halo knows again too.
fn scan_aside(app: &Backend, listener: &Arc<dyn Listener>, all: bool) -> Result<(), String> {
    let (app, listener) = (app.clone(), Arc::clone(listener));
    std::thread::Builder::new()
        .name("halo-scan".into())
        .spawn(move || {
            // (Both apps look when they open: one after the other.)
            static ONE: Mutex<()> = Mutex::new(());
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            READING_ALL.store(all, Ordering::Relaxed);
            let books = || match audiobooks::get_settings(app.db())? {
                s if s.enabled && !s.folders.is_empty() => audiobooks::rescan(app.clone()).map(|_| ()),
                _ => Ok(()),
            };
            if let Err(e) = scan::scan_library(app.clone(), all).and_then(|_| books()) {
                listener.problem(e);
                listener.scanning(None);
            }
            // (The end of a scan that went well comes through `listen`, after
            // the last of its progress.)
            listener.library();
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn new_look(listener: &Arc<dyn Listener>) {
    listener.look();
    listener.widgets(false);
}

/// The waiting music may have changed: look again.
static WAITING_STALE: AtomicBool = AtomicBool::new(false);

/// Shows a change that isn't the player's own.
fn refresh(app: &Backend) {
    WAITING_STALE.store(true, Ordering::Relaxed);
    player::emit_state(app);
}

/// Halo's own player: the music, also while a book plays.
fn music(s: &FullPlayerState, app: &Backend) -> Result<PlayerView, String> {
    let Some(w) = sessions::waiting_music(app)? else {
        let mut v = view(s);
        if s.player.track_id.is_none() && v.now.is_some() {
            v.position_ms = sessions::saved_position(app)? as u64;
        }
        return Ok(v);
    };
    let mut waiting = s.clone();
    waiting.player.status = PlaybackStatus::Paused;
    waiting.player.position_ms = w.position_ms as u64;
    waiting.player.duration_ms = None;
    waiting.player.speed = 1.0;
    waiting.current_track = w.track;
    waiting.shuffle = w.shuffle;
    waiting.repeat = w.repeat;
    Ok(view(&waiting))
}

/// What Android's controls show of a book: its chapter as the song.
fn book_controls(s: &FullPlayerState, now: &BookNow, app: &Backend) -> Result<PlayerView, String> {
    let v = view(s);
    let file = v.now.as_ref().map_or(0, |n| n.song);
    Ok(PlayerView {
        now: Some(Playing {
            // Each chapter one of its own, though several can share a file.
            song: file * 10_000 + i64::from(now.chapter),
            title: now.chapter_title.clone(),
            artist: now.title.clone(),
            album: now.title.clone(),
            cover: now.cover.clone(),
            length_ms: now.length_ms,
            stars: 0,
            format: String::new(),
            more: String::new(),
        }),
        position_ms: now.ms,
        book: Some(books::keys(&now.key, app)?),
        ..v
    })
}

/// A book plays; the queue's place and length; shuffle; the song.
type Place = (bool, Option<i64>, i64, bool, Option<i64>);

/// Passes on what the backend reports.
fn listen(backend: &Backend, listener: Arc<dyn Listener>) -> Result<(), String> {
    let mut events = backend.take_events().ok_or("Halo is already running")?;
    let app = backend.clone();
    std::thread::Builder::new()
        .name("halo-events".into())
        .spawn(move || {
            let mut shown: Option<(PlayerView, Instant)> = None;
            let mut place: Option<Place> = None;
            let mut covers = None;
            let mut song: Option<PlayerView> = None;
            let mut book: Option<Option<BookNow>> = None;
            let mut file = None;
            let mut widgets = widget::Shown::default();
            let mut next = None;
            while let Some(event) = next.take().or_else(|| events.blocking_recv()) {
                match event {
                    BackendEvent::PlayerState(mut s) => {
                        // Several wait: only how it is now counts.
                        while let Ok(later) = events.try_recv() {
                            match later {
                                BackendEvent::PlayerState(newer) => s = newer,
                                other => {
                                    next = Some(other);
                                    break;
                                }
                            }
                        }
                        let at = s.book.clone().map(|b| (b, s.player.track_id));
                        if file != at {
                            // The file before may be done, or the book was left at its place.
                            file = at;
                            books::heard_on();
                            listener.books(audiobooks::get_settings(app.db()).is_ok_and(|s| s.enabled));
                        }
                        // (The waiting music doesn't move: read once.)
                        let stale = WAITING_STALE.swap(false, Ordering::Relaxed);
                        let v = match &song {
                            Some(v) if s.book.is_some() && !stale && place.as_ref().is_some_and(|(b, ..)| *b) => v.clone(),
                            _ => music(&s, &app).unwrap_or_else(|_| view(&s)),
                        };
                        let b = books::now(&s, &app).unwrap_or(None);
                        let now = match s.book {
                            Some(_) => (true, None, 0, v.shuffle, v.now.as_ref().map(|n| n.song)),
                            None => (false, s.current_index, s.queue_length, s.shuffle, v.now.as_ref().map(|n| n.song)),
                        };
                        if place.as_ref() != Some(&now) {
                            place = Some(now);
                            listener.queue();
                        }
                        let cover = Some((v.now.as_ref().and_then(|n| n.cover.clone()), b.as_ref().and_then(|b| b.cover.clone())));
                        if covers != cover {
                            covers = cover;
                            listener.look();
                        }
                        let c = match (&s.book, &b) {
                            (Some(_), Some(b)) => book_controls(&s, b, &app).unwrap_or_else(|_| view(&s)),
                            _ => v.clone(),
                        };
                        if !shown.as_ref().is_some_and(|(old, at)| goes_on(old, at.elapsed(), &c)) {
                            shown = Some((c.clone(), Instant::now()));
                            listener.controls(c);
                        }
                        if let Some(ring) = widgets.next(&v, b.as_ref()) {
                            listener.widgets(ring);
                        }
                        if song.as_ref() != Some(&v) {
                            song = Some(v.clone());
                            listener.player(v);
                        }
                        if book.as_ref() != Some(&b) {
                            if book.as_ref().map(|b| b.as_ref().map(|b| (&b.key, b.chapter))) != Some(b.as_ref().map(|b| (&b.key, b.chapter))) {
                                listener.books(audiobooks::get_settings(app.db()).is_ok_and(|s| s.enabled));
                            }
                            book = Some(b.clone());
                            listener.book(b);
                        }
                    }
                    BackendEvent::LibraryChanged => {
                        books::forget();
                        listener.books(audiobooks::get_settings(app.db()).is_ok_and(|s| s.enabled));
                        listener.library();
                        // (The song's cover may be another: its colours too.)
                        new_look(&listener);
                        refresh(&app);
                    }
                    BackendEvent::BookProgress => {
                        books::heard_on();
                        listener.books(audiobooks::get_settings(app.db()).is_ok_and(|s| s.enabled));
                        refresh(&app);
                    }
                    BackendEvent::ComposerImage { .. } => listener.photo(),
                    BackendEvent::EqStateChanged => listener.sound(),
                    BackendEvent::SleepTimer(_) => listener.sleep(),
                    BackendEvent::ScanProgress(p) => {
                        listener.scanning((!p.done).then(|| {
                            let count = format!("{} of {} songs", p.current, p.total);
                            let what = if READING_ALL.load(Ordering::Relaxed) { "Reading all tags again" } else { "Looking for new songs" };
                            Scanning { text: format!("{what}: {count}"), count }
                        }));
                    }
                    _ => {}
                }
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Off by more than this, the position jumped.
const JUMP_MS: u64 = 1000;

/// Is `new` just `old`, played on for `since`?
fn goes_on(old: &PlayerView, since: Duration, new: &PlayerView) -> bool {
    let on = if old.is_playing { (since.as_millis() as f32 * old.speed) as u64 } else { 0 };
    let expected = old.position_ms + on;
    let same = PlayerView { position_ms: old.position_ms, ..new.clone() } == *old;
    same && expected.abs_diff(new.position_ms) <= JUMP_MS
}

fn view(s: &FullPlayerState) -> PlayerView {
    PlayerView {
        now: s.current_track.as_ref().map(|t| (t, title(t.title.clone(), &t.file_path))).map(|(t, title)| Playing {
            song: t.track_id,
            more: screens::more(&title),
            title,
            artist: screens::people(&t.artists),
            album: t.album_name.clone().unwrap_or_default(),
            cover: t.album_art_path.clone(),
            length_ms: t.duration_ms.and_then(|ms| u64::try_from(ms).ok()).filter(|ms| *ms > 0).or(s.player.duration_ms).unwrap_or(0),
            stars: t.rating.clamp(0, 5) as u8,
            format: screens::quality(&t.file_path, t.bitrate, metadata::bit_depth(&t.file_path), t.sample_rate),
        }),
        is_playing: s.player.status == PlaybackStatus::Playing,
        position_ms: s.player.position_ms,
        speed: s.player.speed,
        shuffle: s.shuffle,
        repeat: match s.repeat {
            RepeatMode::Off => Repeat::Off,
            RepeatMode::All => Repeat::All,
            RepeatMode::One => Repeat::One,
        },
        repeat_text: match s.repeat {
            RepeatMode::Off => "Off",
            RepeatMode::All => "All",
            RepeatMode::One => "This song",
        }
        .into(),
        book: None,
    }
}

/// A position or length as people read it: 3:07, 1:02:45.
#[uniffi::export]
pub fn clock(ms: u64) -> String {
    let (h, m, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// "1:36 of 4:12"
#[uniffi::export]
pub fn clock_of(ms: u64, length_ms: u64) -> String {
    format!("{} of {}", clock(ms), clock(length_ms))
}

/// The title, or the file's name without one.
fn title(title: Option<String>, file: &str) -> String {
    title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
        Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(position_ms: u64, is_playing: bool) -> PlayerView {
        PlayerView { now: None, is_playing, position_ms, speed: 1.0, shuffle: false, repeat: Repeat::Off, repeat_text: String::new(), book: None }
    }

    #[test]
    fn controls_hear_only_of_changes_and_jumps() {
        let s = Duration::from_secs(10);
        assert!(goes_on(&at(5_000, true), s, &at(15_200, true)));
        assert!(!goes_on(&at(5_000, true), s, &at(60_000, true)), "a seek");
        assert!(!goes_on(&at(5_000, true), s, &at(15_000, false)), "paused");
        assert!(goes_on(&at(5_000, false), s, &at(5_000, false)));
        let fast = |p| PlayerView { speed: 2.0, ..at(p, true) };
        assert!(goes_on(&fast(0), s, &fast(20_000)), "a book at 2x");
    }

    #[test]
    fn texts() {
        assert_eq!(clock(187_900), "3:07");
        assert_eq!(clock(3_765_000), "1:02:45");
    }

    #[test]
    fn songs_without_a_title_show_their_file() {
        assert_eq!(title(None, "/m/01 Intro.mp3"), "01 Intro");
        assert_eq!(title(Some(" ".into()), "/m/a.b.flac"), "a.b");
        assert_eq!(title(Some("Roja".into()), "/m/x.mp3"), "Roja");
    }
}
