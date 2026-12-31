//! Where the sound goes.
//!
//! On the desktop cpal knows the default output device. On Android it only
//! knows a nameless one, at a rate Android then converts, so the app tells us
//! instead ([`set_route`]): the route's name (per-device EQ goes by it) and its
//! own sample rate. A route set this way also means a phone, where an output
//! that stays open while nothing plays drains the battery ([`is_phone`]).

use std::sync::Mutex;

use cpal::traits::{DeviceTrait, HostTrait};
use rodio::{OutputStream, OutputStreamHandle};

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub name: String,
    pub sample_rate: u32,
}

static ROUTE: Mutex<Option<Route>> = Mutex::new(None);

/// Android: what the sound goes to now. Call it before `Backend::start_with`
/// and at every change; the state ticker follows within a second.
pub fn set_route(route: Route) {
    if let Ok(mut r) = ROUTE.lock() {
        *r = Some(route);
    }
}

fn route() -> Option<Route> {
    ROUTE.lock().ok()?.clone()
}

/// The app names the output: we run on a phone.
pub fn is_phone() -> bool {
    route().is_some()
}

/// The current output device's name.
pub fn name() -> Option<String> {
    match route() {
        Some(r) => Some(r.name),
        None => cpal::default_host().default_output_device().and_then(|d| d.name().ok()),
    }
}

/// The current output's sample rate, 48 000 when unknown.
pub fn sample_rate() -> u32 {
    match route() {
        Some(r) => r.sample_rate,
        None => cpal::default_host()
            .default_output_device()
            .and_then(|d| d.default_output_config().ok())
            .map(|c| c.sample_rate().0)
            .unwrap_or(48_000),
    }
}

/// Open the current output, at [`sample_rate`].
pub fn open() -> Result<(OutputStream, OutputStreamHandle), String> {
    let Some(route) = route() else {
        return OutputStream::try_default().map_err(|e| e.to_string());
    };
    let device = cpal::default_host().default_output_device().ok_or("no output device")?;
    let config = cpal::SupportedStreamConfig::new(
        2,
        cpal::SampleRate(route.sample_rate),
        cpal::SupportedBufferSize::Unknown,
        cpal::SampleFormat::F32,
    );
    OutputStream::try_from_device_config(&device, config).map_err(|e| e.to_string())
}
