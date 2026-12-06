# Active Work

The one place for what's planned, in flight and next. Keep entries short; when an item ships, move it to **Done** as a single line (details live in the commits and in [HAZARDS.md](HAZARDS.md) where they matter).

**Status (29 Nov 2026):** Halo is fully migrated to iced. Done so far: app icon, single instance, UI redesign, optimization. Latest release: **v0.1.5** (25 Nov).

---

## Pending

### 7. Audiobook mode
Branch `feat/audiobooks`. Decisions: a book is the audiobook tracks of one album; detected by genre (Audiobook / Spoken Word), `.m4b`, or chosen folders; shown only in the audiobook view (hidden from music, search, stats, smart playlists, Last.fm); first version = resume, speed, chapters, bookmarks; the mini player's back / forward skip 15 s / 30 s while a book plays.
- **Stage 1 — backend (done 6 Dec):** migration 016 (`tracks.kind`, progress, state, bookmarks), `commands/audiobooks.rs` (detection, `reclassify` after scans / imports / tag saves, settings, books, progress), music-only filters, `.m4b` in the scanned extensions.
- **Stage 2 — UI (done 6 Dec):** Settings → Audiobooks (master switch, folders, skip back / forward seconds, rewind on resume), sidebar entry (only while the switch is on), books page with "Continue listening", book page with chapters and Mark as unplayed, audiobook player view (cover, seek, chapter ± , back / forward skip). "Resume" and chapter clicks already start from the saved position; nothing saves progress yet (Stage 3). Default speed setting comes with Stage 3.
- **Stage 3 — playback (done 6 Dec):** progress saved every 5 s, on pause and when the file changes or ends; speed 0.5x–3x with pitch kept (own WSOLA time-stretch, `audio/stretch.rs`; per book, plus a default in Settings); chapters from an `.m4b`'s `chpl` marks or one per file, with previous / next chapter; bookmarks; the now-playing bar and the mini player show back / forward seconds while a book plays, and the bar's title opens the player view. Not done: QuickTime chapter *tracks* (some Audible-converted `.m4b`s) and MP3 `CHAP` frames; media keys / MPRIS next / previous still change file.
- **Also fixed on the way:** every MP4 / M4A / M4B crashed rodio's decoder (it gives symphonia no byte length) and took the audio thread down; `audio/mp4.rs` is a trimmed copy of rodio's decoder that knows the length, and decoders that panic now become errors.

### 8. Windows digital signature
- **Built (29 Nov), waiting on you:** the Release workflow signs the Windows installers through SignPath Foundation's free open-source certificate, but stays off until the `SIGNPATH_API_TOKEN` secret exists. Left to do, by hand: apply at signpath.org, set up the project, add the secret / variables, run a Release from `main`, then update the status line in [CODE_SIGNING_POLICY.md](../CODE_SIGNING_POLICY.md) — steps in [process/windows-signing.md](process/windows-signing.md).
- macOS signing is skipped for now (the Apple Developer Program is paid).

### 9. Small UI tweaks
- To be added here as they come up while using the UI.
- **Done (6 Dec):** main window — Settings → Appearance → Window: square / rounded corners (next launch), button style (Automatic / Windows / macOS / Round / Soft / Coloured / Minimal), button side (Automatic = right, left on macOS; back / forward go opposite). Windows (DWM corners) and macOS not tested on hardware.
- **Software renderer repaint glitch** (found 29 Nov): with Settings → Appearance → Renderer = Software, overlays with a text field (Ctrl+K search, tag editor dialogs) leave black / faded areas after typing — seen under the headless KWin test session; the GPU renderer is fine. Check on a real desktop; likely iced tiny-skia damage tracking with stacked layers + shadows.

### 11. Library cleanup
Branch `feat/library-cleanup` (on top of `feat/audiobooks`). Songs whose file is gone are hidden, not deleted; files played from outside the library are temporary; the user is nudged to add that folder — gently.
- **Stage 1 — missing songs on rescan (done 6 Dec):** migration 017 (`tracks.missing_since`), `scanner/reconcile.rs` — a rescan marks songs whose file is gone `kind = 'missing'` (hidden everywhere, restored with rating / play count / playlist entries when the file returns), never from an unreadable, partly unreadable or suddenly empty folder, never the playing song; deleted for good after 30 days (startup, rescan) or via Settings → Library → "Clean up now", except songs in the queue or a playlist; removing a folder hides its songs; playlists grey out missing songs; the scan summary says how many were hidden / restored and why a folder was left alone.
- **Stage 2 — temporary play (done 6 Dec):** `scanner/temporary.rs` — files played via Open with / drop "Play now" / "Add to queue" from outside the library get a `temp` row (hidden like missing songs); deleted when not in the queue, a playlist or playing (startup, after a scan, when the queue is replaced / cleared, every ~5 min); a temp song in a playlist stays; Last.fm still scrobbles temp songs; drop → "Add to library" imports loose files as normal songs (and promotes a temp one); scanning a folder that contains a temp file turns the same row into a normal song (rating / play count kept). On upgrade (DB version 18) songs with no folder and in no playlist became temporary — the old behaviour had added them without asking — and were purged unless queued.
- **Stage 3 — add-folder suggestion:** after ~3 songs from the same outside folder (or next launch) a dismissible note on Home: Add folder / Not now (7 days) / Never for this folder.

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
- **10. Mini player redesign** (29 Nov) — free drag-resize (280×30 … 480×600, size remembered); three layouts by height — Strip (the old bar), Card (cover, title, transport, seek) and Full (big cover, seek, shuffle / repeat), volume as the old 6 px left-edge bar (Strip, Card) or a speaker + slider (Full); still one window; tray left-click toggles main ⇄ mini.
- **6. Album art optimization** (29 Nov) — new covers ≤ 750 px under 500 KB; a slow background job shrinks existing covers over 500 KB in music files and Halo's cache (type / position kept, originals kept 30 days with Restore, skips the playing song, waits for scans / saves); an 800 px display copy for the full-screen player; setting + status in Settings → Library. Your library: 357 songs, ~230 MB to save.
- **5. Composer images** (29 Nov) — photos fetched in the background when a composer is shown (MusicBrainz → Wikidata → Deezer, ≤ 1 MusicBrainz request/s, cached), on composer cards, composer pages and album pages; Change image (suggestions / file / remove); setting in Settings → Library.
- **4. Album detail page** (29 Nov) — the album header shows its composers (prominent, clickable) and album artists (small, muted; hidden when none or the same as the composers).
- **3. Full metadata editor** (29 Nov) — a Tag editor page (sidebar, or Edit Tags… on songs / albums / artists; replaces the single-song dialog) with cover art for one song or one album, a read-only song info view (ⓘ on rows, right-click, now-playing cover): browse by any field, multi-select, bulk edit with preview and undo, name suggestions (library + MusicBrainz) and merging, extra fields (lyricist, BPM, mood, ISRC, sort names, …), find & replace, tags ⇄ file names. Branch `feat/metadata-window`.
- **2. Last.fm rework** (29 Nov) — browser-only sign-in with Halo's own app key (compiled in from repo secrets), login saved until Log out.
- **1. Repo housekeeping** (29 Nov) — one roadmap (this file; the old `docs/plan/` specs removed), README screenshots, open-source credits with licenses.
- **Recent** — app icon, single instance + "Open with Halo", UI redesign, startup / memory optimization, renderer choice (GPU / Software).
