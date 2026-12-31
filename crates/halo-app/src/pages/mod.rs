//! Routed pages — one file per page / tab:
//!
//! | Route | File |
//! |---|---|
//! | Home | `home.rs` |
//! | All Songs (Library → Songs tab) | `songs.rs` (table: `tracks.rs`) |
//! | Recently Played | `recently_played.rs` |
//! | Most Played | `most_played.rs` |
//! | Albums | `albums.rs` |
//! | Library tabs + standalone pages | `library/{artists,album_artists,composers,genres,years}.rs` |
//! | Folders | `folders.rs` |
//! | Playlists | `playlists.rs` |
//! | Playlist detail | `playlist_detail.rs` |
//! | Smart playlist detail | `smart_playlist.rs` |
//! | Audiobooks, a book, the book player | `audiobooks.rs` |
//! | Settings tabs | `settings/*.rs` |
//! | Dialogs | `dialogs.rs`, `metadata.rs` |
//!
//! This module holds the shared [`Pages`] state, the page [`Msg`] enum and
//! dispatch by route.

pub mod albums;
pub mod audiobooks;
pub mod common;
pub mod composer_image;
pub mod dialogs;
pub mod folders;
pub mod home;
pub mod library;
pub mod most_played;
pub mod playlist_detail;
pub mod playlists;
pub mod recently_played;
pub mod settings;
pub mod smart_playlist;
pub mod songs;
pub mod tracks;

use halo_backend::commands::eq::EqConfig;
use halo_backend::commands::library::{FolderTrack, Track, TracksQuery};
use halo_backend::scanner::ScanProgress;
use iced::{event, mouse, Element, Subscription, Task};

use crate::app::{fire, Halo, Message};
use crate::route::{LibraryTab, Route};

#[derive(Default)]
pub struct Pages {
    pub scroll: common::ScrollMemory,
    pub home: home::HomeState,
    /// Songs in the library (None until counted): empty-library states.
    pub library_count: Option<i64>,
    pub songs: tracks::TrackList,
    pub songs_query: Option<TracksQuery>,
    /// The "Change image" dialog of a composer's page.
    pub composer_image: Option<composer_image::State>,
    /// Composers / album artists of the open album page (album name, credits).
    pub album_credits: Option<(String, halo_backend::commands::library::AlbumCredits)>,
    pub recent: tracks::TrackList,
    pub most: tracks::TrackList,
    pub library: library::LibraryState,
    pub folders: folders::FoldersState,
    pub playlists: playlists::PlaylistsState,
    pub playlist: playlist_detail::DetailState,
    pub smart: smart_playlist::SmartState,
    pub settings: settings::SettingsState,
    pub audiobooks: audiobooks::AbState,
    pub dialog: Option<dialogs::Dialog>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Scrolled(String, f32, f32),
    StarHover(Option<(i64, u8)>),

    HomeLoaded(Result<halo_backend::commands::library::HomeShelves, String>),
    /// Home's resume cards.
    Sessions(Result<halo_backend::commands::sessions::Sessions, String>),
    Resume(home::Resume),
    /// "Add this folder?" for songs played from outside.
    Suggestion(Result<Option<halo_backend::commands::folders::Suggestion>, String>),
    HomeSuggestion(home::SMsg),
    LibraryCount(i64),
    SongsLoaded(TracksQuery, Result<Vec<Track>, String>),
    AlbumCredits(String, Result<halo_backend::commands::library::AlbumCredits, String>),
    RecentLoaded(Result<Vec<Track>, String>),
    MostLoaded(Result<Vec<Track>, String>),
    Library(library::LMsg),
    PlayAll(Vec<i64>),
    AddToPlaylist(Vec<i64>),
    /// ⓘ on a song: the read-only song info view.
    ShowInfo(i64),
    InfoLoaded(Result<Box<halo_backend::commands::tag_editor::SongInfo>, String>),
    /// "Edit tags" in the info view: the tag editor on that song (id, album).
    InfoEditTags(i64),
    CopyText(String),
    ComposerImage(composer_image::Msg),

    LibraryLoaded(library::Loaded),
    PlayAlbum(String),

    FoldersLoaded(Result<Vec<FolderTrack>, String>),
    FolderTracks(String, Result<Vec<Track>, String>),
    /// Play / shuffle a folder and everything under it.
    PlayDir(String, bool),


    Playlists(playlists::PMsg),
    PlaylistDetail(playlist_detail::DMsg),
    Smart(smart_playlist::SMsg),
    Settings(settings::Msg),
    Audiobooks(audiobooks::AMsg),
    Dialog(dialogs::DMsg),
}

pub fn update(app: &mut Halo, msg: Msg) -> Task<Message> {
    match msg {
        Msg::Scrolled(key, offset, viewport) => {
            app.pages.scroll.set(key, offset, viewport);
            Task::none()
        }
        Msg::StarHover(h) => {
            app.pages.songs.star_hover = h;
            app.pages.recent.star_hover = h;
            app.pages.most.star_hover = h;
            app.pages.folders.dir_tracks.star_hover = h;
            Task::none()
        }

        Msg::LibraryCount(n) => {
            app.pages.library_count = Some(n);
            Task::none()
        }
        Msg::HomeLoaded(r) => {
            home::on_loaded(app, r);
            Task::none()
        }
        Msg::Sessions(r) => {
            home::on_sessions(app, r);
            Task::none()
        }
        Msg::Resume(r) => home::resume(app, r),
        Msg::Suggestion(r) => {
            home::on_suggestion(app, r);
            Task::none()
        }
        Msg::HomeSuggestion(m) => home::update_suggestion(app, m),
        Msg::AlbumCredits(album, r) => {
            match r {
                Ok(c) => {
                    let shown: Vec<String> = c.composers.iter().take(1).cloned().collect();
                    app.pages.album_credits = Some((album, c));
                    return app.want_composer_images(shown);
                }
                Err(e) => eprintln!("album credits: {e}"),
            }
            Task::none()
        }
        Msg::SongsLoaded(q, r) => {
            // Ignore stale responses for a previous filter / sort.
            if let Route::Songs(cur) = app.route() {
                if *cur != q {
                    return Task::none();
                }
            }
            let first = !app.pages.songs.loaded || app.pages.songs_query.as_ref() != Some(&q);
            app.pages.songs_query = Some(q);
            set_list(&mut app.pages.songs, r);
            if first {
                app.pages.scroll.restore(&app.route().scroll_key())
            } else {
                Task::none()
            }
        }
        Msg::RecentLoaded(r) => {
            set_list(&mut app.pages.recent, r);
            Task::none()
        }
        Msg::MostLoaded(r) => {
            set_list(&mut app.pages.most, r);
            Task::none()
        }
        Msg::Library(m) => library::update(app, m),
        Msg::PlayAll(ids) => {
            if ids.is_empty() {
                return Task::none();
            }
            fire(&app.backend, move |b| {
                halo_backend::commands::player::set_shuffle(b.clone(), false)?;
                halo_backend::commands::player::set_queue_and_play(b, ids, 0)
            })
        }
        Msg::AddToPlaylist(ids) => dialogs::open_add_to_playlist(app, ids),
        Msg::ShowInfo(id) => crate::app::bg(
            &app.backend,
            move |b| halo_backend::commands::tag_editor::song_info(b.db(), id).map(Box::new),
            |r| Message::Page(Msg::InfoLoaded(r)),
        ),
        Msg::InfoLoaded(r) => {
            match r {
                Ok(info) => app.pages.dialog = Some(dialogs::Dialog::Info(info)),
                Err(e) => eprintln!("song info: {e}"),
            }
            Task::none()
        }
        Msg::InfoEditTags(id) => {
            app.pages.dialog = None;
            crate::components::tag_editor::open_song(app, id)
        }
        Msg::CopyText(s) => iced::clipboard::write(s),
        Msg::ComposerImage(m) => composer_image::update(app, m),

        Msg::LibraryLoaded(l) => {
            let composers = matches!(l, library::Loaded::Composers(_));
            library::on_loaded(app, l);
            if composers {
                // Photos for the composers, in the order they're shown.
                let names = app.pages.library.composers.items.iter().map(|c| c.name.clone()).collect();
                return app.want_composer_images(names);
            }
            Task::none()
        }
        Msg::PlayAlbum(name) => albums::play_album(app, name),

        Msg::FoldersLoaded(r) => folders::on_loaded(app, r),
        Msg::FolderTracks(path, r) => {
            folders::on_dir_tracks(app, path, r);
            Task::none()
        }
        Msg::PlayDir(path, shuffle) => folders::play(app, path, shuffle),


        Msg::Playlists(m) => playlists::update(app, m),
        Msg::PlaylistDetail(m) => playlist_detail::update(app, m),
        Msg::Smart(m) => smart_playlist::update(app, m),
        Msg::Settings(m) => settings::update(app, m),
        Msg::Audiobooks(m) => audiobooks::update(app, m),
        Msg::Dialog(m) => dialogs::update(app, m),
    }
}

fn set_list(l: &mut tracks::TrackList, r: Result<Vec<Track>, String>) {
    l.loading = false;
    l.loaded = true;
    match r {
        Ok(v) => {
            l.tracks = v;
            l.error = None;
        }
        Err(e) => l.error = Some(e),
    }
}

/// Resolve "remembered tab" routes (`/library`, `/settings` without `?tab=`)
/// and remember the Library tab being shown.
fn normalize_route(app: &mut Halo) {
    match app.route().clone() {
        Route::Library(None) => {
            let route = library::tab_route(app, app.pages.library.last_tab);
            app.history.replace(route);
        }
        // Tabs with their own routes.
        Route::Library(Some(tab @ (LibraryTab::Songs | LibraryTab::Albums | LibraryTab::Folders))) => {
            let route = library::tab_route(app, tab);
            app.history.replace(route);
        }
        Route::Settings(None) => {
            let tab = app.pages.settings.last_tab;
            app.history.replace(Route::Settings(Some(tab)));
        }
        Route::Settings(Some(tab)) => app.pages.settings.last_tab = tab,
        _ => {}
    }
    if let Some(tab) = app.route().library_tab() {
        app.pages.library.last_tab = tab;
    }
    if let Route::Songs(q) = app.route() {
        if crate::route::is_all_songs(q) {
            app.pages.library.songs_query = q.clone();
        }
    }
}

/// Load whatever the current route needs and restore its scroll position.
pub fn on_enter(app: &mut Halo) -> Task<Message> {
    app.pages.library.menu = None;
    normalize_route(app);
    let route = app.route().clone();
    let restore = app.pages.scroll.restore(&scroll_key_for(&route));
    let load = match &route {
        Route::Home => home::load(app),
        Route::Songs(q) => songs::load(app, q.clone()),
        Route::RecentlyPlayed => recently_played::load(app),
        Route::MostPlayed => most_played::load(app),
        Route::Albums => library::load(app, library::Kind::Albums),
        Route::Library(Some(tab)) => match library::Kind::of(*tab) {
            Some(kind) => library::load(app, kind),
            None => Task::none(),
        },
        Route::Library(None) => Task::none(),
        Route::Artists => library::load(app, library::Kind::Artists),
        Route::AlbumArtists => library::load(app, library::Kind::AlbumArtists),
        Route::Composers => library::load(app, library::Kind::Composers),
        Route::Genres => library::load(app, library::Kind::Genres),
        Route::Years => library::load(app, library::Kind::Years),
        Route::Folders | Route::Folder(_) => folders::load(app),
        Route::Playlists => playlists::load(app),
        Route::Playlist(id) => playlist_detail::load(app, *id),
        Route::SmartPlaylist(id) => smart_playlist::load(app, *id),
        Route::Settings(tab) => settings::on_enter(app, tab.unwrap_or_default()),
        Route::Audiobooks | Route::Audiobook(_) => audiobooks::on_enter(app),
    };
    Task::batch([load, restore])
}

fn scroll_key_for(route: &Route) -> String {
    match route {
        Route::Library(Some(tab)) => format!("library:{tab:?}"),
        _ => route.scroll_key(),
    }
}

pub fn on_navigate(app: &mut Halo, _prev: Route) -> Task<Message> {
    on_enter(app)
}

/// Count the library's songs (startup and after it changes).
pub fn load_library_count(app: &Halo) -> Task<Message> {
    crate::app::bg(
        &app.backend,
        |b| halo_backend::commands::library::track_count(b.db()).unwrap_or(0),
        |n| Message::Page(Msg::LibraryCount(n)),
    )
}

/// `library-changed`: reload what's on screen.
pub fn on_library_changed(app: &mut Halo) -> Task<Message> {
    let count = load_library_count(app);
    let reload = match app.route() {
        Route::SmartPlaylist(_) => smart_playlist::reload_tracks(app),
        Route::Settings(_) => Task::none(),
        _ => on_enter(app),
    };
    Task::batch([count, reload])
}

/// A playlist was created / renamed / changed: refresh the list next time.
pub fn on_playlists_changed(app: &mut Halo) -> Task<Message> {
    app.pages.playlists.loaded = false;
    if matches!(app.route(), Route::Playlists) {
        playlists::load(app)
    } else {
        Task::none()
    }
}

/// A book's progress moved (files completed, another file).
pub fn on_book_progress(app: &mut Halo) -> Task<Message> {
    match app.route() {
        Route::Home => home::load_sessions(app),
        _ => audiobooks::on_progress(app),
    }
}

/// A confirm dialog was accepted.
pub fn on_confirm(app: &mut Halo, action: dialogs::ConfirmAction) -> Task<Message> {
    match action {
        dialogs::ConfirmAction::DeletePlaylist(id) => playlist_detail::delete_now(app, id),
        dialogs::ConfirmAction::ResetStats | dialogs::ConfirmAction::ClearDatabase => {
            settings::on_confirm(app, action)
        }
        dialogs::ConfirmAction::RestoreCovers => settings::library::restore_covers(app),
        // The settings page shows how the scan goes.
        dialogs::ConfirmAction::Rescan { books: true } => Task::batch([
            app.update(Message::Navigate(Route::Settings(Some(crate::route::SettingsTab::Audiobooks)))),
            settings::audiobooks::update(app, settings::audiobooks::Msg::Rescan),
        ]),
        dialogs::ConfirmAction::Rescan { books: false } => Task::batch([
            app.update(Message::Navigate(Route::Settings(Some(crate::route::SettingsTab::Library)))),
            settings::library::update(app, settings::library::Msg::Scan),
        ]),
    }
}


pub fn on_scan_progress(app: &mut Halo, p: ScanProgress) -> Task<Message> {
    settings::on_scan_progress(app, p)
}

pub fn on_eq_changed(app: &mut Halo, cfg: EqConfig) -> Task<Message> {
    settings::on_eq_changed(app, cfg)
}

pub fn on_rating_changed(app: &mut Halo, track_id: i64, rating: i64) -> Task<Message> {
    app.pages.songs.set_rating(track_id, rating);
    app.pages.recent.set_rating(track_id, rating);
    app.pages.most.set_rating(track_id, rating);
    app.pages.folders.dir_tracks.set_rating(track_id, rating);
    Task::none()
}

/// A dialog (add to playlist, confirm, metadata editor) is open.
pub fn has_dialog(app: &Halo) -> bool {
    app.pages.dialog.is_some() || composer_image::is_open(app)
        || crate::components::tag_editor::has_dialog(app)
        || app.updater.open
}

pub fn on_escape(app: &mut Halo) -> Task<Message> {
    if app.pages.composer_image.take().is_some() {
        return Task::none();
    }
    if dialogs::on_escape(app) {
        return Task::none();
    }
    if crate::components::tag_editor::on_escape(app) {
        return Task::none();
    }
    if app.updater.open {
        return app.update(Message::Updater(crate::components::updater::Msg::Close));
    }
    if app.pages.library.menu.take().is_some() {
        return Task::none();
    }
    let pl = &mut app.pages.playlists;
    if pl.menu_open || pl.creating.is_some() {
        pl.menu_open = false;
        pl.creating = None;
        return Task::none();
    }
    if app.pages.playlist.editing {
        app.pages.playlist.editing = false;
    }
    if app.now_playing.sleep_open {
        app.now_playing.sleep_open = false;
    }
    Task::none()
}

pub fn on_ctrl_enter(app: &mut Halo) -> Task<Message> {
    crate::components::tag_editor::on_ctrl_enter(app)
}

pub fn subscription(app: &Halo) -> Option<Subscription<Message>> {
    let mut subs = vec![];
    if playlist_detail::dragging(app) {
        subs.push(event::listen_with(|e, _, _| match e {
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(
                Message::Page(Msg::PlaylistDetail(playlist_detail::DMsg::DragEnd)),
            ),
            _ => None,
        }));
    }
    if let Some(s) = settings::subscription(app) {
        subs.push(s);
    }
    (!subs.is_empty()).then(|| Subscription::batch(subs))
}

pub fn overlay(app: &Halo) -> Option<Element<'_, Message>> {
    if let Some(st) = app.pages.composer_image.as_ref() {
        return Some(composer_image::view(app, st));
    }
    crate::components::tag_editor::view::overlay(app)
        .or_else(|| dialogs::view(app))
        .or_else(|| crate::components::updater::view(app))
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    match app.route() {
        Route::Home => home::view(app),
        Route::Songs(q) => library::tabbed(app, crate::route::filter_tab(q), songs::view(app, q)),
        Route::RecentlyPlayed => recently_played::view(app),
        Route::MostPlayed => most_played::view(app),
        Route::Albums => library::tabbed(
            app,
            LibraryTab::Albums,
            albums::grid(app, app.route().scroll_key(), None),
        ),
        Route::Library(tab) => library::view_library(app, tab.unwrap_or_default()),
        Route::Artists => library::artists::view(app),
        Route::AlbumArtists => library::album_artists::view(app),
        Route::Composers => library::composers::view(app),
        Route::Genres => library::genres::view(app),
        Route::Years => library::years::view(app),
        Route::Folders | Route::Folder(_) => library::tabbed(app, LibraryTab::Folders, folders::view(app)),
        Route::Playlists => playlists::view(app),
        Route::Playlist(_) => playlist_detail::view(app),
        Route::SmartPlaylist(_) => smart_playlist::view(app),
        Route::Settings(tab) => settings::view(app, tab.unwrap_or_default()),
        Route::Audiobooks => audiobooks::books_view(app),
        Route::Audiobook(k) => audiobooks::book_view(app, k),
    }
}
