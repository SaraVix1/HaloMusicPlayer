//! Settings, Covers: how many are larger than needed, shrinking them, and
//! putting the originals back.

use halo_backend::commands::cover_optimizer as covers;
use halo_backend::Backend;

use crate::files::{megabytes, Job};
use crate::screens::plural;

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct CoversView {
    /// "34 covers are larger than needed"
    pub title: String,
    pub about: String,
    pub can_shrink: bool,
    /// "Shrunk 34 covers so far · 120 MB saved"
    pub so_far: Option<String>,
    /// "The originals of 34 covers are kept for 30 days."; `None`: none are.
    pub originals: Option<String>,
}

pub fn view(app: &Backend) -> Result<CoversView, String> {
    let (songs, playing) = covers::to_shrink(app)?;
    Ok(words(songs.len() as i64, playing, &covers::status(app.db())?))
}

fn words(large: i64, playing: bool, s: &covers::Status) -> CoversView {
    let (title, about) = match (large, playing) {
        (0, false) => ("No cover is larger than needed".into(), "Covers of more than 500 KB would show here."),
        (0, true) => ("1 cover is larger than needed".into(), "It belongs to the song that plays. Pause the song to shrink it."),
        (n, _) => (
            format!("{} larger than needed", plural(n, "cover is", "covers are")),
            "Shrinking makes them at most 750 × 750 pixels and 500 KB, inside your music files. They look the same on a phone.",
        ),
    };
    CoversView {
        title,
        about: about.into(),
        can_shrink: large > 0,
        so_far: (s.shrunk > 0).then(|| format!("Shrunk {} so far · {} saved", plural(s.shrunk, "cover", "covers"), megabytes(s.saved))),
        originals: (s.restorable > 0).then(|| match s.restorable {
            1 => "The original of 1 cover is kept for 30 days.".into(),
            n => format!("The originals of {n} covers are kept for 30 days."),
        }),
    }
}

pub(crate) fn shrink(app: &Backend) -> Result<Job, String> {
    Ok(Job::Shrink(covers::to_shrink(app)?.0))
}

pub(crate) fn restore(app: &Backend) -> Result<Job, String> {
    Ok(Job::Restore(covers::to_restore(app.db())?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_in_words() {
        let none = covers::Status::default();
        assert_eq!(words(34, true, &none).title, "34 covers are larger than needed");
        assert_eq!(words(1, false, &none).title, "1 cover is larger than needed");
        assert!(!words(0, true, &none).can_shrink);
        let some = covers::Status { shrunk: 34, saved: 120_000_000, restorable: 1, ..none };
        let v = words(0, false, &some);
        assert_eq!(v.so_far.as_deref(), Some("Shrunk 34 covers so far · 120 MB saved"));
        assert_eq!(v.originals.as_deref(), Some("The original of 1 cover is kept for 30 days."));
    }
}
