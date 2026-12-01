use crate::Plugin;
use std::{
    ffi::OsString,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

const MAX_RESPONSE: u64 = 4 * 1024 * 1024;

const MAX_DIAGNOSTICS: usize = 8 * 1024;

struct Capture {
    bytes: Arc<Mutex<Vec<u8>>>,
    finished: mpsc::Receiver<()>,
}
impl Capture {
    fn start(mut reader: impl Read + Send + 'static) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let output = bytes.clone();
        let (done, finished) = mpsc::channel();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => {
                        if let Ok(mut bytes) = output.lock() {
                            let keep = count.min(MAX_DIAGNOSTICS.saturating_sub(bytes.len()));
                            bytes.extend_from_slice(&chunk[..keep]);
                        }
                        // Continue draining after the cap: noisy plugins must not
                        // block on full pipes or force unbounded memory/disk growth.
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let _ = done.send(());
        });
        Self { bytes, finished }
    }
    fn text(&self) -> String {
        // A plugin can spawn a descendant that inherits the pipe. Never wait
        // indefinitely for EOF after the direct worker has exited or been killed.
        let _ = self.finished.recv_timeout(Duration::from_millis(100));
        match self.bytes.lock() {
            Ok(bytes) => {
                let mut text = String::from_utf8_lossy(&bytes).into_owned();
                if bytes.len() == MAX_DIAGNOSTICS {
                    text.push_str("\n[diagnostics capped]");
                }
                text
            }
            Err(_) => String::new(),
        }
    }
}
fn with_diagnostics(error: String, stdout: &Capture, stderr: &Capture) -> String {
    let mut message = error;
    for (name, text) in [("stderr", stderr.text()), ("stdout", stdout.text())] {
        if !text.trim().is_empty() {
            message.push_str(&format!("\nWorker {name}:\n{text}"));
        }
    }
    message
}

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
    let args = [
        OsString::from("--ofx-worker"),
        binary.into_os_string(),
        response.as_os_str().to_owned(),
    ];
    run_worker(executable, &args, timeout, || read_response(&response))
}

pub(crate) fn read_response<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Missing worker response: {e}"))?;
    let mut data = Vec::new();
    file.take(MAX_RESPONSE + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_RESPONSE {
        return Err("Worker response exceeds limit".into());
    }
    let result: Result<T, String> =
        serde_json::from_slice(&data).map_err(|e| format!("Invalid worker response: {e}"))?;
    result
}

pub(crate) fn run_worker<T>(
    executable: &Path,
    args: &[OsString],
    timeout: Duration,
    read_response: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let mut child = Command::new(executable)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start OpenFX worker: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (Some(stdout), Some(stderr)) = (stdout, stderr) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Missing OpenFX worker diagnostic pipes".into());
    };
    let stdout = Capture::start(stdout);
    let stderr = Capture::start(stderr);
    let start = Instant::now();
    let result = (|| {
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
        read_response()
    })();
    result.map_err(|error| with_diagnostics(error, &stdout, &stderr))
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
