# Credits

Halo is built on these open-source projects — thank you to everyone who works on them. Each keeps its own license.

## Bundled code and assets

| Project | Used for | License |
|---|---|---|
| [souvlaki](https://github.com/Sinono3/souvlaki) (vendored and patched in [vendor/souvlaki](../vendor/souvlaki)) | OS media controls (SMTC, MPRIS, macOS) | MIT — [LICENSE](../vendor/souvlaki/LICENSE) |
| [Geist and Geist Mono](https://vercel.com/font) | Fonts | SIL Open Font License 1.1 — [LICENSE.txt](../crates/halo-app/assets/fonts/LICENSE.txt) |
| [Lucide](https://lucide.dev) | Icons | ISC — [LICENSE](../crates/halo-app/assets/lucide/LICENSE) |

## Libraries

| Project | Used for | License |
|---|---|---|
| [iced](https://github.com/iced-rs/iced) | The UI toolkit | MIT |
| [wgpu](https://github.com/gfx-rs/wgpu) / [tiny-skia](https://github.com/RazrFalcon/tiny-skia) | GPU / software rendering (through iced) | MIT OR Apache-2.0 / BSD-3-Clause |
| [winit](https://github.com/rust-windowing/winit) | Windows and input (through iced) | Apache-2.0 |
| [cosmic-text](https://github.com/pop-os/cosmic-text) | Text layout (through iced) | MIT OR Apache-2.0 |
| [rodio](https://github.com/RustAudio/rodio) | Audio playback | MIT OR Apache-2.0 |
| [Symphonia](https://github.com/pdeljanov/Symphonia) | Audio decoding (MP3, FLAC, AAC, ALAC, Vorbis, WAV, AIFF …) | MPL-2.0 |
| [cpal](https://github.com/rustaudio/cpal) | Audio output devices | Apache-2.0 |
| [rubato](https://github.com/HEnquist/rubato) | Resampling | MIT |
| [lofty](https://github.com/Serial-ATA/lofty-rs) | Reading and writing tags | MIT OR Apache-2.0 |
| [rusqlite](https://github.com/rusqlite/rusqlite) + [SQLite](https://sqlite.org) | The library database | MIT + public domain |
| [image](https://github.com/image-rs/image) | Album art decoding and resizing | MIT OR Apache-2.0 |
| [notify](https://github.com/notify-rs/notify) | Folder watching | CC0-1.0 |
| [walkdir](https://github.com/BurntSushi/walkdir) | Folder scanning | Unlicense OR MIT |
| [tray-icon](https://github.com/tauri-apps/tray-icon) + [muda](https://github.com/tauri-apps/muda) | System tray icon and menu | MIT OR Apache-2.0 |
| [rfd](https://github.com/PolyMeilex/rfd) | File and folder dialogs | MIT |
| [interprocess](https://github.com/kotauskas/interprocess) | Single-instance socket | 0BSD OR Apache-2.0 |
| [tokio](https://github.com/tokio-rs/tokio) | Background tasks | MIT |
| [ureq](https://github.com/algesten/ureq) | HTTP (Last.fm, album-art search) | MIT OR Apache-2.0 |
| [serde](https://github.com/serde-rs/serde) / [serde_json](https://github.com/serde-rs/json) | Settings and API data | MIT OR Apache-2.0 |
| [dirs](https://github.com/soc/dirs-rs) | Standard data / cache folders | MIT OR Apache-2.0 |
| [open](https://github.com/Byron/open-rs) | Opening links in the browser | MIT |
| [gtk-rs](https://github.com/gtk-rs/gtk3-rs), [dbus-rs](https://github.com/diwic/dbus-rs), [zbus](https://github.com/z-galaxy/zbus), [x11-dl](https://github.com/AltF02/x11-rs) | Linux tray, D-Bus and X11 integration | MIT / MIT OR Apache-2.0 |
| [windows-rs](https://github.com/microsoft/windows-rs), [winresource](https://github.com/BenjaminRi/winresource) | Windows integration and app icon | MIT OR Apache-2.0 / MIT |

This lists the main libraries. Smaller ones (hashing, encoding, error types, …) are listed in [Cargo.lock](../Cargo.lock), and each crate's license is on its [crates.io](https://crates.io) page. Installers are built with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) and [cargo-generate-rpm](https://github.com/cat-in-136/cargo-generate-rpm).
