//! The Library's tabs: which are shown, in what order, and the one that was open last.

use std::sync::Mutex;

use halo_backend::commands::ui;
use rusqlite::Connection;

use crate::screens::Tab;

type Db = Mutex<Connection>;

/// Comma-separated ids, in order; one that is hidden has a `-` before it.
const ORDER: &str = "library.phone_tabs";
const OPEN: &str = "library.phone_tab";

const TABS: [(Tab, &str, &str); 8] = [
    (Tab::Songs, "songs", "Songs"),
    (Tab::Albums, "albums", "Albums"),
    (Tab::Artists, "artists", "Artists"),
    (Tab::Genres, "genres", "Genres"),
    (Tab::Composers, "composers", "Composers"),
    (Tab::AlbumArtists, "album_artists", "Album artists"),
    (Tab::Years, "years", "Years"),
    (Tab::Folders, "folders", "Folders"),
];

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TabRow {
    pub tab: Tab,
    pub name: String,
    pub shown: bool,
    /// "Search albums"
    pub search: String,
    /// "Drag to move Albums"
    pub drag: String,
}

#[derive(Debug, uniffi::Record)]
pub struct LibraryTabs {
    /// Also the hidden ones.
    pub tabs: Vec<TabRow>,
    /// The one to start with: always one that is shown.
    pub open: Tab,
}

fn id(tab: Tab) -> &'static str {
    TABS.iter().find(|(t, ..)| *t == tab).map_or("", |(_, id, _)| id)
}

/// In order, and whether each is shown.
fn order(db: &Db) -> Result<Vec<(Tab, bool)>, String> {
    let saved = ui::get_pref(ORDER.into(), db)?.unwrap_or_default();
    let mut tabs: Vec<(Tab, bool)> = Vec::new();
    for word in saved.split(',') {
        let known = TABS.iter().find(|(_, id, _)| *id == word.trim_start_matches('-'));
        if let Some((tab, ..)) = known.filter(|(t, ..)| tabs.iter().all(|(have, _)| have != t)) {
            tabs.push((*tab, !word.starts_with('-')));
        }
    }
    // (New in this version.)
    for (tab, ..) in TABS {
        if tabs.iter().all(|(have, _)| *have != tab) {
            tabs.push((tab, true));
        }
    }
    if tabs.iter().all(|(_, shown)| !shown) {
        tabs[0].1 = true;
    }
    Ok(tabs)
}

fn save(tabs: &[(Tab, bool)], db: &Db) -> Result<(), String> {
    let words: Vec<String> = tabs.iter().map(|(t, shown)| format!("{}{}", if *shown { "" } else { "-" }, id(*t))).collect();
    ui::set_pref(ORDER.into(), words.join(","), db)
}

pub fn view(db: &Db) -> Result<LibraryTabs, String> {
    let tabs = order(db)?;
    let last = ui::get_pref(OPEN.into(), db)?.unwrap_or_default();
    let shown = || tabs.iter().filter(|(_, shown)| *shown).map(|(t, _)| *t);
    let open = shown().find(|t| id(*t) == last).or_else(|| shown().next()).unwrap_or(Tab::Songs);
    let row = |&(tab, shown): &(Tab, bool)| {
        let name = TABS.iter().find(|(t, ..)| *t == tab).map_or("", |(.., name)| name);
        TabRow { tab, name: name.into(), shown, search: format!("Search {}", name.to_lowercase()), drag: format!("Drag to move {name}") }
    };
    Ok(LibraryTabs { tabs: tabs.iter().map(row).collect(), open })
}

pub fn opened(tab: Tab, db: &Db) -> Result<(), String> {
    ui::set_pref(OPEN.into(), id(tab).into(), db)
}

pub fn show(tab: Tab, on: bool, db: &Db) -> Result<(), String> {
    let mut tabs = order(db)?;
    if !on && tabs.iter().all(|(t, shown)| *t == tab || !shown) {
        return Err("The Library needs at least one tab.".into());
    }
    if let Some(it) = tabs.iter_mut().find(|(t, _)| *t == tab) {
        it.1 = on;
    }
    save(&tabs, db)
}

/// `to`: its new place among all of them.
pub fn move_to(tab: Tab, to: u32, db: &Db) -> Result<(), String> {
    let mut tabs = order(db)?;
    let from = tabs.iter().position(|(t, _)| *t == tab).ok_or("No such tab")?;
    let it = tabs.remove(from);
    tabs.insert((to as usize).min(tabs.len()), it);
    save(&tabs, db)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        let conn = Connection::open_in_memory().unwrap();
        halo_backend::db::migrations::run(&conn).unwrap();
        Mutex::new(conn)
    }

    fn shown(db: &Db) -> Vec<Tab> {
        view(db).unwrap().tabs.into_iter().filter(|t| t.shown).map(|t| t.tab).collect()
    }

    #[test]
    fn all_at_first() {
        let db = db();
        assert_eq!(shown(&db), TABS.map(|(t, ..)| t));
        let v = view(&db).unwrap();
        assert_eq!((v.open, v.tabs[5].search.as_str()), (Tab::Songs, "Search album artists"));
    }

    #[test]
    fn hidden_moved_and_opened_ones_are_kept() {
        let db = db();
        opened(Tab::Years, &db).unwrap();
        assert_eq!(view(&db).unwrap().open, Tab::Years);
        move_to(Tab::Folders, 0, &db).unwrap();
        show(Tab::Years, false, &db).unwrap();
        assert_eq!(shown(&db)[..2], [Tab::Folders, Tab::Songs]);
        // (The open one is hidden now.)
        assert_eq!(view(&db).unwrap().open, Tab::Folders);
        show(Tab::Years, true, &db).unwrap();
        assert_eq!(*shown(&db).last().unwrap(), Tab::Years);
    }

    #[test]
    fn one_tab_always_stays() {
        let db = db();
        for (tab, ..) in &TABS[1..] {
            show(*tab, false, &db).unwrap();
        }
        assert!(show(Tab::Songs, false, &db).is_err());
        assert_eq!(shown(&db), [Tab::Songs]);
    }

    #[test]
    fn unknown_and_new_tabs() {
        let db = db();
        ui::set_pref(ORDER.into(), "albums,moods,-songs,albums".into(), &db).unwrap();
        let v = view(&db).unwrap();
        assert_eq!(v.tabs.len(), TABS.len());
        assert_eq!((v.tabs[0].tab, v.tabs[1].tab, v.tabs[1].shown, v.tabs[2].tab), (Tab::Albums, Tab::Songs, false, Tab::Artists));
    }
}
