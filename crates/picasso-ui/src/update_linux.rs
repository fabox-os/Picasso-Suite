//! Package identity checks before invoking the platform package manager. Metadata alone
//! is not a trusted signature: online updates also require the official release asset digest.
use super::{Install, quiet, run};
use std::path::{Path, PathBuf};
const APP_ID: &str = "io.github.fabox_os.PicassoSuite";
pub(super) fn validate_deb(package: &Path) -> Result<(), String> {
    let mut cmd = quiet("/usr/bin/dpkg-deb");
    cmd.arg("--field")
        .arg(package)
        .args(["Package", "Architecture", "Version"]);
    let text = String::from_utf8(run(cmd, "Reading Debian package metadata")?)
        .map_err(|_| "Invalid Debian package metadata")?;
    let field = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .map(str::trim)
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        _ => return Err("Unsupported Debian architecture".into()),
    };
    if field("Package:") != Some("picasso-suite")
        || field("Architecture:") != Some(arch)
        || field("Version:").is_none_or(str::is_empty)
    {
        return Err("Debian package is not native Picasso Suite".into());
    }
    Ok(())
}
pub(super) fn validate_rpm(package: &Path) -> Result<(), String> {
    let mut cmd = quiet("/usr/bin/rpm");
    cmd.args(["-qp", "--qf", "%{NAME}\n%{ARCH}\n%{VERSION}\n", "--"])
        .arg(package);
    let text = String::from_utf8(run(cmd, "Reading RPM package metadata")?)
        .map_err(|_| "Invalid RPM metadata")?;
    let mut lines = text.lines();
    if lines.next() != Some("picasso-suite")
        || lines.next() != Some(std::env::consts::ARCH)
        || lines.next().is_none_or(str::is_empty)
        || lines.next().is_some()
    {
        return Err("RPM package is not native Picasso Suite".into());
    }
    Ok(())
}
pub(super) fn validate_package(install: &Install, package: &Path) -> Result<(), String> {
    match install {
        Install::Deb => validate_deb(package),
        Install::Rpm => validate_rpm(package),
        _ => Err("Not a Linux system package".into()),
    }
}
fn flatpak_command(host: bool) -> std::process::Command {
    if host {
        let mut cmd = quiet("/usr/bin/flatpak-spawn");
        cmd.args(["--host", "/usr/bin/flatpak"]);
        cmd
    } else {
        quiet("/usr/bin/flatpak")
    }
}
fn write_probe(work: &Path) -> Result<PathBuf, String> {
    let app = work.join("metadata-probe");
    std::fs::create_dir(&app).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(app.join("files/bin")).map_err(|e| e.to_string())?;
    std::fs::create_dir(app.join("export")).map_err(|e| e.to_string())?;
    let arch = std::env::consts::ARCH;
    let metadata = format!(
        "[Application]\nname={APP_ID}.UpdaterProbe\nruntime=org.freedesktop.Platform/{arch}/24.08\nsdk=org.freedesktop.Sdk/{arch}/24.08\ncommand=probe\n"
    );
    std::fs::write(app.join("metadata"), metadata).map_err(|e| e.to_string())?;
    std::fs::write(app.join("files/bin/probe"), b"#!/bin/sh\nexit 0\n")
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            app.join("files/bin/probe"),
            std::fs::Permissions::from_mode(0o755),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(app)
}
fn refs(root: &Path, dir: &Path, result: &mut Vec<String>, depth: usize) -> Result<(), String> {
    if depth > 8 || result.len() > 8 {
        return Err("Unexpected Flatpak repository ref count or depth".into());
    }
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let path = entry.path();
        if kind.is_symlink() {
            return Err("Unexpected Flatpak ref link".into());
        }
        if kind.is_dir() {
            refs(root, &path, result, depth + 1)?;
        } else if kind.is_file() {
            if entry.metadata().map_err(|e| e.to_string())?.len() > 128 {
                return Err("Invalid Flatpak ref file".into());
            }
            let commit = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            if commit.trim().len() != 64 || !commit.trim().bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("Invalid Flatpak commit ref".into());
            }
            result.push(
                path.strip_prefix(root)
                    .map_err(|_| "Invalid Flatpak ref path")?
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        } else {
            return Err("Unexpected Flatpak ref entry".into());
        }
    }
    Ok(())
}
/// Import the local bundle into a disposable repository using Flatpak's own parser.
/// No application is installed, no repository remote is added and the package's app ref
/// is never overridden. This works from the sandbox through its existing host helper.
pub(super) fn installed_flatpak_branch(info: &str) -> Result<&str, String> {
    let arch = std::env::consts::ARCH;
    let prefix = format!("/app/{APP_ID}/{arch}/");
    for line in info.lines() {
        if let Some(path) = line.strip_prefix("app-path=") {
            if let Some((_, tail)) = path.split_once(&prefix) {
                if let Some(branch) = tail
                    .split('/')
                    .next()
                    .filter(|b| matches!(*b, "stable" | "master"))
                {
                    return Ok(branch);
                }
            }
        }
    }
    Err("Cannot verify installed Picasso Suite Flatpak branch".into())
}
pub(super) fn validate_flatpak(
    package: &Path,
    work: &Path,
    host: bool,
    branch: &str,
) -> Result<(), String> {
    let repo = work.join("bundle-inspection-repo");
    let probe = write_probe(work)?;
    let mut init = flatpak_command(host);
    init.args(["build-export", "--no-update-summary"])
        .arg(&repo)
        .arg(&probe)
        .arg("stable");
    run(init, "Preparing disposable Flatpak metadata repository")?;
    let mut import = flatpak_command(host);
    import
        .args(["build-import-bundle", "--no-update-summary"])
        .arg(&repo)
        .arg(package);
    let result = (|| {
        run(import, "Inspecting local Flatpak bundle")?;
        let root = repo.join("refs/heads");
        let mut found = Vec::new();
        refs(&root, &root, &mut found, 0)?;
        found.sort();
        let arch = std::env::consts::ARCH;
        let mut expected = vec![
            format!("app/{APP_ID}/{arch}/{branch}"),
            format!("app/{APP_ID}.UpdaterProbe/{arch}/stable"),
        ];
        expected.sort();
        if found != expected {
            return Err("Flatpak bundle is not the native Picasso Suite stable app".into());
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&probe);
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "explicit local package fixtures; reads metadata only, never installs"]
    fn real_local_linux_package_identity() {
        if let Some(p) = std::env::var_os("PICASSO_TEST_DEB") {
            assert!(validate_deb(Path::new(&p)).is_ok());
        }
        if let Some(p) = std::env::var_os("PICASSO_TEST_WRONG_DEB") {
            assert!(validate_deb(Path::new(&p)).is_err());
        }
        if let Some(p) = std::env::var_os("PICASSO_TEST_RPM") {
            assert!(validate_rpm(Path::new(&p)).is_ok());
        }
        if let Some(p) = std::env::var_os("PICASSO_TEST_WRONG_RPM") {
            assert!(validate_rpm(Path::new(&p)).is_err());
        }
        if let Some(p) = std::env::var_os("PICASSO_TEST_FLATPAK") {
            let dir = super::super::work_dir("bundle-valid-test").unwrap();
            assert!(validate_flatpak(Path::new(&p), &dir, false, "stable").is_ok());
            std::fs::remove_dir_all(dir).unwrap();
        }
        if let Some(p) = std::env::var_os("PICASSO_TEST_WRONG_FLATPAK") {
            let dir = super::super::work_dir("bundle-wrong-test").unwrap();
            assert!(validate_flatpak(Path::new(&p), &dir, false, "stable").is_err());
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
