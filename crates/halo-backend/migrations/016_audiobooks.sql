-- Audiobooks. `tracks.kind` is 'music' or 'audiobook' (set by audiobooks::reclassify
-- from the genre, the .m4b extension and the chosen audiobook folders; the music views
-- only read kind = 'music').
ALTER TABLE tracks ADD COLUMN kind TEXT NOT NULL DEFAULT 'music';
CREATE INDEX IF NOT EXISTS idx_tracks_kind ON tracks(kind);

-- Where you stopped in each file of a book.
CREATE TABLE IF NOT EXISTS audiobook_progress (
    track_id     INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    position_ms  INTEGER NOT NULL DEFAULT 0,
    finished     INTEGER NOT NULL DEFAULT 0,
    updated_at   DATETIME DEFAULT CURRENT_TIMESTAMP
);

-- Per book (key = album name, or the title of a single-file book): the file
-- you were last in and the playback speed.
CREATE TABLE IF NOT EXISTS audiobook_state (
    book_key       TEXT PRIMARY KEY,
    last_track_id  INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
    speed          REAL NOT NULL DEFAULT 1.0,
    updated_at     DATETIME DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS audiobook_bookmarks (
    id           INTEGER PRIMARY KEY,
    track_id     INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position_ms  INTEGER NOT NULL,
    label        TEXT NOT NULL DEFAULT '',
    created_at   DATETIME DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS idx_audiobook_bookmarks_track ON audiobook_bookmarks(track_id);

-- .m4b files are scanned from now on, also for libraries with a saved extension list.
UPDATE app_state SET value = value || ',m4b'
 WHERE key = 'scan.extensions' AND instr(lower(value), 'm4b') = 0;
