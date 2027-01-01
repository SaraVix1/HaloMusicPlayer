-- An output's profile has bass and treble too.
ALTER TABLE device_eq_profiles ADD COLUMN bass REAL NOT NULL DEFAULT 0;
ALTER TABLE device_eq_profiles ADD COLUMN treble REAL NOT NULL DEFAULT 0;
