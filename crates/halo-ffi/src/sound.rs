//! The Sound page: equalizer, stereo width, crossfade, one sound per output.

use halo_backend::audio::eq::{MAX_GAIN_DB, STEREO_WIDTH_DEFAULT, STEREO_WIDTH_MAX};
use halo_backend::commands::eq::{self, EqConfig, UserPreset};
use halo_backend::commands::player;
use halo_backend::Backend;

const CROSSFADE_MAX_MS: u32 = 12_000;

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Preset {
    /// The last curve made by hand.
    Custom,
    BuiltIn { name: String },
    Own { id: i64 },
}

#[derive(Debug, uniffi::Record)]
pub struct PresetView {
    pub preset: Preset,
    pub name: String,
}

#[derive(Debug, uniffi::Record)]
pub struct Band {
    /// "1k"
    pub label: String,
    /// "1k Hz"
    pub name: String,
    pub db: f32,
}

/// Something set with a slider.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Dial {
    pub min: f32,
    pub at: f32,
    pub max: f32,
    pub step: f32,
}

#[derive(Debug, uniffi::Record)]
pub struct SoundView {
    pub on: bool,
    pub presets: Vec<PresetView>,
    pub chosen: Option<u32>,
    pub bands: Vec<Band>,
    /// A band goes from minus this to plus this.
    pub max_db: f32,
    pub flat: bool,
    /// The user's preset that is chosen: it can be deleted.
    pub own: Option<OwnPreset>,
    pub dynamic: bool,
    pub width: Dial,
    /// In seconds.
    pub crossfade: Dial,
    /// This output has a sound of its own.
    pub profile: bool,
    /// "Headphones: Bass boost"
    pub output: String,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct OwnPreset {
    pub id: i64,
    /// "Delete “Car”?"
    pub question: String,
}

/// "Bass Boost" → "Bass boost", as everything else on the phone is written.
fn sentence(name: &str) -> String {
    let mut c = name.chars();
    c.next().map(|first| first.to_string() + &c.as_str().to_lowercase()).unwrap_or_default()
}

fn presets(cfg: &EqConfig, own: &[UserPreset], custom: Option<[f32; 10]>) -> (Vec<PresetView>, Option<u32>) {
    let built_in = eq::PRESETS.iter().map(|(n, g)| (PresetView { preset: Preset::BuiltIn { name: (*n).into() }, name: sentence(n) }, *g));
    let own = own.iter().map(|p| (PresetView { preset: Preset::Own { id: p.id }, name: p.name.clone() }, p.bands));
    let mut all: Vec<_> = own.chain(built_in).collect();
    // One's own preset first: it may be the same as a built-in one.
    let chosen = all.iter().position(|(_, g)| eq::same_curve(g, &cfg.bands));
    // "Custom" only where there is something to choose.
    let differs = custom.is_some_and(|c| all.iter().all(|(_, g)| !eq::same_curve(g, &c)));
    let has_custom = chosen.is_none() || differs;
    if has_custom {
        all.insert(0, (PresetView { preset: Preset::Custom, name: "Custom".into() }, cfg.bands));
    }
    let chosen = chosen.map_or(0, |i| i + usize::from(has_custom));
    (all.into_iter().map(|(v, _)| v).collect(), Some(chosen as u32))
}

pub fn view(app: &Backend) -> Result<SoundView, String> {
    let cfg = eq::get_eq(app.db())?;
    let own = eq::list_user_presets(app.db())?;
    let (presets, chosen) = presets(&cfg, &own, eq::custom_curve(app.db()));
    let now = chosen.and_then(|i| presets.get(i as usize)).map(|p| (p.preset.clone(), p.name.clone()));
    let device = eq::get_current_device_name().unwrap_or_else(|| "This phone".into());
    let profile = eq::has_profile(app.db());
    let sound = if cfg.bypass { "equalizer off".into() } else { now.as_ref().map(|(_, n)| n.clone()).unwrap_or_default() };
    Ok(SoundView {
        on: !cfg.bypass,
        bands: eq::BAND_LABELS.iter().zip(cfg.bands).map(|(l, db)| Band { label: (*l).into(), name: format!("{l} Hz"), db }).collect(),
        max_db: MAX_GAIN_DB,
        flat: eq::match_preset(&cfg.bands) == Some(eq::FLAT),
        own: match now {
            Some((Preset::Own { id }, name)) => Some(OwnPreset { id, question: format!("Delete “{name}”?") }),
            _ => None,
        },
        presets,
        chosen,
        dynamic: cfg.dynamic,
        width: Dial { min: 0.0, at: if cfg.stereo { cfg.stereo_width } else { STEREO_WIDTH_DEFAULT }, max: STEREO_WIDTH_MAX, step: 0.1 },
        crossfade: Dial { min: 0.0, at: player::get_crossfade_ms(app.db())? as f32 / 1000.0, max: CROSSFADE_MAX_MS as f32 / 1000.0, step: 0.5 },
        profile,
        output: if profile { format!("{device}: {sound}") } else { format!("{device}: shares the general equalizer") },
    })
}

pub fn choose(preset: Preset, app: &Backend) -> Result<(), String> {
    match preset {
        Preset::Custom => eq::set_custom_curve(app.db(), app.player()),
        Preset::BuiltIn { name } => eq::set_eq_preset(app.db(), app.player(), name),
        Preset::Own { id } => eq::load_user_preset(app.db(), app.player(), id),
    }?;
    keep(app)
}

pub fn turn(on: bool, app: &Backend) -> Result<(), String> {
    eq::set_eq_bypass(app.db(), app.player(), !on)?;
    keep(app)
}

pub fn set_band(band: u32, db: f32, app: &Backend) -> Result<(), String> {
    eq::set_eq_band(app.db(), app.player(), band as usize, db)?;
    keep(app)
}

/// 1 is as recorded: nothing to do then.
pub fn set_width(times: f32, app: &Backend) -> Result<(), String> {
    eq::set_eq_stereo(app.db(), app.player(), (times - STEREO_WIDTH_DEFAULT).abs() > 0.01, times)
}

pub fn save(name: String, app: &Backend) -> Result<(), String> {
    eq::save_user_preset(app.db(), app.player(), name).map(|_| ())
}

pub fn own_output(on: bool, app: &Backend) -> Result<(), String> {
    if on {
        return eq::save_device_eq_profile(app.db(), app.player()).map(|_| ());
    }
    let Some(name) = eq::get_current_device_name() else { return Ok(()) };
    eq::delete_device_eq_profile(app.db(), app.player(), name).map(|_| ())
}

/// An output with a sound of its own remembers each change.
fn keep(app: &Backend) -> Result<(), String> {
    if eq::has_profile(app.db()) {
        eq::save_device_eq_profile(app.db(), app.player())?;
    }
    Ok(())
}

/// "+4", "−1.5", "0"
#[uniffi::export]
pub fn decibels(db: f32) -> String {
    let n = trimmed(db.abs());
    match n.as_str() {
        "0" => n,
        _ if db > 0.0 => format!("+{n}"),
        _ => format!("−{n}"),
    }
}

/// "1.4×"
#[uniffi::export]
pub fn width_text(times: f32) -> String {
    format!("{times:.1}×")
}

/// "4 s"
#[uniffi::export]
pub fn crossfade_text(seconds: f32) -> String {
    if seconds < 0.05 { "Off".into() } else { format!("{} s", trimmed(seconds)) }
}

fn trimmed(n: f32) -> String {
    let n = format!("{n:.1}");
    n.strip_suffix(".0").map(str::to_owned).unwrap_or(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(bands: [f32; 10]) -> EqConfig {
        EqConfig { bypass: false, bands, stereo: false, stereo_width: 1.0, dynamic: false }
    }

    fn chosen(bands: [f32; 10], own: &[UserPreset], custom: Option<[f32; 10]>) -> (String, usize) {
        let (all, at) = presets(&cfg(bands), own, custom);
        (all[at.unwrap() as usize].name.clone(), all.len())
    }

    #[test]
    fn the_chosen_preset() {
        let mut mine = [0.0; 10];
        mine[2] = 5.0;
        assert_eq!(chosen([0.0; 10], &[], None), ("Flat".into(), 10));
        assert_eq!(chosen(eq::PRESETS[6].1, &[], None), ("Bass boost".into(), 10));
        assert_eq!(chosen(mine, &[], Some(mine)), ("Custom".into(), 11));
        // Another one is chosen: the own curve can be had back.
        assert_eq!(chosen([0.0; 10], &[], Some(mine)), ("Flat".into(), 11));
        // Saved: "Custom" would be the same again.
        let car = [UserPreset { id: 7, name: "Car".into(), bands: mine }];
        assert_eq!(chosen(mine, &car, Some(mine)), ("Car".into(), 11));
        assert_eq!(chosen([0.0; 10], &car, Some(mine)), ("Flat".into(), 11));
    }

    #[test]
    fn numbers_as_text() {
        assert_eq!([4.0, -1.5, 0.0, -0.02].map(decibels), ["+4", "−1.5", "0", "0"]);
        assert_eq!([0.0, 0.5, 4.0].map(crossfade_text), ["Off", "0.5 s", "4 s"]);
        assert_eq!(width_text(1.4), "1.4×");
    }
}
