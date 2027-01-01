//! Composer photos: looked up only for a composer on the screen, and the
//! page to choose another one.

use halo_backend::commands::composer_images::{self as photos, Suggestion};
use halo_backend::commands::metadata_editor as art;
use halo_backend::commands::musicbrainz::name_key;
use halo_backend::Backend;
use rusqlite::OptionalExtension;

use crate::playlists::Empty;
use crate::tags::{CoverHit, CoverHits};

/// The photo Halo has of `name`; empty: none (yet: it is asked for, unless the
/// user turned that off).
pub fn photo(name: &str, app: &Backend) -> Result<String, String> {
    photos::request(app, vec![name.into()]);
    known(name, app)
}

pub fn known(name: &str, app: &Backend) -> Result<String, String> {
    let conn = app.db().lock().map_err(|e| e.to_string())?;
    let path = conn
        .query_row("SELECT path FROM composer_images WHERE name_key = ?1", [name_key(name)], |r| r.get::<_, Option<String>>(0))
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(path.flatten().unwrap_or_default())
}

/// Photos to choose from, with their small pictures.
pub fn search(name: &str, app: &Backend) -> CoverHits {
    let empty = |title: &str, about: &str| Empty { title: title.into(), about: about.into() };
    let Ok(found) = photos::suggestions(name) else {
        return CoverHits { hits: Vec::new(), empty: empty("No answer", "Check your connection, or choose a picture from this phone.") };
    };
    let small: Vec<_> = found
        .iter()
        .map(|s| {
            let (url, app) = (s.thumb_url.clone(), app.clone());
            std::thread::spawn(move || art::fetch_art_from_url(url, app).ok())
        })
        .collect();
    let hits = found.into_iter().zip(small).filter_map(|(s, small)| Some(hit(s, small.join().ok()??))).collect();
    CoverHits { hits, empty: empty("No photos found", "You can choose a picture from this phone.") }
}

/// "Deezer · A. R. Rahman": the name first.
fn hit(s: Suggestion, small: String) -> CoverHit {
    let (about, title) = s.label.split_once(" · ").unwrap_or(("", &s.label));
    CoverHit { title: title.into(), about: about.into(), small, link: s.full_url }
}

pub fn pick(name: &str, link: &str, app: &Backend) -> Result<(), String> {
    photos::set_from_url(app, name, link).map(|_| ()).map_err(|_| "This photo didn’t come. Try another one.".into())
}

pub fn use_picture(name: &str, file: &str, app: &Backend) -> Result<(), String> {
    photos::set_from_file(app, name, file).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_shows_the_name_first() {
        let s = |label: &str| Suggestion { label: label.into(), thumb_url: String::new(), full_url: "l".into() };
        let h = hit(s("MusicBrainz · A. R. Rahman (Indian composer)"), "p".into());
        assert_eq!((h.title.as_str(), h.about.as_str()), ("A. R. Rahman (Indian composer)", "MusicBrainz"));
        assert_eq!(hit(s("Deva"), "p".into()).title, "Deva");
    }
}
