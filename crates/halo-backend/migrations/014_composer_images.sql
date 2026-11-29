-- Composer photos (Library → Composers, composer and album pages): one row per
-- composer (folded name). source = musicbrainz | wikidata | deezer | manual |
-- none; path NULL with "none" = nothing found (retried after 30 days), with
-- "manual" = the user removed it (never fetched again).
CREATE TABLE IF NOT EXISTS composer_images (
    name_key    TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    path        TEXT,
    source      TEXT NOT NULL,
    fetched_at  INTEGER NOT NULL
);
