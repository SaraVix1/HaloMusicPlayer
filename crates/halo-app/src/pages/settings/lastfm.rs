//! Last.fm panel (inside Settings → Advanced): browser-only sign-in. Connect
//! asks Last.fm for a token, opens the approval page in the browser and polls
//! complete-auth every 3 s (for up to 5 minutes) until the user clicks Allow.
//! The login is saved by the backend and lasts until Log out. Hidden when this
//! build has no Last.fm API key (`lastfm::is_available`).

use std::time::{Duration, Instant};

use halo_backend::commands::lastfm::{self, LastFmState, LastFmStatus};
use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Subscription, Task};

use super::{err, msg, outline_btn, sm_btn, Msg as SMsg};
use crate::app::{bg, Halo, Message};
use crate::theme;
use crate::ui;

/// How often to check whether the user has approved Halo in the browser.
const POLL_EVERY: Duration = Duration::from_secs(3);
/// Stop checking after this long; the panel then offers to try again.
const POLL_FOR: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub struct State {
    pub status: Option<LastFmStatus>,
    pub busy: bool,
    pub auth_url: Option<String>,
    pub copied_at: Option<Instant>,
    pub poll_started: Option<Instant>,
    /// Polling gave up before the user approved Halo.
    pub timed_out: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Status(LastFmStatus),
    Connect,
    AuthUrl(Result<String, String>),
    OpenAgain,
    CopyLink,
    Poll,
    Polled(Result<String, String>),
    Cancel,
    LogOut,
    Done(Result<(), String>),
}

fn lm(m: Msg) -> Message {
    msg(SMsg::LastFm(m))
}

fn status_task(app: &Halo) -> Task<Message> {
    bg(
        &app.backend,
        |b| lastfm::lastfm_get_status(b.state::<LastFmState>()),
        |s| lm(Msg::Status(s)),
    )
}

pub fn load(app: &mut Halo) -> Task<Message> {
    status_task(app)
}

/// Poll complete-auth while sign-in is pending, until it succeeds or times out.
pub fn subscription(app: &Halo) -> Option<Subscription<Message>> {
    let st = &app.pages.settings.lastfm;
    let pending = st.status.as_ref().is_some_and(|s| s.pending);
    (pending && st.poll_started.is_some() && !st.timed_out)
        .then(|| iced::time::every(POLL_EVERY).map(|_| lm(Msg::Poll)))
}

fn open_url(url: String) -> Task<Message> {
    Task::perform(
        async move { tokio::task::spawn_blocking(move || crate::open_url(&url)).await },
        |r| match r {
            Ok(Ok(())) => Message::Noop,
            Ok(Err(e)) => err(e.to_string()),
            Err(e) => err(e.to_string()),
        },
    )
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let st = &mut app.pages.settings.lastfm;
    match m {
        Msg::Status(s) => {
            if !s.pending {
                st.poll_started = None;
                st.auth_url = None;
                st.timed_out = false;
            }
            // Show or hide the love button in the now-playing bar right away.
            let changed = app.now_playing.lfm_connected != s.connected;
            st.status = Some(s);
            if changed {
                crate::components::now_playing::refresh_lastfm(app)
            } else {
                Task::none()
            }
        }
        Msg::Connect => {
            st.busy = true;
            app.pages.settings.error = None;
            bg(
                &app.backend,
                |b| lastfm::lastfm_start_auth(b.state::<LastFmState>()),
                |r| lm(Msg::AuthUrl(r)),
            )
        }
        Msg::AuthUrl(r) => {
            st.busy = false;
            match r {
                Ok(u) => {
                    st.auth_url = Some(u.clone());
                    st.poll_started = Some(Instant::now());
                    st.timed_out = false;
                    Task::batch([open_url(u), status_task(app)])
                }
                Err(e) => Task::done(err(e)),
            }
        }
        Msg::OpenAgain => st.auth_url.clone().map_or_else(Task::none, open_url),
        Msg::CopyLink => match st.auth_url.clone() {
            Some(u) => {
                st.copied_at = Some(Instant::now());
                let reset = Task::perform(tokio::time::sleep(Duration::from_secs(2)), |_| {
                    Message::Noop
                });
                Task::batch([iced::clipboard::write(u), reset])
            }
            None => Task::none(),
        },
        Msg::Poll => bg(
            &app.backend,
            |b| lastfm::lastfm_complete_auth(b.clone(), b.state::<LastFmState>()),
            |r| lm(Msg::Polled(r)),
        ),
        Msg::Polled(r) => match r {
            Ok(_) => status_task(app),
            // Not approved yet: keep waiting quietly until the time is up.
            Err(_) => {
                if st.poll_started.is_some_and(|t0| t0.elapsed() >= POLL_FOR) {
                    st.timed_out = true;
                }
                Task::none()
            }
        },
        // Cancel drops the pending token; Log out also deletes the saved login.
        Msg::Cancel | Msg::LogOut => {
            st.busy = true;
            bg(
                &app.backend,
                |b| lastfm::lastfm_logout(b.clone(), b.state::<LastFmState>()),
                |r| lm(Msg::Done(r)),
            )
        }
        Msg::Done(r) => {
            st.busy = false;
            match r {
                Ok(()) => status_task(app),
                Err(e) => Task::done(err(e)),
            }
        }
    }
}

fn ghost<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    sm_btn(None, label, theme::btn_ghost, on_press)
}

fn primary<'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    sm_btn(None, label, theme::btn_primary, on_press)
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    let st = &app.pages.settings.lastfm;
    let connected = st.status.as_ref().filter(|s| s.connected);
    let waiting = st.status.as_ref().is_some_and(|s| s.pending) && st.auth_url.is_some();

    let body: Element<'_, Message> = if let Some(s) = connected {
        row![
            row![
                text("Connected as ").size(theme::BODY),
                text(format!("@{}", s.username.clone().unwrap_or_default()))
                    .size(theme::BODY)
                    .font(theme::MEDIUM),
            ],
            outline_btn(None, "Log out", (!st.busy).then(|| lm(Msg::LogOut))),
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .into()
    } else if waiting && !st.timed_out {
        let copied = st
            .copied_at
            .is_some_and(|t0| t0.elapsed() < Duration::from_secs(2));
        column![
            text("Waiting for Last.fm…")
                .size(theme::BODY)
                .font(theme::MEDIUM),
            ui::muted(
                "Click Allow on the Last.fm page that opened in your browser — Halo connects \
                 automatically. If no page opened, open it again or copy the link.",
                theme::SMALL,
            ),
            row![
                outline_btn(None, "Open again", Some(lm(Msg::OpenAgain))),
                ghost(
                    if copied { "Copied!" } else { "Copy link" },
                    Some(lm(Msg::CopyLink))
                ),
                ghost("Cancel", (!st.busy).then(|| lm(Msg::Cancel))),
            ]
            .spacing(8),
        ]
        .spacing(8)
        .into()
    } else {
        let note = if st.timed_out {
            "Halo stopped waiting for Last.fm. Connect again to retry."
        } else {
            "Opens Last.fm in your browser. Your password stays with Last.fm."
        };
        column![
            ui::muted(note, theme::SMALL),
            primary(
                if st.busy {
                    "Opening browser…"
                } else {
                    "Connect Last.fm"
                },
                (!st.busy).then(|| lm(Msg::Connect)),
            ),
        ]
        .spacing(8)
        .into()
    };

    column![
        super::label("Last.fm scrobbling"),
        container(ui::muted(
            "Optional. Scrobbles the tracks you play to your Last.fm profile. You stay \
             signed in until you log out.",
            theme::SMALL,
        ))
        .max_width(448),
        ui::vspace(12.0),
        container(body).max_width(448),
    ]
    .spacing(4)
    .into()
}
