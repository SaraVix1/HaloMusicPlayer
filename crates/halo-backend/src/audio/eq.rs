use rodio::{source::SeekError, Source};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::stretch::SpeedSource;

pub const NUM_BANDS: usize = 10;

/// Center frequencies in Hz for the 10 graphic EQ bands.
pub const BAND_FREQS: [f32; NUM_BANDS] =
    [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

/// Q factor (~1 octave bandwidth) applied to every peaking band.
const BAND_Q: f32 = 1.41;

pub const MAX_GAIN_DB: f32 = 12.0;

/// Bass and treble go from minus this to plus this.
pub const MAX_TONE_DB: f32 = 10.0;

/// Makes speech easier to follow: less rumble and boom, more of what tells the
/// consonants apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub enum Clarity {
    #[default]
    Off,
    Normal,
    Strong,
}

impl Clarity {
    pub const ALL: [Clarity; 3] = [Clarity::Off, Clarity::Normal, Clarity::Strong];

    pub fn name(self) -> &'static str {
        match self {
            Clarity::Off => "Off",
            Clarity::Normal => "Normal",
            Clarity::Strong => "Strong",
        }
    }

    /// What its three filters (the last of `FILTERS`) do, in dB.
    fn gains(self) -> [f32; 3] {
        match self {
            Clarity::Off => [0.0; 3],
            Clarity::Normal => [-6.0, -2.0, 4.0],
            Clarity::Strong => [-12.0, -4.0, 7.0],
        }
    }
}

// ---------------------------------------------------------------------------
// Shared EQ state — written by IPC commands, read by the audio thread.
// ---------------------------------------------------------------------------

/// Neutral stereo width (no change). Values >1 widen, <1 narrow, 0 = mono.
pub const STEREO_WIDTH_DEFAULT: f32 = 1.0;
pub const STEREO_WIDTH_MAX: f32 = 3.0;

/// Gain values are stored as raw f32 bits in AtomicU32 so the audio thread
/// can read them without taking a lock on every sample.
pub struct EqState {
    pub bypass: AtomicBool,
    pub gains_db: [AtomicU32; NUM_BANDS],
    /// Stereo expander (mid/side widening) toggle and width factor.
    pub stereo_enabled: AtomicBool,
    pub stereo_width: AtomicU32,
    /// Dynamic EQ: scales the EQ effect by the signal level so boosts/cuts
    /// apply more during quiet passages and ease off when the music is loud.
    pub dynamic_enabled: AtomicBool,
    /// Bass and treble, also while the equalizer is off.
    tone_db: [AtomicU32; 2],
    clarity: AtomicU8,
    /// For a moment as recorded, with nothing of all this.
    compare: AtomicBool,
}

/// Music and audiobooks sound different: each has an equalizer of its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Sound {
    #[default]
    Music,
    Book,
}

impl Sound {
    pub const ALL: [Sound; 2] = [Sound::Music, Sound::Book];
}

/// Both equalizers, always as set. A file takes its own when it is loaded, so
/// what fades out under it keeps the sound it had.
#[derive(Default)]
pub struct Sounds {
    music: Arc<EqState>,
    book: Arc<EqState>,
}

impl Sounds {
    pub fn of(&self, sound: Sound) -> &Arc<EqState> {
        match sound {
            Sound::Music => &self.music,
            Sound::Book => &self.book,
        }
    }
}

impl Default for EqState {
    fn default() -> Self {
        Self::new()
    }
}

impl EqState {
    pub fn new() -> Self {
        Self {
            bypass: AtomicBool::new(false),
            gains_db: std::array::from_fn(|_| AtomicU32::new(0f32.to_bits())),
            stereo_enabled: AtomicBool::new(false),
            stereo_width: AtomicU32::new(STEREO_WIDTH_DEFAULT.to_bits()),
            dynamic_enabled: AtomicBool::new(false),
            tone_db: Default::default(),
            clarity: AtomicU8::new(0),
            compare: AtomicBool::new(false),
        }
    }

    /// Bass and treble.
    pub fn tone(&self) -> [f32; 2] {
        [0, 1].map(|i| f32::from_bits(self.tone_db[i].load(Ordering::Relaxed)))
    }

    pub fn set_tone(&self, tone: [f32; 2]) {
        for (at, db) in self.tone_db.iter().zip(tone) {
            at.store(db.clamp(-MAX_TONE_DB, MAX_TONE_DB).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn clarity(&self) -> Clarity {
        Clarity::ALL.get(self.clarity.load(Ordering::Relaxed) as usize).copied().unwrap_or_default()
    }

    pub fn set_clarity(&self, clarity: Clarity) {
        self.clarity.store(clarity as u8, Ordering::Relaxed);
    }

    pub fn set_compare(&self, on: bool) {
        self.compare.store(on, Ordering::Relaxed);
    }

    /// What each of `FILTERS` should do now.
    fn wanted(&self) -> [f32; FILTERS.len()] {
        let mut db = [0.0; FILTERS.len()];
        if self.compare.load(Ordering::Relaxed) {
            return db;
        }
        if !self.is_bypass() {
            db[..NUM_BANDS].copy_from_slice(&self.get_all_gains());
        }
        db[NUM_BANDS..][..2].copy_from_slice(&self.tone());
        db[NUM_BANDS + 2..].copy_from_slice(&self.clarity().gains());
        db
    }

    fn wanted_width(&self) -> f32 {
        if self.is_stereo_enabled() && !self.compare.load(Ordering::Relaxed) { self.get_stereo_width() } else { STEREO_WIDTH_DEFAULT }
    }

    pub fn get_gain_db(&self, band: usize) -> f32 {
        f32::from_bits(self.gains_db[band].load(Ordering::Relaxed))
    }

    pub fn set_gain_db(&self, band: usize, gain_db: f32) {
        let clamped = gain_db.clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
        self.gains_db[band].store(clamped.to_bits(), Ordering::Relaxed);
    }

    pub fn get_all_gains(&self) -> [f32; NUM_BANDS] {
        std::array::from_fn(|i| self.get_gain_db(i))
    }

    pub fn is_bypass(&self) -> bool {
        self.bypass.load(Ordering::Relaxed)
    }

    pub fn set_bypass(&self, bypass: bool) {
        self.bypass.store(bypass, Ordering::Relaxed);
    }

    pub fn is_stereo_enabled(&self) -> bool {
        self.stereo_enabled.load(Ordering::Relaxed)
    }

    pub fn set_stereo_enabled(&self, enabled: bool) {
        self.stereo_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn get_stereo_width(&self) -> f32 {
        f32::from_bits(self.stereo_width.load(Ordering::Relaxed))
    }

    pub fn set_stereo_width(&self, width: f32) {
        let clamped = width.clamp(0.0, STEREO_WIDTH_MAX);
        self.stereo_width.store(clamped.to_bits(), Ordering::Relaxed);
    }

    pub fn is_dynamic_enabled(&self) -> bool {
        self.dynamic_enabled.load(Ordering::Relaxed)
    }

    pub fn set_dynamic_enabled(&self, enabled: bool) {
        self.dynamic_enabled.store(enabled, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------------------
// Filters — Audio EQ Cookbook (Robert Bristow-Johnson)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Kind {
    Peak,
    LowShelf,
    HighShelf,
}

const fn band(i: usize) -> (Kind, f32, f32) {
    (Kind::Peak, BAND_FREQS[i], BAND_Q)
}

/// A shelf without a bump.
const SHELF_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Everything that shapes the sound, one after the other: the ten bands, bass
/// and treble, voice clarity (rumble, boom, consonants). At 0 dB each does nothing.
const FILTERS: [(Kind, f32, f32); NUM_BANDS + 5] = [
    band(0), band(1), band(2), band(3), band(4), band(5), band(6), band(7), band(8), band(9),
    (Kind::LowShelf, 110.0, SHELF_Q),
    (Kind::HighShelf, 6500.0, SHELF_Q),
    (Kind::LowShelf, 90.0, SHELF_Q),
    (Kind::Peak, 250.0, 0.9),
    (Kind::Peak, 3000.0, 0.7),
];

/// In `f64`: in `f32` a filter for low notes adds a noise of its own.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Biquad {
    fn new((kind, hz, q): (Kind, f32, f32), gain_db: f32, sample_rate: f32) -> Self {
        let a = 10f64.powf(gain_db as f64 / 40.0);
        // (Half the rate is as high as it goes.)
        let w0 = std::f64::consts::TAU * (hz as f64 / sample_rate as f64).min(0.49);
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q as f64);
        let root = 2.0 * a.sqrt() * alpha;
        let ([b0, b1, b2], [a0, a1, a2]) = match kind {
            Kind::Peak => ([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a]),
            Kind::LowShelf => (
                [a * ((a + 1.0) - (a - 1.0) * cos + root), 2.0 * a * ((a - 1.0) - (a + 1.0) * cos), a * ((a + 1.0) - (a - 1.0) * cos - root)],
                [(a + 1.0) + (a - 1.0) * cos + root, -2.0 * ((a - 1.0) + (a + 1.0) * cos), (a + 1.0) + (a - 1.0) * cos - root],
            ),
            Kind::HighShelf => (
                [a * ((a + 1.0) + (a - 1.0) * cos + root), -2.0 * a * ((a - 1.0) + (a + 1.0) * cos), a * ((a + 1.0) + (a - 1.0) * cos - root)],
                [(a + 1.0) - (a - 1.0) * cos + root, 2.0 * ((a - 1.0) - (a + 1.0) * cos), (a + 1.0) - (a - 1.0) * cos - root],
            ),
        };
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }
}

impl Biquad {
    /// `self` and, `times` over, `step`.
    fn and(self, step: Biquad, times: f64) -> Biquad {
        let add = |a: f64, b: f64| a + b * times;
        Biquad { b0: add(self.b0, step.b0), b1: add(self.b1, step.b1), b2: add(self.b2, step.b2), a1: add(self.a1, step.a1), a2: add(self.a2, step.a2) }
    }
}

/// What a filter remembers of one channel (DF-II transposed).
#[derive(Clone, Copy, Default)]
struct Memory {
    z1: f64,
    z2: f64,
}

impl Memory {
    #[inline(always)]
    fn process(&mut self, x: f64, c: &Biquad) -> f64 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
}

// ---------------------------------------------------------------------------
// EqSource — rodio Source wrapper
// ---------------------------------------------------------------------------

/// How often it looks for changed settings, in frames.
const LOOK_FRAMES: u32 = 32;
/// Most of the way to a changed setting takes this long: a jump would click.
const GLIDE_SECS: f32 = 0.02;

/// Wraps `SpeedSource` and runs the sound through `FILTERS`. Those at 0 dB are
/// left out: with nothing set, the samples pass unchanged.
pub struct EqSource {
    inner: SpeedSource,
    eq_state: Arc<EqState>,
    sample_rate: f32,
    channels: u16,
    total_duration: Option<Duration>,

    /// Where each filter is on its way to what is wanted, in dB.
    gains: [f32; FILTERS.len()],
    filters: [Biquad; FILTERS.len()],
    /// On the way, each frame changes them by this.
    steps: [Option<Biquad>; FILTERS.len()],
    /// Those that do something.
    on: [bool; FILTERS.len()],
    /// Per channel.
    memory: Vec<[Memory; FILTERS.len()]>,
    glide: f32,
    until_look: u32,
    channel_idx: u16,
    /// Per-channel envelope follower for the dynamic-EQ blend.
    env: Vec<f32>,
    dyn_attack: f32,
    dyn_release: f32,
}

// Dynamic-EQ shaping constants (linear sample magnitude domain).
const DYN_THRESH: f32 = 0.2; // level at which EQ begins easing off
const DYN_RANGE: f32 = 0.6; // span over which it ramps to minimum
const DYN_DEPTH: f32 = 0.7; // max fraction of EQ effect removed when loud

/// One-pole smoothing coefficient for a given time constant.
fn smoothing_coef(time_secs: f32, sample_rate: f32) -> f32 {
    if time_secs <= 0.0 || sample_rate <= 0.0 {
        return 0.0;
    }
    (-1.0 / (time_secs * sample_rate)).exp()
}

impl EqSource {
    pub fn new(inner: SpeedSource, eq_state: Arc<EqState>) -> Self {
        let channels = inner.channels();
        let sample_rate = inner.sample_rate() as f32;
        let total_duration = inner.total_duration();
        let gains = eq_state.wanted();

        Self {
            inner,
            eq_state,
            sample_rate,
            channels,
            total_duration,
            gains,
            filters: std::array::from_fn(|i| Biquad::new(FILTERS[i], gains[i], sample_rate)),
            steps: [None; FILTERS.len()],
            on: gains.map(|g| g != 0.0),
            memory: vec![Default::default(); channels.max(1) as usize],
            glide: 1.0 - smoothing_coef(GLIDE_SECS / LOOK_FRAMES as f32, sample_rate),
            until_look: LOOK_FRAMES,
            channel_idx: 0,
            env: vec![0.0; channels.max(1) as usize],
            dyn_attack: smoothing_coef(0.005, sample_rate),
            dyn_release: smoothing_coef(0.15, sample_rate),
        }
    }

    /// One step towards what is wanted now.
    fn follow_settings(&mut self) {
        let wanted = self.eq_state.wanted();
        for (i, want) in wanted.into_iter().enumerate() {
            let now = self.gains[i];
            if self.steps[i].take().is_some() {
                self.filters[i] = Biquad::new(FILTERS[i], now, self.sample_rate);
            }
            if now == want {
                if now == 0.0 && self.on[i] {
                    self.on[i] = false;
                    self.memory.iter_mut().for_each(|m| m[i] = Memory::default());
                }
                continue;
            }
            let next = now + (want - now) * self.glide;
            self.gains[i] = if (want - next).abs() < 0.01 { want } else { next };
            let there = Biquad::new(FILTERS[i], self.gains[i], self.sample_rate);
            let step = there.and(self.filters[i], -1.0);
            self.steps[i] = Some(Biquad::default().and(step, 1.0 / LOOK_FRAMES as f64));
            self.on[i] = true;
        }
    }
}

impl Iterator for EqSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.channel_idx == 0 {
            self.until_look -= 1;
            if self.until_look == 0 {
                self.until_look = LOOK_FRAMES;
                self.follow_settings();
            }
            for (filter, step) in self.filters.iter_mut().zip(&self.steps) {
                if let Some(step) = step {
                    *filter = filter.and(*step, 1.0);
                }
            }
        }

        let sample = self.inner.next()?;
        let ch = self.channel_idx as usize % self.memory.len();
        self.channel_idx = (self.channel_idx + 1) % self.channels.max(1);
        if self.on == [false; FILTERS.len()] {
            return Some(sample);
        }

        let dry = sample as f64;
        let mut s = dry;
        let run = |s: f64, i: usize, memory: &mut Memory| if self.on[i] { memory.process(s, &self.filters[i]) } else { s };
        let (bands, rest) = self.memory[ch].split_at_mut(NUM_BANDS);
        for (i, memory) in bands.iter_mut().enumerate() {
            s = run(s, i, memory);
        }

        // Dynamic EQ: blend the EQ'd signal back toward dry as the level rises,
        // so EQ shaping is strongest in quiet passages and gentlest when loud.
        if self.eq_state.is_dynamic_enabled() {
            let mag = s.abs() as f32;
            let env = &mut self.env[ch];
            let coef = if mag > *env { self.dyn_attack } else { self.dyn_release };
            *env = mag + coef * (*env - mag);
            let over = ((*env - DYN_THRESH) / DYN_RANGE).clamp(0.0, 1.0);
            let factor = 1.0 - over * DYN_DEPTH;
            s = dry + factor as f64 * (s - dry);
        }

        for (i, memory) in rest.iter_mut().enumerate() {
            s = run(s, NUM_BANDS + i, memory);
        }
        Some(s as f32)
    }
}

impl Source for EqSource {
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.sample_rate as u32
    }
    fn total_duration(&self) -> Option<Duration> {
        self.total_duration
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.inner.try_seek(pos)?;
        // What the filters remember would click at the new place.
        self.memory.fill(Default::default());
        self.env.fill(0.0);
        self.channel_idx = 0;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// StereoExpander — mid/side stereo widening
// ---------------------------------------------------------------------------

/// Widens (or narrows) the stereo image via mid/side processing. Only active
/// for 2-channel sources with a width of its own; otherwise it forwards
/// samples untouched. Placed after `EqSource` in the chain.
pub struct StereoExpander {
    inner: EqSource,
    eq_state: Arc<EqState>,
    channels: u16,
    sample_rate: u32,
    total_duration: Option<Duration>,
    /// The width now, on its way to what is wanted.
    width: f32,
    glide: f32,
    /// Processed right-channel sample held back until the next `next()` call.
    pending_right: Option<f32>,
}

impl StereoExpander {
    pub fn new(inner: EqSource, eq_state: Arc<EqState>) -> Self {
        let channels = inner.channels();
        let sample_rate = inner.sample_rate();
        let total_duration = inner.total_duration();
        let (width, glide) = (eq_state.wanted_width(), 1.0 - smoothing_coef(GLIDE_SECS, sample_rate as f32));
        Self {
            inner,
            eq_state,
            channels,
            sample_rate,
            total_duration,
            width,
            glide,
            pending_right: None,
        }
    }
}

impl Iterator for StereoExpander {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(r) = self.pending_right.take() {
            return Some(r);
        }

        let left = self.inner.next()?;

        if self.channels != 2 {
            return Some(left);
        }

        // Pull the matching right sample; if the source just ended, emit left.
        let right = match self.inner.next() {
            Some(r) => r,
            None => return Some(left),
        };

        let want = self.eq_state.wanted_width();
        self.width += (want - self.width) * self.glide;
        if (want - self.width).abs() < 0.001 {
            self.width = want;
        }
        if self.width == STEREO_WIDTH_DEFAULT {
            self.pending_right = Some(right);
            return Some(left);
        }
        let mid = 0.5 * (left + right);
        let side = 0.5 * (left - right) * self.width;
        // (What gets too loud is the limiter's business.)
        self.pending_right = Some(mid - side);
        Some(mid + side)
    }
}

impl Source for StereoExpander {
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        self.total_duration
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.pending_right = None;
        self.inner.try_seek(pos)
    }
}
