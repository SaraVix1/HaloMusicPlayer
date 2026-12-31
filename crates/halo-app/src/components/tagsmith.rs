//! Halo Tagsmith, for more than Halo's small tag editor does: opened from the
//! right-click menu, the "Edit tags…" dialog and Settings → General; its
//! download page when it isn't installed. Back in Halo, the files of the
//! opened folder are read again if they changed.

use std::path::PathBuf;
use std::sync::LazyLock;

use halo_backend::commands::tagsmith::{self, Opened, PAGE};
use iced::widget::{column, container, row, svg, text};
use iced::{Alignment, Element, Length, Task};

use crate::app::{bg, Halo, Message};
use crate::pages::settings::outline_btn;
use crate::theme;
use crate::ui;

#[derive(Default)]
pub struct State {
    pub installed: bool,
    /// The folder it was opened with last.
    folder: Option<PathBuf>,
    refreshing: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Found(bool),
    /// Open the folder of these songs (none: just start it).
    Open(Vec<i64>),
    Opened(Result<Opened, String>),
    Refreshed(Result<bool, String>),
}

pub fn msg(m: Msg) -> Message {
    Message::Tagsmith(m)
}

/// Is it installed? Asked again whenever a place that offers it opens.
pub fn look(app: &Halo) -> Task<Message> {
    bg(&app.backend, |_| tagsmith::find().is_some(), |f| msg(Msg::Found(f)))
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let st = &mut app.tagsmith;
    match m {
        Msg::Found(f) => {
            st.installed = f;
            Task::none()
        }
        Msg::Open(ids) => bg(
            &app.backend,
            move |b| {
                let opened = tagsmith::open(&b, &ids)?;
                if opened == Opened::NotInstalled {
                    crate::open_url(PAGE).map_err(|e| e.to_string())?;
                }
                Ok(opened)
            },
            |r| msg(Msg::Opened(r)),
        ),
        Msg::Opened(Ok(o)) => {
            st.installed = o != Opened::NotInstalled;
            if let Opened::Folder(Some(f)) = o {
                st.folder = Some(f);
            }
            Task::none()
        }
        Msg::Refreshed(r) => {
            st.refreshing = false;
            r.map_or_else(|e| Task::done(Message::Error(e)), |_| Task::none())
        }
        Msg::Opened(Err(e)) => Task::done(Message::Error(e)),
    }
}

/// The main window has the focus again.
pub fn on_focus(app: &mut Halo) -> Task<Message> {
    let st = &mut app.tagsmith;
    let Some(folder) = st.folder.clone().filter(|_| !st.refreshing) else { return Task::none() };
    st.refreshing = true;
    bg(&app.backend, move |b| tagsmith::refresh(&b, &folder), |r| msg(Msg::Refreshed(r)))
}

/// The card in Settings → General.
pub fn card(app: &Halo) -> Element<'_, Message> {
    static ICON: LazyLock<svg::Handle> =
        LazyLock::new(|| svg::Handle::from_memory(include_bytes!("../../assets/tagsmith/icon.svg").as_slice()));
    let texts = column![
        text("Halo Tagsmith").size(theme::BODY).font(theme::SEMIBOLD),
        ui::muted("Edit the tags of many songs, audiobooks and videos at once.", theme::SMALL),
    ]
    .spacing(2)
    .width(Length::Fill);
    let open = outline_btn(None, if app.tagsmith.installed { "Open" } else { "Get it" }, Some(msg(Msg::Open(vec![]))));
    let card = container(
        row![svg(ICON.clone()).width(40).height(40), texts, open].spacing(16).align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(12)
    .style(theme::muted_box(0.5, theme::R_LG));
    container(card).padding(iced::Padding::ZERO.top(24.0)).into()
}
