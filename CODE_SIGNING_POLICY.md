# Code signing policy

Windows installers of **Halo Music Player** (the setup `.exe` and the `.msi`)
are signed so Windows can show who published them and that they weren't
changed after they were built.

> **Status:** signing is set up in the release workflow but starts working
> only once the SignPath Foundation has approved the project. Until then
> Windows installers are **unsigned**. (Edit this line when that changes —
> see [docs/process/windows-signing.md](docs/process/windows-signing.md).)

Free code signing provided by [SignPath.io](https://signpath.io), certificate
by [SignPath Foundation](https://signpath.org).

## What is signed

- Only the Windows installers produced by the **Release** workflow
  ([.github/workflows/release.yml](.github/workflows/release.yml)) from the
  `main` branch or a `v*` release tag.
- Built on GitHub-hosted runners, from the source in this public repository,
  with no manual steps. Branch test builds are never signed.
- Nothing else is signed with this certificate: not the Linux or macOS
  packages, and not any file that did not come out of that workflow. (The
  Android APKs are signed by the same workflow with Halo's own key, as Android
  asks.)

## Roles

| Role | Who |
|---|---|
| Committers and reviewers | [SaraVix1](https://github.com/SaraVix1) |
| Release approver | [SaraVix1](https://github.com/SaraVix1) — a release is started by hand (**Actions → Release stable → Run workflow** on `dev`, which moves `main` up to it) or by pushing a `v*` tag |

All accounts involved (GitHub, SignPath) use multi-factor authentication.

## Privacy

Halo is a local music player and sends nothing about you to the project or to
SignPath. It contacts other services only for features you use:

- **Last.fm** — scrobbling, now playing and loving tracks, after you sign in
  to your own account in the browser.
- **Lyrics** — LRCLIB and lrc.red, while the lyrics are on screen and the song
  has none, and when you search for lyrics: the song's title, artist, album and
  length are sent, or the words you search for. Turn each off in
  **Settings → Lyrics**.
- **Cover art search** — Apple's iTunes catalogue, MusicBrainz and the Cover Art
  Archive, when you search for a cover: artist and album names are sent. If you
  paste a picture's address, Halo fetches it from there.
- **Composer photos** — MusicBrainz, Wikidata / Wikimedia Commons and Deezer,
  when a composer is shown: the composer's name is sent. This is on by default;
  turn it off in **Settings → Library → Download composer images** (on Android
  **Composer photos**).
- **Updates** — GitHub, once a day, to see whether there is a newer version, and
  to download it when you say so: nothing about you or your music is sent. This
  is on by default; turn it off in **Settings → General → Updates** (on Android
  **Settings → Updates**).

No other data leaves your computer or phone.

## Third-party code

Halo is free software (GPL-3.0-or-later). Its third-party libraries, fonts and
icons are open source and listed with their licenses in the
[README](README.md#credits).

## Liability

The SignPath Foundation does not accept liability for damages resulting from
software signed with certificates issued to it.
