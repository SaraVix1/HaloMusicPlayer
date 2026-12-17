//! Settings → Audiobooks: master switch, audiobook folders, skip lengths and
//! the rewind on resume. The data lives in `halo_backend::commands::audiobooks`.

use halo_backend::commands::audiobooks::{self, Settings};
use iced::widget::{button, column, container, row, Space};
use iced::{Alignment, Element, Length, Padding, Task};

use super::appearance::segmented;
use super::{label, library, msg, outline_btn, section_header, setting_row, Msg as SMsg};
use crate::app::{bg, Halo, Message};
use crate::icons::{icon, Icon};
use crate::theme::{self, a, t};
use crate::ui::{self, spin, spin_angle, Spinner};
use crate::widgets::line;

#[derive(Debug, Clone)]
pub enum Msg {
    Enabled(bool),
    AddFolder,
    Picked(Option<String>),
    RemoveFolder(usize),
    /// Seconds option (preference key, value).
    Seconds(&'static str, i64),
    DefaultSpeed(f32),
    DragDefaultSpeed(f32),
    SaveDefaultSpeed,
    /// Scan the audiobook folders.
    Rescan,
    /// The folder list was changed: scan it.
    FoldersSaved(Result<Settings, String>),
    /// The saved settings came back.
    Saved(Result<Settings, String>),
}

fn am(m: Msg) -> Message {
    msg(SMsg::Audiobooks(m))
}

pub fn load(app: &mut Halo) -> Task<Message> {
    bg(&app.backend, |b| audiobooks::get_settings(b.db()), |r| am(Msg::Saved(r)))
}

fn folders(app: &Halo) -> Vec<String> {
    app.pages.audiobooks.settings.as_ref().map(|s| s.folders.clone()).unwrap_or_default()
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    match m {
        Msg::Enabled(on) => {
            if let Some(s) = app.pages.audiobooks.settings.as_mut() {
                s.enabled = on;
            }
            bg(&app.backend, move |b| audiobooks::set_enabled(&b, on), |r| am(Msg::Saved(r)))
        }
        Msg::AddFolder => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Add audiobook folder")
                    .pick_folder()
                    .await
                    .map(|h| h.path().to_string_lossy().into_owned())
            },
            |p| am(Msg::Picked(p)),
        ),
        Msg::Picked(None) => Task::none(),
        Msg::Picked(Some(path)) => {
            let mut list = folders(app);
            list.push(path);
            bg(&app.backend, move |b| audiobooks::set_folders(&b, list), |r| am(Msg::FoldersSaved(r)))
        }
        Msg::RemoveFolder(i) => {
            let mut list = folders(app);
            if i < list.len() {
                list.remove(i);
            }
            bg(&app.backend, move |b| audiobooks::set_folders(&b, list), |r| am(Msg::FoldersSaved(r)))
        }
        Msg::Seconds(key, secs) => {
            if let Some(s) = app.pages.audiobooks.settings.as_mut() {
                match key {
                    audiobooks::SKIP_BACK_PREF => s.skip_back_s = secs,
                    audiobooks::SKIP_FORWARD_PREF => s.skip_forward_s = secs,
                    _ => s.rewind_s = secs,
                }
            }
            bg(&app.backend, move |b| audiobooks::set_seconds(key, secs, b.db()), |r| am(Msg::Saved(r)))
        }
        Msg::DefaultSpeed(v) => {
            if let Some(s) = app.pages.audiobooks.settings.as_mut() {
                s.default_speed = v;
            }
            bg(&app.backend, move |b| audiobooks::set_default_speed(v, b.db()), |r| am(Msg::Saved(r)))
        }
        Msg::DragDefaultSpeed(v) => {
            if let Some(s) = app.pages.audiobooks.settings.as_mut() {
                s.default_speed = v;
            }
            Task::none()
        }
        Msg::SaveDefaultSpeed => match app.pages.audiobooks.settings.as_ref().map(|s| s.default_speed) {
            Some(v) => update(app, Msg::DefaultSpeed(v)),
            None => Task::none(),
        },
        Msg::Rescan => {
            let scan = library::start_scan(app, audiobooks::rescan);
            app.pages.audiobooks.scanned = true;
            scan
        }
        Msg::FoldersSaved(Ok(s)) => {
            let any = !s.folders.is_empty();
            app.pages.audiobooks.settings = Some(s);
            app.pages.audiobooks.scanned &= any;
            let scan = if any { update(app, Msg::Rescan) } else { Task::none() };
            // A removed folder's songs are now counted as missing.
            Task::batch([scan, library::missing_count(app)])
        }
        Msg::FoldersSaved(Err(e)) => Task::done(super::err(e)),
        Msg::Saved(r) => {
            match r {
                Ok(s) => app.pages.audiobooks.settings = Some(s),
                Err(e) => return Task::done(super::err(e)),
            }
            Task::none()
        }
    }
}

/// Labels of the offered seconds (static: the segmented control wants `&'static str`).
fn seconds_label(n: i64) -> &'static str {
    match n {
        0 => "Off",
        3 => "3 s",
        5 => "5 s",
        10 => "10 s",
        15 => "15 s",
        30 => "30 s",
        45 => "45 s",
        60 => "60 s",
        90 => "90 s",
        _ => "?",
    }
}

fn seconds_seg<'a>(current: i64, key: &'static str, options: &[i64]) -> Element<'a, Message> {
    segmented(
        options
            .iter()
            .map(|&n| {
                (seconds_label(n), None, current == n, am(Msg::Seconds(key, n)))
            })
            .collect(),
    )
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    let k = t();
    let s = app.pages.audiobooks.settings.clone().unwrap_or(Settings {
        enabled: true,
        folders: vec![],
        skip_back_s: audiobooks::DEFAULT_SKIP_BACK_S,
        skip_forward_s: audiobooks::DEFAULT_SKIP_FORWARD_S,
        rewind_s: audiobooks::DEFAULT_REWIND_S,
        default_speed: audiobooks::DEFAULT_SPEED,
    });

    let mut col = column![
        section_header("Audiobooks", "Listen to books in their own view, apart from your music."),
        setting_row(
            "Audiobook mode",
            "Off: the Audiobooks entry disappears and every file is treated as music.",
            ui::toggle(s.enabled, am(Msg::Enabled(!s.enabled))),
        ),
    ];
    if !s.enabled {
        return col.into();
    }

    // Folders.
    let lib = &app.pages.settings.library;
    let busy = lib.scanning;
    let mut list = column![].spacing(4);
    for (i, f) in s.folders.iter().enumerate() {
        let base = container(row![line(f.clone()).size(theme::BODY).width(Length::Fill), Space::new().width(15)].align_y(Alignment::Center))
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
                .on_press_maybe((!busy).then(|| am(Msg::RemoveFolder(i)))),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::ZERO.right(12.0))
        .align_x(Alignment::End)
        .align_y(Alignment::Center);
        list = list.push(iced::widget::hover(base, remove));
    }
    let rescan_icon: Element<'_, Message> = if busy {
        spin(Spinner::Refresh, 15.0, spin_angle(), k.foreground).into()
    } else {
        icon(Icon::RefreshCw, 15.0).into()
    };
    let buttons = row![
        outline_btn(
            Some(icon(Icon::FolderOpen, 15.0).into()),
            "Add folder",
            (!busy).then(|| am(Msg::AddFolder)),
        ),
        outline_btn(
            Some(rescan_icon),
            if busy { "Scanning…" } else { "Rescan" },
            (!s.folders.is_empty() && !busy).then(|| am(Msg::Rescan)),
        ),
    ]
    .spacing(12);
    let mut folders_col = column![
        label("Audiobook folders"),
        ui::muted("Every song in these folders is an audiobook, and they stay out of your music folders. Books are also found by genre (Audiobook, Spoken Word) and by .m4b files.", theme::SMALL),
        buttons,
        list,
    ]
    .spacing(10)
    .padding(Padding::from([12.0, 0.0]));
    // Progress of a scan started from here.
    if app.pages.audiobooks.scanned {
        if let Some(p) = &lib.progress {
            folders_col = folders_col.push(library::scan_card(p));
        }
    }
    col = col.push(folders_col).push(ui::hline_alpha(0.5));

    col = col
        .push(setting_row(
            "Skip back",
            "Back button while a book plays.",
            seconds_seg(s.skip_back_s, audiobooks::SKIP_BACK_PREF, &[3, 5, 10, 15, 30, 45, 60]),
        ))
        .push(setting_row(
            "Skip forward",
            "Forward button while a book plays.",
            seconds_seg(s.skip_forward_s, audiobooks::SKIP_FORWARD_PREF, &[3, 5, 10, 15, 30, 45, 60, 90]),
        ))
        .push(setting_row(
            "Default speed",
            "Playback speed of a book you haven't set a speed for. You can change it per book in the player.",
            crate::pages::audiobooks::speed_control(
                s.default_speed,
                |v| am(Msg::DragDefaultSpeed(v)),
                am(Msg::SaveDefaultSpeed),
                |v| am(Msg::DefaultSpeed(v)),
            ),
        ))
        .push(setting_row(
            "Rewind on resume",
            "Go back a little when you pick a book up again.",
            seconds_seg(s.rewind_s, audiobooks::REWIND_PREF, &[0, 3, 5, 10, 15]),
        ));
    col.into()
}
