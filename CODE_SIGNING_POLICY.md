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
- Nothing else is signed: not the Linux or macOS packages, and not any file
  that did not come out of that workflow.

## Roles

| Role | Who |
|---|---|
| Committers and reviewers | [SaraVix1](https://github.com/SaraVix1) |
| Release approver | [SaraVix1](https://github.com/SaraVix1) — a release is started by hand (**Actions → Release → Run workflow** on `main`) or by pushing a `v*` tag |

All accounts involved (GitHub, SignPath) use multi-factor authentication.

## Privacy

Halo is a local music player and sends nothing about you to the project or to
SignPath. It contacts other services only for features you use:

- **Last.fm** — scrobbling, now playing and loving tracks, after you sign in
  to your own account in the browser.
- **Lyrics** — LRCLIB, lyrics.ovh and JioSaavn, when you search for lyrics:
  the song's title, artist and album are sent.
- **Cover art search** — MusicBrainz and the Cover Art Archive, when you
  search for a cover: artist and album names are sent.
- **Composer photos** — MusicBrainz, Wikidata / Wikimedia Commons and Deezer,
  when a composer is shown: the composer's name is sent. This is on by default;
  turn it off in **Settings → Library → Download composer images**.

No other data leaves your computer.

## Third-party code

Halo is free software (GPL-3.0-or-later). Its third-party libraries, fonts and
icons are open source and listed with their licenses in the
[README](README.md#credits).

## Liability

The SignPath Foundation does not accept liability for damages resulting from
software signed with certificates issued to it.
