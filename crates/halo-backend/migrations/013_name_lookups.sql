-- Online name lookups (MusicBrainz artist search) for the tag editor's
-- suggestions, cached so the same name isn't fetched twice.
CREATE TABLE IF NOT EXISTS name_lookups (
    query       TEXT PRIMARY KEY,
    result      TEXT NOT NULL,
    fetched_at  INTEGER NOT NULL
);
