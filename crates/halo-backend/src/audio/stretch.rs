//! Playback speed without changing the pitch (audiobooks: 0.5x – 3x).
//!
//! [`SpeedSource`] sits right after the position counter in the source chain, so
//! the counter keeps measuring *file* time (what seeking, progress and chapters
//! use) while the speaker gets the stretched audio. At speed 1.0 it is a plain
//! pass-through (bit-exact), which is the case for all music.
//!
//! The stretch itself is WSOLA (waveform-similarity overlap-add): the audio is
//! cut into 30 ms frames laid down every `frame / 2` of output; each frame is
//! taken from the input at a step of `speed × hop`, nudged by up to ±8 ms to
//! the place that continues the previous frame best (cross-correlation), and
//! blended with a Hann window. Speech stays natural from 0.5x to about 2x and is
//! still clear at 3x.

use rodio::source::SeekError;
use rodio::Source;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::resampler::PositionSource;

/// Playback speed shared with the audio thread (f32 bits). 1.0 = normal.
#[derive(Debug)]
pub struct SpeedControl(AtomicU32);

impl SpeedControl {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(AtomicU32::new(1.0f32.to_bits())))
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    pub fn set(&self, speed: f32) {
        self.0.store(clamp_speed(speed).to_bits(), Ordering::Relaxed);
    }
}

pub const MIN_SPEED: f32 = 0.5;
pub const MAX_SPEED: f32 = 3.0;

pub fn clamp_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(MIN_SPEED, MAX_SPEED)
    } else {
        1.0
    }
}

/// Anything within this of 1.0 counts as normal speed (pass-through).
fn is_normal(speed: f32) -> bool {
    (speed - 1.0).abs() < 0.005
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Pass,
    Stretch,
}

pub struct SpeedSource {
    inner: PositionSource,
    control: Arc<SpeedControl>,
    ch: usize,
    win: usize,
    hs: usize,
    delta: usize,
    window: Vec<f32>,

    /// Input read from `inner`, interleaved; `in_start` / `in_total` are
    /// absolute sample indexes of its first sample / of everything read so far.
    inbuf: Vec<f32>,
    in_start: usize,
    in_total: usize,
    exhausted: bool,

    mode: Mode,
    /// Pass mode: absolute index of the next sample to hand out.
    pass_s: usize,
    /// Stretch mode: nominal analysis position (frames, absolute) and the
    /// start (frames) of the last frame laid down.
    pos: f64,
    prev_start: Option<usize>,
    acc: Vec<f32>,
    out: Vec<f32>,
    out_pos: usize,
    finished: bool,
}

impl SpeedSource {
    pub fn new(inner: PositionSource, control: Arc<SpeedControl>) -> Self {
        let ch = inner.channels().max(1) as usize;
        let rate = inner.sample_rate().max(8000) as usize;
        let win = (rate * 30 / 1000) & !1; // even
        let hs = win / 2;
        let delta = rate * 8 / 1000;
        let window = (0..win)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / win as f32).cos())
            .collect();
        Self {
            inner,
            control,
            ch,
            win,
            hs,
            delta,
            window,
            inbuf: Vec::new(),
            in_start: 0,
            in_total: 0,
            exhausted: false,
            mode: Mode::Pass,
            pass_s: 0,
            pos: 0.0,
            prev_start: None,
            acc: vec![0.0; win * ch],
            out: Vec::new(),
            out_pos: 0,
            finished: false,
        }
    }

    fn frames_total(&self) -> usize {
        self.in_total / self.ch
    }

    /// Read from `inner` until `frames` absolute frames are buffered (or the
    /// source ends).
    fn ensure_frames(&mut self, frames: usize) {
        let want = frames * self.ch;
        while self.in_total < want && !self.exhausted {
            match self.inner.next() {
                Some(s) => {
                    self.inbuf.push(s);
                    self.in_total += 1;
                }
                None => self.exhausted = true,
            }
        }
    }

    /// Sample of absolute frame `f`, channel `c` (silence outside the input).
    fn at(&self, f: usize, c: usize) -> f32 {
        let s = f * self.ch + c;
        if s < self.in_start || s >= self.in_total {
            0.0
        } else {
            self.inbuf[s - self.in_start]
        }
    }

    fn mono(&self, f: usize) -> f32 {
        let mut sum = 0.0;
        for c in 0..self.ch {
            sum += self.at(f, c);
        }
        sum / self.ch as f32
    }

    /// Drop input nobody needs any more.
    fn trim(&mut self) {
        let keep_from_frame = match self.prev_start {
            Some(ps) => ps.min((self.pos as usize).saturating_sub(self.delta)),
            None => (self.pos as usize).saturating_sub(self.delta),
        };
        let keep_from = keep_from_frame * self.ch;
        if keep_from > self.in_start + (1 << 16) {
            let cut = (keep_from - self.in_start) / self.ch * self.ch;
            self.inbuf.drain(..cut);
            self.in_start += cut;
        }
    }

    /// Pass → stretch without a seam: the previous output is treated as if it
    /// were a frame that started `hs` frames back, so its tail (windowed
    /// continuation of what was just heard) cross-fades into the first stretched
    /// frame.
    fn enter_stretch(&mut self, speed: f32) {
        self.mode = Mode::Stretch;
        self.out.clear();
        self.out_pos = 0;
        self.finished = false;
        self.acc.iter_mut().for_each(|x| *x = 0.0);
        let here = self.pass_s / self.ch;
        let (hs, win, ch) = (self.hs, self.win, self.ch);
        if here >= hs {
            let ps = here - hs;
            self.ensure_frames(ps + win);
            for i in 0..hs {
                let w = self.window[hs + i];
                for c in 0..ch {
                    self.acc[i * ch + c] = self.at(here + i, c) * w;
                }
            }
            self.prev_start = Some(ps);
            self.pos = ps as f64 + hs as f64 * speed as f64;
        } else {
            self.prev_start = None;
            self.pos = here as f64;
        }
    }

    /// Stretch → pass without a seam: the last frame's remaining half carries on
    /// raw from where it would have been blended out.
    fn enter_pass(&mut self) {
        self.mode = Mode::Pass;
        self.pass_s = match self.prev_start {
            Some(ps) => (ps + self.hs) * self.ch,
            None => self.pos.round() as usize * self.ch,
        };
        self.out.clear();
        self.out_pos = 0;
    }

    /// Best start (frames) for the next frame around `nominal`, so that it
    /// continues the previous frame's natural continuation `target`.
    fn best_start(&self, nominal: usize, target: usize) -> usize {
        let hs = self.hs;
        let reference: Vec<f32> = (0..hs).step_by(2).map(|i| self.mono(target + i)).collect();
        let score = |cand: usize| -> f32 {
            let mut dot = 0.0f32;
            let mut energy = 1e-9f32;
            for (k, r) in reference.iter().enumerate() {
                let x = self.mono(cand + k * 2);
                dot += r * x;
                energy += x * x;
            }
            dot / energy.sqrt()
        };
        let lo = nominal.saturating_sub(self.delta);
        let hi = nominal + self.delta;
        // Coarse search every 4 frames, then refine around the winner.
        let (mut best, mut best_score) = (nominal, f32::MIN);
        let mut cand = lo;
        while cand <= hi {
            let s = score(cand);
            if s > best_score {
                best_score = s;
                best = cand;
            }
            cand += 4;
        }
        let (r_lo, r_hi) = (best.saturating_sub(3).max(lo), (best + 3).min(hi));
        for cand in r_lo..=r_hi {
            let s = score(cand);
            if s > best_score {
                best_score = s;
                best = cand;
            }
        }
        best
    }

    /// Lay down one more frame and queue `hs` finished frames of output.
    /// Returns false when the input is over and everything has been output.
    fn produce(&mut self, speed: f32) -> bool {
        if self.finished {
            return false;
        }
        let (win, hs, ch) = (self.win, self.hs, self.ch);
        let nominal = self.pos.round() as usize;
        self.ensure_frames(nominal + self.delta + win);

        if self.exhausted && nominal >= self.frames_total() {
            // End: let out whatever the last frame still holds.
            self.out.clear();
            self.out_pos = 0;
            if self.prev_start.is_some() {
                self.out.extend_from_slice(&self.acc[..hs * ch]);
            }
            self.acc.iter_mut().for_each(|x| *x = 0.0);
            self.finished = true;
            return !self.out.is_empty();
        }

        let start = match self.prev_start {
            None => nominal,
            Some(ps) => self.best_start(nominal, ps + hs),
        };
        self.ensure_frames(start + win);
        for i in 0..win {
            let w = self.window[i];
            for c in 0..ch {
                self.acc[i * ch + c] += self.at(start + i, c) * w;
            }
        }
        self.out.clear();
        self.out_pos = 0;
        self.out.extend_from_slice(&self.acc[..hs * ch]);
        self.acc.copy_within(hs * ch.., 0);
        let len = self.acc.len();
        self.acc[len - hs * ch..].iter_mut().for_each(|x| *x = 0.0);

        self.prev_start = Some(start);
        self.pos += hs as f64 * speed as f64;
        self.trim();
        true
    }
}

impl Iterator for SpeedSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        // Speed is only re-read on a frame boundary.
        let boundary = match self.mode {
            Mode::Pass => self.pass_s.is_multiple_of(self.ch),
            // Leave stretch mode only once the queued output has been heard.
            Mode::Stretch => self.out_pos >= self.out.len(),
        };
        let speed = self.control.get();
        if boundary {
            match (self.mode, is_normal(speed)) {
                (Mode::Pass, false) => self.enter_stretch(speed),
                (Mode::Stretch, true) => self.enter_pass(),
                _ => {}
            }
        }

        match self.mode {
            Mode::Pass => {
                // Catch up with a position beyond what was read (after a fast stretch).
                while self.in_total < self.pass_s && !self.exhausted {
                    self.ensure_frames(self.pass_s / self.ch + 1);
                }
                let s = if self.pass_s < self.in_total {
                    let s = self.inbuf[self.pass_s - self.in_start];
                    self.pass_s += 1;
                    s
                } else {
                    let s = self.inner.next()?;
                    self.in_total += 1;
                    self.pass_s += 1;
                    // Nothing is buffered any more in pure pass-through.
                    self.inbuf.clear();
                    self.in_start = self.in_total;
                    s
                };
                Some(s)
            }
            Mode::Stretch => {
                if self.out_pos >= self.out.len() && !self.produce(speed) {
                    return None;
                }
                let s = self.out[self.out_pos];
                self.out_pos += 1;
                Some(s)
            }
        }
    }
}

impl Source for SpeedSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.inner.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.inner.try_seek(pos)?;
        self.inbuf.clear();
        self.in_start = 0;
        self.in_total = 0;
        self.exhausted = false;
        self.pass_s = 0;
        self.pos = 0.0;
        self.prev_start = None;
        self.acc.iter_mut().for_each(|x| *x = 0.0);
        self.out.clear();
        self.out_pos = 0;
        self.finished = false;
        // Re-enter stretch mode (if wanted) from the new position.
        self.mode = Mode::Pass;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::resampler::ResampledSource;
    use std::sync::atomic::AtomicU64;

    const RATE: u32 = 44_100;

    /// A mono sine as a rodio source, through the real source chain's first stages.
    fn sine_source(hz: f32, secs: f32, control: Arc<SpeedControl>) -> SpeedSource {
        let n = (RATE as f32 * secs) as usize;
        let samples: Vec<f32> =
            (0..n).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / RATE as f32).sin() * 0.5).collect();
        let src = rodio::buffer::SamplesBuffer::new(1, RATE, samples);
        let resampled = ResampledSource::new(src, RATE);
        let pos = PositionSource::new(resampled, Arc::new(AtomicU64::new(0)));
        SpeedSource::new(pos, control)
    }

    /// Zero crossings per second of `samples` (a pitch estimate for a sine).
    fn hz_of(samples: &[f32]) -> f32 {
        let crossings = samples.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f32 / (samples.len() as f32 / RATE as f32)
    }

    #[test]
    fn speed_one_is_bit_exact() {
        let c = SpeedControl::new();
        let out: Vec<f32> = sine_source(440.0, 0.5, c).collect();
        let want: Vec<f32> = (0..(RATE as f32 * 0.5) as usize)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / RATE as f32).sin() * 0.5)
            .collect();
        assert_eq!(out.len(), want.len());
        assert!(out.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn faster_is_shorter_and_keeps_the_pitch() {
        for (speed, tol) in [(1.5f32, 0.06), (2.0, 0.08), (3.0, 0.12), (0.75, 0.06), (0.5, 0.06)] {
            let c = SpeedControl::new();
            c.set(speed);
            let out: Vec<f32> = sine_source(440.0, 3.0, c).collect();
            let secs = out.len() as f32 / RATE as f32;
            let want = 3.0 / speed;
            assert!((secs - want).abs() < want * 0.05 + 0.08, "speed {speed}: {secs}s, wanted about {want}s");
            let hz = hz_of(&out[RATE as usize / 4..out.len() - RATE as usize / 4]);
            assert!((hz - 440.0).abs() < 440.0 * tol, "speed {speed}: pitch {hz} Hz");
            let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.35 && peak < 0.7, "speed {speed}: level {peak}");
        }
    }

    #[test]
    fn speed_can_change_while_playing() {
        let c = SpeedControl::new();
        let mut src = sine_source(440.0, 4.0, Arc::clone(&c));
        let mut out = Vec::new();
        // 1 s normal, 1 s fast, then normal again.
        out.extend((&mut src).take(RATE as usize));
        c.set(2.0);
        out.extend((&mut src).take(RATE as usize));
        c.set(1.0);
        out.extend(&mut src);
        // 1 s + 1 s of output at 2x consumes 2 s of input, so about 1 s of input is left.
        let secs = out.len() as f32 / RATE as f32;
        assert!(secs > 2.7 && secs < 3.6, "{secs}");
        let hz = hz_of(&out[RATE as usize / 4..out.len() - RATE as usize / 4]);
        assert!((hz - 440.0).abs() < 25.0, "pitch {hz}");
        // No big jump: neighbouring samples stay close for a 440 Hz tone at 0.5 level.
        let max_step = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        let at = out.windows(2).position(|w| ((w[1] - w[0]).abs() - max_step).abs() < 1e-9).unwrap();
        assert!(max_step < 0.2, "click of {max_step} at sample {at} (secs {})", at as f32 / RATE as f32);
    }

    #[test]
    fn seek_restarts_the_stretch() {
        let c = SpeedControl::new();
        c.set(1.5);
        let mut src = sine_source(440.0, 2.0, c);
        let _ = (&mut src).take(5000).count();
        let _ = src.try_seek(Duration::from_millis(0));
        // Whatever the inner source supports, the iterator keeps producing audio.
        assert!(src.next().is_some());
    }

    #[test]
    fn speed_is_clamped() {
        let c = SpeedControl::new();
        c.set(10.0);
        assert_eq!(c.get(), MAX_SPEED);
        c.set(0.1);
        assert_eq!(c.get(), MIN_SPEED);
        c.set(f32::NAN);
        assert_eq!(c.get(), 1.0);
    }
}
