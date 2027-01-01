//! Native AppImage update validation and replacement. No package is executed to validate it.
//! The existing image stays in place until the new, fsynced image can be atomically renamed.
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const MAX_PACKAGE: u64 = 2 * 1024 * 1024 * 1024;
pub(super) fn regular(path: &Path) -> Result<std::fs::Metadata, String> {
    let metadata =
        std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.file_type().is_file() || metadata.len() == 0 || metadata.len() > MAX_PACKAGE {
        return Err(
            "Choose a non-empty regular release package (up to 2 GiB), not a directory or link"
                .into(),
        );
    }
    Ok(metadata)
}
fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes([
        b[i],
        b[i + 1],
        b[i + 2],
        b[i + 3],
        b[i + 4],
        b[i + 5],
        b[i + 6],
        b[i + 7],
    ])
}

/// Check the native Type 2 AppImage ELF envelope and SquashFS extent, without running it.
/// Cryptographic authentication is a separate concern: online asset digests are checked upstream.
pub(super) fn validate(path: &Path) -> Result<(), String> {
    let expected = match std::env::consts::ARCH {
        "x86_64" => 62,
        "aarch64" => 183,
        _ => return Err("No native AppImage build for this architecture".into()),
    };
    let size = regular(path)?.len();
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut header = [0u8; 64];
    f.read_exact(&mut header)
        .map_err(|_| "Truncated AppImage ELF header")?;
    if &header[..7] != b"\x7fELF\x02\x01\x01"
        || &header[8..11] != b"AI\x02"
        || !matches!(u16_at(&header, 16), 2 | 3)
        || u16_at(&header, 18) != expected
        || u16_at(&header, 52) != 64
    {
        return Err("Not a native 64-bit Type 2 AppImage for this computer".into());
    }
    let table = u64_at(&header, 40);
    let stride = u64::from(u16_at(&header, 58));
    let count = u64::from(u16_at(&header, 60));
    let offset = table
        .checked_add(
            stride
                .checked_mul(count)
                .ok_or("Invalid ELF section table")?,
        )
        .filter(|o| {
            table >= 64
                && stride == 64
                && count > 0
                && o.checked_add(96).is_some_and(|end| end <= size)
        })
        .ok_or("Truncated or invalid AppImage runtime section table")?;
    f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut superblock = [0u8; 96];
    f.read_exact(&mut superblock)
        .map_err(|_| "Truncated SquashFS header")?;
    let block_size = u32_at(&superblock, 12);
    let extent = u64_at(&superblock, 40);
    if &superblock[..4] != b"hsqs"
        || u32_at(&superblock, 4) == 0
        || !matches!(u16_at(&superblock, 28), 4)
        || u16_at(&superblock, 30) != 0
        || !(4096..=1_048_576).contains(&block_size)
        || !block_size.is_power_of_two()
        || u16_at(&superblock, 22) != block_size.ilog2() as u16
        || !(1..=6).contains(&u16_at(&superblock, 20))
        || extent < 96
        || offset.checked_add(extent).is_none_or(|end| end > size)
    {
        return Err("Invalid or truncated AppImage SquashFS payload".into());
    }
    Ok(())
}
fn backup_path(target: &Path) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |t| t.as_nanos());
    let mut name = target.as_os_str().to_os_string();
    name.push(format!(".previous-{}-{nonce:x}", std::process::id()));
    PathBuf::from(name)
}
#[cfg(unix)]
fn sync_parent(path: &Path) -> Result<(), String> {
    File::open(path.parent().ok_or("Missing destination parent")?)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())
}
#[cfg(not(unix))]
fn sync_parent(_path: &Path) -> Result<(), String> {
    Ok(())
}

/// Create a no-clobber backup of the locked original. A hard link is instantaneous on Linux;
/// removable filesystems that lack hard links fall back to a safe exclusive file copy.
fn preserve_original(target: &Path, source: &File, backup: &Path) -> Result<(), String> {
    if std::fs::hard_link(target, backup).is_ok() {
        return Ok(());
    }
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(backup)
        .map_err(|e| format!("Cannot preserve the previous AppImage: {e}"))?;
    let copied = (|| {
        let mut input = source.try_clone()?;
        input.seek(SeekFrom::Start(0))?;
        std::io::copy(&mut input, &mut output)?;
        std::fs::set_permissions(backup, source.metadata()?.permissions())?;
        output.sync_all()
    })();
    if let Err(e) = copied {
        drop(output);
        let _ = std::fs::remove_file(backup);
        return Err(format!("Cannot preserve the previous AppImage: {e}"));
    }
    Ok(())
}

/// Replace one local AppImage only after validating the stage, keeping a recoverable old file.
/// On an error before the atomic rename, the installed target is unchanged. The caller owns stage.
pub(super) fn replace(new: &Path, target: &Path) -> Result<PathBuf, String> {
    validate(new)?;
    validate(target).map_err(|e| format!("Existing target is not a native AppImage: {e}"))?;
    let original =
        File::open(target).map_err(|e| format!("Cannot open the previous AppImage: {e}"))?;
    original
        .try_lock()
        .map_err(|e| format!("The AppImage is already being updated ({e})"))?;
    // Verify that the exact file we opened is still the target before preserving it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let a = original.metadata().map_err(|e| e.to_string())?;
        let b = regular(target)?;
        if a.ino() != b.ino() || a.dev() != b.dev() {
            return Err("The AppImage changed during update; try again".into());
        }
    }
    let stage = OpenOptions::new()
        .read(true)
        .write(true)
        .open(new)
        .map_err(|e| format!("Cannot write staged AppImage: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        stage
            .set_permissions(std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    stage
        .sync_all()
        .map_err(|e| format!("Cannot flush staged AppImage: {e}"))?;
    drop(stage);
    let backup = backup_path(target);
    preserve_original(target, &original, &backup)?;
    // No target rename has occurred yet: failure here keeps the old executable intact.
    if let Err(e) = sync_parent(target) {
        let _ = std::fs::remove_file(&backup);
        return Err(format!("Cannot flush previous-version backup: {e}"));
    }
    if let Err(e) = std::fs::rename(new, target) {
        let _ = std::fs::remove_file(&backup);
        return Err(format!(
            "Cannot replace AppImage; previous version is unchanged: {e}"
        ));
    }
    // Rename is the commit boundary. Keep a recoverable backup even if post-commit directory
    // fsync fails (e.g. unusual removable media). Do not report a false rollback.
    if let Err(e) = sync_parent(target) {
        tracing::warn!(
            "AppImage replaced, but directory flush failed: {e}; backup at {}",
            backup.display()
        );
    }
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Vec<u8> {
        let mut bytes = vec![0; 64 + 64 + 128];
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        bytes[8..11].copy_from_slice(b"AI\x02");
        bytes[16..18].copy_from_slice(&3u16.to_le_bytes());
        let arch = if std::env::consts::ARCH == "aarch64" {
            183u16
        } else {
            62u16
        };
        bytes[18..20].copy_from_slice(&arch.to_le_bytes());
        bytes[40..48].copy_from_slice(&64u64.to_le_bytes());
        bytes[52..54].copy_from_slice(&64u16.to_le_bytes());
        bytes[58..60].copy_from_slice(&64u16.to_le_bytes());
        bytes[60..62].copy_from_slice(&1u16.to_le_bytes());
        let b = &mut bytes[128..];
        b[..4].copy_from_slice(b"hsqs");
        b[4..8].copy_from_slice(&1u32.to_le_bytes());
        b[12..16].copy_from_slice(&4096u32.to_le_bytes());
        b[20..22].copy_from_slice(&6u16.to_le_bytes());
        b[22..24].copy_from_slice(&12u16.to_le_bytes());
        b[28..30].copy_from_slice(&4u16.to_le_bytes());
        b[40..48].copy_from_slice(&128u64.to_le_bytes());
        bytes
    }
    #[test]
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    fn bad_candidate_cannot_overwrite_and_success_keeps_previous() {
        let dir = super::super::work_dir("appimage-transaction-test").unwrap();
        let target = dir.join("old.AppImage");
        let stage = dir.join("new.AppImage");
        let previous = fixture();
        let mut candidate = fixture();
        candidate[255] = 11;
        std::fs::write(&target, &previous).unwrap();
        std::fs::write(&stage, &candidate[..210]).unwrap();
        assert!(replace(&stage, &target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), previous);
        std::fs::write(&stage, &candidate).unwrap();
        let lock = File::open(&target).unwrap();
        lock.try_lock().unwrap();
        assert!(replace(&stage, &target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), previous);
        drop(lock);
        let backup = replace(&stage, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), candidate);
        assert_eq!(std::fs::read(&backup).unwrap(), previous);
        assert!(!stage.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    fn wrong_arch_and_symlinks_are_rejected() {
        let dir = super::super::work_dir("appimage-invalid-test").unwrap();
        let path = dir.join("candidate.AppImage");
        let mut bytes = fixture();
        bytes[18..20].copy_from_slice(&123u16.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        assert!(validate(&path).is_err());
        std::fs::write(&path, fixture()).unwrap();
        let alias = dir.join("alias.AppImage");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        assert!(validate(&alias).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
