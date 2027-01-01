//! Single-file portable project archive. ZIP64 stored media streams (no whole-media buffering),
//! ordinary deflated ZIP entries also accepted on restore. The archive is not edited in-place.

use super::{RestoredArchive, unique_name};
use crate::app::StudioApp;
use crate::platform::{Inbox, Incoming};
use egui::Context;
use picasso_core::{Command, MediaSource, Project};
use std::collections::{BTreeMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use zip::write::SimpleFileOptions;

const MAX_MEDIA: usize = 100_000;
const MAX_PROJECT: u64 = 256 * 1024 * 1024;
const MAX_MANIFEST: u64 = 4 * 1024 * 1024;
const MAX_CENTRAL: u64 = 64 * 1024 * 1024;
// Real long-form multicamera archives may contain multiple TB. Bound total expansion nonetheless.
const MAX_DATA: u64 = 8 * 1024 * 1024 * 1024 * 1024;
// Stored media supports the original multi-TB profile; compressed third-party entries
// must not cheaply expand to multi-TB output.
const MAX_DEFLATED_DATA: u64 = 64 * 1024 * 1024 * 1024;
const PROJECT: &str = "project.picasso";
const MANIFEST: &str = "archive-media.json";

fn path_of(source: &MediaSource) -> Option<&str> {
    match source {
        MediaSource::Image { path } | MediaSource::Video { path } | MediaSource::Audio { path } => {
            Some(path)
        }
        _ => None,
    }
}
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct CopyItem {
    source: PathBuf,
    name: String,
    size: u64,
}
pub(super) struct ZipPlan {
    project: Vec<u8>,
    manifest: Vec<u8>,
    media: Vec<CopyItem>,
    pub(super) missing: Vec<String>,
}

impl ZipPlan {
    pub(super) fn from_app(app: &StudioApp) -> Result<Self, String> {
        let mut project = app.project().clone();
        let mut names = BTreeMap::new();
        let mut used = HashSet::new();
        let mut media = Vec::new();
        let mut missing = Vec::new();
        let mut facts = Vec::new();
        let mut total = 0u64;
        // Unlike a timeline-only backup, a portable project includes uncut pool media too.
        for item in &app.project().media {
            let Some(path) = path_of(&item.source) else {
                continue;
            };
            if names.len() >= MAX_MEDIA {
                return Err("Too many archive media references".into());
            }
            if (picasso_decode::refuse_path(path).is_none()
                && std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
                && picasso_decode::is_imf_cpl(Path::new(path)))
                || (matches!(
                    &item.source,
                    MediaSource::Video { .. } | MediaSource::Audio { .. }
                ) && path.to_ascii_lowercase().ends_with(".xml"))
            {
                return Err("IMF composition media needs the complete CPL/ASSETMAP/MXF package. Render a standalone file before creating a portable archive.".into());
            }
            let src = PathBuf::from(path);
            let basename = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("media-{}", item.id.0));
            // Prefix with its ID so that truncating long file names cannot introduce collisions.
            let path_name = Path::new(&basename);
            let extension = path_name
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| e.len() <= 16)
                .map(|e| format!(".{e}"))
                .unwrap_or_default();
            let stem = path_name
                .file_stem()
                .and_then(|e| e.to_str())
                .unwrap_or("media");
            let mut basename = String::new();
            for c in stem.chars() {
                if basename.len() + c.len_utf8() > 180 {
                    break;
                }
                basename.push(c);
            }
            let name = unique_name(&format!("{}-{basename}{extension}", item.id.0), &mut used);
            let member = format!("media/{name}");
            names.insert(item.id.0, name.clone());
            Command::RelinkMedia {
                media: item.id,
                path: member.clone(),
            }
            .apply(&mut project)
            .map_err(error)?;
            if let Some(fact) = app.media_facts.get(&item.id) {
                let mut fact = fact.clone();
                fact.path = member;
                facts.push(fact);
            }
            if picasso_decode::refuse_path(path).is_some() {
                missing.push(item.name.clone());
                continue;
            }
            match std::fs::symlink_metadata(&src) {
                Ok(meta) if meta.file_type().is_file() => {
                    total = total
                        .checked_add(meta.len())
                        .filter(|v| *v <= MAX_DATA)
                        .ok_or("Archive data exceeds 8 TiB")?;
                    media.push(CopyItem {
                        source: src,
                        name,
                        size: meta.len(),
                    });
                }
                Ok(_) => {
                    return Err(format!(
                        "{} is a link or not a regular file; relink it before archiving",
                        src.display()
                    ));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => missing.push(item.name.clone()),
                Err(e) => return Err(format!("{}: {e}", src.display())),
            }
        }
        facts.sort_by_key(|f| f.media);
        let project = crate::projectfile::encode(&project.to_json().map_err(error)?, &facts)?;
        let manifest = serde_json::to_vec(&names).map_err(error)?;
        if project.len() as u64 > MAX_PROJECT || manifest.len() as u64 > MAX_MANIFEST {
            return Err("Archive project or media manifest is too large".into());
        }
        Ok(Self {
            project,
            manifest,
            media,
            missing,
        })
    }

    pub(super) fn count(&self) -> usize {
        self.media.len()
    }

    /// Write to a new temporary sibling, sync, then publish by hard link (atomic and no-clobber).
    /// A filesystem that cannot atomically publish a no-overwrite hard link is refused.
    pub(super) fn write(
        &self,
        target: &Path,
        inbox: &Inbox,
        ctx: &Context,
    ) -> Result<usize, String> {
        if std::fs::symlink_metadata(target).is_ok() {
            return Err("Archive destination already exists; choose a new file name".into());
        }
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or("Archive destination has no parent")?;
        let (temp, file) = new_temporary(parent)?;
        let result = (|| {
            let mut writer = zip::ZipWriter::new(file);
            let options = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .large_file(true)
                .unix_permissions(0o600);
            writer.start_file(PROJECT, options).map_err(error)?;
            writer.write_all(&self.project).map_err(error)?;
            writer.start_file(MANIFEST, options).map_err(error)?;
            writer.write_all(&self.manifest).map_err(error)?;
            for (i, item) in self.media.iter().enumerate() {
                let source = regular_open(&item.source)?;
                if source.metadata().map_err(error)?.len() != item.size {
                    return Err(format!(
                        "{} changed size during backup",
                        item.source.display()
                    ));
                }
                writer
                    .start_file(format!("media/{}", item.name), options)
                    .map_err(error)?;
                let mut limited = source.take(item.size.saturating_add(1));
                let copied = io::copy(&mut limited, &mut writer).map_err(error)?;
                if copied != item.size {
                    return Err(format!(
                        "{} changed size during backup",
                        item.source.display()
                    ));
                }
                if i % 8 == 0 || i + 1 == self.media.len() {
                    inbox.push(
                        ctx,
                        Incoming::ArchiveProgress {
                            done: i + 1,
                            total: self.media.len(),
                        },
                    );
                }
            }
            writer.finish().map_err(error)?.sync_all().map_err(error)?;
            std::fs::hard_link(&temp, target)
                .map_err(|e| format!("Could not publish archive without overwriting: {e}"))?;
            #[cfg(unix)]
            {
                let _ = File::open(parent).and_then(|d| d.sync_all());
            }
            Ok(self.media.len())
        })();
        let _ = std::fs::remove_file(temp);
        result
    }
}

/// Compare archive names through existing canonical parent directories even if one of the files
/// was removed. Existing hard-link aliases are independently protected by no-clobber publication.
pub(super) fn same_location(a: &Path, b: &Path) -> bool {
    fn full(path: &Path) -> Option<PathBuf> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        Some(parent.canonicalize().ok()?.join(path.file_name()?))
    }
    match (full(a), full(b)) {
        #[cfg(windows)]
        (Some(a), Some(b)) => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
        #[cfg(not(windows))]
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

pub(super) fn regular_open(path: &Path) -> Result<File, String> {
    let before = std::fs::symlink_metadata(path).map_err(error)?;
    if !before.file_type().is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let file = File::open(path).map_err(error)?;
    let after = file.metadata().map_err(error)?;
    if !after.file_type().is_file() {
        return Err("Archive source changed to a non-regular file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if before.ino() != after.ino() || before.dev() != after.dev() {
            return Err("Archive source changed while opening".into());
        }
    }
    Ok(file)
}

fn new_temporary(parent: &Path) -> Result<(PathBuf, File), String> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    for _ in 0..100 {
        let path = parent.join(format!(
            ".picasso-archive-{}-{}.tmp",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = OpenOptions::new();
        options.write(true).read(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(error(e)),
        }
    }
    Err("Could not reserve a temporary archive file".into())
}

// Read the end-of-central-directory record before ZIP's parser allocates metadata. Reject split
// archives and central directories that exceed the supported count/size, including ZIP64.
fn preflight(file: &mut File) -> Result<u64, String> {
    let len = file.metadata().map_err(error)?.len();
    if !(22..=MAX_DATA + MAX_CENTRAL + MAX_PROJECT + MAX_MANIFEST).contains(&len) {
        return Err("Invalid archive size".into());
    }
    let tail_len = len.min(65_557) as usize;
    file.seek(SeekFrom::Start(len - tail_len as u64))
        .map_err(error)?;
    let mut tail = vec![0; tail_len];
    file.read_exact(&mut tail).map_err(error)?;
    let u16at = |b: &[u8], i: usize| -> Option<u16> {
        Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
    };
    let u32at = |b: &[u8], i: usize| -> Option<u32> {
        Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
    };
    let u64at = |b: &[u8], i: usize| -> Option<u64> {
        Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
    };
    let at = (0..=tail_len - 22)
        .rev()
        .find(|&i| {
            tail.get(i..i + 4) == Some(b"PK\x05\x06")
                && u16at(&tail, i + 20).is_some_and(|n| i + 22 + usize::from(n) == tail_len)
        })
        .ok_or("ZIP central directory not found")?;
    let e = &tail[at..];
    if u16at(e, 4) != Some(0) || u16at(e, 6) != Some(0) || u16at(e, 8) != u16at(e, 10) {
        return Err("Split ZIP archives are not supported".into());
    }
    let eocd = len - tail_len as u64 + at as u64;
    let count = u16at(e, 10).ok_or("Invalid ZIP count")?;
    let size = u32at(e, 12).ok_or("Invalid ZIP directory")?;
    let offset = u32at(e, 16).ok_or("Invalid ZIP offset")?;
    // A ZIP64 locator may be present even when the ordinary fields do not contain sentinels.
    let mut loc = [0u8; 20];
    if eocd >= 20 {
        file.seek(SeekFrom::Start(eocd - 20)).map_err(error)?;
        file.read_exact(&mut loc).map_err(error)?;
    }
    let has_locator = &loc[..4] == b"PK\x06\x07";
    let (count, size, offset, end) =
        if has_locator || count == u16::MAX || size == u32::MAX || offset == u32::MAX {
            if !has_locator || u32at(&loc, 4) != Some(0) || u32at(&loc, 16) != Some(1) {
                return Err("Invalid ZIP64 directory locator".into());
            }
            let pos = u64at(&loc, 8).ok_or("Invalid ZIP64 offset")?;
            if pos.checked_add(56).is_none_or(|end| end > eocd - 20) {
                return Err("Invalid ZIP64 directory position".into());
            }
            file.seek(SeekFrom::Start(pos)).map_err(error)?;
            let mut z = [0u8; 56];
            file.read_exact(&mut z).map_err(error)?;
            if &z[..4] != b"PK\x06\x06"
                || u32at(&z, 16) != Some(0)
                || u32at(&z, 20) != Some(0)
                || u64at(&z, 24) != u64at(&z, 32)
            {
                return Err("Invalid ZIP64 directory".into());
            }
            (
                u64at(&z, 32).ok_or("Invalid ZIP64 count")?,
                u64at(&z, 40).ok_or("Invalid ZIP64 size")?,
                u64at(&z, 48).ok_or("Invalid ZIP64 offset")?,
                pos,
            )
        } else {
            (u64::from(count), u64::from(size), u64::from(offset), eocd)
        };
    if count > MAX_MEDIA as u64 + 2
        || size > MAX_CENTRAL
        || size < count.saturating_mul(46)
        || offset.checked_add(size).is_none_or(|x| x > end)
    {
        return Err("ZIP central directory exceeds archive limits".into());
    }
    Ok(count)
}

fn valid_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 240 {
        return false;
    }
    let mut taken = HashSet::new();
    unique_name(name, &mut taken) == name
        && !matches!(name, "." | "..")
        && !name.contains(['/', '\\', ':', '\0'])
}

/// JSON objects normally accept repeated keys with the last value silently winning.
/// Archive media mappings must be unequivocal, even if a repeated value is identical.
pub(super) fn read_manifest(bytes: &[u8]) -> Result<BTreeMap<u64, String>, String> {
    use serde::de::{Error, MapAccess, Visitor};
    struct Unique;
    impl<'de> Visitor<'de> for Unique {
        type Value = BTreeMap<u64, String>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("unique media ID to file name mappings")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((id, name)) = map.next_entry::<u64, String>()? {
                if out.len() >= MAX_MEDIA || out.insert(id, name).is_some() {
                    return Err(A::Error::custom("Duplicate or excessive archive media ID"));
                }
            }
            Ok(out)
        }
    }
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let result = serde::Deserializer::deserialize_map(&mut de, Unique).map_err(error)?;
    de.end().map_err(error)?;
    Ok(result)
}
fn compressed_budget(compressed: u64, expanded: u64, total: &mut u64) -> Result<(), String> {
    if expanded > compressed.saturating_mul(128).saturating_add(16 << 20) {
        return Err(
            "Archive compressed entry exceeds safe expansion ratio; use a stored ZIP64 archive"
                .into(),
        );
    }
    *total = total
        .checked_add(expanded)
        .filter(|n| *n <= MAX_DEFLATED_DATA)
        .ok_or("Archive compressed expansion exceeds safe limit; use a stored ZIP64 archive")?;
    Ok(())
}
fn member_path(name: &str) -> bool {
    name == PROJECT || name == MANIFEST || name.strip_prefix("media/").is_some_and(valid_name)
}

fn read_small(
    archive: &mut zip::ZipArchive<File>,
    index: usize,
    limit: u64,
) -> Result<Vec<u8>, String> {
    let file = archive.by_index(index).map_err(error)?;
    let size = file.size();
    if size > limit {
        return Err("Archive metadata exceeds limit".into());
    }
    let mut bytes = Vec::new();
    file.take(size + 1).read_to_end(&mut bytes).map_err(error)?;
    if bytes.len() as u64 != size {
        return Err("Archive metadata length mismatch".into());
    }
    Ok(bytes)
}

pub(super) fn restore(
    archive_path: &Path,
    parent: &Path,
    inbox: &Inbox,
    ctx: &Context,
) -> Result<RestoredArchive, String> {
    let mut file = regular_open(archive_path)?;
    let central_count = preflight(&mut file)?;
    let mut archive = zip::ZipArchive::new(file).map_err(error)?;
    if archive.len() > MAX_MEDIA + 2 || archive.len() as u64 != central_count {
        return Err("Too many archive entries".into());
    }
    let mut members = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut total = 0u64;
    let mut deflated = 0u64;
    for i in 0..archive.len() {
        let member = archive.by_index(i).map_err(error)?;
        let name = member.name().map_err(error)?.into_owned();
        if !member_path(&name)
            || member.name_raw() != name.as_bytes()
            || !member.is_file()
            || member.is_symlink()
            || member
                .unix_mode()
                .is_some_and(|m| m & 0o170000 != 0 && m & 0o170000 != 0o100000)
            || !seen.insert(name.to_lowercase())
        {
            return Err(format!("Invalid or duplicate archive entry: {name}"));
        }
        if member.compression() != zip::CompressionMethod::Stored {
            compressed_budget(member.compressed_size(), member.size(), &mut deflated)?;
        }
        total = total
            .checked_add(member.size())
            .filter(|v| *v <= MAX_DATA + MAX_PROJECT + MAX_MANIFEST)
            .ok_or("Archive expansion exceeds limit")?;
        members.insert(name, i);
    }
    let project_index = *members.get(PROJECT).ok_or("Archive has no project")?;
    let manifest_index = *members
        .get(MANIFEST)
        .ok_or("Archive has no media manifest")?;
    let project_bytes = read_small(&mut archive, project_index, MAX_PROJECT)?;
    let manifest_bytes = read_small(&mut archive, manifest_index, MAX_MANIFEST)?;
    let names = read_manifest(&manifest_bytes)?;
    if names.len() > MAX_MEDIA {
        return Err("Too many media references".into());
    }
    let mut expected = HashSet::new();
    for name in names.values() {
        if !valid_name(name) || !expected.insert(name.to_lowercase()) {
            return Err("Malformed or duplicate media name in manifest".into());
        }
    }
    let (json, mut facts) = crate::projectfile::decode(project_bytes)?;
    let mut project = Project::from_json(&json).map_err(error)?;
    let ids: HashSet<u64> = project
        .media
        .iter()
        .filter(|m| path_of(&m.source).is_some())
        .map(|m| m.id.0)
        .collect();
    if ids.len() != names.len() || names.keys().any(|id| !ids.contains(id)) {
        return Err("Manifest does not match all project media references".into());
    }
    let media_members: HashSet<String> = names.values().map(|n| format!("media/{n}")).collect();
    if members
        .keys()
        .any(|n| n != PROJECT && n != MANIFEST && !media_members.contains(n))
    {
        return Err("Archive contains media not in its manifest".into());
    }
    let parent = parent.canonicalize().map_err(error)?;
    if !parent.is_dir() {
        return Err("Choose an existing extraction folder".into());
    }
    let stem = archive_path
        .file_stem()
        .and_then(|p| p.to_str())
        .unwrap_or("archive");
    let root = parent.join(format!("{}-restored", crate::autosave::slug(stem)));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&root)
        .map_err(|e| format!("{}: {e}; choose another extraction folder", root.display()))?;
    // The reserved destination is new. Write media first and publish the fully validated project
    // last. On failure remove only this directory, never any pre-existing user file.
    let result = (|| {
        let media_dir = root.join("media");
        std::fs::create_dir(&media_dir).map_err(error)?;
        let mut relinked = 0;
        let mut missing = 0;
        for (i, (&id, name)) in names.iter().enumerate() {
            let dest = media_dir.join(name);
            if let Some(&index) = members.get(&format!("media/{name}")) {
                let input = archive.by_index(index).map_err(error)?;
                let size = input.size();
                let mut target = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&dest)
                    .map_err(error)?;
                let actual = io::copy(&mut input.take(size + 1), &mut target).map_err(error)?;
                if actual != size {
                    return Err("Archive media size mismatch".into());
                }
                target.sync_all().map_err(error)?;
                relinked += 1;
            } else {
                missing += 1;
            }
            let path = dest.to_string_lossy().into_owned();
            Command::RelinkMedia {
                media: picasso_core::MediaId(id),
                path: path.clone(),
            }
            .apply(&mut project)
            .map_err(error)?;
            for fact in facts.iter_mut().filter(|f| f.media == id) {
                fact.path = path.clone();
            }
            if i % 8 == 0 || i + 1 == names.len() {
                inbox.push(
                    ctx,
                    Incoming::ArchiveProgress {
                        done: i + 1,
                        total: names.len(),
                    },
                );
            }
        }
        facts.retain(|f| ids.contains(&f.media));
        let bytes = crate::projectfile::encode(&project.to_json().map_err(error)?, &facts)?;
        let write = |name: &str, data: &[u8]| -> Result<(), String> {
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(root.join(name))
                .map_err(error)?;
            f.write_all(data).map_err(error)?;
            f.sync_all().map_err(error)
        };
        write(MANIFEST, &manifest_bytes)?;
        write(".project-complete.tmp", &bytes)?;
        #[cfg(unix)]
        {
            File::open(&media_dir)
                .and_then(|d| d.sync_all())
                .map_err(error)?;
            File::open(&root)
                .and_then(|d| d.sync_all())
                .map_err(error)?;
        }
        std::fs::hard_link(root.join(".project-complete.tmp"), root.join(PROJECT))
            .map_err(error)?;
        let _ = std::fs::remove_file(root.join(".project-complete.tmp"));
        #[cfg(unix)]
        {
            let _ = File::open(&root).and_then(|d| d.sync_all());
            let _ = File::open(&parent).and_then(|d| d.sync_all());
        }
        Ok(RestoredArchive {
            project_path: root.join(PROJECT),
            project,
            facts,
            relinked,
            missing,
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&root);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("picasso-portable-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn zip64_portable_project_copies_unused_media_and_recovers_after_sources_move() {
        let dir = scratch("zip-roundtrip");
        let input = dir.join("source.mov");
        std::fs::write(&input, b"distinct picture bytes").unwrap();
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        let add = |app: &mut StudioApp, name: &str, path: &Path| {
            let Some(picasso_core::Outcome::Media(id)) = app.run(Command::AddMedia {
                name: name.into(),
                source: MediaSource::Video {
                    path: path.to_string_lossy().into_owned(),
                },
                length: Some(12),
                default_duration: 12,
            }) else {
                panic!("media")
            };
            id
        };
        let good = add(&mut app, "uncut", &input);
        let missing = add(&mut app, "offline", &dir.join("offline.mov"));
        let plan = ZipPlan::from_app(&app).unwrap();
        assert_eq!(plan.count(), 1);
        assert_eq!(plan.missing, ["offline"]);
        let target = dir.join("edit.picarchive");
        assert_eq!(plan.write(&target, &app.inbox, &ctx).unwrap(), 1);
        let original = std::fs::read(&target).unwrap();
        assert!(plan.write(&target, &app.inbox, &ctx).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), original);
        let moved = dir.join("moved.picarchive");
        std::fs::rename(&target, &moved).unwrap();
        std::fs::remove_file(input).unwrap();
        let restored = restore(&moved, &dir, &app.inbox, &ctx).unwrap();
        assert_eq!((restored.relinked, restored.missing), (1, 1));
        let good_path = path_of(&restored.project.media(good).unwrap().source).unwrap();
        let missing_path = path_of(&restored.project.media(missing).unwrap().source).unwrap();
        assert_eq!(std::fs::read(good_path).unwrap(), b"distinct picture bytes");
        assert!(Path::new(good_path).starts_with(dir.join("moved-restored/media")));
        assert!(
            Path::new(missing_path).starts_with(dir.join("moved-restored/media"))
                && !Path::new(missing_path).exists()
        );
        let project_file = dir.join("moved-restored/project.picasso");
        let (json, _) = crate::projectfile::decode(std::fs::read(&project_file).unwrap()).unwrap();
        let disk = Project::from_json(&json).unwrap();
        assert_eq!(
            disk.media(good).unwrap().source,
            restored.project.media(good).unwrap().source
        );
        assert!(restore(&moved, &dir, &app.inbox, &ctx).is_err());
        assert!(project_file.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn managed_open_saves_real_workspace_and_new_archive_version_without_replacing_source() {
        let dir = scratch("managed-open");
        let ctx = Context::default();
        let mut original = StudioApp::new(&ctx);
        let input = dir.join("picture.mov");
        std::fs::write(&input, b"original source media").unwrap();
        original.run(Command::AddMedia {
            name: "shot".into(),
            source: MediaSource::Video {
                path: input.to_string_lossy().into_owned(),
            },
            length: Some(24),
            default_duration: 24,
        });
        let target = dir.join("original.picarchive");
        ZipPlan::from_app(&original)
            .unwrap()
            .write(&target, &original.inbox, &ctx)
            .unwrap();
        let before = std::fs::read(&target).unwrap();
        #[cfg(unix)]
        {
            let alias = dir.join("symlink.picarchive");
            std::os::unix::fs::symlink(&target, &alias).unwrap();
            assert!(restore(&alias, &dir, &original.inbox, &ctx).is_err());
            assert!(!dir.join("symlink-restored").exists());
            let plan = ZipPlan::from_app(&original).unwrap();
            assert!(plan.write(&alias, &original.inbox, &ctx).is_err());
            assert_eq!(std::fs::read(&target).unwrap(), before);
        }
        let mut app = StudioApp::new(&ctx);
        let epoch = app.epoch;
        app.inbox.push(
            &ctx,
            Incoming::OpenArchiveWorkspace {
                archive: target.to_string_lossy().into_owned(),
                folder: dir.to_string_lossy().into_owned(),
                epoch,
            },
        );
        for _ in 0..200 {
            app.process_inbox();
            if app.managed_archive.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.managed_archive.as_deref(), target.to_str());
        assert!(!app.session.is_dirty());
        let project_file = dir.join("original-restored/project.picasso");
        assert_eq!(app.project_path.as_deref(), project_file.to_str());
        let extracted = path_of(&app.project().media.last().unwrap().source).unwrap();
        assert!(Path::new(extracted).starts_with(dir.join("original-restored/media")));
        assert_eq!(std::fs::read(extracted).unwrap(), b"original source media");
        app.run(Command::RenameProject {
            name: "Edited version".into(),
        });
        assert!(app.session.is_dirty());
        app.save(&ctx, false);
        for _ in 0..200 {
            app.process_inbox();
            if !app.session.is_dirty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!app.session.is_dirty());
        let (json, _) = crate::projectfile::decode(std::fs::read(&project_file).unwrap()).unwrap();
        assert_eq!(Project::from_json(&json).unwrap().name, "Edited version");
        assert_eq!(std::fs::read(&target).unwrap(), before);
        // If another program changes the original, the explicit new-version action still refuses
        // to write that location, and the next archive is built from the independent edit workspace.
        std::fs::write(&target, b"externally modified original").unwrap();
        app.start_zip_archive(target.to_string_lossy().into_owned());
        assert_eq!(
            std::fs::read(&target).unwrap(),
            b"externally modified original"
        );
        let new = dir.join("edited.picarchive");
        app.start_zip_archive(new.to_string_lossy().into_owned());
        for _ in 0..200 {
            app.process_inbox();
            if new.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(new.exists());
        let reopened = restore(&new, &dir, &app.inbox, &ctx).unwrap();
        assert_eq!(reopened.project.name, "Edited version");
        assert_eq!(
            std::fs::read(path_of(&reopened.project.media.last().unwrap().source).unwrap())
                .unwrap(),
            b"original source media"
        );
        assert_eq!(
            std::fs::read(&target).unwrap(),
            b"externally modified original"
        );
        assert_eq!(std::fs::read(&input).unwrap(), b"original source media");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_traversal_links_duplicates_and_crc_errors_without_publishing_a_project() {
        let dir = scratch("zip-invalid");
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        let media = dir.join("crc.mov");
        std::fs::write(&media, b"CRC-MUST-NOT-BE-ALTERED-12345").unwrap();
        app.run(Command::AddMedia {
            name: "media".into(),
            source: MediaSource::Video {
                path: media.to_string_lossy().into_owned(),
            },
            length: Some(1),
            default_duration: 1,
        });
        let plan = ZipPlan::from_app(&app).unwrap();
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(true);
        for (name, entry) in [
            ("traversal", "media/../../escape"),
            ("duplicate", "media/ALIAS.mov"),
            ("link", "media/link.mov"),
        ] {
            let archive = dir.join(format!("{name}.picarchive"));
            let mut w = zip::ZipWriter::new(File::create(&archive).unwrap());
            w.start_file(PROJECT, options).unwrap();
            w.write_all(&plan.project).unwrap();
            w.start_file(MANIFEST, options).unwrap();
            w.write_all(&plan.manifest).unwrap();
            if name == "link" {
                w.add_symlink(entry, "/etc/passwd", options).unwrap();
            } else {
                w.start_file(entry, options).unwrap();
                w.write_all(b"bad").unwrap();
            }
            if name == "duplicate" {
                w.start_file("media/alias.mov", options).unwrap();
                w.write_all(b"bad").unwrap();
            }
            w.finish().unwrap();
            assert!(restore(&archive, &dir, &app.inbox, &ctx).is_err(), "{name}");
            assert!(!dir.join(format!("{name}-restored")).exists());
        }
        let target = dir.join("crc.picarchive");
        plan.write(&target, &app.inbox, &ctx).unwrap();
        let mut bytes = std::fs::read(&target).unwrap();
        let marker = b"CRC-MUST-NOT-BE-ALTERED-12345";
        let offset = bytes
            .windows(marker.len())
            .position(|w| w == marker)
            .unwrap();
        bytes[offset] ^= 1;
        std::fs::write(&target, bytes).unwrap();
        assert!(restore(&target, &dir, &app.inbox, &ctx).is_err());
        assert!(!dir.join("crc-restored").exists());
        assert!(!dir.join("escape").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;
    #[test]
    fn manifest_duplicate_and_compression_bomb_limits() {
        assert!(read_manifest(br#"{"1":"a.mov","1":"b.mov"}"#).is_err());
        assert_eq!(
            read_manifest(br#"{"1":"a.mov","2":"b.mov"}"#)
                .unwrap()
                .len(),
            2
        );
        let mut total = 0;
        assert!(compressed_budget(1000, 128 << 20, &mut total).is_err());
        assert!(compressed_budget(10 << 20, 20 << 20, &mut total).is_ok());
        let mut total = MAX_DEFLATED_DATA - 1;
        assert!(compressed_budget(10, 10, &mut total).is_err());
    }
}
