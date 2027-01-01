pub mod edges;
pub mod eq;
pub mod limiter;
pub mod local_input;
pub mod media_controls;
pub mod mp4;
pub mod output;
pub mod resampler;
pub mod spectrum;
pub mod stretch;

use edges::{Fader, SoftEdges};
use eq::EqSource;
use halo_core::audio_event::AudioEvent;
use halo_core::media_input::MediaInput;
use local_input::LocalFsInput;
use resampler::{PositionSource, ResampledSource};
use rodio::{Decoder, OutputStream, Sink, Source};
use serde::Serialize;
use spectrum::{SpectrumBuffer, SpectrumTap};
use stretch::{SpeedControl, SpeedSource};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often `AudioEvent::NearEnd` comes once a song is near its end.
const NEAR_END_EVERY: Duration = Duration::from_millis(250);
/// Remaining audio threshold at which the Worker emits `AudioEvent::NearEnd`.
/// Must be larger than the maximum crossfade window (12 000 ms) plus the
/// 250 ms CROSSFADE_TRIGGER_BUFFER so the app layer always has time to act.
const NEAR_END_THRESHOLD_MS: u64 = 15_000;

/// A seek starts decoding this much earlier and throws it away: an MP3 frame
/// builds on the ones before it, so the first ones after a jump are noise.
const RUN_UP_MS: u64 = 200;

/// Phones: how long an output stays open with nothing playing (an open one
/// keeps the audio hardware awake). The next play opens it again.
const PHONE_CLOSE_AFTER: Duration = Duration::from_secs(5);
/// Phones: "playing", but no sample was taken for this long: Android cut the
/// stream off (headphones pulled, another app took the output).
const PHONE_STALLED_AFTER: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Serialize, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackStatus {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerState {
    pub status: PlaybackStatus,
    pub track_id: Option<i64>,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub volume: f32,
    /// Playback speed (1.0 = normal; audiobooks only).
    pub speed: f32,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            track_id: None,
            position_ms: 0,
            duration_ms: None,
            volume: 0.75,
            speed: 1.0,
        }
    }
}

/// What the app sees of the player. What the user asked for shows at once: the
/// worker may need a moment (a phone's output is closed while nothing plays), and
/// its own account waits until it has done all of it (HAZARDS).
#[derive(Default)]
struct Shown {
    now: PlayerState,
    /// Asked for, not done yet.
    waiting: u32,
}

impl Shown {
    fn ask(&mut self, change: impl FnOnce(&mut PlayerState)) {
        change(&mut self.now);
        self.waiting += 1;
    }

    fn done(&mut self) {
        self.waiting = self.waiting.saturating_sub(1);
    }

    fn report(&mut self, real: PlayerState) {
        if self.waiting == 0 {
            self.now = real;
        }
    }
}

enum Command {
    Load {
        track_id: i64,
        path: PathBuf,
        reply: Sender<Result<(), String>>,
    },
    LoadAndCrossfade {
        track_id: i64,
        path: PathBuf,
        fade_ms: u64,
        reply: Sender<Result<(), String>>,
    },
    Pause,
    Resume,
    Stop,
    Seek {
        position_ms: u64,
        reply: Sender<Result<(), String>>,
    },
    /// Go on from `copy` of the loaded song, at the same place.
    StepAside {
        track_id: i64,
        copy: PathBuf,
        reply: Sender<Result<(), String>>,
    },
    SetVolume(f32),
    SetSpeed(f32),
    /// For the files loaded from now on.
    SetSound(eq::Sound),
    /// Reopen the output stream on the current system-default device, resuming
    /// the current track in place. Sent when the OS default output changes.
    RebuildOutput {
        reply: Sender<Result<(), String>>,
    },
}

struct CrossfadeState {
    started_at: Instant,
    duration: Duration,
}

struct Worker {
    sink: Sink,
    /// The sink's volume, and its soft end. (The `Sink`'s own volume stays 1.)
    fader: Fader,
    fading_out_sink: Option<(Sink, Fader)>,
    crossfade: Option<CrossfadeState>,
    track_id: Option<i64>,
    /// Path of the currently-loaded track, kept so the worker can re-open and
    /// resume it after the output device is rebuilt on a different device.
    current_path: Option<PathBuf>,
    duration_ms: Option<u64>,
    /// Seek position at the time of the last seek command or track load.
    seek_base_ms: u64,
    /// Channel count of the currently playing source (for position math).
    source_channels: u16,
    /// Sample counter shared with the current `PositionSource`.
    position_counter: Arc<AtomicU64>,
    /// When `AudioEvent::NearEnd` was last sent for the current track.
    near_end_sent: Option<Instant>,
    volume: f32,
    speed: Arc<SpeedControl>,
    state: Arc<Mutex<Shown>>,
    output_sample_rate: u32,
    event_tx: Sender<AudioEvent>,
    sounds: Arc<eq::Sounds>,
    /// Which of them the next file gets.
    sound: eq::Sound,
    spectrum_buf: SpectrumBuffer,
}

impl Worker {
    fn current_position_ms(&self) -> u64 {
        let samples = self.position_counter.load(Ordering::Relaxed);
        self.seek_base_ms
            + PositionSource::ms_from_samples(
                samples,
                self.source_channels,
                self.output_sample_rate,
            )
    }

    fn status(&self) -> PlaybackStatus {
        if self.track_id.is_none() {
            PlaybackStatus::Stopped
        } else if self.sink.is_paused() {
            PlaybackStatus::Paused
        } else {
            PlaybackStatus::Playing
        }
    }

    fn write_state(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.report(PlayerState {
                status: self.status(),
                track_id: self.track_id,
                position_ms: self.current_position_ms(),
                duration_ms: self.duration_ms,
                volume: self.volume,
                speed: self.speed.get(),
            });
        }
    }

    fn is_finished(&self) -> bool {
        self.track_id.is_some()
            && self.sink.empty()
            && !self.sink.is_paused()
            && self.crossfade.is_none()
    }

    fn tick_crossfade(&mut self) {
        let Some(cf) = self.crossfade.as_ref() else {
            return;
        };
        let elapsed = cf.started_at.elapsed();
        let progress = if cf.duration.is_zero() {
            1.0
        } else {
            (elapsed.as_secs_f32() / cf.duration.as_secs_f32()).clamp(0.0, 1.0)
        };
        self.fader.set_volume(self.volume * progress);
        if let Some((_, fader)) = &self.fading_out_sink {
            fader.set_volume(self.volume * (1.0 - progress));
        }
        if progress >= 1.0 {
            if let Some((out, fader)) = self.fading_out_sink.take() {
                let_go(out, fader);
            }
            self.crossfade = None;
        }
    }

    fn reset_track_state(&mut self) {
        self.track_id = None;
        self.current_path = None;
        self.duration_ms = None;
        self.seek_base_ms = 0;
        self.source_channels = 0;
        self.position_counter = Arc::new(AtomicU64::new(0));
        self.near_end_sent = None;
        if let Ok(mut buf) = self.spectrum_buf.lock() {
            buf.clear();
        }
    }
}

// ---------------------------------------------------------------------------
// AudioBackend port
// ---------------------------------------------------------------------------

/// Port for audio output. `PlayerHandle` is the desktop (rodio) implementation.
/// A fake/mock backend can be injected in tests; a native backend (AAudio, AVAudioEngine)
/// can replace it in a later phase without touching command logic.
#[allow(dead_code)]
pub trait AudioBackend: Send + Sync {
    fn load_and_play(&self, track_id: i64, path: PathBuf) -> Result<(), String>;
    fn load_and_crossfade(&self, track_id: i64, path: PathBuf, fade_ms: u64) -> Result<(), String>;
    fn pause(&self);
    fn resume(&self);
    fn stop(&self);
    fn seek(&self, position_ms: u64) -> Result<(), String>;
    fn set_volume(&self, volume: f32);
    fn snapshot(&self) -> PlayerState;
    /// Drain all pending `AudioEvent`s since the last call.
    /// Replaces the old `take_finished_flag` + `is_crossfading` poll pair.
    fn drain_events(&self) -> Vec<AudioEvent>;
}

// ---------------------------------------------------------------------------
// PlayerHandle
// ---------------------------------------------------------------------------

pub struct PlayerHandle {
    cmd_tx: Mutex<Sender<Command>>,
    state: Arc<Mutex<Shown>>,
    event_rx: Mutex<mpsc::Receiver<AudioEvent>>,
    pub sounds: Arc<eq::Sounds>,
    pub spectrum_buf: SpectrumBuffer,
    /// Output sample rate captured at startup; used for Goertzel bin math.
    spectrum_sample_rate: u32,
}

impl PlayerHandle {
    fn send(&self, cmd: Command) -> Result<(), String> {
        self.cmd_tx
            .lock()
            .map_err(|e| e.to_string())?
            .send(cmd)
            .map_err(|e| e.to_string())
    }

    /// Nobody waits for `cmd`: what it will `change` shows right away.
    fn ask(&self, cmd: Command, change: impl FnOnce(&mut PlayerState)) {
        let Ok(mut s) = self.state.lock() else { return };
        // (Sent under the lock: what was asked last is also done last.)
        if self.send(cmd).is_ok() {
            s.ask(change);
        }
    }
}

impl PlayerHandle {
    pub fn new(initial_volume: Option<f32>, sounds: Arc<eq::Sounds>) -> Result<Self, String> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<Command>();
        let now = PlayerState { volume: initial_volume.unwrap_or(0.75), ..PlayerState::default() };
        let state = Arc::new(Mutex::new(Shown { now, waiting: 0 }));
        let (event_tx, event_rx) = mpsc::channel::<AudioEvent>();

        let state_for_thread = Arc::clone(&state);
        let initial_vol = initial_volume.unwrap_or(0.75);
        let output_sample_rate = output::sample_rate();
        let sounds_for_thread = Arc::clone(&sounds);

        let spectrum_buf = spectrum::new_buffer();
        let spectrum_buf_for_worker = Arc::clone(&spectrum_buf);

        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

        std::thread::Builder::new()
            .name("halo-audio".into())
            .spawn(move || {
                let (stream, mut handle) = match output::open() {
                    Ok(t) => t,
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };
                // None: closed because nothing plays (phones only).
                let mut stream = Some(stream);
                let sink = match Sink::try_new(&handle) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = init_tx.send(Err(e.to_string()));
                        return;
                    }
                };
                sink.pause();
                let _ = init_tx.send(Ok(()));

                let mut worker = Worker {
                    sink,
                    fader: Fader::new(initial_vol),
                    fading_out_sink: None,
                    crossfade: None,
                    track_id: None,
                    current_path: None,
                    duration_ms: None,
                    seek_base_ms: 0,
                    source_channels: 0,
                    position_counter: Arc::new(AtomicU64::new(0)),
                    near_end_sent: None,
                    volume: initial_vol,
                    speed: SpeedControl::new(),
                    state: state_for_thread,
                    output_sample_rate,
                    event_tx,
                    sounds: sounds_for_thread,
                    sound: eq::Sound::default(),
                    spectrum_buf: spectrum_buf_for_worker,
                };

                let phone = output::is_phone();
                let mut idle_since = Instant::now();
                let mut moving = (0, Instant::now());

                loop {
                    // Nothing to follow while closed; commands still wake it.
                    let wait = Duration::from_millis(if stream.is_some() { 50 } else { 1000 });
                    let cmd = match cmd_rx.recv_timeout(wait) {
                        Ok(c) => Some(c),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };

                    if let Some(cmd) = cmd {
                        if stream.is_none()
                            && matches!(cmd, Command::Load { .. } | Command::LoadAndCrossfade { .. } | Command::Resume)
                        {
                            if let Err(e) = rebuild_output(&mut worker, &mut stream, &mut handle) {
                                eprintln!("{e}");
                            }
                        }
                        // (Those with a reply: the state first, the asker reads it right after.)
                        let asked = matches!(
                            cmd,
                            Command::Pause | Command::Resume | Command::Stop | Command::SetVolume(_) | Command::SetSpeed(_)
                        );
                        match cmd {
                            Command::Load { track_id, path, reply } => {
                                let result = LocalFsInput::open(&path)
                                    .and_then(|i| load_into_worker(&mut worker, &handle, track_id, i, 0, false));
                                if result.is_ok() {
                                    worker.duration_ms = file_length(&path).or(worker.duration_ms);
                                    worker.current_path = Some(path);
                                }
                                worker.write_state();
                                let _ = reply.send(result);
                            }
                            Command::LoadAndCrossfade { track_id, path, fade_ms, reply } => {
                                let result = LocalFsInput::open(&path)
                                    .and_then(|i| start_crossfade(&mut worker, &handle, track_id, i, fade_ms));
                                if result.is_ok() {
                                    worker.duration_ms = file_length(&path).or(worker.duration_ms);
                                    worker.current_path = Some(path);
                                }
                                worker.write_state();
                                let _ = reply.send(result);
                            }
                            Command::RebuildOutput { reply } => {
                                // Closed: the next play opens the new device anyway.
                                let result = if stream.is_some() {
                                    rebuild_output(&mut worker, &mut stream, &mut handle)
                                } else {
                                    Ok(())
                                };
                                worker.write_state();
                                let _ = reply.send(result);
                            }
                            Command::Pause => {
                                worker.sink.pause();
                                if let Some((out, _)) = &worker.fading_out_sink {
                                    out.pause();
                                }
                            }
                            Command::Resume => {
                                if worker.track_id.is_some() && stream.is_some() {
                                    worker.sink.play();
                                    if let Some((out, _)) = &worker.fading_out_sink {
                                        out.play();
                                    }
                                }
                            }
                            Command::Stop => {
                                if worker.sink.is_paused() {
                                    worker.sink.stop();
                                } else {
                                    worker.fader.leave();
                                }
                                if let Some((out, fader)) = worker.fading_out_sink.take() {
                                    let_go(out, fader);
                                }
                                worker.crossfade = None;
                                worker.reset_track_state();
                            }
                            Command::Seek { position_ms, reply } => {
                                let result = if worker.track_id.is_none() {
                                    Ok(())
                                } else if stream.is_none() {
                                    // The next play starts from here.
                                    worker.seek_base_ms = position_ms;
                                    worker.position_counter = Arc::new(AtomicU64::new(0));
                                    Ok(())
                                } else if let (Some(tid), Some(path)) =
                                    (worker.track_id, worker.current_path.clone())
                                {
                                    // Always the file anew, never `Sink::try_seek`: that cuts the
                                    // sound mid-wave, decodes on the output's thread, and waits
                                    // for ever if Android has just cut the output off (HAZARDS).
                                    let result = load_at(&mut worker, &handle, tid, &path, position_ms);
                                    result.map_err(|e| format!("seek: {e}"))
                                } else {
                                    Err("seek: no current track".to_string())
                                };
                                worker.write_state();
                                let _ = reply.send(result);
                            }
                            Command::StepAside { track_id, copy, reply } => {
                                // (With the output closed no file is open: the next play opens it.)
                                let path = worker.current_path.clone().filter(|_| worker.track_id == Some(track_id) && stream.is_some());
                                let result = match path {
                                    Some(path) => {
                                        let at = worker.current_position_ms();
                                        load_from(&mut worker, &handle, track_id, &path, &copy, at)
                                    }
                                    None => Ok(()),
                                };
                                worker.write_state();
                                let _ = reply.send(result);
                            }
                            Command::SetSpeed(v) => worker.speed.set(v),
                            Command::SetSound(v) => worker.sound = v,
                            Command::SetVolume(v) => {
                                let clamped = v.clamp(0.0, 1.0);
                                worker.volume = clamped;
                                if worker.crossfade.is_none() {
                                    worker.fader.set_volume(clamped);
                                }
                            }
                        }
                        if let (true, Ok(mut s)) = (asked, worker.state.lock()) {
                            s.done();
                        }
                    }

                    worker.tick_crossfade();

                    // Tell the app again and again that the end is near: how near is
                    // near enough for a crossfade is its business.
                    if worker.near_end_sent.is_none_or(|at| at.elapsed() >= NEAR_END_EVERY) {
                        if let (Some(tid), Some(duration_ms)) = (worker.track_id, worker.duration_ms) {
                            if worker.status() == PlaybackStatus::Playing {
                                let pos = worker.current_position_ms();
                                let remaining = duration_ms.saturating_sub(pos);
                                if remaining <= NEAR_END_THRESHOLD_MS && remaining > 0 {
                                    let _ = worker.event_tx.send(AudioEvent::NearEnd {
                                        track_id: tid,
                                        remaining_ms: remaining,
                                    });
                                    worker.near_end_sent = Some(Instant::now());
                                }
                            }
                        }
                    }

                    if worker.is_finished() {
                        if let Some(tid) = worker.track_id {
                            let _ = worker.event_tx.send(AudioEvent::TrackFinished { track_id: tid });
                        }
                        worker.sink.stop();
                        worker.reset_track_state();
                    }

                    if phone && stream.is_some() {
                        if worker.status() == PlaybackStatus::Playing {
                            idle_since = Instant::now();
                            let taken = worker.position_counter.load(Ordering::Relaxed);
                            if taken != moving.0 || worker.sink.empty() {
                                moving = (taken, Instant::now());
                            } else if moving.1.elapsed() > PHONE_STALLED_AFTER {
                                eprintln!("the output stalled: opening it again");
                                if let Err(e) = rebuild_output(&mut worker, &mut stream, &mut handle) {
                                    eprintln!("{e}");
                                }
                                moving = (0, Instant::now());
                            }
                        } else {
                            moving.1 = Instant::now();
                            if idle_since.elapsed() > PHONE_CLOSE_AFTER {
                                worker.fading_out_sink = None;
                                worker.crossfade = None;
                                stream = None;
                            }
                        }
                    }

                    worker.write_state();
                }
            })
            .map_err(|e| e.to_string())?;

        init_rx.recv().map_err(|e| e.to_string())??;

        Ok(Self {
            cmd_tx: Mutex::new(cmd_tx),
            state,
            event_rx: Mutex::new(event_rx),
            sounds,
            spectrum_buf,
            spectrum_sample_rate: output_sample_rate,
        })
    }

    pub fn snapshot(&self) -> PlayerState {
        self.state.lock().map(|s| s.now.clone()).unwrap_or_default()
    }

    /// Returns 24 frequency-band magnitudes in [0, 1] for the current frame.
    /// Returns all-zeros when not playing so bars decay naturally on the frontend.
    pub fn compute_spectrum(&self) -> Vec<f32> {
        if self.snapshot().status != PlaybackStatus::Playing {
            return vec![0.0; spectrum::NUM_BANDS];
        }
        spectrum::compute_bands(&self.spectrum_buf, self.spectrum_sample_rate)
    }

    pub fn drain_events(&self) -> Vec<AudioEvent> {
        let Ok(rx) = self.event_rx.lock() else { return vec![] };
        let mut events = Vec::new();
        while let Ok(e) = rx.try_recv() {
            events.push(e);
        }
        events
    }

    pub fn load_and_play(&self, track_id: i64, path: PathBuf) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.send(Command::Load { track_id, path, reply: tx })?;
        rx.recv().map_err(|e| e.to_string())?
    }

    pub fn load_and_crossfade(&self, track_id: i64, path: PathBuf, fade_ms: u64) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.send(Command::LoadAndCrossfade { track_id, path, fade_ms, reply: tx })?;
        rx.recv().map_err(|e| e.to_string())?
    }

    pub fn pause(&self) {
        self.ask(Command::Pause, |s| {
            if s.track_id.is_some() {
                s.status = PlaybackStatus::Paused;
            }
        });
    }

    pub fn resume(&self) {
        self.ask(Command::Resume, |s| {
            if s.track_id.is_some() {
                s.status = PlaybackStatus::Playing;
            }
        });
    }

    pub fn stop(&self) {
        self.ask(Command::Stop, |s| {
            *s = PlayerState { volume: s.volume, speed: s.speed, ..PlayerState::default() };
        });
    }

    pub fn seek(&self, position_ms: u64) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.send(Command::Seek { position_ms, reply: tx })?;
        rx.recv().map_err(|e| e.to_string())?
    }

    /// Before something writes into the song's file: when it is the loaded one,
    /// go on from a copy in `dir`. The decoder reads as it plays, and a tag that
    /// grows moves the sound to another place in the file (HAZARDS).
    pub fn step_aside(&self, track_id: i64, path: &Path, dir: &Path) {
        if self.snapshot().track_id != Some(track_id) {
            return;
        }
        let copy = dir.join(format!("playing-{}", path.file_name().unwrap_or_default().to_string_lossy()));
        let gone = std::fs::create_dir_all(dir).and_then(|()| std::fs::copy(path, &copy)).map_err(|e| e.to_string());
        let gone = gone.and_then(|_| {
            let (tx, rx) = mpsc::channel();
            self.send(Command::StepAside { track_id, copy: copy.clone(), reply: tx })?;
            rx.recv().map_err(|e| e.to_string())?
        });
        if let Err(e) = gone {
            eprintln!("the playing song can't step aside: {e}");
        }
        // Read on through the open file. (Windows keeps it until then: the next
        // copy, or the next start, takes it away.)
        let _ = std::fs::remove_file(&copy);
    }

    pub fn set_volume(&self, volume: f32) {
        self.ask(Command::SetVolume(volume), |s| s.volume = volume.clamp(0.0, 1.0));
    }

    /// Playback speed, 0.5 – 3.0 (pitch stays); music always plays at 1.0.
    pub fn set_speed(&self, speed: f32) {
        self.ask(Command::SetSpeed(speed), |s| s.speed = speed);
    }

    /// The equalizer of the files loaded from now on.
    pub fn set_sound(&self, sound: eq::Sound) {
        let _ = self.send(Command::SetSound(sound));
    }

    /// Reopen the output on the current system-default device, resuming the
    /// current track in place. Called when the OS default output changes.
    pub fn rebuild_output(&self) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.send(Command::RebuildOutput { reply: tx })?;
        rx.recv().map_err(|e| e.to_string())?
    }
}

impl AudioBackend for PlayerHandle {
    fn load_and_play(&self, track_id: i64, path: PathBuf) -> Result<(), String> {
        self.load_and_play(track_id, path)
    }
    fn load_and_crossfade(&self, track_id: i64, path: PathBuf, fade_ms: u64) -> Result<(), String> {
        self.load_and_crossfade(track_id, path, fade_ms)
    }
    fn pause(&self) { self.pause() }
    fn resume(&self) { self.resume() }
    fn stop(&self) { self.stop() }
    fn seek(&self, position_ms: u64) -> Result<(), String> { self.seek(position_ms) }
    fn set_volume(&self, volume: f32) { self.set_volume(volume) }
    fn snapshot(&self) -> PlayerState { self.snapshot() }
    fn drain_events(&self) -> Vec<AudioEvent> { self.drain_events() }
}

// ---------------------------------------------------------------------------
// Worker helpers
// ---------------------------------------------------------------------------

/// A decoder for any supported file. MP4 / M4A / M4B and OGG go through our own decoder
/// (rodio's panics on them, see `mp4`); a decoder that panics on some other odd
/// file must not take the audio thread (or a worker) down, so that becomes an error.
pub fn open_decoder(mut input: Box<dyn MediaInput>) -> Result<Box<dyn Source<Item = i16> + Send>, String> {
    type Opened = Result<Box<dyn Source<Item = i16> + Send>, String>;
    let own = mp4::needs_length(&mut *input);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Opened {
        match own {
            Some(extension) => Ok(Box::new(mp4::SizedDecoder::new(input, extension)?)),
            None => Ok(Box::new(Decoder::new(input).map_err(|e| format!("decode: {e}"))?)),
        }
    }))
    .unwrap_or_else(|_| Err("decode: the decoder crashed on this file".into()))
}

fn decode_resampled(
    decoder: Box<dyn Source<Item = i16> + Send>,
    output_rate: u32,
    counter: Arc<AtomicU64>,
    eq_state: Arc<eq::EqState>,
    spectrum_buf: SpectrumBuffer,
    skip_ms: u64,
    speed: Arc<SpeedControl>,
) -> Result<(SpectrumTap<limiter::Limiter<eq::StereoExpander>>, Option<u64>), String> {
    let duration_ms = decoder.total_duration().map(|d| d.as_millis() as u64);
    // Apply the skip BEFORE PositionSource so the counter only counts post-seek samples.
    // skip_duration decodes and throws away right here, on the worker's thread: slow for
    // a long skip, but what is playing goes on meanwhile.
    let converted: Box<dyn Source<Item = f32> + Send> = if skip_ms > 0 {
        Box::new(decoder.convert_samples::<f32>().skip_duration(Duration::from_millis(skip_ms)))
    } else {
        Box::new(decoder.convert_samples::<f32>())
    };
    let resampled = ResampledSource::new(converted, output_rate);
    let position = PositionSource::new(resampled, counter);
    let stretched = SpeedSource::new(position, speed);
    let eq = EqSource::new(stretched, Arc::clone(&eq_state));
    let expander = eq::StereoExpander::new(eq, eq_state);
    let limited = limiter::Limiter::new(expander);
    Ok((SpectrumTap::new(limited, spectrum_buf), duration_ms))
}

/// Reopen the output stream on the current system-default device, then resume
/// the in-progress track at its current position (preserving paused state and
/// volume). The new device may run at a different sample rate, so the track is
/// re-decoded fresh against `output::sample_rate()`.
fn rebuild_output(
    worker: &mut Worker,
    stream: &mut Option<OutputStream>,
    handle: &mut rodio::OutputStreamHandle,
) -> Result<(), String> {
    // Snapshot playback state before tearing down the old device.
    let track_id = worker.track_id;
    let path = worker.current_path.clone();
    let pos = worker.current_position_ms();

    // Open the new system-default device first; bail without disrupting
    // playback if it fails (e.g. transient "no default device" during switch).
    let (new_stream, new_handle) =
        output::open().map_err(|e| format!("reopen output: {e}"))?;
    let new_rate = output::sample_rate();

    // Tear down sinks bound to the old stream, which is about to be dropped.
    worker.sink.stop();
    if let Some((out, _)) = worker.fading_out_sink.take() {
        out.stop();
    }
    worker.crossfade = None;

    *stream = Some(new_stream);
    *handle = new_handle;
    worker.output_sample_rate = new_rate;

    match (track_id, path) {
        (Some(tid), Some(path)) => {
            if let Ok(mut buf) = worker.spectrum_buf.lock() { buf.clear(); }
            load_at(worker, handle, tid, &path, pos)?;
        }
        _ => {
            // Idle: give the worker a fresh paused sink on the new device.
            let sink = Sink::try_new(handle).map_err(|e| e.to_string())?;
            sink.pause();
            worker.sink = sink;
        }
    }
    Ok(())
}

/// The file's length by its own headers. The decoder's isn't to be trusted:
/// rodio 0.20 gets the part after the full seconds wrong (up to 4 s too long),
/// and has none for some files.
fn file_length(path: &Path) -> Option<u64> {
    use lofty::file::AudioFile;
    let options = lofty::config::ParseOptions::new().read_tags(false).read_cover_art(false);
    let file = lofty::probe::Probe::open(path).ok()?.options(options).guess_file_type().ok()?.read().ok()?;
    Some(file.properties().duration().as_millis() as u64).filter(|ms| *ms > 0)
}

/// Load a file and start it at `position_ms`, still paused if it was. The seek
/// happens before the output sees the file, so it never waits for the output.
fn load_at(
    worker: &mut Worker,
    handle: &rodio::OutputStreamHandle,
    track_id: i64,
    path: &Path,
    position_ms: u64,
) -> Result<(), String> {
    load_from(worker, handle, track_id, path, path, position_ms)
}

/// The song at `path`, read from `file`: itself or a copy.
fn load_from(
    worker: &mut Worker,
    handle: &rodio::OutputStreamHandle,
    track_id: i64,
    path: &Path,
    file: &Path,
    position_ms: u64,
) -> Result<(), String> {
    let was_paused = worker.sink.is_paused();
    let length = if worker.current_path.as_deref() == Some(path) { worker.duration_ms } else { file_length(path) };
    let mut decoder = open_decoder(LocalFsInput::open(file)?)?;
    let run_up = position_ms.min(RUN_UP_MS);
    if position_ms > 0 && decoder.try_seek(Duration::from_millis(position_ms - run_up)).is_ok() {
        load_decoder(worker, handle, track_id, decoder, position_ms, run_up, was_paused)?;
    } else {
        // Not seekable (e.g. FLAC without a SEEKTABLE): from a fresh decoder, as
        // the failed seek may have moved this one.
        load_into_worker(worker, handle, track_id, LocalFsInput::open(file)?, position_ms, was_paused)?;
    }
    worker.duration_ms = length.or(worker.duration_ms);
    worker.current_path = Some(path.to_path_buf());
    Ok(())
}

fn load_into_worker(
    worker: &mut Worker,
    handle: &rodio::OutputStreamHandle,
    track_id: i64,
    input: Box<dyn MediaInput>,
    skip_ms: u64,
    paused: bool,
) -> Result<(), String> {
    load_decoder(worker, handle, track_id, open_decoder(input)?, skip_ms, skip_ms, paused)
}

/// Fades a sound out beside what comes next; after that it is gone.
fn let_go(sink: Sink, fader: Fader) {
    if sink.is_paused() {
        sink.stop();
    } else {
        fader.leave();
        sink.detach();
    }
}

/// `start_ms`: where in the file it starts; `skip_ms`: how much of that is
/// still to be decoded and thrown away.
fn load_decoder(
    worker: &mut Worker,
    handle: &rodio::OutputStreamHandle,
    track_id: i64,
    decoder: Box<dyn Source<Item = i16> + Send>,
    start_ms: u64,
    skip_ms: u64,
    paused: bool,
) -> Result<(), String> {
    let counter = Arc::new(AtomicU64::new(0));
    let eq = Arc::clone(worker.sounds.of(worker.sound));
    let fader = Fader::new(worker.volume);
    let (source, duration_ms) = decode_resampled(decoder, worker.output_sample_rate, counter.clone(), eq, Arc::clone(&worker.spectrum_buf), skip_ms, Arc::clone(&worker.speed))?;
    let source = SoftEdges::new(source, fader.clone(), start_ms > 0);
    let channels = source.channels();

    let new_sink = Sink::try_new(handle).map_err(|e| e.to_string())?;
    if paused {
        new_sink.pause();
    }
    new_sink.append(source);

    if let Some((out, fader)) = worker.fading_out_sink.take() {
        let_go(out, fader);
    }
    worker.crossfade = None;
    let_go(std::mem::replace(&mut worker.sink, new_sink), std::mem::replace(&mut worker.fader, fader));
    worker.track_id = Some(track_id);
    worker.duration_ms = duration_ms;
    worker.seek_base_ms = start_ms;
    worker.source_channels = channels;
    worker.position_counter = counter;
    worker.near_end_sent = None;
    Ok(())
}

fn start_crossfade(
    worker: &mut Worker,
    handle: &rodio::OutputStreamHandle,
    track_id: i64,
    input: Box<dyn MediaInput>,
    fade_ms: u64,
) -> Result<(), String> {
    if fade_ms == 0 || worker.track_id.is_none() {
        return load_into_worker(worker, handle, track_id, input, 0, false);
    }

    let counter = Arc::new(AtomicU64::new(0));
    let eq = Arc::clone(worker.sounds.of(worker.sound));
    let fader = Fader::new(0.0);
    let (source, duration_ms) = decode_resampled(open_decoder(input)?, worker.output_sample_rate, counter.clone(), eq, Arc::clone(&worker.spectrum_buf), 0, Arc::clone(&worker.speed))?;
    let source = SoftEdges::new(source, fader.clone(), false);
    let channels = source.channels();

    let new_sink = Sink::try_new(handle).map_err(|e| e.to_string())?;
    new_sink.append(source);
    if worker.sink.is_paused() {
        new_sink.pause();
    }

    // Never keep more than two sinks at once.
    if let Some((out, fader)) = worker.fading_out_sink.take() {
        let_go(out, fader);
    }

    let old_sink = std::mem::replace(&mut worker.sink, new_sink);
    let old_fader = std::mem::replace(&mut worker.fader, fader);
    worker.fading_out_sink = Some((old_sink, old_fader));

    worker.crossfade = Some(CrossfadeState {
        started_at: Instant::now(),
        duration: Duration::from_millis(fade_ms),
    });
    worker.track_id = Some(track_id);
    worker.duration_ms = duration_ms;
    worker.seek_base_ms = 0;
    worker.source_channels = channels;
    worker.position_counter = counter;
    worker.near_end_sent = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud a tone comes out, against how it went in, in dB.
    fn heard(hz: f32, eq: &Arc<eq::EqState>) -> f32 {
        let wave = |i: usize| (i as f32 / 48_000.0 * hz * std::f32::consts::TAU).sin();
        let tone: Vec<i16> = (0..48_000).flat_map(|i| [(wave(i) * 3000.0) as i16; 2]).collect();
        let source = Box::new(rodio::buffer::SamplesBuffer::new(2, 48_000, tone));
        let (out, _) = decode_resampled(source, 48_000, Arc::default(), Arc::clone(eq), Arc::default(), 0, SpeedControl::new()).unwrap();
        // (The second half: the filters have settled.)
        let late: Vec<f32> = out.skip(48_000).collect();
        let rms = (late.iter().map(|s| s * s).sum::<f32>() / late.len() as f32).sqrt();
        20.0 * (rms / (3000.0 / 32_768.0 / 2f32.sqrt())).log10()
    }

    #[test]
    fn what_was_asked_shows_until_all_of_it_is_done() {
        let real = |status| PlayerState { status, track_id: Some(1), ..PlayerState::default() };
        let mut s = Shown { now: real(PlaybackStatus::Playing), waiting: 0 };
        s.ask(|p| p.status = PlaybackStatus::Paused);
        assert_eq!(s.now.status, PlaybackStatus::Paused, "at once");
        s.report(real(PlaybackStatus::Playing));
        assert_eq!(s.now.status, PlaybackStatus::Paused, "the worker hasn't got to it yet");
        s.ask(|p| p.status = PlaybackStatus::Playing);
        s.done();
        s.report(real(PlaybackStatus::Paused));
        assert_eq!(s.now.status, PlaybackStatus::Playing, "the second tap still waits");
        s.done();
        s.report(real(PlaybackStatus::Paused));
        assert_eq!(s.now.status, PlaybackStatus::Paused, "it couldn't play: shown as it is");
    }

    #[test]
    fn each_band_does_what_its_slider_says() {
        for (i, hz) in eq::BAND_FREQS.into_iter().enumerate() {
            let state = Arc::new(eq::EqState::new());
            assert!(heard(hz, &state).abs() < 0.1, "flat at {hz} Hz");
            for db in [12.0, 6.0, -6.0] {
                state.set_gain_db(i, db);
                let got = heard(hz, &state);
                assert!((got - db).abs() < 0.3, "{db} dB at {hz} Hz: {got}");
                // Three octaves away it is hardly heard.
                let far = if hz < 800.0 { hz * 8.0 } else { hz / 8.0 };
                assert!(heard(far, &state).abs() < 0.7, "{db} dB at {hz} Hz changes {far} Hz");
            }
            state.set_bypass(true);
            assert!(heard(hz, &state).abs() < 0.1, "switched off at {hz} Hz");
        }
    }

    #[test]
    fn bass_treble_and_clarity_do_what_they_say() {
        let state = Arc::new(eq::EqState::new());
        // Also with the equalizer off.
        state.set_bypass(true);
        for db in [10.0, 5.0, -10.0] {
            state.set_tone([db, 0.0]);
            assert!((heard(30.0, &state) - db).abs() < 0.3, "bass {db}: {}", heard(30.0, &state));
            assert!(heard(1000.0, &state).abs() < 0.3 && heard(8000.0, &state).abs() < 0.1, "only the bass");
            state.set_tone([0.0, db]);
            assert!((heard(18_000.0, &state) - db).abs() < 0.3, "treble {db}: {}", heard(18_000.0, &state));
            assert!(heard(1000.0, &state).abs() < 0.3 && heard(60.0, &state).abs() < 0.1, "only the treble");
        }
        state.set_tone([0.0; 2]);
        let mut before = 0.0;
        for clarity in [eq::Clarity::Normal, eq::Clarity::Strong] {
            state.set_clarity(clarity);
            assert!(heard(40.0, &state) < before - 3.0, "less rumble");
            assert!(heard(3000.0, &state) > -before / 2.0 + 2.0, "more consonants");
            before = heard(40.0, &state);
        }
        state.set_compare(true);
        assert!(heard(40.0, &state).abs() < 0.01, "as recorded");
    }

    /// Settings changed while a tone plays: no click, and as recorded is exactly that.
    #[test]
    fn a_changed_setting_glides() {
        let wave = |i: usize| (i as f32 / 48_000.0 * 100.0 * std::f32::consts::TAU).sin() * 0.3;
        let tone: Vec<i16> = (0..96_000).flat_map(|i| [(wave(i) * 32_768.0) as i16, (wave(i) * 9_000.0) as i16]).collect();
        let recorded: Vec<f32> = tone.iter().map(|s| *s as f32 / 32_768.0).collect();
        let state = Arc::new(eq::EqState::new());
        let source = Box::new(rodio::buffer::SamplesBuffer::new(2, 48_000, tone));
        let (mut out, _) = decode_resampled(source, 48_000, Arc::default(), Arc::clone(&state), Arc::default(), 0, SpeedControl::new()).unwrap();
        let mut heard: Vec<f32> = vec![];
        for part in 0..4 {
            match part {
                1 => {
                    state.set_tone([10.0, -10.0]);
                    state.set_stereo_enabled(true);
                    state.set_stereo_width(2.0);
                }
                2 => state.set_compare(true),
                3 => state.set_compare(false),
                _ => {}
            }
            heard.extend(out.by_ref().take(48_000));
        }
        assert!(heard[..46_000] == recorded[..46_000], "nothing set");
        assert!(heard[120_000..143_000] == recorded[120_000..143_000], "compared");
        assert!(heard[150_000..].iter().fold(0f32, |a, s| a.max(s.abs())) > 0.6, "boosted again");
        // A 100 Hz wave of this size is smooth: a click sticks out of it.
        let bend = heard.chunks(2).map(|f| f[0]).collect::<Vec<_>>().windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0f32, f32::max);
        assert!(bend < 0.002, "{bend}");
    }

    /// Plays HALO_CLICK_FILE and seeks about in it, for recording what comes out
    /// (HAZARDS, "Clicks when seeking"). HALO_CLICK_PHONE=1: the way a phone does it.
    #[test]
    #[ignore = "needs an output that records"]
    fn seek_about() {
        let file = PathBuf::from(std::env::var("HALO_CLICK_FILE").unwrap());
        if std::env::var("HALO_CLICK_PHONE").is_ok() {
            output::set_route(output::Route { name: "test".into(), sample_rate: 48_000 });
        }
        let player = PlayerHandle::new(Some(1.0), Arc::default()).unwrap();
        player.load_and_play(1, file).unwrap();
        for ms in [20_003, 5_001, 40_002, 10_004, 30_001, 50_003] {
            std::thread::sleep(Duration::from_millis(700));
            player.seek(ms).unwrap();
        }
        std::thread::sleep(Duration::from_millis(900));
    }

    /// The same for a book's speed, changed while it plays: 1.5 s each.
    #[test]
    #[ignore = "needs an output that records"]
    fn speed_about() {
        let file = PathBuf::from(std::env::var("HALO_CLICK_FILE").unwrap());
        if std::env::var("HALO_CLICK_PHONE").is_ok() {
            output::set_route(output::Route { name: "test".into(), sample_rate: 48_000 });
        }
        let player = PlayerHandle::new(Some(1.0), Arc::default()).unwrap();
        player.load_and_play(1, file).unwrap();
        for speed in [1.0, 0.5, 1.25, 2.0, 3.0] {
            player.set_speed(speed);
            std::thread::sleep(Duration::from_millis(1500));
        }
    }

    /// A cover written into the song that plays, bigger each time. HALO_CLICK_STAY=1:
    /// without stepping aside, to hear why it must.
    #[test]
    #[ignore = "needs an output that records"]
    fn tags_about() {
        let from = PathBuf::from(std::env::var("HALO_CLICK_FILE").unwrap());
        let dir = std::env::temp_dir().join(format!("halo-tags-about-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(from.file_name().unwrap());
        std::fs::copy(&from, &file).unwrap();
        let player = PlayerHandle::new(Some(1.0), Arc::default()).unwrap();
        player.load_and_play(1, file.clone()).unwrap();
        for (i, size) in [200_000usize, 900_000, 1_000].into_iter().enumerate() {
            std::thread::sleep(Duration::from_millis(1200));
            let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
            picture.resize(size, 7);
            let art = dir.join(format!("{i}.png"));
            std::fs::write(&art, picture).unwrap();
            if std::env::var("HALO_CLICK_STAY").is_err() {
                player.step_aside(1, &file, &dir);
            }
            let cover = halo_tags::Value::Pictures(vec![(art.to_string_lossy().into_owned(), 3)]);
            halo_tags::write(&file.to_string_lossy(), &[(halo_tags::Field::Cover, cover)]).unwrap();
        }
        std::thread::sleep(Duration::from_millis(1200));
        let _ = std::fs::remove_dir_all(dir);
    }
}
