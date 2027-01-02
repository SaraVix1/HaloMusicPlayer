# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project overview

**Halo** is a desktop music player (with an Android app in the making, see below) written in Rust: a native UI built with [iced](https://iced.rs) 0.14, SQLite for the library, and rodio/symphonia for audio. See [docs/ACTIVE_WORK.md](docs/ACTIVE_WORK.md) for the roadmap and what's in flight. Non-obvious traps are collected in [docs/HAZARDS.md](docs/HAZARDS.md). For people: [README.md](README.md) (short, highlights only), [docs/GUIDE.md](docs/GUIDE.md) (every feature), [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) (building, releases), [docs/CREDITS.md](docs/CREDITS.md); keep details out of the README.

(Halo was a Tauri v2 + React app until v0.1.4, when the `iced-port` branch was merged ([PR #9](https://github.com/SaraVix1/HaloMusicPlayer/pull/9)); the UI was ported 1:1 — same shadcn "neutral" look, Geist font, Lucide icons, layout and behaviour.)

## Prerequisites

- **Rust** stable (Windows: MSVC toolchain `stable-x86_64-pc-windows-msvc`; `rust-lld` is configured in [.cargo/config.toml](.cargo/config.toml), see HAZARDS).
- **Linux** build deps: `pkg-config libasound2-dev libdbus-1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-dev libgtk-3-dev libayatana-appindicator3-dev libxdo-dev` (GTK/appindicator are for the tray icon, dbus for MPRIS).
- No Node.js.

## Common commands

```bash
cargo run -p halo                 # run the app (debug)
# Last.fm is off unless build.env (gitignored; formerly lastfm.keys) or HALO_LASTFM_API_KEY / _SECRET env vars exist at build time (HAZARDS); lrc.red likewise needs HALO_LYRICS_CONTACT
cargo build --release -p halo     # release binary → target/release/halo
cargo check --workspace           # check all crates
cargo test --workspace            # all tests (halo-core, halo-backend, halo app)
cargo test -p halo-core           # domain-logic tests only
cargo test <test_name>            # single test
cargo clippy --workspace          # lint

# Installers (cargo install cargo-packager --locked)
cargo packager --release -p halo                      # all formats for this OS
cargo packager --release -p halo --formats deb,appimage
# RPM (cargo-packager has none; cargo install cargo-generate-rpm --locked)
cargo generate-rpm -p crates/halo-app             # → target/generate-rpm/*.rpm

# Android's signing key: once, by the owner (HAZARDS)
bash scripts/android-key.sh

# Re-export app icons (PNGs, .ico, .icns) from crates/halo-app/assets/icons/src/*.svg
python3 scripts/build-icons.py

# Set the version by hand (root Cargo.toml [workspace.package] + Cargo.lock)
python3 scripts/bump-version.py <version>

# Release notes for the current version (or a given one) from CHANGELOG.md; --check only validates
python3 scripts/release-notes.py [--check] [version]
```

**Branches:** `dev` is the default branch and where development lands: PRs only, and CI must pass ([ci.yml](.github/workflows/ci.yml) runs on PRs into `dev`, never on plain pushes; other branches run it by hand). `main` is stable releases only and takes no PRs: **Actions → Release stable** ([release-stable.yml](.github/workflows/release-stable.yml), run on `dev`) checks `dev`'s commit and fast-forwards `main` to it. Changes only ever go `dev` → `main`: never merge or copy `main` into `dev`, and never put a commit on `main` that `dev` lacks (so no hotfix branches: an urgent fix goes through `dev`). Both branches have rulesets: no deletion, no force-push; only the deploy key may update `main`. Open feature PRs against `dev` (HAZARDS).

**Versioning:** Halo is in beta. `dev` carries the upcoming version. `release.yml` builds installers with cargo-packager (plus the `.rpm` with cargo-generate-rpm). It publishes a "(Beta)" release marked "Latest" for every push to `main`, for a manual run from `main`, or for a pushed `v*` tag — `v<current version>`, creating that tag. (Not a pre-release: the repo sidebar only shows the "Latest" release.) Release notes: each version's section of [CHANGELOG.md](CHANGELOG.md) (the top heading is the version `dev` carries; add a one-line bullet there with every user-visible change; when a PR reworks something added earlier in the same version, edit that bullet instead, so the regular release reads as one summary after any number of previews), followed by GitHub's generated PR list; `scripts/release-notes.py` extracts it, and Release stable stops while it is empty (HAZARDS). After a stable release, `bump-version.yml` moves `dev`, and only `dev`, to the next patch version (and `bump-version.py` adds the next empty CHANGELOG heading, moving any notes the release didn't ship under it; PRs into `dev` without a CHANGELOG change get a warning): the bump commit goes to `bot/bump-<version>`, the full CI runs on it, and only then is `dev` fast-forwarded (pushed with the `DEV_BUMP_DEPLOY_KEY` deploy key, which may bypass both rulesets). A manual run from `dev` publishes a preview tagged `v<version>-preview.<run number>` (pre-release, never "Latest"); once `v<version>` is published, the `remove-previews` job deletes that version's previews whose commit is in the release (releases, drafts and tags; branch builds, other versions' previews and previews of unreleased work stay). A manual run from any other branch publishes a branch build tagged `v<version>-<branch>.<run number>` (pre-release, never "Latest"). Manual runs have one checkbox per package (`windows_nsis`, `windows_msi`, `linux_deb`, `linux_appimage`, `linux_rpm`, `linux_pacman`, `macos_dmg`, `android_apk`: a job of its own, only once the signing key exists, `scripts/android-key.sh`, HAZARDS); the "Plan packages" step turns them into the build matrix (jobs named like "Linux · DEB + AppImage + RPM"), so only OSes with a ticked package run. Tag pushes use the defaults (all but pacman).

## Architecture

### Workspace

```
Cargo.toml                      # workspace: crates/* ; [workspace.package] version; dev profiles; souvlaki patch
crates/
├── halo-core/                  # Pure domain logic — no I/O, no UI, no rodio (queue/shuffle/repeat, play &
│                               # scrobble thresholds, NowPlayingController trait, RemoteCommand) + tests
├── halo-backend/               # Everything except the UI (lib crate)
│   ├── migrations/*.sql        # 001–026, wired by hand in db/migrations.rs
│   └── src/
│       ├── backend.rs          # Backend service container (Arc<Inner>): DB, PlayerHandle, ShuffleState,
│       │                       # SleepTimer, LastFmState, OpenFilesState, FolderWatcher, media controls,
│       │                       # AppPaths; typed state::<T>() lookups; BackendEvent channel; 250ms ticker;
│       │                       # start_media_controls(hwnd); handle_launch_files / handle_forwarded_args
│       ├── mem.rs              # glibc arena cap + malloc_trim (Linux)
│       ├── profile.rs          # HALO_PROFILE=1 startup marks / counters (scripts/perf-measure.py)
│       ├── library_sort.rs     # the Library tabs' sort orders and their saved choice (desktop + phone)
│       ├── folder_tree.rs      # the library as folders (desktop + phone)
│       ├── looks.rs            # cover colour (desktop accent too); the phone's look, light / dark, colours
│       ├── smart_rules.rs      # smart playlists: fields, operators, sort orders, the rule draft (desktop + phone)
│       ├── busy.rs             # "writing to the library" guard (scans, tag saves) background jobs wait on
│       ├── platform.rs         # Windows AUMID + Start-menu shortcut (SMTC name); call before any window
│       ├── open_files.rs       # "Open with Halo": argv → playable paths, 300ms-coalesced enqueue
│       ├── watcher.rs          # notify-based folder watcher, 2s debounce → rescan
│       ├── audio/              # rodio engine (mod.rs), edges.rs (fades at a seek, HAZARDS), EQ + stereo expander, limiter.rs (last, HAZARDS), resampler, WSOLA speed (stretch.rs),
│       │                       # MP4 decoder (mp4.rs, HAZARDS), local input,
│       │                       # media_controls.rs (souvlaki: SMTC / MPRIS / macOS)
│       ├── db/                 # connection (WAL, FKs) + versioned migrations
│       ├── scanner/            # walker, lofty metadata, art cache, waveform peaks, import_paths,
│       │                       # reconcile (missing songs on rescan), lost_covers (covers gone from the disk: read again at start), damaged (songs known by file name only: read once more), temporary (played-from-outside songs), copies (the phone's copies of songs other apps open, HAZARDS),
│       │                       # suggestions ("add this folder?") — HAZARDS
│       └── commands/           # Plain functions the UI calls (formerly Tauri commands):
│                               # library, player, sessions (music and the book each keep their place, HAZARDS),
│                               # audiobooks, book_page (what a book's page says and does, desktop + phone), playlists, smart_playlists, search, eq,
│                               # lyrics (local synced-first; LRCLIB + lrc.red, each switchable, HAZARDS),
│                               # metadata_editor, tag_form (the tag editor's fields, texts and what a save changes, desktop + phone), tag_editor (one song / album: load, save, undo; tags via halo-tags),
│                               # tagsmith (Halo Tagsmith: find it, open a folder in it, re-read changed files after),
│                               # musicbrainz (rate limit, User-Agent, name_key), composer_images, cover_optimizer, lastfm, scan, folders, stats, sleep_timer, ui (prefs),
│                               # mini (mini-player prefs), updater (newer releases: look, download, check, install; HAZARDS)
├── halo-tags/                  # Reading / writing music + audiobook tags (lofty only: no DB, no UI):
│                               # Field / Value / Tags, open, read, write, set_items (multi-value forms), covers,
│                               # mend/ (damaged tags: read and save them all the same, HAZARDS),
│                               # book (narrator, series, description); shared with Halo Tagsmith later
├── halo-ffi/                   # The backend for Kotlin (UniFFI): `Halo::send(Action)`, `Listener`, view records;
│                               # android.rs = JNI set-up, stderr → logcat
└── halo-app/                   # The iced application, package/binary `halo`
    ├── Cargo.toml              # deps + [package.metadata.packager] (installers, file associations)
    │                           # + [package.metadata.generate-rpm] (.rpm)
    ├── build.rs                # embeds icon.ico on Windows
    ├── assets/                 # fonts (Geist, Geist Mono, lucide.ttf), lucide SVGs (filled variants,
    │                           # spinners), app icons
    ├── linux/halo.desktop.hbs  # deb desktop template (MimeType, StartupWMClass)
    ├── linux/rpm/halo.desktop  # the same, rendered, for the .rpm — keep in sync
    └── src/
        ├── main.rs             # Linux: prefer X11/XWayland → single-instance claim/forward → AUMID →
        │                       # Backend::start → iced::daemon; open_url (browser keeps Wayland)
        ├── app.rs              # Halo state, Message, update, view per window, subscriptions, window
        │                       # management (hide/show main, open mini, close-to-tray), bg()/fire() helpers
        ├── route.rs            # Route enum (old URL paths) + History (back/forward)
        ├── theme.rs            # Tokens (light/dark from the old index.css) + every widget style fn
        ├── icons.rs            # Lucide icon font glyphs (Icon enum → codepoint)
        ├── ui.rs               # small builders: tooltip, art, stars, toggle, modal, progress, spinners…
        ├── format.rs           # duration / relative time / plural helpers
        ├── fade.rs             # cover cross-fade + accent glide on song change (tick only while running)
        ├── renderer.rs         # Settings → Appearance → Renderer (GPU / Software): sets ICED_BACKEND at
        │                       # the start of main from `ui.renderer` (read_pref_early); next launch
        ├── chrome.rs           # Settings → Appearance → Window: corners (square / rounded, read at launch like the
        │                       # renderer), window-button style (Auto / Windows / macOS / Round / Soft / Coloured / Minimal) and side
        ├── thumbs.rs           # cover display copies on disk (128 / 384 / 800 px) + worker; `ui::art` picks by drawn size
        ├── shortcuts.rs        # Space / ←→ / Ctrl+←→ / Ctrl+L and which keys reach on_key (not while typing)
        ├── tray.rs             # tray-icon + menu (GTK thread on Linux), events subscription
        ├── single_instance.rs  # per-user local socket, claimed before Backend::start: forward
        │                       # argv/cwd to the running instance (HAZARDS)
        ├── widgets/            # custom widgets: textline (ellipsis/marquee), surface (hover/click
        │                       # container), popover (anchored overlay), waveform (seek bar)
        ├── components/         # shell pieces: title_bar, sidebar (Home, Library, Playlists, Search,
        │                       # Queue; Settings), now_playing (+ sleep timer), fullscreen (full-screen
        │                       # now playing: blurred art, cover, synced lyrics excerpt, transport),
        │                       # side_panel (right-hand panel, tabs Up next | Lyrics; floats over the
        │                       # page or, pinned, docks beside it; left edge resizes; `panel.*` prefs;
        │                       # Up next = real play order, drag / remove / clear),
        │                       # context_menu (right-click on songs / albums / artists, at the cursor),
        │                       # drop (drag files / folders onto the window: Play now / queue / library),
        │                       # palette (Ctrl+K: multi-word ranked search, Top result, Enter =
        │                       # play now keeping the queue via `player::insert_next`, recent searches),
        │                       # lyrics (the panel's Lyrics tab: synced / plain, edit, provider search;
        │                       # online fetch only while shown), mini (mini-player window),
        │                       # tag_editor/ ("Edit tags…" dialog for one song, one album or one book:
        │                       # shared fields + each song's # / title, cover swap, save → undo;
        │                       # backend commands/tag_editor.rs, files via halo-tags),
        │                       # tagsmith (link to Halo Tagsmith: menu item, Settings card, refresh when the window gets the focus),
        │                       # updater (new-version button in the sidebar, dialog, Settings → General rows)
        └── pages/              # ONE FILE PER PAGE / TAB
            ├── mod.rs          # Pages state, page Msg, route dispatch, load-on-enter, refresh hooks
            ├── common.rs       # virtual list/grid, scroll memory, page header helpers
            ├── home.rs         # start page: greeting + resume cards (music, audiobook) + album rows (recently played / most played /
            │                   # recently added, `get_home_shelves`)
            ├── tracks.rs       # shared track table (Songs / Recently Played / Most Played)
            ├── songs.rs  recently_played.rs  most_played.rs  albums.rs
            ├── audiobooks.rs   # Audiobooks page; a book's page (player while it plays, chapters)
            ├── folders.rs      # folder cards + breadcrumb (Route::Folder(path)), a folder's songs as rows
            ├── library/        # mod.rs (tabs page: Songs | Albums | Artists | Genres | More ▾, Sort ▾;
            │                   # Songs, Albums, Folders keep their own routes) + sort.rs (per-tab sort,
            │                   # saved as `library.sort.<tab>` prefs) + cards.rs + artists, album_artists, composers,
            │                   # genres, years (each also backs its standalone route)
            ├── playlists.rs  playlist_detail.rs  smart_playlist.rs
            ├── settings/       # mod.rs (nav + row helpers) + general, appearance, audiobooks, playback,
            │                   # equalizer, library, lyrics (source switches), advanced, lastfm
            ├── dialogs.rs      # add-to-playlist, confirm, song info (ⓘ, read-only)
            ├── composer_image.rs # "Change image" on a composer's page
```

### Android

`android/` (Kotlin, Compose, Media3) is **UI only**: it draws, and passes on what Android and the user do. Every rule, default and text, however small, goes in Rust: `crates/halo-ffi` (`screens.rs`, `books.rs`, `playlists.rs`, `lyrics.rs`, `sound.rs`, `sleep.rs`, `lastfm.rs`, `details.rs`, `tags.rs`, `covers.rs`, `composers.rs`, `library.rs`, `tabs.rs`, `strip.rs`, `several.rs` (picked songs): what each screen shows; `widget.rs`: what the home-screen widgets show and their buttons, HAZARDS; `updates.rs`: newer versions, HAZARDS; `opened.rs`: songs other apps open, HAZARDS; `files.rs`: asks Android before music files change, HAZARDS; `words.rs`: the fixed texts, `scripts/check-kotlin-texts.py` checks that Kotlin has none), `halo-backend/src/looks.rs` (which look, its colours), `halo-backend/src/phone.rs` (calls, other players, unplugging), `audio/output.rs` (the phone's output). Halo Books is a second activity and icon in the same app, there only while audiobooks are on (HAZARDS). Gradle builds the Rust library and the Kotlin bindings itself. Stages are in docs/ACTIVE_WORK.md, traps in HAZARDS.

```bash
cd android && ./gradlew :app:assembleDebug -Pabis=x86_64   # emulator; needs the SDK, the NDK in app/build.gradle.kts, cargo-ndk
```

### UI ↔ backend

The UI owns a `Backend` (cheap `Clone`). Command functions in `halo_backend::commands` are called directly, off the UI thread, through `app::bg(&backend, |b| …, |result| Message::…)` (tokio `spawn_blocking`) or `app::fire` for fire-and-forget calls. Command bodies still take `&Mutex<Connection>` / `Backend` exactly as before; `b.state::<T>()` / `b.db()` / `b.player()` replace Tauri's managed state.

Backend threads talk back through `BackendEvent`s (`PlayerState`, `LibraryChanged`, `ScanProgress`, `EqStateChanged`, `ThemeChanged`, `SleepTimer`, `RatingChanged`, `RaiseMain`, `RevealMain`) on an unbounded channel, consumed by the `backend_events` subscription in `app.rs`. Don't emit while holding the DB lock (HAZARDS).

### Paths & data

`AppPaths` resolves `dirs::data_dir()/com.saravix.halo` (DB) and `dirs::cache_dir()/com.saravix.halo` (album art, waveforms) — the same directories Tauri used, so existing libraries load unchanged (the DB stores absolute art paths).

### Database

`rusqlite` with `bundled`. One `Mutex<Connection>` inside the `Backend`. Migrations run at startup via `PRAGMA user_version`; every new `.sql` file needs a unique number **and** an `if version < N` block in `db/migrations.rs`. Normalized schema with junction tables for multi-value fields; values are split by configurable delimiters at scan time.

### State ticker (backend.rs)

A 250 ms thread drives: sleep-timer tick, `player::handle_audio_events` (track end → advance + stats; near end → crossfade), output-device follow (~1 s, `PlayerHandle::rebuild_output`), `persist_playback_progress` (~1 s), Last.fm now-playing on track change, OS media-control sync, then sends `BackendEvent::PlayerState` — only when it differs from the last one (paused = no redraws). 3 s after a track change it also trims the heap (`mem::trim`, HAZARDS). Resume-on-launch and folder watching are opt-in settings (see HAZARDS for their semantics).

### Windows (iced daemon)

| Window | Notes |
|---|---|
| Main | 1200×750 (min 900×600), undecorated with custom title bar + 6px edge resize handles, `exit_on_close_request: false` — the close button hides to tray or quits per the "Close button" setting. Hidden (never closed) while the mini player is open; its HWND backs Windows SMTC. |
| Mini | Opened on demand, drag-resizable 280×30 … 480×600 (size saved logical in `mini.w` / `mini.h`, 300 ms debounce); the layout follows the height — Strip < 76, Card 76–150, Full ≥ 150; the old 6 px volume bar sits on the left edge in Strip and Card, a speaker icon + slider in Full. Transparent (Linux), always-on-top (pref, re-applied after map), skip-taskbar on Windows, position saved (300 ms debounce) in `app_state`. Hover controls appear once the pointer moves past the 30px art. |

The tray (left-click toggles main ⇄ mini; menu: Play/Pause, Previous, Next, Show Halo Music Player, Mini player, Quit) and the single-instance socket both route through `Message`s.

On Linux Halo runs under X11 (XWayland on a Wayland session) unless `HALO_WAYLAND=1`: Wayland can't hide a window, keep it on top or place it (HAZARDS).

### Look & feel

All colours come from `theme::t()` (a copy of the active `Tokens`); never hard-code colours in pages — add a token or style fn to `theme.rs`. `primary` is the **accent**: picked from the current track's art (`accent.rs`, on track change, off the UI thread), lightness-clamped for the background (`theme::readable`), Halo blue `#3d9bde` without art or with Settings → Appearance → "Accent from album art" off. Dark is the default theme.

Three text sizes only: `theme::TITLE` (20, semibold), `BODY` (14), `SMALL` (12); hierarchy by weight (`DISPLAY` 28 is only for the full-screen player's title). While full-screen now playing is open the app renders with the dark tokens (`Halo::apply_theme`). Geist everywhere (Geist Mono only for LRC lyrics text). Radii: `R_MD` 8 for controls, `R_LG` 12 for surfaces (cards, covers, popovers, dialogs), `R_XS`/`R_SM` for tiny things. No divider lines: the title bar, sidebar and now-playing bar share the `sidebar` colour (`theme::frame`) around the page; popovers / dialogs use a shadow, not an outline. Icons are Lucide glyphs from the bundled icon font (`icons::icon(Icon::X, size)`), which inherit the button's text colour on hover; filled variants (heart, star, play) use SVGs via `ui::filled`. Scrollbars (8 px thumb, `theme::scroll` + `theme::vscroll()`) sit at the page's right edge on every page, kept 6 px (`theme::RESIZE_EDGE`) clear of the window's resize strip so they can be grabbed: a page's side margin goes *inside* the scrollable (row / cell padding, `GridSpec::px`, `scroll_page(container(..).padding(..))`), never in a container around it. Text that must truncate uses `widgets::line(..)` (ellipsis) or `.marquee()` / `.looping()`.

## Testing the UI headless

See "Testing the UI headless (Xvfb)" in [docs/HAZARDS.md](docs/HAZARDS.md): `xvfb-run`/`Xvfb`, `xdotool windowfocus` before typing, a null ALSA device, and `import -window root` for screenshots.

## Development status

Everything planned, in flight and done is tracked in [docs/ACTIVE_WORK.md](docs/ACTIVE_WORK.md) — the single roadmap. Update it when a task starts or ships.
