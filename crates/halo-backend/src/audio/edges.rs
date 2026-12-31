//! Soft edges: sound that starts or stops in the middle of a wave clicks, so a
//! seek (or a skip) fades the old sound out while the new one fades in.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rodio::{source::SeekError, Source};

/// Long enough not to click, too short to hear as a fade.
const FADE_MS: u32 = 20;

/// Tells a playing [`SoftEdges`] to fade out and end.
#[derive(Clone, Default)]
pub struct Leave(Arc<AtomicBool>);

impl Leave {
    pub fn now(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The last source before the output.
pub struct SoftEdges<S> {
    inner: S,
    leave: Leave,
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
    pub fn new(inner: S, leave: Leave, fade_in: bool) -> Self {
        let step = 1000.0 / (FADE_MS * inner.sample_rate().max(1)) as f32;
        let channels = inner.channels().max(1);
        Self { inner, leave, at: if fade_in { 0.0 } else { 1.0 }, step, gain: 1.0, channels, channel: 0 }
    }
}

impl<S: Source<Item = f32>> Iterator for SoftEdges<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.channel == 0 {
            if self.leave.0.load(Ordering::Relaxed) {
                self.at -= self.step;
                if self.at <= 0.0 {
                    return None;
                }
            } else if self.at < 1.0 {
                self.at = (self.at + self.step).min(1.0);
            }
            // Level at both ends, and the two fades of a seek add up to 1.
            self.gain = self.at * self.at * (3.0 - 2.0 * self.at);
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
        let faded: Vec<f32> = SoftEdges::new(ones(40), Leave::default(), true).collect();
        assert_eq!(faded.len(), 80);
        assert!(faded[0] < 0.01);
        assert!(faded.windows(2).all(|w| (0.0..0.1).contains(&(w[1] - w[0]))));
        assert!(faded.chunks(2).all(|f| f[0] == f[1]), "both channels alike");
        assert!(faded[42..].iter().all(|&s| s == 1.0));
        assert!(SoftEdges::new(ones(40), Leave::default(), false).all(|s| s == 1.0));
    }

    #[test]
    fn leaving_fades_out_and_ends() {
        let leave = Leave::default();
        let mut s = SoftEdges::new(ones(1000), leave.clone(), false);
        assert_eq!(s.by_ref().take(10).last(), Some(1.0));
        leave.now();
        let rest: Vec<f32> = s.collect();
        assert!((36..=42).contains(&rest.len()), "{}", rest.len());
        assert!(rest[0] > 0.95 && *rest.last().unwrap() < 0.05);
        assert!(rest.windows(2).all(|w| w[0] >= w[1]));
    }
}
