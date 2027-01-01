//! Help > Check for Updates: asks GitHub for the latest release and installs it the way this copy
//! was installed.
//!
//! - Windows (the release zip, with FFmpeg and its licence beside the program): the new zip is unpacked
//!   over the folder. A running program cannot be overwritten but can be renamed, so each file in
//!   use is renamed to `*.old` first; the next start deletes those.
//! - macOS (`Picasso Suite.app`): the new app replaces the old one, which is kept as
//!   `Picasso Suite.app.old` until the next start.
//! - Flatpak: the new bundle is installed by the host's `flatpak`, through `flatpak-spawn`.
//! - AppImage: the new file is downloaded beside the old one and renamed over it.
//! - Debian/Ubuntu and Fedora/openSUSE (`/usr/bin`): the new package is installed with `pkexec`,
//!   which asks for the password.
//! - Anything else (a build from source, or a copy made by hand): the package for this computer
//!   (the AppImage, or the Windows or macOS zip) is saved to the Downloads folder, to run from there.
//!   The Flathub build is updated by Flathub, so nothing is downloaded for it.
//!
//! The network work goes through the system's `curl`, so the program carries no HTTP or TLS code
//! of its own. Packages are only downloaded from this repository's release files.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use egui::Context;
#[path = "update_appimage.rs"]
mod appimage;
#[path = "update_archive.rs"]
mod archive;
#[path = "update_linux.rs"]
mod linux;
use sha2::{Digest, Sha256};
use std::io::Read;

/// The GitHub repository the releases come from.
const REPO: &str = "fabox-os/Picasso-Suite";
/// The release page, opened when this copy cannot update itself.
pub(crate) const RELEASES_PAGE: &str = "https://github.com/fabox-os/Picasso-Suite/releases/latest";
/// Release files are only downloaded from here.
const DOWNLOAD_PREFIX: &str = "https://github.com/fabox-os/Picasso-Suite/releases/download/";
/// The longest release notes shown in the window.
const MAX_NOTES: usize = 6000;
const MAX_PACKAGE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// What to do with a package saved to Downloads for a copy that was not installed (see
/// [`Install::Downloads`]).
#[cfg(windows)]
const HOW_TO_RUN: &str = "Unzip it and start Picasso Suite from the new folder.";
#[cfg(target_os = "macos")]
const HOW_TO_RUN: &str = "Unzip it and move the app to Applications.";
#[cfg(not(any(windows, target_os = "macos")))]
const HOW_TO_RUN: &str = "Start the AppImage to open it.";

/// How this copy of the program was installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Install {
    /// The Windows release zip, unpacked in this folder.
    WindowsZip(PathBuf),
    /// The macOS app at this path.
    MacApp(PathBuf),
    Flatpak,
    /// The AppImage file at this path (its runtime says where, in `APPIMAGE`).
    AppImage(PathBuf),
    Deb,
    Rpm,
    /// Built from source or copied by hand: the package for this computer is saved to this folder
    /// (Downloads), to run from there.
    Downloads(PathBuf),
    /// The Flathub build: Flathub updates it (`flatpak update`), so nothing is installed here.
    Unmanaged,
}

impl Install {
    /// How this copy was installed, from where the program runs.
    pub(crate) fn detect() -> Self {
        if std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists() {
            // The Flathub build is updated by Flathub (`flatpak update`), not by this program: it
            // has no right to run the host's flatpak.
            if Path::new("/app/share/picasso-suite/updates-by-flathub").exists() {
                return Self::Unmanaged;
            }
            return Self::Flatpak;
        }
        if cfg!(target_os = "linux") {
            if let Some(file) = std::env::var_os("APPIMAGE")
                .map(PathBuf::from)
                .filter(|p| p.is_file())
            {
                return Self::AppImage(file);
            }
        }
        let Ok(exe) = std::env::current_exe() else {
            return Self::by_hand();
        };
        if cfg!(windows) {
            // The release zip carries FFmpeg and its licence beside the program.
            return match exe.parent() {
                Some(dir) if has_ffmpeg_beside(dir) => Self::WindowsZip(dir.into()),
                _ => Self::by_hand(),
            };
        }
        if cfg!(target_os = "macos") {
            return exe
                .ancestors()
                .find(|p| p.extension().is_some_and(|e| e == "app"))
                .map_or_else(Self::by_hand, |app| Self::MacApp(app.into()));
        }
        if exe.starts_with("/usr") {
            // dpkg's own list of the package's files, so an rpm install on a system that also
            // has dpkg (or the other way round) is not mistaken.
            if Path::new("/var/lib/dpkg/info/picasso-suite.list").exists() {
                return Self::Deb;
            }
            if Path::new("/usr/bin/rpm").exists() {
                return Self::Rpm;
            }
            if Path::new("/usr/bin/dpkg").exists() {
                return Self::Deb;
            }
        }
        Self::by_hand()
    }

    /// A copy that was not installed from a package: its packages go to Downloads.
    fn by_hand() -> Self {
        Self::Downloads(downloads_dir())
    }

    /// Whether the new version can be installed, or saved for the user to run, from inside the program.
    pub(crate) fn can_update(&self) -> bool {
        *self != Self::Unmanaged
    }

    /// Whether a release file is this kind of package.
    fn wants(&self, file: &str) -> bool {
        match self {
            Self::WindowsZip(_) => file.ends_with("-windows.zip"),
            Self::MacApp(_) => {
                file.ends_with("-macos-universal.zip")
                    || (cfg!(target_arch = "aarch64") && file.ends_with("-macos-arm64.zip"))
            }
            // A copy made by hand gets the package for the system it runs on.
            Self::Downloads(_) if cfg!(windows) => file.ends_with("-windows.zip"),
            Self::Downloads(_) if cfg!(target_os = "macos") => {
                file.ends_with("-macos-universal.zip")
                    || (cfg!(target_arch = "aarch64") && file.ends_with("-macos-arm64.zip"))
            }
            Self::Downloads(_) => file.ends_with(&format!("-{}.AppImage", std::env::consts::ARCH)),
            // The ARM64 bundle is `...-aarch64.flatpak`; the x86_64 one has no processor in its name.
            Self::Flatpak if cfg!(target_arch = "aarch64") => file.ends_with("-aarch64.flatpak"),
            Self::Flatpak => file.ends_with(".flatpak") && !file.ends_with("-aarch64.flatpak"),
            // Linux packages are built for x86_64 and aarch64; Debian calls them amd64 and arm64.
            Self::AppImage(_) => file.ends_with(&format!("-{}.AppImage", std::env::consts::ARCH)),
            Self::Deb if cfg!(target_arch = "aarch64") => file.ends_with("arm64.deb"),
            Self::Deb => file.ends_with("amd64.deb"),
            Self::Rpm => file.ends_with(&format!("{}.rpm", std::env::consts::ARCH)),
            Self::Unmanaged => false,
        }
    }
}

/// The user's Downloads folder (the home folder when there is none, the temporary folder without one).
fn downloads_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    match home {
        Some(home) => {
            let downloads = home.join("Downloads");
            if downloads.is_dir() { downloads } else { home }
        }
        None => std::env::temp_dir(),
    }
}

/// Whether `dir` is an unpacked release zip: those carry FFmpeg's licence beside the program. A
/// build from source has FFmpeg's DLLs copied beside it too (see `apps/studio/build.rs`), but not
/// the licence, so it is never overwritten by an update.
fn has_ffmpeg_beside(dir: &Path) -> bool {
    dir.join("FFMPEG-LICENSE.txt").is_file()
}

/// A release on GitHub.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Release {
    pub tag: String,
    pub notes: String,
    /// The package for this kind of install: its file name and download address.
    pub package: Option<(String, String)>,
    pub package_size: Option<u64>,
    pub package_sha256: Option<String>,
}

/// This build's version: the release tag it was built from when the build says so
/// (`PICASSO_RELEASE_TAG`), else the version in `Cargo.toml`.
pub(crate) fn current_version() -> String {
    option_env!("PICASSO_RELEASE_TAG")
        .map(|t| t.trim_start_matches('v').to_string())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

/// `v0.2.0-hotfix` as its numbers and the words after them: `([0, 2, 0], "hotfix")`.
fn parse_version(tag: &str) -> ([u64; 3], String) {
    let tag = tag.trim().trim_start_matches(['v', 'V']);
    let (numbers, suffix) = tag.split_once('-').unwrap_or((tag, ""));
    let mut out = [0u64; 3];
    for (slot, part) in out.iter_mut().zip(numbers.split('.')) {
        *slot = part.trim().parse().unwrap_or(0);
    }
    (out, suffix.to_ascii_lowercase())
}

/// Whether release `latest` comes after version `current`. A hotfix of a version (`0.2.0-hotfix`)
/// comes after the version itself (`0.2.0`), as this project tags them.
pub(crate) fn is_newer(latest: &str, current: &str) -> bool {
    let (a, a_suffix) = parse_version(latest);
    let (b, b_suffix) = parse_version(current);
    if a != b {
        return a > b;
    }
    match (a_suffix.is_empty(), b_suffix.is_empty()) {
        (false, true) => true,
        (false, false) => a_suffix > b_suffix,
        _ => false,
    }
}

/// Reads GitHub's answer about the latest release; the package is the one for `install`.
fn parse_release(json: &str, install: &Install) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| format!("GitHub's answer could not be read: {e}"))?;
    let tag = v["tag_name"]
        .as_str()
        .ok_or("GitHub did not name a release")?
        .to_string();
    if v["draft"].as_bool() == Some(true)
        || v["prerelease"].as_bool() == Some(true)
        || !safe_release_tag(&tag)
    {
        return Err("Invalid or non-stable release metadata".into());
    }
    let mut notes = v["body"].as_str().unwrap_or("").replace("\r\n", "\n");
    if notes.len() > MAX_NOTES {
        let mut cut = MAX_NOTES;
        while !notes.is_char_boundary(cut) {
            cut -= 1;
        }
        notes.truncate(cut);
        notes.push_str("\n...");
    }
    let asset = v["assets"].as_array().and_then(|assets| {
        assets.iter().find(|a| {
            let (Some(name), Some(url)) = (a["name"].as_str(), a["browser_download_url"].as_str())
            else {
                return false;
            };
            let base = format!("picasso-suite-{}", tag.trim_start_matches(['v', 'V']));
            safe_package_name(name)
                && (name.starts_with(&format!("{base}-")) || name == format!("{base}.flatpak"))
                && install.wants(name)
                && url == format!("{DOWNLOAD_PREFIX}{tag}/{name}")
        })
    });
    let (package, package_size, package_sha256) = if let Some(a) = asset {
        let name = a["name"].as_str().ok_or("Missing package name")?;
        let url = a["browser_download_url"]
            .as_str()
            .ok_or("Missing package address")?;
        let size = match a.get("size") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => Some(
                v.as_u64()
                    .filter(|n| *n > 0 && *n <= MAX_PACKAGE_BYTES)
                    .ok_or("Invalid release package size")?,
            ),
        };
        let sha = match a.get("digest") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => {
                let digest = v
                    .as_str()
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or("Invalid release asset SHA-256 digest")?;
                Some(digest.to_ascii_lowercase())
            }
        };
        (Some((name.to_owned(), url.to_owned())), size, sha)
    } else {
        (None, None, None)
    };
    Ok(Release {
        tag,
        notes,
        package,
        package_size,
        package_sha256,
    })
}

fn safe_release_tag(tag: &str) -> bool {
    if tag.is_empty()
        || tag.len() > 64
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return false;
    }
    let core = tag
        .trim_start_matches(['v', 'V'])
        .split_once('-')
        .map_or(tag.trim_start_matches(['v', 'V']), |(a, _)| a);
    let mut parts = core.split('.');
    (0..3).all(|_| {
        parts.next().is_some_and(|p| {
            !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u64>().is_ok()
        })
    }) && parts.next().is_none()
}
fn safe_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 240
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
}
/// The API digest protects download integrity, not a separately verified code signature.
fn verify_release_asset(path: &Path, size: Option<u64>, sha: Option<&str>) -> Result<(), String> {
    let metadata = appimage::regular(path)?;
    if size.is_some_and(|s| s != metadata.len()) {
        return Err("Downloaded package size does not match the release asset".into());
    }
    if let Some(expected) = sha {
        let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let mut buf = [0u8; 65536];
        let mut bytes = 0u64;
        loop {
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            if bytes > MAX_PACKAGE_BYTES {
                return Err("Downloaded package exceeds 2 GiB".into());
            }
            hash.update(&buf[..n]);
        }
        if bytes != metadata.len() || format!("{:x}", hash.finalize()) != expected {
            return Err("Downloaded package checksum does not match the release asset".into());
        }
    }
    Ok(())
}

/// A program run with no console window popping up on Windows.
fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs `cmd` and says what went wrong in words when it fails.
fn run(mut cmd: Command, what: &str) -> Result<Vec<u8>, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("{what}: could not start it ({e})"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err.trim();
    Err(if err.is_empty() {
        format!("{what} failed ({})", out.status)
    } else {
        format!("{what} failed: {err}")
    })
}

fn system_program(name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        root.join("System32").join(name)
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/usr/bin").join(name)
    }
}
fn system_curl() -> PathBuf {
    system_program(if cfg!(windows) { "curl.exe" } else { "curl" })
}
fn require_online_integrity(install: &Install, release: &Release) -> Result<(), String> {
    // Legacy metadata can still be saved by hand, but not silently installed over this app.
    if !matches!(install, Install::Downloads(_))
        && (release.package_size.is_none() || release.package_sha256.is_none())
    {
        return Err("The release does not provide both size and SHA-256 metadata. Download and verify it manually; automatic replacement was refused.".into());
    }
    Ok(())
}
/// Asks GitHub for the latest release.
fn fetch_latest(install: &Install) -> Result<Release, String> {
    let mut cmd = quiet(system_curl());
    cmd.args([
        "-q",
        "-fsSL",
        "--max-redirs",
        "5",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "20",
        "--max-filesize",
        "8388608",
    ])
    .args(["-H", "Accept: application/vnd.github+json"])
    .args(["-H", "User-Agent: picasso-suite-updater"])
    .arg(format!(
        "https://api.github.com/repos/{REPO}/releases/latest"
    ));
    let body = run(cmd, "Asking GitHub for the latest release")?;
    parse_release(&String::from_utf8_lossy(&body), install)
}

/// Downloads `url` (a file of this repository's releases) to `dest`.
fn download(url: &str, dest: &Path) -> Result<(), String> {
    let valid = url
        .strip_prefix(DOWNLOAD_PREFIX)
        .and_then(|tail| tail.split_once('/'))
        .is_some_and(|(tag, name)| safe_release_tag(tag) && safe_package_name(name));
    if !valid {
        return Err("the package is not on this project's release page".into());
    }
    let mut cmd = quiet(system_curl());
    cmd.args([
        "-q",
        "-fsSL",
        "--max-redirs",
        "5",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "900",
        "--max-filesize",
        "2147483648",
        "-o",
    ])
    .arg(dest)
    .arg("--")
    .arg(url);
    run(cmd, "Downloading the new version").map(|_| ())
}

/// A private, uniquely created folder for this update. Do not remove any other process's work.
fn work_dir_at(root: &Path, tag: &str) -> Result<PathBuf, String> {
    let safe: String = tag
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(64)
        .collect();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = root.join(format!(
        ".picasso-suite-update-{safe}-{}-{nonce:x}",
        std::process::id()
    ));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}
fn work_dir(tag: &str) -> Result<PathBuf, String> {
    work_dir_at(&std::env::temp_dir(), tag)
}
fn work_dir_for_install(install: &Install, tag: &str) -> Result<PathBuf, String> {
    match install {
        // Stage on the target filesystem: atomic renames cannot cross mounts.
        Install::WindowsZip(dir) => work_dir_at(dir, tag),
        Install::MacApp(target) | Install::AppImage(target) => work_dir_at(
            target
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new(".")),
            tag,
        ),
        Install::Downloads(dir) => {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            work_dir_at(dir, tag)
        }
        // The Flatpak host can read the application's shared cache.
        Install::Flatpak => {
            let cache = std::env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
            work_dir_at(&cache, tag)
        }
        _ => work_dir(tag),
    }
}

/// What happened, for the window.
pub(crate) struct Installed {
    pub message: String,
    /// Whether starting the program again shows the new version.
    pub restart: bool,
}

/// Every package is copied/downloaded to a private per-update folder, never a predictable
/// sibling of the installed executable or directly over a user's existing Downloads file.
fn package_path(_install: &Install, file: &str, work: &Path) -> PathBuf {
    work.join(file)
}

fn copy_package(source: &Path, target: &Path) -> Result<(), String> {
    let expected = appimage::regular(source)?.len();
    let mut input = std::fs::File::open(source).map_err(|e| e.to_string())?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        let count = std::io::copy(&mut input.by_ref().take(MAX_PACKAGE_BYTES + 1), &mut output)
            .map_err(|e| e.to_string())?;
        if count != expected {
            return Err("Package changed while being copied".into());
        }
        output.sync_all().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if result.is_err() {
        drop(output);
        let _ = std::fs::remove_file(target);
    }
    result
}
fn publish_download(package: &Path, target: &Path) -> Result<(), String> {
    // Hard link is a no-clobber atomic publication on ordinary local filesystems. A removable
    // filesystem may not support links: exclusive create/copy still never overwrites a file.
    if std::fs::hard_link(package, target).is_ok() {
        return Ok(());
    }
    if std::fs::symlink_metadata(target).is_ok() {
        return Err(format!(
            "{} already exists; it was not overwritten",
            target.display()
        ));
    }
    copy_package(package, target)?;
    if let Err(e) =
        std::fs::metadata(package).and_then(|m| std::fs::set_permissions(target, m.permissions()))
    {
        let _ = std::fs::remove_file(target);
        return Err(e.to_string());
    }
    Ok(())
}

/// Downloads `release`'s package and installs it over this copy.
fn download_and_install(
    install: &Install,
    release: &Release,
    step: &dyn Fn(&str),
) -> Result<Installed, String> {
    require_online_integrity(install, release)?;
    let (file, url) = release
        .package
        .clone()
        .ok_or("this release has no package for this kind of install")?;
    let work = work_dir_for_install(install, &release.tag)?;
    let package = package_path(install, &file, &work);
    step(&format!("Downloading {file}..."));
    if let Err(e) = download(&url, &package) {
        // curl leaves what it had when the connection broke.
        let _ = std::fs::remove_dir_all(&work);
        return Err(e);
    }
    step("Verifying download…");
    if let Err(e) = verify_release_asset(
        &package,
        release.package_size,
        release.package_sha256.as_deref(),
    ) {
        let _ = std::fs::remove_dir_all(&work);
        return Err(e);
    }
    step("Installing...");
    let result = install_package(install, &package, &work, &release.tag);
    if result.is_err()
        && matches!(
            install,
            Install::AppImage(_)
                | Install::Downloads(_)
                | Install::WindowsZip(_)
                | Install::MacApp(_)
        )
    {
        let _ = std::fs::remove_dir_all(&work);
    }
    result
}

/// `picasso-suite --update-from <package>`: installs a release package that is already on this
/// computer over this copy, the way Check for Updates installs the one it downloads (the same
/// code from here on). The release workflow uses it to try the updater where each kind of
/// package really runs. The file must be this kind of install's package.
pub fn update_from_file(path: &Path) -> Result<String, String> {
    let install = Install::detect();
    if !install.can_update() {
        return Err(
            "this copy was not installed from a release package, so it cannot update itself".into(),
        );
    }
    let file = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the package has no file name")?
        .to_string();
    if !safe_package_name(&file) || !install.wants(&file) {
        return Err(format!(
            "{file} is not a package for this copy ({install:?})"
        ));
    }
    let work = work_dir_for_install(&install, "from-file")?;
    let package = package_path(&install, &file, &work);
    if let Err(e) = copy_package(path, &package) {
        let _ = std::fs::remove_dir_all(&work);
        return Err(e);
    }
    verify_release_asset(&package, None, None)?;
    let result = install_package(&install, &package, &work, &file);
    if result.is_err()
        && matches!(
            install,
            Install::AppImage(_)
                | Install::Downloads(_)
                | Install::WindowsZip(_)
                | Install::MacApp(_)
        )
    {
        let _ = std::fs::remove_dir_all(&work);
    }
    result.map(|done| done.message)
}

/// This build's version, and the commit it was built from when the build says so
/// (`PICASSO_BUILD_COMMIT`): what `picasso-suite --version` prints.
pub fn version_line() -> String {
    let commit = option_env!("PICASSO_BUILD_COMMIT")
        .map(|c| format!(" ({})", &c[..c.len().min(12)]))
        .unwrap_or_default();
    format!("picasso-suite {}{commit}", current_version())
}

/// Installs `package`, which is in place for this kind of install ([`package_path`]), over this
/// copy; `work` is this update's folder, `tag` names the new version in the messages.
fn install_package(
    install: &Install,
    package: &Path,
    work: &Path,
    tag: &str,
) -> Result<Installed, String> {
    let done = match install {
        Install::WindowsZip(dir) => install_windows(package, work, dir)?,
        Install::MacApp(app) => install_mac(package, work, app)?,
        Install::Flatpak => {
            let info = std::fs::read_to_string("/.flatpak-info").unwrap_or_default();
            linux::validate_flatpak(package, work, true, linux::installed_flatpak_branch(&info)?)?;
            let mut cmd = quiet("/usr/bin/flatpak-spawn");
            cmd.args([
                "--host",
                "/usr/bin/flatpak",
                "install",
                "--bundle",
                "--app",
                "--no-deps",
                "--no-related",
                "--noninteractive",
                "-y",
                "--reinstall",
            ]);
            // A per-user install is replaced per-user; flatpak would otherwise install it for
            // the whole system, asking for a password, next to the old one.
            let user = is_user_flatpak(&info);
            if user {
                cmd.arg("--user");
            }
            cmd.arg(package);
            run(cmd, "Installing the Flatpak").map_err(|e| {
                format!(
                    "{e}\n\nThe validated bundle is preserved at {} for a manual update.",
                    package.display()
                )
            })?;
            Installed {
                message: format!(
                    "Picasso Suite {tag} is installed. Close Picasso Suite and open it again."
                ),
                restart: false,
            }
        }
        Install::AppImage(target) => install_appimage(package, target, tag)?,
        Install::Deb | Install::Rpm => install_linux_package(install, package, tag)?,
        Install::Downloads(dir) => {
            let name = package
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.ends_with(".AppImage") {
                appimage::validate(package)?;
                make_runnable(package).map_err(|e| format!("{}: {e}", package.display()))?;
            } else if name.ends_with("-windows.zip") {
                archive::unpack(package, &work.join("checked"), archive::Platform::Windows)?;
            } else if name.ends_with(".zip") {
                archive::unpack(package, &work.join("checked"), archive::Platform::Mac)?;
            }
            publish_download(package, &dir.join(&name))?;
            Installed {
                message: format!(
                    "Picasso Suite {tag} is saved as {name} in {}. {}",
                    dir.display(),
                    HOW_TO_RUN
                ),
                restart: false,
            }
        }
        Install::Unmanaged => return Err("this copy cannot update itself".into()),
    };
    let _ = std::fs::remove_dir_all(work);
    Ok(done)
}

/// Extract only a validated flat Windows distribution and preserve previous files.
fn install_windows(zip: &Path, work: &Path, dir: &Path) -> Result<Installed, String> {
    let source = archive::unpack(zip, &work.join("unpacked"), archive::Platform::Windows)?;
    archive::replace_windows(&source, dir)?;
    Ok(Installed{message:"The new version is installed. Restart Picasso Suite to use it. Previous files are kept beside the application as .old backups.".into(),restart:true})
}
/// Extract a constrained app bundle, validate its native code structure and on macOS
/// verify its existing code signature. An ad hoc signature is integrity, not publisher identity.
fn install_mac(zip: &Path, work: &Path, app: &Path) -> Result<Installed, String> {
    let source = archive::unpack(zip, &work.join("unpacked"), archive::Platform::Mac)?;
    #[cfg(target_os = "macos")]
    {
        let mut cmd = quiet("/usr/bin/codesign");
        cmd.args(["--verify", "--deep", "--strict"]).arg(&source);
        run(cmd, "Verifying the signed macOS app")?;
    }
    let backup = archive::replace_mac(&source, app)?;
    Ok(Installed {
        message: format!(
            "The new version is installed. Restart to use it. Previous app kept at {}.",
            backup.display()
        ),
        restart: true,
    })
}

/// Validate and atomically replace a native Type 2 AppImage, keeping the previous image.
fn install_appimage(new: &Path, target: &Path, tag: &str) -> Result<Installed, String> {
    let backup = appimage::replace(new, target)?;
    Ok(Installed {
        message: format!(
            "Picasso Suite {tag} is installed. Restart to use it. Previous AppImage kept at {}.",
            backup.display()
        ),
        restart: true,
    })
}

#[cfg(unix)]
fn make_runnable(file: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_runnable(_file: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Whether the Flatpak runs from a per-user installation, from its `/.flatpak-info`: the app's
/// files are then under the user's `.local/share/flatpak`.
fn is_user_flatpak(info: &str) -> bool {
    info.lines()
        .filter_map(|l| l.trim().strip_prefix("app-path="))
        .any(|path| path.contains("/.local/share/flatpak/"))
}

/// Whether this program runs as root (Linux): it then needs no password to install a package.
fn running_as_root() -> bool {
    // `Uid:` lists the real, effective, saved and file-system ids; the effective one counts.
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find_map(|l| l.strip_prefix("Uid:"))
                .map(|ids| ids.split_whitespace().nth(1) == Some("0"))
        })
        .unwrap_or(false)
}

/// The package manager and its arguments that install a `.deb` or `.rpm` file.
fn package_manager(install: &Install) -> (&'static str, &'static [&'static str]) {
    match install {
        Install::Deb => ("apt-get", &["install", "-y"]),
        _ if Path::new("/usr/bin/dnf").exists() => ("dnf", &["install", "-y"]),
        // The release's rpm is not signed; zypper refuses it unless told.
        _ => (
            "zypper",
            &["--non-interactive", "install", "--allow-unsigned-rpm"],
        ),
    }
}

/// Installs a `.deb` or `.rpm` with the system's package manager, asking for the password
/// (through `pkexec`) unless this program already runs as root.
fn install_linux_package(
    install: &Install,
    package: &Path,
    tag: &str,
) -> Result<Installed, String> {
    linux::validate_package(install, package)?;
    let (program, args) = package_manager(install);
    let program = PathBuf::from("/usr/bin").join(program);
    let mut cmd = if running_as_root() {
        quiet(&program)
    } else {
        let mut c = quiet("/usr/bin/pkexec");
        c.arg(&program);
        c
    };
    cmd.args(args).arg("--").arg(package);
    run(cmd, "Installing the package").map_err(|e| {
        format!(
            "{e}\n\nThe validated package is preserved at {} for a manual update.",
            package.display()
        )
    })?;
    Ok(Installed {
        message: format!("Picasso Suite {tag} is installed. Restart Picasso Suite to use it."),
        restart: true,
    })
}

/// Previous-version backups are intentionally retained. Startup must never delete arbitrary
/// files ending in .old, or remove the user's only recovery copy after a failed launch.
pub(crate) fn clean_up() {}

/// Opens `url` in the web browser.
pub(crate) fn open_in_browser(url: &str) {
    let mut cmd = if cfg!(windows) {
        let mut c = quiet(system_program("rundll32.exe"));
        c.arg("url.dll,FileProtocolHandler");
        c
    } else if cfg!(target_os = "macos") {
        quiet(system_program("open"))
    } else {
        quiet(system_program("xdg-open"))
    };
    let _ = cmd.arg(url).spawn();
}

/// Starts this program again (the new version, once installed).
fn relaunch(install: &Install) {
    match install {
        Install::MacApp(app) => {
            let _ = quiet(system_program("open")).arg("-n").arg(app).spawn();
        }
        // The program itself runs from a folder the AppImage mounts, which goes away on exit.
        Install::AppImage(file) => {
            let _ = quiet(file).spawn();
        }
        _ => {
            if let Ok(exe) = std::env::current_exe() {
                let _ = quiet(exe).spawn();
            }
        }
    }
}

/// Where the check or the update is.
#[derive(Clone, Debug, Default)]
enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate(String),
    Available(Release),
    Working(String),
    Done {
        message: String,
        restart: bool,
    },
    Failed(String),
}

/// The Check for Updates window and the work behind it.
#[derive(Default)]
pub(crate) struct Updater {
    pub open: bool,
    phase: Arc<Mutex<Phase>>,
    install: Option<Install>,
}

impl Updater {
    fn phase(&self) -> Phase {
        self.phase.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn install(&mut self) -> Install {
        self.install.get_or_insert_with(Install::detect).clone()
    }

    /// Opens the window and asks GitHub for the latest release.
    pub(crate) fn check(&mut self, ctx: &Context) {
        self.open = true;
        if matches!(self.phase(), Phase::Checking | Phase::Working(_)) {
            return;
        }
        let install = self.install();
        let shared = self.phase.clone();
        let ctx = ctx.clone();
        *shared.lock().unwrap_or_else(|e| e.into_inner()) = Phase::Checking;
        std::thread::spawn(move || {
            let current = current_version();
            let phase = match fetch_latest(&install) {
                Ok(r) if is_newer(&r.tag, &current) => Phase::Available(r),
                Ok(r) => Phase::UpToDate(r.tag),
                Err(e) => Phase::Failed(e),
            };
            *shared.lock().unwrap_or_else(|e| e.into_inner()) = phase;
            ctx.request_repaint();
        });
    }

    fn update(&mut self, ctx: &Context, release: Release) {
        let install = self.install();
        let shared = self.phase.clone();
        let ctx = ctx.clone();
        *shared.lock().unwrap_or_else(|e| e.into_inner()) = Phase::Working("Starting...".into());
        std::thread::spawn(move || {
            let step = |s: &str| {
                *shared.lock().unwrap_or_else(|e| e.into_inner()) = Phase::Working(s.into());
                ctx.request_repaint();
            };
            let phase = match download_and_install(&install, &release, &step) {
                Ok(done) => Phase::Done {
                    message: done.message,
                    restart: done.restart,
                },
                Err(e) => Phase::Failed(e),
            };
            *shared.lock().unwrap_or_else(|e| e.into_inner()) = phase;
            ctx.request_repaint();
        });
    }

    /// Draws the window while it is open.
    pub(crate) fn window(&mut self, ctx: &Context) {
        if !self.open {
            return;
        }
        let phase = self.phase();
        let install = self.install();
        let current = current_version();
        let mut open = true;
        let mut wanted: Option<Release> = None;
        let mut check_again = false;
        let mut restart = false;
        egui::Window::new("Check for Updates")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                match &phase {
                    Phase::Idle | Phase::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Checking GitHub for a newer version...");
                        });
                    }
                    Phase::UpToDate(latest) => {
                        ui.label(format!("Picasso Suite {current} is up to date."));
                        ui.weak(format!("The latest release is {latest}."));
                    }
                    Phase::Available(release) => {
                        ui.heading(format!("Picasso Suite {} is available", release.tag));
                        ui.label(format!("You have {current}."));
                        if !release.notes.trim().is_empty() {
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .max_height(240.0)
                                .show(ui, |ui| {
                                    ui.label(&release.notes);
                                });
                        }
                        ui.add_space(6.0);
                        if let Install::Downloads(dir) = &install {
                            ui.label(format!(
                                "This copy was not installed from a package, so the new version \
                                 is saved to {} for you to run.",
                                dir.display()
                            ));
                        } else if !install.can_update() {
                            ui.label(
                                "This copy is updated by Flathub, so it cannot update itself. \
                                 Download the new version from the release page.",
                            );
                        } else if release.package.is_none() {
                            ui.label("This release has no package for this kind of install.");
                        }
                        ui.horizontal(|ui| {
                            let can = install.can_update() && release.package.is_some();
                            let label = if matches!(install, Install::Downloads(_)) {
                                "Download now"
                            } else {
                                "Update now"
                            };
                            if can && ui.button(label).clicked() {
                                wanted = Some(release.clone());
                            }
                            if ui.button("Release page").clicked() {
                                open_in_browser(RELEASES_PAGE);
                            }
                        });
                    }
                    Phase::Working(step) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(step);
                        });
                    }
                    Phase::Done {
                        message,
                        restart: r,
                    } => {
                        ui.label(message);
                        if *r {
                            ui.weak("Save your project first: restarting closes it.");
                            if ui.button("Restart now").clicked() {
                                restart = true;
                            }
                        }
                    }
                    Phase::Failed(e) => {
                        ui.label(egui::RichText::new("The update did not work.").strong());
                        ui.label(e);
                        ui.horizontal(|ui| {
                            if ui.button("Try again").clicked() {
                                check_again = true;
                            }
                            if ui.button("Release page").clicked() {
                                open_in_browser(RELEASES_PAGE);
                            }
                        });
                    }
                }
            });
        if let Some(release) = wanted {
            self.update(ctx, release);
        }
        if check_again {
            *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = Phase::Idle;
            self.check(ctx);
        }
        if restart {
            relaunch(&install);
            // The program closes itself for the new version: no question about unsaved changes.
            crate::exit_prompt::allow_exit();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Closing the window while it works lets the work finish in the background.
        self.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hotfix_comes_after_its_version() {
        assert!(is_newer("v0.2.0-hotfix", "0.2.0"));
        assert!(is_newer("v0.3.0", "0.2.0-hotfix"));
        assert!(is_newer("v0.2.1", "0.2.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("v0.2.0-hotfix", "0.2.0-hotfix"));
        assert!(!is_newer("v0.2.0", "0.2.0-hotfix"));
        assert!(!is_newer("v0.1.0-hotfix", "0.2.0"));
        assert!(is_newer("v0.2.0-hotfix2", "0.2.0-hotfix"));
    }

    fn answer() -> String {
        let asset = |name: &str| {
            format!(
                r#"{{"name":"{name}","browser_download_url":"{DOWNLOAD_PREFIX}v0.2.0-hotfix/{name}"}}"#
            )
        };
        format!(
            r#"{{"tag_name":"v0.2.0-hotfix","body":"New:\r\n- Preferences","assets":[{},{},{},{},{},{},{},{},{},{}]}}"#,
            asset("picasso-suite-0.2.0-hotfix-amd64.deb"),
            asset("picasso-suite-0.2.0-hotfix-arm64.deb"),
            asset("picasso-suite-0.2.0-hotfix-macos-universal.zip"),
            asset("picasso-suite-0.2.0-hotfix-windows.zip"),
            asset("picasso-suite-0.2.0-hotfix-x86_64.rpm"),
            asset("picasso-suite-0.2.0-hotfix-aarch64.rpm"),
            asset("picasso-suite-0.2.0-hotfix-x86_64.AppImage"),
            asset("picasso-suite-0.2.0-hotfix-aarch64.AppImage"),
            asset("picasso-suite-0.2.0-hotfix-aarch64.flatpak"),
            asset("picasso-suite-0.2.0-hotfix.flatpak"),
        )
    }

    #[test]
    fn each_install_gets_its_own_package() {
        let pick = |install: Install| {
            parse_release(&answer(), &install)
                .ok()
                .and_then(|r| r.package)
                .map(|(name, _)| name)
        };
        assert_eq!(
            pick(Install::WindowsZip(PathBuf::from("x"))).as_deref(),
            Some("picasso-suite-0.2.0-hotfix-windows.zip")
        );
        assert_eq!(
            pick(Install::MacApp(PathBuf::from("x"))).as_deref(),
            Some("picasso-suite-0.2.0-hotfix-macos-universal.zip")
        );
        let flatpak = if std::env::consts::ARCH == "aarch64" {
            "picasso-suite-0.2.0-hotfix-aarch64.flatpak"
        } else {
            "picasso-suite-0.2.0-hotfix.flatpak"
        };
        assert_eq!(pick(Install::Flatpak).as_deref(), Some(flatpak));
        // The Linux packages are this computer's kind of processor.
        let arch = std::env::consts::ARCH;
        let deb = if arch == "aarch64" { "arm64" } else { "amd64" };
        assert_eq!(
            pick(Install::Deb),
            Some(format!("picasso-suite-0.2.0-hotfix-{deb}.deb"))
        );
        assert_eq!(
            pick(Install::Rpm),
            Some(format!("picasso-suite-0.2.0-hotfix-{arch}.rpm"))
        );
        assert_eq!(
            pick(Install::AppImage(PathBuf::from("x"))),
            Some(format!("picasso-suite-0.2.0-hotfix-{arch}.AppImage"))
        );
        assert_eq!(pick(Install::Unmanaged), None);
    }

    #[test]
    fn a_copy_made_by_hand_gets_the_package_for_its_system() {
        let arch = std::env::consts::ARCH;
        let want = if cfg!(windows) {
            "picasso-suite-0.2.0-hotfix-windows.zip".to_string()
        } else if cfg!(target_os = "macos") {
            "picasso-suite-0.2.0-hotfix-macos-universal.zip".to_string()
        } else {
            format!("picasso-suite-0.2.0-hotfix-{arch}.AppImage")
        };
        let r = parse_release(&answer(), &Install::Downloads(PathBuf::from("x")));
        assert_eq!(r.map(|r| r.package.map(|(name, _)| name)), Ok(Some(want)));
        assert!(Install::Downloads(PathBuf::from("x")).can_update());
        assert!(!Install::Unmanaged.can_update());
    }

    #[test]
    fn the_answer_gives_the_tag_and_notes() {
        let r = parse_release(&answer(), &Install::Unmanaged);
        assert_eq!(r.as_ref().map(|r| r.tag.as_str()), Ok("v0.2.0-hotfix"));
        assert_eq!(r.map(|r| r.notes), Ok("New:\n- Preferences".to_string()));
    }

    #[test]
    fn files_from_elsewhere_are_not_downloaded() {
        let json = r#"{"tag_name":"v9.0.0","assets":[{"name":"picasso-suite-9.0.0-windows.zip","browser_download_url":"https://example.com/evil.zip"}]}"#;
        let r = parse_release(json, &Install::WindowsZip(PathBuf::from("x")));
        assert_eq!(r.map(|r| r.package), Ok(None));
        assert!(download("https://example.com/evil.zip", Path::new("x")).is_err());
    }

    #[test]
    fn a_per_user_flatpak_is_told_apart() {
        let user = "[Application]\nname=io.github.fabox_os.PicassoSuite\n\n[Instance]\n\
                    app-path=/home/me/.local/share/flatpak/app/io.github.fabox_os.PicassoSuite/x86_64/master/abc/files\n";
        let system = "[Instance]\n\
                      app-path=/var/lib/flatpak/app/io.github.fabox_os.PicassoSuite/x86_64/master/abc/files\n";
        assert!(is_user_flatpak(user));
        assert!(!is_user_flatpak(system));
        assert!(!is_user_flatpak(""));
    }

    #[test]
    fn each_package_goes_to_its_package_manager() {
        assert_eq!(
            package_manager(&Install::Deb),
            ("apt-get", &["install", "-y"][..])
        );
        // openSUSE (no dnf): the release's rpm is unsigned, which zypper refuses unless told.
        if !Path::new("/usr/bin/dnf").exists() {
            let (program, args) = package_manager(&Install::Rpm);
            assert_eq!(program, "zypper");
            assert!(args.contains(&"--allow-unsigned-rpm"), "{args:?}");
        }
    }

    #[test]
    fn a_copy_built_from_source_does_not_update_from_a_file() {
        // The test program is not an installed release, so nothing is touched: a package for
        // another system is refused.
        let r = update_from_file(Path::new("picasso-suite-9.9.9-windows.zip"));
        assert!(r.is_err());
        assert!(version_line().starts_with(&format!("picasso-suite {}", current_version())));
    }

    #[test]
    fn a_broken_answer_is_an_error() {
        assert!(parse_release("not json", &Install::Unmanaged).is_err());
        assert!(parse_release("{}", &Install::Unmanaged).is_err());
    }

    /// Asks the real GitHub (run with `--ignored`; needs the network and `curl`).
    #[test]
    #[ignore]
    fn the_latest_release_can_be_read() {
        let r = fetch_latest(&Install::WindowsZip(PathBuf::from("x")));
        let r = r.map_err(|e| e.to_string());
        assert!(r.as_ref().is_ok_and(|r| r.tag.starts_with('v')), "{r:?}");
        assert!(r.is_ok_and(|r| r.package.is_some()));
    }
}

#[cfg(all(test, windows))]
mod windows_install_tests {
    use super::*;

    /// Optional actual native release archive, supplied explicitly. Never contacts GitHub,
    /// modifies a real installation, or uses a fake text file as a PE executable.
    #[test]
    #[ignore = "requires explicit local native Windows release ZIP (PICASSO_TEST_WINDOWS_ZIP)"]
    fn the_windows_zip_installs_over_an_older_copy() {
        let package = PathBuf::from(
            std::env::var_os("PICASSO_TEST_WINDOWS_ZIP").expect("local Windows release ZIP"),
        );
        let dir = work_dir("windows-native-updater-test").unwrap();
        let old = archive::unpack(&package, &dir.join("old"), archive::Platform::Windows).unwrap();
        std::fs::write(old.join("README.md"), b"old copy").unwrap();
        let work = work_dir_at(&old, "replacement").unwrap();
        let done = install_windows(&package, &work, &old).unwrap();
        assert!(done.restart);
        assert_eq!(
            std::fs::read(old.join("README.md.old")).unwrap(),
            b"old copy"
        );
        assert_ne!(std::fs::read(old.join("README.md")).unwrap(), b"old copy");
        assert!(old.join("picasso-suite.exe.old").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod hardening_tests {
    use super::*;

    #[test]
    fn each_update_gets_a_folder_of_its_own_that_nobody_else_made() {
        let one = work_dir("v9.9.9").unwrap();
        let two = work_dir("v9.9.9").unwrap();
        assert_ne!(
            one, two,
            "a name nobody can guess, never one that was there before"
        );
        assert!(one.is_dir(), "another active update was not deleted");
        assert!(two.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&two).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        let _ = std::fs::remove_dir_all(&one);
        let _ = std::fs::remove_dir_all(&two);
    }

    #[test]
    fn exact_release_asset_identity_and_digest_required_for_automatic_install() {
        let install = Install::WindowsZip(PathBuf::from("x"));
        let reply = serde_json::json!({"tag_name":"v9.9.9","assets":[{"name":"picasso-suite-9.9.9-windows.zip","browser_download_url":format!("{DOWNLOAD_PREFIX}v9.9.9/picasso-suite-9.9.9-windows.zip")}]});
        let r = parse_release(&reply.to_string(), &install).unwrap();
        assert!(require_online_integrity(&install, &r).is_err());
        let name = "picasso-suite-9.9.9-windows.zip";
        for url in [
            format!("{DOWNLOAD_PREFIX}v9.9.8/{name}"),
            format!("{DOWNLOAD_PREFIX}v9.9.9/../{name}"),
            format!("{DOWNLOAD_PREFIX}v9.9.9/%2e%2e/{name}"),
        ] {
            let reply = serde_json::json!({"tag_name":"v9.9.9","assets":[{"name":name,"browser_download_url":url}]});
            assert!(
                parse_release(&reply.to_string(), &install)
                    .unwrap()
                    .package
                    .is_none()
            );
        }
        let reply = serde_json::json!({"tag_name":"v9.9.9","prerelease":true});
        assert!(parse_release(&reply.to_string(), &install).is_err());
    }
    #[test]
    fn published_asset_size_and_sha256_are_verified_and_bad_metadata_is_rejected() {
        let dir = work_dir("asset-integrity-test").unwrap();
        let package = dir.join("package");
        std::fs::write(&package, b"abc").unwrap();
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_release_asset(&package, Some(3), Some(digest)).is_ok());
        assert!(verify_release_asset(&package, Some(4), Some(digest)).is_err());
        assert!(verify_release_asset(&package, Some(3), Some(&"0".repeat(64))).is_err());
        let reply = serde_json::json!({"tag_name":"v9.9.9","assets":[{
            "name":"picasso-suite-9.9.9-windows.zip","browser_download_url":format!("{DOWNLOAD_PREFIX}v9.9.9/picasso-suite-9.9.9-windows.zip"),
            "size":3,"digest":format!("sha256:{digest}")
        }]});
        let install = Install::WindowsZip(PathBuf::from("x"));
        let r = parse_release(&reply.to_string(), &install).unwrap();
        assert_eq!(r.package_size, Some(3));
        assert_eq!(r.package_sha256.as_deref(), Some(digest));
        let mut bad = reply.clone();
        bad["assets"][0]["digest"] = serde_json::json!("sha256:wrong");
        assert!(parse_release(&bad.to_string(), &install).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn private_staging_and_download_publication_do_not_clobber_existing_files() {
        let dir = work_dir("download-publication-test").unwrap();
        let package = dir.join("new.zip");
        let target = dir.join("original.zip");
        std::fs::write(&package, b"new").unwrap();
        std::fs::write(&target, b"keep").unwrap();
        assert!(publish_download(&package, &target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        let target2 = dir.join("published.zip");
        publish_download(&package, &target2).unwrap();
        assert_eq!(std::fs::read(&target2).unwrap(), b"new");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_package_name_that_is_a_path_is_not_taken() {
        let json = r#"{"tag_name":"v9.9.9","body":"","assets":[
            {"name":"../../picasso-suite-windows.zip","browser_download_url":"https://github.com/fabox-os/Picasso-Suite/releases/download/v9.9.9/evil.zip"},
            {"name":".picasso-suite-windows.zip","browser_download_url":"https://github.com/fabox-os/Picasso-Suite/releases/download/v9.9.9/h.zip"}]}"#;
        let release = parse_release(json, &Install::WindowsZip(PathBuf::from(".")))
            .unwrap_or_else(|_| panic!("parsed"));
        assert!(release.package.is_none(), "{:?}", release.package);
    }
}
