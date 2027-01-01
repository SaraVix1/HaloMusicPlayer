-- Music and audiobooks each have their own equalizer (commands/eq.rs): keys
-- "eq.…" and "eq.book.…". Books start with what was set for everything.
INSERT OR IGNORE INTO app_state (key, value)
SELECT 'eq.book.' || substr(key, 4), value FROM app_state
 WHERE key LIKE 'eq.%' AND key NOT LIKE 'eq.book.%';

CREATE TABLE device_eq_profiles_new (
    device_name TEXT NOT NULL,
    book        INTEGER NOT NULL DEFAULT 0,
    bypass      INTEGER NOT NULL DEFAULT 0,
    bands       TEXT NOT NULL,
    updated_at  INTEGER NOT NULL DEFAULT (strftime('%s', 'now')),
    PRIMARY KEY (device_name, book)
);
INSERT INTO device_eq_profiles_new (device_name, book, bypass, bands, updated_at)
SELECT device_name, b.book, bypass, bands, updated_at
  FROM device_eq_profiles, (SELECT 0 AS book UNION SELECT 1) b;
DROP TABLE device_eq_profiles;
ALTER TABLE device_eq_profiles_new RENAME TO device_eq_profiles;
