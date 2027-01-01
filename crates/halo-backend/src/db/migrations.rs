use rusqlite::{Connection, Result};

pub fn run(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;

    if version < 1 {
        conn.execute_batch(include_str!("../../migrations/001_initial.sql"))?;
        conn.execute_batch("PRAGMA user_version = 1;")?;
    }

    if version < 2 {
        conn.execute_batch(include_str!("../../migrations/002_stats.sql"))?;
        conn.execute_batch("PRAGMA user_version = 2;")?;
    }

    if version < 3 {
        conn.execute_batch(include_str!("../../migrations/003_lyrics.sql"))?;
        conn.execute_batch("PRAGMA user_version = 3;")?;
    }

    if version < 4 {
        conn.execute_batch(include_str!("../../migrations/004_eq_presets.sql"))?;
        conn.execute_batch("PRAGMA user_version = 4;")?;
    }

    if version < 5 {
        conn.execute_batch(include_str!("../../migrations/005_smart_playlists.sql"))?;
        conn.execute_batch("PRAGMA user_version = 5;")?;
    }

    if version < 6 {
        conn.execute_batch(include_str!("../../migrations/006_device_eq.sql"))?;
        conn.execute_batch("PRAGMA user_version = 6;")?;
    }

    if version < 7 {
        conn.execute_batch(include_str!("../../migrations/007_waveform.sql"))?;
        conn.execute_batch("PRAGMA user_version = 7;")?;
    }

    if version < 8 {
        conn.execute_batch(include_str!("../../migrations/008_waveform_rms.sql"))?;
        conn.execute_batch("PRAGMA user_version = 8;")?;
    }

    if version < 9 {
        // Offline Last.fm scrobble queue. Originally shipped as a second 007_*
        // file that the runner never executed, so the table was never created.
        conn.execute_batch(include_str!("../../migrations/009_lastfm_queue.sql"))?;
        conn.execute_batch("PRAGMA user_version = 9;")?;
    }

    if version < 10 {
        conn.execute_batch(include_str!("../../migrations/010_queue_position_index.sql"))?;
        conn.execute_batch("PRAGMA user_version = 10;")?;
    }

    if version < 11 {
        conn.execute_batch(include_str!("../../migrations/011_added_at.sql"))?;
        conn.execute_batch("PRAGMA user_version = 11;")?;
    }

    if version < 12 {
        conn.execute_batch(include_str!("../../migrations/012_tag_edit_history.sql"))?;
        conn.execute_batch("PRAGMA user_version = 12;")?;
    }

    if version < 13 {
        conn.execute_batch(include_str!("../../migrations/013_name_lookups.sql"))?;
        conn.execute_batch("PRAGMA user_version = 13;")?;
    }

    if version < 14 {
        conn.execute_batch(include_str!("../../migrations/014_composer_images.sql"))?;
        conn.execute_batch("PRAGMA user_version = 14;")?;
    }

    if version < 15 {
        conn.execute_batch(include_str!("../../migrations/015_cover_optimizer.sql"))?;
        conn.execute_batch("PRAGMA user_version = 15;")?;
    }

    if version < 16 {
        conn.execute_batch(include_str!("../../migrations/016_audiobooks.sql"))?;
        conn.execute_batch("PRAGMA user_version = 16;")?;
        // Existing libraries: sort the audiobooks out right away.
        let _ = crate::commands::audiobooks::reclassify(conn);
    }

    if version < 17 {
        conn.execute_batch(include_str!("../../migrations/017_missing_songs.sql"))?;
        conn.execute_batch("PRAGMA user_version = 17;")?;
    }

    if version < 18 {
        // Loose songs added by opening / dropping files (no library folder) become temporary.
        let _ = crate::scanner::temporary::convert_loose_songs(conn);
        conn.execute_batch("PRAGMA user_version = 18;")?;
    }

    if version < 19 {
        conn.execute_batch(include_str!("../../migrations/019_folder_suggestions.sql"))?;
        // The songs just made temporary count towards the nudge for their folder.
        let _ = crate::scanner::suggestions::seed_from_temp(conn);
        conn.execute_batch("PRAGMA user_version = 19;")?;
    }

    if version < 20 {
        conn.execute_batch(include_str!("../../migrations/020_audiobook_folders.sql"))?;
        conn.execute_batch("PRAGMA user_version = 20;")?;
    }

    if version < 21 {
        conn.execute_batch(include_str!("../../migrations/021_books_by_folder.sql"))?;
        conn.execute_batch("PRAGMA user_version = 21;")?;
        // Group existing books by folder and carry their speed over.
        let _ = crate::commands::audiobooks::reclassify(conn);
    }

    if version < 22 {
        conn.execute_batch(include_str!("../../migrations/022_book_tags.sql"))?;
        conn.execute_batch("PRAGMA user_version = 22;")?;
    }

    if version < 23 {
        conn.execute_batch(include_str!("../../migrations/023_cover_bytes.sql"))?;
        conn.execute_batch("PRAGMA user_version = 23;")?;
    }

    if version < 24 {
        conn.execute_batch(include_str!("../../migrations/024_music_session.sql"))?;
        conn.execute_batch("PRAGMA user_version = 24;")?;
    }

    if version < 25 {
        conn.execute_batch(include_str!("../../migrations/025_book_sound.sql"))?;
        conn.execute_batch("PRAGMA user_version = 25;")?;
    }

    if version < 26 {
        conn.execute_batch(include_str!("../../migrations/026_bass_treble.sql"))?;
        conn.execute_batch("PRAGMA user_version = 26;")?;
    }

    Ok(())
}
