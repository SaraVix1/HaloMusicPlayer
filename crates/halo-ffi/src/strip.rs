//! The strip beside a long list: its places, by what the list is sorted by.

use halo_backend::library_sort::SortBy;

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// More places than this, and dates go by month or year instead.
const MOST_DATES: usize = 30;

/// Where the rows of one letter, year, day … begin.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Place {
    /// The first row.
    pub at: u32,
    /// "K", "2019", "March 2026": in the bubble.
    pub name: String,
    /// "K", "2019", "Mar": on the strip.
    pub short: String,
}

/// What a row is sorted by.
#[derive(Clone, Debug)]
pub enum Mark {
    Name(Option<String>),
    Year(Option<i64>),
    /// 'YYYY-MM-DD HH:MM:SS'
    Added(Option<String>),
    Decade(i64),
    /// How many songs it has.
    Songs(i64),
    Length(Option<i64>),
    Plays(i64),
    Stars(i64),
}

impl Mark {
    /// Of an artist, a genre …
    pub fn named(by: SortBy, name: &str, songs: i64) -> Self {
        if by == SortBy::Count { Mark::Songs(songs) } else { Mark::Name(Some(name.into())) }
    }
}

/// The places in a list whose rows, in order, have these marks.
pub fn places(rows: &[Mark]) -> Vec<Place> {
    [day, month, year].into_iter().map(|date| by(rows, date)).find(|p| p.len() <= MOST_DATES || !matches!(rows[0], Mark::Added(_))).unwrap_or_else(|| by(rows, year))
}

type Date = fn(i64, usize, i64) -> (String, String);

fn day(y: i64, m: usize, d: i64) -> (String, String) {
    (format!("{d} {} {y}", MONTHS[m]), format!("{d} {}", &MONTHS[m][..3]))
}

fn month(y: i64, m: usize, _: i64) -> (String, String) {
    (format!("{} {y}", MONTHS[m]), MONTHS[m][..3].into())
}

fn year(y: i64, _: usize, _: i64) -> (String, String) {
    same(y.to_string())
}

fn same(name: String) -> (String, String) {
    (name.clone(), name)
}

fn by(rows: &[Mark], date: Date) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    for (at, mark) in rows.iter().enumerate() {
        let (name, short) = said(mark, date);
        if places.last().is_none_or(|p| p.name != name) {
            places.push(Place { at: at as u32, name, short });
        }
    }
    places
}

fn said(mark: &Mark, date: Date) -> (String, String) {
    let counted = |n: i64, one: &str, many: &str| (crate::screens::plural(n, one, many), n.to_string());
    let none = |name: &str| (name.into(), "–".into());
    match mark {
        Mark::Name(name) => same(letter(name.as_deref().unwrap_or_default())),
        Mark::Year(y) => y.filter(|y| *y > 0).map_or(none("No year"), |y| same(y.to_string())),
        Mark::Decade(y) => same(format!("{}s", y.div_euclid(10) * 10)),
        Mark::Added(at) => at.as_deref().and_then(read).map_or(none("No date"), |(y, m, d)| date(y, m, d)),
        Mark::Songs(n) => counted(*n, "song", "songs"),
        Mark::Plays(n) => counted(*n, "play", "plays"),
        Mark::Stars(0) => none("No stars"),
        Mark::Stars(n) => counted(*n, "star", "stars"),
        Mark::Length(ms) => ms.filter(|ms| *ms > 0).map_or(none("No length"), |ms| {
            let min = ms / 60_000;
            (if min == 0 { "under 1 min".into() } else { format!("{min} min") }, min.to_string())
        }),
    }
}

/// "#": a number, a sign, or nothing.
fn letter(name: &str) -> String {
    name.chars().next().filter(|c| c.is_alphabetic()).map_or("#".into(), |c| c.to_uppercase().collect())
}

/// Year, month from 0, day.
fn read(at: &str) -> Option<(i64, usize, i64)> {
    let mut parts = at.get(..10)?.split('-');
    let (y, m, d) = (parts.next()?.parse().ok()?, parts.next()?.parse::<usize>().ok()?, parts.next()?.parse().ok()?);
    (1..=12).contains(&m).then(|| (y, m - 1, d))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(marks: &[Mark]) -> Vec<(u32, String, String)> {
        places(marks).into_iter().map(|p| (p.at, p.name, p.short)).collect()
    }

    fn place(at: u32, name: &str, short: &str) -> (u32, String, String) {
        (at, name.into(), short.into())
    }

    #[test]
    fn letters() {
        let names = [None, Some("7 Rings"), Some("amber"), Some("Anchor"), Some("élan"), Some("காற்று")];
        let marks: Vec<Mark> = names.map(|n| Mark::Name(n.map(Into::into))).into();
        assert_eq!(said(&marks), [place(0, "#", "#"), place(2, "A", "A"), place(4, "É", "É"), place(5, "க", "க")]);
        assert!(places(&[]).is_empty());
    }

    #[test]
    fn years_and_numbers() {
        assert_eq!(said(&[Mark::Year(Some(2019)), Mark::Year(Some(2019)), Mark::Year(None)]), [place(0, "2019", "2019"), place(2, "No year", "–")]);
        assert_eq!(said(&[Mark::Decade(2019), Mark::Decade(2010), Mark::Decade(2009)]), [place(0, "2010s", "2010s"), place(2, "2000s", "2000s")]);
        assert_eq!(said(&[Mark::Songs(12), Mark::Songs(1)]), [place(0, "12 songs", "12"), place(1, "1 song", "1")]);
        assert_eq!(said(&[Mark::Length(Some(185_000)), Mark::Length(Some(200_000)), Mark::Length(Some(9_000))]), [place(0, "3 min", "3"), place(2, "under 1 min", "0")]);
        assert_eq!(said(&[Mark::Stars(5), Mark::Stars(0)]), [place(0, "5 stars", "5"), place(1, "No stars", "–")]);
    }

    #[test]
    fn dates_get_coarser_with_their_number() {
        let added = |y: i64, m: i64, d: i64| Mark::Added(Some(format!("{y}-{m:02}-{d:02} 10:00:00")));
        assert_eq!(said(&[added(2027, 1, 2), added(2027, 1, 2), added(2026, 12, 31)]), [place(0, "2 January 2027", "2 Jan"), place(2, "31 December 2026", "31 Dec")]);
        let days: Vec<Mark> = (1..=2).flat_map(|m| (1..=28).map(move |d| added(2026, m, d))).collect();
        assert_eq!(said(&days), [place(0, "January 2026", "Jan"), place(28, "February 2026", "Feb")]);
        let months: Vec<Mark> = (2020..2024).flat_map(|y| (1..=12).map(move |m| added(y, m, 1))).collect();
        assert_eq!(said(&months)[1], place(12, "2021", "2021"));
        assert_eq!(said(&[Mark::Added(Some("soon".into())), Mark::Added(None)]), [place(0, "No date", "–")]);
    }
}
