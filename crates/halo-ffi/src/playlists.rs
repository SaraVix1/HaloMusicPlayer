//! Playlists on the phone: the list of them, making and changing them, and the
//! smart playlists' rule editor.

use std::sync::Mutex;

use halo_backend::commands::playlists::{self as lists, PlaylistTrack};
use halo_backend::commands::smart_playlists as smart;
use halo_backend::smart_rules::{self as rules, FieldType, Opt};
use rusqlite::Connection;

use crate::screens::{plural, span, Group};
use crate::several;

type Db = Mutex<Connection>;

/// Pictures of a playlist's cover.
const MOSAIC: usize = 4;
/// As many as a smart playlist may hold.
const MOST: i64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Shown {
    All,
    Manual,
    Smart,
}

/// The sign of a smart playlist.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Mark {
    Added,
    MostPlayed,
    Rated,
    NeverPlayed,
    Recent,
    Own,
}

#[derive(Debug, uniffi::Record)]
pub struct PlaylistRow {
    pub list: Group,
    pub id: i64,
    pub title: String,
    pub about: String,
    /// Up to four, for the cover.
    pub covers: Vec<String>,
    pub mark: Option<Mark>,
    /// "Play Long drive"; `None`: nothing in it to play.
    pub play: Option<String>,
}

#[derive(Debug, uniffi::Record)]
pub struct Empty {
    pub title: String,
    pub about: String,
}

#[derive(Debug, uniffi::Record)]
pub struct PlaylistsView {
    pub manual: Vec<PlaylistRow>,
    pub smart: Vec<PlaylistRow>,
    /// Shown instead of the user's own playlists.
    pub empty: Option<Empty>,
}

/// What can be done with a playlist.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Task {
    Rename,
    Rules,
    Delete,
}

#[derive(Debug, uniffi::Record)]
pub struct TaskView {
    pub task: Task,
    pub name: String,
}

/// What a playlist's page has more than other lists.
#[derive(Debug, uniffi::Record)]
pub struct PlaylistView {
    pub id: i64,
    pub covers: Vec<String>,
    pub mark: Option<Mark>,
    pub tasks: Vec<TaskView>,
    /// Its songs can be dragged and removed.
    pub sortable: bool,
    /// Asked before deleting it.
    pub question: String,
    pub question_about: String,
}

pub fn covers<'a>(all: impl Iterator<Item = &'a Option<String>>) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for c in all.flatten() {
        if !found.contains(c) {
            found.push(c.clone());
            if found.len() == MOSAIC {
                break;
            }
        }
    }
    found
}

fn mark(id: i64) -> Mark {
    match id {
        1 => Mark::Added,
        2 => Mark::MostPlayed,
        3 => Mark::Rated,
        4 => Mark::NeverPlayed,
        5 => Mark::Recent,
        _ => Mark::Own,
    }
}

fn manual(id: i64, title: String, tracks: &[PlaylistTrack]) -> PlaylistRow {
    PlaylistRow {
        list: Group::Playlist { id },
        id,
        about: size(tracks.len(), tracks.iter().filter_map(|t| t.duration_ms).sum()),
        covers: covers(tracks.iter().map(|t| &t.album_art_path)),
        mark: None,
        play: tracks.iter().any(|t| !t.missing).then(|| format!("Play {title}")),
        title,
    }
}

/// "32 songs, 2 h 4 min"
pub fn size(songs: usize, ms: i64) -> String {
    match songs {
        0 => "No songs yet".into(),
        n => format!("{}, {}", plural(n as i64, "song", "songs"), span(ms)),
    }
}

pub fn all(shown: Shown, db: &Db) -> Result<PlaylistsView, String> {
    let mut view = PlaylistsView { manual: vec![], smart: vec![], empty: None };
    if shown != Shown::Smart {
        for p in lists::get_playlists(db)? {
            let (p, tracks) = lists::get_playlist(p.id, db)?;
            view.manual.push(manual(p.id, p.name, &tracks));
        }
        view.empty = view.manual.is_empty().then(|| Empty {
            title: "No playlists yet".into(),
            about: "Collect songs you like in a playlist.".into(),
        });
    }
    if shown != Shown::Manual {
        for p in smart::get_smart_playlists(db)? {
            let any = !smart::get_smart_playlist_tracks(db, p.id)?.is_empty();
            view.smart.push(PlaylistRow {
                list: Group::Smart { id: p.id },
                id: p.id,
                about: rules::subtitle(&p.name, &p.match_mode),
                covers: vec![],
                mark: Some(mark(p.id)),
                play: any.then(|| format!("Play {}", p.name)),
                title: p.name,
            });
        }
    }
    Ok(view)
}

fn question(name: &str) -> (String, String) {
    (format!("Delete “{name}”?"), "The songs themselves stay in your library.".into())
}

pub fn manual_page(id: i64, name: &str, tracks: &[PlaylistTrack]) -> PlaylistView {
    let (question, question_about) = question(name);
    PlaylistView {
        id,
        covers: covers(tracks.iter().map(|t| &t.album_art_path)),
        mark: None,
        tasks: vec![
            TaskView { task: Task::Rename, name: "Rename".into() },
            TaskView { task: Task::Delete, name: "Delete".into() },
        ],
        sortable: true,
        question,
        question_about,
    }
}

pub fn smart_page(id: i64, name: &str) -> PlaylistView {
    let (question, question_about) = question(name);
    let tasks = if rules::BUILTIN_IDS.contains(&id) {
        vec![TaskView { task: Task::Rules, name: "View rules".into() }]
    } else {
        vec![TaskView { task: Task::Rules, name: "Edit rules".into() }, TaskView { task: Task::Delete, name: "Delete".into() }]
    };
    PlaylistView { id, covers: vec![], mark: Some(mark(id)), tasks, sortable: false, question, question_about }
}

/// For a list without songs in it.
pub fn empty(list: &Group) -> Empty {
    let (title, about) = match list {
        Group::Playlist { .. } => ("No songs in here yet", "Add songs from their menu, with Playlist."),
        Group::Smart { .. } => ("No song matches right now", "Songs show up here by themselves once they match the rules."),
        Group::All => ("No songs yet", "Choose the folders your music is in with Settings, Library."),
        Group::RecentlyPlayed | Group::MostPlayed => ("Nothing here yet", "Songs show up here once you play them."),
        Group::Folder { .. } => ("No songs in here", "This folder isn’t in your library any more."),
        _ => ("No songs in here", "None has this in its tags any more."),
    };
    Empty { title: title.into(), about: about.into() }
}

fn named(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the playlist a name.".into());
    }
    Ok(name.into())
}

/// Makes a playlist, with `songs` in it.
pub fn create(name: &str, smart: bool, songs: Vec<i64>, db: &Db) -> Result<Group, String> {
    let name = named(name)?;
    if smart {
        return Ok(Group::Smart { id: smart::create_smart_playlist(db, name)?.id });
    }
    let id = lists::create_playlist(name, db)?.id;
    lists::add_to_playlist(id, songs, db)?;
    Ok(Group::Playlist { id })
}

/// "Added to Long drive", "3 songs added to Long drive"
pub fn add(playlist: i64, songs: Vec<i64>, db: &Db) -> Result<String, String> {
    let added = several::added(songs.len());
    lists::add_to_playlist(playlist, songs, db)?;
    Ok(format!("{added} to {}", lists::get_playlist(playlist, db)?.0.name))
}

pub fn rename(id: i64, name: &str, db: &Db) -> Result<(), String> {
    lists::rename_playlist(id, named(name)?, db)
}

pub fn delete(list: &Group, db: &Db) -> Result<(), String> {
    match list {
        Group::Playlist { id } => lists::delete_playlist(*id, db),
        Group::Smart { id } if rules::BUILTIN_IDS.contains(id) => Err("Halo’s own playlists can’t be deleted.".into()),
        Group::Smart { id } => smart::delete_smart_playlist(db, *id),
        _ => Err("Only playlists can be deleted.".into()),
    }
}

// ── The rule editor ──────────────────────────────────────────────────────────

/// A rule being edited: the values as typed (a length as 3:30).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Rule {
    pub field: String,
    pub compare: String,
    pub value: String,
}

/// A smart playlist being edited. Kotlin keeps it and changes it with
/// [`change_rules`] only.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RuleDraft {
    pub name: String,
    pub matching: String,
    pub rules: Vec<Rule>,
    pub sort: String,
    pub direction: String,
    pub limit: String,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum RuleChange {
    Name { text: String },
    Matching { option: u32 },
    Add,
    Remove { at: u32 },
    Field { at: u32, option: u32 },
    Compare { at: u32, option: u32 },
    Value { at: u32, text: String },
    /// A day from Android's calendar, in ms since 1970.
    Day { at: u32, ms: i64 },
    Sort { option: u32 },
    Direction { option: u32 },
    Limit { text: String },
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Choice {
    pub options: Vec<String>,
    pub chosen: u32,
}

/// How a value is put in.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Entry {
    Text,
    Digits,
    /// With a colon: 3:30.
    Length,
    Day,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct RuleView {
    pub field: Choice,
    pub compare: Choice,
    pub value: String,
    pub entry: Entry,
    pub hint: String,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct RulesView {
    pub matching: Choice,
    pub rules: Vec<RuleView>,
    pub sort: Choice,
    pub direction: Choice,
    pub can_save: bool,
}

/// What the editor opens with.
#[derive(Debug, uniffi::Record)]
pub struct RulesStart {
    pub title: String,
    /// Halo's own: to look at only.
    pub locked: bool,
    pub draft: RuleDraft,
}

const LENGTH: &str = "duration_ms";

fn fields() -> Vec<Opt> {
    rules::FIELDS.iter().map(|(o, _)| *o).collect()
}

/// The phone has room for words where the desktop has signs.
fn label(field: &str, o: &Opt) -> String {
    let words = match (rules::type_of(field), o.value) {
        (FieldType::Number, "eq") => "is",
        (FieldType::Number, "not_eq") => "is not",
        (FieldType::Number, "gt") => "is more than",
        (FieldType::Number, "gte") => "is at least",
        (FieldType::Number, "lt") => "is less than",
        (FieldType::Number, "lte") => "is at most",
        (FieldType::Date, "in_last_days") => "in the last days",
        (FieldType::Date, "gt") => "is after",
        (FieldType::Date, "lt") => "is before",
        _ => o.label,
    };
    words.into()
}

fn choice(options: &[Opt], value: &str, name: impl Fn(&Opt) -> String) -> Choice {
    Choice {
        chosen: options.iter().position(|o| o.value == value).unwrap_or(0) as u32,
        options: options.iter().map(name).collect(),
    }
}

fn field_name(o: &Opt) -> String {
    match o.value {
        LENGTH => "Length".into(),
        "rating" => "Rating".into(),
        _ => o.label.into(),
    }
}

fn entry(r: &Rule) -> Entry {
    match rules::type_of(&r.field) {
        FieldType::Text => Entry::Text,
        _ if r.field == LENGTH => Entry::Length,
        FieldType::Date if r.compare != "in_last_days" => Entry::Day,
        _ => Entry::Digits,
    }
}

fn hint(r: &Rule) -> &'static str {
    match entry(r) {
        Entry::Length => "Minutes, like 3:30",
        Entry::Day => "Pick a day",
        Entry::Text => "Text",
        Entry::Digits => match r.field.as_str() {
            "rating" => "0 to 5 stars",
            "year" => "Year",
            "date_added" | "last_played_at" => "Number of days",
            _ => "Number",
        },
    }
}

#[uniffi::export]
pub fn show_rules(draft: &RuleDraft) -> RulesView {
    let rule = |r: &Rule| RuleView {
        field: choice(&fields(), &r.field, field_name),
        compare: choice(rules::ops_for(&r.field), &r.compare, |o| label(&r.field, o)),
        value: r.value.clone(),
        entry: entry(r),
        hint: hint(r).into(),
    };
    RulesView {
        matching: choice(&rules::MATCHES, &draft.matching, |o| o.label.into()),
        rules: draft.rules.iter().map(rule).collect(),
        sort: choice(&rules::SORT_FIELDS, &draft.sort, field_name),
        direction: choice(&rules::SORT_DIRS, &draft.direction, |o| o.label.into()),
        can_save: !draft.name.trim().is_empty(),
    }
}

#[uniffi::export]
pub fn change_rules(draft: RuleDraft, change: RuleChange) -> RuleDraft {
    let mut d = draft;
    let pick = |options: &[Opt], i: u32| options.get(i as usize).map(|o| o.value.to_string());
    match change {
        RuleChange::Name { text } => d.name = text,
        RuleChange::Matching { option } => d.matching = pick(&rules::MATCHES, option).unwrap_or(d.matching),
        RuleChange::Add => d.rules.push(typed(&rules::DraftRule::default())),
        RuleChange::Remove { at } => {
            if (at as usize) < d.rules.len() {
                d.rules.remove(at as usize);
            }
        }
        RuleChange::Field { at, option } => {
            if let (Some(r), Some(field)) = (d.rules.get_mut(at as usize), pick(&fields(), option)) {
                if r.field != field {
                    let mut new = rules::DraftRule::default();
                    new.set_field(&field);
                    *r = typed(&new);
                }
            }
        }
        RuleChange::Compare { at, option } => {
            if let Some(r) = d.rules.get_mut(at as usize) {
                if let Some(op) = pick(rules::ops_for(&r.field), option) {
                    let before = entry(r);
                    r.compare = op;
                    // A number of days is no date.
                    if entry(r) != before {
                        r.value.clear();
                    }
                }
            }
        }
        RuleChange::Value { at, text } => {
            if let Some(r) = d.rules.get_mut(at as usize) {
                r.value = match entry(r) {
                    Entry::Text | Entry::Day => text,
                    Entry::Digits => digits(&text, 9),
                    Entry::Length => text.chars().filter(|c| c.is_ascii_digit() || *c == ':').take(8).collect(),
                };
            }
        }
        RuleChange::Day { at, ms } => {
            if let Some(r) = d.rules.get_mut(at as usize) {
                r.value = day(ms);
            }
        }
        RuleChange::Sort { option } => d.sort = pick(&rules::SORT_FIELDS, option).unwrap_or(d.sort),
        RuleChange::Direction { option } => d.direction = pick(&rules::SORT_DIRS, option).unwrap_or(d.direction),
        RuleChange::Limit { text } => {
            let n = digits(&text, 6);
            d.limit = if n.parse::<i64>().is_ok_and(|n| n > MOST) { MOST.to_string() } else { n };
        }
    }
    d
}

fn digits(text: &str, most: usize) -> String {
    text.chars().filter(char::is_ascii_digit).take(most).collect()
}

/// The day `ms` after 1970, as the library writes it: 2026-01-31.
fn day(ms: i64) -> String {
    // (Howard Hinnant's civil_from_days.)
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

/// "3:30", "1:02:45" or whole minutes, in ms.
fn length_ms(text: &str) -> Option<u64> {
    let parts: Vec<u64> = text.trim().split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let secs = match parts[..] {
        [m] => m * 60,
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    Some(secs * 1000)
}

fn typed(r: &rules::DraftRule) -> Rule {
    let value = match r.value.parse::<f64>() {
        Ok(ms) if r.field == LENGTH => crate::clock(ms.max(0.0) as u64),
        _ => r.value.clone(),
    };
    Rule { field: r.field.clone(), compare: r.operator.clone(), value }
}

fn stored(r: &Rule) -> rules::DraftRule {
    let value = match length_ms(&r.value) {
        Some(ms) if r.field == LENGTH => ms.to_string(),
        _ => r.value.clone(),
    };
    rules::DraftRule { field: r.field.clone(), operator: r.compare.clone(), value }
}

impl From<&RuleDraft> for rules::Draft {
    fn from(d: &RuleDraft) -> Self {
        Self {
            name: d.name.clone(),
            match_mode: d.matching.clone(),
            rules: d.rules.iter().map(stored).collect(),
            sort_field: d.sort.clone(),
            sort_direction: d.direction.clone(),
            limit: d.limit.clone(),
        }
    }
}

pub fn start_rules(id: i64, db: &Db) -> Result<RulesStart, String> {
    let d = rules::Draft::load(id, db)?;
    let locked = rules::BUILTIN_IDS.contains(&id);
    Ok(RulesStart {
        title: if locked { "Rules" } else { "Edit rules" }.into(),
        locked,
        draft: RuleDraft {
            name: d.name,
            matching: d.match_mode,
            rules: d.rules.iter().map(typed).collect(),
            sort: d.sort_field,
            direction: d.sort_direction,
            limit: d.limit,
        },
    })
}

/// "37 songs match right now"
pub fn count_rules(draft: &RuleDraft, db: &Db) -> Result<String, String> {
    Ok(match rules::Draft::from(draft).count(db)? {
        0 => "No song matches right now".into(),
        1 => "1 song matches right now".into(),
        n => format!("{n} songs match right now"),
    })
}

pub fn save_rules(id: i64, draft: &RuleDraft, db: &Db) -> Result<(), String> {
    if rules::BUILTIN_IDS.contains(&id) {
        return Err("Halo’s own playlists can’t be changed.".into());
    }
    named(&draft.name)?;
    rules::Draft::from(draft).save(id, db).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        let conn = Connection::open_in_memory().unwrap();
        halo_backend::db::migrations::run(&conn).unwrap();
        for (id, title, ms, cover) in [(1, "Rain", 200_000, "/a"), (2, "Sun", 400_000, "/b"), (3, "Fog", 100_000, "/a")] {
            conn.execute("INSERT INTO tracks (id, file_path, title, duration_ms, album_art_path) VALUES (?1, ?2, ?3, ?4, ?5)", rusqlite::params![id, format!("/m/{id}.mp3"), title, ms, cover]).unwrap();
        }
        Mutex::new(conn)
    }

    fn songs(id: i64, db: &Db) -> Vec<(i64, i64)> {
        lists::get_playlist(id, db).unwrap().1.iter().map(|t| (t.playlist_track_id, t.track_id)).collect()
    }

    #[test]
    fn a_playlist_from_making_to_deleting() {
        let db = db();
        assert!(all(Shown::Manual, &db).unwrap().empty.is_some());
        assert_eq!(create("  ", false, Vec::new(), &db), Err("Give the playlist a name.".into()));
        let list = create(" Long drive ", false, vec![1], &db).unwrap();
        let Group::Playlist { id } = list else { panic!() };
        assert_eq!(add(id, vec![2], &db).unwrap(), "Added to Long drive");
        add(id, vec![3], &db).unwrap();
        let view = all(Shown::All, &db).unwrap();
        let row = &view.manual[0];
        assert_eq!((row.title.as_str(), row.about.as_str()), ("Long drive", "3 songs, 12 min"));
        assert_eq!(row.covers, ["/a", "/b"], "each cover once");
        assert_eq!(row.play.as_deref(), Some("Play Long drive"));
        assert_eq!(view.smart.len(), rules::BUILTIN_IDS.len());

        lists::reorder_playlist_track(songs(id, &db)[2].0, 0, &db).unwrap();
        assert_eq!(songs(id, &db).iter().map(|s| s.1).collect::<Vec<_>>(), [3, 1, 2]);
        lists::remove_from_playlist(songs(id, &db)[1].0, &db).unwrap();
        assert_eq!(songs(id, &db).iter().map(|s| s.1).collect::<Vec<_>>(), [3, 2]);

        rename(id, "Night", &db).unwrap();
        delete(&Group::Playlist { id }, &db).unwrap();
        assert!(all(Shown::Manual, &db).unwrap().manual.is_empty());
    }

    #[test]
    fn halos_own_playlists_stay() {
        let db = db();
        assert!(delete(&Group::Smart { id: 3 }, &db).is_err());
        let start = start_rules(3, &db).unwrap();
        assert!(start.locked && save_rules(3, &start.draft, &db).is_err());
        assert_eq!(smart_page(3, "Top Rated").tasks.len(), 1);
        assert_eq!(all(Shown::Smart, &db).unwrap().smart[2].mark, Some(Mark::Rated));
    }

    #[test]
    fn editing_rules() {
        let db = db();
        let Group::Smart { id } = create("Mine", true, Vec::new(), &db).unwrap() else { panic!() };
        let mut d = start_rules(id, &db).unwrap().draft;
        assert_eq!(count_rules(&d, &db).unwrap(), "3 songs match right now");
        let field = |name: &str| fields().iter().position(|f| f.value == name).unwrap() as u32;
        for change in [
            RuleChange::Add,
            RuleChange::Field { at: 0, option: field(LENGTH) },
            RuleChange::Compare { at: 0, option: 3 },
            RuleChange::Value { at: 0, text: "x3:20".into() },
            RuleChange::Limit { text: "99 999".into() },
        ] {
            d = change_rules(d, change);
        }
        let view = show_rules(&d);
        assert_eq!(view.rules[0].compare.options[view.rules[0].compare.chosen as usize], "is at least");
        assert_eq!((view.rules[0].value.as_str(), view.rules[0].entry), ("3:20", Entry::Length));
        assert_eq!(d.limit, "10000");
        assert_eq!(count_rules(&d, &db).unwrap(), "2 songs match right now");
        save_rules(id, &d, &db).unwrap();
        assert_eq!(rules::Draft::load(id, &db).unwrap().rules[0].value, "200000", "the desktop reads ms");
        assert_eq!(start_rules(id, &db).unwrap().draft, d);

        let d = change_rules(d, RuleChange::Name { text: " ".into() });
        assert!(!show_rules(&d).can_save && save_rules(id, &d, &db).is_err());
        assert!(change_rules(d, RuleChange::Remove { at: 0 }).rules.is_empty());
    }

    #[test]
    fn days_and_dates_dont_mix() {
        let mut d = RuleDraft { name: "A".into(), matching: "all".into(), rules: vec![], sort: "title".into(), direction: "asc".into(), limit: String::new() };
        d.rules.push(Rule { field: "date_added".into(), compare: "in_last_days".into(), value: "30".into() });
        let d = change_rules(d, RuleChange::Compare { at: 0, option: 2 });
        assert_eq!((entry(&d.rules[0]), d.rules[0].value.as_str()), (Entry::Day, ""));
        let d = change_rules(d, RuleChange::Day { at: 0, ms: 1_769_817_600_000 });
        assert_eq!(d.rules[0].value, "2026-01-31");
        assert_eq!((day(0), day(951_782_400_000)), ("1970-01-01".into(), "2000-02-29".into()));
    }

    #[test]
    fn lengths() {
        assert_eq!((length_ms("3:30"), length_ms("4"), length_ms("1:02:45")), (Some(210_000), Some(240_000), Some(3_765_000)));
        assert_eq!((length_ms(""), length_ms("3:")), (None, None));
    }
}
