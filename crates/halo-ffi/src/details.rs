//! What Halo knows about a song and its file.

use halo_backend::commands::tag_editor::{info_rows, song_info};
use halo_backend::Backend;

#[derive(Debug, uniffi::Record)]
pub struct Fact {
    pub name: String,
    pub value: String,
}

#[derive(Debug, uniffi::Record)]
pub struct Details {
    pub title: String,
    pub about: String,
    pub cover: Option<String>,
    pub tags: Vec<Fact>,
    pub file: Vec<Fact>,
    /// The tags couldn't be read.
    pub problem: Option<String>,
}

pub fn view(song: i64, app: &Backend) -> Result<Details, String> {
    let menu = crate::screens::menu(song, app.db())?;
    let info = song_info(app.db(), song)?;
    let (tags, file) = info_rows(&info);
    let facts = |rows: Vec<(String, String)>| rows.into_iter().map(|(name, value)| Fact { name, value }).collect();
    Ok(Details {
        title: menu.title,
        about: menu.about,
        cover: menu.cover,
        tags: facts(tags),
        file: facts(file),
        problem: info.tags.error.map(|e| format!("Couldn’t read the tags: {e}")),
    })
}
