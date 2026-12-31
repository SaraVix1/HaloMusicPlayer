// Prevents an additional console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accent;
mod app;
mod fade;
mod components;
mod format;
mod icons;
mod pages;
mod chrome;
mod renderer;
mod route;
mod shortcuts;
mod single_instance;
mod theme;
mod thumbs;
mod tray;
mod ui;
mod widgets;

use halo_backend::Backend;

const ICON_PNG: &[u8] = include_bytes!("../assets/icons/128x128.png");

/// Window icon (taskbar / alt-tab).
pub fn app_icon() -> Option<iced::window::Icon> {
    let img = image::load_from_memory(ICON_PNG).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    iced::window::icon::from_rgba(img.into_raw(), w, h).ok()
}

/// The session's `WAYLAND_DISPLAY`, saved by [`prefer_x11`] before it is
/// removed, so programs Halo launches (the browser) still get Wayland.
#[cfg(target_os = "linux")]
static WAYLAND_DISPLAY: std::sync::OnceLock<std::ffi::OsString> = std::sync::OnceLock::new();

/// Linux: run under X11 — XWayland on a Wayland session — unless
/// `HALO_WAYLAND=1`. On Wayland winit can't hide a window, keep one above
/// the others or place it, so the mini player would sit under other windows
/// beside a main window that stays visible, and close-to-tray couldn't hide
/// (HAZARDS). winit picks Wayland whenever `WAYLAND_DISPLAY` is set, so
/// remove it. Must run before any thread starts (it changes the environment).
#[cfg(target_os = "linux")]
fn prefer_x11() {
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    if !set("DISPLAY") || std::env::var_os("HALO_WAYLAND").is_some_and(|v| v == "1") {
        return;
    }
    if let Some(w) = std::env::var_os("WAYLAND_DISPLAY") {
        let _ = WAYLAND_DISPLAY.set(w);
    }
    std::env::remove_var("WAYLAND_DISPLAY");
    std::env::remove_var("WAYLAND_SOCKET");
}

/// Let wgpu use one backend: Vulkan on Linux, DirectX 12 on Windows. iced
/// asks for every compiled-in backend, so OpenGL (and on Windows Vulkan)
/// were initialised as well, for nothing. Linux, measured back to back
/// (GTX 1660, Debian 13): ~450 → ~375 ms to the first window, 211 → 187 MB.
/// Windows is not measured yet. Without that backend iced falls back to its
/// software renderer (unless `ICED_BACKEND` forces wgpu). macOS builds only
/// Metal, so nothing to do there. An explicit `WGPU_BACKEND` wins. Must run
/// before any thread starts (it changes the environment).
fn prefer_one_gpu_backend() {
    let backend = if cfg!(target_os = "linux") {
        "vulkan"
    } else if cfg!(windows) {
        "dx12"
    } else {
        return;
    };
    if std::env::var_os("WGPU_BACKEND").is_none() {
        std::env::set_var("WGPU_BACKEND", backend);
    }
}

/// Open a URL in the default browser. On Linux the browser gets the
/// session's `WAYLAND_DISPLAY` back (see [`prefer_x11`]).
pub fn open_url(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    if let Some(w) = WAYLAND_DISPLAY.get() {
        let mut last = std::io::Error::other("no command to open URLs");
        for mut cmd in open::commands(url) {
            match cmd.env("WAYLAND_DISPLAY", w).status() {
                Ok(s) if s.success() => return Ok(()),
                Ok(s) => last = std::io::Error::other(format!("{cmd:?} exited with {s}")),
                Err(e) => last = e,
            }
        }
        return Err(last);
    }
    open::that(url)
}

fn main() -> iced::Result {
    halo_backend::commands::updater::remember_start(); // before the environment changes
    halo_backend::mem::limit_arenas(); // before any thread starts
    halo_backend::profile::start();
    #[cfg(target_os = "linux")]
    prefer_x11();
    prefer_one_gpu_backend();
    renderer::apply_saved();
    chrome::apply_saved();

    // A second launch hands its argv (files to open) to the running Halo
    // and exits. Claimed before the backend starts, so launches racing a
    // starting Halo wait for it instead of starting copies; before the
    // AUMID setup, so a forwarding launch exits as fast as it can.
    let primary = match single_instance::claim() {
        single_instance::Claim::Forwarded => return Ok(()),
        single_instance::Claim::Primary(p) => Some(p),
        single_instance::Claim::Unguarded => None,
    };
    halo_backend::profile::mark("single-instance check");
    halo_backend::platform::set_app_user_model_id();

    let backend = match Backend::start() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Halo failed to start: {e}");
            std::process::exit(1);
        }
    };
    if let Some(primary) = primary {
        primary.attach(backend.clone());
    }
    thumbs::init(&backend.path().cache_dir);

    // Launched with audio files (double-click / "Open with Halo"): play
    // those instead of resuming the previous session.
    let launch_files = {
        let argv: Vec<String> = std::env::args().collect();
        let cwd = std::env::current_dir().unwrap_or_default();
        halo_backend::open_files::paths_from_args(&argv, &cwd)
    };
    backend.handle_launch_files(launch_files);
    halo_backend::profile::mark("launch files / resume");

    let mut daemon = iced::daemon(
        move || app::Halo::new(backend.clone()),
        app::Halo::update,
        app::Halo::view,
    )
    .title(app::Halo::title)
    .theme(app::Halo::theme)
    .subscription(app::Halo::subscription)
    .default_font(theme::SANS)
    .antialiasing(true)
    .style(|_, theme| {
        let mut style = iced::theme::Base::base(theme);
        if chrome::paints_corners() {
            // A rounded window is transparent: don't fill it with the theme colour.
            style.background_color = iced::Color::TRANSPARENT;
        }
        style
    });
    for font in theme::FONT_BYTES {
        daemon = daemon.font(*font);
    }
    halo_backend::profile::mark("iced daemon starting (fonts loaded)");
    let result = daemon.run();
    // After an update: the new Halo waits until this one is gone.
    halo_backend::commands::updater::restart_if_asked();
    result
}
