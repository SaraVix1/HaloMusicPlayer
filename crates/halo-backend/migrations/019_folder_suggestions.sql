-- "Add this folder to your library?": plays of temporary songs, counted per
-- folder (scanner/suggestions.rs). state: new | snoozed | never.
CREATE TABLE IF NOT EXISTS folder_suggestions (
    folder        TEXT PRIMARY KEY,
    plays         INTEGER NOT NULL DEFAULT 0,
    state         TEXT NOT NULL DEFAULT 'new',
    snooze_until  INTEGER
);
