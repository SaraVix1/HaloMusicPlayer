# Development guide

For anyone who wants to build Halo or change it. What Halo does is in the [user guide](GUIDE.md).

Halo is written in Rust. The desktop UI is native, built with [iced](https://iced.rs): no webview, no Node.js. The Android app shares the same Rust core, with a Kotlin (Compose) UI on top.

- [Building the desktop app](#building-the-desktop-app)
- [Building the Android app](#building-the-android-app)
- [How the code is organised](#how-the-code-is-organised)
- [Tests and checks](#tests-and-checks)
- [Contributing](#contributing)
- [Versions and releases](#versions-and-releases)
- [Code signing](#code-signing)

## Building the desktop app

### Prerequisites

- **Rust** (stable toolchain — on Windows, the MSVC toolchain `stable-x86_64-pc-windows-msvc`)
- On Windows: **Visual Studio 2022+** with the **"Desktop development with C++"** workload
- On Linux: `pkg-config libasound2-dev libdbus-1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-dev libgtk-3-dev libayatana-appindicator3-dev libxdo-dev`

### Run in development mode

```bash
cargo run -p halo
```

Two online features need values compiled in at build time. Put them in a `build.env` file at the repository root (it is gitignored; the old name `lastfm.keys` still works):

```text
HALO_LASTFM_API_KEY=your_key
HALO_LASTFM_API_SECRET=your_secret
HALO_LYRICS_CONTACT=your_contact_address
```

- **Last.fm** scrobbling is switched off without the key and secret. To enable it in your own build, [register an API account](https://www.last.fm/api/account/create).
- **lrc.red** lyrics are switched off without `HALO_LYRICS_CONTACT`, the contact email [lrc.red](https://lrc.red) asks apps to send in their User-Agent (use an alias, not a personal address). LRCLIB lyrics work either way.

Environment variables with the same names work too, and win over the file. Each line is optional. After creating the file for the first time, run `touch crates/halo-backend/build.rs` so the next build picks it up.

### Build a production binary and installers

```bash
cargo build --release -p halo
cargo install cargo-packager --locked
cargo packager --release -p halo
```

Installers are written to `target/release/`. For an `.rpm` (Fedora, openSUSE, …), after the release build:

```bash
cargo install cargo-generate-rpm --locked
cargo generate-rpm -p crates/halo-app
```

It is written to `target/generate-rpm/`.

## Building the Android app

You need the Android SDK, the NDK version named in [android/app/build.gradle.kts](../android/app/build.gradle.kts), Java 21, Rust's Android targets and [cargo-ndk](https://github.com/bbqsrc/cargo-ndk):

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk --locked
cd android && ./gradlew :app:assembleDebug -Pabis=x86_64
```

`x86_64` is for the emulator; use `arm64-v8a` for a phone. Gradle builds the Rust library and its Kotlin bindings itself.

## How the code is organised

| Folder | What is in it |
|---|---|
| [crates/halo-core](../crates/halo-core) | Plain logic: queue, shuffle, when a song counts as played |
| [crates/halo-backend](../crates/halo-backend) | Everything but the UI: library, scanner, database, sound, lyrics, Last.fm, updates |
| [crates/halo-tags](../crates/halo-tags) | Reading and writing tags (also used by Halo Tagsmith) |
| [crates/halo-app](../crates/halo-app) | The desktop app (package and command `halo`) |
| [crates/halo-ffi](../crates/halo-ffi) | The backend for Kotlin |
| [android](../android) | The Android app. It only draws: every rule and text is in Rust |

More to read:

- [CLAUDE.md](../CLAUDE.md): the architecture in detail.
- [HAZARDS.md](HAZARDS.md): traps that are not obvious, and why things are the way they are.
- [ACTIVE_WORK.md](ACTIVE_WORK.md): the roadmap.

## Tests and checks

```bash
cargo test --workspace
cargo clippy --workspace
python3 scripts/check-kotlin-texts.py
```

## Contributing

1. Branch from `dev`, and open your pull request against `dev`. `main` takes no pull requests.
2. If users will notice the change, add one line under the top heading of [CHANGELOG.md](../CHANGELOG.md).
3. The checks on GitHub must pass.

## Versions and releases

Halo uses `major.minor.patch` versions starting at `0.1.0`. Development happens on `dev`, and `main` holds stable releases only:

- **`dev`** (the default branch) carries the *upcoming* version. Changes reach it through pull requests, and CI must pass on each one. To publish a **preview**, open **Actions → Release → Run workflow** on `dev`. It is released as `v<version>-preview.<run number>` (for example `v0.1.8-preview.41`), a pre-release that never becomes "Latest". Once the stable release of that version is published, its previews (releases and tags) are deleted, except previews of work that release doesn't include.
- **`main`** takes no pull requests. To publish the **stable release**, open **Actions → Release stable → Run workflow** on `dev`: it checks the release notes, runs CI, and moves `main` up to `dev`'s commit, which builds and publishes `v<version> (Beta)`, marked "Latest". Once that has succeeded, `dev` alone moves to the next patch version (`0.1.8` → `0.1.9`); the bump commit has to pass CI first. Changes only ever go from `dev` to `main`, so an urgent fix goes through `dev` too.
- **Release notes** live in [CHANGELOG.md](../CHANGELOG.md), one section per version. Each release shows its section, followed by the pull requests merged since the previous release. Previews show the section as it stands at the time; the regular release shows the final, consolidated section, with the pull request list folded below it. A stable release doesn't start while the section for its version is empty, and pull requests into `dev` that don't touch it get a reminder.
- **Other branches** get no automatic CI; run **Actions → CI → Run workflow** on them when needed. To set a version by hand, run `python3 scripts/bump-version.py <version>` in a pull request into `dev`.

To publish a test build from any other branch, pick that branch in **Run workflow**. It is released as `v<version>-<branch>.<run number>` (for example `v0.1.3-iced-port.12`), a pre-release that never becomes "Latest". Pushing a `v*` tag releases that tag.

**Run workflow** also shows a checkbox per package — Windows setup `.exe` / `.msi`, Linux `.deb` / AppImage / `.rpm` / Arch package, macOS `.dmg`, Android APKs — so you can build only what you need. Only the operating systems with a ticked package are built. Pushing a `v*` tag builds everything except the Arch package.

## Code signing

Windows installers are signed with a free certificate from the SignPath Foundation once the project is approved. See the [code signing policy](../CODE_SIGNING_POLICY.md) and [how it is set up](process/windows-signing.md). The Android APKs are signed with Halo's own key (`scripts/android-key.sh`, run once by the owner).
