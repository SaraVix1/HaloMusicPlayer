# Halo Music Player

> **Beta:** Halo is currently in beta. Releases are labelled "(Beta)" — expect rough edges, and please report any bugs you hit.

Halo is a fast, native desktop music player for your local library, written entirely in Rust with a native [iced](https://iced.rs) UI — no webview, no Node.js. Point it at your music folders and get a clean, modern player with gapless-feeling playback, a full equalizer, lyrics, smart playlists, and Last.fm scrobbling — all running offline against your own files.

![Halo — Home](docs/screenshots/home.png)

<table>
  <tr>
    <td><img src="docs/screenshots/albums.png" alt="Library — Albums"></td>
    <td><img src="docs/screenshots/album.png" alt="An album"></td>
  </tr>
  <tr>
    <td align="center">Library</td>
    <td align="center">Album</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/fullscreen.png" alt="Full-screen now playing"></td>
    <td><img src="docs/screenshots/equalizer.png" alt="Equalizer"></td>
  </tr>
  <tr>
    <td align="center">Full-screen now playing</td>
    <td align="center">Equalizer</td>
  </tr>
</table>

Mini player — track info, and the controls that appear on hover:

<img src="docs/screenshots/mini.png" alt="Mini player" width="420"> <img src="docs/screenshots/mini-hover.png" alt="Mini player with hover controls" width="420">

## Features

### Library
- Scan one or more folders recursively; auto-detects new/changed/removed files via an optional folder watcher
- Browse by Songs, Albums, Artists, Album Artists, Composers, Genres, Years, or raw Folders
- Virtualized lists/grids — smooth scrolling even on large libraries
- Full-text search across tracks, albums, artists, and playlists (Ctrl+K command palette)
- Multi-value tags (e.g. multiple artists/genres) split automatically at scan time

### Playback
- Gapless queue with shuffle (with proper "previous" history) and repeat (off/all/one)
- Crossfade between tracks
- Resume playback on launch (restores track, position, and play/pause state)
- Follows your OS default output device automatically if it changes (e.g. switching headphones)
- Sleep timer — stop after N minutes or at the end of the current song, with optional fade-out
- Media key support and OS media panel integration (Windows SMTC, macOS, Linux MPRIS) including lock-screen artwork

### Sound
- 10-band graphic equalizer with built-in presets (Rock, Pop, Jazz, Classical, Electronic, Bass Boost, Treble Boost, Vocal, Acoustic) plus your own custom presets
- Per-output-device EQ profiles, auto-loaded when you switch devices
- Stereo expander (mid/side widening) and dynamic, level-adaptive EQ

### Lyrics
- Automatic lyrics from `.lrc` files or embedded tags
- Synced view that highlights and auto-scrolls the current line
- Plain-text fallback and manual lyrics editing

### Organizing your music
- Star ratings, play counts, skip counts, and last-played tracking
- Manual playlists with drag-to-reorder
- Smart playlists — rule-based, auto-updating playlists (by artist, genre, year, rating, play count, date added, duration, etc.), with built-ins like Recently Added, Most Played, Top Rated, Never Played, and Recently Played
- Full metadata editor: edit all standard tags, plus album art (extract from file, paste a URL, search online (iTunes, MusicBrainz), crop/resize/compress) — writes changes back to the actual file

### Last.fm
- One-click sign-in through your browser; you stay signed in until you log out
- Now-playing updates and scrobbling (using Last.fm's standard threshold)
- Love/unlove tracks, synced with your Last.fm account
- Offline scrobble queue with automatic retry when you're back online

### Windows & UI
- Customizable light/dark themes
- Compact, always-on-top mini player (280×30) with hover-to-reveal controls — never clutters your taskbar
- System tray integration with minimize-to-tray or quit-on-close behavior

## Platform support

Halo currently runs on **Windows, macOS, and Linux**. On Linux the target is **Debian 12 (bookworm) and Debian 13 (trixie)**: packages are built on Debian 12, and every release's `.deb` is install-tested on both. The tray icon works on KDE Plasma, COSMIC, Deepin, Cinnamon, XFCE, Budgie and MATE. GNOME needs the AppIndicator extension (`sudo apt install gnome-shell-extension-appindicator`, then log out and in); without a tray, the close button minimizes instead of hiding to the tray. **Halo Music for Android** runs on Android 12 and newer.

## Installing

Beta installers for Windows (setup `.exe` and `.msi`), macOS (universal `.dmg`), and Linux (`.AppImage`, `.deb`, `.rpm`) are published on the [Releases](https://github.com/SaraVix1/HaloMusicPlayer/releases) page; the newest regular release is marked "Latest". You can also build Halo from source — see [Building from source](#building-from-source) below.

### Android

Each release has two APKs on the [Releases](https://github.com/SaraVix1/HaloMusicPlayer/releases) page:

- `…_arm64.apk` for nearly every phone and tablet.
- `…_arm32.apk` for a few older ones, if Android says the other one isn't compatible.

Open the file on the phone. Android asks once whether your browser or file manager may install apps. After that, Halo Music updates itself. Audiobooks are an app icon of their own: turn them on in Settings → Audiobooks.

### Updates

When a new version is out, Halo shows a button above Settings; nothing is downloaded or installed before you say so. To know, it asks GitHub for the newest release, once a day; nothing about you or your music is sent. Turn it off in Settings → General → Updates. On macOS the button opens the download page. On Android a card on Home says so, and Android asks before it installs; the switch is in Settings → Updates.

### Code signing

Windows installers are signed with a free certificate from the SignPath Foundation once the project is approved: free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org). Details, and what Halo contacts online, are in the [code signing policy](CODE_SIGNING_POLICY.md).

### Versioning

Halo uses `major.minor.patch` versions starting at `0.1.0`. Development happens on `dev`, and `main` holds stable releases only:

- **`dev`** (the default branch) carries the *upcoming* version. Changes reach it through pull requests, and CI must pass on each one. To publish a **preview**, open **Actions → Release → Run workflow** on `dev`. It is released as `v<version>-preview.<run number>` (for example `v0.1.8-preview.41`), a pre-release that never becomes "Latest". Once the stable release of that version is published, its previews (releases and tags) are deleted, except previews of work that release doesn't include.
- **`main`** takes no pull requests. To publish the **stable release**, open **Actions → Release stable → Run workflow** on `dev`: it checks the release notes, runs CI, and moves `main` up to `dev`'s commit, which builds and publishes `v<version> (Beta)`, marked "Latest". Once that has succeeded, `dev` alone moves to the next patch version (`0.1.8` → `0.1.9`); the bump commit has to pass CI first. Changes only ever go from `dev` to `main`, so an urgent fix goes through `dev` too.
- **Release notes** live in [CHANGELOG.md](CHANGELOG.md), one section per version. Each release shows its section, followed by the pull requests merged since the previous release. Previews show the section as it stands at the time; the regular release shows the final, consolidated section, with the pull request list folded below it. A stable release doesn't start while the section for its version is empty, and pull requests into `dev` that don't touch it get a reminder.
- **Other branches** get no automatic CI; run **Actions → CI → Run workflow** on them when needed. To set a version by hand, run `python3 scripts/bump-version.py <version>` in a pull request into `dev`.

To publish a test build from any other branch, pick that branch in **Run workflow**. It is released as `v<version>-<branch>.<run number>` (for example `v0.1.3-iced-port.12`), a pre-release that never becomes "Latest". Pushing a `v*` tag releases that tag.

**Run workflow** also shows a checkbox per package — Windows setup `.exe` / `.msi`, Linux `.deb` / AppImage / `.rpm` / Arch package, macOS `.dmg` — so you can build only what you need. Only the operating systems with a ticked package are built. Pushing a `v*` tag builds everything except the Arch package.

## Building from source

### Prerequisites

- **Rust** (stable toolchain — on Windows, the MSVC toolchain `stable-x86_64-pc-windows-msvc`)
- On Windows: **Visual Studio 2022+** with the **"Desktop development with C++"** workload
- On Linux: `pkg-config libasound2-dev libdbus-1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-dev libgtk-3-dev libayatana-appindicator3-dev libxdo-dev`

### Run in development mode

```bash
cargo run -p halo
```

Two online features need values compiled in at build time. Put them in a `build.env` file at the repository root (it is gitignored; the old name `lastfm.keys` still works):

```text
HALO_LASTFM_API_KEY=your_key
HALO_LASTFM_API_SECRET=your_secret
HALO_LYRICS_CONTACT=your_contact_address
```

- **Last.fm** scrobbling is switched off without the key and secret. To enable it in your own build, [register an API account](https://www.last.fm/api/account/create).
- **lrc.red** lyrics are switched off without `HALO_LYRICS_CONTACT`, the contact email [lrc.red](https://lrc.red) asks apps to send in their User-Agent (use an alias, not a personal address). LRCLIB lyrics work either way.

Environment variables with the same names work too, and win over the file. Each line is optional. After creating the file for the first time, run `touch crates/halo-backend/build.rs` so the next build picks it up.

### Build a production binary and installers

```bash
cargo build --release -p halo
cargo install cargo-packager --locked
cargo packager --release -p halo
```

Installers are written to `target/release/`. For an `.rpm` (Fedora, openSUSE, …), after the release build:

```bash
cargo install cargo-generate-rpm --locked
cargo generate-rpm -p crates/halo-app
```

It is written to `target/generate-rpm/`.

## Getting started

1. Launch Halo and open **Settings → Library** to add the folder(s) containing your music.
2. Halo scans your files and builds your library (Songs, Albums, Artists, etc.).
3. Optionally enable the folder watcher in Settings so new/changed files are picked up automatically.
4. Optionally click **Connect Last.fm** in **Settings → Advanced** and allow Halo in your browser to scrobble what you play. You stay signed in until you log out.
5. Use the EQ icon in the now-playing bar, or **Settings → Equalizer**, to tune your sound.

## Project status

Halo is under active development. See [docs/ACTIVE_WORK.md](docs/ACTIVE_WORK.md) for the roadmap: what's planned, in progress and done.

## Contributing / development docs

For architecture details, codebase layout, and contributor guidance, see [CLAUDE.md](CLAUDE.md).

## License

Halo is free software: you can redistribute it and/or modify it under the terms of the **GNU General Public License, version 3 or (at your option) any later version** (`GPL-3.0-or-later`). It is distributed in the hope that it will be useful, but **without any warranty**; see [LICENSE](LICENSE) for the full text.

Bundled code, fonts and icons keep their own licenses — see [Credits](#credits) below.

## Credits

Halo is built on these open-source projects — thank you to everyone who works on them. Each keeps its own license.

### Bundled code and assets

| Project | Used for | License |
|---|---|---|
| [souvlaki](https://github.com/Sinono3/souvlaki) (vendored and patched in [vendor/souvlaki](vendor/souvlaki)) | OS media controls (SMTC, MPRIS, macOS) | MIT — [LICENSE](vendor/souvlaki/LICENSE) |
| [Geist and Geist Mono](https://vercel.com/font) | Fonts | SIL Open Font License 1.1 — [LICENSE.txt](crates/halo-app/assets/fonts/LICENSE.txt) |
| [Lucide](https://lucide.dev) | Icons | ISC — [LICENSE](crates/halo-app/assets/lucide/LICENSE) |

### Libraries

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

This lists the main libraries. Smaller ones (hashing, encoding, error types, …) are listed in [Cargo.lock](Cargo.lock), and each crate's license is on its [crates.io](https://crates.io) page. Installers are built with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) and [cargo-generate-rpm](https://github.com/cat-in-136/cargo-generate-rpm).
