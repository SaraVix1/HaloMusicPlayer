-- A book is now a folder: the key of an audiobook file (set by audiobooks::reclassify).
ALTER TABLE tracks ADD COLUMN book_key TEXT;
CREATE INDEX IF NOT EXISTS idx_tracks_book_key ON tracks(book_key);
