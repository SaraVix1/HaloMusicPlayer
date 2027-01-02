# User guide

Everything Halo can do, in detail. For a quick look, see the [README](../README.md).

- [First steps](#first-steps)
- [Library](#library)
- [Playing music](#playing-music)
- [Sound](#sound)
- [Lyrics](#lyrics)
- [Playlists](#playlists)
- [Audiobooks](#audiobooks)
- [Editing tags and covers](#editing-tags-and-covers)
- [Last.fm](#lastfm)
- [Look and windows](#look-and-windows)
- [Halo Music for Android](#halo-music-for-android)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [File formats](#file-formats)
- [Installing](#installing)
- [Updates](#updates)
- [Privacy](#privacy)

## First steps

1. Install Halo ([which file?](#installing)).
2. Open **Settings → Library** and choose **Add folder**.
3. Choose **Rescan library**. Halo reads your files and builds the library.
4. To keep it up to date by itself, turn on **Watch folders for changes** on the same page.

You can also drag files or folders onto the window, or open a song with Halo from your file manager.

## Library

![An album](screenshots/album.png)

- Browse by **Songs, Albums, Artists, Genres**, and under **More** by album artists, composers, years and folders. Each tab remembers how you sorted it.
- **Home** shows what you played last, what you play most, what is new, and where you stopped.
- **Search** with Ctrl+K: songs, albums, artists and playlists at once. Enter plays the top result.
- Songs with several artists, composers or genres are listed under each of them, in the order of the tags. Which characters separate the names is up to you (**Settings → Library → Multi-value delimiters**).
- Moved or renamed files keep their ratings, play counts and playlists after a rescan. Songs whose files are gone are hidden for 30 days, and come back if the files do.

## Playing music

- **Queue** with Play next, Add to queue, and drag to reorder (the **Up next** panel).
- **Shuffle** that remembers the way back, and repeat for all songs or one.
- **Crossfade** between songs (**Settings → Playback**).
- **Waveform** in the full-screen player: click it to jump.
- **Sleep timer:** after some minutes or at the end of the song, with a fade if you like.
- **Resume** where you stopped. Music and audiobooks each keep their own place.
- **Media keys** and your system's media panel work, also on the lock screen.
- Halo follows your default output: plug in headphones and the sound moves there.
- **Stars, play counts and skips** are kept for every song.

## Sound

![Equalizer](screenshots/equalizer.png)

- **Bass** and **Treble** sliders, which also work while the equalizer is off.
- **10-band equalizer** with presets (Rock, Pop, Jazz, Classical, Electronic, Bass Boost, Treble Boost, Vocal Boost, Vocal, Acoustic), and your own.
- **Hold to hear the original** compares your sound with the recording.
- **Output profiles:** save a sound for your headphones and another for your speakers. Halo changes between them by itself.
- **Stereo expander** for a wider sound, and **Dynamic EQ**, which eases off when the music is loud.
- Boosts stay clean: peaks that would distort are turned down in time.
- Audiobooks have an equalizer of their own, with **Voice clarity**: less rumble, clearer words.

## Lyrics

![Full-screen player with lyrics](screenshots/fullscreen.png)

- Lyrics come from the song's tags or an `.lrc` file beside it. If there are none, Halo looks online at LRCLIB and lrc.red.
- **Synced lyrics** highlight the line being sung and scroll along, in the side panel (Ctrl+L) and in the full-screen player.
- Search for other lyrics, or write and paste your own.
- Turn each online source off in **Settings → Lyrics**.

## Playlists

- **Playlists:** add songs from their menu, and drag to reorder.
- **Smart playlists** fill themselves from rules: title, artist, album, album artist, genre, composer, year, rating, play count, skip count, length, date added and last played. Match all rules or any, choose the order, and set a limit.
- Ready from the start: Recently Added, Most Played, Top Rated, Never Played and Recently Played.

## Audiobooks

![An audiobook](screenshots/audiobook.png)

Turn them on in **Settings → Audiobooks**. Halo finds books by their genre (Audiobook, Spoken Word), as `.m4b` files, or in folders you choose.

- Every book has a page with its chapters, progress, time left and bookmarks.
- Halo remembers where you are in each book, and goes back a few seconds when you pick it up again.
- **Speed** from 0.5× to 3×, set for each book, without changing the voice's pitch.
- **Skip buttons** from 3 seconds up, and a sleep timer that can stop at the end of the chapter.
- Books stay out of your music: they don't show up in the Library.

## Editing tags and covers

- Right-click a song or album and choose **Edit tags…**: title, artist, album, album artist, year, track number, genre, composer and cover. Books also have a narrator, a series and a description.
- **Covers** from a file, a web address or an online search (Apple's catalogue, MusicBrainz), with cropping.
- Changes are saved in the music files themselves, and the last save can be undone.
- Files with damaged tags can still be read and edited.
- **Shrink oversized covers** (**Settings → Library**) saves space. Halo can put the original covers back.
- To edit many files at once, there is [Halo Tagsmith](https://github.com/SaraVix1/HaloTagSmith), one click away from Halo.

## Last.fm

- Choose **Connect Last.fm** in **Settings → Advanced** and sign in through your browser. Halo never sees your password.
- It shows what you are playing, scrobbles by Last.fm's rules, and syncs your loved songs.
- Without internet, scrobbles wait and are sent later.

## Look and windows

<img src="screenshots/mini.png" alt="Mini player" width="420"> <img src="screenshots/mini-hover.png" alt="Mini player with its buttons" width="420">

- **Light and dark** theme, and colours taken from the cover of the song (or Halo's blue).
- **Mini player** (Ctrl+M): stays on top, and its buttons appear when you point at it. Drag its edges for a bigger one with cover and controls.
- **Full-screen player** with cover, lyrics and waveform: click the cover in the player bar.
- **Window buttons** in the style of Windows, macOS and others, and square or rounded corners.
- **Tray icon:** the close button can hide Halo there or quit it, as you choose.
- **Renderer** (**Settings → Appearance**): *GPU* for smooth animations, *Software* for about a third of the memory.

## Halo Music for Android

For Android 12 and newer, from version 0.1.11.

- Made for touch, with playlists, smart playlists, synced lyrics, the equalizer, the sleep timer, Last.fm and the tag editor.
- **Two looks:** Halo's own and Material 3. *Automatic* picks the one that fits your phone. Colours come from the cover or your wallpaper.
- **Library** with an A–Z strip, a filter for the list you are in, and tabs you can swipe, hide and reorder.
- **Hold a song** to pick several, then play them, queue them, rate them or put them in a playlist.
- **Halo Books:** audiobooks get an app icon of their own. Turn it on in Settings → Audiobooks.
- **Widgets** for the home screen, and a layout for tablets.
- Works with large text and screen readers.

## Keyboard shortcuts

| Keys | What they do |
|---|---|
| Space | Play / pause |
| ← / → | Back / forward 10 seconds |
| Ctrl + ← / → | Previous / next song |
| Ctrl + K | Search |
| Ctrl + L | Lyrics |
| Ctrl + M | Mini player |
| Esc | Close menus, panels and dialogs |

## File formats

Halo plays **MP3, FLAC, M4A and M4B (AAC, Apple Lossless), OGG Vorbis, WAV and AIFF**. Opus and WMA can't be played yet.

## Installing

Everything is on the [Releases page](https://github.com/SaraVix1/HaloMusicPlayer/releases). The newest regular version is marked "Latest".

| System | File | Good to know |
|---|---|---|
| Windows | `…-setup.exe` or `.msi` | Until the project's signing certificate is approved, Windows may warn that the publisher is unknown. |
| macOS | `.dmg` | For Apple and Intel Macs. |
| Debian, Ubuntu | `.deb` | Tested on Debian 12 and 13 with every release. |
| Fedora, openSUSE | `.rpm` | |
| Other Linux | `.AppImage` | Make it executable, then open it. |
| Android | `…_arm64.apk` | For nearly every phone and tablet. Take `…_arm32.apk` if Android says the other one isn't compatible. |

**Android** asks once whether your browser or file manager may install apps.

**GNOME** shows tray icons only with an extension: `sudo apt install gnome-shell-extension-appindicator`, then log out and in. Without it, the close button minimises Halo.

## Updates

Once a day Halo asks GitHub whether there is a newer version, and shows a button above Settings (on Android, a card on Home). Nothing is downloaded or installed before you say so. On macOS the button opens the download page.

Turn it off in **Settings → General → Updates** (on Android, **Settings → Updates**).

## Privacy

Your music and your library stay on your device. There is no account and no tracking. Halo goes online only for lyrics, cover search, composer photos, Last.fm and updates, and you can leave each of them off or unused. What exactly is sent, and to whom, is in the [privacy section of the code signing policy](../CODE_SIGNING_POLICY.md#privacy).
