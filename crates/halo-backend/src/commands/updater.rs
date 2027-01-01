//! Newer versions of Halo, from its releases on GitHub: look, download,
//! check, install. The design is Halo Tagsmith's (`tagsmith-core/update.rs`).
//!
//! Only the latest regular release is asked for; nothing about the user is
//! sent. Nothing is downloaded or installed before the user says so
//! (`components/updater.rs` in halo-app).

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use super::ui::{get_pref, set_pref};
use crate::backend::Backend;

pub const THIS: &str = env!("CARGO_PKG_VERSION");
pub const PAGE: &str = "https://github.com/SaraVix1/HaloMusicPlayer/releases/latest";
/// GitHub's "latest" is never a pre-release, so previews are never offered.
/// A build for testing can look elsewhere (`HALO_RELEASES=http://… cargo build`).
const LATEST: &str = match option_env!("HALO_RELEASES") {
    Some(url) => url,
    None => "https://api.github.com/repos/SaraVix1/HaloMusicPlayer/releases/latest",
};

const AUTO_KEY: &str = "update.auto_check";
const LAST_KEY: &str = "update.last_check";
const SKIP_KEY: &str = "update.skipped";

const A_DAY: u64 = 24 * 60 * 60;
/// No package is anywhere near this large.
const MOST: u64 = 500 * 1024 * 1024;
/// Set for a Halo started by [`restart`]: the old one may not have ended yet
/// (`single_instance::claim`).
pub const RESTARTED: &str = "HALO_RESTARTED";

// ── How Halo was installed ────────────────────────────────────────────────────

/// The package this Halo came in, and is updated with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    Setup,
    Msi,
    AppImage,
    Deb,
    Rpm,
    /// On a phone, for its kind of processor: how the file's name ends. Android
    /// puts it in place (`Updates.kt`), not [`install`].
    Apk(&'static str),
    /// Can't be replaced from inside (macOS, Arch, own builds…): only the
    /// download page is offered.
    Page,
}

impl Package {
    /// How the names of these files end in a release.
    fn ending(self) -> Option<&'static str> {
        match self {
            Package::Setup => Some("_x64-setup.exe"),
            Package::Msi => Some(".msi"),
            Package::AppImage => Some("_x86_64.AppImage"),
            Package::Deb => Some("_amd64.deb"),
            Package::Rpm => Some(".x86_64.rpm"),
            Package::Apk(end) => Some(end),
            Package::Page => None,
        }
    }
}

/// The environment and program path Halo was started with.
struct Start {
    env: Vec<(OsString, OsString)>,
    exe: Option<PathBuf>,
}

static START: OnceLock<Start> = OnceLock::new();

/// Call first in `main`: later Halo changes its own environment (X11, one
/// GPU backend, renderer), which must not reach the next Halo, and on Linux
/// `current_exe` no longer names the program once its file is replaced.
pub fn remember_start() {
    let _ = START.set(Start { env: std::env::vars_os().collect(), exe: std::env::current_exe().ok() });
}

fn exe() -> Option<PathBuf> {
    START.get().and_then(|s| s.exe.clone()).or_else(|| std::env::current_exe().ok())
}

/// The AppImage this Halo runs from.
fn appimage() -> Option<PathBuf> {
    let (file, dir) = (std::env::var_os("APPIMAGE")?, std::env::var_os("APPDIR")?);
    // Both are passed on to programs started from *another* AppImage.
    exe()?.starts_with(dir).then(|| file.into())
}

/// The names `release.yml` gives the APKs. (x86_64: only for trying it on an emulator.)
fn apk(processor: &str) -> Package {
    match processor {
        "aarch64" => Package::Apk("_arm64.apk"),
        "arm" => Package::Apk("_arm32.apk"),
        "x86_64" => Package::Apk("_x86_64.apk"),
        _ => Package::Page,
    }
}

/// Slow: asks the system's package manager.
fn package() -> Package {
    if cfg!(target_os = "android") {
        return apk(std::env::consts::ARCH);
    }
    if !cfg!(target_arch = "x86_64") {
        return Package::Page;
    }
    let Some(exe) = exe() else { return Package::Page };
    if cfg!(windows) {
        // Only the setup .exe leaves its uninstaller beside the program.
        let own = exe.parent().is_some_and(|d| d.join("uninstall.exe").exists());
        let programs = std::env::var_os("ProgramFiles").is_some_and(|p| exe.starts_with(p));
        return match (own, programs) {
            (true, _) => Package::Setup,
            (false, true) => Package::Msi,
            _ => Package::Page,
        };
    }
    if cfg!(target_os = "linux") {
        if let Some(file) = appimage() {
            return if writable(&file) { Package::AppImage } else { Package::Page };
        }
        let owned = |by: &str, how: &str| Command::new(by).arg(how).arg(&exe).output().is_ok_and(|o| o.status.success());
        if owned("dpkg", "-S") {
            return Package::Deb;
        }
        if owned("rpm", "-qf") {
            return Package::Rpm;
        }
    }
    Package::Page
}

/// Can a new file be put beside `file` (and renamed over it)?
fn writable(file: &Path) -> bool {
    let Some(dir) = file.parent() else { return false };
    let probe = dir.join(format!(".halo-update-{}", std::process::id()));
    let ok = File::create(&probe).is_ok();
    let _ = std::fs::remove_file(probe);
    ok
}

// ── Looking ───────────────────────────────────────────────────────────────────

/// A newer version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// "0.1.11"
    pub version: String,
    /// The release's notes (Markdown), without its list of pull requests.
    pub notes: String,
    pub page: String,
    package: Package,
    size: u64,
    file: String,
    url: String,
    sum: String,
}

impl Update {
    /// `false`: only the download page can be offered.
    pub fn can_install(&self) -> bool {
        self.package != Package::Page
    }

    /// The package's, in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Will the system ask for the administrator's password?
    pub fn asks_password(&self) -> bool {
        matches!(self.package, Package::Deb | Package::Rpm)
    }
}

fn number(v: &str) -> Option<(u32, u32, u32)> {
    let mut p = v.split('.').map(|p| p.parse().ok());
    let n = (p.next()??, p.next()??, p.next()??);
    p.next().is_none().then_some(n)
}

fn agent() -> ureq::Agent {
    // No limit on the whole answer: a slow connection may take long.
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(12))
        .timeout_read(Duration::from_secs(30))
        .user_agent(&format!("Halo/{THIS}"))
        .build()
}

fn look_at(url: &str, this: &str, package: Package) -> Result<Option<Update>, String> {
    let r: serde_json::Value = match agent().get(url).set("Accept", "application/vnd.github+json").call() {
        Ok(r) => r.into_json().map_err(|_| "GitHub's answer makes no sense. Try again later.")?,
        Err(ureq::Error::Status(code, _)) => return Err(format!("GitHub answered with error {code}. Try again later.")),
        Err(ureq::Error::Transport(_)) => return Err("Couldn't reach GitHub. Are you online?".into()),
    };
    Ok(update(&r, this, package))
}

/// The release as an update, if it is a regular one and newer than `this`.
fn update(r: &serde_json::Value, this: &str, package: Package) -> Option<Update> {
    let version = r["tag_name"].as_str()?.strip_prefix('v')?;
    if r["draft"] == true || r["prerelease"] == true || number(version)? <= number(this)? {
        return None;
    }
    let body = r["body"].as_str().unwrap_or_default();
    let mut u = Update {
        version: version.into(),
        notes: body.split("<details>").next().unwrap_or_default().trim().into(),
        page: r["html_url"].as_str().filter(|u| u.starts_with("https://github.com/")).unwrap_or(PAGE).into(),
        package: Package::Page,
        size: 0,
        file: String::new(),
        url: String::new(),
        sum: String::new(),
    };
    // Without a package that can be checked, only the page is offered.
    let asset = package.ending().and_then(|end| {
        r["assets"].as_array()?.iter().find(|a| a["state"] == "uploaded" && a["name"].as_str().is_some_and(|n| n.ends_with(end)))
    });
    if let Some(a) = asset {
        let sum = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or_default().to_lowercase();
        let (name, url, size) = (a["name"].as_str(), a["browser_download_url"].as_str(), a["size"].as_u64());
        if let (Some(name), Some(url), Some(size), 64) = (name, url, size, sum.len()) {
            if plain_name(name) && size <= MOST {
                (u.package, u.file, u.url, u.size, u.sum) = (package, name.into(), url.into(), size, sum);
            }
        }
    }
    Some(u)
}

/// What a phone with this processor finds in GitHub's answer (for halo-ffi's tests).
#[doc(hidden)]
pub fn phone_update(release: &str, processor: &str) -> Option<Update> {
    update(&serde_json::from_str(release).ok()?, THIS, apk(processor))
}

/// A file name, not a path.
fn plain_name(n: &str) -> bool {
    !n.is_empty() && !n.starts_with('.') && !n.contains(['/', '\\', ':'])
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn auto_check(b: &Backend) -> bool {
    get_pref(AUTO_KEY.into(), b.db()).ok().flatten().as_deref() != Some("false")
}

pub fn set_auto_check(b: &Backend, on: bool) -> Result<(), String> {
    set_pref(AUTO_KEY.into(), on.to_string(), b.db())
}

/// Don't offer this version by itself any more.
pub fn skip(b: &Backend, version: String) -> Result<(), String> {
    set_pref(SKIP_KEY.into(), version, b.db())
}

/// Look because it is time to: at most once a day while nothing is new, not
/// with the setting off, and not in a debug build (unless made for testing).
pub fn look_if_due(b: &Backend) -> Option<Update> {
    if (cfg!(debug_assertions) && option_env!("HALO_RELEASES").is_none()) || !auto_check(b) {
        return None;
    }
    let last = get_pref(LAST_KEY.into(), b.db()).ok().flatten().and_then(|s| s.parse().ok()).unwrap_or(0);
    if !due(last, now()) {
        return None;
    }
    // Offline: tried again later, quietly.
    let found = look_at(LATEST, THIS, package()).ok()?;
    let skipped = get_pref(SKIP_KEY.into(), b.db()).ok().flatten();
    let found = found.filter(|u| Some(&u.version) != skipped.as_ref());
    if found.is_none() {
        let _ = set_pref(LAST_KEY.into(), now().to_string(), b.db());
    }
    found
}

/// (A clock set back must not stop it for long.)
fn due(last: u64, now: u64) -> bool {
    now.abs_diff(last) >= A_DAY
}

/// Look because the user asked: a skipped version counts too.
pub fn look_now() -> Result<Option<Update>, String> {
    look_at(LATEST, THIS, package())
}

/// A line of the release notes, without Markdown's marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteLine {
    Heading(String),
    Item(String),
    Text(String),
}

pub fn note_lines(md: &str) -> Vec<NoteLine> {
    md.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            if l.starts_with('#') {
                NoteLine::Heading(plain(l.trim_start_matches('#')))
            } else if let Some(item) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
                NoteLine::Item(plain(item))
            } else {
                NoteLine::Text(plain(l))
            }
        })
        .collect()
}

/// Without Markdown's bold, italic and code marks; links keep their text.
fn plain(s: &str) -> String {
    let s = s.replace("**", "").replace('`', "");
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some((before, after)) = rest.split_once('[') {
        out.push_str(before);
        match after.split_once("](").and_then(|(label, r)| r.split_once(')').map(|(_, r)| (label, r))) {
            Some((label, r)) if !label.contains(['[', ']']) => {
                out.push_str(label);
                rest = r;
            }
            _ => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    // `*word*`
    out.replace('*', "").trim().to_string()
}

// ── Downloading ───────────────────────────────────────────────────────────────

/// Shared with the UI while a download runs.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicU64,
    stop: AtomicBool,
}

impl Progress {
    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn fraction(&self, u: &Update) -> f32 {
        self.done.load(Relaxed) as f32 / u.size.max(1) as f32
    }
}

fn updates_dir(b: &Backend) -> PathBuf {
    b.path().cache_dir.join("updates")
}

/// Delete what earlier updates downloaded.
pub fn tidy(b: &Backend) {
    let _ = std::fs::remove_dir_all(updates_dir(b));
    if let Some(dir) = appimage().as_deref().and_then(Path::parent) {
        tidy_beside(dir);
    }
}

/// Only names [`download_to`] makes.
fn tidy_beside(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(".halo_") && (name.ends_with(".AppImage.new") || name.ends_with(".AppImage.part")) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Download the package and check it. `Ok(None)`: the user stopped it.
pub fn download(b: &Backend, u: &Update, p: &Progress) -> Result<Option<PathBuf>, String> {
    // An AppImage goes beside the old one, so it only has to be renamed.
    let beside = (u.package == Package::AppImage).then(appimage).flatten();
    let dir = beside.as_deref().and_then(Path::parent).map_or_else(|| updates_dir(b), Path::to_path_buf);
    download_to(u, &dir, p)
}

fn download_to(u: &Update, dir: &Path, p: &Progress) -> Result<Option<PathBuf>, String> {
    let cant = |e: std::io::Error| format!("Can't write to {}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(cant)?;
    let part = dir.join(format!(".{}.part", u.file));
    // Named apart from an AppImage that already has the new version's name.
    let whole = dir.join(if u.package == Package::AppImage { format!(".{}.new", u.file) } else { u.file.clone() });
    let done = File::create(&part).map_err(cant).and_then(|mut f| fetch(u, &mut f, p));
    match done {
        Ok(true) => std::fs::rename(&part, &whole).map(|()| Some(whole)).map_err(cant),
        other => {
            let _ = std::fs::remove_file(&part);
            other.map(|_| None)
        }
    }
}

/// `Ok(false)`: stopped.
fn fetch(u: &Update, to: &mut File, p: &Progress) -> Result<bool, String> {
    const CUT: &str = "The download was cut off. Try again.";
    let answer = agent().get(&u.url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("The download failed: error {code}."),
        ureq::Error::Transport(_) => "The download failed: no connection.".to_string(),
    })?;
    // One byte more would show that it is another file.
    let mut from = answer.into_reader().take(u.size + 1);
    let (mut sum, mut done, mut buf) = (Sha256::new(), 0, vec![0; 64 * 1024]);
    loop {
        if p.stop.load(Relaxed) {
            return Ok(false);
        }
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(CUT.into()),
        };
        sum.update(&buf[..n]);
        to.write_all(&buf[..n]).map_err(|e| format!("Can't store the new version: {e}"))?;
        done += n as u64;
        p.done.store(done, Relaxed);
    }
    if done < u.size {
        return Err(CUT.into());
    }
    if hex::encode(sum.finalize()) != u.sum {
        return Err("The downloaded file isn't the one that was released, so it isn't used. Try again later.".into());
    }
    to.sync_all().map_err(|e| format!("Can't store the new version: {e}"))?;
    Ok(true)
}

// ── Installing ────────────────────────────────────────────────────────────────

/// What Halo does after [`install`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    /// The new version is in place: end, and start it ([`restart`]).
    Restart,
    /// An installer is running that replaces and starts Halo: end.
    Quit,
    /// The system's own installer is open; Halo can go on.
    SystemInstaller,
}

/// Put the downloaded package in place. Slow (may wait for a password).
pub fn install(u: &Update, file: &Path) -> Result<After, String> {
    // Never end Halo in the middle of a scan or of writing tags.
    while crate::busy::is_busy() {
        std::thread::sleep(Duration::from_millis(200));
    }
    let start = |c: &mut Command| c.spawn().map(|_| After::Quit).map_err(|e| format!("Can't start the installer: {e}"));
    match u.package {
        // Shows its progress, asks nothing, and starts the new version.
        Package::Setup => start(as_started(Command::new(file).args(["/P", "/R"]))),
        Package::Msi => start(&mut msi(file)),
        Package::AppImage => {
            let old = appimage().ok_or("Can't find the AppImage Halo runs from.")?;
            swap(file, &old).map(|()| After::Restart)
        }
        Package::Deb => as_root(&["apt-get", "install", "-y"], file),
        Package::Rpm if Path::new("/usr/bin/dnf").exists() => as_root(&["dnf", "install", "-y"], file),
        Package::Rpm if Path::new("/usr/bin/zypper").exists() => {
            as_root(&["zypper", "--non-interactive", "install", "--allow-unsigned-rpm"], file)
        }
        Package::Rpm => system_installer(file),
        Package::Apk(_) | Package::Page => Err("Download the new version from its page.".into()),
    }
}

/// The MSI can't start Halo again, so PowerShell waits for this Halo to end,
/// installs, and starts Halo (the old one if the user said no). The paths go
/// through the environment, so they need no quoting in the script.
fn msi(file: &Path) -> Command {
    const SCRIPT: &str = "Wait-Process -Id $env:HALO_OLD_PID -Timeout 30 -ErrorAction SilentlyContinue; \
        Start-Process msiexec.exe -Wait -ArgumentList '/i', ('\"' + $env:HALO_MSI + '\"'), '/passive', '/norestart'; \
        Start-Process $env:HALO_EXE";
    let mut c = Command::new("powershell.exe");
    as_started(&mut c);
    c.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", SCRIPT])
        .env("HALO_OLD_PID", std::process::id().to_string())
        .env("HALO_MSI", file)
        .env("HALO_EXE", exe().unwrap_or_default());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// `new` takes the place, name and permissions of `old`. (The running Halo
/// keeps the old file until it ends.)
fn swap(new: &Path, old: &Path) -> Result<(), String> {
    let done = std::fs::metadata(old)
        .and_then(|m| std::fs::set_permissions(new, m.permissions()))
        .and_then(|()| std::fs::rename(new, old));
    done.map_err(|e| {
        let _ = std::fs::remove_file(new);
        format!("Can't replace {}: {e}", old.display())
    })
}

/// Run a package manager through polkit, which asks for the password.
fn as_root(cmd: &[&str], file: &Path) -> Result<After, String> {
    let Ok(out) = Command::new("pkexec").args(cmd).arg(file).output() else {
        return system_installer(file);
    };
    match out.status.code() {
        Some(0) => Ok(After::Restart),
        // pkexec: the user closed the password window.
        Some(126) => Err("The password wasn't given, so nothing was changed.".into()),
        // pkexec: not allowed, or nothing here can ask for a password.
        Some(127) => system_installer(file),
        _ => {
            let err = String::from_utf8_lossy(&out.stderr);
            let last = err.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("no reason given");
            Err(format!("The new version couldn't be installed: {last}"))
        }
    }
}

/// Open the package with the desktop's software installer.
fn system_installer(file: &Path) -> Result<After, String> {
    let ok = as_started(Command::new("xdg-open").arg(file)).status().is_ok_and(|s| s.success());
    ok.then_some(After::SystemInstaller).ok_or_else(|| format!("Couldn't open the installer. The new version is here: {}", file.display()))
}

/// Give a program the environment Halo was started with, without what an
/// AppImage put there for itself (its libraries would break other programs).
pub(crate) fn as_started(c: &mut Command) -> &mut Command {
    if let Some(s) = START.get() {
        c.env_clear().envs(s.env.iter().map(|(k, v)| (k, v)));
    }
    if appimage().is_some() {
        let dir = std::env::var("APPDIR").unwrap_or_default();
        for (k, v) in std::env::vars_os() {
            match v.to_str().and_then(|v| without(v, &dir)) {
                Some(rest) if rest.is_empty() => {
                    c.env_remove(k);
                }
                Some(rest) => {
                    c.env(k, rest);
                }
                None => {}
            }
        }
        c.env_remove("APPIMAGE").env_remove("APPDIR").env_remove("ARGV0").env_remove("OWD");
    }
    c.env_remove(RESTARTED)
}

/// A list of paths without those in `dir`; `None` when none of them is.
fn without(paths: &str, dir: &str) -> Option<String> {
    let inside = |p: &&str| Path::new(p).starts_with(dir);
    let all: Vec<&str> = paths.split(':').collect();
    all.iter().any(inside).then(|| all.into_iter().filter(|p| !p.is_empty() && !inside(p)).collect::<Vec<_>>().join(":"))
}

static RESTART: AtomicBool = AtomicBool::new(false);

/// Start Halo again once this one has ended its windows (`restart_if_asked`).
pub fn ask_restart() {
    RESTART.store(true, Relaxed);
}

/// Call last in `main`.
pub fn restart_if_asked() {
    if !RESTART.load(Relaxed) {
        return;
    }
    let Some(program) = appimage().or_else(exe) else { return };
    if let Err(e) = as_started(&mut Command::new(&program)).env(RESTARTED, "1").spawn() {
        eprintln!("couldn't start {} again: {e}", program.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    const NEW: &[u8] = b"a new version";

    /// Answers every request with the given status, announced length and data.
    struct Server {
        at: String,
        answer: Arc<Mutex<(u16, usize, Vec<u8>)>>,
    }

    impl Server {
        fn new() -> Self {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let at = format!("http://{}/", l.local_addr().unwrap());
            let answer = Arc::new(Mutex::new((404, 0, vec![])));
            let own = answer.clone();
            std::thread::spawn(move || {
                for s in l.incoming() {
                    let mut s = s.unwrap();
                    let (mut asked, mut b) = (Vec::<u8>::new(), [0; 1024]);
                    while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut b) {
                            Ok(n) if n > 0 => asked.extend(&b[..n]),
                            _ => break,
                        }
                    }
                    let (code, len, data) = own.lock().unwrap().clone();
                    let _ = s.write_all(format!("HTTP/1.1 {code} X\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n").as_bytes());
                    let _ = s.write_all(&data);
                }
            });
            Self { at, answer }
        }

        fn serve(&self, data: &[u8], announced: usize) {
            *self.answer.lock().unwrap() = (200, announced, data.into());
        }
    }

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("halo-updater-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }

        fn files(&self) -> usize {
            std::fs::read_dir(&self.0).unwrap().count()
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn release(tag: &str) -> serde_json::Value {
        let asset = |n: &str| {
            serde_json::json!({"name": n, "state": "uploaded", "size": NEW.len(),
                "digest": format!("sha256:{}", hex::encode(Sha256::digest(NEW))), "browser_download_url": format!("https://x/{n}")})
        };
        serde_json::json!({"tag_name": tag, "draft": false, "prerelease": false,
            "html_url": "https://github.com/SaraVix1/HaloMusicPlayer/releases/tag/x",
            "body": "### New\n- Things\n\n<details><summary>Pull requests</summary>x</details>",
            // The names of a real release.
            "assets": (["halo-0.1.9-1.x86_64.rpm", "Halo.Music.Player_0.1.9_aarch64.dmg", "halo_0.1.9_amd64.deb",
                "halo_0.1.9_x64-setup.exe", "Halo.Music_0.1.9_arm32.apk", "Halo.Music_0.1.9_arm64.apk", "halo_0.1.9_x64_en-US.msi", "halo_0.1.9_x86_64.AppImage"].map(asset))})
    }

    #[test]
    fn only_newer_regular_releases() {
        let is_new = |tag: &str| update(&release(tag), "0.1.10", Package::Deb).is_some();
        assert!(is_new("v0.1.11") && is_new("v0.2.0") && is_new("v1.0.0"));
        assert!(!is_new("v0.1.10") && !is_new("v0.1.9"), "numbers, not text");
        assert!(!is_new("v0.1.11-preview.3") && !is_new("0.1.11") && !is_new("v0.1") && !is_new("vnext"));
        for flag in ["draft", "prerelease"] {
            let mut r = release("v0.1.11");
            r[flag] = true.into();
            assert_eq!(update(&r, "0.1.10", Package::Deb), None);
        }
        assert_eq!(update(&release("v0.1.11"), "0.1.10", Package::Deb).unwrap().notes, "### New\n- Things");
    }

    #[test]
    fn each_install_gets_its_own_package() {
        let file = |p| update(&release("v0.1.11"), "0.1.10", p).unwrap().file;
        assert_eq!(file(Package::Deb), "halo_0.1.9_amd64.deb");
        assert_eq!(file(Package::Rpm), "halo-0.1.9-1.x86_64.rpm");
        assert_eq!(file(Package::AppImage), "halo_0.1.9_x86_64.AppImage");
        assert_eq!(file(Package::Setup), "halo_0.1.9_x64-setup.exe");
        assert_eq!(file(apk("aarch64")), "Halo.Music_0.1.9_arm64.apk");
        assert_eq!(file(apk("arm")), "Halo.Music_0.1.9_arm32.apk");
        assert!(!update(&release("v0.1.11"), "0.1.10", apk("x86_64")).unwrap().can_install(), "not the AppImage");
        assert_eq!(file(Package::Msi), "halo_0.1.9_x64_en-US.msi");
    }

    #[test]
    fn only_the_page_without_a_package_that_can_be_checked() {
        let can = |r: &serde_json::Value, p| update(r, "0.1.10", p).unwrap().can_install();
        assert!(can(&release("v0.1.11"), Package::Deb));
        assert!(!can(&release("v0.1.11"), Package::Page));
        for (key, bad) in [("digest", serde_json::Value::Null), ("state", "new".into()), ("size", (MOST + 1).into()), ("name", "../x_amd64.deb".into())] {
            let mut r = release("v0.1.11");
            r["assets"][2][key] = bad;
            assert!(!can(&r, Package::Deb), "{key}");
        }
        let mut r = release("v0.1.11");
        r["html_url"] = "https://example.com/".into();
        assert_eq!(update(&r, "0.1.10", Package::Deb).unwrap().page, PAGE);
    }

    #[test]
    fn notes_without_markdown() {
        let lines = note_lines("### New\n\n- **Edit tags…** is `small` ([PR 9](https://x/9)), [new] and *fast*\nText");
        assert_eq!(
            lines,
            [NoteLine::Heading("New".into()), NoteLine::Item("Edit tags… is small (PR 9), [new] and fast".into()), NoteLine::Text("Text".into())]
        );
    }

    #[test]
    fn looks_once_a_day() {
        assert!(due(0, A_DAY * 400) && due(1000, 1000 + A_DAY) && !due(1000, 999 + A_DAY));
        assert!(!due(1000, 990) && due(A_DAY * 9, 5), "a clock set back");
    }

    #[test]
    fn says_when_github_is_not_there() {
        let s = Server::new();
        assert!(look_at(&s.at, "0.1.10", Package::Deb).unwrap_err().contains("404"));
        s.serve(b"hello", 5);
        assert!(look_at(&s.at, "0.1.10", Package::Deb).unwrap_err().contains("no sense"));
        assert!(look_at("http://127.0.0.1:1/", "0.1.10", Package::Deb).unwrap_err().contains("online"));
        let r = release("v0.1.11").to_string();
        s.serve(r.as_bytes(), r.len());
        assert_eq!(look_at(&s.at, "0.1.10", Package::Deb).unwrap().unwrap().version, "0.1.11");
    }

    #[test]
    fn a_download_is_whole_or_gone() {
        let (s, d) = (Server::new(), Dir::new("download"));
        let mut u = update(&release("v0.1.11"), "0.1.10", Package::Deb).unwrap();
        u.url = s.at.clone();
        let get = || download_to(&u, &d.0, &Progress::default());
        assert!(get().unwrap_err().contains("404"));
        s.serve(&NEW[..5], NEW.len());
        assert!(get().unwrap_err().contains("cut off"));
        s.serve(b"a bad version", NEW.len());
        assert!(get().unwrap_err().contains("isn't the one"));
        s.serve(b"a new version, and more", 23);
        assert!(get().unwrap_err().contains("isn't the one"));
        s.serve(NEW, NEW.len());
        let stopped = Progress::default();
        stopped.stop();
        assert_eq!(download_to(&u, &d.0, &stopped), Ok(None));
        assert_eq!(d.files(), 0, "nothing is left of those");
        let p = Progress::default();
        let at = download_to(&u, &d.0, &p).unwrap().unwrap();
        assert_eq!((std::fs::read(&at).unwrap().as_slice(), d.files(), p.fraction(&u)), (NEW, 1, 1.0));
        assert_eq!(at.file_name().unwrap(), "halo_0.1.9_amd64.deb");
    }

    #[test]
    fn only_own_downloads_are_tidied() {
        let d = Dir::new("tidy");
        for f in [".halo_0.1.11_x86_64.AppImage.new", ".halo_0.1.11_x86_64.AppImage.part", "halo_0.1.10_x86_64.AppImage", ".hidden.AppImage.new", "song.part"] {
            std::fs::write(d.0.join(f), "").unwrap();
        }
        tidy_beside(&d.0);
        assert_eq!(d.files(), 3);
        assert!(d.0.join("halo_0.1.10_x86_64.AppImage").exists());
    }

    #[test]
    fn an_appimage_leaves_nothing_of_itself() {
        assert_eq!(without("/tmp/.mount_a/usr/lib:/opt/lib:", "/tmp/.mount_a").as_deref(), Some("/opt/lib"));
        assert_eq!(without("/tmp/.mount_a/usr/lib", "/tmp/.mount_a").as_deref(), Some(""));
        assert_eq!(without("/usr/bin:/bin", "/tmp/.mount_a"), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_new_appimage_takes_the_old_ones_place() {
        use std::os::unix::fs::PermissionsExt;
        let d = Dir::new("swap");
        let (old, new) = (d.0.join("Halo.AppImage"), d.0.join(".new"));
        std::fs::write(&old, "old").unwrap();
        std::fs::set_permissions(&old, PermissionsExt::from_mode(0o750)).unwrap();
        std::fs::write(&new, "new").unwrap();
        swap(&new, &old).unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "new");
        assert_eq!(old.metadata().unwrap().permissions().mode() & 0o777, 0o750);
        assert!(!new.exists() && swap(&new, &old).is_err() && old.exists());
    }
}
