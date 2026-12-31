-- Music and the audiobook each keep their place (commands/sessions.rs). `queue` is
-- what is active; while a book is, the music queue waits here.
CREATE TABLE IF NOT EXISTS music_queue (
    id          INTEGER PRIMARY KEY,
    track_id    INTEGER REFERENCES tracks(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_music_queue_position ON music_queue(position);

-- The queue may be a book right now.
INSERT OR REPLACE INTO app_state (key, value)
SELECT 'player.book', t.book_key FROM queue q JOIN tracks t ON t.id = q.track_id
 WHERE t.kind = 'audiobook' AND t.book_key IS NOT NULL
   AND q.position = (SELECT CAST(value AS INTEGER) FROM app_state WHERE key = 'player.current_index')
 LIMIT 1;

-- A finished file has no place any more: continue in the next one.
UPDATE audiobook_progress SET position_ms = 0 WHERE finished = 1;
