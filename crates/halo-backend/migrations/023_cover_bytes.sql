-- Cover optimiser: the size in bytes of the biggest picture in each song's
-- file, set by the scanner, so the background job only opens files whose
-- cover is over the limit. NULL = not known (scanned before this, or no
-- picture in the file but a cover from elsewhere): the job checks it once.
ALTER TABLE tracks ADD COLUMN cover_bytes INTEGER;
