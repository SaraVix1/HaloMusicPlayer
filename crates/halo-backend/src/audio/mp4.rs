//! MP4 / M4A / M4B and OGG decoding.
//!
//! rodio 0.20 hands symphonia a media source without a byte length, and
//! symphonia's MP4 reader needs one (it jumps to the `moov` box, which most
//! files — everything ffmpeg writes without `faststart` — keep at the end).
//! rodio then panics ("Seek errors should not occur during initialization"),
//! taking the whole audio thread with it. This is rodio's own symphonia
//! decoder (MIT / Apache-2.0, `rodio/src/decoder/symphonia.rs`), trimmed to
//! these formats and fed a source that knows its length.
//!
//! OGG is the same story: symphonia's reader panics on the first seek without a
//! length. (rodio 0.20 can't open OGG at all: it never enables the container.)

use std::io::{Read, Seek, SeekFrom};
use std::time::Duration;

use halo_core::media_input::MediaInput;
use rodio::source::SeekError;
use rodio::Source;
use symphonia::core::audio::{AudioBufferRef, SampleBuffer, SignalSpec};
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, SeekedTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{self, Time};

/// Decoder errors are not fatal; more than this many in a row are.
const MAX_DECODE_RETRIES: usize = 3;

/// The extension of the format when it is one for [`SizedDecoder`], from the
/// stream's first bytes. Leaves it at the start.
pub fn needs_length(input: &mut dyn MediaInput) -> Option<&'static str> {
    let mut head = [0u8; 8];
    let ok = input.seek(SeekFrom::Start(0)).is_ok() && input.read_exact(&mut head).is_ok();
    let _ = input.seek(SeekFrom::Start(0));
    match &head {
        _ if !ok => None,
        [_, _, _, _, b'f', b't', b'y', b'p'] => Some("m4a"),
        [b'O', b'g', b'g', b'S', ..] => Some("ogg"),
        _ => None,
    }
}

/// The input plus its length, which symphonia's MP4 and OGG readers insist on.
struct SizedSource {
    inner: Box<dyn MediaInput>,
    len: u64,
}

impl Read for SizedSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Seek for SizedSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl MediaSource for SizedSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

pub struct SizedDecoder {
    decoder: Box<dyn Decoder>,
    current_frame_offset: usize,
    format: Box<dyn FormatReader>,
    total_duration: Option<Time>,
    buffer: SampleBuffer<i16>,
    spec: SignalSpec,
}

impl SizedDecoder {
    pub fn new(mut input: Box<dyn MediaInput>, extension: &str) -> Result<Self, String> {
        let len = input.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        input.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mss = MediaSourceStream::new(Box::new(SizedSource { inner: input, len }), Default::default());
        match Self::init(mss, extension) {
            Ok(Some(d)) => Ok(d),
            Ok(None) => Err("decode: no audio stream in the file".into()),
            Err(e) => Err(format!("decode: {e}")),
        }
    }

    fn init(mss: MediaSourceStream, extension: &str) -> symphonia::core::errors::Result<Option<Self>> {
        let mut hint = Hint::new();
        hint.with_extension(extension);
        let format_opts = FormatOptions { enable_gapless: true, ..Default::default() };
        let mut probed =
            symphonia::default::get_probe().format(&hint, mss, &format_opts, &MetadataOptions::default())?;

        let Some(stream) = probed.format.default_track() else { return Ok(None) };
        let track_id = probed
            .format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or(Error::Unsupported("No track with supported codec"))?
            .id;
        let track = probed.format.tracks().iter().find(|t| t.id == track_id).unwrap();
        let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
        let total_duration =
            stream.codec_params.time_base.zip(stream.codec_params.n_frames).map(|(base, frames)| base.calc_time(frames));

        let mut decode_errors = 0usize;
        let decoded = loop {
            let packet = match probed.format.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(_)) => break decoder.last_decoded(),
                Err(e) => return Err(e),
            };
            if packet.track_id() != track_id {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(d) => break d,
                Err(Error::DecodeError(e)) => {
                    decode_errors += 1;
                    if decode_errors > MAX_DECODE_RETRIES {
                        return Err(Error::DecodeError(e));
                    }
                }
                Err(e) => return Err(e),
            }
        };
        let spec = *decoded.spec();
        let buffer = Self::get_buffer(decoded, &spec);
        Ok(Some(Self { decoder, current_frame_offset: 0, format: probed.format, total_duration, buffer, spec }))
    }

    fn get_buffer(decoded: AudioBufferRef, spec: &SignalSpec) -> SampleBuffer<i16> {
        let duration = units::Duration::from(decoded.capacity() as u64);
        let mut buffer = SampleBuffer::<i16>::new(duration, *spec);
        buffer.copy_interleaved_ref(decoded);
        buffer
    }

    /// After a seek: decode up to the exact position.
    fn refine_position(&mut self, seek: SeekedTo) -> Result<(), Error> {
        let mut to_pass = seek.required_ts - seek.actual_ts;
        let packet = loop {
            let candidate = self.format.next_packet()?;
            if candidate.dur() > to_pass {
                break candidate;
            }
            to_pass -= candidate.dur();
        };
        let mut decoded = self.decoder.decode(&packet);
        for _ in 0..MAX_DECODE_RETRIES {
            if decoded.is_err() {
                let packet = self.format.next_packet()?;
                decoded = self.decoder.decode(&packet);
            }
        }
        let decoded = decoded?;
        self.spec = *decoded.spec();
        self.buffer = Self::get_buffer(decoded, &self.spec);
        self.current_frame_offset = to_pass as usize * self.channels() as usize;
        Ok(())
    }
}

impl Iterator for SizedDecoder {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        if self.current_frame_offset >= self.buffer.len() {
            let packet = self.format.next_packet().ok()?;
            let mut decoded = self.decoder.decode(&packet);
            for _ in 0..MAX_DECODE_RETRIES {
                if decoded.is_err() {
                    let packet = self.format.next_packet().ok()?;
                    decoded = self.decoder.decode(&packet);
                }
            }
            let decoded = decoded.ok()?;
            self.spec = *decoded.spec();
            self.buffer = Self::get_buffer(decoded, &self.spec);
            self.current_frame_offset = 0;
        }
        let sample = *self.buffer.samples().get(self.current_frame_offset)?;
        self.current_frame_offset += 1;
        Some(sample)
    }
}

impl Source for SizedDecoder {
    fn current_frame_len(&self) -> Option<usize> {
        Some(self.buffer.samples().len())
    }

    fn channels(&self) -> u16 {
        self.spec.channels.count() as u16
    }

    fn sample_rate(&self) -> u32 {
        self.spec.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        self.total_duration.map(|Time { seconds, frac }| Duration::from_secs(seconds) + Duration::from_secs_f64(frac))
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let beyond_end = self.total_duration().is_some_and(|d| d.saturating_sub(pos).as_millis() < 1);
        let time = if beyond_end {
            // Some decoders can only seek to just before the end.
            let Time { mut seconds, mut frac } = self.total_duration.expect("checked above");
            frac -= 0.0001;
            if frac < 0.0 {
                seconds = seconds.saturating_sub(1);
                frac = 1.0 - frac;
            }
            Time { seconds, frac }
        } else {
            pos.as_secs_f64().into()
        };
        // Keep the next sample on the right channel.
        let to_skip = self.current_frame_offset % self.channels() as usize;
        let seek = self
            .format
            .seek(SeekMode::Accurate, SeekTo::Time { time, track_id: None })
            .map_err(|e| SeekError::Other(Box::new(e)))?;
        self.refine_position(seek).map_err(|e| SeekError::Other(Box::new(e)))?;
        self.current_frame_offset += to_skip;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::local_input::LocalFsInput;

    /// ffmpeg's default layout: `mdat` first, `moov` last — what made rodio panic.
    fn fixture() -> Box<dyn MediaInput> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tone-moov-at-end.m4a");
        LocalFsInput::open(&path).unwrap()
    }

    #[test]
    fn sniffs_mp4_and_leaves_the_stream_at_the_start() {
        let mut f = fixture();
        assert_eq!(needs_length(&mut *f), Some("m4a"));
        let mut first = [0u8; 4];
        f.read_exact(&mut first).unwrap();
        assert_ne!(&first, b"\0\0\0\0");
        struct Mem(std::io::Cursor<Vec<u8>>);
        impl Read for Mem {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(b)
            }
        }
        impl Seek for Mem {
            fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
                self.0.seek(p)
            }
        }
        impl MediaInput for Mem {}
        let mut not_mp4 = Mem(std::io::Cursor::new(b"ID3\x04 and then some mp3 bytes".to_vec()));
        assert_eq!(needs_length(&mut not_mp4), None);
    }

    #[test]
    fn decodes_a_file_with_moov_at_the_end() {
        let dec = SizedDecoder::new(fixture(), "m4a").expect("decodes");
        assert_eq!((dec.channels(), dec.sample_rate()), (1, 22_050));
        let secs = dec.total_duration().expect("has a duration").as_secs_f32();
        assert!((secs - 1.0).abs() < 0.1, "{secs}");
        let samples: Vec<i16> = dec.collect();
        assert!((samples.len() as f32 / 22_050.0 - 1.0).abs() < 0.1, "{}", samples.len());
        assert!(samples.iter().any(|s| s.abs() > 3000), "should be audible");
    }

    #[test]
    fn seeks_inside_the_file() {
        let mut dec = SizedDecoder::new(fixture(), "m4a").unwrap();
        for _ in 0..1000 {
            dec.next();
        }
        dec.try_seek(Duration::from_millis(500)).expect("seek");
        let left = dec.count();
        assert!((left as f32 / 22_050.0 - 0.5).abs() < 0.1, "{left}");
        let mut again = SizedDecoder::new(fixture(), "m4a").unwrap();
        // Past the end: lands just before it instead of failing.
        assert!(again.try_seek(Duration::from_secs(60)).is_ok());
    }

    #[test]
    fn plays_and_seeks_ogg() {
        let open = || {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tone.ogg");
            crate::audio::open_decoder(LocalFsInput::open(&path).unwrap()).expect("opens")
        };
        let dec = open();
        assert_eq!((dec.channels(), dec.sample_rate()), (1, 22_050));
        // Exactly 2 s: an inverted fraction made such files 4.29 s longer.
        assert_eq!(dec.total_duration().map(|d| d.as_millis()), Some(2000));
        let samples: Vec<i16> = dec.collect();
        assert!((samples.len() as f32 / 22_050.0 - 2.0).abs() < 0.1, "{}", samples.len());
        assert!(samples.iter().any(|s| s.abs() > 3000), "should be audible");

        let mut dec = open();
        dec.try_seek(Duration::from_millis(1500)).expect("seek");
        let left = dec.count();
        assert!((left as f32 / 22_050.0 - 0.5).abs() < 0.1, "{left}");
    }
}
