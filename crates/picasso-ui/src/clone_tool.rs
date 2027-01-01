//! Verified, non-destructive clone of a selected local media file to a new destination.
#![cfg(not(target_arch = "wasm32"))]
use crate::app::StudioApp;
use crate::platform::{self, Incoming};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
fn verified_clone(source: &Path, destination: &Path) -> io::Result<(PathBuf, u64)> {
    if picasso_decode::is_imf_cpl(source) { return Err(io::Error::other("An IMF composition is a multi-file package. A single CPL copy is not a media clone.")); }

    let source_meta = fs::symlink_metadata(source)?;
    if !source_meta.is_file() || source_meta.file_type().is_symlink() {
        return Err(io::Error::other(
            "Source must be a regular non-symlink file",
        ));
    }
    let dest_meta = fs::symlink_metadata(destination)?;
    if !dest_meta.is_dir() || dest_meta.file_type().is_symlink() {
        return Err(io::Error::other("Destination must be a real folder"));
    }
    let target = destination.join(
        source
            .file_name()
            .ok_or_else(|| io::Error::other("Missing source name"))?,
    );
    if fs::symlink_metadata(&target).is_ok() {
        return Err(io::Error::other(
            "A destination file already exists; choose an empty destination",
        ));
    }
    let mut input = fs::File::open(source)?;
    let (temp, mut output) = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let p = destination.join(format!(".picasso-clone-{}-{n}.tmp", std::process::id()));
        match fs::OpenOptions::new().create_new(true).write(true).open(&p) {
            Ok(f) => break (p, f),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = (|| {
        let count = io::copy(&mut input, &mut output)?;
        output.flush()?;
        output.sync_all()?;
        drop(output);
        if count != source_meta.len() {
            return Err(io::Error::other("Source changed during copy"));
        }
        let mut a = fs::File::open(source)?;
        let mut b = fs::File::open(&temp)?;
        let mut a_buf = vec![0u8; 1024 * 1024];
        let mut b_buf = vec![0u8; 1024 * 1024];
        let mut remain = count;
        while remain > 0 {
            let take = remain.min(a_buf.len() as u64) as usize;
            a.read_exact(&mut a_buf[..take])?;
            b.read_exact(&mut b_buf[..take])?;
            if a_buf[..take] != b_buf[..take] {
                return Err(io::Error::other("Byte-for-byte clone verification failed"));
            }
            remain -= take as u64;
        }
        let after = fs::symlink_metadata(source)?;
        if !after.is_file()
            || after.len() != count
            || after.modified().ok() != source_meta.modified().ok()
        {
            return Err(io::Error::other("Source changed during verification"));
        }
        // Atomic no-overwrite publication; fail safe on filesystems without hardlinks.
        fs::hard_link(&temp, &target).map_err(|e| {
            io::Error::other(format!(
                "Could not publish verified copy without overwriting: {e}"
            ))
        })?;
        #[cfg(unix)]
        if let Ok(folder) = fs::File::open(destination) {
            let _ = folder.sync_all();
        }
        Ok((target, count))
    })();
    let _ = fs::remove_file(&temp);
    result
}

impl StudioApp {
    pub(crate) fn open_clone_tool(&mut self, ctx: &egui::Context) {
        let Some(source) = self.media.clone_source().or_else(|| {
            self.selected_media
                .and_then(|id| self.project().media(id))
                .and_then(|item| match &item.source {
                    picasso_core::MediaSource::Image { path }
                    | picasso_core::MediaSource::Video { path }
                    | picasso_core::MediaSource::Audio { path } => Some(PathBuf::from(path)),
                    _ => None,
                })
        }) else {
            self.fail("Select a local source file in Media Storage or the Media Pool");
            return;
        };
        platform::pick_clone_destination(
            self.inbox.clone(),
            ctx.clone(),
            source.to_string_lossy().into_owned(),
            self.epoch,
        );
    }
    pub(crate) fn start_clone(&mut self, source: String, folder: String, epoch: u64) {
        if epoch != self.epoch {
            return;
        }
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        self.info("Cloning and verifying media file…");
        std::thread::spawn(move || {
            let result = verified_clone(Path::new(&source), Path::new(&folder))
                .map(|(p, n)| format!("Verified {n} bytes: {}", p.display()))
                .map_err(|e| e.to_string());
            inbox.push(&ctx, Incoming::CloneFinished { result, epoch });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clone_verifies_bytes_and_never_overwrites() {
        let root = std::env::temp_dir().join(format!("picasso-clone-test-{}", std::process::id()));
        fs::create_dir_all(root.join("source")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        let source = root.join("source/media.dat");
        let data: Vec<_> = (0..1_100_000).map(|i| (i % 251) as u8).collect();
        fs::write(&source, &data).unwrap();
        let (target, count) = verified_clone(&source, &root.join("target")).unwrap();
        assert_eq!(count, data.len() as u64);
        assert_eq!(fs::read(&target).unwrap(), data);
        assert!(verified_clone(&source, &root.join("target")).is_err());
        assert_eq!(fs::read(&target).unwrap(), data);
        fs::remove_dir_all(&root).unwrap();
    }
}
