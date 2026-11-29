-- Cover optimiser: each song's cover state (NULL = not checked yet,
-- 1 = done, 2 = failed (retried after a week), 3 = original restored by the
-- user: leave alone), and a backup of every cover it replaced (30 days).
ALTER TABLE tracks ADD COLUMN cover_state INTEGER;
ALTER TABLE tracks ADD COLUMN cover_checked_at INTEGER;
CREATE INDEX IF NOT EXISTS idx_tracks_cover_state ON tracks(cover_state);

CREATE TABLE IF NOT EXISTS cover_backups (
    id            INTEGER PRIMARY KEY,
    track_id      INTEGER NOT NULL,
    old_pictures  TEXT NOT NULL,   -- JSON [(backup file, picture type)], in tag order
    new_pictures  TEXT NOT NULL,   -- JSON [(file, picture type)] written instead
    old_art_path  TEXT,            -- tracks.album_art_path before
    new_art_path  TEXT,            -- … and after
    bytes_before  INTEGER NOT NULL,
    bytes_after   INTEGER NOT NULL,
    created_at    INTEGER NOT NULL,
    expired       INTEGER NOT NULL DEFAULT 0,  -- backup files deleted (after 30 days)
    restored      INTEGER NOT NULL DEFAULT 0
);
