use crate::Plugin;
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MAX_RESPONSE: u64 = 4 * 1024 * 1024;

pub(crate) struct Scratch(PathBuf);
impl Scratch {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn scratch_directory() -> io::Result<Scratch> {
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..100 {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let serial = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "picasso-ofx-{}-{stamp}-{serial}",
            std::process::id()
        ));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&path) {
            Ok(()) => return Ok(Scratch(path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other(
        "Could not allocate OpenFX worker directory",
    ))
}

/// The executable must dispatch `--ofx-worker BINARY RESPONSE` to worker_entry.
/// Process isolation contains ordinary crashes/hangs, not hostile native code.
pub fn inspect(executable: &Path, binary: &Path, timeout: Duration) -> Result<Vec<Plugin>, String> {
    let binary = binary.canonicalize().map_err(|e| e.to_string())?;
    let scratch = scratch_directory().map_err(|e| e.to_string())?;
    let response = scratch.path().join("response.json");
    let mut child = Command::new(executable)
        .arg("--ofx-worker")
        .arg(binary)
        .arg(&response)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start OpenFX worker: {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return Err(format!("OpenFX worker failed: {status}"));
                }
                break;
            }
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.to_string());
            }
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err("OpenFX worker timed out".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let file =
        std::fs::File::open(response).map_err(|e| format!("Missing worker response: {e}"))?;
    let mut data = Vec::new();
    file.take(MAX_RESPONSE + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_RESPONSE {
        return Err("Worker response exceeds limit".into());
    }
    let result: Result<Vec<Plugin>, String> =
        serde_json::from_slice(&data).map_err(|e| format!("Invalid worker response: {e}"))?;
    result
}

/// Only call in a disposable subprocess, before GUI, audio or GPU initialization.
pub fn worker_entry(binary: &Path, response: &Path) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    let result = crate::worker::inventory(binary);
    #[cfg(target_arch = "wasm32")]
    let result: Result<Vec<Plugin>, String> = Err("OpenFX requires a native process".into());
    let bytes = serde_json::to_vec(&result).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err("Worker response exceeds limit".into());
    }
    std::fs::write(response, bytes).map_err(|e| e.to_string())
}
