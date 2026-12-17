-- Audiobook tags (scanner/book_tags.rs): narrator(s) joined with "; ",
-- series name and number, description.
ALTER TABLE tracks ADD COLUMN narrator TEXT;
ALTER TABLE tracks ADD COLUMN series TEXT;
ALTER TABLE tracks ADD COLUMN series_part TEXT;
ALTER TABLE tracks ADD COLUMN description TEXT;

-- Re-read audiobooks on their next scan to fill them in (a scan skips files
-- whose modified time matches the stored one).
UPDATE tracks SET modified_at = '1970-01-01 00:00:00' WHERE kind = 'audiobook';
