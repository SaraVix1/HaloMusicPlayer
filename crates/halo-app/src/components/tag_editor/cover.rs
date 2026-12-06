//! Tag editor — cover art for one song, or for songs that are all from one
//! album. The tools (choose an image, take the embedded one, load from a URL,
//! search MusicBrainz / Cover Art Archive) each end in the crop view
//! (`crop.rs`); the result is a pending new cover that "Preview changes"
//! writes into the selected songs, with undo (`tag_editor::cover_changes`).

use halo_backend::commands::metadata_editor::{self as me, CoverSuggestion};
use iced::widget::{button, center, column, container, image, row, stack, text, text_input, tooltip::Position};
use iced::{Alignment, ContentFit, Element, Length, Padding, Task};

use super::{cover_label, cover_scope, crop, selection, tm, Msg as TMsg, Stage, State};
use crate::app::{bg, Halo, Message};
use crate::icons::Icon;
use crate::theme::{self, a, t};
use crate::ui::{self, spin, spin_angle, tip, Spinner};

pub const URL_INPUT: &str = "tag-editor-cover-url";

/// Which cover dialog is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Url,
    Online,
    Crop,
}

#[derive(Default)]
pub struct Cover {
    /// The cropped / compressed new cover waiting for "Preview changes".
    pub new_path: Option<String>,
    /// The selection it was made for (see `cover_scope`); a different
    /// selection drops it.
    pub scope: Option<String>,
    pub url: String,
    pub url_loading: bool,
    pub url_error: Option<String>,
    pub extracting: bool,
    pub suggestions: Option<Vec<(CoverSuggestion, Option<image::Handle>)>>,
    pub suggestions_loading: bool,
    pub suggestions_error: Option<String>,
    pub picking: Option<usize>,
    pub crop: Option<crop::CropState>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    PickFile,
    Picked(Option<String>),
    Extract,
    Extracted(Result<String, String>),
    UrlMode,
    Clipboard(Option<String>),
    Url(String),
    LoadUrl,
    UrlLoaded(Result<String, String>),
    OnlineMode,
    Suggestions(Result<Vec<CoverSuggestion>, String>),
    Thumb(usize, Option<Vec<u8>>),
    Pick(usize),
    Fetched(Result<String, String>),
    /// Forget the pending new cover.
    Discard,
}

fn cm(m: Msg) -> Message {
    tm(TMsg::Cover(m))
}

/// `looksLikeImageUrl`: http(s) URL whose path ends in an image extension
/// or whose host looks like an image CDN.
pub fn looks_like_image_url(s: &str) -> bool {
    let s = s.trim();
    if !(s.starts_with("http://") || s.starts_with("https://")) || s.contains(char::is_whitespace) {
        return false;
    }
    let lower = s.to_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or("");
    let ext = [".jpg", ".jpeg", ".png", ".gif", ".bmp", ".webp"].iter().any(|e| path.ends_with(e));
    ext || lower.contains("/i.") || lower.contains("/img.") || lower.contains("/image.")
}

fn go_to_crop(st: &mut State, path: String) -> Task<Message> {
    st.cover.crop = Some(crop::CropState::new(path));
    st.stage = Stage::Cover(Mode::Crop);
    Task::none()
}

fn fetch_bytes(url: String) -> Option<Vec<u8>> {
    let resp = ureq::get(&url)
        .set("User-Agent", "Halo/1.0 (desktop music player)")
        .call()
        .ok()?;
    let mut buf = Vec::new();
    use std::io::Read;
    resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut buf).ok()?;
    Some(buf)
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    let backend = app.backend.clone();
    let st = &mut app.tag_editor;
    match m {
        Msg::PickFile => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .add_filter("Images", &["jpg", "jpeg", "png", "bmp", "gif", "webp"])
                    .pick_file()
                    .await
                    .map(|h| h.path().to_string_lossy().into_owned())
            },
            |p| cm(Msg::Picked(p)),
        ),
        Msg::Picked(None) => Task::none(),
        Msg::Picked(Some(p)) => go_to_crop(st, p),
        Msg::Extract => {
            let Some(id) = selection(st).first().map(|t| t.id) else { return Task::none() };
            st.cover.extracting = true;
            bg(&backend, move |b| me::extract_track_art(id, b.clone(), b.db()), |r| cm(Msg::Extracted(r)))
        }
        Msg::Extracted(r) => {
            st.cover.extracting = false;
            match r {
                Ok(p) => go_to_crop(st, p),
                Err(e) => {
                    st.error = Some(e);
                    Task::none()
                }
            }
        }
        Msg::UrlMode => {
            st.cover.url_error = None;
            st.stage = Stage::Cover(Mode::Url);
            Task::batch([
                iced::clipboard::read().map(|c| cm(Msg::Clipboard(c))),
                iced::widget::operation::focus(URL_INPUT),
            ])
        }
        Msg::Clipboard(c) => {
            if let Some(c) = c.filter(|c| looks_like_image_url(c)) {
                if st.cover.url.is_empty() {
                    st.cover.url = c.trim().to_string();
                }
            }
            Task::none()
        }
        Msg::Url(u) => {
            st.cover.url = u;
            Task::none()
        }
        Msg::LoadUrl => {
            let u = st.cover.url.trim().to_string();
            if u.is_empty() || st.cover.url_loading {
                return Task::none();
            }
            st.cover.url_loading = true;
            st.cover.url_error = None;
            bg(&backend, move |b| me::fetch_art_from_url(u, b), |r| cm(Msg::UrlLoaded(r)))
        }
        Msg::UrlLoaded(r) => {
            st.cover.url_loading = false;
            match r {
                Ok(p) => {
                    st.cover.url.clear();
                    go_to_crop(st, p)
                }
                Err(e) => {
                    st.cover.url_error = Some(e);
                    Task::none()
                }
            }
        }
        Msg::OnlineMode => {
            st.stage = Stage::Cover(Mode::Online);
            st.cover.suggestions = None;
            st.cover.suggestions_error = None;
            st.cover.suggestions_loading = true;
            // Prefer the album artist, fall back to the artist.
            let first = selection(st).first().map(|t| {
                let artist = t.album_artists.first().or(t.artists.first()).cloned().unwrap_or_default();
                let artist = artist.split([',', ';', '&']).next().unwrap_or("").trim().to_string();
                (artist, t.album.clone().unwrap_or_default())
            });
            let (artist, album) = first.unwrap_or_default();
            bg(&backend, move |_| me::search_cover_art(artist, album), |r| cm(Msg::Suggestions(r)))
        }
        Msg::Suggestions(r) => {
            st.cover.suggestions_loading = false;
            match r {
                Ok(list) => {
                    let tasks: Vec<Task<Message>> = list
                        .iter()
                        .enumerate()
                        .map(|(i, s)| {
                            let url = s.thumbnail_url.clone();
                            bg(&backend, move |_| fetch_bytes(url), move |b| cm(Msg::Thumb(i, b)))
                        })
                        .collect();
                    st.cover.suggestions = Some(list.into_iter().map(|s| (s, None)).collect());
                    Task::batch(tasks)
                }
                Err(e) => {
                    st.cover.suggestions_error = Some(e);
                    Task::none()
                }
            }
        }
        Msg::Thumb(i, bytes) => {
            if let Some(list) = st.cover.suggestions.as_mut() {
                if let (Some(slot), Some(b)) = (list.get_mut(i), bytes) {
                    slot.1 = Some(image::Handle::from_bytes(b));
                }
            }
            Task::none()
        }
        Msg::Pick(i) => {
            let Some((s, _)) = st.cover.suggestions.as_ref().and_then(|l| l.get(i)).cloned() else {
                return Task::none();
            };
            st.cover.picking = Some(i);
            bg(
                &backend,
                move |b| {
                    me::fetch_art_from_url(s.full_url.clone(), b.clone())
                        .or_else(|_| me::fetch_art_from_url(s.thumbnail_url.clone(), b))
                },
                |r| cm(Msg::Fetched(r)),
            )
        }
        Msg::Fetched(r) => {
            st.cover.picking = None;
            match r {
                Ok(p) => go_to_crop(st, p),
                Err(e) => {
                    st.cover.suggestions_error = Some(e);
                    Task::none()
                }
            }
        }
        Msg::Discard => {
            st.cover.new_path = None;
            st.cover.scope = None;
            Task::none()
        }
    }
}

/// A cover tool is working (its spinner needs redraws).
pub fn busy(st: &State) -> bool {
    let c = &st.cover;
    c.extracting
        || c.url_loading
        || c.suggestions_loading
        || c.picking.is_some()
        || c.crop.as_ref().is_some_and(|x| x.processing)
}

/// The pending new cover, if it still fits the selection.
pub fn pending(st: &State) -> Option<&str> {
    let c = &st.cover;
    c.new_path.as_deref().filter(|_| c.scope.is_some() && c.scope == cover_scope(st))
}

fn tool<'a>(i: Icon, label: &'static str, msg: Option<Message>) -> Element<'a, Message> {
    tip(
        button(ui::icon_box(i, 13.0, 28.0, 28.0))
            .padding(0)
            .style(|th, s| {
                let mut st = theme::btn_outline(th, s);
                st.background = matches!(s, button::Status::Hovered).then(|| a(t().muted, 0.4).into());
                st.text_color = if matches!(s, button::Status::Hovered) { t().foreground } else { t().muted_fg };
                st.border.color = t().border;
                st.border.radius = theme::radius(theme::R_MD);
                st
            })
            .on_press_maybe(msg),
        label,
        Position::Top,
    )
}

/// The Cover section at the top of the edit panel.
pub fn section(st: &State) -> Element<'_, Message> {
    let k = t();
    let head = text("Cover").size(theme::SMALL).font(theme::MEDIUM).color(if pending(st).is_some() { k.primary } else { k.muted_fg });
    let Some(scope) = cover_label(st) else {
        return column![head, ui::muted("Select one song, or songs from one album, to change the cover.", theme::SMALL)]
            .spacing(4)
            .into();
    };
    let new = pending(st);
    let current = new.or_else(|| selection(st).first().and_then(|t| t.art_path.as_deref()));
    let mut preview = stack![ui::art(current, 88.0, theme::R_MD)];
    if st.cover.extracting {
        preview = preview.push(
            center(spin(Spinner::Loader, 18.0, spin_angle(), theme::WHITE))
                .width(88)
                .height(88)
                .style(theme::backdrop(0.4)),
        );
    }
    let mut tools = row![
        tool(Icon::FolderOpen, "Choose an image", Some(cm(Msg::PickFile))),
        tool(Icon::ImageOff, "Use the song's embedded cover", (!st.cover.extracting).then(|| cm(Msg::Extract))),
        tool(Icon::Link2, "From a web address", Some(cm(Msg::UrlMode))),
        tool(Icon::Search, "Search online", Some(cm(Msg::OnlineMode))),
    ]
    .spacing(4);
    if new.is_some() {
        tools = tools.push(tool(Icon::X, "Keep the current cover", Some(cm(Msg::Discard))));
    }
    let note = if new.is_some() {
        format!("New cover for {scope} — written when you save.")
    } else {
        format!("For {scope}.")
    };
    column![
        head,
        row![preview, column![ui::muted(note, theme::SMALL), tools.wrap().vertical_spacing(4)].spacing(8)]
            .spacing(12)
            .align_y(Alignment::Start),
    ]
    .spacing(6)
    .into()
}

fn btn<'a>(label: &'static str, primary: bool, msg: Option<Message>) -> Element<'a, Message> {
    button(text(label).size(theme::BODY).font(theme::MEDIUM))
        .padding(Padding::from([5.0, 12.0]))
        .style(if primary { theme::btn_primary } else { theme::btn_outline })
        .on_press_maybe(msg)
        .into()
}

/// The URL / online search / crop dialogs.
pub fn dialog(st: &State, mode: Mode) -> Element<'_, Message> {
    let k = t();
    let c = &st.cover;
    let close = tm(TMsg::Dismiss);
    match mode {
        Mode::Url => {
            let mut body = column![
                ui::muted("Paste the web address of an image.", theme::SMALL),
                text_input("https://…", &c.url)
                    .id(URL_INPUT)
                    .on_input(|u| cm(Msg::Url(u)))
                    .on_submit(cm(Msg::LoadUrl))
                    .size(theme::BODY)
                    .padding(Padding::from([4.0, 8.0]))
                    .style(theme::input_muted),
            ]
            .spacing(10);
            if let Some(e) = &c.url_error {
                body = body.push(text(e.as_str()).size(theme::SMALL).color(theme::RED_400));
            }
            let can = !c.url.trim().is_empty() && !c.url_loading;
            let footer = row![
                iced::widget::space().width(Length::Fill),
                btn("Cancel", false, Some(close.clone())),
                btn(if c.url_loading { "Loading…" } else { "Load" }, true, can.then(|| cm(Msg::LoadUrl))),
            ]
            .spacing(8);
            ui::modal("Cover from a web address", body, Some(footer.into()), 480.0, close)
        }
        Mode::Online => {
            let mut body = column![].spacing(10);
            if c.suggestions_loading {
                body = body.push(center(spin(Spinner::Loader, 20.0, spin_angle(), k.muted_fg)).height(120));
            }
            if let Some(e) = &c.suggestions_error {
                body = body.push(text(e.as_str()).size(theme::SMALL).color(theme::RED_400));
            }
            if let (Some(list), false) = (&c.suggestions, c.suggestions_loading) {
                if list.is_empty() {
                    body = body.push(ui::muted("No covers found for this album.", theme::SMALL));
                }
                let mut grid = column![].spacing(8);
                for (ri, chunk) in list.chunks(4).enumerate() {
                    let mut r = row![].spacing(8);
                    for (ci, (s, handle)) in chunk.iter().enumerate() {
                        let i = ri * 4 + ci;
                        let thumb: Element<'_, Message> = match handle {
                            Some(h) => image(h.clone())
                                .width(Length::Fill)
                                .height(110)
                                .content_fit(ContentFit::Cover)
                                .border_radius(theme::R_SM)
                                .into(),
                            None => container(iced::widget::Space::new())
                                .width(Length::Fill)
                                .height(110)
                                .style(theme::muted_box(1.0, theme::R_SM))
                                .into(),
                        };
                        let mut cell = stack![thumb];
                        if c.picking == Some(i) {
                            cell = cell.push(
                                center(spin(Spinner::Loader, 16.0, spin_angle(), theme::WHITE))
                                    .height(110)
                                    .style(theme::backdrop(0.5)),
                            );
                        }
                        let label = match &s.date {
                            Some(dt) => format!("{} ({dt})", s.title),
                            None => s.title.clone(),
                        };
                        r = r.push(
                            container(column![
                                button(cell)
                                    .padding(0)
                                    .width(Length::Fill)
                                    .style(|_, st| iced::widget::button::Style {
                                        border: theme::border(
                                            if matches!(st, button::Status::Hovered) { t().ring } else { iced::Color::TRANSPARENT },
                                            2.0,
                                            theme::R_SM,
                                        ),
                                        ..Default::default()
                                    })
                                    .on_press_maybe(c.picking.is_none().then(|| cm(Msg::Pick(i)))),
                                ui::trunc(label, theme::SMALL).color(k.muted_fg),
                            ]
                            .spacing(4))
                            .width(Length::FillPortion(1)),
                        );
                    }
                    for _ in chunk.len()..4 {
                        r = r.push(ui::fill());
                    }
                    grid = grid.push(r);
                }
                body = body.push(
                    iced::widget::scrollable(grid)
                        .direction(theme::vscroll())
                        .style(theme::scroll)
                        .height(Length::Fixed(320.0)),
                );
            }
            let footer = row![iced::widget::space().width(Length::Fill), btn("Cancel", false, Some(close.clone()))];
            ui::modal("Cover suggestions", body, Some(footer.into()), 600.0, close)
        }
        Mode::Crop => {
            let body: Element<'_, Message> = match &c.crop {
                Some(cs) => crop::view(cs),
                None => ui::muted("No image.", theme::SMALL).into(),
            };
            ui::modal("Crop the cover", body, None, 600.0, close)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::looks_like_image_url;

    #[test]
    fn image_urls() {
        assert!(looks_like_image_url("https://x.com/a/b.JPG?w=10"));
        assert!(looks_like_image_url("https://i.imgur.com/abc"));
        assert!(!looks_like_image_url("hello world"));
        assert!(!looks_like_image_url("https://example.com/page"));
    }
}
