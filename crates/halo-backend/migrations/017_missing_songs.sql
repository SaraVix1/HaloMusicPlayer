-- Songs whose file is gone are not deleted on rescan: `tracks.kind` becomes 'missing'
-- (hidden from every music view, see scanner/reconcile.rs) and `missing_since` (epoch
-- seconds) starts the 30-day clock after which they are removed for good. A file that
-- comes back is restored with its rating, play count and playlist entries.
ALTER TABLE tracks ADD COLUMN missing_since INTEGER;
CREATE INDEX IF NOT EXISTS idx_tracks_missing ON tracks(missing_since) WHERE kind = 'missing';
