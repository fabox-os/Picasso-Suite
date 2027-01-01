#![cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
};
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn run(target: &Path, package: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_picasso-suite"))
        .env("APPIMAGE", target)
        .args(["--update-from"])
        .arg(package)
        .output()
        .unwrap()
}
#[test]
#[ignore = "uses an explicitly supplied existing native local AppImage, never an installed system copy"]
fn real_local_appimage_cli_transaction_and_failure_preservation() {
    let real = PathBuf::from(
        std::env::var("PICASSO_UPDATE_TEST_APPIMAGE").expect("local native release AppImage"),
    );
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Scratch(std::env::temp_dir().join(format!(
        "picasso-updater-cli-test-{}-{nonce}",
        std::process::id()
    )));
    std::fs::create_dir(&dir.0).unwrap();
    let arch = std::env::consts::ARCH;
    let original = dir.0.join(format!("old-{arch}.AppImage"));
    let stage = dir.0.join(format!("new-{arch}.AppImage"));
    std::fs::copy(&real, &original).unwrap();
    // Distinguish the old disposable copy without modifying its runtime or SquashFS extent.
    std::fs::OpenOptions::new()
        .append(true)
        .open(&original)
        .unwrap()
        .write_all(b"previous disposable copy")
        .unwrap();
    let prior = std::fs::read(&original).unwrap();
    // Truncated actual candidate must never overwrite the existing target.
    let mut input = std::fs::File::open(&real).unwrap().take(1024);
    let mut output = std::fs::File::create(&stage).unwrap();
    std::io::copy(&mut input, &mut output).unwrap();
    drop(output);
    let refused = run(&original, &stage);
    assert!(
        !refused.status.success(),
        "{}",
        String::from_utf8_lossy(&refused.stdout)
    );
    assert_eq!(std::fs::read(&original).unwrap(), prior);
    if let Some(other) = std::env::var_os("PICASSO_UPDATE_TEST_WRONG_ARCH") {
        std::fs::copy(other, &stage).unwrap();
        assert!(!run(&original, &stage).status.success());
        assert_eq!(std::fs::read(&original).unwrap(), prior);
    }
    std::fs::copy(&real, &stage).unwrap();
    let okay = run(&original, &stage);
    assert!(
        okay.status.success(),
        "{}",
        String::from_utf8_lossy(&okay.stderr)
    );
    assert_eq!(
        std::fs::read(&original).unwrap(),
        std::fs::read(&real).unwrap()
    );
    let backups: Vec<_> = std::fs::read_dir(&dir.0)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".previous-"))
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read(backups[0].path()).unwrap(), prior);
    assert!(
        std::fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(Result::ok)
            .all(|e| !e
                .file_name()
                .to_string_lossy()
                .starts_with(".picasso-suite-update-"))
    );
    println!(
        "Actual AppImage --update-from refused truncated/wrong architecture, atomically installed original release bytes, preserved previous image and cleaned staging"
    );
}
