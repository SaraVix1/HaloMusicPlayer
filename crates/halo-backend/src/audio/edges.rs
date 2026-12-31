//! Soft edges: sound that starts or stops in the middle of a wave clicks, so a
//! seek (or a skip) fades the old sound out while the new one fades in. The
//! volume is here too, as steps in it can be heard: it glides from one to the next.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rodio::{source::SeekError, Source};

/// Long enough not to click, too short to hear as a fade.
const FADE_MS: u32 = 20;

/// Most of the way to a new volume takes this long.
const GLIDE_MS: u32 = 50;

/// Works a [`SoftEdges`] that is playing.
#[derive(Clone)]
pub struct Fader(Arc<(AtomicBool, AtomicU32)>);

impl Fader {
    pub fn new(volume: f32) -> Self {
        Self(Arc::new((AtomicBool::new(false), AtomicU32::new(volume.to_bits()))))
    }

    /// Fade out and end.
    pub fn leave(&self) {
        self.0 .0.store(true, Ordering::Relaxed);
    }

    pub fn set_volume(&self, volume: f32) {
        self.0 .1.store(volume.to_bits(), Ordering::Relaxed);
    }

    fn volume(&self) -> f32 {
        f32::from_bits(self.0 .1.load(Ordering::Relaxed))
    }
}

/// The last source before the output.
pub struct SoftEdges<S> {
    inner: S,
    fader: Fader,
    volume: f32,
    glide: f32,
    /// How far in, 0 (silent) to 1.
    at: f32,
    step: f32,
    /// What this frame is multiplied by: the same for all its channels.
    gain: f32,
    channels: u16,
    channel: u16,
}

impl<S: Source<Item = f32>> SoftEdges<S> {
    /// `fade_in`: the sound starts somewhere inside the song. From its beginning
    /// it plays as it was recorded.
    pub fn new(inner: S, fader: Fader, fade_in: bool) -> Self {
        let step = 1000.0 / (FADE_MS * inner.sample_rate().max(1)) as f32;
        let channels = inner.channels().max(1);
        let glide = (1000.0 / (GLIDE_MS * inner.sample_rate().max(1)) as f32).min(1.0);
        let volume = fader.volume();
        Self { inner, fader, volume, glide, at: if fade_in { 0.0 } else { 1.0 }, step, gain: 1.0, channels, channel: 0 }
    }
}

impl<S: Source<Item = f32>> Iterator for SoftEdges<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.channel == 0 {
            if self.fader.0 .0.load(Ordering::Relaxed) {
                self.at -= self.step;
                if self.at <= 0.0 {
                    return None;
                }
            } else {
                self.at = (self.at + self.step).min(1.0);
                self.volume += (self.fader.volume() - self.volume) * self.glide;
            }
            // Level at both ends, and the two fades of a seek add up to 1.
            self.gain = self.at * self.at * (3.0 - 2.0 * self.at) * self.volume;
        }
        self.channel = (self.channel + 1) % self.channels;
        self.inner.next().map(|s| s * self.gain)
    }
}

impl<S: Source<Item = f32>> Source for SoftEdges<S> {
    fn current_frame_len(&self) -> Option<usize> { self.inner.current_frame_len() }
    fn channels(&self) -> u16 { self.inner.channels() }
    fn sample_rate(&self) -> u32 { self.inner.sample_rate() }
    fn total_duration(&self) -> Option<Duration> { self.inner.total_duration() }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> { self.inner.try_seek(pos) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;

    /// Two channels of a constant 1.0 at 1 kHz: the fade takes 20 frames.
    fn ones(frames: usize) -> SamplesBuffer<f32> {
        SamplesBuffer::new(2, 1000, vec![1.0; frames * 2])
    }

    #[test]
    fn a_seek_fades_in_and_a_song_start_does_not() {
        let faded: Vec<f32> = SoftEdges::new(ones(40), Fader::new(1.0), true).collect();
        assert_eq!(faded.len(), 80);
        assert!(faded[0] < 0.01);
        assert!(faded.windows(2).all(|w| (0.0..0.1).contains(&(w[1] - w[0]))));
        assert!(faded.chunks(2).all(|f| f[0] == f[1]), "both channels alike");
        assert!(faded[42..].iter().all(|&s| s == 1.0));
        assert!(SoftEdges::new(ones(40), Fader::new(1.0), false).all(|s| s == 1.0));
    }

    #[test]
    fn leaving_fades_out_and_ends() {
        let fader = Fader::new(1.0);
        let mut s = SoftEdges::new(ones(1000), fader.clone(), false);
        assert_eq!(s.by_ref().take(10).last(), Some(1.0));
        fader.leave();
        let rest: Vec<f32> = s.collect();
        assert!((36..=42).contains(&rest.len()), "{}", rest.len());
        assert!(rest[0] > 0.95 && *rest.last().unwrap() < 0.05);
        assert!(rest.windows(2).all(|w| w[0] >= w[1]));
    }

    #[test]
    fn the_volume_glides() {
        let fader = Fader::new(1.0);
        let mut s = SoftEdges::new(ones(1000), fader.clone(), false);
        s.by_ref().take(10).for_each(drop);
        fader.set_volume(0.5);
        let down: Vec<f32> = s.by_ref().take(1000).collect();
        assert!(down.windows(2).all(|w| (0.0..0.011).contains(&(w[0] - w[1]))));
        assert!((down[999] - 0.5).abs() < 0.001);
        // Not back up while it leaves: the sleep timer does that.
        fader.leave();
        fader.set_volume(1.0);
        assert!(s.all(|x| x <= 0.501));
    }
}
