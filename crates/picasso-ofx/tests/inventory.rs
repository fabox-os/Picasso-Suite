#![cfg(target_os = "linux")]
use std::{path::PathBuf, process::Command};

// A fresh runner process for each mode avoids changing global environment in parallel tests.
fn exercise(mode: &str, success: bool, expected: &str) -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixture = std::env::temp_dir().join(format!(
        "picasso-ofx-test-{}-{mode}.ofx",
        std::process::id()
    ));
    let status = Command::new("gcc")
        .args(["-shared", "-fPIC", "-O0"])
        .arg("-I")
        .arg(root.join("vendor/include"))
        .arg(root.join("tests/fixture.c"))
        .arg("-o")
        .arg(&fixture)
        .status()?;
    assert!(status.success(), "fixture compilation failed");
    let started = std::time::Instant::now();
    let result = Command::new(env!("CARGO_BIN_EXE_picasso-ofx"))
        .arg("--inspect")
        .arg(&fixture)
        .env("PICASSO_OFX_FIXTURE", mode)
        .output()?;
    std::fs::remove_file(fixture)?;
    assert_eq!(result.status.success(), success);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(text.contains(expected), "{text}");
    if mode == "crash" {
        assert!(text.contains("fixture: deliberate crash"));
    }
    if mode == "noisy" {
        assert!(text.contains("fixture stdout diagnostic"));
        assert!(text.contains("fixture stderr diagnostic"));
        assert!(text.contains("diagnostics capped"));
        assert!(text.len() < 17000, "diagnostics must remain bounded");
    }
    assert!(started.elapsed().as_secs() < 15);
    Ok(())
}
#[test]
fn real_c_abi_inventory() -> Result<(), Box<dyn std::error::Error>> {
    exercise("normal", true, "org.picasso.test")
}
#[test]
fn contains_plugin_crash() -> Result<(), Box<dyn std::error::Error>> {
    exercise("crash", false, "worker failed")
}
#[test]
fn terminates_plugin_hang() -> Result<(), Box<dyn std::error::Error>> {
    exercise("hang", false, "timed out")
}
#[test]
fn rejects_unbounded_plugin_counts() -> Result<(), Box<dyn std::error::Error>> {
    exercise("count", false, "Invalid plugin count")
}
#[test]
fn rejects_null_descriptors() -> Result<(), Box<dyn std::error::Error>> {
    exercise("null", false, "Null descriptor")
}

#[test]
fn captures_and_caps_both_diagnostic_streams_without_blocking(
) -> Result<(), Box<dyn std::error::Error>> {
    exercise("noisy", false, "Invalid plugin count")
}

#[test]
fn ordinary_descendant_is_stopped_when_worker_exits() -> Result<(),Box<dyn std::error::Error>> {
    let root=PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir=std::env::temp_dir().join(format!("picasso-ofx-descendant-{}",std::process::id()));std::fs::create_dir(&dir)?;
    struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
    let _cleanup=Cleanup(dir.clone());let binary=dir.join("Fixture.ofx");let marker=dir.join("late.txt");
    assert!(Command::new("gcc").args(["-shared","-fPIC","-O0"]).arg("-I").arg(root.join("vendor/include")).arg(root.join("tests/fixture.c")).arg("-o").arg(&binary).status()?.success());
    let output=Command::new(env!("CARGO_BIN_EXE_picasso-ofx")).arg("--inspect").arg(&binary).env("PICASSO_OFX_FIXTURE","descendant").env("PICASSO_OFX_DESCENDANT_MARKER",&marker).output()?;
    assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
    std::thread::sleep(std::time::Duration::from_secs(3));assert!(!marker.exists(),"ordinary child inherited group but survived worker exit");
    Ok(())
}
