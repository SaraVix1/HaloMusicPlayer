-- Folders scanned for audiobooks only: not listed under Settings → Library.
ALTER TABLE folders ADD COLUMN audiobooks_only INTEGER NOT NULL DEFAULT 0;

-- A folder that is both a library and an audiobook folder belongs to Audiobooks.
UPDATE folders SET audiobooks_only = 1 WHERE rtrim(replace(path, '\', '/'), '/') IN (
    SELECT value FROM json_each(COALESCE(
        (SELECT value FROM app_state WHERE key = 'audiobooks.folders' AND json_valid(value)), '[]'))
);
