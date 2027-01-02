# Changelog

What changed in each Halo release, newest first. Each section becomes the notes of its GitHub release; the release adds the list of merged pull requests under it.

Add a line under the top heading (the version `dev` carries) with every change a user would notice. A pull request from `dev` into `main` can't merge while that section is empty, and after a release the version bump adds the next empty heading.

A section describes the version as it ships, compared with the previous regular release, not the steps on the way. Previews show the section as it stands, so when a later pull request reworks something an earlier one added, **edit that bullet instead of adding another**. Something added and then removed before the release isn't mentioned at all.

## 0.1.11

### New
- **Halo Music for Android** (Android 12 and newer): your music with playlists, smart playlists, synced lyrics, equalizer, sleep timer, Last.fm, the tag editor, home-screen widgets and a layout for tablets. It comes in two looks, Material 3 and Halo's own, and picks the one that fits your phone. The Library has an A–Z strip for long lists, a filter for the list you are in, and tabs you can swipe, hide and reorder. Hold a song to pick several: play them, queue them, rate them or put them in a playlist together. Audiobooks get an app icon of their own, Halo Books. It works with large text and screen readers, and updates itself. Download the `arm64` APK below.
- **Bass and Treble**, two sliders above the equalizer, also while it is off. *Hold to hear the original* compares your sound with the recording.
- **Voice clarity** for audiobooks: less rumble, clearer words. It starts at *Normal*; *Off* and *Strong* are beside it.
- A *Vocal Boost* preset in the equalizer.
- *Song info* shows the bit depth (16 bit, 24 bit) of lossless files.

### Changed
- **Music and audiobooks each have their own equalizer**, with stereo width, dynamic equalizer and output profiles. On the desktop, switch between them at the top of Settings → Equalizer. Audiobooks start with the sound you had, plus Voice clarity. What you drag is heard at once, and an output with a profile remembers each change by itself.
- *Sleep timer:* while an audiobook plays, "End of song" is now "End of this chapter" and stops there, not at the end of a file that can last hours.
- The desktop app is called **Halo Music Player** everywhere: in the title bar, taskbar, tray and, on Windows, the Start menu, media panel and Task Manager. The command is still `halo`.

### Fixed
- **Equalizer boosts stay clean.** With a boost or a wider stereo image, loud songs could distort; Halo now turns such peaks down in time.
- **Songs with damaged tags** can be read and edited: one bad date or a wrong size no longer hides everything else. Songs that showed only their file name get their title, artist and cover.
- **Track and disc numbers written as "1/7"** in FLAC, OGG and Opus files show up, so such albums play in the right order. Songs already in your library get theirs by themselves.
- Saving tags compares the sound before it writes. In rare cases an OGG, Opus, FLAC or MP3 file could be damaged by a save. The producer, engineer, arranger and mixer named in an MP3 also stay; saving used to remove them.
- **Several artists, album artists, composers or genres stay in the order of the song's tags** everywhere. Genres were sorted by name, and so were the names of albums. An album lists them in the order of its songs.
- The Albums page no longer splits a name that has a comma in it.
- Play and pause show at once, and audiobooks with hundreds of files open faster.
- OGG files play. They showed up in the library, but Halo couldn't open them.
- No more click or crackle when you jump to another place in a song, or skip to another song.
- Smart playlists: a *Last played* rule with a date finds the right songs.
- **Crossfade really fades.** Unless it was set very long, the next song simply started after the last one. Songs that fade into the next now also count as played and go to Last.fm.
- *Sleep timer:* "End of song" stops there with a crossfade set too. When the time is up the song waits at its place, and Halo no longer starts playing by itself the next time you open it.
- Volume changes, crossfades and the sleep timer's fade are smooth, without tiny steps.
- *Edit tags:* the Save button of an album with five or more songs is no longer cut off in a window of the usual size.
- *Edit tags:* saving the song that plays no longer makes it jump or click.
- *Edit tags:* WAV files (and some others with only a simple tag) keep the cover, album artist and composer you give them. They were dropped without a word.
- *Edit tags:* the online cover search also looks in Apple's music catalogue. It finds more, film music above all, and still works when MusicBrainz is too busy to answer.
- *Edit tags* and *Shrink covers* work for MP3s that still hold remains of an older tag. They said "No format could be determined".
- *Restore original covers* leaves a cover alone that you chose after the shrinking.
- Album covers come back by themselves after something emptied Halo's cache folder.
- An equalizer profile saved for one output (your headphones, say) no longer stays on when you change to an output without one.

## 0.1.10

### New
- **Halo updates itself.** When a new version is out, a button appears above Settings: see what is new, then *Update and restart*, *Later* or *Skip this version*. Nothing is downloaded or installed before you say so, and every download is checked. Works with the Windows installers, the AppImage, the .deb and the .rpm (Linux asks for your password for the last two); on macOS it opens the download page.
- **Settings → General → Updates:** check now, or turn off the daily check. Only GitHub is asked for the newest version; nothing about you is sent. This version still has to be installed by hand.
- **Music and audiobooks each keep their own place.** Playing a book no longer throws away your music queue: Home has a *Resume music* and a *Resume audiobook* card, and each continues at the same second, also after closing Halo.
- **Jumping in a book asks first:** *Temporary listening* leaves your progress where it is (with a *Back to file …* button on the book's page), *Regular progress* moves it. The next file never asks.
- **Halo Tagsmith is one click away** for bigger tag work: *Open in Halo Tagsmith* in the right-click menu of songs and albums, a link in *Edit tags…* and a card in Settings → General. It opens the right folder there, and Halo shows the new tags when you come back. Not installed: it opens the download page.

### Changed
- **Audiobook buttons follow the book:** Previous always goes to the previous file or chapter and Next continues where you left it a moment ago; the mini player, tray and media keys do the same. Starting a book at file 30 counts the files before it as completed, and a book's page shows the percentage.

### Fixed
- Renamed files ("Ep 7" → "Ep 0007") keep their progress, playlists and ratings after a rescan, and a file that can't be found says so and offers one.
- Ctrl+← / → change the song again after a click on the seek bar.
- A maximised window with rounded corners is no longer see-through.
- Searching lyrics by hand: the Artist box is no longer empty when the singer is also the composer.
- Beside a pinned side panel, *Shuffle Play* and *Sort* on album, folder and Library pages are no longer squeezed.
- The smallest app icon (in menus and lists) shows the pink note too, like the bigger ones.
- The first Play after opening Halo continues at the place you stopped, not at the start of the song.

## 0.1.9

### Fixed
- Smoother scrolling in long lists, most of all with the software renderer: rows are rebuilt only when the rows on screen change, and a square (or maximised) window no longer paints its background three times per frame.
- With the Software renderer, dialogs (Edit tags…) no longer turn darker and darker while you type: shadows are not drawn there.

### Changed
- **Edit tags…** is now a small dialog for one song, one album or one book (right-click a song or album, the song info view, or a book's page): title, artist, album, album artist, year, track #, genre, composer and the cover; an album also lists each song's number and title, and books show their book fields. Changes go into the files and the library, and the last save can be undone. The Tag editor page and its bulk tools (browse by field, merge, find & replace, file names) are gone.
- Shrinking oversized covers works more lazily in the background: it starts five minutes after launch, pauses between songs, and only opens songs whose cover the library scan found to be over 500 KB.

## 0.1.8

### New
- **Lyrics in the side panel.** The panel on the right now has two tabs, *Up next* and *Lyrics*. Pin it beside the page or let it float over it, and drag its edge to resize it. The lyrics button and Ctrl+L open it on the Lyrics tab. The separate lyrics page is gone.
- **Settings → Lyrics:** turn each online lyrics source (LRCLIB, lrc.red) on or off. With both off, Halo contacts neither.
- **Audiobook tags:** narrator, series (with its number) and description are read from your files, shown on the book page and editable in the Tag editor, which shows a book form when every chosen file is an audiobook.
- **One page per book:** cover, credits, progress, Resume, Add bookmark, Mark as unplayed, bookmarks and the chapter list. Clicking the cover or title in the now-playing bar opens it at the playing episode.
- Audiobook folders outside your library are scanned on their own, with their own **Rescan** in Settings → Audiobooks; they no longer show up under Library.

### Changed
- Online lyrics come from two public services, LRCLIB and lrc.red, asked together. Synced lyrics win over plain ones, and a result is used only when the title, version (live, remix, acoustic…), length (±3 s) and an artist match. NetEase and JioSaavn are no longer used, and composer names are never sent.
- A book is one folder, named after the folder; its episodes play in file-name order, with numbers by value (Ep 999 before Ep 1000). The author is the artist on most of its files.
- Any audiobook speed from 0.5× to 3× (0.01 steps on the slider, ± 0.05 buttons), and skip back / forward from 3 s (5 s by default).
- While a book plays, the now-playing bar has previous / next chapter and − speed + instead of shuffle, repeat and lyrics.
- A song's artists keep the order of its tags everywhere (they were sorted A→Z).
- Search no longer matches composer names.
- **Rescan library** scans music folders only.

### Fixed
- Files whose tags can't be read (for example a broken date) are added anyway, titled by file name.

## Earlier releases

See the [releases page](https://github.com/SaraVix1/HaloMusicPlayer/releases) for 0.1.7 and before.
