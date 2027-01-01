//! What the home screen's widgets show, when they have to be drawn again, and
//! what their buttons do.

use std::sync::Arc;

use halo_backend::audio::PlaybackStatus;
use halo_backend::commands::player::{self, FullPlayerState};
use halo_backend::commands::sessions;
use halo_backend::looks::{self, Colors};
use halo_backend::{phone, Backend};

use crate::books::{self, BookAction, BookNow};
use crate::{lastfm, music, Listener, Phone, PlayerView};

/// The ring moves in this many steps: each one draws a widget again.
const STEPS: u64 = 50;

/// By day and by night: Android changes over without Halo.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct DayNight {
    pub day: Colors,
    pub night: Colors,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct WidgetsView {
    pub material: bool,
    /// In the colours of the song.
    pub song_colors: DayNight,
    pub song: Option<SongWidget>,
    /// In the colours of the book.
    pub book_colors: DayNight,
    pub book: Option<BookWidget>,
    /// Without a song or a book.
    pub no_song: String,
    pub no_book: String,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct SongWidget {
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub is_playing: bool,
    /// How far the song is, 0 to 1.
    pub at: f32,
    pub shuffle: bool,
    /// "Shuffle, on"
    pub shuffle_text: String,
    /// `None`: no heart.
    pub loved: Option<bool>,
    /// "Love on Last.fm, off"
    pub love_text: String,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct BookWidget {
    pub key: String,
    pub title: String,
    /// "Chapter 7, 42%"
    pub about: String,
    pub cover: Option<String>,
    pub is_playing: bool,
}

/// A button of a widget. It can be older than what plays now: play never
/// pauses, and pause never plays.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Press {
    Play,
    Pause,
    Next,
    Previous,
    Shuffle,
    Love,
    PlayBook { key: String },
}

/// Music can start with it: Android wants to know before.
#[uniffi::export]
pub fn press_plays(press: Press) -> bool {
    matches!(press, Press::Play | Press::Next | Press::Previous | Press::PlayBook { .. })
}

fn steps(v: &PlayerView) -> u64 {
    v.now.as_ref().filter(|n| n.length_ms > 0).map_or(0, |n| (v.position_ms * STEPS / n.length_ms).min(STEPS))
}

/// "Chapter 7, 42%"
fn about(b: &BookNow) -> String {
    let chapter = format!("Chapter {}", b.chapter + 1);
    match b.left.split_once('%') {
        Some((percent, _)) => format!("{chapter}, {percent}%"),
        // (Not begun, or done.)
        None if b.left.starts_with(|c: char| c.is_ascii_digit()) => chapter,
        None => b.left.clone(),
    }
}

fn song(v: PlayerView, loved: Option<bool>) -> Option<SongWidget> {
    let at = steps(&v) as f32 / STEPS as f32;
    let state = |name: &str, on: bool| format!("{name}, {}", if on { "on" } else { "off" });
    v.now.map(|n| SongWidget {
        title: n.title,
        artist: n.artist,
        cover: n.cover,
        is_playing: v.is_playing,
        at,
        shuffle: v.shuffle,
        shuffle_text: state("Shuffle", v.shuffle),
        loved,
        love_text: state("Love on Last.fm", loved == Some(true)),
    })
}

fn book(b: BookNow) -> BookWidget {
    BookWidget { about: about(&b), key: b.key, title: b.title, cover: b.cover, is_playing: b.is_playing }
}

/// What the widgets showed last, apart from the ring; the ring.
#[derive(Default)]
pub struct Shown(Option<(Option<SongWidget>, Option<BookWidget>)>, u64);

impl Shown {
    /// Must widgets be drawn again? `Some(true)`: only the ring.
    pub fn next(&mut self, v: &PlayerView, b: Option<&BookNow>) -> Option<bool> {
        let ring = steps(v);
        let now = (song(PlayerView { position_ms: 0, ..v.clone() }, None), b.cloned().map(book));
        if self.0.as_ref() != Some(&now) {
            *self = Self(Some(now), ring);
            return Some(false);
        }
        let moved = self.1 != ring;
        self.1 = ring;
        moved.then_some(true)
    }
}

/// `heart`: a widget that is large enough for one is on the home screen.
pub fn view(phone: &Phone, heart: bool, app: &Backend, listener: &Arc<dyn Listener>) -> Result<WidgetsView, String> {
    let s: FullPlayerState = player::get_player_state(app.clone())?;
    let v = music(&s, app)?;
    let b = books::now(&s, app)?;
    let loved = match &v.now {
        Some(n) if heart => lastfm::loved_later(n.song, app, listener),
        _ => None,
    };
    let look = |cover: Option<&str>, dark| looks::look(&Phone { dark, ..phone.clone() }, cover, app.db());
    let both = |cover: Option<&str>| Ok::<_, String>(DayNight { day: look(cover, false)?.colors, night: look(cover, true)?.colors });
    let song_cover = v.now.as_ref().and_then(|n| n.cover.clone());
    Ok(WidgetsView {
        material: look(None, false)?.material,
        song_colors: both(song_cover.as_deref())?,
        song: song(v, loved),
        book_colors: both(b.as_ref().and_then(|b| b.cover.as_deref()))?,
        book: b.map(book),
        no_song: "Tap to play something".into(),
        no_book: "Tap to choose a book".into(),
    })
}

pub fn press(press: Press, app: &Backend, listener: &Arc<dyn Listener>) -> Result<(), String> {
    let b = || app.clone();
    let v = music(&player::get_player_state(b())?, app)?;
    match press {
        Press::Play if v.is_playing => Ok(()),
        Press::Play => sessions::resume_music(app),
        Press::Pause => phone::pause(app),
        Press::Next => sessions::take_over(app).and_then(|_| player::next_track(b())),
        Press::Previous => sessions::take_over(app).and_then(|_| player::previous_track(b())),
        Press::Shuffle => {
            player::set_shuffle(b(), !v.shuffle)?;
            crate::refresh(app);
            Ok(())
        }
        Press::Love => match v.now {
            Some(n) => lastfm::love_or_not(n.song, app, listener),
            None => Ok(()),
        },
        Press::PlayBook { key } => {
            let s = player::get_player_state(b())?;
            if s.book.as_ref() == Some(&key) && s.player.status == PlaybackStatus::Playing {
                return Ok(());
            }
            books::act(app, BookAction::Toggle { key }, listener, || Ok(()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Playing, Repeat};

    fn playing(position_ms: u64, is_playing: bool) -> PlayerView {
        let now = Playing {
            song: 7,
            title: "Lantern Street".into(),
            artist: "Paper Lanterns".into(),
            album: "Festival Lights".into(),
            cover: None,
            length_ms: 200_000,
            stars: 0,
            format: "FLAC".into(),
            more: String::new(),
        };
        PlayerView { now: Some(now), is_playing, position_ms, speed: 1.0, shuffle: true, repeat: Repeat::Off, repeat_text: String::new(), book: None }
    }

    fn salt(chapter: u32, left: &str) -> BookNow {
        BookNow {
            key: "/b/Salt".into(),
            title: "The Salt Road".into(),
            cover: None,
            chapter,
            chapter_title: "The Ferryman".into(),
            ms: 0,
            length_ms: 10,
            is_playing: false,
            left: left.into(),
            speed: 1.0,
            speed_text: "1×".into(),
            back: None,
        }
    }

    #[test]
    fn a_song_and_a_book() {
        let s = song(playing(100_999, true), Some(true)).unwrap();
        assert_eq!((s.title.as_str(), s.at, s.cover), ("Lantern Street", 0.5, None));
        assert_eq!((s.shuffle_text.as_str(), s.love_text.as_str()), ("Shuffle, on", "Love on Last.fm, on"));
        assert_eq!(song(PlayerView { now: None, ..playing(0, false) }, None), None);
        let unknown = PlayerView { now: playing(0, false).now.map(|n| Playing { length_ms: 0, ..n }), ..playing(5, false) };
        assert_eq!(song(unknown, None).unwrap().at, 0.0, "a length nobody knows");
        let says = |b| book(b).about;
        assert_eq!(says(salt(6, "42%, 6 h 18 min left")), "Chapter 7, 42%");
        assert_eq!(says(salt(0, "11 h 2 min")), "Chapter 1");
        assert_eq!(says(salt(9, "Finished")), "Finished");
    }

    #[test]
    fn drawn_again_only_for_what_is_seen() {
        let mut shown = Shown::default();
        let b = salt(6, "42%, 6 h 18 min left");
        assert_eq!(shown.next(&playing(0, true), Some(&b)), Some(false), "the first time");
        assert_eq!(shown.next(&playing(3_900, true), Some(&b)), None, "less than a step");
        assert_eq!(shown.next(&playing(4_000, true), Some(&b)), Some(true), "the ring");
        assert_eq!(shown.next(&playing(4_000, false), Some(&b)), Some(false), "paused");
        assert_eq!(shown.next(&playing(4_000, false), Some(&b)), None);
        assert_eq!(shown.next(&playing(4_000, false), Some(&salt(6, "42%, 6 h 17 min left"))), None, "the widget doesn't show the time left");
        assert_eq!(shown.next(&playing(4_000, false), Some(&salt(7, "43%, 6 h left"))), Some(false));
        assert_eq!(shown.next(&playing(4_000, false), None), Some(false), "no book");
        let drawn = (0..200).filter(|s| shown.next(&playing(s * 1000, true), None).is_some()).count();
        assert!(drawn <= 50, "{drawn} times in a song");
    }

    #[test]
    fn what_can_start_music() {
        assert!(press_plays(Press::Play) && press_plays(Press::PlayBook { key: String::new() }));
        assert!(!press_plays(Press::Pause) && !press_plays(Press::Love) && !press_plays(Press::Shuffle));
    }
}
