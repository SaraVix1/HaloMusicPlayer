//! What a book's page works out, on the desktop and on the phone: how far it
//! is, which chapters are done, what its buttons do, and its texts.

use std::collections::HashMap;

use super::audiobooks::{chapter_at, Book, Chapter, Progress, Question};
use crate::audio::stretch::{MAX_SPEED, MIN_SPEED};

/// `pos + delta` kept inside the file.
pub fn skip_target(pos_ms: i64, delta_ms: i64, duration_ms: i64) -> i64 {
    (pos_ms + delta_ms).clamp(0, duration_ms.max(0))
}

/// The speed in hundredths, inside the supported range.
pub fn round_speed(v: f32) -> f32 {
    ((v * 100.0).round() / 100.0).clamp(MIN_SPEED, MAX_SPEED)
}

/// The next speed on the 0.05 grid up (`forward`) or down, inside the range.
pub fn speed_step(v: f32, forward: bool) -> f32 {
    let h = (v * 100.0).round() as i32;
    let next = if forward { (h.div_euclid(5) + 1) * 5 } else { (h - 1).div_euclid(5) * 5 };
    round_speed(next as f32 / 100.0)
}

/// 3:07, 1:02:45
fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// "Chapter title · 12:30" — the default name of a new bookmark.
pub fn bookmark_label(chapters: &[Chapter], track_id: i64, pos_ms: i64) -> String {
    let title = chapter_at(chapters, track_id, pos_ms).map(|i| chapters[i].title.as_str());
    let at = clock(pos_ms);
    match title {
        Some(t) if !t.is_empty() => format!("{t} · {at}"),
        _ => at,
    }
}

/// Time listened in a book, with the playing file (`live`: track, position) at
/// its position right now: progress is only saved every few seconds.
pub fn listened_now(files: impl Iterator<Item = (i64, i64)>, progress: &HashMap<i64, Progress>, live: Option<(i64, i64)>) -> i64 {
    files
        .map(|(id, duration)| match (progress.get(&id), live) {
            (Some(p), _) if p.finished => duration,
            (_, Some((cur, pos))) if cur == id => pos.min(duration),
            (Some(p), _) => p.position_ms.min(duration),
            (None, _) => 0,
        })
        .sum()
}

/// 0–99 while something is left.
pub fn percent(listened_ms: i64, total_ms: i64) -> i64 {
    if listened_ms >= total_ms {
        return 100;
    }
    (listened_ms * 100 / total_ms.max(1)).clamp(0, 99)
}

/// Is chapter `i` one of several in its file? (Those follow each other.)
fn shares_file(chapters: &[Chapter], i: usize) -> bool {
    let same = |n: Option<usize>| n.and_then(|n| chapters.get(n)).is_some_and(|c| c.track_id == chapters[i].track_id);
    same(i.checked_sub(1)) || same(Some(i + 1))
}

/// Is chapter `i` done: its file is finished, or the position has passed its end?
pub fn chapter_done(chapters: &[Chapter], i: usize, progress: &HashMap<i64, Progress>, live: Option<(i64, i64)>) -> bool {
    let c = &chapters[i];
    let several = shares_file(chapters, i);
    progress.get(&c.track_id).is_some_and(|p| p.finished || (several && p.position_ms >= c.end_ms))
        || (several && live.is_some_and(|(id, pos)| id == c.track_id && pos >= c.end_ms))
}

/// Where a tap on chapter `i` plays from: a chapter inside a file starts at its
/// mark, a file that is one chapter where you were (`None`).
pub fn chapter_start(chapters: &[Chapter], i: usize) -> Option<i64> {
    shares_file(chapters, i).then_some(chapters[i].start_ms)
}

/// The book to offer under "Continue listening": the most recently listened
/// one that isn't finished (`get_books` sorts by last listened).
pub fn continue_candidate(books: &[Book]) -> Option<&Book> {
    books.iter().find(|b| b.last_listened_at.is_some() && b.listened_ms > 0 && b.listened_ms < b.duration_ms)
}

/// "Series, Book 2" / "Series" / "Book 2".
pub fn series(book: &Book) -> Option<String> {
    let part = book.series_part.as_deref().map(|p| format!("Book {p}"));
    match (book.series.as_deref(), part) {
        (Some(s), Some(p)) => Some(format!("{s}, {p}")),
        (Some(s), None) => Some(s.to_string()),
        (None, p) => p,
    }
}

/// The words of the question before a jump to another file.
pub struct JumpTexts {
    pub title: &'static str,
    pub text: String,
    pub temporary: &'static str,
    pub temporary_about: String,
    pub regular: &'static str,
    pub regular_about: String,
}

pub fn jump_texts(q: &Question) -> JumpTexts {
    JumpTexts {
        title: "Play another file?",
        text: format!("You are at file {}. Play file {}?", q.at, q.to),
        temporary: "Temporary listening",
        temporary_about: format!("Your progress stays at file {}.", q.at),
        regular: "Regular progress",
        regular_about: format!("Your progress moves to file {}.", q.to),
    }
}

/// The button that ends temporary listening. `at`: the file (from 0) the progress is at.
pub fn back_to_place(at: Option<usize>) -> String {
    at.map_or_else(|| "Back to my place".to_string(), |i| format!("Back to file {}", i + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(track: i64, start: i64, end: i64, title: &str) -> Chapter {
        Chapter { track_id: track, start_ms: start, end_ms: end, title: title.into() }
    }

    fn book(listened: i64, total: i64, last: Option<&str>) -> Book {
        Book {
            key: "B".into(),
            title: "B".into(),
            author: String::new(),
            album_art_path: None,
            tracks: 1,
            duration_ms: total,
            listened_ms: listened,
            finished_tracks: 0,
            last_listened_at: last.map(String::from),
            resume_track_id: None,
            narrator: None,
            series: None,
            series_part: None,
            description: None,
        }
    }

    #[test]
    fn skip_stays_inside_the_file() {
        assert_eq!(skip_target(100_000, 30_000, 600_000), 130_000);
        assert_eq!(skip_target(5_000, -15_000, 600_000), 0);
        assert_eq!(skip_target(595_000, 30_000, 600_000), 600_000);
    }

    #[test]
    fn bookmark_names() {
        let c = vec![ch(1, 0, 60_000, "Intro"), ch(1, 60_000, 120_000, "")];
        assert_eq!(bookmark_label(&c, 1, 75_000), "1:15");
        assert_eq!(bookmark_label(&c, 1, 5_000), "Intro · 0:05");
        assert_eq!(bookmark_label(&[], 1, 3_725_000), "1:02:05");
    }

    #[test]
    fn speed_moves_in_hundredths_inside_the_range() {
        assert_eq!(round_speed(1.0 + 0.01), 1.01);
        assert_eq!(round_speed(1.01 - 0.01), 1.0);
        assert_eq!(round_speed(1.234_567), 1.23);
        assert_eq!(round_speed(0.5 - 0.01), 0.5);
        assert_eq!(round_speed(3.0 + 0.01), 3.0);
    }

    #[test]
    fn speed_buttons_move_on_the_005_grid() {
        assert_eq!(speed_step(1.0, true), 1.05);
        assert_eq!(speed_step(1.0, false), 0.95);
        assert_eq!(speed_step(1.03, true), 1.05);
        assert_eq!(speed_step(1.03, false), 1.0);
        assert_eq!(speed_step(0.5, false), 0.5);
        assert_eq!(speed_step(3.0, true), 3.0);
    }

    #[test]
    fn continue_listening_picks_the_latest_unfinished_book() {
        let books = vec![
            book(1000, 1000, Some("2026-12-06 10:00")), // finished
            book(0, 1000, None),                         // never started
            book(500, 1000, Some("2026-12-05 10:00")),   // the one
            book(200, 1000, Some("2026-12-01 10:00")),
        ];
        assert_eq!(continue_candidate(&books).map(|b| b.listened_ms), Some(500));
        assert!(continue_candidate(&books[..2]).is_none());
    }

    #[test]
    fn the_playing_file_counts_at_its_live_position() {
        let files = [(1, 100), (2, 100), (3, 100)];
        let saved = |position_ms, finished| Progress { position_ms, finished };
        let progress = HashMap::from([(1, saved(0, true)), (2, saved(20, false))]);
        let sum = |live| listened_now(files.into_iter(), &progress, live);
        assert_eq!(sum(None), 120);
        assert_eq!(sum(Some((2, 50))), 150);
        assert_eq!(sum(Some((3, 5))), 125, "not saved yet");
        assert_eq!(sum(Some((1, 30))), 120, "a completed file stays completed");
    }

    #[test]
    fn done_chapters() {
        let c = vec![ch(1, 0, 60_000, "a"), ch(1, 60_000, 120_000, "b"), ch(2, 0, 50_000, "c")];
        let at = |position_ms, finished| HashMap::from([(1, Progress { position_ms, finished })]);
        assert!(!chapter_done(&c, 0, &HashMap::new(), None));
        assert!(chapter_done(&c, 0, &at(70_000, false), None) && !chapter_done(&c, 1, &at(70_000, false), None));
        assert!(chapter_done(&c, 0, &HashMap::new(), Some((1, 61_000))));
        assert!(chapter_done(&c, 1, &at(0, true), None) && !chapter_done(&c, 2, &at(0, true), None));
        assert_eq!([0, 1, 2].map(|i| chapter_start(&c, i)), [Some(0), Some(60_000), None]);
        assert_eq!([(0, 100), (1, 1000), (999, 1000), (1000, 1000)].map(|(l, t)| percent(l, t)), [0, 0, 99, 100]);
    }
}
