use crate::audio::eq::{EqState, MAX_GAIN_DB, NUM_BANDS, STEREO_WIDTH_DEFAULT, STEREO_WIDTH_MAX};
use crate::audio::PlayerHandle;
use rusqlite::Connection;
use serde::Serialize;
use std::sync::Mutex;

const KEY_BYPASS: &str = "eq.bypass";
const KEY_BANDS: &str = "eq.bands";
const KEY_STEREO: &str = "eq.stereo";
const KEY_STEREO_WIDTH: &str = "eq.stereo_width";
const KEY_DYNAMIC: &str = "eq.dynamic";
/// The last curve made by hand: choosing "Custom" brings it back.
const KEY_CUSTOM: &str = "eq.custom_bands";
/// While an output with a profile of its own plays: what all others use.
const KEY_GENERAL: &str = "eq.general";

pub const BAND_LABELS: [&str; NUM_BANDS] = ["32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
pub const FLAT: &str = "Flat";
pub const PRESETS: [(&str, [f32; NUM_BANDS]); 10] = [
    (FLAT, [0.0; NUM_BANDS]),
    ("Rock", [4.0, 3.0, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0, 3.0, 3.0]),
    ("Pop", [-1.5, -1.0, 0.0, 2.0, 4.0, 4.0, 2.0, 0.0, -1.0, -1.5]),
    ("Jazz", [3.0, 2.0, 1.0, 2.0, -2.0, -2.0, 0.0, 1.0, 2.0, 3.0]),
    ("Classical", [4.0, 3.0, -1.0, -1.0, -1.0, 0.0, 0.0, 1.0, 3.0, 4.0]),
    ("Electronic", [4.0, 3.5, 1.0, 0.0, -1.0, 1.0, 0.0, 1.0, 3.0, 4.0]),
    ("Bass Boost", [6.0, 5.0, 4.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble Boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0]),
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
}

// ---------------------------------------------------------------------------
// Persistence helpers
// ---------------------------------------------------------------------------

fn read_bypass(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT value FROM app_state WHERE key = ?1",
        [KEY_BYPASS],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .map(|s| s == "1")
    .unwrap_or(false)
}

fn write_bypass(conn: &Connection, bypass: bool) -> Result<(), String> {
    conn.execute(
        "INSERT INTO app_state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [KEY_BYPASS, if bypass { "1" } else { "0" }],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn read_bands(conn: &Connection) -> [f32; NUM_BANDS] {
    conn.query_row(
        "SELECT value FROM app_state WHERE key = ?1",
        [KEY_BANDS],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .and_then(|s| serde_json::from_str::<Vec<f32>>(&s).ok())
    .and_then(|v| {
        if v.len() == NUM_BANDS {
            Some(std::array::from_fn(|i| v[i].clamp(-MAX_GAIN_DB, MAX_GAIN_DB)))
        } else {
            None
        }
    })
    .unwrap_or([0.0f32; NUM_BANDS])
}

fn write_bands(conn: &Connection, bands: &[f32; NUM_BANDS]) -> Result<(), String> {
    let json = serde_json::to_string(bands.as_slice()).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO app_state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [KEY_BANDS, &json],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn read_bool(conn: &Connection, key: &str) -> bool {
    conn.query_row(
        "SELECT value FROM app_state WHERE key = ?1",
        [key],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .map(|s| s == "1")
    .unwrap_or(false)
}

fn write_str(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO app_state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn read_str(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM app_state WHERE key = ?1", [key], |row| row.get(0)).ok()
}

/// Plays with this curve from now on, and keeps it.
fn apply(conn: &Connection, eq_state: &EqState, bypass: bool, bands: &[f32; NUM_BANDS]) -> Result<EqConfig, String> {
    eq_state.set_bypass(bypass);
    for (i, &g) in bands.iter().enumerate() {
        eq_state.set_gain_db(i, g);
    }
    write_bypass(conn, bypass)?;
    write_bands(conn, bands)?;
    let (stereo, stereo_width, dynamic) = read_extras(conn);
    Ok(EqConfig { bypass, bands: *bands, stereo, stereo_width, dynamic })
}

fn read_stereo_width(conn: &Connection) -> f32 {
    conn.query_row(
        "SELECT value FROM app_state WHERE key = ?1",
        [KEY_STEREO_WIDTH],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .and_then(|s| s.parse::<f32>().ok())
    .map(|w| w.clamp(0.0, STEREO_WIDTH_MAX))
    .unwrap_or(STEREO_WIDTH_DEFAULT)
}

/// Reads the stereo/dynamic extras as (stereo_enabled, stereo_width, dynamic_enabled).
fn read_extras(conn: &Connection) -> (bool, f32, bool) {
    (
        read_bool(conn, KEY_STEREO),
        read_stereo_width(conn),
        read_bool(conn, KEY_DYNAMIC),
    )
}

// ---------------------------------------------------------------------------
// Startup restore
// ---------------------------------------------------------------------------

/// Called once at app startup to restore persisted EQ settings into the live EqState.
pub fn restore_eq_state(conn: &Connection, eq_state: &EqState) {
    eq_state.set_bypass(read_bypass(conn));
    let bands = read_bands(conn);
    for (i, &g) in bands.iter().enumerate() {
        eq_state.set_gain_db(i, g);
    }
    let (stereo, width, dynamic) = read_extras(conn);
    eq_state.set_stereo_enabled(stereo);
    eq_state.set_stereo_width(width);
    eq_state.set_dynamic_enabled(dynamic);
}

// ---------------------------------------------------------------------------
// IPC commands
// ---------------------------------------------------------------------------

pub fn get_eq(
    db: &Mutex<Connection>,
) -> Result<EqConfig, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let (stereo, stereo_width, dynamic) = read_extras(&conn);
    Ok(EqConfig {
        bypass: read_bypass(&conn),
        bands: read_bands(&conn),
        stereo,
        stereo_width,
        dynamic,
    })
}

pub fn set_eq_stereo(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    enabled: bool,
    width: f32,
) -> Result<(), String> {
    let clamped = width.clamp(0.0, STEREO_WIDTH_MAX);
    player.eq_state.set_stereo_enabled(enabled);
    player.eq_state.set_stereo_width(clamped);
    let conn = db.lock().map_err(|e| e.to_string())?;
    write_str(&conn, KEY_STEREO, if enabled { "1" } else { "0" })?;
    write_str(&conn, KEY_STEREO_WIDTH, &clamped.to_string())?;
    Ok(())
}

pub fn set_eq_dynamic(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    enabled: bool,
) -> Result<(), String> {
    player.eq_state.set_dynamic_enabled(enabled);
    let conn = db.lock().map_err(|e| e.to_string())?;
    write_str(&conn, KEY_DYNAMIC, if enabled { "1" } else { "0" })?;
    Ok(())
}

pub fn set_eq_band(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    band: usize,
    gain_db: f32,
) -> Result<(), String> {
    if band >= NUM_BANDS {
        return Err(format!("band {band} out of range (0..{NUM_BANDS})"));
    }
    let clamped = gain_db.clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
    player.eq_state.set_gain_db(band, clamped);
    let conn = db.lock().map_err(|e| e.to_string())?;
    let mut bands = read_bands(&conn);
    bands[band] = clamped;
    write_bands(&conn, &bands)?;
    write_str(&conn, KEY_CUSTOM, &serde_json::to_string(&bands).map_err(|e| e.to_string())?)?;
    Ok(())
}

/// The last curve made by hand.
pub fn custom_curve(db: &Mutex<Connection>) -> Option<[f32; NUM_BANDS]> {
    let conn = db.lock().ok()?;
    parse_bands_json(&read_str(&conn, KEY_CUSTOM)?)
}

pub fn set_custom_curve(db: &Mutex<Connection>, player: &PlayerHandle) -> Result<EqConfig, String> {
    let bands = custom_curve(db).ok_or("There is no curve of your own yet.")?;
    let conn = db.lock().map_err(|e| e.to_string())?;
    apply(&conn, &player.eq_state, read_bypass(&conn), &bands)
}

pub fn set_eq_bypass(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    bypass: bool,
) -> Result<(), String> {
    player.eq_state.set_bypass(bypass);
    let conn = db.lock().map_err(|e| e.to_string())?;
    write_bypass(&conn, bypass)?;
    Ok(())
}

pub fn set_eq_preset(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    preset: String,
) -> Result<EqConfig, String> {
    let (_, bands) = PRESETS.iter().find(|(n, _)| *n == preset).ok_or_else(|| format!("unknown preset: {preset}"))?;
    let conn = db.lock().map_err(|e| e.to_string())?;
    apply(&conn, &player.eq_state, read_bypass(&conn), bands)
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
    name: String,
) -> Result<UserPreset, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("preset name must not be empty".into());
    }
    let bands = player.eq_state.get_all_gains();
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
    apply(&conn, &player.eq_state, read_bypass(&conn), &bands)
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

fn read_device_profile(conn: &Connection, device_name: &str) -> Option<(bool, [f32; NUM_BANDS])> {
    conn.query_row(
        "SELECT bypass, bands FROM device_eq_profiles WHERE device_name = ?1",
        [device_name],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
    )
    .ok()
    .and_then(|(bypass_i, bands_json)| {
        parse_bands_json(&bands_json).map(|bands| (bypass_i != 0, bands))
    })
}

fn write_device_profile(
    conn: &Connection,
    device_name: &str,
    bypass: bool,
    bands: &[f32; NUM_BANDS],
) -> Result<(), String> {
    let json = serde_json::to_string(bands.as_slice()).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO device_eq_profiles (device_name, bypass, bands, updated_at)
         VALUES (?1, ?2, ?3, strftime('%s','now'))
         ON CONFLICT(device_name) DO UPDATE
         SET bypass = excluded.bypass, bands = excluded.bands, updated_at = excluded.updated_at",
        rusqlite::params![device_name, bypass as i64, json],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The sound goes to `device_name` now: with the profile it has, or back to what
/// all outputs without one use. `None`: nothing changed.
pub fn follow_device(conn: &Connection, device_name: &str, eq_state: &EqState) -> Option<EqConfig> {
    if let Some((bypass, bands)) = read_device_profile(conn, device_name) {
        keep_general(conn).ok()?;
        return apply(conn, eq_state, bypass, &bands).ok();
    }
    back_to_general(conn, eq_state)
}

/// Before an output gets a sound of its own.
fn keep_general(conn: &Connection) -> Result<(), String> {
    if read_str(conn, KEY_GENERAL).is_some() {
        return Ok(());
    }
    let now = (read_bypass(conn), read_bands(conn));
    write_str(conn, KEY_GENERAL, &serde_json::to_string(&now).map_err(|e| e.to_string())?)
}

fn back_to_general(conn: &Connection, eq_state: &EqState) -> Option<EqConfig> {
    let (bypass, bands) = serde_json::from_str(&read_str(conn, KEY_GENERAL)?).ok()?;
    conn.execute("DELETE FROM app_state WHERE key = ?1", [KEY_GENERAL]).ok()?;
    apply(conn, eq_state, bypass, &bands).ok()
}

/// Does the output that plays now have a profile?
pub fn has_profile(db: &Mutex<Connection>) -> bool {
    let Some(name) = get_current_device_name() else { return false };
    db.lock().is_ok_and(|conn| read_device_profile(&conn, &name).is_some())
}

pub fn get_current_device(db: &Mutex<Connection>) -> Result<DeviceEqProfile, String> {
    let device_name = get_current_device_name().unwrap_or_else(|| "Unknown".to_string());
    let conn = db.lock().map_err(|e| e.to_string())?;
    let (bypass, bands) = read_device_profile(&conn, &device_name)
        .unwrap_or_else(|| (read_bypass(&conn), read_bands(&conn)));
    Ok(DeviceEqProfile { device_name, bypass, bands })
}

pub fn save_device_eq_profile(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
) -> Result<DeviceEqProfile, String> {
    let device_name = get_current_device_name()
        .ok_or_else(|| "no output device detected".to_string())?;
    let bypass = player.eq_state.is_bypass();
    let bands = player.eq_state.get_all_gains();
    let conn = db.lock().map_err(|e| e.to_string())?;
    keep_general(&conn)?;
    write_device_profile(&conn, &device_name, bypass, &bands)?;
    Ok(DeviceEqProfile { device_name, bypass, bands })
}

/// `Some`: it was the one in use, and this is the sound without it.
pub fn delete_device_eq_profile(
    db: &Mutex<Connection>,
    player: &PlayerHandle,
    device_name: String,
) -> Result<Option<EqConfig>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let had = conn
        .execute("DELETE FROM device_eq_profiles WHERE device_name = ?1", rusqlite::params![device_name])
        .map_err(|e| e.to_string())?;
    let in_use = had > 0 && get_current_device_name().as_deref() == Some(device_name.as_str());
    Ok(if in_use { back_to_general(&conn, &player.eq_state) } else { None })
}

pub fn list_device_eq_profiles(db: &Mutex<Connection>) -> Result<Vec<DeviceEqProfile>, String> {
    let conn = db.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT device_name, bypass, bands FROM device_eq_profiles \
             ORDER BY device_name COLLATE NOCASE",
        )
        .map_err(|e| e.to_string())?;
    let mut profiles = Vec::new();
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (device_name, bypass_i, bands_json) = row.map_err(|e| e.to_string())?;
        let bands = parse_bands_json(&bands_json).unwrap_or([0.0f32; NUM_BANDS]);
        profiles.push(DeviceEqProfile { device_name, bypass: bypass_i != 0, bands });
    }
    Ok(profiles)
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
        let eq = EqState::new();
        let (rock, bass) = (gains("Rock"), gains("Bass Boost"));
        apply(&conn, &eq, false, &rock).unwrap();
        assert!(follow_device(&conn, "Speaker", &eq).is_none(), "nothing to change");

        write_device_profile(&conn, "Buds", true, &bass).unwrap();
        let buds = follow_device(&conn, "Buds", &eq).unwrap();
        assert!(buds.bypass && buds.bands == bass && eq.get_all_gains() == bass);
        // Again, and to another one with a profile: the general sound is still known.
        write_device_profile(&conn, "Car", false, &gains("Pop")).unwrap();
        follow_device(&conn, "Buds", &eq).unwrap();
        follow_device(&conn, "Car", &eq).unwrap();

        let speaker = follow_device(&conn, "Speaker", &eq).unwrap();
        assert!(!speaker.bypass && speaker.bands == rock && eq.get_all_gains() == rock);
        assert_eq!(read_bands(&conn), rock);
        assert!(follow_device(&conn, "Speaker", &eq).is_none());
    }
}
