//! Descriptor-anchored local workspace access. Checking a pathname and opening it later is
//! insufficient: a symlink/FIFO swap must not let an MCP input escape scope or hang the server.
use super::Result;
use std::{
    fs::File,
    io::Write,
    path::{Component, Path, PathBuf},
};

pub(super) struct Scope {
    root: PathBuf,
    #[cfg(unix)]
    root_fd: File,
}
impl Scope {
    pub(super) fn new(root: &Path) -> Result<Self> {
        #[cfg(unix)]
        let root_fd = File::from(
            rustix::fs::open(
                root,
                rustix::fs::OFlags::RDONLY
                    | rustix::fs::OFlags::DIRECTORY
                    | rustix::fs::OFlags::NOFOLLOW
                    | rustix::fs::OFlags::CLOEXEC,
                rustix::fs::Mode::empty(),
            )
            .map_err(|_| "Cannot anchor the workspace directory")?,
        );
        Ok(Self {
            root: root.to_owned(),
            #[cfg(unix)]
            root_fd,
        })
    }
    fn relative<'a>(&self, path: &'a Path) -> Result<&'a Path> {
        let rel = path
            .strip_prefix(&self.root)
            .map_err(|_| "File is outside workspace scope")?;
        if rel
            .components()
            .any(|c| !matches!(c,Component::Normal(p) if !p.to_string_lossy().starts_with('.')))
        {
            return Err("Invalid scoped file path".into());
        }
        Ok(rel)
    }
    #[cfg(unix)]
    fn directory_relative(&self, rel: &Path) -> Result<File> {
        use rustix::fs::{openat, Mode, OFlags};
        let mut dir = self
            .root_fd
            .try_clone()
            .map_err(|_| "Cannot retain workspace directory")?;
        for c in rel.components() {
            let Component::Normal(name) = c else {
                return Err("Invalid scoped directory".into());
            };
            dir = File::from(
                openat(
                    &dir,
                    name,
                    OFlags::RDONLY
                        | OFlags::DIRECTORY
                        | OFlags::NOFOLLOW
                        | OFlags::NONBLOCK
                        | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|_| "Scoped directory changed or is not a real directory")?,
            );
        }
        Ok(dir)
    }
    #[cfg(unix)]
    fn parent<'a>(&self, rel: &'a Path) -> Result<(File, &'a std::ffi::OsStr)> {
        // Both components are derived from the validated workspace-relative path.
        let name = rel.file_name().ok_or("Missing scoped filename")?;
        let dir = self.directory_relative(rel.parent().ok_or("Missing scoped parent")?)?;
        Ok((dir, name))
    }
    pub(super) fn open_read(&self, path: &Path) -> Result<File> {
        let rel = self.relative(path)?;
        if rel.as_os_str().is_empty() {
            return Err("Choose a scoped file".into());
        }
        #[cfg(unix)]
        let file = {
            use rustix::fs::{openat, Mode, OFlags};
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            #[cfg(target_os = "linux")]
            let direct = match rustix::fs::openat2(
                &self.root_fd,
                rel,
                flags,
                Mode::empty(),
                rustix::fs::ResolveFlags::BENEATH
                    | rustix::fs::ResolveFlags::NO_SYMLINKS
                    | rustix::fs::ResolveFlags::NO_MAGICLINKS,
            ) {
                Ok(fd) => Some(File::from(fd)),
                // Older kernels/seccomp may not expose openat2. The fallback still walks each
                // directory through a no-follow descriptor, never through an unchecked string.
                Err(
                    rustix::io::Errno::NOSYS | rustix::io::Errno::INVAL | rustix::io::Errno::PERM,
                ) => None,
                Err(_) => return Err("Scoped source changed or left the workspace".into()),
            };
            #[cfg(not(target_os = "linux"))]
            let direct: Option<File> = None;
            if let Some(file) = direct {
                file
            } else {
                let (dir, name) = self.parent(rel)?;
                File::from(
                    openat(&dir, name, flags, Mode::empty())
                        .map_err(|_| "Scoped source changed or is not a real file")?,
                )
            }
        };
        #[cfg(not(unix))]
        let file = {
            let before = path.canonicalize().map_err(|_| "Missing scoped file")?;
            if !before.starts_with(&self.root) || std::fs::symlink_metadata(path).is_err() {
                return Err("Scoped source left the workspace".into());
            }
            let mut opts = std::fs::OpenOptions::new();
            opts.read(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                opts.custom_flags(0x00200000);
            }
            let file = opts.open(path).map_err(|_| "Cannot open scoped file")?;
            let after = path.canonicalize().map_err(|_| "Scoped source changed")?;
            let actual = same_file::Handle::from_file(
                file.try_clone()
                    .map_err(|_| "Cannot retain file identity")?,
            )
            .map_err(|_| "Cannot verify file identity")?;
            let expected = same_file::Handle::from_path(&after)
                .map_err(|_| "Cannot verify scoped identity")?;
            if before != after || !after.starts_with(&self.root) || actual != expected {
                return Err("Scoped source changed or left the workspace".into());
            }
            file
        };
        if !file
            .metadata()
            .map_err(|_| "Cannot inspect scoped file")?
            .is_file()
        {
            return Err("Scoped source must be a regular file".into());
        }
        Ok(file)
    }
    pub(super) fn list(&self, path: &Path) -> Result<Vec<(String, bool, Option<u64>)>> {
        let rel = self.relative(path)?;
        let mut rows = Vec::new();
        #[cfg(unix)]
        {
            use rustix::fs::{statat, AtFlags, Dir, FileType};
            let dir = self.directory_relative(rel)?;
            let entries = Dir::read_from(&dir).map_err(|_| "Cannot read scoped directory")?;
            for (i, entry) in entries.enumerate() {
                if i >= 4096 {
                    return Err(
                        "Folder exceeds 4096 entries; choose a smaller workspace folder".into(),
                    );
                }
                let entry = entry.map_err(|_| "Cannot read directory entry")?;
                let Ok(name) = entry.file_name().to_str() else {
                    continue;
                };
                if name.starts_with('.') || name.len() > 240 || name.contains(['\\', '\0']) {
                    continue;
                }
                let st = statat(&dir, entry.file_name(), AtFlags::SYMLINK_NOFOLLOW)
                    .map_err(|_| "Cannot inspect directory entry")?;
                match FileType::from_raw_mode(st.st_mode) {
                    FileType::Directory => rows.push((name.to_owned(), true, None)),
                    FileType::RegularFile => {
                        rows.push((name.to_owned(), false, u64::try_from(st.st_size).ok()))
                    }
                    _ => {}
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = rel;
            let resolved = path
                .canonicalize()
                .map_err(|_| "Cannot resolve scoped directory")?;
            if !resolved.starts_with(&self.root) {
                return Err("Directory outside workspace".into());
            }
            for (i, entry) in std::fs::read_dir(resolved)
                .map_err(|_| "Cannot read scoped directory")?
                .enumerate()
            {
                if i >= 4096 {
                    return Err(
                        "Folder exceeds 4096 entries; choose a smaller workspace folder".into(),
                    );
                }
                let entry = entry.map_err(|_| "Cannot inspect directory entry")?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if name.starts_with('.') || name.len() > 240 || name.contains(['\\', '\0']) {
                    continue;
                }
                let kind = entry
                    .file_type()
                    .map_err(|_| "Cannot inspect directory entry")?;
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() {
                    rows.push((name.to_owned(), true, None));
                } else if kind.is_file() {
                    rows.push((
                        name.to_owned(),
                        false,
                        entry.metadata().ok().map(|m| m.len()),
                    ));
                }
            }
        }
        Ok(rows)
    }
    /// A complete newly-created output, published without replacing an existing path. Unix uses
    /// a descriptor-anchored sibling staging file, so a parent symlink swap cannot redirect it.
    pub(super) fn write_new(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        let rel = self.relative(path)?;
        #[cfg(unix)]
        {
            use rustix::fs::{linkat, openat, unlinkat, AtFlags, Mode, OFlags};
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let (dir, name) = self.parent(rel)?;
            for _ in 0..32 {
                let temp = format!(
                    ".picasso-output-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                );
                let fd = match openat(
                    &dir,
                    temp.as_str(),
                    OFlags::WRONLY
                        | OFlags::CREATE
                        | OFlags::EXCL
                        | OFlags::NOFOLLOW
                        | OFlags::NONBLOCK
                        | OFlags::CLOEXEC,
                    Mode::RUSR | Mode::WUSR,
                ) {
                    Ok(fd) => fd,
                    Err(rustix::io::Errno::EXIST) => continue,
                    Err(_) => return Err("Cannot create private output stage".into()),
                };
                let mut file = File::from(fd);
                let result = (|| -> Result<()> {
                    file.write_all(bytes)
                        .and_then(|_| file.sync_all())
                        .map_err(|_| "Cannot write private output stage")?;
                    let actual =
                        rustix::fs::fstat(&file).map_err(|_| "Cannot verify output stage")?;
                    let named = rustix::fs::statat(&dir, temp.as_str(), AtFlags::SYMLINK_NOFOLLOW)
                        .map_err(|_| "Output stage changed")?;
                    if actual.st_ino != named.st_ino || actual.st_dev != named.st_dev {
                        return Err("Output stage changed".into());
                    }
                    linkat(&dir, temp.as_str(), &dir, name, AtFlags::empty())
                        .map_err(|_| "Output must be a new file in the scoped folder")?;
                    Ok(())
                })();
                if let (Ok(actual), Ok(named)) = (
                    rustix::fs::fstat(&file),
                    rustix::fs::statat(&dir, temp.as_str(), AtFlags::SYMLINK_NOFOLLOW),
                ) {
                    if actual.st_ino == named.st_ino && actual.st_dev == named.st_dev {
                        let _ = unlinkat(&dir, temp.as_str(), AtFlags::empty());
                    }
                }
                return result;
            }
            Err("Cannot allocate output stage".into())
        }
        #[cfg(not(unix))]
        {
            let parent = path.parent().ok_or("Missing scoped output parent")?;
            if !parent
                .canonicalize()
                .map_err(|_| "Missing scoped output parent")?
                .starts_with(&self.root)
            {
                return Err("Output parent outside workspace".into());
            }
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|_| "Output must be new")?;
            let after = path.canonicalize().map_err(|_| "Output path changed")?;
            if !after.starts_with(&self.root) {
                return Err("Output path changed outside workspace".into());
            }
            let expected = same_file::Handle::from_path(&after)
                .map_err(|_| "Cannot verify output identity")?;
            let actual = same_file::Handle::from_file(
                file.try_clone()
                    .map_err(|_| "Cannot retain output identity")?,
            )
            .map_err(|_| "Cannot verify output identity")?;
            if expected != actual {
                return Err("Output path changed".into());
            }
            file.write_all(bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| "Cannot write scoped output".into())
        }
    }
}

/// The decoder sandbox receives a private copy of the explicitly opened regular file,
/// never a mutable workspace pathname. Linux bubblewrap cannot reliably bind parent /proc FDs.
pub(super) fn with_video_snapshot<T>(
    file: &File,
    run: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
    use std::io::{Read, Seek, SeekFrom};
    let mut input = file.try_clone().map_err(|_| "Cannot retain video handle")?;
    input
        .seek(SeekFrom::Start(0))
        .map_err(|_| "Cannot seek video")?;
    let dir = tempfile::tempdir().map_err(|_| "Cannot allocate private video snapshot")?;
    let path = dir.path().join("source.mp4");
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| "Cannot create video snapshot")?;
    let count = std::io::copy(&mut input.take(super::MAX_FILE + 1), &mut output)
        .map_err(|_| "Cannot copy scoped video")?;
    if count == 0 || count > super::MAX_FILE {
        return Err("Choose a non-empty local video at most 64 MiB".into());
    }
    output.flush().map_err(|_| "Cannot finish video snapshot")?;
    drop(output);
    run(&path)
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn symlink_parent_swap_cannot_read_or_write_outside_scope() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("picasso-scope-{}", std::process::id()));
        let workspace = root.join("workspace");
        let outside = root.join("outside");
        std::fs::create_dir_all(workspace.join("sub")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(workspace.join("sub/input.txt"), b"inside").unwrap();
        std::fs::write(outside.join("input.txt"), b"outside-secret").unwrap();
        let scope = Scope::new(&workspace.canonicalize().unwrap()).unwrap();
        let input = workspace.join("sub/input.txt");
        let output = workspace.join("sub/result.txt");
        let file = scope.open_read(&input).unwrap();
        std::fs::rename(workspace.join("sub"), workspace.join("moved")).unwrap();
        symlink(&outside, workspace.join("sub")).unwrap();
        assert!(scope.open_read(&input).is_err());
        assert!(scope.list(&workspace.join("sub")).is_err());
        assert!(scope.write_new(&output, b"outside leak").is_err());
        assert!(!outside.join("result.txt").exists());
        #[cfg(target_os = "linux")]
        assert_eq!(
            with_video_snapshot(&file, |p| std::fs::read(p).map_err(|e| e.to_string())).unwrap(),
            b"inside"
        );
        scope
            .write_new(&workspace.join("moved/result.txt"), b"new")
            .unwrap();
        assert!(scope
            .write_new(&workspace.join("moved/result.txt"), b"overwrite")
            .is_err());
        assert_eq!(
            std::fs::read(workspace.join("moved/result.txt")).unwrap(),
            b"new"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
