//! Settings → Library: managed folders (add via native picker, hover
//! remove), rescan with live progress, scan behaviour toggles, and the
//! multi-value delimiter / extension settings.

use std::time::Duration;

use halo_backend::commands::{cover_optimizer as covers, folders, scan, ui as prefs};
use halo_backend::scanner::{ScanProgress, ScanSummary};
use halo_backend::Backend;
use iced::widget::{button, column, container, hover, row, text, text_input, Space};
use iced::{Alignment, Element, Length, Padding, Subscription, Task};

use super::{done, err, label, msg, outline_btn, section_header, setting_row, Msg as SMsg};
use crate::app::{bg, Halo, Message};
use crate::icons::{icon, Icon};
use crate::theme::{self, a, t};
use crate::ui::{self, hline, spin, spin_angle, toggle, Spinner};
use crate::widgets::line;

const AUTO_SCAN_KEY: &str = "library.auto_scan_on_add";
const WATCH_KEY: &str = "library.watch_folders";

pub struct State {
    pub folders: Vec<folders::Folder>,
    pub loading: bool,
    pub scanning: bool,
    pub progress: Option<ScanProgress>,
    pub summary: Option<ScanSummary>,
    pub override_metadata: bool,
    pub auto_scan_on_add: bool,
    pub watch_folders: bool,
    /// "Download composer images" (on by default).
    pub composer_images: bool,
    /// "Shrink oversized covers" (on by default) and how far it got.
    pub shrink_covers: bool,
    pub cover_status: Option<covers::Status>,
    pub restoring: bool,
    /// Songs hidden because their file is gone, and a clean-up in progress.
    pub missing: i64,
    pub cleaning: bool,
    pub delimiters: String,
    pub extensions: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            folders: vec![],
            loading: true,
            scanning: false,
            progress: None,
            summary: None,
            override_metadata: false,
            auto_scan_on_add: false,
            watch_folders: false,
            composer_images: true,
            shrink_covers: true,
            cover_status: None,
            restoring: false,
            missing: 0,
            cleaning: false,
            delimiters: ",;|:&".into(),
            extensions: "mp3,flac,m4a,m4b,aac,ogg,wav,opus,wma,aiff,aif".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(Box<Loaded>),
    AddFolder,
    Picked(Option<String>),
    Added(Result<folders::Folder, String>),
    Remove(i64),
    Removed(i64, Result<(), String>),
    Scan,
    Scanned(Result<ScanSummary, String>),
    Override(bool),
    AutoScan(bool),
    Watch(bool),
    ComposerImages(bool),
    ShrinkCovers(bool),
    CoverStatus(Result<covers::Status, String>),
    AskRestoreCovers,
    Restored(Result<(usize, Vec<String>), String>),
    Delimiters(String),
    Extensions(String),
    MissingCount(i64),
    /// "Clean up now" for missing songs.
    CleanUp,
    CleanedUp(Result<usize, String>),
}

#[derive(Debug, Clone)]
pub struct Loaded {
    folders: Result<Vec<folders::Folder>, String>,
    settings: Option<scan::ScanSettings>,
    auto_scan: bool,
    watch: bool,
    composer_images: bool,
    shrink_covers: bool,
    missing: i64,
}

fn lm(m: Msg) -> Message {
    msg(SMsg::Library(m))
}

pub fn load(app: &mut Halo) -> Task<Message> {
    bg(
        &app.backend,
        |b| Loaded {
            folders: folders::get_folders(b.db()),
            settings: scan::get_scan_settings(b.db()).ok(),
            auto_scan: prefs::get_pref(AUTO_SCAN_KEY.into(), b.db()).ok().flatten().as_deref() == Some("true"),
            watch: prefs::get_pref(WATCH_KEY.into(), b.db()).ok().flatten().as_deref() == Some("true"),
            composer_images: halo_backend::commands::composer_images::enabled(b.db()),
            shrink_covers: covers::enabled(b.db()),
            missing: scan::missing_count(b.db()).unwrap_or(0),
        },
        |l| lm(Msg::Loaded(Box::new(l))),
    )
}

/// Reload how many songs are hidden as missing.
pub(super) fn missing_count(app: &Halo) -> Task<Message> {
    bg(&app.backend, |b| scan::missing_count(b.db()).unwrap_or(0), |n| lm(Msg::MissingCount(n)))
}

/// Reload the cover optimiser's status line.
pub fn cover_status(app: &Halo) -> Task<Message> {
    bg(&app.backend, |b| covers::status(b.db()), |r| lm(Msg::CoverStatus(r)))
}

/// "Restore original covers" was confirmed.
pub fn restore_covers(app: &mut Halo) -> Task<Message> {
    app.pages.settings.library.restoring = true;
    bg(&app.backend, |b| covers::restore_all(&b), |r| lm(Msg::Restored(r)))
}

pub fn on_progress(app: &mut Halo, p: ScanProgress) -> Task<Message> {
    app.pages.settings.library.progress = Some(p);
    Task::none()
}

/// Redraw ticks while scanning (spinning RefreshCw icon).
pub fn subscription(app: &Halo) -> Option<Subscription<Message>> {
    app.pages
        .settings
        .library
        .scanning
        .then(|| iced::time::every(Duration::from_millis(16)).map(|_| Message::Noop))
}

fn save_settings(app: &Halo) -> Task<Message> {
    let st = &app.pages.settings.library;
    let s = scan::ScanSettings {
        delimiters: st.delimiters.clone(),
        extensions: st.extensions.clone(),
    };
    bg(&app.backend, move |b| scan::set_scan_settings(s, b.db()), done)
}

/// Run a scan off the UI thread and follow its progress (one at a time).
pub(super) fn start_scan(
    app: &mut Halo,
    run: impl FnOnce(Backend) -> Result<ScanSummary, String> + Send + 'static,
) -> Task<Message> {
    if app.pages.settings.library.scanning {
        return Task::none();
    }
    app.pages.settings.error = None;
    // Whose page shows the progress: audiobooks sets this again for its own scans.
    app.pages.audiobooks.scanned = false;
    let st = &mut app.pages.settings.library;
    st.summary = None;
    st.progress = Some(ScanProgress {
        current: 0,
        total: 0,
        current_file: String::new(),
        inserted: 0,
        updated: 0,
        skipped: 0,
        failed: 0,
        done: false,
        missing: 0,
        restored: 0,
        notes: vec![],
    });
    st.scanning = true;
    bg(&app.backend, run, |r| lm(Msg::Scanned(r)))
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let st = &mut app.pages.settings.library;
    match m {
        Msg::Loaded(l) => {
            st.loading = false;
            match l.folders {
                Ok(f) => st.folders = f,
                Err(e) => return Task::done(err(e)),
            }
            if let Some(s) = l.settings {
                st.delimiters = s.delimiters;
                st.extensions = s.extensions;
            }
            st.auto_scan_on_add = l.auto_scan;
            st.watch_folders = l.watch;
            st.composer_images = l.composer_images;
            st.missing = l.missing;
            st.shrink_covers = l.shrink_covers;
            cover_status(app)
        }
        Msg::AddFolder => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Add music folder")
                    .pick_folder()
                    .await
                    .map(|h| h.path().to_string_lossy().into_owned())
            },
            |p| lm(Msg::Picked(p)),
        ),
        Msg::Picked(None) => Task::none(),
        Msg::Picked(Some(path)) => bg(
            &app.backend,
            move |b| folders::add_folder(path, b.clone(), b.db()),
            |r| lm(Msg::Added(r)),
        ),
        Msg::Added(r) => match r {
            Ok(f) => {
                if !st.folders.iter().any(|x| x.id == f.id) {
                    st.folders.push(f);
                }
                if st.auto_scan_on_add {
                    update(app, Msg::Scan)
                } else {
                    Task::none()
                }
            }
            Err(e) => Task::done(err(e)),
        },
        Msg::Remove(id) => bg(
            &app.backend,
            move |b| folders::remove_folder(id, b.clone(), b.db()),
            move |r| lm(Msg::Removed(id, r)),
        ),
        Msg::Removed(id, r) => match r {
            Ok(()) => {
                st.folders.retain(|f| f.id != id);
                missing_count(app)
            }
            Err(e) => Task::done(err(e)),
        },
        Msg::Scan => {
            let ov = st.override_metadata;
            start_scan(app, move |b| scan::scan_library(b, ov))
        }
        Msg::Scanned(r) => {
            st.scanning = false;
            match r {
                Ok(s) => {
                    st.summary = Some(s);
                    missing_count(app)
                }
                Err(e) => Task::done(err(e)),
            }
        }
        Msg::MissingCount(n) => {
            st.missing = n;
            Task::none()
        }
        Msg::CleanUp => {
            st.cleaning = true;
            bg(&app.backend, scan::clean_up_missing, |r| lm(Msg::CleanedUp(r)))
        }
        Msg::CleanedUp(r) => {
            st.cleaning = false;
            match r {
                Ok(_) => missing_count(app),
                Err(e) => Task::done(err(e)),
            }
        }
        Msg::Override(v) => {
            st.override_metadata = v;
            Task::none()
        }
        Msg::AutoScan(v) => {
            st.auto_scan_on_add = v;
            bg(
                &app.backend,
                move |b| prefs::set_pref(AUTO_SCAN_KEY.into(), v.to_string(), b.db()),
                done,
            )
        }
        Msg::Watch(v) => {
            st.watch_folders = v;
            bg(
                &app.backend,
                move |b| halo_backend::watcher::set_watch_folders(b, v),
                done,
            )
        }
        Msg::ComposerImages(v) => {
            st.composer_images = v;
            bg(
                &app.backend,
                move |b| prefs::set_pref(halo_backend::commands::composer_images::PREF.into(), v.to_string(), b.db()),
                done,
            )
        }
        Msg::ShrinkCovers(v) => {
            st.shrink_covers = v;
            bg(&app.backend, move |b| prefs::set_pref(covers::PREF.into(), v.to_string(), b.db()), done)
        }
        Msg::CoverStatus(r) => {
            st.cover_status = r.ok();
            Task::none()
        }
        Msg::AskRestoreCovers => {
            let n = st.cover_status.as_ref().map_or(0, |s| s.restorable);
            super::super::dialogs::open_confirm(
                app,
                super::super::dialogs::Confirm {
                    title: "Restore original covers?".into(),
                    body: format!(
                        "This puts the original full-size covers back into {} and keeps \
                         Halo from shrinking them again.",
                        crate::format::plural(n, "song", "songs")
                    ),
                    confirm_label: "Restore".into(),
                    destructive: false,
                    action: super::super::dialogs::ConfirmAction::RestoreCovers,
                },
            )
        }
        Msg::Restored(r) => {
            st.restoring = false;
            match r {
                Ok((_, failed)) if !failed.is_empty() => {
                    Task::batch([cover_status(app), Task::done(err(format!("{} couldn't be restored: {}", crate::format::plural(failed.len() as i64, "cover", "covers"), failed[0])))])
                }
                Ok(_) => cover_status(app),
                Err(e) => Task::done(err(e)),
            }
        }
        Msg::Delimiters(s) => {
            st.delimiters = s;
            save_settings(app)
        }
        Msg::Extensions(s) => {
            st.extensions = s;
            save_settings(app)
        }
    }
}

/// Progress bar and counts of the running (or last) scan.
pub(super) fn scan_card(p: &ScanProgress) -> Element<'_, Message> {
    let k = t();
    let pct = if p.total > 0 {
        (p.current as f32 / p.total as f32 * 100.0).round()
    } else {
        0.0
    };
    let bar = iced::widget::stack![
        container(Space::new())
            .width(Length::Fill)
            .height(6)
            .style(|_| iced::widget::container::Style {
                background: Some(t().muted.into()),
                border: theme::no_border(theme::R_XS),
                ..Default::default()
            }),
        ui::progress(pct / 100.0, 6.0, t().primary, theme::R_XS),
    ];
    let mut card = column![
        row![
            text(if p.done { "Scan complete" } else { "Scanning…" })
                .size(theme::BODY)
                .font(theme::MEDIUM),
            ui::fill(),
            ui::muted(format!("{} / {} ({}%)", p.current, p.total, pct), theme::SMALL),
        ]
        .align_y(Alignment::Center),
        bar,
    ]
    .spacing(8);
    if !p.current_file.is_empty() && !p.done {
        card = card.push(
            line(p.current_file.as_str())
                .size(theme::SMALL)
                .color(k.muted_fg)
                .width(Length::Fill),
        );
    }
    card = card.push(ui::muted(
        format!(
            "Inserted {} · Updated {} · Skipped {} · Failed {}",
            p.inserted, p.updated, p.skipped, p.failed
        ),
        theme::SMALL,
    ));
    if p.done && (p.missing > 0 || p.restored > 0) {
        let mut parts = Vec::new();
        if p.missing > 0 {
            parts.push(format!("{} hidden (file missing)", crate::format::plural(p.missing as i64, "song", "songs")));
        }
        if p.restored > 0 {
            parts.push(format!("{} restored", crate::format::plural(p.restored as i64, "song", "songs")));
        }
        card = card.push(ui::muted(parts.join(" · "), theme::SMALL));
    }
    if p.done {
        for note in &p.notes {
            card = card.push(text(note.as_str()).size(theme::SMALL).color(t().destructive));
        }
    }
    container(card)
        .width(Length::Fill)
        .padding(12)
        .style(|_| iced::widget::container::Style {
            background: Some(a(t().muted, 0.4).into()),
            border: theme::no_border(theme::R_MD),
            ..Default::default()
        })
        .into()
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    let k = t();
    let st = &app.pages.settings.library;

    // ── Folders ───────────────────────────────────────────────────────────────
    let rescan_icon: Element<'_, Message> = if st.scanning {
        spin(Spinner::Refresh, 15.0, spin_angle(), k.foreground).into()
    } else {
        icon(Icon::RefreshCw, 15.0).into()
    };
    let buttons = row![
        outline_btn(Some(icon(Icon::FolderOpen, 15.0).into()), "Add folder", Some(lm(Msg::AddFolder))),
        outline_btn(
            Some(rescan_icon),
            if st.scanning { "Scanning…" } else { "Rescan library" },
            (!st.folders.is_empty() && !st.scanning).then(|| lm(Msg::Scan)),
        ),
    ]
    .spacing(12);

    let list: Element<'_, Message> = if st.loading {
        ui::muted("Loading…", theme::BODY).into()
    } else if st.folders.is_empty() {
        ui::muted("No folders added yet. Click \"Add folder\" to get started.", theme::BODY).into()
    } else {
        let mut col = column![].spacing(4);
        for f in &st.folders {
            let base = container(
                row![
                    line(f.path.as_str()).size(theme::BODY).width(Length::Fill),
                    Space::new().width(15),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([8.0, 12.0]))
            .style(|_| iced::widget::container::Style {
                background: Some(a(t().muted, 0.4).into()),
                border: theme::no_border(theme::R_MD),
                ..Default::default()
            });
            let remove = container(
                button(icon(Icon::X, 15.0))
                    .padding(0)
                    .style(theme::btn_text(k.muted_fg, k.destructive))
                    .on_press_maybe((!st.scanning).then(|| lm(Msg::Remove(f.id)))),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::ZERO.right(12.0))
            .align_x(Alignment::End)
            .align_y(Alignment::Center);
            col = col.push(hover(base, remove));
        }
        col.into()
    };

    let mut folders_col = column![label("Music folders"), buttons, list].spacing(12);

    if let Some(p) = st.progress.as_ref().filter(|_| !app.pages.audiobooks.scanned) {
        folders_col = folders_col.push(scan_card(p));
    }
    if let (Some(s), Some(p), false) = (&st.summary, &st.progress, app.pages.audiobooks.scanned) {
        if p.done && s.total == 0 && p.notes.is_empty() {
            folders_col = folders_col.push(ui::muted(
                "No audio files found in the managed folders.",
                theme::BODY,
            ));
        }
    }

    // Songs whose file is gone: hidden now, deleted after 30 days (or on request).
    if st.missing > 0 {
        folders_col = folders_col.push(setting_row(
            "Missing songs",
            "These songs are hidden because their files are gone. They come back if the files do, and are removed after 30 days. Songs in the queue or a playlist are kept.",
            outline_btn(
                None,
                if st.cleaning {
                    "Cleaning up…".to_string()
                } else {
                    format!("Clean up now ({})", st.missing)
                },
                (!st.cleaning && !st.scanning).then(|| lm(Msg::CleanUp)),
            ),
        ));
    }

    // ── Scan behaviour ────────────────────────────────────────────────────────
    let override_toggle: Element<'_, Message> = if st.scanning {
        container(toggle(st.override_metadata, Message::Noop))
            .style(|_| iced::widget::container::Style::default())
            .into()
    } else {
        toggle(st.override_metadata, lm(Msg::Override(!st.override_metadata)))
    };
    let behaviour = column![
        label("Scan behaviour"),
        setting_row(
            "Override existing metadata",
            "Re-read tags from files even when metadata is already in the database.",
            override_toggle,
        ),
        setting_row(
            "Auto-scan when adding a folder",
            "Start a library scan automatically after a new folder is added.",
            toggle(st.auto_scan_on_add, lm(Msg::AutoScan(!st.auto_scan_on_add))),
        ),
        setting_row(
            "Watch folders for changes",
            "Automatically update the library when files are added or removed.",
            toggle(st.watch_folders, lm(Msg::Watch(!st.watch_folders))),
        ),
        setting_row(
            "Download composer images",
            "Look up composer photos on MusicBrainz, Wikidata and Deezer when a composer is shown. Sends only composer names.",
            toggle(st.composer_images, lm(Msg::ComposerImages(!st.composer_images))),
        ),
    ]
    .spacing(4);

    // ── Formats ───────────────────────────────────────────────────────────────
    let formats = column![
        label("File formats"),
        field(
            "Multi-value delimiters",
            &st.delimiters,
            ",;|:&",
            "Characters used to split fields like artist, genre, and composer.",
            Msg::Delimiters,
        ),
        field(
            "File extensions",
            &st.extensions,
            "mp3,flac,m4a",
            "Comma-separated list, without dots.",
            Msg::Extensions,
        ),
    ]
    .spacing(16);

    column![
        section_header("Library", "Music folders, scan options, and file format settings."),
        folders_col,
        ui::vspace(20.0),
        hline(),
        ui::vspace(20.0),
        behaviour,
        ui::vspace(20.0),
        hline(),
        ui::vspace(20.0),
        covers_section(st),
        ui::vspace(20.0),
        hline(),
        ui::vspace(20.0),
        formats,
    ]
    .into()
}

/// Covers: the optimiser's switch, how far it got, and Restore.
fn covers_section(st: &State) -> Element<'_, Message> {
    let mb = |b: i64| format!("{:.0} MB", b as f64 / 1_048_576.0);
    let progress = match &st.cover_status {
        None => String::new(),
        Some(s) if s.pending > 0 => format!(
            "Checking covers: {} to go. Shrunk {} so far · {} saved.",
            s.pending,
            crate::format::plural(s.shrunk, "cover", "covers"),
            mb(s.saved)
        ),
        Some(s) => format!("All covers checked. Shrunk {} · {} saved.", crate::format::plural(s.shrunk, "cover", "covers"), mb(s.saved)),
    };
    let restorable = st.cover_status.as_ref().map_or(0, |s| s.restorable);
    let mut col = column![
        label("Covers"),
        setting_row(
            "Shrink oversized covers",
            "Slowly, in the background: covers over 500 KB in your music files and in Halo's cache become \
             JPEGs of at most 750 × 750 under 500 KB. Smaller covers are never touched.",
            toggle(st.shrink_covers, lm(Msg::ShrinkCovers(!st.shrink_covers))),
        ),
    ]
    .spacing(4);
    if !progress.is_empty() {
        col = col.push(container(ui::muted(progress, theme::SMALL)).padding(Padding::ZERO.top(4.0)));
    }
    if restorable > 0 || st.restoring {
        col = col.push(
            row![
                ui::muted(
                    format!("The originals of {} are kept for 30 days.", crate::format::plural(restorable, "cover", "covers")),
                    theme::SMALL
                )
                .width(Length::Fill),
                outline_btn(
                    None,
                    if st.restoring { "Restoring…" } else { "Restore original covers" },
                    (!st.restoring).then(|| lm(Msg::AskRestoreCovers)),
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .padding(Padding::ZERO.top(8.0)),
        );
    }
    col.into()
}

fn field<'a>(
    title: &'static str,
    value: &'a str,
    placeholder: &'static str,
    hint: &'static str,
    f: fn(String) -> Msg,
) -> iced::widget::Column<'a, Message> {
    column![
        text(title).size(theme::BODY).font(theme::MEDIUM),
        text_input(placeholder, value)
            .on_input(move |s| lm(f(s)))
            .size(theme::BODY)
            .padding(Padding::from([6.0, 12.0]))
            .style(theme::input),
        ui::muted(hint, theme::SMALL),
    ]
    .spacing(6)
}
