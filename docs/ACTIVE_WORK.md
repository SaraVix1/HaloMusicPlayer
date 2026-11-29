# Active Work

The one place for what's planned, in flight and next. Keep entries short; when an item ships, move it to **Done** as a single line (details live in the commits and in [HAZARDS.md](HAZARDS.md) where they matter).

**Status (29 Nov 2026):** Halo is fully migrated to iced. Done so far: app icon, single instance, UI redesign, optimization. Latest release: **v0.1.5** (25 Nov).

---

## Pending

### 3. Full metadata editor
**In progress** on `feat/metadata-window`, in 5 stages: ✅ 1. window, browse by field, multi-select, bulk edit, preview → save → undo · ✅ 2. name suggestions (similar library names + MusicBrainz official spelling / aliases, on request) and merge · ✅ 3. more tag fields (lyricist, conductor, BPM, original date, mood, ISRC, sort names) · ✅ 4. find & replace (one field or every text field, match case / whole words, live result) · 5. tags ↔ file names. The single-song dialog stays.
- Opens in its own window.
- Filter by any field: composer, artist, album artist, and more.
- Select whole groups or all related names and edit them in bulk.
- Full customization options.
- All edits are saved into the music files' own tags, not just Halo's database.

### 4. Album detail page
- Show the composer name and the album artist name above the song list.
- The composer is the most prominent.
- The album artist is optional and less prominent, and is hidden when a track has none (common with Western music).

### 5. Composer images
- Fetched automatically in the background: free sources first (MusicBrainz + Wikidata), then Deezer as a backup. If one source fails, try the next.
- Images load only when needed and are cached locally. Keep within the MusicBrainz limit of one request per second.
- If an image is wrong, the user can replace it with a local file or pick from suggestions from our sources.

### 6. Album art optimization
- New images: resized right away to at most 750×750 px and compressed to under 500 KB.
- Existing images: the database marks oversized art, and a slow, low-priority background job optimizes it without affecting the app or playback. Each image is marked done once processed.
- Display copies: Halo makes resized copies at the sizes it needs and keeps them in a local cache for display, instead of showing the original. The original is replaced only when it is over 500 KB; otherwise it stays untouched.

### 7. Audiobook mode
- Uses the same SQLite database.
- Its own audiobook settings, with a master switch to turn the whole feature off.
- A separate audiobook player view.
- In the mini player, the forward and back buttons skip a few seconds instead of changing tracks.

### 8. Windows digital signature
- Sign the Windows releases so they show as trusted.
- macOS signing is skipped for now (the Apple Developer Program is paid).

### 9. Small UI tweaks
- To be added here as they come up while using the UI.
- **Software renderer repaint glitch** (found 29 Nov): with Settings → Appearance → Renderer = Software, overlays with a text field (Ctrl+K search, tag editor dialogs) leave black / faded areas after typing — seen under the headless KWin test session; the GPU renderer is fine. Check on a real desktop; likely iced tiny-skia damage tracking with stacked layers + shadows.

### 10. Mini player redesign
- Free drag-resize with a minimum and maximum size.
- Layout adapts at size breakpoints.
- Stays a single window. Opening it hides the main window, and the tray icon switches between them.

---

## Open checks (from the iced port)

- Windows 125 %: the mini player opens and remembers its position; tray actions.
- Tray actions on KDE and GNOME (with the AppIndicator extension; without it, close-to-tray should minimize).
- Installing an `.rpm` (built, never installed).
- Media keys and file associations on Windows and macOS hardware; the macOS build in general; macOS "Open with" while running (no iced API yet).
- Open question: CI compiles on both Debian 12 and 13 — keep, or compile on 12 only plus a quick Debian 13 dependency-name check?

---

## Future

- **TUI front end** (Ratatui) sharing the core logic, for all Linux distros.
- **Android** version.
- Ideas carried over from the old roadmap, not scheduled:
  - Library: duplicate finder; missing-artwork fetcher; CUE sheets; multi-select with batch actions; playlist import/export (M3U / M3U8 / PLS / XSPF).
  - Sound: ReplayGain / loudness normalization; output settings (bit depth, sample rate, WASAPI exclusive, ASIO); visualizer.
  - Integrations: customizable global hotkeys; Discord Rich Presence; casting (Chromecast / DLNA / AirPlay); internet radio; podcasts.
  - Other: backup & restore; statistics dashboard; artist / album bios; per-band dynamic EQ.
  - Cross-cutting: large libraries (50k+ tracks, incremental rescans); i18n; accessibility (keyboard navigation, screen readers).

---

## Done

- **iced port** — Tauri v2 + React → native iced 0.14 (`halo-backend` + `halo-app`, cargo-packager installers + `.rpm`), merged in [PR #9](https://github.com/SaraVix1/HaloMusicPlayer/pull/9), shipping since v0.1.4.
- **Architecture A–C** — `halo-core` extraction, event-driven audio (sample-clock position, `AudioEvent`s), unified OS media controls (SMTC / MPRIS / macOS).
- **Features** — equalizer (presets, per-device profiles, stereo expander, dynamic EQ); lyrics (synced LRC + embedded); metadata editor (single track, album-art pipeline); ratings and play / skip stats; smart playlists; sleep timer; mini player; Last.fm scrobbling, now playing and love; command palette; queue panel; drag-and-drop; Home, Recently Played and Most Played views; accent colour from album art; resume on launch; folder watcher; follow the OS output device; persisted Fisher–Yates shuffle.
- **2. Last.fm rework** (29 Nov) — browser-only sign-in with Halo's own app key (compiled in from repo secrets), login saved until Log out.
- **1. Repo housekeeping** (29 Nov) — one roadmap (this file; the old `docs/plan/` specs removed), README screenshots, open-source credits with licenses.
- **Recent** — app icon, single instance + "Open with Halo", UI redesign, startup / memory optimization, renderer choice (GPU / Software).
