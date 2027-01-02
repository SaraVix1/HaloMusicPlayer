# Active Work

The one place for what's planned, in flight and next. Keep entries short; when an item ships, move it to **Done** as a single line (details live in the commits and in [HAZARDS.md](HAZARDS.md) where they matter).

**Status (17 Dec 2026):** Halo is fully migrated to iced; roadmap items 1–7 and 10–12 are done. Waiting: Windows signing (8), small UI tweaks (9). Latest release: **v0.1.10** (31 Dec).

---

## Pending

### 17. Android app (started 31 Dec)
Every desktop feature on the phone, Android 12 and newer. Two looks, switchable in Settings: Material 3 and Modern (Halo's own look); Automatic picks Material 3 on Pixel, Motorola and other stock Android, Modern on Samsung and the rest. Kotlin only draws and passes on what Android reports; everything else, also small things, is in Rust (`crates/halo-ffi`, `halo-backend/src/phone.rs`).
1. **Engine and test app** (merged 31 Dec, PR #32): library, playback with the screen off, notification and headset controls, calls, unplugging.
2. Drawings of both looks: approved 31 Dec.
3. **Everyday screens and the themes** (branch `feat/android-screens`): first start, Home, Library (songs, albums, artists, genres), album / artist / genre page, Search, Up next, now playing, song menu, Settings → Appearance. What they show is made in `halo-ffi/src/screens.rs`, the look and its colours in `halo-backend/src/looks.rs`. Tried on Android 12 and 37 emulators; left: a real phone. What isn't built yet has no button.
4. The rest of listening, in three parts:
   1. **Playlists, smart playlists, lyrics** (branch `feat/android-playlists-lyrics`): Playlists tab, rule editor, synced lyrics with search and editing, Settings → Lyrics. All of the app's texts now come from Rust (`halo-ffi/src/words.rs`), checked in CI. Also: seeking no longer clicks (desktop too). Tried on Android 12 and 37 emulators; left: a real phone.
   2. **Equalizer, crossfade, sleep timer, Last.fm, stats** (branch `feat/android-sound`): Sound page with a profile per output, sleep timer, Settings → Last.fm and the heart, Details, Reset statistics. Crossfade now works on the desktop too (HAZARDS). Tried on Android 12 and 37 emulators; left: signing in to Last.fm, and headphones, on a real phone.
   3. **Halo Books** (branch `feat/android-books`): audiobooks as an app of their own. Settings → Audiobooks (off at first on a phone) shows a second icon; one install, library and player underneath. Book list, book page with speed, chapters, bookmarks, the jump question, its own settings; each app's bar shows its own. The rules are the desktop's (`commands/book_page.rs`), the views in `halo-ffi/src/books.rs`. Tried on Android 12 and 37 emulators; left: a real phone and a real voice at other speeds.
5. In two parts:
   1. **Tag editor, covers** (branch `feat/android-tags`): Edit tags for a song, an album, a book; cover from the phone, online, a web address or the song, with crop; undo; Settings → Covers (shrink, restore). Android asks before each change (HAZARDS). The editor's rules are shared with the desktop (`commands/tag_form.rs`). Tried on Android 12 and 37 emulators; left: a real phone, files on an SD card.
   2. **Composers, folders, "Open with"** (branch `feat/android-folders`): Library tabs Composers, Album artists, Years, Folders; composer photos and credits; Settings → Library (folders, missing songs, tags again, separators); songs from other apps play without being added (HAZARDS), Home asks about their folder. Left out: watching folders (battery), the extension list. Tried on Android 12 and 37 emulators; left: WhatsApp, a phone's own Files app, an SD card.
6. **First public version**, in parts:
   1. **Widgets, tablets** (branch `feat/android-widgets-tablets`): one Halo Music widget that changes its form with its size, one for Halo Books (`halo-ffi/src/widget.rs`, `Widgets.kt`, HAZARDS). Tablets: pages on the left, now playing with Up next and Lyrics on the right (from 1000 dp), or the bar below (600 to 1000 dp); Halo Books in two halves. The release APK is 10 MB. Tried on Android 12 and 37 emulators at phone, foldable and tablet sizes; left: a phone's own home screen, a real tablet.
   2. **Updates, signed APKs, accessibility** (branch `feat/android-updates`): a card on Home and Settings → Updates (`halo-ffi/src/updates.rs`, `Updates.kt`; looking, downloading and checking are the desktop's); two signed APKs per release once `scripts/android-key.sh` has been run; every page checked for names, 48 dp, contrast and text at 200%. Tried on Android 12 and 37 emulators with a throw-away key: updating, and carrying a test build over to the release key. The real key exists since 2 Jan. Left: a first release run, an update on a real phone, TalkBack itself.
   3. **Separate equalizer for music and audiobooks** (branch `feat/book-sound`, desktop too): each app's Sound page sets its own, Settings → Equalizer on the desktop has a switch (HAZARDS). Left: listening on a real phone with headphones.
   4. **OnePlus' island opens the book** (branch `fix/island-opens-book`, HAZARDS). Works on a OnePlus 13R.
   5. **Finer waveform, bit rate and kHz in the player** (branch `feat/finer-wave`): as many thin bars as fit (`waveBars` in `Parts.kt`), `quality` in `screens.rs`.
   6. **Folder view** (branch `feat/folder-view`): Settings → Library, the Folders tab as a tree or as a flat list of every folder with songs (names after Poweramp and Samsung Music; `View`, `flat` in `folder_tree.rs`, pref `library.folder_view`). Phone only: the desktop's Folders page doesn't read it yet.
   7. **Bit depth in the player and the details** (branch `feat/bit-depth`, details on the desktop too): `metadata::bit_depth`, read from the file when asked, so no rescan is needed. Lossless files only; an MP3 stores none.
   8. **Play / pause show at once** (branch `fix/android-lag`, HAZARDS): in the player and the widgets, also for books with a thousand files. Works on a real phone.
   9. **Online cover search with a second source** (branch `fix/cover-search`, desktop too, HAZARDS): iTunes beside MusicBrainz, which is often too busy to answer.
   10. **Full level on the phone, a limiter** (branch `fix/phone-sound-level`, limiter on the desktop too, HAZARDS). Heard on a real phone.
   11. **Bass, treble, voice clarity** (branch `feat/bass-treble-clarity`, desktop too, HAZARDS): first on the Sound page, the equalizer below folds away while it is off. Audiobooks keep their own equalizer. Heard on a real phone. Next: more than 16 bit from the decoder.
  12. **An easier Library** (branch `feat/easier-library`): strip with letters, years or dates (`strip.rs`), a title that shrinks, Play and Shuffle above the songs, tabs to swipe, hide and reorder (`tabs.rs`), a filter for the open list, "Now playing" leads back to the song.
   13. **Picking several songs** (branch `feat/pick-songs`): hold a song in any song list (not Up next), then tap others; play, play next, queue, playlist, shuffle, stars, remove from a playlist (`several.rs`, `Picking.kt`). The song's menu is now only on its ⋮ button. Left: trying it on a real phone, a screen reader. Not on the desktop.
   14. **Damaged tags never stop reading or editing** (branch `fix/damaged-tags`, desktop and Halo Tagsmith too, HAZARDS): `crates/halo-tags/src/mend/`. Left: a look at the song it started with, on the phone.
   15. **Track and disc numbers written as "1/7"** in FLAC / OGG / Opus (branch `fix/track-number-pairs`, desktop too, HAZARDS): `halo_tags::track` / `disc`, `scanner/numbers.rs`. Left: Halo Tagsmith gets it with a newer `halo-tags` revision, after the merge.
Later: Android Auto, moving the library over from the desktop.

The desktop app's name (branch `feat/desktop-name`): "Halo Music Player" in the title bar, taskbar, tray, Settings and on Windows (`APP_NAME` in `halo-backend/src/lib.rs`); the command stays `halo`. Left: a look on a real Windows PC (Start menu, media panel, Task Manager).

### 15. Auto update (merged 31 Dec, PR #27; Windows .exe / .msi and .rpm still to be tried before the release)
- Halo looks once a day for a newer regular release and offers it (button above Settings, dialog with the notes, Settings → General → Updates); installs the setup .exe, .msi, AppImage, .deb and .rpm, opens the download page elsewhere. Same design as Halo Tagsmith's.
- Tested: AppImage, .deb (0.1.9 test build → 0.1.10). Left to test by hand: .rpm, setup .exe and .msi. The first real update is 0.1.10 → 0.1.11.

### 16. Audiobook rework (merged 31 Dec, PR #28)
- Music and the book each keep their place (`commands/sessions.rs`, `music_queue`); two resume cards on Home; the bar shows the one that plays.
- Book rules (`commands/audiobooks.rs`): Previous / Next, "Temporary listening / Regular progress" question, files before the start completed after 30 s, percentage on the book's page.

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
- **Cross-promotion** (Halo's side built 31 Dec, branch `feat/tagsmith-promotion`, not merged yet): right-click menu, a link in the Edit tags dialog, a card in Settings → General; opens the folder in Tagsmith or its download page. Left: Windows and macOS by hand; a small card about Halo in Tagsmith (its own repository).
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
- Audiobooks: chapters from QuickTime chapter *tracks* (some Audible-converted `.m4b`s) and MP3 `CHAP` frames.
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
- **Releases only go `dev` → `main`** (31 Dec, branch `ci/dev-to-main-only`) — Actions → Release stable fast-forwards `main` to `dev`; no release PRs, hotfix branches or `main` → `dev` syncs any more (replaces the merge rules of item 12). Rules in [HAZARDS.md](HAZARDS.md).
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
