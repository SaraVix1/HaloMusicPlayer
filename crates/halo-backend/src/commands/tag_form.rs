//! "Edit tags" for one song, one album or one book: which fields there are,
//! what they show, and what a save changes. Desktop and phone.
//!
//! An album shows the fields its songs share (one they differ on stays empty
//! and is left alone unless something is typed in it), then each song's track
//! number and title. When every file is an audiobook there are the book fields.

use super::audiobooks;
use super::tag_editor::{self as te, BatchInfo, Field, TrackChange, TrackTags, Value};
use crate::backend::Backend;

/// What is edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Song(i64),
    /// The album, by its name as the library shows it.
    Album(String),
    /// An audiobook (its folder key): its episodes, in the book's order.
    Book(String),
}

impl Target {
    /// Several files: shared fields plus a list of the songs / chapters.
    pub fn many(&self) -> bool {
        !matches!(self, Target::Song(_))
    }
}

/// One field's input.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    /// What the input shows.
    pub text: String,
    /// The value the songs share ("" when they differ).
    pub orig: String,
    /// The songs have different values: empty keeps each song's own.
    pub mixed: bool,
}

impl Row {
    /// Will be written.
    pub fn dirty(&self) -> bool {
        if self.mixed {
            !self.text.trim().is_empty()
        } else {
            self.text.trim() != self.orig.trim()
        }
    }
}

/// One song of an album: its own title and track number.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SongRow {
    pub title: String,
    pub track: String,
    orig_title: String,
    orig_track: String,
}

impl SongRow {
    fn dirty(&self) -> bool {
        self.title.trim() != self.orig_title.trim() || self.track.trim() != self.orig_track.trim()
    }
}

/// The open editor.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub target: Target,
    pub tracks: Vec<TrackTags>,
    /// The songs first read: reading again uses these, so renaming the album
    /// doesn't lose them.
    pub ids: Vec<i64>,
    delims: String,
    /// Every file is an audiobook: book labels and fields.
    pub books: bool,
    /// The fields shown, in order, with their inputs.
    pub rows: Vec<(Field, Row)>,
    /// Album: each song's title and track number (same order as `tracks`).
    pub songs: Vec<SongRow>,
    /// The newest save, when it can be undone from here.
    pub last_batch: Option<BatchInfo>,
}

impl Form {
    /// Nothing read yet.
    pub fn new(target: Target) -> Self {
        Self {
            target,
            tracks: Vec::new(),
            ids: Vec::new(),
            delims: String::new(),
            books: false,
            rows: Vec::new(),
            songs: Vec::new(),
            last_batch: None,
        }
    }

    /// (Re)read the target's files. Slow for a big album.
    pub fn read(mut self, app: &Backend) -> Result<Self, String> {
        if self.ids.is_empty() {
            self.ids = match &self.target {
                Target::Song(id) => vec![*id],
                Target::Album(name) => te::album_track_ids(&*app.db().lock().map_err(|e| e.to_string())?, name)?,
                Target::Book(key) => audiobooks::get_book_tracks(key.clone(), app.db())?.into_iter().map(|t| t.id).collect(),
            };
        }
        {
            let conn = app.db().lock().map_err(|e| e.to_string())?;
            self.delims = te::delimiters(&conn);
            self.last_batch = te::last_batch_for(&conn, &self.ids)?;
        }
        let tracks = te::load_tracks(app.db(), &self.ids)?;
        if tracks.is_empty() {
            return Err("These songs are no longer in the library.".into());
        }
        self.ids = tracks.iter().map(|t| t.id).collect();
        self.fill(tracks);
        Ok(self)
    }

    /// Fill the inputs from freshly read files.
    fn fill(&mut self, tracks: Vec<TrackTags>) {
        // After an album rename, name the album by its new name.
        if let (Target::Album(name), Some(first)) = (&mut self.target, tracks.first()) {
            let new = first.tags.album.as_deref().map(str::trim).unwrap_or_default();
            if !new.is_empty() && tracks.iter().all(|t| t.tags.album.as_deref().map(str::trim) == Some(new)) {
                *name = new.to_string();
            }
        }
        let many = self.target.many();
        self.books = !tracks.is_empty() && tracks.iter().all(|t| t.audiobook);
        let readable: Vec<&TrackTags> = tracks.iter().filter(|t| t.error.is_none()).collect();
        self.rows = fields(many, self.books)
            .into_iter()
            .map(|f| {
                let shown: Vec<String> = readable.iter().map(|t| te::display(&t.get(f), &self.delims)).collect();
                let mixed = shown.windows(2).any(|w| w[0] != w[1]);
                let orig = if mixed { String::new() } else { shown.first().cloned().unwrap_or_default() };
                (f, Row { text: orig.clone(), orig, mixed })
            })
            .collect();
        self.songs = if many {
            tracks
                .iter()
                .map(|t| {
                    let title = t.tags.title.clone().unwrap_or_default();
                    let track = t.tags.track.map(|n| n.to_string()).unwrap_or_default();
                    SongRow { title: title.clone(), track: track.clone(), orig_title: title, orig_track: track }
                })
                .collect()
        } else {
            Vec::new()
        };
        self.tracks = tracks;
    }

    /// A file that can't be read.
    pub fn problem(&self) -> Option<String> {
        self.tracks.iter().find_map(|t| t.error.as_ref().map(|e| format!("{} can't be read: {e}", t.file_name())))
    }

    pub fn title(&self) -> &'static str {
        match (&self.target, self.books) {
            (Target::Song(_), false) => "Edit song",
            (Target::Song(_), true) => "Edit chapter",
            (Target::Album(_), false) => "Edit album",
            (Target::Album(_) | Target::Book(_), true) => "Edit book",
            (Target::Book(_), false) => "Edit folder",
        }
    }

    /// All inputs in order: the fields, then each song's number and title.
    pub fn texts(&self) -> Vec<String> {
        let songs = self.songs.iter().flat_map(|s| [s.track.clone(), s.title.clone()]);
        self.rows.iter().map(|(_, r)| r.text.clone()).chain(songs).collect()
    }

    /// The other way round. Refused when the songs aren't those any more.
    pub fn set_texts(&mut self, texts: &[String]) -> Result<(), String> {
        if texts.len() != self.rows.len() + 2 * self.songs.len() {
            return Err("These songs have changed. Open the editor again.".into());
        }
        let (rows, songs) = texts.split_at(self.rows.len());
        for ((_, r), t) in self.rows.iter_mut().zip(rows) {
            r.text = t.clone();
        }
        for (s, t) in self.songs.iter_mut().zip(songs.chunks(2)) {
            (s.track, s.title) = (t[0].clone(), t[1].clone());
        }
        Ok(())
    }

    /// Something was typed that a save would write.
    pub fn dirty(&self) -> bool {
        self.rows.iter().any(|(_, r)| r.dirty()) || self.songs.iter().any(SongRow::dirty)
    }

    /// The changes the inputs make, per file.
    pub fn plan(&self) -> Result<Vec<TrackChange>, String> {
        let shared: Vec<(Field, Value)> = self
            .rows
            .iter()
            .filter(|(_, r)| r.dirty())
            .map(|(f, r)| te::parse(*f, &r.text, &self.delims).map(|v| (*f, v)))
            .collect::<Result<_, _>>()?;
        let mut out = Vec::new();
        for (i, t) in self.tracks.iter().enumerate() {
            let mut fields = shared.clone();
            if let Some(s) = self.songs.get(i).filter(|s| s.dirty()) {
                fields.push((Field::Title, te::parse(Field::Title, &s.title, &self.delims)?));
                let track = te::parse(Field::Track, &s.track, &self.delims)
                    .map_err(|_| format!("The track number of “{}” must be a whole number.", t.file_name()))?;
                fields.push((Field::Track, track));
            }
            out.extend(te::track_change(t, &fields, &self.delims));
        }
        Ok(out)
    }

    /// How the cover's target reads: “Title” / the album “X”.
    pub fn cover_label(&self) -> Option<String> {
        let first = self.tracks.first()?;
        Some(match &self.target {
            Target::Song(_) => {
                format!("“{}”", first.tags.title.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| first.file_name().to_string()))
            }
            Target::Album(name) if self.books => format!("the book “{name}”"),
            Target::Album(name) => format!("the album “{name}”"),
            Target::Book(key) => format!("the book “{}”", audiobooks::book_title(key)),
        })
    }

    /// What to look for a cover with: the album artist (or the artist), the album.
    pub fn search_words(&self) -> (String, String) {
        let Some(t) = self.tracks.first() else { return Default::default() };
        let artist = t.tags.album_artists.first().or(t.tags.artists.first()).cloned().unwrap_or_default();
        let artist = artist.split([',', ';', '&']).next().unwrap_or("").trim().to_string();
        (artist, t.tags.album.clone().unwrap_or_default())
    }
}

/// The fields the dialog shows, in order.
pub fn fields(album: bool, books: bool) -> Vec<Field> {
    match (album, books) {
        (false, false) => vec![
            Field::Title,
            Field::Artists,
            Field::Album,
            Field::AlbumArtists,
            Field::Year,
            Field::Track,
            Field::Genres,
            Field::Composers,
        ],
        (true, false) => vec![Field::Album, Field::AlbumArtists, Field::Artists, Field::Year, Field::Genres, Field::Composers],
        (false, true) => vec![
            Field::Title,
            Field::Album,
            Field::Artists,
            Field::Narrator,
            Field::Series,
            Field::SeriesPart,
            Field::Year,
            Field::Track,
            Field::Genres,
            Field::Description,
        ],
        (true, true) => vec![
            Field::Album,
            Field::Artists,
            Field::Narrator,
            Field::Series,
            Field::SeriesPart,
            Field::Year,
            Field::Genres,
            Field::Description,
        ],
    }
}

/// A field's label; books name the main ones after the book.
pub fn label(f: Field, books: bool) -> &'static str {
    match (books, f) {
        (true, Field::Album) => "Book title",
        (true, Field::Title) => "Chapter title",
        (true, Field::Artists) => "Author",
        (true, Field::Track) => "Chapter #",
        _ => f.label(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::tag_editor::Tags;

    fn track(id: i64, album: &str, artist: &str, title: &str, n: u32) -> TrackTags {
        TrackTags {
            id,
            file_path: format!("/m/{id}.mp3"),
            tags: Tags {
                album: Some(album.into()),
                artists: vec![artist.into()],
                title: Some(title.into()),
                track: Some(n),
                year: Some(1992),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn album_state() -> Form {
        let mut st = Form::new(Target::Album("Roja".into()));
        st.delims = ",;|:&".into();
        st.fill(vec![track(1, "Roja", "S. P. B.", "Kadhal Rojave", 1), track(2, "Roja", "Chitra", "Chinna Chinna Aasai", 2)]);
        st
    }

    #[test]
    fn an_album_shows_shared_values_and_leaves_mixed_ones() {
        let st = album_state();
        assert_eq!(st.title(), "Edit album");
        let row = |f| &st.rows.iter().find(|(g, _)| *g == f).unwrap().1;
        assert_eq!((row(Field::Album).text.as_str(), row(Field::Album).mixed), ("Roja", false));
        assert_eq!((row(Field::Year).text.as_str(), row(Field::Year).mixed), ("1992", false));
        assert!(row(Field::Artists).mixed && row(Field::Artists).text.is_empty());
        assert!(!st.dirty());
        assert_eq!(st.songs[1].title, "Chinna Chinna Aasai");
    }

    #[test]
    fn only_changed_fields_are_planned() {
        let mut st = album_state();
        // An untouched mixed field keeps each song's own artist.
        for (f, r) in st.rows.iter_mut() {
            if *f == Field::Year {
                r.text = "1993".into();
            }
        }
        st.songs[0].title = "Kadhal Rojave (Male)".into();
        let p = st.plan().unwrap();
        assert_eq!(p.len(), 2);
        let fields = |i: usize| p[i].changes.iter().map(|c| c.field).collect::<Vec<_>>();
        assert_eq!(fields(0), vec![Field::Year.into(), Field::Title.into()]);
        assert_eq!(fields(1), vec![Field::Year.into()]);
        // A bad number is refused, not written.
        st.songs[1].track = "two".into();
        assert!(st.plan().is_err());
    }

    #[test]
    fn texts_go_out_and_come_back() {
        let mut st = album_state();
        let mut texts = st.texts();
        assert_eq!(texts.len(), 6 + 4);
        assert_eq!(texts[6..], ["1", "Kadhal Rojave", "2", "Chinna Chinna Aasai"]);
        st.set_texts(&texts).unwrap();
        assert!(!st.dirty());
        texts[9] = "Chinna Chinna Aasai (Female)".into();
        st.set_texts(&texts).unwrap();
        let p = st.plan().unwrap();
        assert_eq!((p.len(), p[0].track_id), (1, 2));
        assert!(st.set_texts(&texts[1..]).is_err());
    }

    #[test]
    fn books_get_book_fields_and_labels() {
        let mut st = Form::new(Target::Song(1));
        let mut t = track(1, "The Great Hunt", "Robert Jordan", "Chapter 1", 1);
        t.audiobook = true;
        st.fill(vec![t]);
        assert!(st.books);
        assert_eq!(st.title(), "Edit chapter");
        assert!(st.rows.iter().any(|(f, _)| *f == Field::Narrator));
        assert!(!st.rows.iter().any(|(f, _)| *f == Field::Composers));
        assert_eq!(label(Field::Album, st.books), "Book title");
        assert_eq!(label(Field::Artists, st.books), "Author");
    }

    #[test]
    fn a_song_shows_the_asked_fields() {
        let f = fields(false, false);
        for want in [
            Field::Title,
            Field::Artists,
            Field::Album,
            Field::AlbumArtists,
            Field::Year,
            Field::Track,
            Field::Genres,
            Field::Composers,
        ] {
            assert!(f.contains(&want), "{want:?}");
        }
    }
}
