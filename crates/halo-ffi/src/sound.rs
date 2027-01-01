//! The Sound page: bass and treble (music) or voice clarity (audiobooks) first,
//! then the equalizer, stereo width, crossfade, one sound per output. Halo
//! Music's sets the music, Halo Books' the audiobooks.

use halo_backend::audio::eq::{Clarity, Sound, MAX_GAIN_DB, MAX_TONE_DB, STEREO_WIDTH_DEFAULT, STEREO_WIDTH_MAX};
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

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Tone {
    pub bass: Dial,
    pub treble: Dial,
}

/// One of a few.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct OneOf {
    pub names: Vec<String>,
    pub chosen: u32,
}

#[derive(Debug, uniffi::Record)]
pub struct SoundView {
    /// In dB. `None` for books.
    pub tone: Option<Tone>,
    /// `None` for music.
    pub clarity: Option<OneOf>,
    /// Something is set: the original sounds different.
    pub changed: bool,
    /// The equalizer.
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
    /// In seconds. `None` for books: their files follow each other.
    pub crossfade: Option<Dial>,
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

/// Which equalizer the app that asks means.
pub fn of(books: bool) -> Sound {
    if books { Sound::Book } else { Sound::Music }
}

pub fn view(of: Sound, app: &Backend) -> Result<SoundView, String> {
    let cfg = eq::get_eq(app.db(), of)?;
    let own = eq::list_user_presets(app.db())?;
    let (presets, chosen) = presets(&cfg, &own, eq::custom_curve(app.db(), of));
    let now = chosen.and_then(|i| presets.get(i as usize)).map(|p| (p.preset.clone(), p.name.clone()));
    let device = eq::get_current_device_name().unwrap_or_else(|| "This phone".into());
    let profile = eq::has_profile(app.db(), of);
    let sound = if cfg.bypass { "equalizer off".into() } else { now.as_ref().map(|(_, n)| n.clone()).unwrap_or_default() };
    let tone = |at| Dial { min: -MAX_TONE_DB, at, max: MAX_TONE_DB, step: 1.0 };
    Ok(SoundView {
        tone: (of == Sound::Music).then(|| Tone { bass: tone(cfg.tone[0]), treble: tone(cfg.tone[1]) }),
        clarity: (of == Sound::Book).then(|| OneOf { names: Clarity::ALL.map(|c| c.name().into()).into(), chosen: cfg.clarity as u32 }),
        changed: cfg.changes(),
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
        crossfade: match of {
            Sound::Music => Some(Dial { min: 0.0, at: player::get_crossfade_ms(app.db())? as f32 / 1000.0, max: CROSSFADE_MAX_MS as f32 / 1000.0, step: 0.5 }),
            Sound::Book => None,
        },
        profile,
        output: if profile { format!("{device}: {sound}") } else { format!("{device}: shares the general sound") },
    })
}

pub fn choose(of: Sound, preset: Preset, app: &Backend) -> Result<(), String> {
    match preset {
        Preset::Custom => eq::set_custom_curve(app.db(), app.player(), of),
        Preset::BuiltIn { name } => eq::set_eq_preset(app.db(), app.player(), of, name),
        Preset::Own { id } => eq::load_user_preset(app.db(), app.player(), of, id),
    }?;
    keep(of, app)
}

pub fn turn(of: Sound, on: bool, app: &Backend) -> Result<(), String> {
    eq::set_eq_bypass(app.db(), app.player(), of, !on)?;
    keep(of, app)
}

pub fn set_band(of: Sound, band: u32, db: f32, app: &Backend) -> Result<(), String> {
    eq::set_eq_band(app.db(), app.player(), of, band as usize, db)?;
    keep(of, app)
}

/// `None` leaves it as it is.
pub fn set_tone(bass: Option<f32>, treble: Option<f32>, app: &Backend) -> Result<(), String> {
    let now = eq::get_eq(app.db(), Sound::Music)?.tone;
    eq::set_eq_tone(app.db(), app.player(), Sound::Music, [bass.unwrap_or(now[0]), treble.unwrap_or(now[1])])?;
    keep(Sound::Music, app)
}

pub fn set_clarity(choice: u32, app: &Backend) -> Result<(), String> {
    let clarity = Clarity::ALL.get(choice as usize).copied().unwrap_or_default();
    eq::set_eq_clarity(app.db(), app.player(), Sound::Book, clarity)
}

/// 1 is as recorded: nothing to do then.
pub fn set_width(of: Sound, times: f32, app: &Backend) -> Result<(), String> {
    eq::set_eq_stereo(app.db(), app.player(), of, (times - STEREO_WIDTH_DEFAULT).abs() > 0.01, times)
}

pub fn save(of: Sound, name: String, app: &Backend) -> Result<(), String> {
    eq::save_user_preset(app.db(), app.player(), of, name).map(|_| ())
}

pub fn own_output(of: Sound, on: bool, app: &Backend) -> Result<(), String> {
    if on {
        return eq::save_device_eq_profile(app.db(), app.player(), of).map(|_| ());
    }
    let Some(name) = eq::get_current_device_name() else { return Ok(()) };
    eq::delete_device_eq_profile(app.db(), app.player(), of, name).map(|_| ())
}

fn keep(of: Sound, app: &Backend) -> Result<(), String> {
    eq::keep_profile(app.db(), app.player(), of)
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
        EqConfig { bypass: false, bands, stereo: false, stereo_width: 1.0, dynamic: false, tone: [0.0; 2], clarity: Clarity::Off }
    }

    fn chosen(bands: [f32; 10], own: &[UserPreset], custom: Option<[f32; 10]>) -> (String, usize) {
        let (all, at) = presets(&cfg(bands), own, custom);
        (all[at.unwrap() as usize].name.clone(), all.len())
    }

    #[test]
    fn the_chosen_preset() {
        let mut mine = [0.0; 10];
        mine[2] = 5.0;
        assert_eq!(chosen([0.0; 10], &[], None), ("Flat".into(), 11));
        assert_eq!(chosen(eq::PRESETS[6].1, &[], None), ("Bass boost".into(), 11));
        assert_eq!(chosen(mine, &[], Some(mine)), ("Custom".into(), 12));
        // Another one is chosen: the own curve can be had back.
        assert_eq!(chosen([0.0; 10], &[], Some(mine)), ("Flat".into(), 12));
        // Saved: "Custom" would be the same again.
        let car = [UserPreset { id: 7, name: "Car".into(), bands: mine }];
        assert_eq!(chosen(mine, &car, Some(mine)), ("Car".into(), 12));
        assert_eq!(chosen([0.0; 10], &car, Some(mine)), ("Flat".into(), 12));
    }

    #[test]
    fn numbers_as_text() {
        assert_eq!([4.0, -1.5, 0.0, -0.02].map(decibels), ["+4", "−1.5", "0", "0"]);
        assert_eq!([0.0, 0.5, 4.0].map(crossfade_text), ["Off", "0.5 s", "4 s"]);
        assert_eq!(width_text(1.4), "1.4×");
    }
}
