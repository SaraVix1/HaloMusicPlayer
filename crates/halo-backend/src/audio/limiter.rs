//! Keeps boosts clean. The equalizer and the stereo width can make a loud song
//! louder than the output can play, and what sticks out gets cut off: distortion.
//! This turns the sound down for just that moment instead. It sees peaks a few
//! milliseconds ahead, so it is down in time without a click, for all channels
//! alike (the picture doesn't move). What already fits passes unchanged.

use std::collections::VecDeque;
use std::time::Duration;

use rodio::{source::SeekError, Source};

/// A hair below full scale: converters overshoot a little between samples.
const CEILING: f32 = 0.98;
/// How far ahead it sees, and how long it takes to turn down.
const AHEAD_MS: u32 = 6;
/// Most of the way back up takes this long. Much quicker and it would follow the
/// waves of a bass note, which is a distortion of its own.
const RELEASE_MS: u32 = 200;

pub struct Limiter<S> {
    inner: S,
    channels: usize,
    /// Frames of `AHEAD_MS`.
    ahead: usize,
    release: f64,
    /// What was read and not yet played, interleaved.
    waiting: VecDeque<f32>,
    /// The gains the last `ahead` frames need, only those that can still become
    /// the lowest: (frame, gain), rising.
    lowest: VecDeque<(u64, f64)>,
    /// `lowest`, going back up slowly; then the last `ahead` of these, which are
    /// averaged to a smooth way down.
    /// (In `f64`: the last steps back to 1 are too small for an `f32`.)
    gain: f64,
    gains: VecDeque<f64>,
    sum: f64,
    /// How many of `gains` are below 1. None: nothing to do.
    down: usize,
    read: u64,
    ended: bool,
    /// The frame being played.
    now: f32,
    channel: usize,
}

impl<S: Source<Item = f32>> Limiter<S> {
    pub fn new(inner: S) -> Self {
        let rate = inner.sample_rate().max(1);
        let channels = inner.channels().max(1) as usize;
        let ahead = (rate * AHEAD_MS / 1000).max(1) as usize;
        let mut new = Self {
            inner,
            channels,
            ahead,
            release: 1.0 - (-1000.0 / (RELEASE_MS * rate) as f64).exp(),
            waiting: VecDeque::with_capacity((ahead + 1) * channels),
            lowest: VecDeque::with_capacity(ahead + 1),
            gain: 1.0,
            gains: VecDeque::with_capacity(ahead + 1),
            sum: 0.0,
            down: 0,
            read: 0,
            ended: false,
            now: 1.0,
            channel: 0,
        };
        new.forget();
        new
    }

    fn forget(&mut self) {
        self.waiting.clear();
        self.lowest.clear();
        self.gain = 1.0;
        self.gains.clear();
        self.gains.resize(self.ahead, 1.0);
        self.sum = self.ahead as f64;
        self.down = 0;
        self.read = 0;
        self.ended = false;
        self.now = 1.0;
        self.channel = 0;
    }

    /// One more frame; after the end, silence that isn't played.
    fn read_frame(&mut self) {
        let mut peak = 0f32;
        if !self.ended {
            for _ in 0..self.channels {
                let Some(s) = self.inner.next() else {
                    self.ended = true;
                    break;
                };
                peak = peak.max(s.abs());
                self.waiting.push_back(s);
            }
        }
        let needs = if peak > CEILING { (CEILING / peak) as f64 } else { 1.0 };
        while self.lowest.back().is_some_and(|(_, g)| *g >= needs) {
            self.lowest.pop_back();
        }
        self.lowest.push_back((self.read, needs));
        self.read += 1;
        while self.lowest.front().is_some_and(|(at, _)| at + (self.ahead as u64) < self.read) {
            self.lowest.pop_front();
        }
        let lowest = self.lowest.front().map_or(1.0, |(_, g)| *g);

        self.gain = if lowest < self.gain { lowest } else { self.gain + (lowest - self.gain) * self.release };
        if self.gain > 0.9999 && lowest == 1.0 {
            self.gain = 1.0;
        }
        let old = self.gains.pop_front().unwrap_or(1.0);
        self.gains.push_back(self.gain);
        self.down = self.down + usize::from(self.gain < 1.0) - usize::from(old < 1.0);
        // (The rounding of a running sum doesn't pile up: it starts anew each time it rests.)
        self.sum = if self.down == 0 { self.ahead as f64 } else { self.sum + self.gain - old };
    }
}

impl<S: Source<Item = f32>> Iterator for Limiter<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.channel == 0 {
            // The frame to play needs all the gains since it was read.
            let first = if self.read == 0 { self.ahead } else { 1 };
            for _ in 0..first {
                self.read_frame();
            }
            self.now = if self.down == 0 { 1.0 } else { (self.sum / self.ahead as f64) as f32 };
        }
        self.channel = (self.channel + 1) % self.channels;
        let s = self.waiting.pop_front()?;
        Some(if self.now == 1.0 { s } else { (s * self.now).clamp(-CEILING, CEILING) })
    }
}

impl<S: Source<Item = f32>> Source for Limiter<S> {
    fn current_frame_len(&self) -> Option<usize> { None }
    fn channels(&self) -> u16 { self.inner.channels() }
    fn sample_rate(&self) -> u32 { self.inner.sample_rate() }
    fn total_duration(&self) -> Option<Duration> { self.inner.total_duration() }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.inner.try_seek(pos)?;
        self.forget();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;
    use std::f32::consts::TAU;

    const RATE: u32 = 48_000;

    fn limited(channels: u16, samples: Vec<f32>) -> Vec<f32> {
        Limiter::new(SamplesBuffer::new(channels, RATE, samples)).collect()
    }

    fn tone(hz: f32, level: f32, frames: usize) -> impl Iterator<Item = f32> {
        (0..frames).map(move |i| level * (i as f32 / RATE as f32 * hz * TAU).sin())
    }

    #[test]
    fn what_fits_passes_unchanged() {
        let song: Vec<f32> = tone(440.0, 0.97, 20_000).collect();
        assert!(limited(2, song.clone()) == song);
        // Shorter than it looks ahead, and nothing at all.
        assert_eq!(limited(2, song[..6].to_vec()), song[..6]);
        assert!(limited(2, vec![]).is_empty());
        // And again after it had to work.
        let mut loud: Vec<f32> = tone(440.0, 1.9, 4_800).collect();
        loud.extend(tone(440.0, 0.5, RATE as usize * 4));
        let out = limited(1, loud.clone());
        assert_eq!(out.len(), loud.len());
        assert!(out[RATE as usize * 3..] == loud[RATE as usize * 3..]);
    }

    #[test]
    fn nothing_sticks_out_and_nothing_is_cut_off() {
        // A bass note at +6 dB, as an equalizer makes it out of a loud song.
        let loud: Vec<f32> = tone(64.0, 1.95, RATE as usize * 2).collect();
        let out = limited(1, loud.clone());
        assert!(out.iter().all(|s| s.abs() <= CEILING));
        // The wave is still the same one, only lower: what remains after taking
        // the best copy of it away is the distortion.
        let (a, b) = (&loud[RATE as usize..], &out[RATE as usize..]);
        let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(x, y)| (x * y) as f64).sum::<f64>();
        let scale = (dot(a, b) / dot(a, a)) as f32;
        let rest: Vec<f32> = a.iter().zip(b).map(|(x, y)| y - x * scale).collect();
        let distortion = (dot(&rest, &rest) / dot(b, b)).sqrt();
        assert!(distortion < 0.02, "{distortion}");
    }

    #[test]
    fn it_is_down_in_time_and_both_sides_go_together() {
        // A sudden peak on the left.
        let mut song: Vec<f32> = [0.5, 0.25].repeat(9_600);
        song[9_600] = 1.9;
        let out = limited(2, song);
        assert!(out[9_600] <= CEILING);
        assert!(out.chunks(2).enumerate().all(|(i, f)| i == 4_800 || (f[0] - 2.0 * f[1]).abs() < 1e-6));
        let steps = out.chunks(2).map(|f| f[1]).collect::<Vec<_>>();
        assert!(steps.windows(2).all(|w| (w[0] - w[1]).abs() < 0.001), "no jump");
    }
}
