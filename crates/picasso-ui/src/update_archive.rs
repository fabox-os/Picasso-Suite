//! Strict, bounded release ZIP extraction and same-volume replacement. Never delegate an
//! untrusted archive's paths or special entries to tar/ditto.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
const MAX_MEMBERS: usize = 4096;
const MAX_MEMBER: u64 = 1024 * 1024 * 1024;
const MAX_EXPANDED: u64 = 4 * 1024 * 1024 * 1024;
const MAC_ROOT: &str = "Picasso Suite.app";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Platform {
    Windows,
    Mac,
}
#[derive(Clone, Debug)]
struct Member {
    index: usize,
    parts: Vec<String>,
    kind: Kind,
    size: u64,
    mode: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Symlink,
}

fn component(name: &str) -> bool {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.len() > 240
        || name.starts_with(' ')
        || name.ends_with([' ', '.'])
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+' | b' '))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}
fn path_parts(raw: &[u8], dir: bool) -> Result<Vec<String>, String> {
    let s = std::str::from_utf8(raw).map_err(|_| "Non-UTF8 release ZIP entry")?;
    let s = if dir {
        s.strip_suffix('/').unwrap_or(s)
    } else {
        s
    };
    let parts: Vec<String> = s.split('/').map(str::to_owned).collect();
    if parts.len() > 16 || s.len() > 1024 || parts.iter().any(|p| !component(p)) {
        return Err(format!("Unsafe ZIP entry path: {s}"));
    }
    Ok(parts)
}
fn key(parts: &[String]) -> String {
    parts.join("/").to_ascii_lowercase()
}
fn path(root: &Path, parts: &[String]) -> PathBuf {
    parts.iter().fold(root.to_path_buf(), |p, c| p.join(c))
}
fn plain_file(p: &Path) -> Result<std::fs::Metadata, String> {
    let m = std::fs::symlink_metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
    if !m.file_type().is_file() || reparse(&m) {
        return Err(format!("Not a regular file: {}", p.display()));
    }
    Ok(m)
}
fn plain_dir(p: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
    if !m.file_type().is_dir() || reparse(&m) {
        return Err(format!("Not a regular directory: {}", p.display()));
    }
    Ok(())
}
#[cfg(windows)]
fn reparse(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn reparse(_: &std::fs::Metadata) -> bool {
    false
}
fn allowed_windows(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "picasso-suite.exe"
            | "picasso-bridge.exe"
            | "readme.md"
            | "changelog.md"
            | "license"
            | "ffmpeg-license.txt"
            | "noto-ofl.txt"
            | "kalam-ofl.txt"
            | "sonora-license.txt"
            | "tract-notices.txt"
            | "candle-license.txt"
            | "candle-patch.md"
    ) || n.ends_with(".dll")
}
fn mac_link_path(parts: &[String]) -> bool {
    parts.len() == 4 && parts[0] == MAC_ROOT && parts[1] == "Contents" && parts[2] == "Frameworks"
}
fn metadata_member(m: &Member) -> bool {
    m.parts.first().is_some_and(|p| p == "__MACOSX")
}
fn windows_root(members: &[Member]) -> Result<Vec<String>, String> {
    let roots: Vec<_> = members
        .iter()
        .filter(|m| {
            m.kind == Kind::File
                && m.parts
                    .last()
                    .is_some_and(|p| p.eq_ignore_ascii_case("picasso-suite.exe"))
        })
        .collect();
    if roots.len() != 1 || roots[0].parts.len() > 2 {
        return Err("ZIP must contain exactly one flat Picasso Suite Windows folder".into());
    }
    let root = roots[0].parts[..roots[0].parts.len() - 1].to_vec();
    for m in members {
        if m.kind == Kind::Directory {
            if !root.is_empty() && m.parts == root {
                continue;
            }
            return Err("Windows release ZIP must be flat".into());
        }
        if m.kind != Kind::File
            || m.parts.len() != root.len() + 1
            || !m.parts.starts_with(&root)
            || !allowed_windows(m.parts.last().ok_or("Missing name")?)
        {
            return Err("Unexpected file or link in Windows release ZIP".into());
        }
    }
    let names: BTreeSet<_> = members
        .iter()
        .filter(|m| m.kind == Kind::File)
        .filter_map(|m| m.parts.last().map(|n| n.to_ascii_lowercase()))
        .collect();
    for n in [
        "picasso-suite.exe",
        "picasso-bridge.exe",
        "ffmpeg-license.txt",
    ] {
        if !names.contains(n) {
            return Err(format!("Windows release missing {n}"));
        }
    }
    for prefix in ["avcodec-", "avformat-", "avutil-", "swscale-"] {
        if !names
            .iter()
            .any(|n| n.starts_with(prefix) && n.ends_with(".dll"))
        {
            return Err(format!("Windows release missing {prefix} library"));
        }
    }
    Ok(root)
}
fn mac_root(members: &[Member]) -> Result<Vec<String>, String> {
    for m in members {
        if metadata_member(m) {
            if m.kind == Kind::Symlink {
                return Err("Unexpected link in ZIP metadata".into());
            }
            continue;
        }
        if m.parts[0] != MAC_ROOT
            || m.parts.len() > 1 && m.parts[1] != "Contents"
            || m.kind == Kind::Symlink && !mac_link_path(&m.parts)
        {
            return Err("Unexpected path or link in macOS app ZIP".into());
        }
        if m.parts.len() == 1 && m.kind != Kind::Directory {
            return Err("Expected macOS app directory".into());
        }
    }
    let names: BTreeSet<_> = members
        .iter()
        .filter(|m| m.kind == Kind::File)
        .map(|m| m.parts.join("/"))
        .collect();
    for n in [
        "Contents/MacOS/picasso-suite",
        "Contents/MacOS/picasso-bridge",
        "Contents/Info.plist",
    ] {
        if !names.contains(&format!("{MAC_ROOT}/{n}")) {
            return Err(format!("macOS release missing {n}"));
        }
    }
    Ok(vec![MAC_ROOT.into()])
}
/// Bound the central directory before asking the ZIP library to allocate/index it.
fn check_directory_budget(package: &Path) -> Result<(), String> {
    let size = super::appimage::regular(package)?.len();
    if size < 22 {
        return Err("Truncated release ZIP".into());
    }
    let tail_len = size.min(65_535 + 22) as usize;
    let mut f = File::open(package).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(size - tail_len as u64))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0; tail_len];
    f.read_exact(&mut tail).map_err(|e| e.to_string())?;
    let end = (0..=tail_len - 22)
        .rev()
        .find(|&i| {
            tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]
                && i + 22 + usize::from(u16::from_le_bytes([tail[i + 20], tail[i + 21]]))
                    == tail_len
        })
        .ok_or("Missing ZIP central directory end record")?;
    let h = &tail[end..end + 22];
    let entries = usize::from(u16::from_le_bytes([h[10], h[11]]));
    let disk_entries = usize::from(u16::from_le_bytes([h[8], h[9]]));
    let bytes = u64::from(u32::from_le_bytes(
        h[12..16].try_into().map_err(|_| "Invalid ZIP directory")?,
    ));
    let offset = u64::from(u32::from_le_bytes(
        h[16..20].try_into().map_err(|_| "Invalid ZIP offset")?,
    ));
    if h[4..8] != [0; 4]
        || entries != disk_entries
        || !(1..=MAX_MEMBERS).contains(&entries)
        || bytes == 0
        || bytes > 16 * 1024 * 1024
        || offset.checked_add(bytes) != Some(size - tail_len as u64 + end as u64)
    {
        return Err(
            "Unsupported multi-volume, oversized or malformed ZIP central directory".into(),
        );
    }
    Ok(())
}
/// Validate the entire central directory and its layout before writing any entry. Every
/// extracted data stream is read to EOF (including the ZIP reader's CRC verification),
/// bounded by declared size and total limits; links are handled only after regular files.
pub(super) fn unpack(
    package: &Path,
    staging: &Path,
    platform: Platform,
) -> Result<PathBuf, String> {
    check_directory_budget(package)?;
    let mut zip = zip::ZipArchive::new(File::open(package).map_err(|e| e.to_string())?)
        .map_err(|e| format!("Invalid release ZIP: {e}"))?;
    if zip.len() == 0 || zip.len() > MAX_MEMBERS {
        return Err("Invalid ZIP entry count".into());
    }
    let mut members = Vec::with_capacity(zip.len());
    let mut keys = BTreeMap::new();
    let mut expanded = 0u64;
    for index in 0..zip.len() {
        let f = zip.by_index(index).map_err(|e| e.to_string())?;
        if f.encrypted() {
            return Err("Encrypted release ZIP entries are unsupported".into());
        }
        let kind = if f.is_symlink() {
            Kind::Symlink
        } else if f.is_dir() {
            Kind::Directory
        } else if f.is_file() {
            Kind::File
        } else {
            return Err("Unsupported ZIP entry type".into());
        };
        let mode = f.unix_mode().unwrap_or(0);
        let ty = mode & 0o170000;
        if !matches!(
            (kind, ty),
            (Kind::File, 0 | 0o100000)
                | (Kind::Directory, 0 | 0o040000)
                | (Kind::Symlink, 0o120000)
        ) {
            return Err("Special ZIP file types are forbidden".into());
        }
        let parts = path_parts(f.name_raw(), kind == Kind::Directory)?;
        let size = f.size();
        if size > MAX_MEMBER
            || kind == Kind::Directory && size != 0
            || kind == Kind::Symlink && size > 240
        {
            return Err("Unsupported ZIP entry size".into());
        }
        expanded = expanded
            .checked_add(size)
            .filter(|n| *n <= MAX_EXPANDED)
            .ok_or("Release ZIP expands past 4 GiB")?;
        if keys.insert(key(&parts), kind).is_some() {
            return Err("Duplicate or case-colliding ZIP entry".into());
        }
        members.push(Member {
            index,
            parts,
            kind,
            size,
            mode,
        });
    }
    // A case-insensitive parent prefix must not itself be a data file or symlink. Also
    // disallow aliases for implicitly-created paths (e.g. Contents and contents).
    let mut prefixes = BTreeMap::<String, String>::new();
    for m in &members {
        for depth in 1..=m.parts.len() {
            let p = &m.parts[..depth];
            let folded = key(p);
            let original = p.join("/");
            if prefixes
                .insert(folded.clone(), original.clone())
                .is_some_and(|old| old != original)
            {
                return Err("Case-colliding ZIP path".into());
            }
            if depth < m.parts.len() && keys.get(&folded).is_some_and(|k| *k != Kind::Directory) {
                return Err("ZIP file or symlink is used as a parent".into());
            }
        }
    }
    let root = match platform {
        Platform::Windows => windows_root(&members)?,
        Platform::Mac => mac_root(&members)?,
    };
    std::fs::create_dir(staging).map_err(|e| e.to_string())?;
    for m in &members {
        if metadata_member(m) && platform == Platform::Mac || m.kind == Kind::Symlink {
            continue;
        }
        let to = path(staging, &m.parts);
        if m.kind == Kind::Directory {
            std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            continue;
        }
        std::fs::create_dir_all(to.parent().ok_or("Missing ZIP destination parent")?)
            .map_err(|e| e.to_string())?;
        let mut f = zip.by_index(m.index).map_err(|e| e.to_string())?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&to)
            .map_err(|e| e.to_string())?;
        let n = std::io::copy(&mut f.by_ref().take(m.size + 1), &mut output)
            .map_err(|e| format!("Invalid ZIP stream: {e}"))?;
        if n != m.size {
            return Err("ZIP member size mismatch".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let executable = m.mode & 0o111 != 0
                || platform == Platform::Mac && m.parts.get(2).is_some_and(|p| p == "MacOS");
            output
                .set_permissions(std::fs::Permissions::from_mode(if executable {
                    0o755
                } else {
                    0o644
                }))
                .map_err(|e| e.to_string())?;
        }
        output.sync_all().map_err(|e| e.to_string())?;
    }
    for m in members.iter().filter(|m| m.kind == Kind::Symlink) {
        // A macOS bundled dylib may use a same-folder alias. No absolute path, parent
        // traversal, directory symlink, link chain, or child entry underneath a link.
        if platform != Platform::Mac || !mac_link_path(&m.parts) {
            return Err("Unsupported ZIP link".into());
        }
        let mut f = zip.by_index(m.index).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        f.by_ref()
            .take(m.size + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 != m.size {
            return Err("Invalid ZIP link length".into());
        }
        let name = std::str::from_utf8(&bytes).map_err(|_| "Non-UTF8 ZIP link")?;
        if !component(name) {
            return Err("Unsafe macOS framework link target".into());
        }
        let mut target = m.parts[..m.parts.len() - 1].to_vec();
        target.push(name.to_owned());
        if keys.get(&key(&target)) != Some(&Kind::File)
            || !members
                .iter()
                .any(|p| p.kind == Kind::File && p.parts == target)
        {
            return Err("Mac framework link must target a regular bundled file".into());
        }
        let to = path(staging, &m.parts);
        plain_file(&path(staging, &target))?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(name, to).map_err(|e| e.to_string())?;
        #[cfg(not(unix))]
        return Err("macOS symlinks can only be installed on Unix".into());
    }
    let root = path(staging, &root);
    match platform {
        Platform::Windows => validate_windows(&root)?,
        Platform::Mac => validate_mac(&root)?,
    };
    Ok(root)
}
fn pe(p: &Path) -> Result<(), String> {
    let size = plain_file(p)?.len();
    let mut f = File::open(p).map_err(|e| e.to_string())?;
    let mut h = [0; 64];
    f.read_exact(&mut h)
        .map_err(|_| "Truncated Windows PE file")?;
    let offset = u64::from(u32::from_le_bytes(
        h[60..64].try_into().map_err(|_| "Invalid PE header")?,
    ));
    if &h[..2] != b"MZ" || offset < 64 || offset > 1024 * 1024 || offset + 24 > size {
        return Err("Invalid Windows PE header".into());
    }
    f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut pe = [0; 24];
    f.read_exact(&mut pe)
        .map_err(|_| "Truncated Windows PE header")?;
    if &pe[..4] != b"PE\0\0" || u16::from_le_bytes([pe[4], pe[5]]) != 0x8664 {
        return Err("Release requires x86-64 Windows PE binaries".into());
    }
    Ok(())
}
fn validate_windows(dir: &Path) -> Result<(), String> {
    plain_dir(dir)?;
    for item in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let name = item.file_name();
        let n = name.to_str().ok_or("Non-UTF8 release name")?;
        if !allowed_windows(n) {
            return Err("Unexpected Windows release entry".into());
        }
        plain_file(&item.path())?;
        if n.to_ascii_lowercase().ends_with(".exe") || n.to_ascii_lowercase().ends_with(".dll") {
            pe(&item.path())?;
        }
    }
    Ok(())
}
fn macho(p: &Path) -> Result<(), String> {
    let size = plain_file(p)?.len();
    let mut f = File::open(p).map_err(|e| e.to_string())?;
    let mut h = [0; 32];
    f.read_exact(&mut h)
        .map_err(|_| "Truncated macOS executable")?;
    let arch = match std::env::consts::ARCH {
        "aarch64" => 0x0100000cu32,
        "x86_64" => 0x01000007u32,
        _ => return Err("Unsupported macOS target architecture".into()),
    };
    let thin = |h: &[u8]| {
        h[..4] == [0xcf, 0xfa, 0xed, 0xfe] && u32::from_le_bytes([h[4], h[5], h[6], h[7]]) == arch
    };
    if thin(&h) {
        return Ok(());
    }
    let magic = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
    let count = u32::from_be_bytes([h[4], h[5], h[6], h[7]]);
    if !matches!(magic, 0xcafebabe | 0xcafebabf) || !(1..=16).contains(&count) {
        return Err("Invalid or incompatible macOS binary".into());
    }
    let stride = if magic == 0xcafebabf { 32 } else { 20 };
    f.seek(SeekFrom::Start(8)).map_err(|e| e.to_string())?;
    let mut table = vec![0; stride * count as usize];
    f.read_exact(&mut table)
        .map_err(|_| "Truncated universal Mach-O table")?;
    for entry in table.chunks_exact(stride) {
        let cpu = u32::from_be_bytes(entry[..4].try_into().map_err(|_| "Invalid Mach-O table")?);
        let (offset, len) = if stride == 32 {
            (
                u64::from_be_bytes(
                    entry[8..16]
                        .try_into()
                        .map_err(|_| "Invalid Mach-O offset")?,
                ),
                u64::from_be_bytes(
                    entry[16..24]
                        .try_into()
                        .map_err(|_| "Invalid Mach-O size")?,
                ),
            )
        } else {
            (
                u64::from(u32::from_be_bytes(
                    entry[8..12]
                        .try_into()
                        .map_err(|_| "Invalid Mach-O offset")?,
                )),
                u64::from(u32::from_be_bytes(
                    entry[12..16]
                        .try_into()
                        .map_err(|_| "Invalid Mach-O size")?,
                )),
            )
        };
        if len < 32
            || offset < 8 + stride as u64 * count as u64
            || offset.checked_add(len).is_none_or(|end| end > size)
        {
            return Err("Invalid universal Mach-O slice".into());
        }
        if cpu == arch {
            f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
            f.read_exact(&mut h)
                .map_err(|_| "Truncated native Mach-O slice")?;
            return if thin(&h) {
                Ok(())
            } else {
                Err("Invalid native Mach-O slice".into())
            };
        }
    }
    Err("Universal package has no native architecture".into())
}
fn validate_mac(app: &Path) -> Result<(), String> {
    plain_dir(app)?;
    plain_dir(&app.join("Contents"))?;
    plain_dir(&app.join("Contents/MacOS"))?;
    macho(&app.join("Contents/MacOS/picasso-suite"))?;
    macho(&app.join("Contents/MacOS/picasso-bridge"))?;
    let plist = app.join("Contents/Info.plist");
    if plain_file(&plist)?.len() > 1024 * 1024 {
        return Err("Invalid app Info.plist size".into());
    }
    let text = std::fs::read_to_string(plist).map_err(|e| e.to_string())?;
    if !text.contains("CFBundleIdentifier")
        || !text.contains("io.github.fabox-os.PicassoSuite")
        || !text.contains("CFBundleExecutable")
        || !text.contains(">picasso-suite<")
    {
        return Err("macOS archive is not the Picasso Suite app".into());
    }
    Ok(())
}
fn backup_name(target: &Path) -> Result<PathBuf, String> {
    let mut n = target.as_os_str().to_os_string();
    n.push(".old");
    let first = PathBuf::from(n);
    match std::fs::symlink_metadata(&first) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(first),
        Ok(_) => {
            let mut n = first.into_os_string();
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_nanos());
            n.push(format!("-{}-{stamp:x}", std::process::id()));
            let p = PathBuf::from(n);
            if std::fs::symlink_metadata(&p).is_ok() {
                return Err("Previous version backup already exists".into());
            }
            Ok(p)
        }
        Err(e) => Err(e.to_string()),
    }
}
fn lock_install(path: &Path) -> Result<File, String> {
    let f = match OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            plain_file(path)?;
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .map_err(|e| e.to_string())?
        }
        Err(e) => return Err(e.to_string()),
    };
    f.try_lock()
        .map_err(|e| format!("Another update is using this installation: {e}"))?;
    Ok(f)
}
struct Applied {
    target: PathBuf,
    backup: Option<PathBuf>,
    installed: bool,
}
fn undo(done: &[Applied]) -> String {
    let mut failed = Vec::new();
    for item in done.iter().rev() {
        if item.installed && std::fs::remove_file(&item.target).is_err() {
            failed.push(item.target.display().to_string());
            continue;
        }
        if let Some(old) = &item.backup {
            if std::fs::symlink_metadata(&item.target).is_ok()
                || std::fs::rename(old, &item.target).is_err()
            {
                failed.push(format!(
                    "{} (backup: {})",
                    item.target.display(),
                    old.display()
                ));
            }
        }
    }
    if failed.is_empty() {
        "Previous installation restored.".into()
    } else {
        format!(
            "Rollback incomplete; retain these backups and recover manually: {}",
            failed.join(", ")
        )
    }
}
fn replace_windows_with(
    source: &Path,
    dir: &Path,
    mut install: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    plain_dir(dir)?;
    plain_dir(source)?;
    pe(&dir.join("picasso-suite.exe"))?;
    plain_file(&dir.join("FFMPEG-LICENSE.txt"))?;
    let _lock = lock_install(&dir.join(".picasso-update.lock"))?;
    let mut plan = Vec::new();
    for e in std::fs::read_dir(source).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        let from = e.path();
        plain_file(&from)?;
        let name = e.file_name();
        if !allowed_windows(name.to_str().ok_or("Invalid release path")?) {
            return Err("Unexpected release file".into());
        }
        let to = dir.join(name);
        let backup = match std::fs::symlink_metadata(&to) {
            Ok(_) => {
                plain_file(&to)?;
                Some(backup_name(&to)?)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        plan.push((from, to, backup));
    }
    // All destinations checked before first mutation; main executable committed last.
    plan.sort_by_key(|(_, to, _)| {
        to.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("picasso-suite.exe"))
    });
    let mut done = Vec::new();
    for (from, to, backup) in plan {
        if let Some(old) = &backup {
            if std::fs::symlink_metadata(old).is_ok() {
                return Err(format!(
                    "Backup path appeared during update. {}",
                    undo(&done)
                ));
            }
            if let Err(e) = std::fs::rename(&to, old) {
                return Err(format!(
                    "Cannot preserve {}: {e}. {}",
                    to.display(),
                    undo(&done)
                ));
            }
        }
        done.push(Applied {
            target: to.clone(),
            backup,
            installed: false,
        });
        if std::fs::symlink_metadata(&to).is_ok() {
            return Err(format!(
                "Destination appeared during update. {}",
                undo(&done)
            ));
        }
        if let Err(e) = install(&from, &to) {
            return Err(format!(
                "Cannot install {}: {e}. {}",
                to.display(),
                undo(&done)
            ));
        }
        if let Some(last) = done.last_mut() {
            last.installed = true;
        }
    }
    Ok(())
}
pub(super) fn replace_windows(source: &Path, dir: &Path) -> Result<(), String> {
    replace_windows_with(source, dir, |a, b| std::fs::rename(a, b))
}
fn replace_mac_with(
    source: &Path,
    app: &Path,
    install: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<PathBuf, String> {
    plain_dir(app)?;
    plain_dir(source)?;
    plain_dir(&app.join("Contents"))?;
    plain_dir(&app.join("Contents/MacOS"))?;
    macho(&app.join("Contents/MacOS/picasso-suite"))?;
    let parent = app.parent().ok_or("Missing app parent")?;
    let _lock = lock_install(&parent.join(".picasso-mac-update.lock"))?;
    let backup = backup_name(app)?;
    std::fs::rename(app, &backup).map_err(|e| format!("Cannot preserve the previous app: {e}"))?;
    if let Err(e) = install(source, app) {
        if std::fs::symlink_metadata(app).is_err() && std::fs::rename(&backup, app).is_ok() {
            return Err(format!("Cannot install app: {e}. Previous app restored."));
        }
        return Err(format!(
            "Cannot install app: {e}. Reopen backup at {}",
            backup.display()
        ));
    }
    Ok(backup)
}
pub(super) fn replace_mac(source: &Path, app: &Path) -> Result<PathBuf, String> {
    replace_mac_with(source, app, |a, b| std::fs::rename(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    /// What the `release` workflow zips for Windows: an update must accept all of it.
    #[test]
    fn every_file_of_the_windows_release_zip_is_accepted() {
        for name in [
            "picasso-suite.exe", "picasso-bridge.exe", "README.md", "CHANGELOG.md", "LICENSE",
            "avcodec-61.dll", "FFMPEG-LICENSE.txt", "NOTO-OFL.txt", "Kalam-OFL.txt",
            "SONORA-LICENSE.txt", "TRACT-NOTICES.txt", "CANDLE-LICENSE.txt", "CANDLE-PATCH.md",
        ] {
            assert!(super::allowed_windows(name), "{name}");
        }
    }

    fn dir(tag: &str) -> PathBuf {
        super::super::work_dir(tag).unwrap()
    }
    fn pe_bytes(marker: u8) -> Vec<u8> {
        let mut b = vec![0; 128];
        b[..2].copy_from_slice(b"MZ");
        b[60..64].copy_from_slice(&64u32.to_le_bytes());
        b[64..68].copy_from_slice(b"PE\0\0");
        b[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        b[127] = marker;
        b
    }
    fn mach_bytes(marker: u8) -> Vec<u8> {
        let mut b = vec![0; 64];
        b[..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]);
        let cpu = if std::env::consts::ARCH == "aarch64" {
            0x0100000cu32
        } else {
            0x01000007u32
        };
        b[4..8].copy_from_slice(&cpu.to_le_bytes());
        b[63] = marker;
        b
    }
    fn plist() -> &'static [u8] {
        b"<plist><dict><key>CFBundleIdentifier</key><string>io.github.fabox-os.PicassoSuite</string><key>CFBundleExecutable</key><string>picasso-suite</string></dict></plist>"
    }
    fn add_win(w: &mut zip::ZipWriter<File>) {
        for n in [
            "picasso-suite.exe",
            "picasso-bridge.exe",
            "avcodec-61.dll",
            "avformat-61.dll",
            "avutil-59.dll",
            "swscale-8.dll",
            "FFMPEG-LICENSE.txt",
            "README.md",
        ] {
            w.start_file(
                format!("release/{n}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            if n.ends_with(".dll") || n.ends_with(".exe") {
                w.write_all(&pe_bytes(2)).unwrap();
            } else {
                w.write_all(b"new").unwrap();
            }
        }
    }
    fn add_mac(w: &mut zip::ZipWriter<File>) {
        for n in [
            "Contents/MacOS/picasso-suite",
            "Contents/MacOS/picasso-bridge",
            "Contents/Frameworks/libsample.1.dylib",
            "Contents/Info.plist",
        ] {
            w.start_file(
                format!("{MAC_ROOT}/{n}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            if n.ends_with(".plist") {
                w.write_all(plist()).unwrap();
            } else {
                w.write_all(&mach_bytes(2)).unwrap();
            }
        }
    }
    fn old_win(p: &Path) {
        std::fs::create_dir(p).unwrap();
        for n in [
            "picasso-suite.exe",
            "picasso-bridge.exe",
            "avcodec-61.dll",
            "avformat-61.dll",
            "avutil-59.dll",
            "swscale-8.dll",
            "FFMPEG-LICENSE.txt",
            "README.md",
        ] {
            std::fs::write(
                p.join(n),
                if n.ends_with(".exe") || n.ends_with(".dll") {
                    pe_bytes(1)
                } else {
                    b"old".to_vec()
                },
            )
            .unwrap();
        }
    }
    fn old_mac(p: &Path) {
        std::fs::create_dir_all(p.join("Contents/MacOS")).unwrap();
        std::fs::write(p.join("Contents/MacOS/picasso-suite"), mach_bytes(1)).unwrap();
        std::fs::write(p.join("Contents/MacOS/picasso-bridge"), mach_bytes(1)).unwrap();
        std::fs::write(p.join("Contents/Info.plist"), plist()).unwrap();
    }
    #[test]
    fn oversized_central_directory_rejected_before_zip_parser() {
        let root = dir("zip-directory-budget");
        let zip = root.join("release.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip).unwrap());
        add_win(&mut writer);
        writer.finish().unwrap();
        assert!(check_directory_budget(&zip).is_ok());
        let mut bytes = std::fs::read(&zip).unwrap();
        let e = bytes.len() - 22;
        bytes[e + 8..e + 12].fill(0xff);
        std::fs::write(&zip, &bytes).unwrap();
        assert!(check_directory_budget(&zip).is_err());
        assert!(unpack(&zip, &root.join("stage"), Platform::Windows).is_err());
        assert!(!root.join("stage").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn malicious_zip_paths_collisions_and_unknown_payloads_refused_before_extraction() {
        let root = dir("zip-path-audit");
        for (i, name) in [
            "../escaped",
            "/tmp/escaped",
            "release/../escaped",
            "release\\escaped",
            "release/C:evil",
            "release/CON.dll",
            "release/foo.dll/child",
            "release/README.MD",
            "release/evil.exe",
            "release/../README.md",
            "release/foo.dll.",
            "release//bad.dll",
        ]
        .into_iter()
        .enumerate()
        {
            let zip = root.join(format!("{i}.zip"));
            let mut w = zip::ZipWriter::new(File::create(&zip).unwrap());
            add_win(&mut w);
            w.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(b"bad").unwrap();
            w.finish().unwrap();
            let stage = root.join(format!("stage{i}"));
            assert!(unpack(&zip, &stage, Platform::Windows).is_err(), "{name}");
            assert!(!stage.exists(), "{name}");
        }
        let zip = root.join("symlink.zip");
        let mut w = zip::ZipWriter::new(File::create(&zip).unwrap());
        add_win(&mut w);
        w.add_symlink(
            "release/foo.dll",
            "../outside",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        w.finish().unwrap();
        assert!(unpack(&zip, &root.join("links"), Platform::Windows).is_err());
        assert!(!root.join("outside").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn windows_transaction_restores_files_on_mid_install_failure_and_keeps_backups() {
        let root = dir("windows-rollback-audit");
        let zip = root.join("release.zip");
        let mut w = zip::ZipWriter::new(File::create(&zip).unwrap());
        add_win(&mut w);
        w.finish().unwrap();
        let target = root.join("installed");
        old_win(&target);
        std::fs::write(target.join("unrelated.old"), b"private").unwrap();
        std::fs::write(target.join("README.md.old"), b"previous backup").unwrap();
        let source = unpack(&zip, &root.join("stage"), Platform::Windows).unwrap();
        let mut n = 0;
        let err = replace_windows_with(&source, &target, |a, b| {
            n += 1;
            if n == 3 {
                Err(std::io::Error::other("simulated rename refusal"))
            } else {
                std::fs::rename(a, b)
            }
        })
        .unwrap_err();
        assert!(err.contains("Previous installation restored"));
        assert_eq!(
            std::fs::read(target.join("picasso-suite.exe")).unwrap(),
            pe_bytes(1)
        );
        assert_eq!(
            std::fs::read(target.join("avcodec-61.dll")).unwrap(),
            pe_bytes(1)
        );
        assert_eq!(std::fs::read(target.join("README.md")).unwrap(), b"old");
        assert_eq!(
            std::fs::read(target.join("README.md.old")).unwrap(),
            b"previous backup"
        );
        assert_eq!(
            std::fs::read(target.join("unrelated.old")).unwrap(),
            b"private"
        );
        let source = unpack(&zip, &root.join("stage2"), Platform::Windows).unwrap();
        replace_windows(&source, &target).unwrap();
        assert_eq!(
            std::fs::read(target.join("picasso-suite.exe")).unwrap(),
            pe_bytes(2)
        );
        assert_eq!(
            std::fs::read(target.join("picasso-suite.exe.old")).unwrap(),
            pe_bytes(1)
        );
        assert_eq!(
            std::fs::read(target.join("README.md.old")).unwrap(),
            b"previous backup"
        );
        assert_eq!(
            std::fs::read(target.join("unrelated.old")).unwrap(),
            b"private"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn mac_archive_only_allows_contained_regular_framework_alias_and_rolls_back() {
        let root = dir("mac-rollback-audit");
        let zip = root.join("release.zip");
        let mut w = zip::ZipWriter::new(File::create(&zip).unwrap());
        add_mac(&mut w);
        w.add_symlink(
            format!("{MAC_ROOT}/Contents/Frameworks/libsample.dylib"),
            "libsample.1.dylib",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        w.finish().unwrap();
        let source = unpack(&zip, &root.join("stage"), Platform::Mac).unwrap();
        assert_eq!(
            std::fs::read_link(source.join("Contents/Frameworks/libsample.dylib")).unwrap(),
            Path::new("libsample.1.dylib")
        );
        let target = root.join("installed.app");
        old_mac(&target);
        let err = replace_mac_with(&source, &target, |_, _| {
            Err(std::io::Error::other("rename refused"))
        })
        .unwrap_err();
        assert!(err.contains("Previous app restored"));
        assert_eq!(
            std::fs::read(target.join("Contents/MacOS/picasso-suite")).unwrap(),
            mach_bytes(1)
        );
        let backup = replace_mac(&source, &target).unwrap();
        assert_eq!(
            std::fs::read(backup.join("Contents/MacOS/picasso-suite")).unwrap(),
            mach_bytes(1)
        );
        assert_eq!(
            std::fs::read(target.join("Contents/MacOS/picasso-suite")).unwrap(),
            mach_bytes(2)
        );
        for (i, link) in ["../MacOS/picasso-suite", "/tmp/evil", "missing.dylib"]
            .into_iter()
            .enumerate()
        {
            let zip = root.join(format!("bad{i}.zip"));
            let mut w = zip::ZipWriter::new(File::create(&zip).unwrap());
            add_mac(&mut w);
            w.add_symlink(
                format!("{MAC_ROOT}/Contents/Frameworks/alias.dylib"),
                link,
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.finish().unwrap();
            assert!(unpack(&zip, &root.join(format!("bad-stage{i}")), Platform::Mac).is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn windows_destination_symlink_and_lock_refuse_without_following() {
        let root = dir("windows-lock-audit");
        let zip = root.join("release.zip");
        let mut w = zip::ZipWriter::new(File::create(&zip).unwrap());
        add_win(&mut w);
        w.finish().unwrap();
        let target = root.join("installed");
        old_win(&target);
        let private = root.join("private");
        std::fs::write(&private, b"keep").unwrap();
        std::fs::remove_file(target.join("README.md")).unwrap();
        std::os::unix::fs::symlink(&private, target.join("README.md")).unwrap();
        let source = unpack(&zip, &root.join("stage"), Platform::Windows).unwrap();
        assert!(replace_windows(&source, &target).is_err());
        assert_eq!(std::fs::read(&private).unwrap(), b"keep");
        std::fs::remove_file(target.join("README.md")).unwrap();
        std::fs::write(target.join("README.md"), b"old").unwrap();
        let lock = lock_install(&target.join(".picasso-update.lock")).unwrap();
        assert!(replace_windows(&source, &target).is_err());
        drop(lock);
        assert_eq!(
            std::fs::read(target.join("picasso-suite.exe")).unwrap(),
            pe_bytes(1)
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
