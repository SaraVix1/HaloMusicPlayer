//! Song lists: the Library Songs tab, and filtered lists (an album, artist,
//! genre …) shown inside their Library tab with a breadcrumb.

use halo_backend::commands::library::{self, AlbumCredits, TracksQuery};
use iced::widget::{button, column, row, text};
use iced::{Alignment, Element, Padding, Task};

use super::tracks::{self, Variant};
use super::Msg;
use crate::app::{bg, Halo, Message};
use crate::theme;

pub fn query_for(q: &TracksQuery) -> TracksQuery {
    let mut q = q.clone();
    q.sort.get_or_insert_with(|| "title".into());
    q.direction.get_or_insert_with(|| "asc".into());
    q
}

pub fn load(app: &mut Halo, q: TracksQuery) -> Task<Message> {
    app.pages.songs.loading = !app.pages.songs.loaded;
    app.pages.songs.error = None;
    let q2 = query_for(&q);
    // A composer's page shows their photo.
    let photo = match q.composer.clone() {
        Some(c) => app.want_composer_images(vec![c]),
        None => Task::none(),
    };
    // An album page also shows who made it (composers, album artists).
    let credits = match q.album.clone() {
        Some(album) => bg(
            &app.backend,
            {
                let album = album.clone();
                move |b| library::album_credits(&album, b.db())
            },
            move |r| Message::Page(Msg::AlbumCredits(album, r)),
        ),
        None => Task::none(),
    };
    Task::batch([
        bg(
            &app.backend,
            move |b| library::get_tracks(q2, b.db()),
            move |r| Message::Page(Msg::SongsLoaded(q, r)),
        ),
        credits,
        photo,
    ])
}

/// The Songs tab (no filter), or a filtered list inside its Library tab:
/// `Genres › Beat`, `Artists › …`; an album gets a header with its cover
/// and album-style rows.
pub fn view<'a>(app: &'a Halo, q: &'a TracksQuery) -> Element<'a, Message> {
    let list = &app.pages.songs;
    if crate::route::is_all_songs(q) {
        return tracks::page(app, None, list, Variant::Songs, super::common::empty_or_note(app, "No songs."), false);
    }
    let tab = crate::route::filter_tab(q);
    let label = crate::route::filter_label(q).unwrap_or_default();
    if q.album.is_some() {
        let head = album_header(app, tab, label);
        return tracks::page(app, Some(head), list, Variant::Album, super::common::note("No songs on this album."), false);
    }
    let head = match &q.composer {
        Some(name) => composer_header(app, name, super::library::crumbs(app, tab, label)),
        None => super::library::crumbs(app, tab, label),
    };
    tracks::page(app, Some(head), list, Variant::Songs, super::common::note("No songs match."), false)
}

/// One credits line: clickable names (each opens its song list), then
/// "+N more". `None` when there are no names.
fn credit_line<'a>(
    line: Option<(&'a [String], usize)>,
    size: f32,
    font: iced::Font,
    color: iced::Color,
    query: fn(String) -> TracksQuery,
) -> Option<Element<'a, Message>> {
    let k = theme::t();
    let (names, more) = line?;
    let mut r = row![].align_y(Alignment::Center);
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            r = r.push(text(", ").size(size).color(color));
        }
        r = r.push(
            button(text(name.as_str()).size(size).font(font))
                .padding(Padding::ZERO)
                .style(theme::btn_text(color, k.primary))
                .on_press(Message::Navigate(crate::route::Route::Songs(query(name.clone())))),
        );
    }
    if more > 0 {
        r = r.push(text(format!(" +{more} more")).size(theme::SMALL).color(k.muted_fg));
    }
    Some(r.wrap().into())
}

/// A composer's page header: their round photo (or initials), the
/// breadcrumb, and "Change image".
fn composer_header<'a>(app: &'a Halo, name: &'a str, crumbs: Element<'a, Message>) -> Element<'a, Message> {
    let k = theme::t();
    row![
        crate::ui::avatar(name, app.composer_image(name), 72.0),
        column![
            crumbs,
            button(text("Change image").size(theme::SMALL))
                .padding(Padding::ZERO)
                .style(theme::btn_text(k.muted_fg, k.primary))
                .on_press(Message::Page(Msg::ComposerImage(super::composer_image::Msg::Open(name.to_string())))),
        ]
        .spacing(4),
    ]
    .spacing(16)
    .align_y(Alignment::Center)
    .into()
}

/// The album's credits: composers (prominent, with the first one's small
/// photo), then album artists (small, muted; left out when there are none or
/// they're the composers again).
fn credits<'a>(app: &'a Halo, c: &'a AlbumCredits) -> Vec<Element<'a, Message>> {
    let k = theme::t();
    let composers = credit_line(AlbumCredits::line(&c.composers), theme::BODY, theme::SEMIBOLD, k.foreground, |n| {
        TracksQuery { composer: Some(n), ..Default::default() }
    })
    .map(|line| match c.composers.first() {
        Some(first) => row![crate::ui::avatar(first, app.composer_image(first), 22.0), line]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        None => line,
    });
    let album_artists = credit_line(c.album_artist_line(), theme::SMALL, theme::SANS, k.muted_fg, |n| TracksQuery {
        album_artist: Some(n),
        ..Default::default()
    });
    composers.into_iter().chain(album_artists).collect()
}

/// Album page header: cover, `Albums › Roja`, the composers and album
/// artists, then "1992 · 12 songs · 54 m".
fn album_header<'a>(app: &'a Halo, tab: crate::route::LibraryTab, label: String) -> Element<'a, Message> {
    let tracks = &app.pages.songs.tracks;
    let cover = tracks.iter().find_map(|t| t.album_art_path.as_deref().filter(|p| !p.is_empty()));
    let mut meta = vec![];
    if let Some(y) = tracks.iter().find_map(|t| t.year) {
        meta.push(y.to_string());
    }
    meta.push(crate::format::plural(tracks.len() as i64, "song", "songs"));
    let total: i64 = tracks.iter().filter_map(|t| t.duration_ms).sum();
    if total > 0 {
        meta.push(super::folders::long_duration(total));
    }
    let mut info = column![super::library::crumbs(app, tab, label)].spacing(6);
    let album = match app.route() {
        crate::route::Route::Songs(q) => q.album.as_deref(),
        _ => None,
    };
    if let Some((_, c)) = app.pages.album_credits.as_ref().filter(|(a, _)| Some(a.as_str()) == album) {
        let lines = credits(app, c);
        if !lines.is_empty() {
            info = info.push(column(lines).spacing(2));
        }
    }
    info = info.push(crate::ui::muted(meta.join(" · "), theme::BODY));
    row![crate::ui::art(cover, 96.0, theme::R_LG), info]
    .spacing(16)
    .align_y(Alignment::Center)
    .into()
}
