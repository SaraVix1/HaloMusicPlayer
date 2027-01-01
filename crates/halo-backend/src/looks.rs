//! How Halo looks: the colour picked from a cover (both apps), and on the
//! phone the two looks, which one a phone gets, and every colour they use.

use std::sync::Mutex;

use image::RgbaImage;
use rusqlite::Connection;

use crate::commands::ui;

// ── The colour of a cover ────────────────────────────────────────────────────

/// Hue buckets (15° each).
const BINS: usize = 24;
/// Pixels duller / darker than this don't count as "colour".
const MIN_SAT: f32 = 0.25;
const MIN_VAL: f32 = 0.20;
/// Fraction of the image (by vividness weight) the winning hue must cover;
/// below it the cover is treated as grey / black-and-white.
const MIN_SHARE: f32 = 0.03;

/// The dominant vivid hue of `img` (sRGB, 0–1): pixels are bucketed by hue
/// and weighted by saturation × value, so a small bright patch can beat a
/// large dull area; the winner is the weighted mean colour of its bucket.
pub fn vivid(img: &RgbaImage) -> Option<[f32; 3]> {
    let mut weight = [0f32; BINS];
    let mut sum = [[0f32; 3]; BINS];
    let mut n = 0usize;
    for p in img.pixels() {
        let [r, g, b, alpha] = p.0;
        if alpha < 128 {
            continue;
        }
        n += 1;
        let c = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
        let max = c[0].max(c[1]).max(c[2]);
        let min = c[0].min(c[1]).min(c[2]);
        let s = if max > 0.0 { (max - min) / max } else { 0.0 };
        if s < MIN_SAT || max < MIN_VAL {
            continue;
        }
        let bin = ((hue(c, max, max - min) / 360.0 * BINS as f32) as usize).min(BINS - 1);
        let w = s * max;
        weight[bin] += w;
        for i in 0..3 {
            sum[bin][i] += c[i] * w;
        }
    }
    if n == 0 {
        return None;
    }
    // Neighbouring bins count towards a hue (a gradient across a bucket
    // edge shouldn't split its vote).
    let score = |i: usize| weight[i] + 0.5 * (weight[(i + BINS - 1) % BINS] + weight[(i + 1) % BINS]);
    let best = (0..BINS).max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
    if weight[best] <= 0.0 || score(best) / (n as f32) < MIN_SHARE {
        return None;
    }
    Some(sum[best].map(|v| v / weight[best]))
}

fn hue([r, g, b]: [f32; 3], max: f32, d: f32) -> f32 {
    60.0 * if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    }
}

/// The last cover and its colour: the player asks again on every change.
static LAST: Mutex<Option<(String, Option<u32>)>> = Mutex::new(None);

fn cover_color(path: &str) -> Option<u32> {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, c)) = last.as_ref().filter(|(p, _)| p == path) {
        return *c;
    }
    let c = image::open(path).ok().and_then(|img| vivid(&img.thumbnail(64, 64).into_rgba8())).map(pack);
    *last = Some((path.to_string(), c));
    c
}

// ── Colours by lightness ─────────────────────────────────────────────────────

fn pack(c: [f32; 3]) -> u32 {
    c.iter().fold(0xff, |all, v| all << 8 | (v.clamp(0.0, 1.0) * 255.0).round() as u32)
}

fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn gamma(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Chroma and hue (radians) in OKLCH.
fn chroma_hue(c: u32) -> (f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|s| linear((c >> s & 0xff) as f32 / 255.0));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let b = 0.025_904_04 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    (a.hypot(b), b.atan2(a))
}

/// OKLCH to linear RGB (may leave the 0–1 range).
fn rgb(l: f32, chroma: f32, hue: f32) -> [f32; 3] {
    let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_38 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
}

/// The colour of this hue whose lightness is `tone` (CIE L*, 0–100): two
/// colours 50 tones apart are always readable on each other. As much of
/// `chroma` as the screen can show.
fn tone(tone: f32, chroma: f32, hue: f32) -> u32 {
    let want = if tone > 8.0 { ((tone + 16.0) / 116.0).powi(3) } else { tone / 903.3 };
    let mut chroma = chroma;
    loop {
        let (mut lo, mut hi) = (0f32, 1f32);
        for _ in 0..20 {
            let mid = (lo + hi) / 2.0;
            let [r, g, b] = rgb(mid, chroma, hue);
            if 0.2126 * r + 0.7152 * g + 0.0722 * b < want { lo = mid } else { hi = mid }
        }
        let c = rgb((lo + hi) / 2.0, chroma, hue);
        if chroma < 0.002 || c.iter().all(|v| (-0.002..=1.002).contains(v)) {
            return pack(c.map(|v| gamma(v.clamp(0.0, 1.0))));
        }
        chroma *= 0.94;
    }
}

// ── The phone's two looks ────────────────────────────────────────────────────

/// Halo's own accent (the icon's blue).
const HALO_BLUE: u32 = 0xff3d9bde;

const LOOK: &str = "ui.look";
const THEME: &str = "ui.theme";
const FROM_COVER: &str = "ui.accent_from_art";
const FROM_WALLPAPER: &str = "ui.colors_from_wallpaper";
const PURE_BLACK: &str = "ui.pure_black";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Automatic,
    Material,
    Modern,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Switch {
    CoverColors,
    WallpaperColors,
    PureBlack,
}

/// What Android says about the phone.
#[derive(Clone, Debug)]
pub struct Phone {
    pub maker: String,
    pub dark: bool,
    /// The colour Android took from the wallpaper.
    pub wallpaper: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub material: bool,
    pub dark: bool,
    pub pick: Pick,
    pub mode: Mode,
    /// Why this look, for Settings.
    pub why: String,
    pub cover_colors: bool,
    pub wallpaper_colors: bool,
    pub pure_black: bool,
    pub colors: Colors,
}

/// `0xAARRGGBB`. "on" is for text and icons on the colour before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub back: u32,
    pub on_back: u32,
    /// Quiet text on `back`, `card` and `high`.
    pub quiet: u32,
    pub card: u32,
    pub high: u32,
    pub main: u32,
    pub on_main: u32,
    /// The playing song, resume cards.
    pub soft: u32,
    pub on_soft: u32,
    /// Second buttons, chosen things.
    pub second: u32,
    pub on_second: u32,
    pub third: u32,
    pub on_third: u32,
    pub track: u32,
    pub line: u32,
    pub error: u32,
    pub on_error: u32,
}

/// Makers whose phones run Android much as Google made it.
const STOCK: [&str; 8] = ["google", "motorola", "nokia", "hmd", "sony", "fairphone", "android", "lenovo"];

fn is_stock(maker: &str) -> bool {
    let maker = maker.trim().to_lowercase();
    STOCK.iter().any(|m| maker.starts_with(m))
}

/// The look for this phone, with the colours of the song's `cover`.
pub fn look(phone: &Phone, cover: Option<&str>, db: &Mutex<Connection>) -> Result<Look, String> {
    let read = |key: &str| ui::get_pref(key.into(), db);
    let pick = match read(LOOK)?.as_deref() {
        Some("material") => Pick::Material,
        Some("modern") => Pick::Modern,
        _ => Pick::Automatic,
    };
    let mode = match read(THEME)?.as_deref() {
        Some("light") => Mode::Light,
        Some("dark") => Mode::Dark,
        _ => Mode::System,
    };
    let stock = is_stock(&phone.maker);
    let material = match pick {
        Pick::Automatic => stock,
        other => other == Pick::Material,
    };
    let dark = match mode {
        Mode::System => phone.dark,
        other => other == Mode::Dark,
    };
    let cover_colors = read(FROM_COVER)?.as_deref() != Some("false");
    let wallpaper_colors = read(FROM_WALLPAPER)?.as_deref() != Some("false");
    let pure_black = read(PURE_BLACK)?.as_deref() == Some("true");

    let from_cover = cover.filter(|_| cover_colors).and_then(cover_color);
    let from_wallpaper = phone.wallpaper.filter(|_| material && wallpaper_colors);
    let seed = from_cover.or(from_wallpaper).unwrap_or(HALO_BLUE);
    let colors = if material { material_colors(seed, dark) } else { modern_colors(seed, dark, pure_black) };
    Ok(Look { material, dark, pick, mode, why: why(pick, stock, &phone.maker), cover_colors, wallpaper_colors, pure_black, colors })
}

fn why(pick: Pick, stock: bool, maker: &str) -> String {
    let maker = maker.trim();
    match pick {
        Pick::Automatic if stock => "Automatic picked Material 3 because this phone runs stock Android. Pick a look yourself to keep it.".into(),
        Pick::Automatic if maker.is_empty() || maker.eq_ignore_ascii_case("unknown") => "Automatic picked Modern for this phone. Pick a look yourself to keep it.".into(),
        Pick::Automatic => {
            let mut letters = maker.chars();
            let name: String = letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect();
            format!("Automatic picked Modern for this {name} phone. Pick a look yourself to keep it.")
        }
        _ => "You picked this look. Turn on Automatic to let Halo choose.".into(),
    }
}

pub fn set_pick(pick: Pick, db: &Mutex<Connection>) -> Result<(), String> {
    let value = match pick {
        Pick::Automatic => "automatic",
        Pick::Material => "material",
        Pick::Modern => "modern",
    };
    ui::set_pref(LOOK.into(), value.into(), db)
}

pub fn set_mode(mode: Mode, db: &Mutex<Connection>) -> Result<(), String> {
    let value = match mode {
        Mode::System => "system",
        Mode::Light => "light",
        Mode::Dark => "dark",
    };
    ui::set_pref(THEME.into(), value.into(), db)
}

pub fn set_switch(switch: Switch, on: bool, db: &Mutex<Connection>) -> Result<(), String> {
    let key = match switch {
        Switch::CoverColors => FROM_COVER,
        Switch::WallpaperColors => FROM_WALLPAPER,
        Switch::PureBlack => PURE_BLACK,
    };
    ui::set_pref(key.into(), on.to_string(), db)
}

/// The tones Material 3 gives each role.
fn material_colors(seed: u32, dark: bool) -> Colors {
    let (chroma, hue) = chroma_hue(seed);
    // A grey seed stays grey.
    let vivid = (chroma / 0.05).min(1.0);
    let main = |t| tone(t, 0.105 * vivid, hue);
    let second = |t| tone(t, 0.035 * vivid, hue);
    let third = |t| tone(t, 0.065 * vivid, hue + 60f32.to_radians());
    let plain = |t| tone(t, 0.008 * vivid, hue);
    let quiet = |t| tone(t, 0.015 * vivid, hue);
    let pick = |on_dark: u32, on_light: u32| if dark { on_dark } else { on_light };
    Colors {
        back: pick(plain(6.0), plain(98.0)),
        on_back: pick(plain(90.0), plain(10.0)),
        quiet: pick(quiet(80.0), quiet(30.0)),
        card: pick(plain(12.0), plain(93.0)),
        high: pick(plain(17.0), plain(89.0)),
        main: pick(main(80.0), main(40.0)),
        on_main: pick(main(20.0), main(100.0)),
        soft: pick(main(30.0), main(90.0)),
        on_soft: pick(main(90.0), main(25.0)),
        second: pick(second(30.0), second(89.0)),
        on_second: pick(second(90.0), second(25.0)),
        third: pick(third(30.0), third(90.0)),
        on_third: pick(third(90.0), third(25.0)),
        track: pick(second(30.0), second(85.0)),
        line: pick(quiet(30.0), quiet(80.0)),
        error: pick(0xffffb4ab, 0xffba1a1a),
        on_error: pick(0xff690005, 0xffffffff),
    }
}

/// Halo's own look: greys without a tint, and one accent.
fn modern_colors(seed: u32, dark: bool, pure_black: bool) -> Colors {
    let (chroma, hue) = chroma_hue(seed);
    let accent = |t, most: f32| tone(t, chroma.min(most), hue);
    if dark {
        Colors {
            back: if pure_black { 0xff000000 } else { 0xff0a0a0a },
            on_back: 0xfffafafa,
            quiet: 0xffa1a1a1,
            card: 0xff171717,
            high: 0xff262626,
            main: accent(76.0, 0.15),
            on_main: accent(12.0, 0.04),
            soft: accent(20.0, 0.04),
            on_soft: accent(88.0, 0.07),
            second: 0xff262626,
            on_second: 0xfffafafa,
            third: 0xff171717,
            on_third: 0xfffafafa,
            track: 0xff333333,
            line: 0xff2a2a2a,
            error: 0xffff6467,
            on_error: 0xff0a0a0a,
        }
    } else {
        Colors {
            back: 0xffffffff,
            on_back: 0xff0a0a0a,
            quiet: 0xff636363,
            card: 0xfff5f5f5,
            high: 0xffe8e8e8,
            main: accent(43.0, 0.15),
            on_main: 0xffffffff,
            soft: accent(94.0, 0.03),
            on_soft: accent(28.0, 0.08),
            second: 0xffececec,
            on_second: 0xff171717,
            third: 0xfff5f5f5,
            on_third: 0xff0a0a0a,
            track: 0xffd9d9d9,
            line: 0xffe5e5e5,
            error: 0xffc10007,
            on_error: 0xffffffff,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance of `0xAARRGGBB`.
    fn luminance(c: u32) -> f32 {
        let part = |shift: u32| linear((c >> shift & 0xff) as f32 / 255.0);
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn db() -> Mutex<Connection> {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        Mutex::new(conn)
    }

    fn phone(maker: &str) -> Phone {
        Phone { maker: maker.into(), dark: true, wallpaper: None }
    }

    #[test]
    fn stock_phones_get_material() {
        let db = db();
        for maker in ["Google", "motorola", "HMD Global", "Sony"] {
            assert!(look(&phone(maker), None, &db).unwrap().material, "{maker}");
        }
        for maker in ["samsung", "Xiaomi", "OnePlus", "OPPO", "vivo", ""] {
            assert!(!look(&phone(maker), None, &db).unwrap().material, "{maker}");
        }
        assert!(look(&phone("samsung"), None, &db).unwrap().why.contains("this Samsung phone"));
    }

    #[test]
    fn choices_are_kept() {
        let db = db();
        let now = || look(&phone("samsung"), None, &db).unwrap();
        assert_eq!((now().pick, now().mode, now().dark), (Pick::Automatic, Mode::System, true));
        assert!(now().cover_colors && now().wallpaper_colors && !now().pure_black);
        set_pick(Pick::Material, &db).unwrap();
        set_mode(Mode::Light, &db).unwrap();
        set_switch(Switch::CoverColors, false, &db).unwrap();
        assert!(now().material && !now().dark && !now().cover_colors);
        set_pick(Pick::Modern, &db).unwrap();
        set_mode(Mode::Dark, &db).unwrap();
        set_switch(Switch::PureBlack, true, &db).unwrap();
        assert_eq!(now().colors.back, 0xff000000);
        set_pick(Pick::Automatic, &db).unwrap();
        assert!(!now().material);
    }

    #[test]
    fn tones_keep_lightness_and_hue() {
        for t in [10.0, 40.0, 80.0, 95.0] {
            let c = tone(t, 0.1, 1.0);
            let l = 116.0 * luminance(c).cbrt() - 16.0;
            assert!((l - t).abs() < 1.0, "{t}: {l}");
        }
        let (_, before) = chroma_hue(HALO_BLUE);
        let (_, after) = chroma_hue(tone(70.0, 0.12, before));
        assert!((before - after).abs() < 0.05, "{before} {after}");
    }

    /// WCAG AA: 4.5 for text, whatever colour a cover or wallpaper brings.
    #[test]
    fn every_text_can_be_read() {
        let mut bad = vec![];
        let seeds = (0..72).flat_map(|i| [0.0, 0.03, 0.1, 0.3].map(|c| tone(60.0, c, (i as f32 * 5.0).to_radians())));
        for seed in seeds {
            let looks = [
                ("material light", material_colors(seed, false)),
                ("material dark", material_colors(seed, true)),
                ("modern light", modern_colors(seed, false, false)),
                ("modern dark", modern_colors(seed, true, false)),
                ("modern black", modern_colors(seed, true, true)),
            ];
            for (look, c) in looks {
                let pairs = [
                    ("text on page", c.on_back, c.back),
                    ("text on card", c.on_back, c.card),
                    ("text on high", c.on_back, c.high),
                    ("quiet on page", c.quiet, c.back),
                    ("quiet on card", c.quiet, c.card),
                    ("quiet on high", c.quiet, c.high),
                    ("quiet on second", c.quiet, c.second),
                    ("quiet on soft", c.quiet, c.soft),
                    ("text on second", c.on_back, c.second),
                    ("accent on page", c.main, c.back),
                    ("accent on card", c.main, c.card),
                    ("button", c.on_main, c.main),
                    ("soft", c.on_soft, c.soft),
                    ("second", c.on_second, c.second),
                    ("third", c.on_third, c.third),
                    ("error on page", c.error, c.back),
                    ("error on card", c.error, c.card),
                    ("error button", c.on_error, c.error),
                    ("message", c.back, c.on_back),
                ];
                for (what, text, under) in pairs {
                    let r = contrast(text, under);
                    if r < 4.5 {
                        bad.push(format!("{look}, {what}: {r:.2} ({text:08x} on {under:08x})"));
                    }
                }
            }
        }
        bad.sort();
        bad.dedup_by_key(|b| b.split(':').next().unwrap().to_string());
        assert!(bad.is_empty(), "{bad:#?}");
    }
}
