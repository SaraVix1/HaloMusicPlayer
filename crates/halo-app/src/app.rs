//! Application state, message routing and window management.

use std::time::Duration;

use halo_backend::audio::PlaybackStatus;
use halo_backend::commands::{self, player::FullPlayerState};
use halo_backend::{Backend, BackendEvent, APP_NAME};
use halo_core::queue::RepeatMode;
use iced::keyboard::{self, key, Key, Modifiers};
use iced::widget::{column, container, mouse_area, row, stack};
use iced::{event, mouse, window, Element, Length, Point, Size, Subscription, Task, Theme};

use crate::components::{context_menu, drop, fullscreen, lyrics, mini, now_playing, palette, sidebar, tag_editor, title_bar, side_panel, tagsmith, updater};
use crate::pages;
use crate::route::{History, Route};
use crate::theme;
use crate::tray::{self, TrayAction};

/// Run `f` on the blocking thread pool and deliver its result to `then`.
pub fn bg<T, M>(
    backend: &Backend,
    f: impl FnOnce(Backend) -> T + Send + 'static,
    then: impl FnOnce(T) -> M + Send + 'static,
) -> Task<M>
where
    T: Send + 'static,
    M: Send + 'static,
{
    let b = backend.clone();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || f(b))
                .await
                .expect("background task panicked")
        },
        then,
    )
}

/// Fire-and-forget backend call; errors are logged.
pub fn fire(
    backend: &Backend,
    f: impl FnOnce(Backend) -> Result<(), String> + Send + 'static,
) -> Task<Message> {
    bg(backend, f, |r| match r {
        Ok(()) => Message::Noop,
        Err(e) => Message::Error(e),
    })
}

#[derive(Debug, Clone)]
pub enum Message {
    Noop,
    /// Accent picked from a track's art (track id, colour or none).
    AccentPicked(Option<i64>, Option<iced::Color>),
    /// Redraw tick while a cover / accent fade runs.
    FadeTick,
    /// Cover thumbnails finished: redraw to show them (`thumbs`).
    ThumbsReady,
    Error(String),
    Backend(BackendEvent),
    /// Every saved composer photo (startup).
    ComposerImages(std::collections::HashMap<String, Option<String>>),

    // Navigation
    Navigate(Route),
    ReplaceRoute(Route),
    Back,
    Forward,

    // Windows
    WindowOpened(window::Id),
    WindowEvent(window::Id, window::Event),
    CloseRequested(window::Id),
    /// Close button with "minimize to tray": is there a tray to hide into?
    CloseToTray(bool),
    DragWindow(window::Id),
    ResizeWindow(window::Id, window::Direction),
    Minimize,
    ToggleMaximize,
    MainMaximized(bool),
    CloseMain,
    OpenMini,

    // Input / system
    Key(Key, Modifiers, window::Id),
    SystemTheme(iced::theme::Mode),
    Tray(TrayAction),

    // Player transport (shared by now-playing bar, mini player, tray, pages)
    Player(PlayerCmd),

    NowPlaying(now_playing::Msg),
    Fullscreen(fullscreen::Msg),
    SidePanel(side_panel::Msg),
    Context(context_menu::Msg),
    Drop(drop::Msg),
    Mini(mini::Msg),
    Lyrics(lyrics::Msg),
    Palette(palette::Msg),
    TagEditor(tag_editor::Msg),
    Updater(updater::Msg),
    Tagsmith(tagsmith::Msg),
    Page(pages::Msg),
}

#[derive(Debug, Clone)]
pub enum PlayerCmd {
    TogglePlay,
    Next,
    Previous,
    Seek(u64),
    SetVolume(f32),
    ToggleMute,
    SetShuffle(bool),
    CycleRepeat,
    SetRating(i64, i64),
    PlayQueueIndex(i64),
    PlayTracks(Vec<i64>, i64),
    ShufflePlay(Vec<i64>),
}

pub struct Halo {
    pub backend: Backend,
    pub main_id: Option<window::Id>,
    pub main_size: Size,
    pub main_visible: bool,
    pub mini_id: Option<window::Id>,

    pub theme_pref: String,
    /// Settings → Appearance → "Accent from album art".
    pub accent_from_art: bool,
    /// Settings → Appearance → Renderer (saved; applies at next launch).
    pub renderer: crate::renderer::Renderer,
    /// Window corners / buttons (Settings → Appearance → Window).
    pub chrome: crate::chrome::Chrome,
    pub main_maximized: bool,
    /// Cover cross-fade and accent glide on song change.
    pub fades: crate::fade::Fades,
    pub system_mode: iced::theme::Mode,

    pub player: FullPlayerState,
    pub history: History,

    pub now_playing: now_playing::State,
    pub mini: mini::State,
    pub lyrics: lyrics::State,
    pub fullscreen: fullscreen::State,
    pub side_panel: side_panel::State,
    pub context: context_menu::State,
    pub drop: drop::State,
    pub palette: palette::State,
    pub tag_editor: tag_editor::State,
    /// A newer version of Halo (sidebar button, dialog, Settings → General).
    pub updater: updater::State,
    pub tagsmith: tagsmith::State,
    /// Composer photos by folded name (`None`: none found / removed).
    pub composer_images: std::collections::HashMap<String, Option<String>>,
    pub pages: pages::Pages,
    media_started: bool,
}

fn empty_state() -> FullPlayerState {
    FullPlayerState {
        player: halo_backend::audio::PlayerState::default(),
        current_index: None,
        queue_length: 0,
        shuffle: false,
        repeat: RepeatMode::Off,
        crossfade_ms: 0,
        current_track: None,
        sleep_timer: commands::sleep_timer::SleepTimerInfo {
            active: false,
            end_of_song: false,
            remaining_secs: None,
            fade: false,
        },
        book: None,
        temporary: false,
    }
}

pub fn main_window_settings() -> window::Settings {
    window::Settings {
        size: Size::new(1200.0, 750.0),
        min_size: Some(Size::new(900.0, 600.0)),
        decorations: false,
        // Painted rounded corners need a see-through window (Windows rounds via DWM).
        transparent: crate::chrome::paints_corners(),
        visible: true,
        exit_on_close_request: false,
        icon: crate::app_icon(),
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: halo_backend::APP_IDENTIFIER.into(),
            ..Default::default()
        },
        #[cfg(windows)]
        platform_specific: window::settings::PlatformSpecific {
            undecorated_shadow: true,
            ..Default::default()
        },
        ..window::Settings::default()
    }
}

/// `app_state` key for Settings → Appearance → "Accent from album art".
pub const ACCENT_PREF: &str = "ui.accent_from_art";

impl Halo {
    pub fn new(backend: Backend) -> (Self, Task<Message>) {
        halo_backend::profile::mark("Halo::new");
        let theme_pref = backend.initial_theme().to_string();
        let player = commands::player::get_player_state(backend.clone()).unwrap_or_else(|_| empty_state());
        let (main_id, open) = window::open(main_window_settings());
        let mut app = Self {
            backend: backend.clone(),
            main_id: Some(main_id),
            main_size: Size::new(1200.0, 750.0),
            main_visible: true,
            mini_id: None,
            theme_pref,
            fades: crate::fade::Fades::default(),
            accent_from_art: commands::ui::get_pref(ACCENT_PREF.into(), backend.db())
                .ok()
                .flatten()
                .as_deref()
                != Some("false"),
            renderer: crate::renderer::Renderer::from_pref(
                commands::ui::get_pref(crate::renderer::PREF.into(), backend.db()).ok().flatten().as_deref(),
            ),
            chrome: crate::chrome::Chrome::from_prefs(|k| {
                commands::ui::get_pref(k.into(), backend.db()).ok().flatten()
            }),
            main_maximized: false,
            system_mode: iced::theme::Mode::Dark,
            player,
            history: History::default(),
            now_playing: now_playing::State::default(),
            mini: mini::State::default(),
            lyrics: lyrics::State::default(),
            fullscreen: fullscreen::State::default(),
            side_panel: side_panel::State::from_prefs(&backend),
            context: context_menu::State::default(),
            drop: drop::State::default(),
            palette: palette::State::default(),
            tag_editor: tag_editor::State::default(),
            updater: updater::State::default(),
            tagsmith: tagsmith::State::default(),
            composer_images: Default::default(),
            pages: pages::Pages {
                library: pages::library::LibraryState::new(&backend),
                audiobooks: pages::audiobooks::AbState {
                    settings: pages::audiobooks::load_settings(&backend),
                    ..Default::default()
                },
                ..Default::default()
            },
            media_started: false,
        };
        app.apply_theme();
        let track_task = app.on_track_changed();
        let page_task = Task::batch([pages::on_enter(&mut app), pages::load_library_count(&app)]);
        let panel_task = side_panel::on_player_changed(&app);
        let tagsmith_task = tagsmith::look(&app);
        (
            app,
            Task::batch([
                open.map(Message::WindowOpened),
                iced::system::theme().map(Message::SystemTheme),
                bg(&backend, |b| commands::composer_images::all(b.db()).unwrap_or_default(), Message::ComposerImages),
                // What the last update downloaded.
                fire(&backend, |b| {
                    commands::updater::tidy(&b);
                    Ok(())
                }),
                // The cover optimiser starts itself five minutes later, slowly.
                fire(&backend, |b| {
                    commands::cover_optimizer::start(&b);
                    Ok(())
                }),
                track_task,
                page_task,
                panel_task,
                tagsmith_task,
            ]),
        )
    }

    /// The saved photo of a composer, if any.
    pub fn composer_image(&self, name: &str) -> Option<&str> {
        self.composer_images.get(&commands::musicbrainz::name_key(name)).and_then(|p| p.as_deref())
    }

    /// Fetch photos for these composers in the background (skips known ones
    /// and does nothing with the setting off).
    pub fn want_composer_images(&self, names: Vec<String>) -> Task<Message> {
        let missing: Vec<String> = names
            .into_iter()
            .filter(|n| !self.composer_images.contains_key(&commands::musicbrainz::name_key(n)))
            .collect();
        if missing.is_empty() {
            return Task::none();
        }
        fire(&self.backend, move |b| {
            commands::composer_images::request(&b, missing);
            Ok(())
        })
    }

    pub fn route(&self) -> &Route {
        self.history.current()
    }

    pub fn is_playing(&self) -> bool {
        self.player.player.status == PlaybackStatus::Playing
    }

    /// Change the theme preference (light / dark / system) and apply it now.
    pub fn set_theme_pref(&mut self, pref: String) {
        self.theme_pref = pref;
        self.apply_theme();
    }

    /// Light / dark from the preference; always dark while full-screen now
    /// playing is open (light text over the darkened art).
    pub fn apply_theme(&self) {
        let dark = self.fullscreen.open
            || match self.theme_pref.as_str() {
                "light" => false,
                "system" => self.system_mode != iced::theme::Mode::Light,
                _ => true,
            };
        theme::set_dark(dark);
    }

    /// Radius of the main window's painted corners: only when this run started
    /// with rounded corners, and not while maximised or in full-screen now playing.
    pub fn corner_radius(&self) -> f32 {
        if crate::chrome::paints_corners() && !self.main_maximized && !self.fullscreen.open {
            crate::chrome::RADIUS
        } else {
            0.0
        }
    }

    pub fn theme(&self, _id: window::Id) -> Theme {
        theme::iced_theme()
    }

    pub fn title(&self, id: window::Id) -> String {
        if Some(id) == self.mini_id {
            format!("{APP_NAME} (mini)")
        } else {
            APP_NAME.into()
        }
    }

    /// Track changed → refetch waveform, Last.fm loved state, lyrics.
    fn on_track_changed(&mut self) -> Task<Message> {
        let id = self.player.current_track.as_ref().map(|t| t.track_id);
        let art = self.player.current_track.as_ref().and_then(|t| t.album_art_path.clone());
        self.fades.set_art(art);
        Task::batch([
            now_playing::on_track(self, id),
            lyrics::on_track(self, id),
            fullscreen::on_track(self),
            self.refresh_accent(),
            // A book's chapter list shows per-file progress: refresh it when the file changes.
            crate::pages::audiobooks::on_track_changed(self),
            crate::pages::home::on_track_changed(self),
        ])
    }

    /// Pick the accent from the current track's art (off the UI thread), or
    /// use Halo's default when there's no art or the setting is off.
    pub fn refresh_accent(&mut self) -> Task<Message> {
        let cur = self.player.current_track.as_ref();
        let art = cur.and_then(|t| t.album_art_path.clone()).filter(|p| !p.is_empty());
        match art {
            Some(path) if self.accent_from_art => {
                let id = cur.map(|t| t.track_id);
                bg(&self.backend, move |_| crate::accent::from_path(&path), move |c| Message::AccentPicked(id, c))
            }
            _ => {
                self.fades.set_accent(theme::DEFAULT_ACCENT);
                Task::none()
            }
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        if halo_backend::profile::enabled() {
            profile_count(&message);
        }
        match message {
            Message::Noop => Task::none(),
            Message::AccentPicked(id, c) => {
                // Ignore a late result for a track that's no longer playing.
                if self.accent_from_art && id == self.player.current_track.as_ref().map(|t| t.track_id) {
                    self.fades.set_accent(c.unwrap_or(theme::DEFAULT_ACCENT));
                }
                Task::none()
            }
            Message::ThumbsReady => Task::none(),
            Message::FadeTick => {
                self.fades.tick();
                Task::none()
            }
            Message::Error(e) => {
                eprintln!("error: {e}");
                use halo_backend::commands::player::{BOOK_GONE, SONG_GONE};
                let book = e.starts_with(BOOK_GONE);
                if book || e.starts_with(SONG_GONE) {
                    return pages::dialogs::file_gone(self, e, book);
                }
                Task::none()
            }
            Message::Backend(ev) => self.on_backend_event(ev),
            Message::ComposerImages(map) => {
                self.composer_images = map;
                Task::none()
            }

            Message::Navigate(route) => {
                let prev = self.route().clone();
                // e.g. a Ctrl+K result picked over full-screen now playing.
                let leave = fullscreen::update(self, fullscreen::Msg::Close);
                context_menu::close(self);
                self.history.push(route);
                Task::batch([leave, pages::on_navigate(self, prev)])
            }
            Message::ReplaceRoute(route) => {
                let prev = self.route().clone();
                self.history.replace(route);
                pages::on_navigate(self, prev)
            }
            Message::Back => {
                let prev = self.route().clone();
                if self.history.back() {
                    pages::on_navigate(self, prev)
                } else {
                    Task::none()
                }
            }
            Message::Forward => {
                let prev = self.route().clone();
                if self.history.forward() {
                    pages::on_navigate(self, prev)
                } else {
                    Task::none()
                }
            }

            Message::WindowOpened(id) => {
                halo_backend::profile::mark("main window opened");
                if Some(id) != self.main_id {
                    return Task::none();
                }
                let icon = exe_icon(id);
                if !self.media_started {
                    self.media_started = true;
                    tray::create();
                    halo_backend::profile::mark("tray created");
                    return Task::batch([icon, self.start_media_controls(id)]);
                }
                icon
            }
            Message::WindowEvent(id, ev) => self.on_window_event(id, ev),
            Message::CloseRequested(id) => {
                if Some(id) == self.mini_id {
                    return self.restore_main();
                }
                let behavior = self
                    .backend
                    .db()
                    .lock()
                    .map(|c| commands::ui::read_close_behavior(&c))
                    .unwrap_or_else(|_| "minimize".into());
                if behavior == "quit" {
                    iced::exit()
                } else {
                    // Only hide if a tray can bring the window back (plain
                    // GNOME has none); otherwise minimize to the dock.
                    Task::perform(
                        async { tokio::task::spawn_blocking(tray::host_available).await.unwrap_or(true) },
                        Message::CloseToTray,
                    )
                }
            }
            Message::CloseToTray(has_tray) => {
                if has_tray {
                    self.hide_main()
                } else {
                    eprintln!("no system tray available: minimizing instead of hiding to tray");
                    self.main_id.map(|id| window::minimize(id, true)).unwrap_or_else(Task::none)
                }
            }
            Message::DragWindow(id) => window::drag(id),
            Message::ResizeWindow(id, dir) => window::drag_resize(id, dir),
            Message::Minimize => self.main_id.map(|id| window::minimize(id, true)).unwrap_or_else(Task::none),
            Message::MainMaximized(m) => {
                self.main_maximized = m;
                Task::none()
            }
            Message::ToggleMaximize => self.main_id.map(window::toggle_maximize).unwrap_or_else(Task::none),
            Message::CloseMain => match self.main_id {
                Some(id) => self.update(Message::CloseRequested(id)),
                None => Task::none(),
            },
            Message::OpenMini => self.open_mini(),

            Message::Key(key, mods, id) => self.on_key(key, mods, id),
            Message::SystemTheme(mode) => {
                self.system_mode = mode;
                self.apply_theme();
                Task::none()
            }
            Message::Tray(action) => match action {
                TrayAction::PlayPause => self.update(Message::Player(PlayerCmd::TogglePlay)),
                TrayAction::Next => self.update(Message::Player(PlayerCmd::Next)),
                TrayAction::Previous => self.update(Message::Player(PlayerCmd::Previous)),
                TrayAction::Show => self.show_main(),
                TrayAction::Mini => self.open_mini(),
                TrayAction::Toggle => match tray::toggle_target(self.main_visible, self.mini_id.is_some()) {
                    tray::Surface::Main => self.show_main(),
                    tray::Surface::Mini => self.open_mini(),
                },
                TrayAction::Quit => iced::exit(),
            },

            Message::Player(cmd) => self.player_cmd(cmd),
            Message::NowPlaying(m) => now_playing::update(self, m),
            Message::Fullscreen(m) => fullscreen::update(self, m),
            Message::SidePanel(m) => side_panel::update(self, m),
            Message::Context(m) => context_menu::update(self, m),
            Message::Drop(m) => drop::update(self, m),
            Message::Mini(m) => mini::update(self, m),
            Message::Lyrics(m) => lyrics::update(self, m),
            Message::Palette(m) => palette::update(self, m),
            Message::TagEditor(m) => tag_editor::update(self, m),
            Message::Updater(m) => updater::update(self, m),
            Message::Tagsmith(m) => tagsmith::update(self, m),
            Message::Page(m) => pages::update(self, m),
        }
    }

    fn on_backend_event(&mut self, ev: BackendEvent) -> Task<Message> {
        match ev {
            BackendEvent::PlayerState(s) => {
                let prev_track = self.player.current_track.as_ref().map(|t| t.track_id);
                let prev_len = self.player.queue_length;
                let prev_shuffle = self.player.shuffle;
                let prev_book = self.player.book.clone();
                self.player = *s;
                let mut tasks = vec![];
                // Up next depends on the track, the queue and the shuffle order.
                if self.player.current_track.as_ref().map(|t| t.track_id) != prev_track
                    || self.player.queue_length != prev_len
                    || self.player.shuffle != prev_shuffle
                {
                    tasks.push(side_panel::on_player_changed(self));
                }
                if self.player.current_track.as_ref().map(|t| t.track_id) != prev_track {
                    tasks.push(self.on_track_changed());
                }
                if self.player.book != prev_book {
                    tasks.push(pages::home::load_sessions(self));
                }
                tasks.push(lyrics::on_position(self));
                Task::batch(tasks)
            }
            BackendEvent::ThemeChanged(theme) => {
                self.theme_pref = theme;
                self.apply_theme();
                Task::none()
            }
            BackendEvent::BookProgress => pages::on_book_progress(self),
            BackendEvent::RaiseMain => self.show_main(),
            // Files opened from the OS: bring Halo forward, keeping the mini
            // player if that's what's showing (one window at a time).
            BackendEvent::RevealMain => match self.mini_id {
                Some(id) => window::gain_focus(id),
                None => self.show_main(),
            },
            BackendEvent::LibraryChanged => {
                crate::ui::invalidate_art_cache();
                crate::thumbs::invalidate();
                pages::on_library_changed(self)
            }
            BackendEvent::ScanProgress(p) => pages::on_scan_progress(self, p),
            BackendEvent::EqStateChanged => pages::on_eq_changed(self),
            BackendEvent::SleepTimer(info) => {
                self.player.sleep_timer = info;
                Task::none()
            }
            BackendEvent::CoversOptimised => match self.route() {
                Route::Settings(Some(crate::route::SettingsTab::Library)) => pages::settings::library::cover_status(self),
                _ => Task::none(),
            },
            BackendEvent::ComposerImage { name, path } => {
                self.composer_images.insert(commands::musicbrainz::name_key(&name), path);
                Task::none()
            }
            BackendEvent::RatingChanged { track_id, rating } => {
                pages::on_rating_changed(self, track_id, rating)
            }
        }
    }

    fn player_cmd(&mut self, cmd: PlayerCmd) -> Task<Message> {
        use commands::player as p;
        let b = &self.backend;
        match cmd {
            PlayerCmd::TogglePlay => fire(b, p::toggle_play_pause),
            PlayerCmd::Next => fire(b, p::next_track),
            PlayerCmd::Previous => fire(b, p::previous_track),
            PlayerCmd::Seek(ms) => {
                self.player.player.position_ms = ms;
                fire(b, move |b| p::seek_to(b, ms))
            }
            PlayerCmd::SetVolume(v) => {
                self.player.player.volume = v;
                fire(b, move |b| p::set_volume(b, v))
            }
            PlayerCmd::ToggleMute => {
                let v = if self.player.player.volume > 0.0 { 0.0 } else { 0.75 };
                self.player.player.volume = v;
                fire(b, move |b| p::set_volume(b, v))
            }
            PlayerCmd::SetShuffle(on) => {
                self.player.shuffle = on;
                fire(b, move |b| p::set_shuffle(b, on))
            }
            PlayerCmd::CycleRepeat => {
                let next = match self.player.repeat {
                    RepeatMode::Off => RepeatMode::All,
                    RepeatMode::All => RepeatMode::One,
                    RepeatMode::One => RepeatMode::Off,
                };
                self.player.repeat = next.clone();
                fire(b, move |b| p::set_repeat(b, next))
            }
            PlayerCmd::SetRating(track_id, rating) => {
                if let Some(t) = self.player.current_track.as_mut() {
                    if t.track_id == track_id {
                        t.rating = rating;
                    }
                }
                let task = pages::on_rating_changed(self, track_id, rating);
                Task::batch([
                    task,
                    fire(&self.backend, move |b| commands::stats::set_rating(b, track_id, rating)),
                ])
            }
            PlayerCmd::PlayQueueIndex(i) => fire(b, move |b| p::play_queue_index(b, i)),
            PlayerCmd::PlayTracks(ids, start) => {
                fire(b, move |b| p::set_queue_and_play(b, ids, start))
            }
            PlayerCmd::ShufflePlay(ids) => fire(b, move |b| {
                if ids.is_empty() {
                    return Ok(());
                }
                p::set_shuffle(b.clone(), true)?;
                let start = random_index(ids.len());
                p::set_queue_and_play(b, ids, start as i64)
            }),
        }
    }

    fn on_key(&mut self, key: Key, mods: Modifiers, id: window::Id) -> Task<Message> {
        let cmd = mods.command() || mods.control();
        if Some(id) == self.mini_id {
            if cmd && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("m")) {
                return self.restore_main();
            }
            if crate::shortcuts::shortcut(&key, mods) == Some(crate::shortcuts::Shortcut::TogglePlay) {
                return self.update(Message::Player(PlayerCmd::TogglePlay));
            }
            return Task::none();
        }
        match &key {
            Key::Character(c) if cmd && c.eq_ignore_ascii_case("k") => {
                palette::toggle(self)
            }
            Key::Character(c) if cmd && c.eq_ignore_ascii_case("m") => self.open_mini(),
            Key::Named(key::Named::Escape) if drop::is_open(self) => self.update(Message::Drop(drop::Msg::Cancel)),
            Key::Named(key::Named::Enter) if drop::is_open(self) && !self.palette.open => drop::on_enter(self),
            Key::Named(key::Named::Escape) if context_menu::is_open(self) => {
                self.update(Message::Context(context_menu::Msg::Close))
            }
            Key::Named(key::Named::Escape) if self.palette.open => {
                self.update(Message::Palette(palette::Msg::Close))
            }
            Key::Named(key::Named::Escape) if self.fullscreen.open && !pages::has_dialog(self) => {
                self.update(Message::Fullscreen(fullscreen::Msg::Close))
            }
            Key::Named(key::Named::F11) if self.fullscreen.open => {
                self.update(Message::Fullscreen(fullscreen::Msg::ToggleOsFullscreen))
            }
            Key::Named(key::Named::Escape) => match (!pages::has_dialog(self)).then(|| side_panel::on_escape(self)).flatten() {
                Some(task) => task,
                None => pages::on_escape(self),
            },
            Key::Named(key::Named::ArrowUp) if self.palette.open => {
                self.update(Message::Palette(palette::Msg::Move(-1)))
            }
            Key::Named(key::Named::ArrowDown) if self.palette.open => {
                self.update(Message::Palette(palette::Msg::Move(1)))
            }
            // Enter in the palette: its text field submits (Shift / Ctrl read
            // from the palette's own modifier tracking).
            Key::Named(key::Named::Enter) if self.palette.open => Task::none(),
            Key::Named(key::Named::Enter) if cmd => pages::on_ctrl_enter(self),
            _ => match crate::shortcuts::shortcut(&key, mods) {
                Some(s) => self.run_shortcut(s),
                None => Task::none(),
            },
        }
    }

    fn run_shortcut(&mut self, s: crate::shortcuts::Shortcut) -> Task<Message> {
        use crate::shortcuts::{seek_target, Shortcut};
        let has_track = self.player.current_track.is_some();
        match s {
            Shortcut::TogglePlay => self.update(Message::Player(PlayerCmd::TogglePlay)),
            Shortcut::Previous if has_track => self.update(Message::Player(PlayerCmd::Previous)),
            Shortcut::Next if has_track => self.update(Message::Player(PlayerCmd::Next)),
            Shortcut::Seek(delta) if has_track => {
                let p = &self.player.player;
                let to = seek_target(p.position_ms, p.duration_ms, delta);
                self.update(Message::Player(PlayerCmd::Seek(to)))
            }
            Shortcut::Lyrics => self.update(side_panel::toggle_lyrics_message()),
            _ => Task::none(),
        }
    }

    fn on_window_event(&mut self, id: window::Id, ev: window::Event) -> Task<Message> {
        match ev {
            window::Event::Resized(size) if Some(id) == self.main_id => {
                self.main_size = size;
                // A maximised window is square: no corners to round.
                Task::batch([window::is_maximized(id).map(Message::MainMaximized), lyrics::recentre(self)])
            }
            window::Event::Moved(pos) if Some(id) == self.mini_id => mini::on_moved(self, pos),
            window::Event::Resized(size) if Some(id) == self.mini_id => mini::on_resized(self, size),
            window::Event::Closed if Some(id) == self.mini_id => {
                self.mini_id = None;
                Task::none()
            }
            window::Event::Closed if Some(id) == self.main_id => iced::exit(),
            window::Event::Focused if Some(id) == self.main_id => tagsmith::on_focus(self),
            window::Event::FileHovered(_) if Some(id) == self.main_id => drop::update(self, drop::Msg::Hovered),
            window::Event::FilesHoveredLeft if Some(id) == self.main_id => drop::update(self, drop::Msg::Left),
            window::Event::FileDropped(p) if Some(id) == self.main_id => drop::update(self, drop::Msg::Dropped(p)),
            _ => Task::none(),
        }
    }

    fn start_media_controls(&mut self, id: window::Id) -> Task<Message> {
        #[cfg(windows)]
        {
            let backend = self.backend.clone();
            window::run(id, move |w| {
                // `window_handle()` comes with iced's `Window` trait.
                use raw_window_handle::RawWindowHandle;
                let hwnd = w.window_handle().ok().and_then(|h| match h.as_raw() {
                    RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut std::ffi::c_void),
                    _ => None,
                });
                // SAFETY of the pointer is upheld by souvlaki: it only uses
                // the HWND while the (never-destroyed) main window exists.
                backend.start_media_controls(hwnd);
            })
            .discard()
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            self.backend.start_media_controls(None);
            Task::none()
        }
    }

    pub fn hide_main(&mut self) -> Task<Message> {
        self.main_visible = false;
        self.main_id
            .map(|id| window::set_mode(id, window::Mode::Hidden))
            .unwrap_or_else(Task::none)
    }

    pub fn show_main(&mut self) -> Task<Message> {
        let close_mini = self.mini_id.take().map(window::close).unwrap_or_else(Task::none);
        self.main_visible = true;
        let show = self
            .main_id
            .map(|id| {
                Task::batch([
                    window::set_mode(id, window::Mode::Windowed),
                    window::minimize(id, false),
                    window::gain_focus(id),
                ])
            })
            .unwrap_or_else(Task::none);
        Task::batch([close_mini, show])
    }

    pub fn restore_main(&mut self) -> Task<Message> {
        self.show_main()
    }

    pub fn open_mini(&mut self) -> Task<Message> {
        let leave = fullscreen::update(self, fullscreen::Msg::Close);
        let open = mini::open(self);
        Task::batch([leave, open, self.hide_main()])
    }

    pub fn view(&self, id: window::Id) -> Element<'_, Message> {
        if Some(id) == self.mini_id {
            return mini::view(self);
        }
        let main_id = id;
        static FIRST_VIEW: std::sync::Once = std::sync::Once::new();
        FIRST_VIEW.call_once(|| halo_backend::profile::mark("first view built"));
        if self.fullscreen.open {
            let mut layers = stack![fullscreen::view(self, title_bar::view(self, main_id))]
                .width(Length::Fill)
                .height(Length::Fill);
            if let Some(overlay) = pages::overlay(self) {
                layers = layers.push(overlay);
            }
            if self.palette.open {
                layers = layers.push(palette::view(self));
            }
            if let Some(d) = drop::dialog(self) {
                layers = layers.push(d);
            }
            if self.drop.hovering {
                layers = layers.push(drop::overlay());
            }
            if let Some(menu) = context_menu::view(self) {
                layers = layers.push(menu);
            }
            return layers.push(context_menu::probe()).push(resize_handles(main_id)).into();
        }
        // A square window is cleared with the theme background every frame
        // (`main.rs` style), so the page and shell need no background of
        // their own: in software rendering each full-size fill costs a few ms
        // per frame (scrolling). A window with rounded corners is cleared
        // transparent, so the page paints its own — also while maximised,
        // when the corners are square but the window still see-through.
        let see_through = crate::chrome::paints_corners();
        let page = container(pages::view(self))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(if see_through { theme::page } else { theme::clear });
        // The side panel slides in over the page at its right edge, or,
        // pinned, sits beside it.
        let page: Element<'_, Message> = match side_panel::floating(self) {
            Some(panel) => stack![page, panel].width(Length::Fill).height(Length::Fill).into(),
            None => page.into(),
        };
        let mut body = row![sidebar::view(self), page].height(Length::Fill);
        if let Some(panel) = side_panel::docked(self) {
            body = body.push(panel);
        }

        let shell = column![title_bar::view(self, main_id), body, now_playing::view(self)]
            .width(Length::Fill)
            .height(Length::Fill);

        let mut layers = stack![container(shell).style(theme::clear)]
            .width(Length::Fill)
            .height(Length::Fill);
        if let Some(overlay) = pages::overlay(self) {
            layers = layers.push(overlay);
        }
        if self.palette.open {
            layers = layers.push(palette::view(self));
        }
        if let Some(d) = drop::dialog(self) {
            layers = layers.push(d);
        }
        if self.drop.hovering {
            layers = layers.push(drop::overlay());
        }
        if let Some(menu) = context_menu::view(self) {
            layers = layers.push(menu);
        }
        layers = layers.push(context_menu::probe());
        layers = layers.push(resize_handles(main_id));
        layers.into()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            Subscription::run_with(BackendStream(self.backend.clone()), backend_events)
                .map(Message::Backend),
            window::close_requests().map(Message::CloseRequested),
            updater::subscription(self),
            Subscription::run(crate::thumbs::events).map(|()| Message::ThumbsReady),
            window::events().map(|(id, e)| Message::WindowEvent(id, e)),
            iced::system::theme_changes().map(Message::SystemTheme),
            tray::events().map(Message::Tray),
            event::listen_with(|e, status, id| match e {
                iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                    // Ctrl shortcuts and Esc even from text fields; plain keys
                    // (and Ctrl+arrows) only when nothing used them.
                    crate::shortcuts::deliver(&key, modifiers, status == event::Status::Captured)
                        .then_some(Message::Key(key, modifiers, id))
                }
                _ => None,
            }),
        ];
        if let Some(s) = pages::subscription(self) {
            subs.push(s);
        }
        if let Some(s) = lyrics::subscription(self) {
            subs.push(s);
        }
        if let Some(s) = mini::subscription(self) {
            subs.push(s);
        }
        if let Some(s) = side_panel::subscription(self) {
            subs.push(s);
        }
        if let Some(s) = palette::subscription(self) {
            subs.push(s);
        }
        if let Some(s) = crate::fade::subscription(&self.fades) {
            subs.push(s);
        }
        if let Some(s) = fullscreen::subscription(self) {
            subs.push(s);
        }
        if let Some(s) = tag_editor::subscription(self) {
            subs.push(s);
        }
        Subscription::batch(subs)
    }
}

/// Random index in `0..len` (Math.random equivalent for shuffle-play starts).
pub fn random_index(len: usize) -> usize {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(0);
    nanos % len.max(1)
}

/// Invisible 6px edges/corners on the undecorated main window that start an
/// OS resize drag (Tauri's undecorated windows were resizable too).
fn resize_handles<'a>(id: window::Id) -> Element<'a, Message> {
    edge_handles(id, theme::RESIZE_EDGE)
}

/// Invisible `e`-px edges / corners that start an OS resize drag.
pub(crate) fn edge_handles<'a>(id: window::Id, e: f32) -> Element<'a, Message> {
    use window::Direction as D;
    let edge = |dir: D, w: Length, h: Length, cursor: mouse::Interaction| -> Element<'a, Message> {
        mouse_area(container(iced::widget::space()).width(w).height(h))
            .on_press(Message::ResizeWindow(id, dir))
            .interaction(cursor)
            .into()
    };
    use iced::widget::{space, Column, Row};
    let top = Row::new()
        .push(edge(D::NorthWest, Length::Fixed(e), Length::Fixed(e), mouse::Interaction::ResizingDiagonallyDown))
        .push(edge(D::North, Length::Fill, Length::Fixed(e), mouse::Interaction::ResizingVertically))
        .push(edge(D::NorthEast, Length::Fixed(e), Length::Fixed(e), mouse::Interaction::ResizingDiagonallyUp));
    let bottom = Row::new()
        .push(edge(D::SouthWest, Length::Fixed(e), Length::Fixed(e), mouse::Interaction::ResizingDiagonallyUp))
        .push(edge(D::South, Length::Fill, Length::Fixed(e), mouse::Interaction::ResizingVertically))
        .push(edge(D::SouthEast, Length::Fixed(e), Length::Fixed(e), mouse::Interaction::ResizingDiagonallyDown));
    let middle = Row::new()
        .push(edge(D::West, Length::Fixed(e), Length::Fill, mouse::Interaction::ResizingHorizontally))
        .push(space().width(Length::Fill))
        .push(edge(D::East, Length::Fixed(e), Length::Fill, mouse::Interaction::ResizingHorizontally))
        .height(Length::Fill);
    Column::new()
        .push(top)
        .push(middle)
        .push(bottom)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

// ── Backend event stream ──────────────────────────────────────────────────────

struct BackendStream(Backend);

impl std::hash::Hash for BackendStream {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        "halo-backend-events".hash(state);
    }
}

fn backend_events(b: &BackendStream) -> impl iced::futures::Stream<Item = BackendEvent> {
    let rx = b.0.take_events();
    iced::stream::channel(64, async move |mut out| {
        use iced::futures::SinkExt;
        let Some(mut rx) = rx else {
            std::future::pending::<()>().await;
            return;
        };
        while let Some(ev) = rx.recv().await {
            if out.send(ev).await.is_err() {
                break;
            }
        }
    })
}

#[allow(dead_code)]
fn _unused(_: Point, _: Duration) {}

/// Windows: give the main window the exe's multi-size `.ico` (crisp taskbar
/// and Alt+Tab icon at any display scale) instead of iced's single RGBA
/// icon, which Windows rescales. No-op elsewhere.
fn exe_icon(id: window::Id) -> Task<Message> {
    #[cfg(windows)]
    {
        let round = crate::chrome::corners_at_launch() == crate::chrome::Corners::Rounded;
        window::run(id, move |w| {
            // `window_handle()` comes with iced's `Window` trait.
            use raw_window_handle::RawWindowHandle;
            if let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) {
                let hwnd = h.hwnd.get() as *mut std::ffi::c_void;
                halo_backend::platform::set_window_icon_from_exe(hwnd);
                halo_backend::platform::set_corner_rounding(hwnd, round);
            }
        })
        .discard()
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        Task::none()
    }
}

/// HALO_PROFILE: every 5 s, print how many messages of each kind arrived
/// (finds what keeps an idle app busy).
fn profile_count(m: &Message) {
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::time::Instant;
    static STATE: Mutex<Option<(Instant, BTreeMap<String, u32>)>> = Mutex::new(None);
    // `Kind`, or `Backend::Kind` / `Page::Kind`.
    let head = |s: String| s.split(['(', ' ', '{']).next().unwrap_or("").to_string();
    let mut key = head(format!("{m:?}"));
    match m {
        Message::Backend(b) => key = format!("{key}::{}", head(format!("{b:?}"))),
        Message::Page(p) => key = format!("{key}::{}", head(format!("{p:?}"))),
        _ => {}
    }
    let mut g = STATE.lock().unwrap();
    let (start, counts) = g.get_or_insert_with(|| (Instant::now(), BTreeMap::new()));
    *counts.entry(key).or_default() += 1;
    if start.elapsed().as_secs() >= 5 {
        let total: u32 = counts.values().sum();
        let list: Vec<String> = counts.iter().map(|(k, v)| format!("{k}={v}")).collect();
        eprintln!("[profile] messages/5s: {total}  {}", list.join(" "));
        *g = None;
    }
}

