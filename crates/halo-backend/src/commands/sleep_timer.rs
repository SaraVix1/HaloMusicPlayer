use crate::audio::PlayerHandle;
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use crate::backend::{Backend, BackendEvent};

const FADE_SECS: u64 = 10;
const FADE_DUR: Duration = Duration::from_secs(FADE_SECS);

pub struct SleepTimerInner {
    pub active: bool,
    pub end_of_song: bool,
    pub deadline: Option<Instant>,
    pub fade: bool,
    pub fade_started_at: Option<Instant>,
    pub pre_fade_volume: f32,
    /// To the end of the song: what was left of it when the fade began.
    pub fade_ms: u64,
}

impl SleepTimerInner {
    fn reset(&mut self) {
        self.active = false;
        self.end_of_song = false;
        self.deadline = None;
        self.fade = false;
        self.fade_started_at = None;
        self.pre_fade_volume = 0.75;
        self.fade_ms = 0;
    }
}

pub struct SleepTimer(pub Mutex<SleepTimerInner>);

impl Default for SleepTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl SleepTimer {
    pub fn new() -> Self {
        Self(Mutex::new(SleepTimerInner {
            active: false,
            end_of_song: false,
            deadline: None,
            fade: false,
            fade_started_at: None,
            pre_fade_volume: 0.75,
            fade_ms: 0,
        }))
    }
}

#[derive(Debug, Serialize, Clone)]
pub struct SleepTimerInfo {
    pub active: bool,
    pub end_of_song: bool,
    pub remaining_secs: Option<u64>,
    pub fade: bool,
}

pub fn get_info(st: &SleepTimerInner) -> SleepTimerInfo {
    if !st.active {
        return SleepTimerInfo {
            active: false,
            end_of_song: false,
            remaining_secs: None,
            fade: false,
        };
    }
    let remaining_secs = st.deadline.map(|d| {
        let now = Instant::now();
        if d > now { (d - now).as_secs() } else { 0 }
    });
    SleepTimerInfo {
        active: true,
        end_of_song: st.end_of_song,
        remaining_secs,
        fade: st.fade,
    }
}

fn emit_info(app: &Backend) {
    if let Ok(st) = app.state::<SleepTimer>().0.lock() {
        app.emit(BackendEvent::SleepTimer(get_info(&st)));
    }
}

pub fn set_sleep_timer(app: Backend, minutes: u64, fade: bool) -> Result<(), String> {
    {
        let timer = app.state::<SleepTimer>();
        let mut st = timer.0.lock().map_err(|e| e.to_string())?;
        st.reset();
        st.active = true;
        st.end_of_song = false;
        st.fade = fade;
        st.deadline = Some(Instant::now() + Duration::from_secs(minutes * 60));
    }
    emit_info(&app);
    Ok(())
}

pub fn set_sleep_timer_end_of_song(app: Backend, fade: bool) -> Result<(), String> {
    {
        let timer = app.state::<SleepTimer>();
        let mut st = timer.0.lock().map_err(|e| e.to_string())?;
        st.reset();
        st.active = true;
        st.end_of_song = true;
        st.fade = fade;
    }
    emit_info(&app);
    Ok(())
}

pub fn cancel_sleep_timer(app: Backend) -> Result<(), String> {
    {
        let timer = app.state::<SleepTimer>();
        let player = app.state::<PlayerHandle>();
        let mut st = timer.0.lock().map_err(|e| e.to_string())?;
        if st.fade_started_at.is_some() {
            player.set_volume(st.pre_fade_volume);
        }
        st.reset();
    }
    emit_info(&app);
    Ok(())
}

pub fn get_sleep_timer(timer: &SleepTimer) -> Result<SleepTimerInfo, String> {
    let st = timer.0.lock().map_err(|e| e.to_string())?;
    Ok(get_info(&st))
}

/// Set to stop when the current song ends.
pub fn waits_for_song_end(app: &Backend) -> bool {
    app.state::<SleepTimer>().0.lock().is_ok_and(|st| st.active && st.end_of_song)
}

/// Called every 250 ms by the ticker. Drives the deadline countdown and fade-out volume ramp.
pub fn tick(app: &Backend) {
    let timer = app.state::<SleepTimer>();
    let player = app.state::<PlayerHandle>();

    let mut st = match timer.0.lock() {
        Ok(g) => g,
        Err(_) => return,
    };

    if !st.active {
        return;
    }

    if st.end_of_song {
        // Quieter over the last FADE_SECS, or what is left of the song: silent at
        // its end, whatever is seeked meanwhile.
        let snap = player.snapshot();
        if let (true, Some(_), Some(dur)) = (st.fade, snap.track_id, snap.duration_ms) {
            let remaining = dur.saturating_sub(snap.position_ms);
            if st.fade_started_at.is_none() && remaining > 0 && remaining <= FADE_SECS * 1000 {
                st.fade_started_at = Some(Instant::now());
                st.pre_fade_volume = snap.volume;
                st.fade_ms = remaining;
            }
            if st.fade_started_at.is_some() {
                let left = (remaining as f32 / st.fade_ms.max(1) as f32).min(1.0);
                player.set_volume(st.pre_fade_volume * left);
            }
        }
        return; // actual stop handled in handle_track_end()
    }

    // Fixed-deadline mode
    let Some(deadline) = st.deadline else {
        return;
    };
    let now = Instant::now();

    // Enter fade phase when within FADE_SECS of the deadline.
    if st.fade && st.fade_started_at.is_none() && now + FADE_DUR >= deadline {
        let snap = player.snapshot();
        st.fade_started_at = Some(now);
        st.pre_fade_volume = snap.volume;
    }

    if let Some(started) = st.fade_started_at {
        let progress =
            (started.elapsed().as_millis() as f32 / FADE_DUR.as_millis() as f32).min(1.0);
        player.set_volume((st.pre_fade_volume * (1.0 - progress)).max(0.0));
    }

    if now >= deadline {
        let pre_fade = st.pre_fade_volume;
        let was_fading = st.fade_started_at.is_some();
        st.reset();
        drop(st);
        // Paused, not stopped: the song keeps its place, and the next launch doesn't
        // start by itself. The waits let the glide reach silence, and the pause reach
        // the sound, before the volume comes back.
        if was_fading {
            std::thread::sleep(Duration::from_millis(100));
        }
        player.pause();
        if was_fading {
            std::thread::sleep(Duration::from_millis(100));
            player.set_volume(pre_fade);
        }
        emit_info(app);
        // player-state is re-emitted by the ticker loop immediately after this returns
    }
}

/// Called from `on_track_finished` when a track ends naturally.
/// Returns true if the sleep timer consumed the end — caller must NOT load the next track.
pub fn handle_track_end(app: &Backend) -> bool {
    let timer = app.state::<SleepTimer>();
    let player = app.state::<PlayerHandle>();

    let mut st = match timer.0.lock() {
        Ok(g) => g,
        Err(_) => return false,
    };

    if !st.active || !st.end_of_song {
        return false;
    }

    let pre_fade = if st.fade_started_at.is_some() {
        st.pre_fade_volume
    } else {
        player.snapshot().volume
    };
    st.reset();
    drop(st);
    player.stop();
    player.set_volume(pre_fade);
    emit_info(app);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::player;

    /// For real, as the crossfade test in player.rs: the time is up, and the song
    /// waits at its place, at the volume it had.
    #[test]
    #[ignore = "needs an output"]
    fn when_the_time_is_up_the_song_keeps_its_place() {
        let song = std::env::var("HALO_CLICK_FILE").unwrap();
        let dir = std::env::temp_dir().join(format!("halo-test-sleep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = Backend::start_with(crate::AppPaths { data_dir: dir.join("data"), cache_dir: dir.join("cache") }).unwrap();
        app.db().lock().unwrap()
            .execute("INSERT INTO tracks (id, file_path, title, duration_ms) VALUES (1, ?1, 'x', 60000)", [&song])
            .unwrap();
        player::set_queue_and_play(app.clone(), vec![1], 0).unwrap();
        let before = app.player().snapshot().volume;
        set_sleep_timer(app.clone(), 1, true).unwrap();
        app.state::<SleepTimer>().0.lock().unwrap().deadline = Some(Instant::now() + Duration::from_secs(12));
        std::thread::sleep(Duration::from_secs(14));
        let now = app.player().snapshot();
        assert_eq!((now.status, now.track_id), (crate::audio::PlaybackStatus::Paused, Some(1)));
        assert!((11_000..13_500).contains(&now.position_ms), "{}", now.position_ms);
        assert_eq!(now.volume, before);
        assert!(!get_sleep_timer(app.state::<SleepTimer>()).unwrap().active);
        app.player().resume();
        std::thread::sleep(Duration::from_secs(1));
        assert!(app.player().snapshot().position_ms > now.position_ms);
    }
}
