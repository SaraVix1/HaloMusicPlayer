//! Settings → Lyrics: which open lyrics services Halo may ask (on unless
//! switched off; a source that is off is never contacted).

use halo_backend::commands::lyrics::{self, LyricsSource};
use iced::widget::{column, container, text};
use iced::{Element, Padding, Task};

use super::{done, msg, section_header, setting_row, Msg as SMsg};
use crate::app::{bg, Halo, Message};
use crate::theme;
use crate::ui;

#[derive(Default)]
pub struct State {
    pub sources: Vec<LyricsSource>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(Vec<LyricsSource>),
    Toggle(&'static str, bool),
}

fn lm(m: Msg) -> Message {
    msg(SMsg::Lyrics(m))
}

pub fn load(app: &mut Halo) -> Task<Message> {
    bg(&app.backend, |b| lyrics::get_sources(b.db()), |s| lm(Msg::Loaded(s)))
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    match m {
        Msg::Loaded(s) => {
            app.pages.settings.lyrics.sources = s;
            Task::none()
        }
        Msg::Toggle(id, on) => {
            if let Some(s) = app.pages.settings.lyrics.sources.iter_mut().find(|s| s.id == id) {
                s.enabled = on;
            }
            bg(&app.backend, move |b| lyrics::set_source_enabled(b.db(), id.into(), on), done)
        }
    }
}

fn about(id: &str) -> &'static str {
    match id {
        "lrclib" => "Open community database (lrclib.net), no account or key. Synced and plain lyrics.",
        _ => "Apple Music catalogue (lrc.red), matched by title and length. Synced lyrics, shown with a link back to lrc.red.",
    }
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    let mut col = column![section_header(
        "Lyrics",
        "Where Halo looks for lyrics a song doesn't already have."
    )];
    for s in &app.pages.settings.lyrics.sources {
        let control: Element<'_, Message> = if s.available {
            ui::toggle(s.enabled, lm(Msg::Toggle(s.id, !s.enabled)))
        } else {
            ui::muted("Not in this build", theme::SMALL).into()
        };
        col = col.push(setting_row(s.name, about(s.id), control));
    }
    col = col.push(
        container(
            column![
                text("What is sent").size(theme::BODY).font(theme::MEDIUM),
                ui::muted(
                    "Only when the lyrics are on screen and the song has none: its title, album, \
                     artist names (never composers) and length. Lyrics in the song's tags or in a \
                     .lrc file beside it are used first, and nothing is asked while the lyrics \
                     panel is closed.",
                    theme::SMALL,
                ),
            ]
            .spacing(4),
        )
        .padding(Padding::ZERO.top(24.0)),
    );
    col.into()
}
