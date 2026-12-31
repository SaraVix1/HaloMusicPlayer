//! A newer version of Halo: the button in the sidebar, the dialog (what is
//! new, Update and restart / Later / Skip, progress) and the Updates rows in
//! Settings → General. Looking, downloading and installing is
//! `halo_backend::commands::updater`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use halo_backend::commands::updater::{self as up, After, Progress, Update};
use iced::widget::{column, container, row, scrollable, text};
use iced::{Alignment, Element, Length, Padding, Subscription, Task};

use crate::app::{bg, fire, Halo, Message};
use crate::pages::settings::{outline_btn, section_header, setting_row};
use crate::theme::{self, t};
use crate::ui::{self, muted, spin, spin_angle, Spinner};

/// First look after launch, then how often to see whether a day has passed.
const FIRST_LOOK: Duration = Duration::from_secs(30);
const NEXT_LOOK: Duration = Duration::from_secs(60 * 60);
const WIDTH: f32 = 480.0;

#[derive(Debug, Clone, Default)]
enum Step {
    #[default]
    Offered,
    Loading(Arc<Progress>),
    /// Downloaded while the dialog was closed: installs on the next click.
    Loaded(PathBuf),
    Installing,
    /// The system's installer has it.
    Handed,
}

#[derive(Default)]
pub struct State {
    pub open: bool,
    new: Option<Update>,
    step: Step,
    error: Option<String>,
    /// The automatic check is turned off (read when Settings opens).
    auto_off: bool,
    looking: bool,
    /// The answer to "Check now".
    said: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// Time to look, if a day has passed.
    Auto,
    AutoFound(Option<Update>, bool),
    CheckNow,
    Checked(Result<Option<Update>, String>),
    SetAuto(bool),
    Open,
    Close,
    Skip,
    OpenPage,
    Get,
    Stop,
    Got(Result<Option<PathBuf>, String>),
    Installed(Result<After, String>),
    /// Redraw while something moves.
    Tick,
}

fn um(m: Msg) -> Message {
    Message::Updater(m)
}

/// The sidebar button's label, when there is something to offer.
pub fn offer(app: &Halo) -> Option<String> {
    let v = &app.updater.new.as_ref()?.version;
    Some(match app.updater.step {
        Step::Loading(_) => format!("Downloading Halo {v}…"),
        Step::Loaded(_) => format!("Halo {v} is ready to install"),
        _ => format!("Update to {v}"),
    })
}

pub fn subscription(app: &Halo) -> Subscription<Message> {
    let look = Subscription::run(|| {
        iced::stream::channel(1, async |mut out: iced::futures::channel::mpsc::Sender<Message>| {
            use iced::futures::SinkExt;
            tokio::time::sleep(FIRST_LOOK).await;
            while out.send(um(Msg::Auto)).await.is_ok() {
                tokio::time::sleep(NEXT_LOOK).await;
            }
        })
    });
    let st = &app.updater;
    let moving = st.looking || (st.open && matches!(st.step, Step::Loading(_) | Step::Installing));
    if moving {
        Subscription::batch([look, iced::time::every(Duration::from_millis(50)).map(|_| um(Msg::Tick))])
    } else {
        look
    }
}

/// Settings is shown: is the automatic check on?
pub fn load(app: &Halo) -> Task<Message> {
    bg(&app.backend, |b| up::auto_check(&b), |on| um(Msg::AutoFound(None, on)))
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let st = &mut app.updater;
    match m {
        Msg::Tick => Task::none(),
        // Something is already offered (or on its way).
        Msg::Auto if st.new.is_some() => Task::none(),
        Msg::Auto => bg(&app.backend, |b| (up::look_if_due(&b), up::auto_check(&b)), |(u, on)| um(Msg::AutoFound(u, on))),
        Msg::AutoFound(u, on) => {
            st.auto_off = !on;
            if st.new.is_none() {
                st.new = u;
            }
            Task::none()
        }
        Msg::SetAuto(on) => {
            st.auto_off = !on;
            fire(&app.backend, move |b| up::set_auto_check(&b, on))
        }
        Msg::CheckNow => {
            st.looking = true;
            st.said = None;
            bg(&app.backend, |_| up::look_now(), |r| um(Msg::Checked(r)))
        }
        Msg::Checked(r) => {
            st.looking = false;
            match r {
                Ok(Some(u)) => {
                    if matches!(st.step, Step::Offered | Step::Handed) {
                        st.new = Some(u);
                        st.step = Step::Offered;
                        st.error = None;
                    }
                    st.open = true;
                }
                Ok(None) => st.said = Some("You have the newest version.".into()),
                Err(e) => st.said = Some(e),
            }
            Task::none()
        }
        Msg::Open => {
            st.open = st.new.is_some();
            Task::none()
        }
        // The old Halo is being replaced: nothing to go back to.
        Msg::Close if matches!(st.step, Step::Installing) => Task::none(),
        Msg::Close => {
            st.open = false;
            st.error = None;
            Task::none()
        }
        Msg::Skip => {
            st.open = false;
            match st.new.take() {
                Some(u) => fire(&app.backend, move |b| up::skip(&b, u.version)),
                None => Task::none(),
            }
        }
        Msg::OpenPage => {
            let url = st.new.as_ref().map_or_else(|| up::PAGE.to_string(), |u| u.page.clone());
            fire(&app.backend, move |_| crate::open_url(&url).map_err(|e| e.to_string()))
        }
        Msg::Get => {
            let Some(u) = st.new.clone() else { return Task::none() };
            st.error = None;
            match &st.step {
                Step::Loading(_) | Step::Installing => Task::none(),
                Step::Loaded(file) => {
                    let file = file.clone();
                    install(app, u, file)
                }
                Step::Offered | Step::Handed => {
                    let p = Arc::new(Progress::default());
                    st.step = Step::Loading(p.clone());
                    bg(&app.backend, move |b| up::download(&b, &u, &p), |r| um(Msg::Got(r)))
                }
            }
        }
        Msg::Stop => {
            if let Step::Loading(p) = &st.step {
                p.stop();
            }
            Task::none()
        }
        Msg::Got(r) => {
            st.step = Step::Offered;
            match (r, st.new.clone()) {
                (Ok(Some(file)), Some(u)) if st.open => return install(app, u, file),
                // The user went on with something else: don't end Halo now.
                (Ok(Some(file)), _) => st.step = Step::Loaded(file),
                (Ok(None), _) => {}
                (Err(e), _) => st.error = Some(e),
            }
            Task::none()
        }
        Msg::Installed(r) => {
            st.step = Step::Offered;
            match r {
                Ok(After::Restart) => {
                    up::ask_restart();
                    return iced::exit();
                }
                Ok(After::Quit) => return iced::exit(),
                Ok(After::SystemInstaller) => st.step = Step::Handed,
                Err(e) => st.error = Some(e),
            }
            Task::none()
        }
    }
}

fn install(app: &mut Halo, u: Update, file: PathBuf) -> Task<Message> {
    app.updater.step = Step::Installing;
    bg(&app.backend, move |_| up::install(&u, &file), |r| um(Msg::Installed(r)))
}

// ── Dialog ────────────────────────────────────────────────────────────────────

pub fn view(app: &Halo) -> Option<Element<'_, Message>> {
    let st = &app.updater;
    let u = st.new.as_ref().filter(|_| st.open)?;
    let k = t();
    let btn = |label: &'static str, primary: bool, m: Msg| -> Element<'_, Message> {
        let style = if primary { theme::btn_primary } else { theme::btn_outline };
        ui::label_button(None, label, theme::BODY, 32.0, 10.0, style, Some(um(m))).into()
    };

    let mut body = column![muted(format!("You have {}. Halo {} is out.", up::THIS, u.version), theme::BODY)].spacing(12);
    if let Some(e) = &st.error {
        body = body.push(text(e.as_str()).size(theme::BODY).color(k.destructive));
    }
    let mut footer = row![].spacing(8).align_y(Alignment::Center);
    match &st.step {
        Step::Offered | Step::Loaded(_) => {
            if !u.notes.is_empty() {
                body = body.push(
                    container(
                        scrollable(notes(&u.notes).padding(Padding::ZERO.right(12.0)))
                            .direction(theme::vscroll())
                            .style(theme::scroll),
                    )
                    .max_height(300),
                );
            }
            let hint = if !u.can_install() {
                "This Halo can't update itself. Download the new version from its page and install it."
            } else if u.asks_password() {
                "Your system asks for your password. Halo closes and opens again."
            } else {
                "Halo closes and opens again."
            };
            body = body.push(muted(hint, theme::SMALL));
            footer = footer.push(btn("Skip this version", false, Msg::Skip)).push(ui::fill());
            // After an error there is no room for it; × does the same.
            if st.error.is_none() {
                footer = footer.push(btn("Later", false, Msg::Close));
            }
            if u.can_install() {
                if st.error.is_some() {
                    footer = footer.push(btn("Open download page", false, Msg::OpenPage));
                }
                footer = footer.push(btn(if st.error.is_some() { "Try again" } else { "Update and restart" }, true, Msg::Get));
            } else {
                footer = footer.push(btn("Open download page", true, Msg::OpenPage));
            }
        }
        Step::Loading(p) => {
            let f = p.fraction(u);
            body = body.push(
                column![
                    ui::progress(f, 6.0, k.primary, 3.0),
                    muted(format!("Downloading… {:.0}%", (f * 100.0).floor()), theme::SMALL),
                ]
                .spacing(8),
            );
            footer = footer.push(ui::fill()).push(btn("Cancel", false, Msg::Stop));
        }
        Step::Installing => {
            body = body.push(
                row![spin(Spinner::Loader, 16.0, spin_angle(), k.muted_fg), muted("Installing…", theme::BODY)]
                    .spacing(8)
                    .align_y(Alignment::Center),
            );
        }
        Step::Handed => {
            body = body.push(text("Install it in the window that opens, then quit Halo and start it again.").size(theme::BODY));
            footer = footer.push(ui::fill()).push(btn("Done", true, Msg::Close));
        }
    }
    let footer = (!matches!(st.step, Step::Installing)).then(|| footer.into());
    Some(ui::modal("New version of Halo", body, footer, WIDTH, um(Msg::Close)))
}

/// Release notes: headings and list items of the Markdown, as plain text.
fn notes<'a>(md: &str) -> iced::widget::Column<'a, Message> {
    let mut col = column![].spacing(6).width(Length::Fill);
    for l in md.lines().map(str::trim).filter(|l| !l.is_empty()) {
        col = col.push(if l.starts_with('#') {
            Element::from(text(plain(l.trim_start_matches('#'))).size(theme::BODY).font(theme::MEDIUM))
        } else if let Some(item) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            row![muted("•", theme::SMALL), muted(plain(item), theme::SMALL).width(Length::Fill)].spacing(8).into()
        } else {
            muted(plain(l), theme::SMALL).into()
        });
    }
    col
}

/// Without Markdown's bold, italic and code marks; links keep their text.
fn plain(s: &str) -> String {
    let s = s.replace("**", "").replace('`', "");
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some((before, after)) = rest.split_once('[') {
        out.push_str(before);
        match after.split_once("](").and_then(|(label, r)| r.split_once(')').map(|(_, r)| (label, r))) {
            Some((label, r)) if !label.contains(['[', ']']) => {
                out.push_str(label);
                rest = r;
            }
            _ => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    // `*word*`
    out.replace('*', "").trim().to_string()
}

// ── Settings → General ────────────────────────────────────────────────────────

pub fn settings(app: &Halo) -> Element<'_, Message> {
    let st = &app.updater;
    let check: Element<'_, Message> = if st.looking {
        outline_btn(Some(spin(Spinner::Loader, 14.0, spin_angle(), t().muted_fg).into()), "Checking…", None)
    } else if st.new.is_some() {
        outline_btn(None, "Show update", Some(um(Msg::Open)))
    } else {
        outline_btn(None, "Check now", Some(um(Msg::CheckNow)))
    };
    let said = match (&st.new, &st.said) {
        (Some(_), _) => "A new version is out.",
        (None, Some(s)) => s.as_str(),
        (None, None) => "",
    };
    column![
        section_header("Updates", "New versions come from Halo's page on GitHub."),
        setting_row(concat!("Halo ", env!("CARGO_PKG_VERSION")), said, check),
        setting_row(
            "Check for updates automatically",
            "Once a day. Nothing about you is sent, and nothing is installed before you say so.",
            ui::toggle(!st.auto_off, um(Msg::SetAuto(st.auto_off))),
        ),
    ]
    .padding(Padding::ZERO.top(24.0))
    .into()
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn notes_lose_their_markdown() {
        assert_eq!(plain("**Edit tags…** is `small` ([PR 9](https://x/9)), [new] and *fast*"), "Edit tags… is small (PR 9), [new] and fast");
        assert_eq!(plain(" New"), "New");
    }
}
