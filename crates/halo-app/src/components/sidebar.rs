//! Icon-only navigation rail: Home, Library, Playlists, Tag editor, Search (opens the
//! Ctrl+K palette); Settings pinned to the bottom, above it
//! the update button when there is a newer Halo. Labels show as tooltips.
//! The queue is the slide-in panel (≡ in the now-playing bar).

use iced::widget::{button, column, container, tooltip::Position};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{Halo, Message};
use crate::components::{palette, updater};
use crate::icons::Icon;
use crate::route::{Route, Section};
use crate::theme;
use crate::ui::{icon_box, tip};

fn nav_button<'a>(i: Icon, label: &'static str, active: bool, msg: Message) -> Element<'a, Message> {
    let b = button(icon_box(i, 20.0, 44.0, 44.0))
        .padding(0)
        .style(theme::btn_nav(active))
        .on_press(msg);
    tip(b, label, Position::Right)
}

pub fn view(app: &Halo) -> Element<'_, Message> {
    let section = app.route().section();
    type Item = (Icon, &'static str, Option<(Section, Route)>);
    let mut items: Vec<Item> = vec![
        (Icon::House, "Home", Some((Section::Home, Route::Home))),
        // Library(None) opens the last visited tab.
        (Icon::Library, "Library", Some((Section::Library, Route::Library(None)))),
        (Icon::ListMusic, "Playlists", Some((Section::Playlists, Route::Playlists))),
        (Icon::Search, "Search (Ctrl+K)", None),
    ];
    if app.pages.audiobooks.enabled() {
        // Between the tag editor and search.
        items.insert(4, (Icon::BookHeadphones, "Audiobooks", Some((Section::Audiobooks, Route::Audiobooks))));
    }

    let mut top = column![].spacing(6).align_x(Alignment::Center);
    for (i, label, target) in items {
        let (active, msg) = match target {
            Some((s, r)) => (section == s, Message::Navigate(r)),
            None => (false, Message::Palette(palette::Msg::Open)),
        };
        top = top.push(nav_button(i, label, active, msg));
    }

    let settings = nav_button(
        Icon::Settings,
        "Settings",
        section == Section::Settings,
        Message::Navigate(Route::Settings(None)),
    );

    let mut bottom = column![].spacing(6).align_x(Alignment::Center);
    if let Some(label) = updater::offer(app) {
        let b = button(icon_box(Icon::CloudDownload, 20.0, 44.0, 44.0))
            .padding(0)
            .style(theme::btn_nav(true))
            .on_press(Message::Updater(updater::Msg::Open));
        bottom = bottom.push(tip(b, label, Position::Right));
    }

    let rail = column![
        container(top).height(Length::Fill),
        bottom.push(settings),
    ]
    .align_x(Alignment::Center)
    .width(64)
    .height(Length::Fill)
    .padding(Padding::from([8.0, 0.0]));

    container(rail).style(theme::sidebar).height(Length::Fill).into()
}
