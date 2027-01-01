//! What a smart playlist's rules can say, for the desktop's and the phone's
//! rule editor: fields, comparisons, orders, and saving what was put together.

use std::sync::Mutex;

use rusqlite::Connection;

use crate::commands::smart_playlists::{self as smart, SmartPlaylist, SmartPlaylistRule};

/// The playlists Halo brings along: they can't be changed or deleted.
pub const BUILTIN_IDS: [i64; 5] = [1, 2, 3, 4, 5];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    Text,
    Number,
    Date,
}

/// A choice: as the database knows it, and as people read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opt {
    pub value: &'static str,
    pub label: &'static str,
}

impl std::fmt::Display for Opt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

const fn o(value: &'static str, label: &'static str) -> Opt {
    Opt { value, label }
}

pub const FIELDS: [(Opt, FieldType); 13] = [
    (o("title", "Title"), FieldType::Text),
    (o("artist", "Artist"), FieldType::Text),
    (o("album", "Album"), FieldType::Text),
    (o("album_artist", "Album artist"), FieldType::Text),
    (o("genre", "Genre"), FieldType::Text),
    (o("composer", "Composer"), FieldType::Text),
    (o("year", "Year"), FieldType::Number),
    (o("rating", "Rating (0–5)"), FieldType::Number),
    (o("play_count", "Play count"), FieldType::Number),
    (o("skip_count", "Skip count"), FieldType::Number),
    (o("duration_ms", "Duration (ms)"), FieldType::Number),
    (o("date_added", "Date added"), FieldType::Date),
    (o("last_played_at", "Last played"), FieldType::Date),
];

const OPS_TEXT: [Opt; 4] = [
    o("contains", "contains"),
    o("not_contains", "doesn't contain"),
    o("is", "is"),
    o("is_not", "is not"),
];
const OPS_NUMBER: [Opt; 6] =
    [o("eq", "="), o("not_eq", "≠"), o("gt", ">"), o("gte", ">="), o("lt", "<"), o("lte", "<=")];
const OPS_DATE: [Opt; 3] = [o("in_last_days", "in the last (days)"), o("gt", "after"), o("lt", "before")];

pub const SORT_FIELDS: [Opt; 9] = [
    o("title", "Title"),
    o("artist", "Artist"),
    o("album", "Album"),
    o("year", "Year"),
    o("rating", "Rating"),
    o("play_count", "Play count"),
    o("duration_ms", "Duration"),
    o("date_added", "Date added"),
    o("last_played_at", "Last played"),
];
pub const SORT_DIRS: [Opt; 2] = [o("asc", "Ascending"), o("desc", "Descending")];
pub const MATCHES: [Opt; 2] = [o("all", "All rules"), o("any", "Any rule")];

pub fn type_of(field: &str) -> FieldType {
    FIELDS.iter().find(|(o, _)| o.value == field).map_or(FieldType::Text, |(_, t)| *t)
}

pub fn ops_for(field: &str) -> &'static [Opt] {
    match type_of(field) {
        FieldType::Text => &OPS_TEXT,
        FieldType::Number => &OPS_NUMBER,
        FieldType::Date => &OPS_DATE,
    }
}

pub fn find(opts: &[Opt], v: &str) -> Option<Opt> {
    opts.iter().find(|o| o.value == v).copied()
}

/// A rule while it is being put together.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftRule {
    pub field: String,
    pub operator: String,
    pub value: String,
}

impl Default for DraftRule {
    fn default() -> Self {
        Self { field: "title".into(), operator: "contains".into(), value: String::new() }
    }
}

impl DraftRule {
    /// Another field has other comparisons, and the old value means nothing to it.
    pub fn set_field(&mut self, field: &str) {
        self.field = field.into();
        self.operator = ops_for(field)[0].value.into();
        self.value.clear();
    }
}

/// A smart playlist while it is being changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub name: String,
    pub match_mode: String,
    pub rules: Vec<DraftRule>,
    pub sort_field: String,
    pub sort_direction: String,
    /// As typed; empty = no limit.
    pub limit: String,
}

impl Draft {
    pub fn load(id: i64, db: &Mutex<Connection>) -> Result<Self, String> {
        let (p, rules) = smart::get_smart_playlist(db, id)?;
        Ok(Self {
            name: p.name,
            match_mode: p.match_mode,
            rules: rules.into_iter().map(|r| DraftRule { field: r.field, operator: r.operator, value: r.value }).collect(),
            sort_field: p.sort_field,
            sort_direction: p.sort_direction,
            limit: p.limit_count.map(|l| l.to_string()).unwrap_or_default(),
        })
    }

    fn limit(&self) -> Option<i64> {
        self.limit.trim().parse().ok().filter(|l| *l > 0)
    }

    fn rules(&self, id: i64) -> Vec<SmartPlaylistRule> {
        let rule = |(i, r): (usize, &DraftRule)| SmartPlaylistRule {
            id: 0,
            playlist_id: id,
            field: r.field.clone(),
            operator: r.operator.clone(),
            value: r.value.trim().to_string(),
            position: i as i64,
        };
        self.rules.iter().enumerate().map(rule).collect()
    }

    pub fn save(&self, id: i64, db: &Mutex<Connection>) -> Result<SmartPlaylist, String> {
        let (mode, field, dir) = (self.match_mode.clone(), self.sort_field.clone(), self.sort_direction.clone());
        let p = smart::update_smart_playlist(db, id, self.name.clone(), mode, field, dir, self.limit())?;
        smart::set_smart_playlist_rules(db, id, self.rules(id))?;
        Ok(p)
    }

    /// How many songs it would hold, unsaved as it is.
    pub fn count(&self, db: &Mutex<Connection>) -> Result<usize, String> {
        let p = SmartPlaylist {
            id: 0,
            name: self.name.clone(),
            match_mode: self.match_mode.clone(),
            sort_field: self.sort_field.clone(),
            sort_direction: self.sort_direction.clone(),
            limit_count: self.limit(),
            created_at: 0,
            updated_at: 0,
        };
        Ok(smart::matching(db, &p, &self.rules(0))?.len())
    }
}

/// What a smart playlist holds, in a few words.
pub fn subtitle(name: &str, match_mode: &str) -> String {
    match name {
        "Recently Added" => "Added in the last 30 days",
        "Most Played" => "Top 50 by play count",
        "Top Rated" => "Rated 4 stars or above",
        "Never Played" => "Never been played",
        "Recently Played" => "Played in the last 7 days",
        _ if match_mode == "all" => "Matches all rules",
        _ => "Matches any rule",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Mutex<Connection> {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        for (id, title, rating, played) in [(1, "Rain", 5, "2026-01-10"), (2, "Rainbow", 3, "2026-06-10"), (3, "Sun", 4, "")] {
            conn.execute(
                "INSERT INTO tracks (id, file_path, title, rating, last_played_at)
                 VALUES (?1, ?2, ?3, ?4, CAST(strftime('%s', NULLIF(?5, '')) AS INTEGER))",
                rusqlite::params![id, format!("/{id}.mp3"), title, rating, played],
            )
            .unwrap();
        }
        Mutex::new(conn)
    }

    fn rule(field: &str, operator: &str, value: &str) -> DraftRule {
        DraftRule { field: field.into(), operator: operator.into(), value: value.into() }
    }

    fn draft(rules: Vec<DraftRule>) -> Draft {
        Draft { name: "Mine".into(), match_mode: "all".into(), rules, sort_field: "title".into(), sort_direction: "asc".into(), limit: String::new() }
    }

    #[test]
    fn counts_what_would_match() {
        let db = db();
        let mut d = draft(vec![rule("title", "contains", "rain")]);
        assert_eq!(d.count(&db), Ok(2));
        d.rules.push(rule("rating", "gte", "4"));
        assert_eq!(d.count(&db), Ok(1));
        d.match_mode = "any".into();
        assert_eq!(d.count(&db), Ok(3));
        d.limit = "2".into();
        assert_eq!(d.count(&db), Ok(2));
    }

    #[test]
    fn last_played_understands_a_date() {
        let db = db();
        assert_eq!(draft(vec![rule("last_played_at", "lt", "2026-03-01")]).count(&db), Ok(1));
        assert_eq!(draft(vec![rule("last_played_at", "gt", "2026-03-01")]).count(&db), Ok(1));
    }

    #[test]
    fn saved_and_read_back() {
        let db = db();
        let id = smart::create_smart_playlist(&db, "New".into()).unwrap().id;
        let d = Draft { limit: "50".into(), ..draft(vec![rule("genre", "is", "Folk")]) };
        d.save(id, &db).unwrap();
        assert_eq!(Draft::load(id, &db), Ok(d.clone()));
        assert!(Draft { name: " ".into(), ..d }.save(id, &db).is_err());
    }

    #[test]
    fn another_field_starts_afresh() {
        let mut r = rule("title", "is_not", "x");
        r.set_field("year");
        assert_eq!(r, rule("year", "eq", ""));
    }
}
