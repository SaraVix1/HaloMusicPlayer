use crate::audio::eq::{Clarity, EqState, Sound, Sounds, MAX_GAIN_DB, NUM_BANDS, STEREO_WIDTH_DEFAULT, STEREO_WIDTH_MAX};
use crate::audio::PlayerHandle;
use rusqlite::Connection;
use serde::Serialize;
use std::sync::Mutex;

const BYPASS: &str = "bypass";
const BANDS: &str = "bands";
const STEREO: &str = "stereo";
const STEREO_WIDTH: &str = "stereo_width";
const DYNAMIC: &str = "dynamic";
const TONE: &str = "tone";
const CLARITY: &str = "clarity";
/// The last curve made by hand: choosing "Custom" brings it back.
const CUSTOM: &str = "custom_bands";
/// While an output with a profile of its own plays: what all others use.
const GENERAL: &str = "general";

/// Where a setting of this sound is kept.
fn key(of: Sound, name: &str) -> String {
    match of {
        Sound::Music => format!("eq.{name}"),
        Sound::Book => format!("eq.book.{name}"),
    }
}

/// The sound of what is active now.
pub fn current(db: &Mutex<Connection>) -> Sound {
    match db.lock() {
        Ok(conn) if super::audiobooks::read_settings(&conn).enabled && super::sessions::active_book(&conn).is_some() => Sound::Book,
        _ => Sound::Music,
    }
}

pub const BAND_LABELS: [&str; NUM_BANDS] = ["32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
pub const FLAT: &str = "Flat";
pub const PRESETS: [(&str, [f32; NUM_BANDS]); 11] = [
    (FLAT, [0.0; NUM_BANDS]),
    ("Rock", [4.0, 3.0, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0, 3.0, 3.0]),
    ("Pop", [-1.5, -1.0, 0.0, 2.0, 4.0, 4.0, 2.0, 0.0, -1.0, -1.5]),
    ("Jazz", [3.0, 2.0, 1.0, 2.0, -2.0, -2.0, 0.0, 1.0, 2.0, 3.0]),
    ("Classical", [4.0, 3.0, -1.0, -1.0, -1.0, 0.0, 0.0, 1.0, 3.0, 4.0]),
    ("Electronic", [4.0, 3.5, 1.0, 0.0, -1.0, 1.0, 0.0, 1.0, 3.0, 4.0]),
    ("Bass Boost", [6.0, 5.0, 4.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble Boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0]),
    // Steps back what is around a voice, more than "Vocal" does.
    ("Vocal Boost", [-4.0, -4.0, -2.0, 0.0, 3.0, 5.0, 6.0, 5.0, 1.0, -1.0]),
    ("Vocal", [-2.0, -2.0, -1.0, 2.0, 4.0, 4.0, 3.0, 2.0, -1.0, -2.0]),
    ("Acoustic", [4.0, 3.0, 2.0, 1.0, 2.0, 3.0, 4.0, 3.0, 2.0, 1.0]),
];

pub fn same_curve(a: &[f32; NUM_BANDS], b: &[f32; NUM_BANDS]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.05)
}

/// The built-in preset that is `bands`, if any.
pub fn match_preset(bands: &[f32; NUM_BANDS]) -> Option<&'static str> {
    PRESETS.iter().find(|(_, g)| same_curve(g, bands)).map(|(n, _)| *n)
}

#[derive(Debug, Serialize, Clone)]
pub struct EqConfig {
    pub bypass: bool,
    pub bands: [f32; NUM_BANDS],
    pub stereo: bool,
    pub stereo_width: f32,
    pub dynamic: bool,
    /// Bass and treble in dB, also while the equalizer is off.
    pub tone: [f32; 2],
    pub clarity: Clarity,
}

impl EqConfig {
    /// Does anything change the sound?
    pub fn changes(&self) -> bool {
        (!self.bypass && match_preset(&self.bands) != Some(FLAT))
            || self.tone != [0.0; 2]
            || self.clarity != Clarity::Off
            || (self.stereo && self.stereo_width != STEREO_WIDTH_DEFAULT)
    }
}

/// What an output can have for itself.
type Shape = (bool, [f32; NUM_BANDS], [f32; 2]);

// ---------------------------------------------------------------------------
// Persistence helpers
// ---------------------------------------------------------------------------

fn read(conn: &Connection, of: Sound, name: &str) -> Option<String> {
    conn.query_row("SELECT value FROM app_state WHERE key = ?1", [key(of, name)], |row| row.get(0)).ok()
}

fn write(conn: &Connection, of: Sound, name: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO app_state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [&key(of, name), value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn read_bool(conn: &Connection, of: Sound, name: &str) -> bool {
    read(conn, of, name).is_some_and(|s| s == "1")
}

fn write_bool(conn: &Connection, of: Sound, name: &str, on: bool) -> Result<(), String> {
    write(conn, of, name, if on { "1" } else { "0" })
}

fn read_bands(conn: &Connection, of: Sound) -> [f32; NUM_BANDS] {
    read(conn, of, BANDS).and_then(|s| parse_bands_json(&s)).unwrap_or([0.0; NUM_BANDS])
}

fn to_json(bands: &[f32; NUM_BANDS]) -> Result<String, String> {
    serde_json::to_string(bands).map_err(|e| e.to_string())
}

fn read_config(conn: &Connection, of: Sound) -> EqConfig {
    EqConfig {
        bypass: read_bool(conn, of, BYPASS),
        bands: read_bands(conn, of),
        stereo: read_bool(conn, of, STEREO),
        stereo_width: read(conn, of, STEREO_WIDTH)
            .and_then(|s| s.parse::<f32>().ok())
            .map_or(STEREO_WIDTH_DEFAULT, |w| w.clamp(0.0, STEREO_WIDTH_MAX)),
        dynamic: read_bool(conn, of, DYNAMIC),
        tone: read_tone(conn, of),
        clarity: read_clarity(conn, of),
    }
}

fn read_tone(conn: &Connection, of: Sound) -> [f32; 2] {
    read(conn, of, TONE).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Audiobooks start with clear voices.
fn read_clarity(conn: &Connection, of: Sound) -> Clarity {
    let saved = read(conn, of, CLARITY).and_then(|s| Clarity::ALL.into_iter().find(|c| c.name() == s));
    saved.unwrap_or(if of == Sound::Book { Clarity::Normal } else { Clarity::Off })
}

fn read_shape(conn: &Connection, of: Sound) -> Shape {
    (read_bool(conn, of, BYPASS), read_bands(conn, of), read_tone(conn, of))
}

fn apply_shape(conn: &Connection, of: Sound, eq_state: &EqState, (bypass, bands, tone): Shape) -> Result<EqConfig, String> {
    keep_tone(conn, of, eq_state, tone)?;
    apply(conn, of, eq_state, bypass, &bands)
}

fn keep_tone(conn: &Connection, of: Sound, eq_state: &EqState, tone: [f32; 2]) -> Result<(), String> {
    eq_state.set_tone(tone);
    write(conn, of, TONE, &serde_json::to_string(&eq_state.tone()).map_err(|e| e.to_string())?)
}

fn set_curve(eq_state: &EqState, bypass: bool, bands: &[f32; NUM_BANDS]) {
    eq_state.set_bypass(bypass);
    for (i, &g) in bands.iter().enumerate() {
        eq_state.set_gain_db(i, g);
    }
}

/// This sound has this curve from now on, and keeps it.
fn apply(conn: &Connection, of: Sound, eq_state: &EqState, bypass: bool, bands: &[f32; NUM_BANDS]) -> Result<EqConfig, String> {
    set_curve(eq_state, bypass, bands);
    write_bool(conn, of, BYPASS, bypass)?;
    write(conn, of, BANDS, &to_json(bands)?)?;
    Ok(read_config(conn, of))
}

// ---------------------------------------------------------------------------
// Startup restore
// ---------------------------------------------------------------------------

/// Called once at app startup: both equalizers as they were left.
pub fn restore(conn: &Connection, sounds: &Sounds) {
    for of in Sound::ALL {
        let (cfg, eq_state) = (read_config(conn, of), sounds.of(of));
        set_curve(eq_state, cfg.bypass, &cfg.bands);
        eq_state.set_stereo_enabled(cfg.stereo);
        eq_state.set_stereo_width(cfg.stereo_width);
        eq_state.set_dynamic_enabled(cfg.dynamic);
        eq_state.set_tone(cfg.tone);
        eq_state.set_clarity(cfg.clarity);
    }
}

// ---------------------------------------------------------------------------
// IPC commands
// ---------------------------------------------------------------------------

pub fn get_eq(db: &Mutex<Connection>, of: Sound) -> Result<EqConfig, String> {
    Ok(read_config(&*db.lock().map_err(|e| e.to_string())?, of))
}

pub fn set_eq_stereo(db: &Mutex<Connection>, player: &PlayerHandle, of: Sound, enabled: bool, width: f32) -> Result<(), String> {
    let clamped = width.clamp(0.0, STEREO_WIDTH_MAX);
    player.sounds.of(of).set_stereo_enabled(enabled);
    player.sounds.of(of).set_stereo_width(clamped);
    let conn = db.lock().map_err(|e| e.to_string())?;
    write_bool(&conn, of, STEREO, enabled)?;
    write(&conn, of, STEREO_WIDTH, &clamped.to_string())
}

pub fn set_eq_dynamic(db: &Mutex<Connection>, player: &PlayerHandle, of: Sound, enabled: bool) -> Result<(), String> {
    player.sounds.of(of).set_dynamic_enabled(enabled);
    let conn = db.lock().map_err(|e| e.to_string())?;
    write_bool(&conn, of, DYNAMIC, enabled)
}

/// Bass and treble, in dB.
pub fn set_eq_tone(db: &Mutex<Connection>, player: &PlayerHandle, of: Sound, tone: [f32; 2]) -> Result<(), String> {
    keep_tone(&*db.lock().map_err(|e| e.to_string())?, of, player.sounds.of(of), tone)
}

pub fn set_eq_clarity(db: &Mutex<Connection>, player: &PlayerHandle, of: Sound, clarity: Clarity) -> Result<(), String> {
    player.sounds.of(of).set_clarity(clarity);
    write(&*db.lock().map_err(|e| e.to_string())?, of, CLARITY, clarity.name())
}

/// As recorded for as long as this is on, to hear what the settings do.
pub fn compare(player: &PlayerHandle, on: bool) {
    Sound::ALL.iter().for_each(|of| player.sounds.of(*of).set_compare(on));
}

pub fn set_eq_band(db: &Mutex<Connection>, player: &PlayerHandle, of: Sound, band: usize, gain_db: f32) -> Result<(), String> {
    if band >= NUM_BANDS {
        return Err(format!("band {band} out of range (0..{NUM_BANDS})"));
    }
    let clamped = gain_db.clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
    player.sounds.of(of).set_gain_db(band, clamped);
    let conn = db.lock().map_err(|e| e.to_string())?;
    let mut bands = read_bands(&conn, of);
    bands[band] = clamped;
    let json = to_json(&bands)?;
    write(&conn, of, BANDS, &json)?;
    write(&conn, of, CUSTOM, &json)
}

/// The last curve made by hand.
pub fn custom_curve(db: &Mutex<Connection>, of: Sound) -> Option<[f32; NUM_BANDS]> {
    let conn = db.lock().ok()?;
    parse_bands_json(&read(&conn, of, CUSTOM)?)
}

pub fn set_custom_curve(db: &Mutex<Connection>, player: &PlayerHandle, of: Sound) -> Result<EqConfig, String> {
    let bands = custom_curve(db, of).ok_or("There is no curve of your own yet.")?;
    let conn = db.lock().map_err(|e| e.to_string())?;
    apply(&conn, of, player.sounds.of(of), read_bool(&conn, of, BYPASS), &bands)
}

pub fn set_eq_bypass(db: &Mutex<Connection>, player: &PlayerHandle, of: Sound, bypass: bool) -> Result<(), String> {
    player.sounds.of(of).set_bypass(bypass);
    let conn = db.lock().map_err(|e| e.to_string())?;
    write_bool(&conn, of, BYPASS, bypass)
}

pub fn set_eq_preset(db: &Mutex<Connection>, player: &PlayerHandle, of: Sound, preset: String) -> Result<EqConfig, String> {
    let (_, bands) = PRESETS.iter().find(|(n, _)| *n == preset).ok_or_else(|| format!("unknown preset: {preset}"))?;
    let conn = db.lock().map_err(|e| e.to_string())?;
    apply(&conn, of, player.sounds.of(of), read_bool(&conn, of, BYPASS), bands)
}

// ---------------------------------------------------------------------------
// User preset IPC commands
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct UserPreset {
    pub id: i64,
    pub name: String,
    pub bands: [f32; NUM_BANDS],
}

fn parse_bands_json(json: &str) -> Option<[f32; NUM_BANDS]> {
    serde_json::from_str::<Vec<f32>>(json).ok().and_then(|v| {
        if v.len() == NUM_BANDS {
            Some(std::array::from_fn(|i| v[i].clamp(-MAX_GAIN_DB, MAX_GAIN_DB)))
        } else {
            None
        }
    })
}

pub fn list_user_presets(db: &Mutex<Connection>) -> Result<Vec<UserPreset>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT id, name, bands FROM eq_presets ORDER BY name COLLATE NOCASE")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut presets = Vec::new();
    for row in rows {
        let (id, name, bands_json) = row.map_err(|e| e.to_string())?;
        let bands = parse_bands_json(&bands_json).unwrap_or([0.0f32; NUM_BANDS]);
        presets.push(UserPreset { id, name, bands });
    }
    Ok(presets)
}

pub fn save_user_preset(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    of: Sound,
    name: String,
) -> Result<UserPreset, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("preset name must not be empty".into());
    }
    let bands = player.sounds.of(of).get_all_gains();
    let json = serde_json::to_string(bands.as_slice()).map_err(|e| e.to_string())?;
    let conn = db.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO eq_presets (name, bands) VALUES (?1, ?2)
         ON CONFLICT(name) DO UPDATE SET bands = excluded.bands",
        rusqlite::params![name, json],
    )
    .map_err(|e| e.to_string())?;
    let id: i64 = conn
        .query_row(
            "SELECT id FROM eq_presets WHERE name = ?1",
            rusqlite::params![name],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(UserPreset { id, name, bands })
}

pub fn load_user_preset(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    of: Sound,
    id: i64,
) -> Result<EqConfig, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let bands_json: String = conn
        .query_row(
            "SELECT bands FROM eq_presets WHERE id = ?1",
            rusqlite::params![id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let bands = parse_bands_json(&bands_json)
        .ok_or_else(|| "invalid bands data in preset".to_string())?;
    apply(&conn, of, player.sounds.of(of), read_bool(&conn, of, BYPASS), &bands)
}

pub fn delete_user_preset(db: &Mutex<Connection>, id: i64) -> Result<(), String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM eq_presets WHERE id = ?1", rusqlite::params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Device EQ profiles
// ---------------------------------------------------------------------------

/// Returns the OS display name of the current default audio output device.
pub fn get_current_device_name() -> Option<String> {
    crate::audio::output::name()
}

#[derive(Debug, Serialize, Clone)]
pub struct DeviceEqProfile {
    pub device_name: String,
    pub bypass: bool,
    pub bands: [f32; NUM_BANDS],
}

fn read_device_profile(conn: &Connection, of: Sound, device_name: &str) -> Option<Shape> {
    conn.query_row(
        "SELECT bypass, bands, bass, treble FROM device_eq_profiles WHERE device_name = ?1 AND book = ?2",
        rusqlite::params![device_name, of == Sound::Book],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, [row.get(2)?, row.get(3)?])),
    )
    .ok()
    .and_then(|(bypass_i, bands_json, tone)| {
        parse_bands_json(&bands_json).map(|bands| (bypass_i != 0, bands, tone))
    })
}

fn write_device_profile(
    conn: &Connection,
    of: Sound,
    device_name: &str,
    (bypass, bands, [bass, treble]): Shape,
) -> Result<(), String> {
    let json = serde_json::to_string(bands.as_slice()).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO device_eq_profiles (device_name, book, bypass, bands, bass, treble, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, strftime('%s','now'))
         ON CONFLICT(device_name, book) DO UPDATE
         SET bypass = excluded.bypass, bands = excluded.bands, bass = excluded.bass, treble = excluded.treble, updated_at = excluded.updated_at",
        rusqlite::params![device_name, of == Sound::Book, bypass as i64, json, bass, treble],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The sound goes to `device_name` now: with the profiles it has, or back to
/// what all outputs without one use. Did anything change?
pub fn follow_device(conn: &Connection, device_name: &str, sounds: &Sounds) -> bool {
    Sound::ALL.map(|of| follow(conn, of, device_name, sounds.of(of)).is_some()).contains(&true)
}

fn follow(conn: &Connection, of: Sound, device_name: &str, eq_state: &EqState) -> Option<EqConfig> {
    if let Some(shape) = read_device_profile(conn, of, device_name) {
        keep_general(conn, of).ok()?;
        return apply_shape(conn, of, eq_state, shape).ok();
    }
    back_to_general(conn, of, eq_state)
}

/// Before an output gets a sound of its own.
fn keep_general(conn: &Connection, of: Sound) -> Result<(), String> {
    if read(conn, of, GENERAL).is_some() {
        return Ok(());
    }
    write(conn, of, GENERAL, &serde_json::to_string(&read_shape(conn, of)).map_err(|e| e.to_string())?)
}

fn back_to_general(conn: &Connection, of: Sound, eq_state: &EqState) -> Option<EqConfig> {
    let kept = read(conn, of, GENERAL)?;
    // (Before there was bass and treble, it was kept without.)
    let shape = serde_json::from_str::<Shape>(&kept)
        .or_else(|_| serde_json::from_str::<(bool, [f32; NUM_BANDS])>(&kept).map(|(bypass, bands)| (bypass, bands, [0.0; 2])))
        .ok()?;
    conn.execute("DELETE FROM app_state WHERE key = ?1", [key(of, GENERAL)]).ok()?;
    apply_shape(conn, of, eq_state, shape).ok()
}

/// Does the output that plays now have a profile?
pub fn has_profile(db: &Mutex<Connection>, of: Sound) -> bool {
    let Some(name) = get_current_device_name() else { return false };
    db.lock().is_ok_and(|conn| read_device_profile(&conn, of, &name).is_some())
}

pub fn get_current_device(db: &Mutex<Connection>, of: Sound) -> Result<DeviceEqProfile, String> {
    let device_name = get_current_device_name().unwrap_or_else(|| "Unknown".to_string());
    let conn = db.lock().map_err(|e| e.to_string())?;
    let (bypass, bands, _) = read_device_profile(&conn, of, &device_name).unwrap_or_else(|| read_shape(&conn, of));
    Ok(DeviceEqProfile { device_name, bypass, bands })
}

pub fn save_device_eq_profile(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    of: Sound,
) -> Result<DeviceEqProfile, String> {
    let device_name = get_current_device_name()
        .ok_or_else(|| "no output device detected".to_string())?;
    let bypass = player.sounds.of(of).is_bypass();
    let bands = player.sounds.of(of).get_all_gains();
    let conn = db.lock().map_err(|e| e.to_string())?;
    keep_general(&conn, of)?;
    write_device_profile(&conn, of, &device_name, (bypass, bands, player.sounds.of(of).tone()))?;
    Ok(DeviceEqProfile { device_name, bypass, bands })
}

/// After a change: an output with a sound of its own remembers it.
pub fn keep_profile(db: &Mutex<Connection>, player: &PlayerHandle, of: Sound) -> Result<(), String> {
    if has_profile(db, of) {
        save_device_eq_profile(db, player, of)?;
    }
    Ok(())
}

/// `Some`: it was the one in use, and this is the sound without it.
pub fn delete_device_eq_profile(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    of: Sound,
    device_name: String,
) -> Result<Option<EqConfig>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let had = conn
        .execute("DELETE FROM device_eq_profiles WHERE device_name = ?1 AND book = ?2", rusqlite::params![device_name, of == Sound::Book])
        .map_err(|e| e.to_string())?;
    let in_use = had > 0 && get_current_device_name().as_deref() == Some(device_name.as_str());
    Ok(if in_use { back_to_general(&conn, of, player.sounds.of(of)) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(name: &str) -> Connection {
        let dir = std::env::temp_dir().join(format!("halo-eq-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::db::open(dir).unwrap()
    }

    fn gains(name: &str) -> [f32; NUM_BANDS] {
        PRESETS.iter().find(|(n, _)| *n == name).unwrap().1
    }

    #[test]
    fn matches_builtin_presets() {
        assert_eq!(match_preset(&[0.0; 10]), Some("Flat"));
        assert_eq!(match_preset(&gains("Bass Boost")), Some("Bass Boost"));
        let mut custom = [0.0; 10];
        custom[3] = 1.0;
        assert_eq!(match_preset(&custom), None);
    }

    #[test]
    fn an_output_with_a_profile_leaves_the_others_alone() {
        let conn = library("follow");
        let sounds = Sounds::default();
        let eq = sounds.of(Sound::Music);
        let (rock, bass) = (gains("Rock"), gains("Bass Boost"));
        apply(&conn, Sound::Music, eq, false, &rock).unwrap();
        assert!(follow(&conn, Sound::Music, "Speaker", eq).is_none(), "nothing to change");

        write_device_profile(&conn, Sound::Music, "Buds", (true, bass, [0.0; 2])).unwrap();
        let buds = follow(&conn, Sound::Music, "Buds", eq).unwrap();
        assert!(buds.bypass && buds.bands == bass && eq.get_all_gains() == bass);
        // Again, and to another one with a profile: the general sound is still known.
        write_device_profile(&conn, Sound::Music, "Car", (false, gains("Pop"), [0.0; 2])).unwrap();
        follow(&conn, Sound::Music, "Buds", eq).unwrap();
        follow(&conn, Sound::Music, "Car", eq).unwrap();

        let speaker = follow(&conn, Sound::Music, "Speaker", eq).unwrap();
        assert!(!speaker.bypass && speaker.bands == rock && eq.get_all_gains() == rock);
        assert_eq!(read_bands(&conn, Sound::Music), rock);
        assert!(follow(&conn, Sound::Music, "Speaker", eq).is_none());
    }

    /// One is changed, the other stays; also on an output with a profile, and after a restart.
    #[test]
    fn music_and_books_sound_as_each_was_set() {
        let conn = library("two");
        let sounds = Sounds::default();
        let (rock, vocal, bass) = (gains("Rock"), gains("Vocal"), gains("Bass Boost"));
        let now = |s: &Sounds| Sound::ALL.map(|of| (s.of(of).get_all_gains(), s.of(of).is_bypass()));
        apply(&conn, Sound::Music, sounds.of(Sound::Music), false, &rock).unwrap();
        apply(&conn, Sound::Book, sounds.of(Sound::Book), true, &vocal).unwrap();
        assert_eq!(now(&sounds), [(rock, false), (vocal, true)]);

        write_device_profile(&conn, Sound::Music, "Buds", (false, bass, [0.0; 2])).unwrap();
        assert!(follow_device(&conn, "Buds", &sounds));
        assert_eq!(now(&sounds), [(bass, false), (vocal, true)], "books have no profile for it");
        let restarted = Sounds::default();
        restore(&conn, &restarted);
        assert_eq!(now(&restarted), now(&sounds));

        assert!(follow_device(&conn, "Speaker", &sounds));
        assert_eq!(now(&sounds), [(rock, false), (vocal, true)]);
        assert!(!follow_device(&conn, "Speaker", &sounds));
    }

    #[test]
    fn bass_and_treble_go_with_the_output_and_clarity_with_books() {
        let conn = library("tone");
        let sounds = Sounds::default();
        restore(&conn, &sounds);
        let (music, book) = (sounds.of(Sound::Music), sounds.of(Sound::Book));
        assert_eq!((music.clarity(), book.clarity()), (Clarity::Off, Clarity::Normal));
        assert!(!read_config(&conn, Sound::Music).changes());

        keep_tone(&conn, Sound::Music, music, [4.0, -2.0]).unwrap();
        assert!(read_config(&conn, Sound::Music).changes());
        write_device_profile(&conn, Sound::Music, "Buds", (false, [0.0; 10], [9.0, 1.0])).unwrap();
        follow(&conn, Sound::Music, "Buds", music).unwrap();
        assert_eq!(music.tone(), [9.0, 1.0]);
        follow(&conn, Sound::Music, "Speaker", music).unwrap();
        assert_eq!((music.tone(), book.tone()), ([4.0, -2.0], [0.0; 2]));

        // Kept by a Halo that had no bass and treble yet.
        let old = serde_json::to_string(&(true, gains("Rock"))).unwrap();
        write(&conn, Sound::Music, GENERAL, &old).unwrap();
        let back = back_to_general(&conn, Sound::Music, music).unwrap();
        assert_eq!((back.bypass, back.bands, back.tone), (true, gains("Rock"), [0.0; 2]));
    }

    /// From an older Halo: both sound as everything did.
    #[test]
    fn books_start_with_the_sound_there_was() {
        let conn = library("older");
        let bass = to_json(&gains("Bass Boost")).unwrap();
        conn.execute_batch(
            "DROP TABLE device_eq_profiles; DELETE FROM app_state WHERE key LIKE 'eq.%';",
        )
        .unwrap();
        conn.execute_batch(include_str!("../../migrations/006_device_eq.sql")).unwrap();
        conn.execute("INSERT INTO app_state (key, value) VALUES ('eq.bands', ?1), ('eq.stereo', '1'), ('eq.stereo_width', '1.4')", [&bass]).unwrap();
        conn.execute("INSERT INTO device_eq_profiles (device_name, bypass, bands) VALUES ('Buds', 1, ?1)", [&bass]).unwrap();
        conn.execute_batch("PRAGMA user_version = 24;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        for of in Sound::ALL {
            let cfg = read_config(&conn, of);
            assert_eq!((cfg.bands, cfg.stereo, cfg.stereo_width), (gains("Bass Boost"), true, 1.4));
            assert_eq!(read_device_profile(&conn, of, "Buds"), Some((true, gains("Bass Boost"), [0.0; 2])));
        }
    }
}
