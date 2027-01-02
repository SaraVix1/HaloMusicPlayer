# Hazards

Non-obvious traps in this codebase. When you hit a footgun that took non-trivial time to diagnose, add it here so the next person (or future you) doesn't pay the same cost.

Each entry: **symptom → cause → fix**.

---

## MSVC link.exe shadowed by Git's link.exe

**Symptom.** `cargo build` / `cargo check` fails with cryptic linker errors, or links the wrong binary on Windows.

**Cause.** Git for Windows ships its own `link.exe` (a symlink utility). If Git's `usr\bin` is on `PATH` before Visual Studio's MSVC `link.exe`, Cargo invokes the wrong one.

**Fix.** We sidestep this entirely by configuring `linker = "rust-lld"` in [.cargo/config.toml](../.cargo/config.toml) — rust-lld is bundled with rustup and resolved via the toolchain, not PATH, so Git's `link.exe` can't interfere. Don't remove that config without a reason. If you do need MSVC `link.exe`, install Visual Studio's **"Desktop development with C++"** workload and use the **Developer PowerShell for VS** (not a plain shell).

---

## Cargo won't re-embed a new `icon.ico`

**Symptom.** You replaced `crates/halo-app/assets/icons/icon.ico`, rebuilt, and the old icon is still shown in the taskbar / Explorer.

**Cause.** [crates/halo-app/build.rs](../crates/halo-app/build.rs) embeds `icon.ico` as a Windows resource (`winresource`). It declares `rerun-if-changed`, but Windows also caches shell icons aggressively.

**Fix.** `cargo clean -p halo` to force a full rebuild. The helper script [docs/process/clean-icon-cache.bat](process/clean-icon-cache.bat) does this plus flushes the Windows shell icon cache. See [docs/process/updating-app-icon.md](process/updating-app-icon.md).

---

## SMTC shows "Unknown app" without an AUMID shortcut

**Symptom.** Windows Media Controls / SMTC panel shows "Unknown app" instead of "Halo Music Player" when something is playing.

**Cause.** Windows SMTC looks up the display name by matching the process's AppUserModel.ID against a Start Menu shortcut whose `System.AppUserModel.ID` property matches the same string. No shortcut → no name.

**Fix.** `set_app_user_model_id()` in [crates/halo-backend/src/platform.rs](../crates/halo-backend/src/platform.rs) (called first thing in `main`) installs the shortcut itself (the same approach Spotify / Discord / VS Code use). Don't remove it. The name shown is the shortcut's file name (`APP_NAME`); the ID itself stays `Halo`. The shortcut was `Halo.lnk` up to 0.1.10: that one is removed if it starts this same program. A debug build leaves an existing shortcut alone, so it doesn't take over the installed app's.

---

## SQLite GROUP_CONCAT: outer query cannot reference an inner alias by table prefix

**Symptom.** A query like `SELECT GROUP_CONCAT(a.name, '||') FROM (SELECT a.name FROM … JOIN artists a …)` fails with `no such column: a.name`.

**Cause.** The outer `SELECT` sees only the column *name* produced by the subquery, not the original table alias `a`. The alias `a` is scoped to the inner query and invisible outside it.

**Fix.** Use the bare column name in the outer GROUP_CONCAT: `SELECT GROUP_CONCAT(name, '||') FROM (SELECT a.name FROM …)`. The derived column is named `name`, not `a.name`. See [crates/halo-backend/src/commands/library.rs](../crates/halo-backend/src/commands/library.rs).

---

## Cargo ignores `[profile.*]` in workspace member packages

**Symptom.** A build prints `warning: profiles for the non root package will be ignored, specify profiles at the workspace root`, and dev-build tuning you put in a member `Cargo.toml` (faster incremental settings, debug level, etc.) silently has no effect.

**Cause.** In a Cargo workspace, profile settings are only honored in the **root** manifest. A `[profile.dev]` (or any `[profile.*]`) block inside a member package is parsed but ignored — so the tuning appears configured while doing nothing.

**Fix.** Put all `[profile.*]` blocks in the root [Cargo.toml](../Cargo.toml), not in [crates/halo-backend/Cargo.toml](../crates/halo-backend/Cargo.toml) or any `crates/*` member. There's one workspace `target/` dir, so one set of profiles governs everything.

---

## rodio output stays on the startup device; it does not follow the OS default

**Symptom.** You switch the Windows default playback device (headphones → speakers, BT, etc.) while a track is playing. The OS default changes, but Halo keeps sending audio to the *original* device.

**Cause.** `OutputStream::try_default()` opens whatever device is default **at that moment** and binds the stream to it for life. rodio/cpal never migrate an open stream when the system default changes — there's no automatic follow.

**Fix.** Detect the change and rebuild the stream. The 250 ms ticker in [crates/halo-backend/src/backend.rs](../crates/halo-backend/src/backend.rs) polls `get_current_device_name()` (~1 s cadence) and, on a real change, calls `PlayerHandle::rebuild_output()`. That sends `Command::RebuildOutput` to the audio worker, which reopens `OutputStream::try_default()` on the new device, **recomputes the sample rate** (the new device may differ), re-decodes the current track from `current_path`, and seeks back to the saved position — preserving paused state and volume. Skip the very first detection at startup (`last_device` empty) since the stream already opened on the correct default. See `rebuild_output` in [crates/halo-backend/src/audio/mod.rs](../crates/halo-backend/src/audio/mod.rs).

---

## `notify` watcher stops silently if its handle is dropped

**Symptom.** Folder watching "works" right after toggling it on, but stops firing rescans later — or never fires at all if the watcher was created inside a function and not stored anywhere. No error, no panic; filesystem changes are simply ignored.

**Cause.** `notify`'s `RecommendedWatcher` watches only as long as the handle is alive. The OS subscription is torn down in its `Drop` impl. A `let watcher = notify::recommended_watcher(...)` that goes out of scope unsubscribes immediately.

**Fix.** Keep the watcher handle in long-lived state. We store it in `FolderWatcher.watcher: Mutex<Option<RecommendedWatcher>>` (held by the `Backend`). Setting that `Option` to `None` is also how we **stop** watching when the toggle is turned off — dropping the handle is the intended off-switch. `reconfigure()` rebuilds the handle from scratch on every change (startup, toggle, folder add/remove) rather than mutating an existing one. See [crates/halo-backend/src/watcher.rs](../crates/halo-backend/src/watcher.rs).

---

## Resume-on-launch defaults to paused only when prior status is unknown

**Symptom.** You expect resume-on-launch to always come up paused (a safe default), but Halo sometimes opens already **playing** audio on launch.

**Cause.** `resume_on_launch` restores the *prior* play/pause state, it does not force paused. The logic is `load_and_play(...)` (which starts playback) followed by `if !was_playing { pause() }` — so a session that was playing when it closed resumes **playing**. It only lands paused when the persisted status was `paused` or absent. The doc-comment "defaults to paused" refers to the unknown-status fallback, not the common case.

**Fix.** Nothing to fix — this is by design. Just don't assume "resume = always paused" when reasoning about startup audio. If you want a hard always-paused policy, drop the `load_and_play`/`!was_playing` dance and pause unconditionally in [crates/halo-backend/src/commands/player.rs](../crates/halo-backend/src/commands/player.rs) — but confirm the UX change with the user first.

---

## Last.fm scrobbling needs its own threshold — don't reuse `is_played`

**Symptom.** Long tracks scrobble to Last.fm far too early — a 10-minute track scrobbles after ~30 seconds of playback.

**Cause.** Scrobble gating was wired to `halo_core::playback::is_played`, which is the **local play-count** rule: "30 s elapsed **or** 50% played". That's correct for incrementing a play count, but it is *not* Last.fm's rule. Last.fm requires "played for at least **half the track, or 4 minutes, whichever comes first** (min length 30 s)". The 30 s floor in `is_played` makes any track count as scrobbled after 30 s.

**Fix.** Scrobbling uses a separate function, `halo_core::playback::should_scrobble(position_ms, duration_ms)` (50%-or-4min, returns false for tracks under 30 s; falls back to the 4-min cap when duration is unknown). In [player.rs](../crates/halo-backend/src/commands/player.rs) `next_track`/`previous_track`, `is_played` still drives `record_play`/`record_skip`, but the **scrobble** decision goes through `should_scrobble`. Keep the two thresholds distinct — don't "simplify" by collapsing them back into one. Natural track-end (`on_track_finished`) scrobbles unconditionally, which is fine because the track is fully played.

---

## Last.fm: the app key is compiled in; the login lasts until Log out

**Symptom.** Settings → Advanced has no Last.fm section, or Connect says Last.fm isn't available in this build.

**Cause.** Halo's Last.fm **app** credentials identify the app, not a person, and are compiled in by `option_env!("HALO_LASTFM_API_KEY")` / `option_env!("HALO_LASTFM_API_SECRET")` in [lastfm.rs](../crates/halo-backend/src/commands/lastfm.rs). Release builds get them from the repository secrets of the same names (`release.yml`, build job `env`). A build without them (CI, a contributor's checkout) has `lastfm::is_available() == false` and the panel is hidden — that's intended, not a bug.

**Fix.** For a local build with Last.fm, put both values in `build.env` at the repo root (the old name `lastfm.keys` is still read) (gitignored; read by [crates/halo-backend/build.rs](../crates/halo-backend/build.rs)) or export them as environment variables, which win over the file. Cargo rebuilds when either changes — except the moment the file is **first created**: `build.rs` watches it only while it exists (a missing watched path counts as "always changed" and would rebuild the backend on every build), so after creating it run `touch crates/halo-backend/build.rs`. Never write the key or secret into source or the DB.

The per-user **session** (`lastfm.session_key` / `lastfm.username` in `app_state`) is always saved on connect and restored by `LastFmState::load`; only **Log out** deletes it (or `invalidate_session`, when Last.fm answers error 9 because the user revoked Halo at last.fm/settings/applications — it only clears if the session is still the one that failed, so a racing re-auth isn't wiped; queued scrobbles are kept). `load` also removes the rows of the old settings (`lastfm.api_key`, `lastfm.api_secret`, `lastfm.stay_signed_in`) and drops a saved session that was made with a user-entered key, since a session only works with the key that created it.

(History: until v0.1.5 each user typed in an API key + secret, and the session was memory-only unless "Stay signed in on this computer" was ticked — off by default, which is why logins were lost on restart.)

---

## lofty: several items with one key → ID3v2 keeps only the last

**Symptom.** A song edited with several composers (or artists, genres) comes back with only the last name — in MP3 / WAV files; FLAC is fine.

**Cause.** `Tag::push` with the same `ItemKey` several times looks right in memory, but when lofty converts the generic tag to ID3v2 on save each item becomes the same text frame, and the last one wins.

**Fix.** Write multi-value fields through `halo_tags::set_items`, which picks the format's own form: one NUL-separated value for ID3v2 / APE (lofty reads it back as separate values), repeated fields for Vorbis comments, one `"; "`-joined value elsewhere (the scanner splits it again). `write_read_and_undo_a_real_file` in `tag_editor.rs` covers it with a generated WAV.

---

## Damaged tags: open files with `halo_tags::open`, never with lofty

**Symptom.** "… can't be read: Encountered an invalid timestamp", or "No format could be determined", for a song that plays; in the library it has only its file name.

**Cause.** lofty 0.21 refuses the whole file over one bad item (a date of letters, text in a wrong encoding, a size that is off), also with `ParsingMode::Relaxed`. Other damage it passes over in silence: a frame that swallowed the ones after it, M4A tags behind free room, the rest of several ID3 tags.

**Fix.** `crates/halo-tags/src/mend/`: `open` tries the file as it is, then with its tags put right (`View`: pieces of the file and new bytes, nothing is written), at last without them. `read`, `read_cover`, `write`, the scanner and "extract cover" all go through it. So:

- Read with `halo_tags::open` / `read`, save with `halo_tags::write`; not with `Probe` or `save_to_path`.
- `mend::save` builds the new file in memory, reads it back with lofty alone and only then writes it; on an error the file is as it was.
- lofty cuts off as much as an ID3 tag says it is long, also when that is wrong, and with it the start of the sound. So `mend::save` compares the sound before it writes (`same_sound`, `same_ogg`).
- lofty writes Ogg wrong when a header packet's size is a multiple of 255 (about one save in 255, also of healthy files). Ogg pages are written by `vorbis.rs` itself (`save_ogg`).
- lofty's FLAC writer needs PADDING as the last block: without it it panics, or marks a wrong byte as the last block's, which damages the file without a word. `vorbis::with_room` adds it first.
- lofty reads ID3 credits (IPLS / TIPL: engineer, producer, arranger, mixers) into its general tag, but leaves them out when it saves one. `id3::credits` puts them back. Of several WOAR links (artist's page) it keeps only the last.
- M4A: nothing may move (`stco` has places in the file), so bad items become `free` boxes where they are, behind the good ones.
- After a change here run `cargo test -p halo-tags --test damaged -- --ignored --nocapture` (ffmpeg, a minute): every kind of file with its tags damaged in about 90 ways (`HALO_RANDOM` for more, `HALO_KINDS=mp3,flac`, `HALO_KEEP=<folder>` keeps what fails). Each must read, take a new title and keep its sound.
- Songs an older Halo knew by file name only are read once more at the first start (`scanner/damaged.rs`): a scan skips them, as their files haven't changed.
- Read track and disc numbers with `halo_tags::track` / `disc`, never lofty's `tag.track()`: in Vorbis comments (FLAC, OGG, Opus) it finds nothing in "1/7". Saving splits such a pair first, or a new number would drop the total. Songs scanned before that are read once more (`scanner/numbers.rs`).

## Names of a song or album are never sorted

The order of several artists, album artists, composers or genres means something (who leads), so it is kept as the tags have it: the junction tables' `rowid` is that order (`ORDER BY ta.rowid`). For an album use `library::album_names_sql`: by its songs, then each song's order, each name once. Only lists of *all* artists, genres … (the Library's tabs) are sorted. Join with "||", never ",": names can have commas.

## lofty can panic on unusual files — guard tag reads / writes

**Symptom.** Halo quits while saving tags (or reading them in the tag editor) for one odd file.

**Cause.** lofty 0.21 panics on some inputs instead of returning an error, and `app::bg` treats a panicking background task as fatal.

**Fix.** Everything in `halo_tags` runs lofty inside `guarded` (`catch_unwind`), so a panic becomes that file's error. Also: BPM lives under `ItemKey::IntegerBpm` for ID3v2 (TBPM) and MP4 (tmpo) but `ItemKey::Bpm` for Vorbis / APE — `write_fields` picks by tag type.

---

## Undoing an old rename: tags first, then the file

**Symptom.** Undoing a rename made by the old Tag editor page leaves the lyrics behind, or can't find the file. (The compact editor no longer renames; older `tag_edit_history` can still hold renames.)

**Cause.** A rename is stored as a `FileName` change (`HaloField::FileName`) (old / new full path) in `tag_edit_history`. Lyrics files are found by the song's name with `.lrc` (`lyrics.rs`), so they must move with it; and undo must start from the *new* path.

**Fix.** `change_file` writes tag fields to the current path, then `rename_song` renames the song and its `.lrc` (if the target name is free), then `update_db` sets `tracks.file_path`. Undo takes the current path from the change's `new` value. History is stored by field name (`"Title"`, `"ArtPath"`, `"FileName"`…): `EditField` is `#[serde(untagged)]` over `halo_tags::Field` and `HaloField`, so those names must not change (`older_history_still_reads`).

---

## "The cover" is the front-cover picture — or the first picture of any type

**Symptom.** A new cover is saved but players (and Halo after a rescan) still show the old one; or undo leaves an extra picture behind.

**Cause.** Many downloaded files store the cover as picture type 6 ("media") or 0 ("other"), not 3 ("front cover"), and Halo's scanner simply shows the **first** picture. Adding a front cover next to the old picture leaves the old one first.

**Fix.** `halo_tags::write` with `Field::Cover` (`set_cover`) replaces the cover slot (`cover_slots`: every front-cover picture, else the first picture) in place, so the new cover is first and other pictures (back cover…) keep their order. The old pictures are cached with their types (`Value::Pictures`) so undo restores them exactly; `Field::ArtPath` restores `tracks.album_art_path` alongside. Covers change only for one song or songs from one album (`cover_scope`). Note when checking MP3s by hand: ID3v2.4 frame sizes are syncsafe integers.

---

## A file with only a simple tag (WAV INFO, AIFF text, ID3v1) has no room for a cover

**Symptom.** Saving says "Saved", but the cover, album artist or composer isn't in the file.

**Cause.** lofty writes into the tag the file has, and silently drops what that kind of tag can't hold.

**Fix.** `halo_tags::write` gives such a file (`SIMPLE`) its format's full tag, copied from the simple one, writes there, and keeps the simple one in step (`set_simple`).

---

## Saving tags of the song that plays: step aside first

**Symptom.** The playing song jumps or clicks when its tags or cover are saved (MP3, FLAC, OGG).

**Cause.** The file is rewritten in place; a cover of another size moves the sound under the open decoder.

**Fix.** Before writing, `tag_editor::step_aside` has the player go on from a copy of the file in the cache (`PlayerHandle::step_aside`). Everything new that writes music files must do so too, or skip the playing song. To measure: the ignored test `audio::tests::tags_about`, recorded as under "Clicks when seeking".

---

## Composer photos: busy MusicBrainz, and Deezer's other artists

**Symptom.** A composer gets no photo although MusicBrainz has one, or gets someone else's photo.

**Cause.** MusicBrainz sometimes answers `{"error": "…server is currently busy…"}` (HTTP 503) even within the rate limit. Deezer's artist search returns other popular artists next to the match, and a placeholder URL (`/artist//…`) for artists without a photo.

**Fix.** `composer_images::find_image` falls through MusicBrainz ("image" relation → Commons) → Wikidata (P18 → Commons) → Deezer, and only stores "none found" when every source *answered*; a failure stores nothing, so it's retried next time. Deezer counts only for the exact folded name in the automatic pick (`DeezerArtist::exact`), close names (≥ 0.8) only as suggestions; placeholders are skipped. Lookups happen only when a composer is shown (`Halo::want_composer_images`), one at a time on the `composer-images` thread, never with Settings → Library → "Download composer images" off. A photo the user picks or removes is `manual` and never replaced. `cargo test -p halo-backend -- --ignored composer_image_live` makes real requests.

---

## Cover optimiser: it rewrites music files — slowly, reversibly, never while busy

**Symptom.** Covers in music files changed without the user editing them; or a scan / tag-editor save and the optimiser fight over a file; or the folder watcher rescans again and again.

**Cause.** `cover_optimizer` (Settings → Library → "Shrink oversized covers", on by default) shrinks covers over 500 KB (`LIMIT`) inside the music files to ≤ 750 px JPEGs, one song at a time, starting a minute after launch.

**Fix / rules.** It only touches covers over 500 KB; keeps each picture's type and position (`halo_tags` cover writer); backs the originals up in `<cache>/cover-backups` + `cover_backups` for 30 days ("Restore original covers" puts them back byte for byte and marks the songs `cover_state = 3`, never shrunk again); waits while `busy::is_busy()` (scans and tag-editor saves hold a `busy::Guard` — new writers to music files should too); skips the playing song; registers its writes with `watcher::ignore_own_write` so they don't trigger rescans. Halo-only copies (folder images) are shrunk in the cache only. Unreferenced album-art cache files (not in tracks, tag-editor undo history or backups) older than a day are swept at start. `tracks.cover_state`: NULL unchecked, 1 done, 2 failed (retried after a week), 3 restored. The scanner records the biggest picture's size in `tracks.cover_bytes` (migration 023); the job only opens songs whose `cover_bytes` is over 500 KB or NULL (not known: scanned before 023, or no picture in the file but a cover from elsewhere), so new code that writes covers should keep it right (the optimiser sets it after shrinking; a rescan that finds a cover grown past the limit resets `cover_state`, unless it is 3). It starts 5 minutes after launch and pauses 5 s between songs. `tag_editor::update_db` records the size of a cover the user saves. "Restore" skips a song whose pictures are no longer those Halo wrote (`still_ours`): the user chose another since. On a phone nothing runs by itself: see "Android: changing music files".

---

## Cover search: never MusicBrainz alone

**Symptom.** "Search online" for a cover says "No answer", again and again, with a working connection.

**Cause.** MusicBrainz was the only place asked, and can answer "busy" (503) for minutes whatever the client does.

**Fix / rules.** `metadata_editor::search_cover_art` asks Apple's catalogue (iTunes Search API: no key, about 20 requests a minute) at the same time, and waits for a busy MusicBrainz only when Apple found nothing. One silent place is no failure. The album is looked for by its plain name (`plain_album`: no brackets, no web addresses); when no title is the same, once more without the artist, as a song's artist is often only its singer. Apple's picture addresses end in the size (`/1200x1200bb.jpg`); only the Cover Art Archive has `-250` / `-1200`. Deezer's album search came back empty here, so it isn't used. `cargo test -p halo-backend covers_online -- --ignored --nocapture` asks the real ones.

---

## MusicBrainz: one request per second, with a real User-Agent

**Symptom.** MusicBrainz lookups start failing with HTTP 503, or the client gets blocked.

**Cause.** MusicBrainz allows about one request per second per client and wants a User-Agent that names the app and a contact URL.

**Fix.** Call `commands::musicbrainz::mb_rate_limit()` before every request and send `musicbrainz::user_agent()` (composer images do): requests stay ≥ 1.1 s apart process-wide, with `HaloMusicPlayer/<version> ( <repo URL> )`. (The `name_lookups` table from migration 013 is no longer used: the name lookup left with the old Tag editor page.)

---

## Migration files must be wired into `migrations.rs` by hand

**Symptom.** A table defined in `crates/halo-backend/migrations/*.sql` doesn't exist at runtime. Code that writes to it with `let _ = conn.execute(...)` fails silently (this is how the Last.fm offline scrobble queue lost every queued scrobble).

**Cause.** The runner in [crates/halo-backend/src/db/migrations.rs](../crates/halo-backend/src/db/migrations.rs) doesn't scan the directory — each file is `include_str!`'d explicitly behind a `PRAGMA user_version` check. Two files once shared the `007_` prefix (`007_waveform.sql`, `007_lastfm.sql`); only one was wired up, so `lastfm_scrobble_queue` was never created.

**Fix.** Every new `.sql` file gets a unique next number **and** a matching `if version < N` block. The scrobble queue now lives in `009_lastfm_queue.sql` (idempotent `CREATE TABLE IF NOT EXISTS`, safe on any DB).

---

## Queue positions must stay contiguous; bulk queue writes must be one transaction

**Symptom.** "Play All" / "Shuffle Play" on a big library freezes the app for seconds (UI state, media keys and the 250 ms ticker all stall). Or, after a hand-written queue edit, Next/Previous play the wrong track.

**Cause.** Two things, both measured at 50k tracks:
- Row-by-row autocommit inserts cost one WAL commit each — `replace_queue` took **~7.2 s**, all while holding the DB `Mutex`. One transaction + one prepared statement: **~150 ms** (debug build).
- `track_at_index` used to `ORDER BY position LIMIT 1 OFFSET n` with no index (~17 ms per Next). It is now an indexed point lookup `WHERE position = n` (~0.02 ms, `010_queue_position_index.sql`), which is only correct because **every queue writer keeps `position` contiguous 0..n-1** (`replace_queue` numbers from 0, `add_to_queue` appends at MAX+1, `remove_from_queue` deletes + shifts down in one transaction, `move_queue_position` (Up next drag) parks the row at -1, shifts the range and drops it in one transaction, `keep_only_position` (Up next Clear) leaves one row at 0). A gap falls back to the old OFFSET query, so it stays correct, just slower.

**Fix / rule.** Any new queue write (reorder, insert-at, bulk add) must keep positions contiguous and run inside `conn.unchecked_transaction()`. With shuffle on, the Up next panel reorders the shuffle order (`ShuffleOrder::move_upcoming`), not queue positions — positions only mean play order when shuffle is off. Shuffle state is kept in memory (`ShuffleState`); persist the cursor per move and the full order only when it changes — don't reintroduce a full JSON round-trip per Next. Re-measure with `cargo test -p halo --lib large_queue_timing -- --ignored --nocapture`.

---

## "Open with Halo": three delivery paths, Explorer launches one process per file

**Symptom.** Selecting several files in Windows Explorer → Open plays only the last one. Or double-clicking works on Windows/Linux but not macOS. Or a Linux `.deb` install doesn't offer Halo for audio files.

**Cause.**
- Windows Explorer starts **one process per selected file** (`halo.exe "file"`), each forwarded to the running instance over the single-instance socket ([crates/halo-app/src/single_instance.rs](../crates/halo-app/src/single_instance.rs)) as a separate message. Each replacing the queue means only the last survives.
- macOS never passes files as argv — they arrive as an "open documents" Apple Event. iced/winit exposes no API for it, so **files opened while Halo is already running on macOS are not handled yet** (known gap).
- Linux association comes from `MimeType=` in the `.desktop` file. Our deb template ([crates/halo-app/linux/halo.desktop.hbs](../crates/halo-app/linux/halo.desktop.hbs)) must keep its `MimeType` line. `mimeType` values must match what shared-mime-info detects (e.g. `.ogg` sniffs as `audio/x-vorbis+ogg`, `.wav` is `audio/vnd.wave`), hence the `;`-separated lists in the `fileAssociations` of [crates/halo-app/Cargo.toml](../crates/halo-app/Cargo.toml).
- AppImage cannot register file associations at all (needs AppImageLauncher / appimaged).

**Fix.** All paths funnel into `open_files::enqueue` ([crates/halo-backend/src/open_files.rs](../crates/halo-backend/src/open_files.rs)), which coalesces for 300 ms before opening the batch as one queue. Cold-start argv is handled in `main` via `Backend::handle_launch_files` *instead of* `resume_on_launch`; forwarded launches go through `Backend::handle_forwarded_args`. `PLAYABLE_EXTENSIONS` and the packager `fileAssociations` must list the same formats (only ones rodio can decode — not opus/wma).

---

## Single instance: claim the socket name before `Backend::start`; the name is per user

**Symptom.** Opening several files with Halo closed starts several Halos, all playing. Or, with two users logged in, the second user's launch does nothing (it went to the first user's Halo). Or (Windows) a file opened while Halo runs plays but the window only flashes in the taskbar.

**Cause.**
- Explorer starts one process per selected file, all at once. If each first tries to connect, then starts the backend (DB, audio device: hundreds of ms), and only then listens, every one of them finds nobody listening and becomes a full Halo.
- Linux abstract sockets and Windows `\\.\pipe\` names are machine-wide, not per user.
- Windows lets only the process the user just launched take the foreground; the running Halo is a background process, so `gain_focus` only flashes.

**Fix.** [crates/halo-app/src/single_instance.rs](../crates/halo-app/src/single_instance.rs): `claim()` runs first in `main` (after `prefer_x11`, which must precede any thread). Creating the listener *is* the lock — Windows sets `FILE_FLAG_FIRST_PIPE_INSTANCE` (interprocess does this), Linux abstract names are exclusive, and `try_overwrite` stays off. A launch that gets `AddrInUse` retries connect/create for up to 5 s instead of starting. The primary accepts immediately and holds messages in an `Inbox` until `Primary::attach(backend)`. The name is `com.saravix.halo.<uid>.sock` (Unix) / `….<USERNAME>.sock` (Windows). The forwarding process calls `AllowSetForegroundWindow(ASFW_ANY)` before sending, so the running Halo may raise itself. On Linux/X11, KWin's focus-stealing prevention may still refuse `_NET_ACTIVE_WINDOW` from the running Halo (it marks the window "demands attention" instead); winit gives no way to pass the launcher's `DESKTOP_STARTUP_ID` along.

---

## Never call `emit_state` (or anything that locks the DB) while holding the DB lock

**Symptom.** The whole app freezes — UI stops updating, media keys and buttons do nothing — after a specific action. Reproduced case: shuffle on, Next past the end of the queue, then Previous.

**Cause.** The DB connection is a `std::sync::Mutex<Connection>`, which is **not re-entrant**: locking it again on the same thread blocks forever. `previous_track` called `emit_state(&app)` inside the block where it still held `conn`; `emit_state` → `build_full_state` locks the DB again → self-deadlock. The 250 ms ticker then blocks on the same lock, so everything stops. (The branch only ran at the start of a shuffle pass, which is why it went unnoticed.)

**Fix / rule.** Inside a `let conn = db.lock()…` scope, only use `&conn`-taking helpers. Call `emit_state`, other command fns, or anything that does `app.state::<Mutex<Connection>>().lock()` / `b.db().lock()` only after the guard is dropped (end the block or `drop(conn)`). Lock order for other state is DB first, then `ShuffleState` / `LastFmState`. MPRIS (`busctl --user call org.mpris.MediaPlayer2.halo /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player Next`) drives the same command paths as the buttons — handy for reproducing.

---

## Windows SMTC needs the main window's HWND — keep the main window alive

**Symptom.** No media-panel integration on Windows, and `media controls init failed` in the log; or SMTC stops reacting after the main window is closed.

**Cause.** souvlaki's Windows backend `expect`s an HWND (it panics without one), and the SMTC session is bound to that window.

**Fix.** `Halo::start_media_controls` ([crates/halo-app/src/app.rs](../crates/halo-app/src/app.rs)) fetches the HWND with `window::run` + `raw-window-handle` *after* the main window has opened and only then calls `Backend::start_media_controls`. Closing to tray and opening the mini player **hide** the main window (`window::set_mode(Hidden)`); never `window::close` it while the app keeps running.

---

## Linux tray icon needs its own GTK main loop

**Symptom.** No tray icon on Linux, or a panic about GTK not being initialised.

**Cause.** `tray-icon` uses libappindicator / GTK, which needs `gtk::init()` and a running `gtk::main()`. winit (iced) doesn't drive GTK.

**Fix.** [crates/halo-app/src/tray.rs](../crates/halo-app/src/tray.rs) builds the icon on a dedicated `halo-tray` thread that calls `gtk::init()` then `gtk::main()`. On Windows/macOS the icon must instead be created on the main thread, which is where iced runs `update` (done on the first `WindowOpened`). Menu / click events reach iced via channels → `tray::events()` subscription.

**Desktop coverage.** libayatana-appindicator talks StatusNotifierItem (SNI) + DBusMenu, and falls back to a legacy XEmbed icon on X11 when no SNI watcher exists:

| Desktop | Tray |
|---|---|
| KDE Plasma, COSMIC, Deepin, Cinnamon (xapp-sn-watcher), XFCE 4.16+ (Status Tray), Budgie 10.9+ | SNI |
| Older XFCE / Budgie, MATE | XEmbed fallback (X11 only) |
| GNOME | none, unless the AppIndicator extension is installed (`gnome-shell-extension-appindicator`; the .deb Suggests it) |

- SNI hosts usually open the menu on **right**-click (left-click on KDE, since appindicator items set `ItemIsMenu`). There is no left-click "Show" event on Linux; use the menu's "Show Halo Music Player".
- **No tray, no hiding:** with "minimize to tray", the close button first calls `tray::host_available()`. It checks for a D-Bus `org.kde.StatusNotifierWatcher` with `IsStatusNotifierHostRegistered`, or an X11 `_NET_SYSTEM_TRAY_S<n>` owner, and minimizes instead of hiding when neither exists. Otherwise plain GNOME users would lose the window until they relaunch Halo.
- **Headless testing:** `dbus-launch` fails in the sandbox; use `dbus-run-session -- …`. `stalonetray` provides an XEmbed tray and `gtk-sni-tray-standalone --watcher` an SNI tray; both are on Ubuntu's apt.

---

## Tray actions are lost if `tray::events()` starts before the channel exists

**Symptom.** The tray icon and menu appear, but clicking Play/Pause, Show Halo Music Player, Mini player or Quit does nothing.

**Cause.** `tray::events()` takes the receiver out of a static once, when iced starts the subscription — which is *before* `tray::create()` runs (on the main window's first `WindowOpened`). If the channel didn't exist yet, the stream got `None`, idled forever, and iced never rebuilds a subscription whose identity didn't change.

**Fix.** `events()` calls `channel()` before taking the receiver ([crates/halo-app/src/tray.rs](../crates/halo-app/src/tray.rs)). Whatever runs first creates the channel.

---

## Mini player position is stored in physical pixels; iced positions are logical

**Symptom.** The mini player "doesn't open": the main window hides but no mini window is visible (it's off-screen), typically on a scaled (125–200 %) display or after unplugging a monitor.

**Cause.** `mini.pos.x/y` in `app_state` are **physical** pixels — the Tauri build saved them that way and the DB is shared. iced's `window::Position::Specific` and `window::Event::Moved` are **logical**. Reading physical values as logical pushes the window past the screen edge by the scale factor.

**Fix.** [crates/halo-app/src/components/mini.rs](../crates/halo-app/src/components/mini.rs) opens in two steps:
1. Fetch `window::scale_factor(main)`.
2. `commands::mini::open_position_physical` clamps the saved physical position into the nearest monitor's work area (Win32 `MonitorFromPoint` + `GetMonitorInfoW`), and the result is divided by the scale.

Saves multiply by the same scale and clamp again; a window dropped outside the work area is moved back, as the Tauri build did. The mini size (`mini.w/h`) is **logical** and clamped to 280×30 … 480×600 on read and save; the Tauri build never saved one, so a missing value means the 280×30 strip. Layout breakpoints (`layout_for` in `mini.rs`) depend on the height only, so a resize through the strip/card boundary swaps the whole view. `transparent: true` is set only on Linux (it lets GTK honour the 30 px height); on Windows a transparent wgpu surface can leave the window blank.

---

## Wayland: no hiding, no always-on-top, no positioning, so Halo runs under XWayland

**Symptom.** On a Wayland session (MX / Debian KDE Plasma, GNOME), opening the mini player leaves the main window on screen, the mini player isn't kept above other windows and ignores its saved position, and close-to-tray doesn't hide.

**Cause.** Wayland gives clients no way to do those things, and winit 0.30's Wayland backend makes `set_visible`, `set_window_level` and `set_outer_position` no-ops. winit picks Wayland whenever `WAYLAND_DISPLAY` is set. (The Tauri build hid windows through GTK, which unmaps the surface on Wayland.)

**Fix.** `prefer_x11()`, first thing in [crates/halo-app/src/main.rs](../crates/halo-app/src/main.rs), removes `WAYLAND_DISPLAY` / `WAYLAND_SOCKET` when `DISPLAY` is set, so winit (and GTK for the tray) use X11 through XWayland, where KWin and Mutter honour unmapping, `_NET_WM_STATE_ABOVE` and window positions. It must run before any thread starts. `HALO_WAYLAND=1` keeps native Wayland, accepting the limits above. Programs Halo launches get the original `WAYLAND_DISPLAY` back through `crate::open_url`; use it instead of `open::that`. Trade-off: on a fractionally scaled GNOME display XWayland windows may look soft.

---

## MPRIS `desktop_entry` must match the installed `.desktop` basename

**Symptom.** GNOME Shell's media widget shows a generic icon for Halo.

**Cause.** The widget resolves the app icon from MPRIS `DesktopEntry`. cargo-packager names the desktop file after the **binary** (`halo.desktop`), whereas Tauri's bundler used the product name.

**Fix.** `desktop_entry: "halo"` in [crates/halo-backend/src/audio/media_controls.rs](../crates/halo-backend/src/audio/media_controls.rs). The window app-id is set to `com.saravix.halo` (`platform_specific.application_id`), matching `StartupWMClass` in the template.

---

## The `.deb` package is `halo-music-player`, not `halo`

**Symptom.** `dpkg -s halo` / `apt remove halo` says the package is not installed, although `/usr/bin/halo` exists. Release #15's `.deb` install test failed on Debian 12 and 13 this way (`dpkg -s halo | grep …` → exit 1).

**Cause.** cargo-packager names the Debian package after `productName` in kebab case ("Halo Music Player" → `halo-music-player`). The binary, the `.deb` file name (`halo_<version>_amd64.deb`) and `halo.desktop` follow the binary name instead.

**Fix.** Use `halo-music-player` for dpkg/apt commands, or read the name from the file (`dpkg-deb -f halo_*.deb Package`), as the release workflow's install test does. Changing `productName` renames the package, so an upgrade would install alongside the old one instead of replacing it.

---

## iced: `renderer.with_layer` escapes the parent's clip

**Symptom.** Text in a virtualised list paints outside the table / scrollable bounds (e.g. a half-scrolled row's title drawn over the border).

**Cause.** A new layer's clip rectangle is absolute; it is not intersected with the clip of the scrollable you're inside.

**Fix.** In custom widgets, draw text with `fill_paragraph(…, clip_bounds)` where `clip_bounds = bounds ∩ viewport` instead of wrapping it in `with_layer`. See `TextLine::draw` in [crates/halo-app/src/widgets/textline.rs](../crates/halo-app/src/widgets/textline.rs).

---

## iced: `Length::FillPortion(0)` is not zero width

**Symptom.** A progress bar at 0% renders completely full.

**Cause.** A zero portion still takes space when it's the only fill sibling with content.

**Fix.** Use `ui::progress(fraction, …)` ([crates/halo-app/src/ui.rs](../crates/halo-app/src/ui.rs)), which special-cases 0% and 100%.

---

## iced: `responsive` closures run more than once

**Symptom.** A cell inside `responsive` renders correctly once, then empty after a resize / re-layout.

**Cause.** iced may call the `responsive` closure on every layout. Moving an element out of a `RefCell` inside it (`take()`) leaves nothing for the next call.

**Fix.** Build everything inside the closure from borrowed data. For grids, `common::vgrid` passes the computed cell width to the item builder instead (used to make album art / avatars square).

---

## iced: the cursor inside a `scrollable` is in content coordinates

**Symptom.** A right-click menu opens at the right spot at the top of a list, but lower and lower the further the list is scrolled.

**Cause.** A `scrollable` translates the cursor it passes to its children by the scroll offset, so `cursor.position()` in a row is a position in the scrolled content, not in the window.

**Fix.** Anything that needs the on-screen position (the context menu) gets it from a widget outside every scrollable: `widgets::probe::RightClickProbe`, an invisible top layer of the main window that publishes right-click positions in window coordinates without capturing events or reporting a mouse interaction (a stack only hides the cursor from lower layers when an upper one reports an interaction). The row just says "open my menu" (`context_menu::Msg::Open`); the menu takes the position from the probe's `RightAt`, whichever of the two messages comes first.

---

## iced: every message rebuilds the whole UI — scroll events go through `scroll_gate`

**Symptom.** Scrolling a long list lags, worst with the software renderer (Settings → Appearance → Renderer → Software, `ICED_BACKEND=tiny-skia`) on a large window.

**Cause.** iced 0.14 rebuilds every window's `view` after any message, and `scrollable::on_scroll` sends one per wheel event (two per wheel click under X11). Remembering the scroll position that way rebuilt every row each event. Separately, tiny-skia repaints every quad that touches the scrolled area each frame, anti-aliased and through a clip mask when the quad is bigger than that area: a full-page background quad costs about half a frame at 2560×1440.

**Fix.** [pages/common.rs](../crates/halo-app/src/pages/common.rs): `ScrollMemory` stores each list's offset in a shared map from inside the `on_scroll` closure (no rebuild), and [widgets/scroll_gate.rs](../crates/halo-app/src/widgets/scroll_gate.rs) drops the `Scrolled` message unless the rows to show change. `vlist` / `vgrid` show rows in blocks (8 rows / 4 grid rows) so that happens once a block, not once a wheel step (60 px steps against 56 px rows defeat a per-row check); `scroll_page` never forwards it. New scrollables: use these, not a bare `on_scroll` that sends a message. In [app.rs](../crates/halo-app/src/app.rs) a square window paints no page / shell background: the window clear (`main.rs` style) already is the theme background. A rounded window can't skip it (transparent clear). Measured in the headless KWin sandbox, 20k songs, 150 wheel clicks: rebuilds 300 → 55; frames drawn at 2560×1440 square ≈ 40 → ≈ 115; rounded ≈ 55 (the masked page fill remains).

---

## Software renderer: a quad's shadow ignores the damage clip, so dialogs get darker

**Symptom.** With the Software renderer, a dialog (Edit tags…, any with a text field) turns dark and dim, a little more each time something inside it repaints (the text cursor blinks, a button is hovered); the dark area also reaches past the card.

**Cause.** `iced_tiny_skia` repaints only damaged rectangles, but draws a quad's shadow with `draw_pixmap(…, None)`, no clip: every small repaint paints the card's shadow (50 % black, full strength under the card) over the whole shadow area again, and the card itself is only redrawn inside the damage rectangle.

**Fix.** [theme.rs](../crates/halo-app/src/theme.rs) `shadow_lg` / `shadow_sm` return no shadow when the launch renderer is Software (`renderer::at_launch`). Any new `Shadow` must come from them. Known gap: GPU mode that falls back to software for lack of a GPU still reports GPU, so it keeps the shadows (and the bug). Upstream: fix the clip in `engine.rs` `draw_quad`.

---

## Windows: "VCRUNTIME140.dll was not found"

**Symptom.** On a Windows PC without the Visual C++ Redistributable, `halo.exe` doesn't start: *The code execution cannot proceed because VCRUNTIME140.dll was not found* (v0.1.4 shipped like this).

**Cause.** Rust's MSVC target links the C runtime dynamically by default. Tauri's build script linked it statically; the iced port lost that.

**Fix.** `rustflags = ["-C", "target-feature=+crt-static"]` under `[target.x86_64-pc-windows-msvc]` in [.cargo/config.toml](../.cargo/config.toml); the `cc` crate (bundled SQLite) follows it. A `RUSTFLAGS` environment variable would replace these flags, so CI must not set one.

---

## Memory: glibc keeps freed heap from short-lived threads

**Symptom.** RSS climbs by 100–300 MB while skipping through songs and never comes back down, although nothing leaks (heap profilers show the memory freed).

**Cause.** glibc gives each allocating thread its own arena (up to 8 per core) and seldom returns freed pages to the OS. Every track change runs blocking tasks on tokio's pool (waveform decode, accent / blurred cover decode, lyrics), and large freed buffers raise glibc's mmap threshold, so later big buffers come from those arenas and stay resident.

**Fix.** [`mem::limit_arenas`](../crates/halo-backend/src/mem.rs) caps glibc at 2 arenas, first thing in `main` (an explicit `MALLOC_ARENA_MAX` wins), and the ticker calls `mem::trim` (`malloc_trim`) 3 s after a track change; the thumbnail worker trims when its queue empties. Don't buffer a whole song: [`extract_peaks`](../crates/halo-backend/src/scanner/waveform.rs) streams block sums (it used to hold ~50 MB per track change).

---

## Memory: never draw a full-size cover in a list

**Symptom.** Hundreds of MB once Albums / Home have been shown; slow first paint of a grid.

**Cause.** `image::Handle::from_path(original)` decodes the whole file (covers in the art cache go up to 1440 px, ~8 MB of pixels each) even when drawn at 40 px, and the renderer keeps it while it is on screen.

**Fix.** Go through `ui::art` / `ui::art_sized` (or [`thumbs::pick`](../crates/halo-app/src/thumbs.rs) directly) with the drawn size: ≤ 64 px gets a 128 px thumbnail, ≤ 192 px a 384 px one, bigger the original (full-screen cover). A missing thumbnail shows the placeholder and is made by the `halo-thumbs` worker, which wakes the UI (`Message::ThumbsReady`). Worker threads that only need colours (accent, blurred background) use `thumbs::ensure(path, SMALL)`.

---

## Renderer: wgpu is limited to one backend (Vulkan on Linux, DX12 on Windows)

**Symptom.** With `WGPU_BACKEND` unset, startup spends ~450 ms before the first frame and RSS is ~210 MB on Linux, most of it graphics drivers.

**Cause.** iced's window compositor asks wgpu for `Backends::all()`. wgpu is built with its default features, so Linux initialises OpenGL / EGL next to Vulkan, and Windows initialises DX12, Vulkan and OpenGL. macOS only compiles Metal. (On Linux the Vulkan loader also loads every installed ICD, lavapipe + LLVM included; disabling it saved only ~4 MB, so it is left alone.)

**Fix.** `prefer_one_gpu_backend` in [main.rs](../crates/halo-app/src/main.rs) sets `WGPU_BACKEND=vulkan` (Linux) / `dx12` (Windows) before any thread starts, unless already set. Linux, back to back: ~450 → ~375 ms, 211 → 187 MB. Windows: not measured yet. Without that backend iced falls back to tiny-skia by itself, as long as `ICED_BACKEND` is not forced (tested on Linux with `WGPU_BACKEND=dx12`). tiny-skia is lighter at rest (~68 MB, ~80 ms startup) but costs ~35 % of a core while covers fade at 1200×750, growing with window pixels. Users choose in Settings → Appearance → Renderer ([renderer.rs](../crates/halo-app/src/renderer.rs)): the pref is read from the database file before any thread starts (`ui::read_pref_early`) and sets `ICED_BACKEND=tiny-skia`; it applies at the next launch.

---

## Rounded main-window corners: transparent window + painted corners (Linux / macOS), DWM (Windows)

**Symptom.** With Settings → Appearance → Window → Corners = Rounded, the window corners are black or square, or the window is blank on Windows.

**Cause.** iced can't clip children to a rounded rectangle, and a transparent wgpu surface can leave a Windows window blank (same reason as the mini player). A rounded window must also be created transparent, so the choice (`ui.window.corners`) is read from the DB at the start of `main` (`chrome::apply_saved`) and only applies from the next launch.

**Fix.** [crates/halo-app/src/chrome.rs](../crates/halo-app/src/chrome.rs): on Linux / macOS the window is `transparent`, the daemon style drops the theme background, the outer shell container is `theme::clear` (and the page container paints the background itself; a square window leaves both to the window clear; decide this by `chrome::paints_corners`, never by `corner_radius`, which is 0 while maximised although the window is still see-through), and only the two bars that touch the corners (title bar, now-playing bar) draw rounded corners (`Halo::corner_radius`, 12 px). It is 0 while maximised (`window::is_maximized` after every `Resized`) and in full-screen now playing. On Windows the window stays opaque and DWM rounds it (`platform::set_corner_rounding`, `DWMWA_WINDOW_CORNER_PREFERENCE`; Windows 11 only). Known: dialog scrims dim the transparent corners a little. The Windows and macOS paths are untested (no hardware).

---

## Audiobooks are hidden by `tracks.kind`: every music query must filter it

**Symptom.** Audiobook files show up in the music library, search, Home shelves, stats or a smart playlist; or music vanishes after a change to the book rules.

**Cause.** Books live in the same `tracks` table as music. `tracks.kind` is `'music'` or `'audiobook'`, set by `commands::audiobooks::reclassify` (genre Audiobook / Spoken Word, `.m4b`, the folders in `audiobooks.folders`; master switch `audiobooks.enabled`, off = all music). Nothing filters automatically.

A book is a folder: `reclassify` also sets `tracks.book_key` (the folder; folder + album for `.m4b`s that share one) and moves `audiobook_state` along when a key changes, so never group books by album and call it after any path change.

**Fix / rule.** Any new user-facing listing of songs, albums, artists, genres … must add `t.kind = 'music'` (`library::MUSIC`); junction joins use `AND x.track_id IN (SELECT id FROM tracks WHERE kind = 'music')`. Lookups by track id (player, lyrics, covers) stay unfiltered; the tag editor shows books too. `reclassify` runs after migration 016, every scan, `import_paths` and tag-editor save / undo — call it after any new code path that changes genres or adds files. The test `music_views_do_not_see_books` covers the main views. Only scanned songs can be books, so an audiobook folder outside the library gets a `folders` row with `audiobooks_only = 1` (`audiobooks::sync_folders`): scanned and watched like the others, not listed under Settings → Library, removed (songs `missing`) with the audiobook folder; the scanner takes `.opus` / `.wma`, but no decoder plays them.

---

## Music and the book share `queue`: check who owns it before writing

**Symptom.** Songs end up inside a book, the music queue is lost after listening to a book, or a book's progress jumps.

**Cause.** `queue` always holds what the player plays. While a book is active (`app_state['player.book']` = its key) the music queue waits in `music_queue`, with its index, position, shuffle order and repeat as JSON in `app_state['music.session']`.

**Fix / rule.** [sessions.rs](../crates/halo-backend/src/commands/sessions.rs) is the only place that moves queues between the two. Code that adds songs checks `sessions::active_book` and uses `add_to_music`; code that replaces the queue calls `audiobooks::leave` (saves the book's place) and then `begin_book` / `end_book`. Anything that deletes songs "not in the queue" must also look in `music_queue`. A book's progress is written only through `audiobooks.rs`, and nothing is written while `is_temporary()`; lock the DB before `SAVER` / `LISTENING`, never after. Load the file first (`player::load_track`) and switch the queue after: a file that can't be opened must not leave the book's bar over a playing song. `finished` is only taken away by a regular jump or "Mark as unplayed".

**Reference.** `commands/audiobooks.rs` (`play_book`, `step_book`, `decide`), tests in both files.

---

## Audiobook tags (narrator, series, description): lofty has no generic slot for some

**Symptom.** A narrator or description written through lofty's generic `Tag` is silently dropped (`Tag::push` returns `false`), or lands in an MP3 as a `TXXX` frame with no name.

**Cause.** lofty 0.21 only accepts the `ItemKey`s it maps for a format, and its generic `Tag` doesn't carry ID3v2 user text frames (`TXXX:NARRATOR`, `TXXX:DESCRIPTION`) at all.

**Fix.** `halo_tags::book` (crates/halo-tags/src/book.rs) owns these fields: series / series number use `ItemKey::Movement` / `MovementNumber` (`MVNM`/`MVIN`, `©mvn`/`©mvi`, `MOVEMENTNAME`/`MOVEMENT`); MP4 narrator (`©nrt`) and Vorbis / APE `NARRATOR` / `DESCRIPTION` go in with `push_unchecked`; MP3 narrator / description are read and written on the file's own `Id3v2Tag` (`MpegFile::read_from`, `insert_user_text`) after the generic save — a later generic save keeps those frames. Other ID3 hosts (AIFF, WAV) can't store them: the editor reports an error. Migration 022 adds the columns and re-reads audiobooks on their next scan (it backdates `modified_at`).

---

## MP4 / M4A / M4B and OGG: rodio 0.20 can't, so `audio/mp4.rs` decodes them

**Symptom.** Playing an `.m4a` / `.m4b` (or computing its waveform) panics with "Seek errors should not occur during initialization"; after the audio thread's panic nothing plays any more until restart.

**Cause.** rodio 0.20 gives symphonia a media source whose `byte_len()` is `None`; symphonia's MP4 reader needs it to find the `moov` box (at the end of most files, e.g. everything ffmpeg writes without `faststart`) and returns `SeekError`, which rodio treats as `unreachable!`.

**Fix.** [crates/halo-backend/src/audio/mp4.rs](../crates/halo-backend/src/audio/mp4.rs) is rodio's symphonia decoder trimmed to MP4 with a source that knows its length; `audio::open_decoder` picks it by sniffing `ftyp` / `OggS`, and wraps every decoder in `catch_unwind`. OGG needs the same length (its reader panics on the first seek without one) plus symphonia's `ogg` feature, which rodio 0.20 never turns on. The test fixture `tests/data/tone-moov-at-end.m4a` has `moov` last. Re-check this when upgrading rodio (newer versions have `with_byte_len`).

---

## Playback speed: `SpeedSource` sits after the position counter

**Symptom.** Progress, seeking or chapters drift at speeds other than 1x, or music gets a time-stretch artefact.

**Cause / rule.** [crates/halo-backend/src/audio/stretch.rs](../crates/halo-backend/src/audio/stretch.rs) is WSOLA after `PositionSource`, so the sample counter keeps counting *file* time while the speaker gets the stretched audio — keep that order (decoder → resampler → position → speed → EQ). At speed 1.0 it is a bit-exact pass-through; the speed is set per file before loading (`audiobooks::prepare` at the three load sites in `commands/player.rs`): a book's saved speed, 1.0 for music. The position leads the heard audio by up to ~50 ms (lookahead).

---

## Rescan never deletes: missing songs are `kind = 'missing'`

**Symptom.** A whole folder of songs vanishes after a rescan (drive not mounted), or deleted files linger in the library.

**Rule.** [crates/halo-backend/src/scanner/reconcile.rs](../crates/halo-backend/src/scanner/reconcile.rs): before importing, `follow_renames` points songs whose file is gone at the one new file in that folder with the same name but for case, spaces, punctuation and leading zeros; after walking a folder the scan marks its songs whose file is gone `missing` (hidden by the same `kind = 'music'` filters as audiobooks, `missing_since` = epoch seconds) and restores `missing` songs whose path was found. **Nothing is marked** when the folder isn't a readable directory, when the walk hit unreadable places (`walker::walk_checked` → `clean = false`), or when the scan found no files although the folder had songs; a song is only marked if its file really doesn't exist (a switched-off extension must not hide songs) and never the playing one. Deleted for good after 30 days / "Clean up now", but never rows in the queue (queue positions must stay contiguous) or a playlist. `reclassify` leaves `missing` (and later `temp`) alone. `release_folder` (folder removed in Settings) hides its songs and clears `folder_id`, which also lets the folder row be deleted with foreign keys on.

---

## Played-from-outside songs are `kind = 'temp'` rows

**Symptom.** Files opened with Halo / dropped with "Play now" show up in the library, or disappear while still in a playlist or the queue.

**Rule.** [crates/halo-backend/src/scanner/temporary.rs](../crates/halo-backend/src/scanner/temporary.rs): `import_paths(app, paths, ImportMode::Temporary)` marks a newly imported file with no library folder `temp` (hidden by the `kind = 'music'` filters); `ImportMode::Library` ("Add to library") leaves it a normal song and promotes an existing temp row. `purge_temp` deletes temp rows not in `queue` / `playlist_tracks` and not playing — it runs at startup, after a scan, in `set_queue_and_play` / `clear_queue` and every ~5 min; never delete queue rows by hand (positions must stay contiguous). `reclassify` skips `temp`; Last.fm's `fetch_meta` accepts `music` and `temp`. `process_file` (a scan finding the file in a library folder) turns `temp` / `missing` into `music` and sets `folder_id`, keeping the row and its stats — so `import_paths` must not call it for files that already exist. Plays of temp songs are counted per folder in `folder_suggestions` (`stats::record_play` → `scanner/suggestions.rs`, migration 019) for the Home nudge: 3 plays in a session, 1 at launch, snooze 7 days, "never" per folder, never for a folder inside the library or one that isn't there (unmounted).

---

## A song's artists are in tag order: order junction rows by `rowid`

**Symptom.** "Sujatha M, S. P. Balasubrahmanyam" shows as "S. P. Balasubrahmanyam, Sujatha M" (artists sorted A→Z instead of as tagged).

**Rule.** The scanner (`link_multi_values`) deletes and re-inserts a song's `track_artists` / `track_album_artists` / `track_composers` rows in tag order, so their `rowid` is the tag order. Per-song lists order by it (`ORDER BY ta.rowid`, `tc.rowid`), and "the song's first artist" (Last.fm, the smart-playlist artist sort, lyrics) is the lowest `rowid`, never `ORDER BY a.name`. Lists *of* artists / composers (the Artists page, album credits across songs) stay A→Z. Insert junction rows only in tag order (no `position` column, so no migration that would clash with other branches' numbers).

---

## Lyrics: composers stay out of queries, but count when checking a result

**Symptom.** Lyrics lookups for film songs fail or find the wrong song: the providers credit the composer (music director) as the artist, while the tags list the singers.

**Rule.** [commands/lyrics.rs](../crates/halo-backend/src/commands/lyrics.rs): queries send the title plus the song's artists minus its composers (`search_artists`, tag order; title only when nothing is left — the manual search form then starts with the artists anyway, `search_artist_text`), and fall back to the title alone. A result is taken automatically only if `is_match`: same normalised title (brackets, " - Remastered"-style suffixes and "feat." dropped), duration within 3 s, and one of the song's artists **or composers** inside the provider's artist credit (letters and digits only, so "D.Imman" = "D. Imman"). The two sources (LRCLIB and lrc.red, both documented open APIs) are asked in parallel; the pick is synced before plain, then the closest length (services list radio edits and remixes beside the original), then LRCLIB before lrc.red. Version words (live, remix, acoustic, instrumental, karaoke, cover, unplugged, demo) must agree on both sides: lyrics of another recording are worse than none. NetEase and JioSaavn were dropped (unofficial APIs with no terms for apps). If none of them can be reached the fetch returns an error and nothing is remembered as "not found" (`''`). Live check: `cargo test -p halo-backend live_providers -- --ignored --nocapture` (set `HALO_LYRICS_CONTACT` or lrc.red is skipped). Locally, synced beats plain (library copy first, then the `.lrc` beside the song), and the online fetch runs only while the lyrics are shown (`lyrics::on_shown`).

**lrc.red's terms** (lrc.red/api): send a `User-Agent` naming the app with a link **and a contact email** (`LRCRED_CONTACT`: a SimpleLogin alias that forwards to the maintainer, never a personal address; it is **not in the source** but compiled in from `HALO_LYRICS_CONTACT` — an env var or a line in the gitignored `build.env` (build.rs), a repo secret in `release.yml`. Empty = lrc.red is never contacted; after first creating the file, `touch crates/halo-backend/build.rs`), and **link back to lrc.red wherever its lyrics show** (the panel's status line and full screen use `lyrics::lrcred_link`). Its `.lrc` carries word tags (`<00:36.04>vaa`): `strip_word_tags` / `clean_lrc` remove them, or the timestamps show up in the text. A fetched text is stored as `[re:Halo; source=lrcred]` + LRC (`with_header` / `split_header`), which is how the credit survives a restart without a migration; a user's edit saves without the header. A source that answers 429 / 503 is left alone until its `Retry-After` (5–300 s) so track skipping doesn't hammer it. Per-source switches are the prefs `lyrics.source.lrclib` / `lyrics.source.lrcred` (on unless `false`); with none active the automatic fetch returns `source: "off"` and does **not** mark the song as searched.

---

## Profiling: `HALO_PROFILE=1`

`HALO_PROFILE=1` prints startup marks (`profile::mark`), every 5 s the number of messages per kind (`app::profile_count`; printed when the **next** message arrives, so a quiet stretch shows up late, not as zeros) and which player-state fields changed. [scripts/perf-measure.py](../scripts/perf-measure.py) measures startup / memory / CPU on a sandboxed copy of the library (volume 0, Last.fm signed out). The ticker sends `PlayerState` only when it changed; something that redraws 4×/s while paused is a regression.

---

## Updating itself: the next Halo must wait for the old one, with a clean environment

**Symptom.** After "Update and restart" Halo closes and doesn't come back. Or it comes back ignoring the Renderer setting, or as a Wayland window. Or a program started from the AppImage crashes on wrong libraries.

**Cause.**
- The new Halo finds the old one's single-instance socket, hands over its arguments and exits; then the old one ends too.
- `main` changes its own environment (`prefer_x11` removes `WAYLAND_DISPLAY`, `WGPU_BACKEND`, `ICED_BACKEND` from the Renderer setting), and children inherit it.
- On Linux `current_exe()` ends in ` (deleted)` once the package manager has replaced the file.
- An AppImage's runtime puts its own folders into `LD_LIBRARY_PATH` and others.

**Fix / rule.** All in [updater.rs](../crates/halo-backend/src/commands/updater.rs):
- `remember_start()` stays the **first line of `main`**: it keeps the original environment and program path. Programs the updater starts go through `as_started`.
- `restart_if_asked()` runs last in `main` and starts the new Halo with `HALO_RESTARTED=1`; `single_instance::claim` then waits (up to 15 s) for the socket instead of handing over, and removes the variable, so a Halo started later from Halo's browser doesn't wait.
- A package is used only if its size and SHA-256 are those GitHub lists (`digest`), found by the **end of its file name** (`Package::ending`): renaming the release files breaks updating for every installed Halo.
- The setup .exe gets `/P /R` (progress only, then start Halo). cargo-packager's MSI can't start the program after `/passive`, so a hidden PowerShell waits for Halo to end, runs `msiexec` and starts Halo.
- Preview and branch builds carry the plain version (`0.1.11`), so they are not offered the regular release of the same number, only the one after it.
- To try it: `HALO_RELEASES=http://127.0.0.1:8765/latest cargo build -p halo`, with a server that answers like GitHub's `releases/latest`. Other debug builds never look by themselves.

---

## Testing the UI headless (Xvfb)

**Symptom.** Under Xvfb the app panics (`libxkbcommon-x11.so could not be loaded`), or keyboard input (xdotool) never reaches the window, or the audio backend fails to start.

**Cause / Fix.**
- Install `libxkbcommon-x11-0` at runtime (winit dlopens it).
- There is no window manager, so X focus isn't given to the window: run `xdotool windowfocus <wid>` before typing.
- No sound card: create `~/.asoundrc` with `pcm.!default { type null }`. The null device consumes audio **much faster than real time**, so tracks end in a second or two — pause playback before testing anything that resets on track change (e.g. the lyrics editor).
- Set `XDG_RUNTIME_DIR` to an existing 0700 directory.
- **With a real window manager (KWin):** run a copy of `kwin_wayland` (the original has `cap_sys_nice`, which a sandbox won't execute) as `kwin_wayland --virtual --xwayland --no-lockscreen --exit-with-session script.sh` inside `unshare -r -n -m` + `dbus-run-session`. In the namespace, mount a tmpfs on `/tmp/.X11-unix` first (KWin refuses a socket dir it doesn't own). `-n` also keeps the abstract single-instance socket away from a running Halo. Keep `XDG_RUNTIME_DIR` short: the Wayland socket path must fit in 108 bytes. The script then sees `DISPLAY` and can use `xdotool`, `xprop` and `xwininfo` (e.g. `Map State`, `_NET_WM_STATE_ABOVE`).
  - The copy must keep the file name `kwin_wayland` (otherwise Qt can't load the `wayland-org.kde.kwin.qpa` plugin), and unset the desktop's `WAYLAND_DISPLAY` / `DISPLAY` first.
  - Screenshots: grabbing the root window (`x11grab`, `import -window root`) gives black under Xwayland; grab Halo's window: `xwd -id $(xdotool search --name '^Halo Music Player$') -silent > s.xwd && ffmpeg -i s.xwd s.png`.
  - Without `-n` (to reach the network, e.g. for lyrics) `unshare -r` still keeps the single-instance socket apart (its name has the uid, 0 inside), but there is **no PID namespace**: stop the test Halo by its PID, never `pkill -f …halo`, which also hits a Halo running on the desktop.
  - MPRIS works on the `dbus-run-session` bus: `dbus-send --session --dest=org.mpris.MediaPlayer2.halo /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player.Pause` (or `Seek int64:<µs>`) to pause right after launch and move to a lyric line.

---

## Template

```
## <short title>

**Symptom.** What you observe going wrong.

**Cause.** Why it happens — the underlying mechanism, not just "it's broken".

**Fix.** Concrete remediation, with file links to the relevant code.
```

---

## Clicks when seeking

**Symptom.** A click or crackle at every jump inside a song.

**Cause.** Three things: the old sound was cut and the new one started in the middle of a wave; `Sink::try_seek` decodes on the output's own thread; and an MP3 frame builds on the ones before it, so the first ones after a jump are loud noise.

**Fix.** A seek always loads the file anew on the worker's thread (`load_at` in [audio/mod.rs](../crates/halo-backend/src/audio/mod.rs)), decodes `RUN_UP_MS` before the position and throws that away, then the old sound fades out over 20 ms while the new one fades in ([audio/edges.rs](../crates/halo-backend/src/audio/edges.rs)). End a playing sink with `let_go`, not `stop()`.

**Measuring.** The ignored test `audio::tests::seek_about` plays `HALO_CLICK_FILE` and seeks about; `HALO_CLICK_PHONE=1` takes the phone's way. Use a sine tone and record it: `ALSA_CONFIG_PATH` = a file with only `pcm.!default { type plug slave { pcm { type file format raw file "|<program that reads at real speed>" slave.pcm { type null } } format FLOAT_LE rate 44100 channels 2 } }`. (With `/usr/share/alsa/alsa.conf` in that path it plays on the real speakers.) A sine obeys `x[n+1] + x[n-1] = 2cos(w)·x[n]`: what is left over is a click.

---

## Crossfade, near the end of a song, and the volume

**Symptom.** The crossfade doesn't happen, or happens twice; a song isn't counted; the volume crackles while it changes.

**Rules.**
- `AudioEvent::NearEnd` comes every 250 ms over the last 15 s. `on_near_end` starts the crossfade once what is left fits (`queue::crossfade_length`) and ignores events about a song that is no longer the current one. It counts the play and the scrobble itself, as no `TrackFinished` follows. No crossfade in audiobooks, or while the sleep timer waits for the song's end.
- A song's length comes from its tags reader (`file_length`), not from rodio, which is wrong for some formats.
- The volume is applied in [audio/edges.rs](../crates/halo-backend/src/audio/edges.rs) (`Fader::set_volume`, a 50 ms glide). rodio's own `Sink::set_volume` jumps every 5 ms and stays at 1.
- A phone always plays at volume 1 (`backend.rs`): it has no slider in Halo, and the desktop's first 0.75 made it 2.5 dB quieter than other players, which people hear as worse sound.
- Whatever can make the sound louder (equalizer, stereo width, later ones) goes *before* [audio/limiter.rs](../crates/halo-backend/src/audio/limiter.rs) in `decode_resampled`, and doesn't clamp: samples over 1 are cut off by the output, which is distortion (22% for a loud bass note at +6 dB, 0.01% with the limiter). What fits passes bit for bit.
- The sound's settings ([audio/eq.rs](../crates/halo-backend/src/audio/eq.rs)): `FILTERS` is everything that shapes it (ten bands, bass and treble, voice clarity), `EqState::wanted` says how many dB each should do now. `EqSource` looks every 32 frames and glides there, filter numbers included: changing them in steps clicks (`a_changed_setting_glides`). Filters at 0 dB are skipped, so nothing set = the recording, bit for bit. Something new that colours the sound goes into that list, and "Hold to hear the original" (`compare`, never saved) covers it.
- Bass and treble belong to music and to the output (`eq.tone`, in its profile too); voice clarity to audiobooks (`eq.book.clarity`, missing = Normal).
- The sleep timer *pauses* at its time. It waits 100 ms before the pause (the glide reaches silence) and after it (the pause reaches the sound) before giving the volume back.
- Equalizer: music and audiobooks each have one (`eq::Sound`, keys `eq.…` and `eq.book.…`, profiles by `book`). Both `EqState`s are always live (`PlayerHandle::sounds`); a file takes its own when it is loaded, as `audiobooks::prepare` says. So every new place that loads a file must call `prepare` first. To measure the switch: the ignored test `a_song_a_book_a_song`. `eq.general` keeps the setting of the outputs without a profile while one with a profile plays; go through `eq::follow_device`.

**Measuring.** The ignored tests `a_crossfade_counts_the_song_and_lets_the_sleep_timer_stop_it` and `when_the_time_is_up_the_song_keeps_its_place`, recorded as under "Clicks when seeking".

---

## Android: what the audio output and files need

- **The context.** cpal reaches Android's audio through `ndk_context`; `Native.init(context)` (crates/halo-ffi/src/android.rs) must run before `Halo` is made, or the first output panics.
- **The C++ runtime.** oboe is C++: without `crates/halo-ffi/build.rs` the library builds, then fails to load on the phone (`cannot locate symbol "__cxa_pure_virtual"`). `--no-undefined` there turns that into a build error.
- **A lost output says nothing.** When Android takes the stream away (route change, audio service restart), nobody pulls samples any more and rodio's `Sink::try_seek` waits forever. So seeks load the file anew at the position (see "Clicks when seeking"), and on a phone (`audio::output::is_phone()`) the worker reopens an output that took nothing for 2 s.
- **Battery.** An open stream keeps the phone awake: it closes 5 s after playback stops.
- **The notification's service.** Android ends `PlaybackService` about a minute after Halo goes to the background without playing, while the app itself lives on. So `MainActivity.onStart` starts it, not `onCreate`: else the next song plays with no notification and nothing on the lock screen until the app is killed. To test: open, Home, `adb shell am make-uid-idle com.saravix.halo`, open again, play.
- **Files.** With `READ_MEDIA_AUDIO` Rust opens songs by path, but sees only what Android's own media index has seen, and only audio: not a file pushed with `adb` before `content call --uri content://media --method scan_volume --arg external_primary`, and never cover images beside the songs. `.lrc` files beside them do open (tried on Android 12 and 37).
- **`return@Column` and friends** (leaving an inline Compose block early) compile, then the dex step fails with "`$$$$$NON_LOCAL_RETURN$$$$$` cannot be represented". Put the block in its own function and use a plain `return`.
- **Two apps in one: Halo and Halo Books.** `BooksActivity` is disabled in the manifest; Rust says when (`Listener.books`), `App.icon` switches it with `setComponentEnabledSetting`. Both share the process, the player and one media session. So three things are told apart: `Listener.player` is Halo's music (the *waiting* song while a book plays), `Listener.book` is Halo Books' book, `Listener.controls` is what really plays, for the notification and headset. `Toggle` / `Next` / `Seek` are Halo's own buttons and bring the music back first (`sessions::take_over`); the notification must send `Control…` instead, or its Pause would stop the book and start a song. A page collects only while its activity is resumed: the question about a jump would show in both.
- **OnePlus' and Oppo's island opens the wrong one of the two.** It ignores the media session's address (right in `dumpsys media_session`) and opens the app's first icon, so Halo Music also for a book. `HaloActivity.meansTheOther` notices and opens the other: an icon opened without `sourceBounds` (home screens set them) by the phone itself (`opened_for_playing` in `books.rs`; newer Android hides who it was), or the notification's action `PLAYING` (MainActivity.kt). The hand-over waits for `onResume`: from `onNewIntent` Android 17 blocks it ("Background activity launch blocked"). To test without such a phone: a small app named `com.oplus.…` that starts `getLaunchIntentForPackage("com.saravix.halo")`.
- **A chapter is the notification's song.** For a book `controls` has the chapter's title, length and position, with an id of its own (file × 10000 + chapter), or an `.m4b` would show one bar for hours. Seeks from there are within the chapter.
- **Texts.** Anything people read comes from Rust (`halo-ffi/src/words.rs`, or the screen's own view); `scripts/check-kotlin-texts.py` fails CI otherwise.
- **A fade after a background.** `.background(..).alpha(if (on) 1f else 0.5f)` with `on` switched off and on again left the background undrawn; put `alpha` first.
- **Icons.** Not `material-icons-extended`: without shrinking it adds 60 MB for the few icons used. `ui/Icons.kt` holds the shapes.
- **A page opened twice.** `SaveableStateHolder` keeps a page's state after Back, so the tag editor opened again showed the old form or closed at once. Back calls `kept.removeState(page)`.
- **Testing.** With the screen off, `adb shell input keyevent KEYCODE_MEDIA_NEXT` waits up to 12 s for a window; `cmd media_session dispatch next` goes the way a headset does (broken on the Android 12 image: "packageName may not be empty").

---

## Android: records from Rust

- **At most 254 fields in one UniFFI record.** Kotlin gets a constructor with a parameter for each, and Android's verifier rejects a class with more: it compiles, installs and crashes at the start (`VerifyError` in `FfiConverterTypeTexts`). `words.rs` therefore has two records, `Texts` (`say`) and `BookTexts` (`told`), and its macro stops the build above the limit.

## Android: changing music files

- **Ask first, then write by path.** Halo doesn't own the songs, so a write fails with "Permission denied" until the user says yes to `MediaStore.createWriteRequest`. After that Rust writes to the plain path (tried on Android 12 and 37). One question covers all files of one save.
- **The way.** An `Action` that writes goes through `files::ask` (`halo-ffi/src/files.rs`): work out which files change, hold the job, `Listener.may_write(paths)`; `HaloActivity.askToWrite` asks; `Action::MayWrite` runs the job or drops it. Nothing may write to music files outside it. At most 2000 files in one question.
- **Nothing in the background.** Because of the question the cover optimiser only runs from Settings → Covers.
- **Undo is not in the cache.** Android empties an app's cache when it likes, so old covers and the optimiser's originals are in `files/` (`AppPaths::keep_dir`); on the desktop `keep_dir` is the cache, as before.
- **Nor are covers.** `AppPaths::art_dir()` is `files/album-art` on a phone, composer photos likewise; never build that path by hand from `app_cache_dir()`. `scanner/lost_covers.rs` moves those of an older Halo there at start (with every path in the database), and on phone and desktop reads covers that are gone from the disk out of the music files again. To test: `adb shell pm trim-caches 999G` empties the cache as Android does.

---

## Android: songs other apps open

- **No path, only a `content:` address,** and the right to read it ends with the activity. `MainActivity.handed` looks in Android's song index for the same name *and* size (then Halo plays the file itself); otherwise it copies the song to `files/opened/<hash>/` (`scanner/copies.rs`; same content, one copy).
- **Copies go when nothing needs them.** Each belongs to a `temp` track: `purge_temp` drops the row once it is in no queue and no playlist, then `copies::sweep` deletes files without a row. It leaves files younger than 10 minutes, as one may still be arriving. A copy is in no folder of the user's: no "add this folder?" for it, no tag editing (`SongMenu.editable`).
- **Android repeats the intent.** Opening Halo from the list of recent apps, or a recreated activity, brings the old "open this song" again: `take(intent)` skips `FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY` and a saved state.
- **Between two songs there can be no song for an instant,** so the player page waits 0.7 s before it closes itself.
- **Music and Download are added once** (`phone::add_usual_folders`, pref `library.phone_folders`), or a folder the user removed would be back at the next start.

---

## Branches: only `dev` → `main`, by fast-forward; releasing and the version bump need a deploy key

**Symptom.** GitHub shows "main had recent pushes … Compare & pull request" on the repo page after a release, offering `main` → `dev`. Or, after a stable release, `dev` stays on the released version and the next release stops with "already released".

**Cause.** Every way GitHub's Merge button works puts a commit on `main` that `dev` doesn't have (a merge commit, or rewritten copies with squash / rebase), so GitHub offers it back to `dev`. Until v0.1.10 the bump workflow copied that commit into `dev`. Pushes to `dev` and `main` from a workflow can't use `GITHUB_TOKEN`: it can't bypass a ruleset, and its pushes don't start other workflows. They use the `DEV_BUMP_DEPLOY_KEY` secret, a write deploy key listed as a bypass actor on both rulesets. Without that secret, or that bypass, releasing and the bump fail.

**Fix / rule.**
- **Changes only ever go from `dev` to `main`.** Release with **Actions → Release stable → Run workflow** on `dev` ([release-stable.yml](../.github/workflows/release-stable.yml)): it runs CI on `dev`'s commit and fast-forwards `main` to it, which starts `release.yml`. Never merge `main` into `dev`, and never put anything on `main` another way: Release stable stops when `main` has a commit `dev` lacks. `main`'s ruleset ("Restrict updates", deploy key only) and the "PR source" check refuse PRs into it.
- `main` moves only to release, so there is no "merge without a release": docs and CI changes wait in `dev`.
- An urgent fix goes into `dev` with a PR and is released from there, with whatever else `dev` has. No hotfix branches.
- A failed release: **Re-run failed jobs** on that Release run; Release stable refuses to run again on the same commit. If it needs a code change, put it in `dev` and run Release stable again (`dev` still carries that version, as the bump only follows a published release).
- The bump touches `dev` only, after the release is published. It fails, on purpose, when `dev` moved while CI checked the bump commit; it never force-pushes.
- **The bump must change every crate that inherits the version in Cargo.lock**, or CI on the bump fails (`--locked`). `bump-version.py` reads them from `crates/*/Cargo.toml`; a fixed list had missed `halo-ffi`. Try it in a clone: run it, then `cargo metadata --locked --offline`.
- A failed bump: run **Actions → Bump version → Run workflow** with `released` = the version just released, or bump by hand: `python3 scripts/bump-version.py <next>` in a PR into `dev`.
- **ci.yml jobs get no extra token permissions.** `release.yml` → `bump-version.yml` → `ci.yml` is one nested chain, and GitHub refuses to start the whole run (`startup_failure`, no logs) when a nested job asks for more than its caller grants (`contents: write` → `contents: read`). The v0.1.8 merge hit this with `pull-requests: read` on the CHANGELOG reminder; it now compares commits with git instead.
- **Previews are deleted after their stable release:** once `v<version>` is published, `release.yml`'s `remove-previews` job deletes each `v<version>-preview.N` release (drafts too) and tag, matched exactly (not `v<version>0-…`, not branch builds or the next version's previews), **if its commit is part of the release** (GitHub compare: `ahead` / `identical`). So a preview made from `dev` after the release was started stays. Links to a deleted preview stop working; its commit stays on `dev`. It runs beside the version bump, so a failure there doesn't block the bump; re-delete by hand with `gh release delete <tag> --cleanup-tag`.
- **Release notes:** every stable release needs a non-empty `## <version>` section in [CHANGELOG.md](../CHANGELOG.md). Release stable runs `scripts/release-notes.py --check` before it moves `main`, and `release.yml` fails before creating the release when the notes are missing. The release body is that section plus GitHub's generated list of PRs since the previous `vX.Y.Z` tag. Write bullets on **one line each**: GitHub release bodies turn every newline into a line break. **Consolidate:** many previews (`v<version>-preview.N`) can come before one regular release, and the section says what the version ships against the previous regular release. When a PR reworks something an earlier PR of the same version added, rewrite that bullet rather than adding a "changed X" one; drop bullets for things removed again. A published preview keeps the text it had when it was made, and the regular release's PR list (every PR, reworks included) is folded in a `<details>` under the notes. `bump-version.py` adds the next empty heading; in the bump workflow it also gets CHANGELOG.md from the release tag (`--released-changelog`) and moves bullets under the released version that the release didn't have to the new heading (a PR landed on `dev` while the release built), then puts back the released text, so check the bump commit's CHANGELOG.md. PRs into `dev` that don't touch CHANGELOG.md get a warning from the "CHANGELOG reminder" check, never a failure.

## Play / pause must show at once

**Symptom.** Pause is heard, but the button (and the phone's widget) changes up to a second later; with an audiobook of a thousand files up to five.

**Cause.** `pause()` / `resume()` only send a command to the audio thread. The state was reported right after that, before the thread had got to it, so the *old* state went out and only the next round of the ticker put it right (250 ms, or 1 s while a phone rests). On top of that, every pause saves the book's place, and the phone then read the whole book again: it opened each of its files to look for chapter marks.

**Fix / rules.**
- What is asked of the player without waiting for an answer goes through `PlayerHandle::ask` ([audio/mod.rs](../crates/halo-backend/src/audio/mod.rs)): the wanted state shows at once, and the thread's own account (`Shown::report`) counts again when everything asked is done. A command with a reply calls `write_state()` before it replies.
- Nothing reads files between a tap and its command, or in the phone's event loop (`listen` in `halo-ffi/src/lib.rs`). A book's chapter marks are read once per file (`book_marks`), only for MP4 kinds; progress alone changed: `books::heard_on()`, not `forget()`.
- To measure: `eprintln!` with a mark at the action, the audio thread and the listener, `adb logcat -v epoch`, and a book of 1,000 small files. (January 2027, emulator: player 10–30 ms, widget drawn 40–125 ms.)

## Android: widgets

- **One layout file per form, one `RemoteViews` per size.** The home screen reuses a widget's views when the same layout comes again, so a tint or a size set for one form sticks in the next: `Drawing.clear()` takes the tint away, and forms don't share files. In `RemoteViews(Map<SizeF, RemoteViews>)` every entry must be its own object, as each remembers its size.
- **Pictures have a limit** of 6 × the screen's width × height in bytes, for all forms together; above it the update throws. Hence icons as `ALPHA_8` and small covers (`Widgets.kt`).
- **No fonts of our own:** a widget's text is the phone's font.
- **Starting sound from a closed app** is only allowed from the widget's tap itself: Play goes straight to `PlaybackService` with `getForegroundService`, which must call `startForeground` at once, before the library is open. Buttons that can't start sound go by broadcast.
- **Redraws:** `Listener::widgets(ring)` comes only when something shown has changed, and while playing once per 2% for the ring. Don't send it from the 250 ms ticker. Calls that come while one drawing is on its way become one (`App.widgets`).

## Android: updates and the signing key

- **One key, for ever.** Android refuses an update signed with another key. `scripts/android-key.sh` makes it once and keeps it in `~/Halo-signing-key` and the GitHub secrets `HALO_ANDROID_KEY` / `_PASSWORD`; it refuses to make a second one. Releases check their APKs against the variable `HALO_ANDROID_CERT`. Without the secret, releases have no APKs.
- **Test builds have the computer's debug key.** The script's `target/Halo-Music-carry-over.apk` moves such a phone over (APK Signature Scheme v3 rotation). `--rotation-min-sdk-version 28` is needed: by default apksigner keeps the old key below Android 13.
- **Names:** the updater finds APKs by their ends, `_arm64.apk` and `_arm32.apk` (`commands/updater.rs`). Renaming them in `release.yml` stops updates.
- **Google Play forbids it:** `-Pstore=play` builds without the updater and its permission (`src/updates/AndroidManifest.xml`); CI checks that.
- **Android may end Halo when the user allows it to install apps** (11 and newer), so `News.kt` keeps "was asked" in the saved state, and `UpdateAction::Get` looks again when nothing is known.
- **A skipped job skips all after it** in GitHub Actions, also indirectly: jobs behind the optional `android` and `build` jobs need `!cancelled()` and the results they want, or dev isn't bumped after a release.
- **To test:** build with `HALO_RELEASES=http://127.0.0.1:8765/latest` and `adb reverse tcp:8765 tcp:8765` (Android 17 blocks apps from 10.0.2.2), and run `:app:buildCoreDebug --rerun`, as Gradle doesn't see the variable.

## Android: large text and screen readers

- **Text up to 200%.** `Words(lines = 1)` takes a second line when text is large; `tight = true` stops that where there is no room, `capped(size, most)` stops growing. No fixed `height` around text, only `heightIn(min = …)`; rows that can be dragged have `rowHeight`. To test: `adb shell settings put system font_scale 2.0`.
- **A page over another needs `Modifier.page(name)`:** otherwise screen readers also read what is behind it.
- **New colours** go into `every_text_can_be_read` (`looks.rs`), which tries every hue.

## Android: window sizes

- `space` and `lowScreen` (`ui/Parts.kt`) decide every layout, by the window and not by the device: half of a split tablet is an upright tablet, half of a split phone is narrow *and* low, which is not a phone held sideways.
- Inside the page use `pageWidth`, not the screen's width: on a tablet the side bar and the player take their share.
