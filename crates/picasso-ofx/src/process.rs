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
const MAX_PLUGIN_BYTES:u64=512*1024*1024;

/// Stable approval fingerprint of a canonical, ordinary native library. A digest is
/// intentionally checked rather than trusting timestamps (which can be restored).
#[derive(Debug,Clone,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BinaryStamp {
    bytes:u64,
    modified:std::time::SystemTime,
    digest:[u8;32],
    #[cfg(unix)]
    unix_identity:[i128;4],
}
impl BinaryStamp {
    pub fn read(path:&Path)->Result<Self,String>{
        use sha2::{Digest,Sha256};
        if path.canonicalize().map_err(|e|e.to_string())?!=path {
            return Err("OpenFX binary path changed or became a symlink; inspect it again".into());
        }
        let file=open_regular(path,MAX_PLUGIN_BYTES)?;
        let before=file.metadata().map_err(|e|e.to_string())?;
        if before.len()==0 {return Err("OpenFX binary is empty".into());}
        let mut reader=&file;let mut hash=Sha256::new();let mut buf=[0u8;65536];let mut bytes=0u64;
        loop {let count=reader.read(&mut buf).map_err(|e|e.to_string())?;if count==0{break;}bytes+=count as u64;if bytes>before.len(){return Err("OpenFX binary changed during fingerprinting".into());}hash.update(&buf[..count]);}
        let after=file.metadata().map_err(|e|e.to_string())?;
        let current=std::fs::symlink_metadata(path).map_err(|e|e.to_string())?;
        if bytes!=before.len()||!same_file(&before,&after)||!same_file(&after,&current)||path.canonicalize().map_err(|e|e.to_string())?!=path {
            return Err("OpenFX binary changed during fingerprinting".into());
        }
        Ok(Self{bytes,modified:after.modified().map_err(|e|e.to_string())?,digest:hash.finalize().into(),
            #[cfg(unix)] unix_identity:unix_identity(&after)})
    }
    pub(crate) fn verify(&self,path:&Path)->Result<(),String>{
        if &Self::read(path)?!=self {return Err("OpenFX binary changed; inspect it again".into());}Ok(())
    }
}
#[cfg(unix)]
fn unix_identity(meta:&std::fs::Metadata)->[i128;4]{
    use std::os::unix::fs::MetadataExt;
    [meta.dev().into(),meta.ino().into(),meta.ctime().into(),meta.ctime_nsec().into()]
}
fn same_file(a:&std::fs::Metadata,b:&std::fs::Metadata)->bool {
    let basic=a.is_file()&&b.is_file()&&a.len()==b.len()&&a.modified().ok()==b.modified().ok();
    #[cfg(unix)]
    {basic&&unix_identity(a)==unix_identity(b)}
    #[cfg(not(unix))]
    {basic}
}
/// Worker files must stay ordinary bounded files. Unix nonblocking/no-follow flags
/// prevent FIFOs or symlinks created by a broken worker from hanging/redirecting the parent.
fn open_regular(path:&Path,limit:u64)->Result<std::fs::File,String>{
    let before=std::fs::symlink_metadata(path).map_err(|e|e.to_string())?;
    if !before.is_file()||before.len()>limit{return Err("OpenFX file is not a regular file within its size bound".into());}
    let mut options=std::fs::OpenOptions::new();options.read(true);
    #[cfg(unix)]
    {use std::os::unix::fs::OpenOptionsExt; options.custom_flags(nix::libc::O_NONBLOCK|nix::libc::O_NOFOLLOW);}
    let file=options.open(path).map_err(|e|e.to_string())?;
    if !same_file(&before,&file.metadata().map_err(|e|e.to_string())?){return Err("OpenFX file changed while opening".into());}
    Ok(file)
}
pub(crate) fn bounded_file(path:&Path,limit:u64)->Result<Vec<u8>,String>{
    let file=open_regular(path,limit)?;let before=file.metadata().map_err(|e|e.to_string())?;
    let mut bytes=Vec::new();(&file).take(limit+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len() as u64!=before.len()||bytes.len() as u64>limit||!same_file(&before,&file.metadata().map_err(|e|e.to_string())?){return Err("OpenFX file changed or exceeds its size bound".into());}
    Ok(bytes)
}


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
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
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
    let stamp=BinaryStamp::read(&binary)?;
    inspect_pinned(executable,&binary,&stamp,timeout)
}
pub fn inspect_pinned(executable:&Path,binary:&Path,stamp:&BinaryStamp,timeout:Duration)->Result<Vec<Plugin>,String>{
    stamp.verify(binary)?;
    let scratch = scratch_directory().map_err(|e| e.to_string())?;
    let response = scratch.path().join("response.json");
    std::fs::write(scratch.path().join("binary-stamp.json"),serde_json::to_vec(stamp).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    let args = [
        OsString::from("--ofx-worker"),
        binary.as_os_str().to_owned(),
        response.as_os_str().to_owned(),
    ];
    run_worker(executable, &args, timeout, || {stamp.verify(binary)?;read_response(&response)})
}

pub(crate) fn read_response<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let data=bounded_file(path,MAX_RESPONSE).map_err(|e|format!("Invalid worker response: {e}"))?;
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
    let mut command=Command::new(executable);
    #[cfg(unix)]
    {use std::os::unix::process::CommandExt;command.process_group(0);}
    let mut child = command.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start OpenFX worker: {e}"))?;
    let group=child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (Some(stdout), Some(stderr)) = (stdout, stderr) else {
        stop_group(group);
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
                    stop_group(group);
                    if !status.success() {
                        return Err(format!("OpenFX worker failed: {status}"));
                    }
                    break;
                }
                Ok(None) => {}
                Err(error) => {
                    stop_group(group);
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error.to_string());
                }
            }
            if start.elapsed() >= timeout {
                stop_group(group);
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

// Best effort cleanup of ordinary descendants that keep the worker's process group.
// A hostile native plugin can escape it; this is crash/hang containment, not a sandbox.
#[cfg(unix)]
fn stop_group(id:u32){if let Ok(pid)=i32::try_from(id){let _=nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid),nix::sys::signal::Signal::SIGKILL);}}
#[cfg(not(unix))]
fn stop_group(_id:u32){}

/// Only call in a disposable subprocess, before GUI, audio or GPU initialization.
pub fn worker_entry(_binary: &Path, response: &Path) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    let result = (|| {
        let directory=response.parent().ok_or("Missing worker directory")?;
        let stamp:BinaryStamp=serde_json::from_slice(&bounded_file(&directory.join("binary-stamp.json"),4096)?).map_err(|e|e.to_string())?;
        stamp.verify(_binary)?;
        crate::worker::inventory(_binary)
    })();
    #[cfg(target_arch = "wasm32")]
    let result: Result<Vec<Plugin>, String> = Err("OpenFX requires a native process".into());
    let bytes = serde_json::to_vec(&result).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err("Worker response exceeds limit".into());
    }
    std::fs::write(response, bytes).map_err(|e| e.to_string())
}

#[cfg(all(test,unix))]
mod security_tests {
    use super::*;
    #[test]
    fn bounded_worker_files_refuse_symlink_fifo_and_oversize() -> Result<(),Box<dyn std::error::Error>> {
        let scratch=scratch_directory()?;let path=scratch.path().join("output");let other=scratch.path().join("other");
        std::fs::write(&other,b"data")?;std::os::unix::fs::symlink(&other,&path)?;
        assert!(bounded_file(&path,10).is_err());std::fs::remove_file(&path)?;
        assert!(std::process::Command::new("mkfifo").arg(&path).status()?.success());
        let began=Instant::now();assert!(bounded_file(&path,10).is_err());assert!(began.elapsed()<Duration::from_secs(1));std::fs::remove_file(&path)?;
        std::fs::write(&path,[0u8;32])?;assert!(bounded_file(&path,8).is_err());assert_eq!(bounded_file(&path,32)?.len(),32);Ok(())
    }
    #[test]
    fn binary_stamp_uses_content_not_only_original_size_and_mtime() -> Result<(),Box<dyn std::error::Error>> {
        let scratch=scratch_directory()?;let path=scratch.path().join("binary.ofx");std::fs::write(&path,b"original")?;
        let path=path.canonicalize()?;let old=BinaryStamp::read(&path)?;
        std::fs::write(&path,b"modified")?;std::fs::OpenOptions::new().write(true).open(&path)?.set_times(std::fs::FileTimes::new().set_modified(old.modified))?;
        let new=BinaryStamp::read(&path)?;assert_eq!(new.bytes,old.bytes);assert_eq!(new.modified,old.modified);assert_ne!(new.digest,old.digest);assert!(old.verify(&path).is_err());Ok(())
    }
}
