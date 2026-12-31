# Active Work

The one place for what's planned, in flight and next. Keep entries short; when an item ships, move it to **Done** as a single line (details live in the commits and in [HAZARDS.md](HAZARDS.md) where they matter).

**Status (17 Dec 2026):** Halo is fully migrated to iced; roadmap items 1–7 and 10–12 are done. Waiting: Windows signing (8), small UI tweaks (9). Latest release: **v0.1.8** (17 Dec).

---

## Pending

### 15. Auto update (built 31 Dec, branch `feat/auto-update`, not merged yet)
- Halo looks once a day for a newer regular release and offers it (button above Settings, dialog with the notes, Settings → General → Updates); installs the setup .exe, .msi, AppImage, .deb and .rpm, opens the download page elsewhere. Same design as Halo Tagsmith's.
- Tested: AppImage, .deb (0.1.9 test build → 0.1.10). Left to test by hand: .rpm, setup .exe and .msi. The first real update is 0.1.10 → 0.1.11.

### 16. Audiobook rework (next, not started)
- Separate players for music and audiobooks in the now-playing bar; two resume cards on Home (music, audiobook) with controls; switching keeps both places and the music queue (today playing a book replaces the queue).
- Each book shows its percentage; starting at a later file counts the files before it as completed.
- Previous always goes to the previous file (books only; music keeps the 3 s restart). Previous then Next continues that file where it was left, but only in the current session; keep only the last 2–3 files' places. A file that ends by itself is followed by the next from its start.
- What is playing and its time are saved at least every 30 s, for music and books.

### 12. Lyrics in the side panel (built 16 Dec, branch `feat/lyrics-side-panel`, not merged yet)
- The separate lyrics view goes away: the right-hand panel gets two tabs, **Up next** and **Lyrics**; it can be pinned (docked beside the page) or float over it, and its width is resizable; open / tab / pin / width are remembered.
- Lyrics button and Ctrl+L open the panel on Lyrics; full screen's "Find lyrics" too.
- Fetching: synced before plain (library, then `.lrc`); online only while lyrics are shown; two open services (LRCLIB, lrc.red; both documented public APIs, NetEase / JioSaavn were dropped as unofficial) asked together, each switchable in Settings → Lyrics (a source that is off is never contacted); a result is used only when title, version (live / remix / acoustic…), duration (±3 s) and an artist / composer match, the closest length first; composer names are never sent in the query. A fetched text keeps its source in a `[re:Halo; source=…]` first line, so the panel (and full screen) can show the required "lrc.red" link after a restart. lrc.red's terms need a contact address in the User-Agent: a SimpleLogin alias (forwards to the maintainer) is compiled in from `HALO_LYRICS_CONTACT` (env var or gitignored `build.env`; repo secret `HALO_LYRICS_CONTACT` for releases — **to add on GitHub before the release**); without it lrc.red is never contacted.
- Each song's artists keep their tag order everywhere (they were sorted A→Z).
- Follow-up seen while testing: the Home "Add this folder to your library?" card squeezes its text into a narrow column when the page is ~480 px wide (900 px window + docked panel).

### 13. Compact tag editor (built 20 Dec, branch `feat/compact-tag-editor`, local, not merged yet)
- The Tag editor page (sidebar) and every bulk tool are gone. "Edit tags…" on a song (right-click, song info), an album (right-click) or a book (its page) opens a small dialog: title, artist, album, album artist, year, track #, genre, composer, cover swap; an album shows the fields its songs share plus each song's # and title; books show the book fields. Save writes the files and the library; the last save can be undone.
- Reading / writing tags moved to the new `crates/halo-tags` (lofty only), to share with Halo Tagsmith later.

### 8. Windows digital signature
- **Built (29 Nov), waiting on you:** the Release workflow signs the Windows installers through SignPath Foundation's free open-source certificate, but stays off until the `SIGNPATH_API_TOKEN` secret exists. Left to do, by hand: apply at signpath.org, set up the project, add the secret / variables, run a Release from `main`, then update the status line in [CODE_SIGNING_POLICY.md](../CODE_SIGNING_POLICY.md) — steps in [process/windows-signing.md](process/windows-signing.md).
- macOS signing is skipped for now (the Apple Developer Program is paid).

### 14. Later (noted 20 Dec, not started)
- **Cross-promotion** (Tagsmith is out; after item 16): Halo keeps simple tag editing (one song, one album, one book) and points to Tagsmith for more: a line in the Edit tags dialog, a card in Settings. A small card in Halo about Halo Tagsmith and one in Tagsmith about Halo, plus "Open in Halo Tagsmith" on a song's / album's right-click menu (when Tagsmith is installed).
- **Windows signing for Halo:** see item 8 (the SignPath setup waits on the account and secret).

### 9. Small UI tweaks
- To be added here as they come up while using the UI.
- **Done (6 Dec):** main window options — Settings → Appearance → Window: square / rounded corners (next launch), button style (Automatic / Windows / macOS / Round / Soft / Coloured / Minimal), button side (Automatic = right, left on macOS; back / forward go opposite).
- **Software renderer repaint glitch** (found 29 Nov, fixed 20 Dec): overlays with a text field (Ctrl+K search, Edit tags…) went dark after typing. Cause: iced tiny-skia draws shadows without the damage clip; Halo now draws no shadows in Software mode (HAZARDS). Left: GPU mode that falls back to software still has them.

---

## Open checks (from the iced port)

- Windows 125 %: the mini player opens and remembers its position; tray actions.
- Tray actions on KDE and GNOME (with the AppIndicator extension; without it, close-to-tray should minimize).
- Installing an `.rpm` (built, never installed).
- Window corners and button styles on Windows (DWM corners) and macOS hardware.
- Audiobook speed (time-stretch) by ear on real speech — only tested with synthetic tones.
- Media keys and file associations on Windows and macOS hardware; the macOS build in general; macOS "Open with" while running (no iced API yet).
- Open question: CI compiles on both Debian 12 and 13 — keep, or compile on 12 only plus a quick Debian 13 dependency-name check?

---

## Future

- **TUI front end** (Ratatui) sharing the core logic, for all Linux distros.
- **Android** version.
- Audiobooks: chapters from QuickTime chapter *tracks* (some Audible-converted `.m4b`s) and MP3 `CHAP` frames; media keys / MPRIS next / previous change chapter instead of file.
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
- **7. Audiobook mode** (6 Dec) — a book is one folder of audiobook files (`.m4b`s with different album names are a book each), detected by genre (Audiobook / Spoken Word), `.m4b` or chosen folders, which are scanned apart from the music folders; shown only in the audiobook view; resume, any speed 0.5x–3x (0.01 steps) with pitch kept, chapters (`.m4b` `chpl` marks or one per file), bookmarks, episodes in file-name order (numbers by value), one book page (the now-playing bar's cover / title opens it at the playing episode); while a book plays the now-playing bar has chapter buttons and − speed + instead of shuffle / repeat / lyrics, back / forward seconds there and in the mini player; files with an unreadable tag are still added; audiobook tags: narrator, series (+ number) and description are read, stored and edited (the tag editor shows a book form — Book title, Chapter title, Author, Narrator, Series — when every chosen file is an audiobook) and shown on the book page; also fixed every MP4 / M4A / M4B crashing the decoder. Details in [HAZARDS.md](HAZARDS.md).
- **12. Branches: `dev` (preview) / `main` (stable)** (17 Dec, [PR #13](https://github.com/SaraVix1/HaloMusicPlayer/pull/13)) — `dev` is the default, PR-only branch; CI runs on PRs into `dev` / `main` only; a manual Release run from `dev` publishes `v<version>-preview.N`; every `dev → main` merge (merge commit, `[skip release]` to opt out) publishes the stable release, then the bot moves `dev` to the next version once CI passes on the bump (`DEV_BUMP_DEPLOY_KEY`). Rulesets on both branches. The first real merge (v0.1.8) showed the bump's push to `dev` failing from a shallow checkout ("fetch first"); fixed by fetching `dev` before the push, and the bump now also brings `main` into `dev`. Rules in [HAZARDS.md](HAZARDS.md).
- **Release notes** (17 Dec, branch `feat/release-notes`) — every release's body is its [CHANGELOG.md](../CHANGELOG.md) section plus GitHub's list of PRs since the previous stable tag (previews: the section so far; the PR list folded in a regular release, whose section is kept consolidated across previews); a version's previews (releases + tags) whose commit is in it are deleted once its regular release is out; the bump moves notes the release didn't ship to the next version; PRs into `dev` without a CHANGELOG change get a warning; PRs into `main` need a non-empty section for their version (the "PR source" check), and the version bump adds the next heading. Rules in [HAZARDS.md](HAZARDS.md).
- **10. Mini player redesign** (29 Nov) — free drag-resize (280×30 … 480×600, size remembered); three layouts by height — Strip (the old bar), Card (cover, title, transport, seek) and Full (big cover, seek, shuffle / repeat), volume as the old 6 px left-edge bar (Strip, Card) or a speaker + slider (Full); still one window; tray left-click toggles main ⇄ mini.
- **11. Library cleanup** (6 Dec, branch `feat/library-cleanup`) — (1) a rescan hides songs whose file is gone (`kind = 'missing'`, back with their stats if the file returns, deleted after 30 days or via Settings → Library → Clean up now, never from the queue / a playlist; nothing is hidden from an unreadable, partly unreadable or suddenly empty folder or the playing song); (2) files played from outside the library (Open with, drop → Play now / Add to queue) are temporary `temp` rows, deleted when unqueued and out of playlists, promoted in place when their folder is scanned or on "Add to library"; (3) the "Add this folder to your library?" note on Home after 3 plays from one outside folder (1 at the next launch): Add folder / Not now (7 days) / Never for this folder. Details in [HAZARDS.md](HAZARDS.md).
- **6. Album art optimization** (29 Nov) — new covers ≤ 750 px under 500 KB; a slow background job shrinks existing covers over 500 KB in music files and Halo's cache (type / position kept, originals kept 30 days with Restore, skips the playing song, waits for scans / saves); an 800 px display copy for the full-screen player; setting + status in Settings → Library. Your library: 357 songs, ~230 MB to save.
- **5. Composer images** (29 Nov) — photos fetched in the background when a composer is shown (MusicBrainz → Wikidata → Deezer, ≤ 1 MusicBrainz request/s, cached), on composer cards, composer pages and album pages; Change image (suggestions / file / remove); setting in Settings → Library.
- **4. Album detail page** (29 Nov) — the album header shows its composers (prominent, clickable) and album artists (small, muted; hidden when none or the same as the composers).
- **3. Full metadata editor** (29 Nov; replaced by the compact editor, item 13) — a Tag editor page (sidebar, or Edit Tags… on songs / albums / artists; replaces the single-song dialog) with cover art for one song or one album, a read-only song info view (ⓘ on rows, right-click, now-playing cover): browse by any field, multi-select, bulk edit with preview and undo, name suggestions (library + MusicBrainz) and merging, extra fields (lyricist, BPM, mood, ISRC, sort names, …), find & replace, tags ⇄ file names. Branch `feat/metadata-window`.
- **2. Last.fm rework** (29 Nov) — browser-only sign-in with Halo's own app key (compiled in from repo secrets), login saved until Log out.
- **1. Repo housekeeping** (29 Nov) — one roadmap (this file; the old `docs/plan/` specs removed), README screenshots, open-source credits with licenses.
- **Recent** — app icon, single instance + "Open with Halo", UI redesign, startup / memory optimization, renderer choice (GPU / Software).
