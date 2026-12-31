//! The sleep timer.

use halo_backend::commands::sleep_timer::{self, SleepTimer, SleepTimerInfo};
use halo_backend::{platform, Backend};

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Sleeping {
    /// "29 min"
    pub short: String,
    /// "Stops in 29 min. Cancel the sleep timer."
    pub text: String,
    /// Ask again after this long: the text is another one then.
    pub again_ms: u32,
}

/// `minutes`: `None` stops at the end of the song.
pub fn start(minutes: Option<u32>, fade: bool, app: &Backend) -> Result<(), String> {
    match minutes {
        Some(m) => sleep_timer::set_sleep_timer(app.clone(), m.into(), fade),
        None => sleep_timer::set_sleep_timer_end_of_song(app.clone(), fade),
    }
}

pub fn view(app: &Backend) -> Result<Option<Sleeping>, String> {
    let book = halo_backend::commands::player::get_player_state(app.clone())?.book.is_some();
    Ok(sleeping(&sleep_timer::get_sleep_timer(app.state::<SleepTimer>())?, book))
}

fn sleeping(info: &SleepTimerInfo, book: bool) -> Option<Sleeping> {
    if !info.active {
        return None;
    }
    let view = |short: String, when: String, again_ms| Sleeping { short, text: format!("Stops {when}. Cancel the sleep timer."), again_ms };
    Some(match info.remaining_secs {
        // (What it stops after changes when a book follows music.)
        _ if info.end_of_song => {
            let what = if book { "chapter" } else { "song" };
            view(format!("This {what}"), format!("at the end of this {what}"), 5_000)
        }
        left => {
            let left = left.unwrap_or(0);
            let minutes = left / 60 + 1;
            view(format!("{minutes} min"), format!("in {minutes} min"), (left % 60 + 1) as u32 * 1000)
        }
    })
}

/// "Start, stops at 22:45". `day`: the phone shows 24 hours. `book`: in Halo Books.
#[uniffi::export]
pub fn sleep_start(minutes: Option<u32>, day: bool, book: bool) -> String {
    match minutes.map(platform::local_time_in) {
        None => format!("Start, stops after this {}", if book { "chapter" } else { "song" }),
        Some(None) => "Start".into(),
        Some(Some((h, m))) => format!("Start, stops at {}", time(h, m, day)),
    }
}

fn time(h: u8, m: u8, day: bool) -> String {
    if day {
        return format!("{h:02}:{m:02}");
    }
    format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!([(22, 45), (0, 5)].map(|(h, m)| time(h, m, true)), ["22:45", "00:05"]);
        assert_eq!([(22, 45), (0, 5), (12, 0)].map(|(h, m)| time(h, m, false)), ["10:45 PM", "12:05 AM", "12:00 PM"]);
        let (h, m) = platform::local_time_in(0).unwrap();
        let then = platform::local_time_in(24 * 60).unwrap();
        assert!((i32::from(then.1) - i32::from(m)).rem_euclid(60) <= 1 && h < 24);
    }

    #[test]
    fn time_left() {
        let info = |secs| SleepTimerInfo { active: true, end_of_song: false, remaining_secs: Some(secs), fade: true };
        let at = |secs| sleeping(&info(secs), false).map(|s| (s.short, s.again_ms)).unwrap();
        // (A timer of 30 minutes has 1799 whole seconds left when it starts.)
        assert_eq!(at(1799), ("30 min".into(), 60_000));
        assert_eq!(at(1740), ("30 min".into(), 1_000));
        assert_eq!(at(1739), ("29 min".into(), 60_000));
        assert_eq!(at(10), ("1 min".into(), 11_000));
        assert_eq!(sleeping(&SleepTimerInfo { active: false, ..info(5) }, false), None);
        assert_eq!(sleeping(&SleepTimerInfo { end_of_song: true, ..info(5) }, false).unwrap().short, "This song");
        assert_eq!(sleeping(&SleepTimerInfo { end_of_song: true, ..info(5) }, true).unwrap().short, "This chapter");
    }
}
