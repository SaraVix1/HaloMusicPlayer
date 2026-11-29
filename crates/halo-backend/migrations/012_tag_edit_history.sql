-- Undo history for the tag editor window: one row per file per batch, holding
-- the old values of the fields that batch changed (JSON list of FieldChange).
CREATE TABLE IF NOT EXISTS tag_edit_history (
    id          INTEGER PRIMARY KEY,
    batch_id    INTEGER NOT NULL,
    track_id    INTEGER NOT NULL,
    file_path   TEXT NOT NULL,
    changes     TEXT NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_tag_edit_history_batch ON tag_edit_history(batch_id);
