//! "Change image" on a composer's page: photos suggested by MusicBrainz /
//! Wikidata and Deezer, a local file, or no photo. Whatever is chosen is kept
//! (marked manual) and never replaced by an automatic lookup.

use halo_backend::commands::composer_images::{self as ci, Suggestion};
use iced::widget::{button, column, container, image, row, scrollable, stack, text};
use iced::{ContentFit, Element, Length, Padding, Task};

use crate::app::{bg, Halo, Message};
use crate::theme::{self, t};
use crate::ui;

pub struct State {
    pub name: String,
    pub suggestions: Option<Vec<(Suggestion, Option<image::Handle>)>>,
    pub loading: bool,
    /// A choice is being downloaded / saved.
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Open(String),
    Suggestions(Result<Vec<Suggestion>, String>),
    Thumb(usize, Option<Vec<u8>>),
    Pick(usize),
    PickFile,
    Picked(Option<String>),
    Remove,
    Done(Result<(), String>),
    Close,
}

fn cm(m: Msg) -> Message {
    Message::Page(super::Msg::ComposerImage(m))
}

fn fetch_bytes(url: String) -> Option<Vec<u8>> {
    use std::io::Read;
    let r = ureq::get(&url)
        .set("User-Agent", "HaloMusicPlayer (https://github.com/SaraVix1/HaloMusicPlayer)")
        .timeout(std::time::Duration::from_secs(10))
        .call()
        .ok()?;
    let mut buf = Vec::new();
    r.into_reader().take(5 * 1024 * 1024).read_to_end(&mut buf).ok()?;
    Some(buf)
}

pub fn is_open(app: &Halo) -> bool {
    app.pages.composer_image.is_some()
}

pub fn update(app: &mut Halo, m: Msg) -> Task<Message> {
    if let Msg::Open(name) = m {
        app.pages.composer_image = Some(State {
            name: name.clone(),
            suggestions: None,
            loading: true,
            busy: false,
            error: None,
        });
        return bg(&app.backend, move |_| ci::suggestions(&name), |r| cm(Msg::Suggestions(r)));
    }
    let backend = app.backend.clone();
    let Some(st) = app.pages.composer_image.as_mut() else { return Task::none() };
    match m {
        Msg::Open(_) => Task::none(),
        Msg::Suggestions(r) => {
            st.loading = false;
            match r {
                Ok(list) => {
                    let tasks: Vec<Task<Message>> = list
                        .iter()
                        .enumerate()
                        .map(|(i, s)| {
                            let url = s.thumb_url.clone();
                            bg(&backend, move |_| fetch_bytes(url), move |b| cm(Msg::Thumb(i, b)))
                        })
                        .collect();
                    st.suggestions = Some(list.into_iter().map(|s| (s, None)).collect());
                    Task::batch(tasks)
                }
                Err(_) => {
                    st.suggestions = Some(Vec::new());
                    st.error = Some("Couldn't reach the photo sources. You can still choose a file.".into());
                    Task::none()
                }
            }
        }
        Msg::Thumb(i, bytes) => {
            if let (Some(list), Some(b)) = (st.suggestions.as_mut(), bytes) {
                if let Some(slot) = list.get_mut(i) {
                    slot.1 = Some(image::Handle::from_bytes(b));
                }
            }
            Task::none()
        }
        Msg::Pick(i) => {
            let Some(url) = st.suggestions.as_ref().and_then(|l| l.get(i)).map(|(s, _)| s.full_url.clone()) else {
                return Task::none();
            };
            st.busy = true;
            st.error = None;
            let name = st.name.clone();
            bg(&backend, move |b| ci::set_from_url(&b, &name, &url).map(|_| ()), |r| cm(Msg::Done(r)))
        }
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
        Msg::Picked(Some(path)) => {
            st.busy = true;
            st.error = None;
            let name = st.name.clone();
            bg(&backend, move |b| ci::set_from_file(&b, &name, &path).map(|_| ()), |r| cm(Msg::Done(r)))
        }
        Msg::Remove => {
            st.busy = true;
            let name = st.name.clone();
            bg(&backend, move |b| ci::remove(&b, &name), |r| cm(Msg::Done(r)))
        }
        Msg::Done(r) => {
            st.busy = false;
            match r {
                Ok(()) => app.pages.composer_image = None,
                Err(e) => st.error = Some(e),
            }
            Task::none()
        }
        Msg::Close => {
            app.pages.composer_image = None;
            Task::none()
        }
    }
}

fn btn<'a>(label: &'static str, style: fn(&iced::Theme, button::Status) -> button::Style, msg: Option<Message>) -> Element<'a, Message> {
    button(text(label).size(theme::BODY).font(theme::MEDIUM))
        .padding(Padding::from([5.0, 12.0]))
        .style(style)
        .on_press_maybe(msg)
        .into()
}

pub fn view<'a>(app: &'a Halo, st: &'a State) -> Element<'a, Message> {
    let k = t();
    let ready = !st.busy;
    let head = row![
        ui::avatar(&st.name, app.composer_image(&st.name), 64.0),
        column![
            text(st.name.as_str()).size(theme::BODY).font(theme::SEMIBOLD),
            ui::muted("Pick a photo, choose a file, or remove it. Your choice is kept.", theme::SMALL),
        ]
        .spacing(4),
    ]
    .spacing(12)
    .align_y(iced::Alignment::Center);

    let mut body = column![head].spacing(14);
    if st.loading {
        body = body.push(ui::muted("Looking for photos…", theme::SMALL));
    }
    if let Some(e) = &st.error {
        body = body.push(text(e.as_str()).size(theme::SMALL).color(theme::RED_400));
    }
    if let Some(list) = &st.suggestions {
        if list.is_empty() && st.error.is_none() {
            body = body.push(ui::muted("No photos found online.", theme::SMALL));
        }
        let mut grid = column![].spacing(10);
        for (ri, chunk) in list.chunks(4).enumerate() {
            let mut r = row![].spacing(10);
            for (ci_, (s, handle)) in chunk.iter().enumerate() {
                let i = ri * 4 + ci_;
                let thumb: Element<'a, Message> = match handle {
                    Some(h) => image(h.clone())
                        .width(110)
                        .height(110)
                        .content_fit(ContentFit::Cover)
                        .border_radius(55.0)
                        .into(),
                    None => container(iced::widget::Space::new())
                        .width(110)
                        .height(110)
                        .style(theme::muted_box(1.0, 55.0))
                        .into(),
                };
                r = r.push(
                    column![
                        button(stack![thumb])
                            .padding(0)
                            .style(|_, s| iced::widget::button::Style {
                                border: theme::border(
                                    if matches!(s, button::Status::Hovered) { t().ring } else { iced::Color::TRANSPARENT },
                                    2.0,
                                    57.0,
                                ),
                                ..Default::default()
                            })
                            .on_press_maybe(ready.then(|| cm(Msg::Pick(i)))),
                        container(text(s.label.as_str()).size(theme::SMALL).color(k.muted_fg)).width(110),
                    ]
                    .spacing(4)
                    .width(Length::FillPortion(1)),
                );
            }
            for _ in chunk.len()..4 {
                r = r.push(ui::fill());
            }
            grid = grid.push(r);
        }
        body = body.push(scrollable(grid).direction(theme::vscroll()).style(theme::scroll).height(Length::Shrink));
    }
    if st.busy {
        body = body.push(ui::muted("Saving…", theme::SMALL));
    }
    let footer = row![
        btn("Remove photo", theme::btn_ghost, ready.then(|| cm(Msg::Remove))),
        iced::widget::space().width(Length::Fill),
        btn("Choose a file…", theme::btn_outline, ready.then(|| cm(Msg::PickFile))),
        btn("Close", theme::btn_outline, Some(cm(Msg::Close))),
    ]
    .spacing(8);
    ui::modal("Composer photo", body, Some(footer.into()), 600.0, cm(Msg::Close))
}
