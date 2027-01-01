//! A linked asset catalogue. Scanning reads directory metadata, never media bytes.
//! Kept independent of the UI so traversal and filtering can be tested without a window.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const MAX_ASSETS: usize = 50_000;
const MAX_ENTRIES: usize = 200_000;
const MAX_ROOTS: usize = 32;

/// Deep preserves the existing recursive scan behavior; shallow reads root files only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScanDepth {
    Shallow,
    #[default]
    Deep,
}

#[derive(Debug, Default)]
pub(crate) struct ScanControl {
    cancel: AtomicBool,
    entries: AtomicUsize,
    folders: AtomicUsize,
    assets: AtomicUsize,
}
impl ScanControl {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    pub fn progress(&self) -> (usize, usize, usize) {
        (
            self.folders.load(Ordering::Relaxed),
            self.entries.load(Ordering::Relaxed),
            self.assets.load(Ordering::Relaxed),
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sort {
    #[default]
    Name,
    Folder,
    Largest,
}
impl Sort {
    pub const ALL: [Self; 3] = [Self::Name, Self::Folder, Self::Largest];
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Folder => "Folder",
            Self::Largest => "Largest first",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Lut,
    Sound,
    Overlay,
    Texture,
    Transition,
    Video,
    Image,
    Template,
    Archive,
}

impl Kind {
    pub const ALL: [Self; 9] = [
        Self::Lut,
        Self::Sound,
        Self::Overlay,
        Self::Texture,
        Self::Transition,
        Self::Video,
        Self::Image,
        Self::Template,
        Self::Archive,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Lut => "LUTs",
            Self::Sound => "Sound effects",
            Self::Overlay => "Overlays",
            Self::Texture => "Film textures",
            Self::Transition => "Transition clips",
            Self::Video => "Videos",
            Self::Image => "Images",
            Self::Template => "Fusion templates",
            Self::Archive => "ZIP packs",
        }
    }

    pub fn can_import(self) -> bool {
        !matches!(self, Self::Template | Self::Archive)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asset {
    pub path: PathBuf,
    /// Includes the library root's name, making packs searchable without losing their folders.
    pub relative: String,
    pub kind: Kind,
    pub bytes: u64,
    search: String,
    name_key: String,
}

impl Asset {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    #[cfg(test)]
    pub fn matches(&self, category: Option<Kind>, query: &str) -> bool {
        category.is_none_or(|k| k == self.kind)
            && query
                .split_whitespace()
                .all(|word| self.search.contains(word))
    }
}

#[derive(Debug, Default)]
pub(crate) struct Catalog {
    pub roots: Vec<PathBuf>,
    pub assets: Vec<Asset>,
    pub warnings: Vec<String>,
    pub truncated: bool,
    pub cancelled: bool,
    pub counts: [usize; 9],
    pub folders: Vec<Folder>,
    pub root_folders: Vec<usize>,
    orders: [Vec<usize>; 3],
}

#[derive(Debug)]
pub(crate) struct Folder {
    pub path: PathBuf,
    pub counts: [usize; 9],
    pub children: Vec<usize>,
}
impl Folder {
    pub fn total(&self) -> usize {
        self.counts.iter().sum()
    }
}

impl Catalog {
    pub fn folder_index(&self, path: &Path) -> Option<usize> {
        self.folders
            .binary_search_by(|folder| folder.path.as_path().cmp(path))
            .ok()
    }

    /// Run once on the scan worker, not once per frame or category.
    fn index(&mut self) {
        self.counts = [0; 9];
        for sort in Sort::ALL {
            let mut order: Vec<_> = (0..self.assets.len()).collect();
            order.sort_by(|&a, &b| {
                let (a, b) = (&self.assets[a], &self.assets[b]);
                let cmp = match sort {
                    Sort::Name => a.name_key.cmp(&b.name_key),
                    Sort::Folder => a.search.cmp(&b.search),
                    Sort::Largest => b.bytes.cmp(&a.bytes),
                };
                cmp.then_with(|| a.path.cmp(&b.path))
            });
            self.orders[sort as usize] = order;
        }
        let mut folders: BTreeMap<PathBuf, [usize; 9]> = BTreeMap::new();
        for asset in &self.assets {
            self.counts[asset.kind as usize] += 1;
            let mut parent = asset.path.parent();
            while let Some(dir) = parent {
                if !self.roots.iter().any(|root| dir.starts_with(root)) {
                    break;
                }
                folders.entry(dir.to_path_buf()).or_default()[asset.kind as usize] += 1;
                parent = dir.parent();
            }
        }
        self.folders = folders
            .into_iter()
            .map(|(path, counts)| Folder {
                path,
                counts,
                children: Vec::new(),
            })
            .collect();
        for child in 0..self.folders.len() {
            if let Some(parent) = self.folders[child]
                .path
                .parent()
                .and_then(|p| self.folder_index(p))
            {
                self.folders[parent].children.push(child);
            }
        }
        self.root_folders = self
            .roots
            .iter()
            .filter_map(|root| self.folder_index(root))
            .collect();
    }

    pub fn filtered(
        &self,
        category: Option<Kind>,
        query: &str,
        folder: Option<&Path>,
        sort: Sort,
    ) -> Vec<usize> {
        let query = query.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        self.orders[sort as usize]
            .iter()
            .copied()
            .filter(|&index| {
                let asset = &self.assets[index];
                category.is_none_or(|k| k == asset.kind)
                    && folder.is_none_or(|dir| asset.path.starts_with(dir))
                    && words.iter().all(|word| asset.search.contains(word))
            })
            .collect()
    }

    fn warn(&mut self, message: String) {
        if self.warnings.len() < 64 {
            self.warnings.push(message);
        }
    }
}

fn ignored(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.') || n.eq_ignore_ascii_case("__MACOSX"))
}

/// Extensions match the media importer. Directory names specialise ordinary video clips.
fn classify(relative: &Path) -> Option<Kind> {
    let extension = relative.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "cube" => Some(Kind::Lut),
        "wav" | "mp3" | "flac" | "aac" | "m4a" | "ogg" | "opus" | "aif" | "aiff" | "wma" => {
            Some(Kind::Sound)
        }
        "png" | "jpg" | "jpeg" => Some(Kind::Image),
        "drfx" | "setting" => Some(Kind::Template),
        "zip" => Some(Kind::Archive),
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "mxf" | "m4v" | "ts" | "mts" | "m2ts" | "wmv"
        | "flv" | "mpg" | "mpeg" | "ogv" | "3gp" | "3g2" | "f4v" | "vob" | "dv" | "asf" => {
            let folders = relative
                .parent()
                .unwrap_or(Path::new(""))
                .to_string_lossy()
                .to_lowercase();
            Some(if folders.contains("transition") {
                Kind::Transition
            } else if folders.contains("overlay") {
                Kind::Overlay
            } else if folders.contains("texture") {
                Kind::Texture
            } else {
                Kind::Video
            })
        }
        _ => None,
    }
}

/// Bounded, iterative traversal. Symlinks below a root are skipped (including directory loops).
/// Overlapping roots and repeated roots never duplicate an asset.
pub(crate) fn scan(roots: &[PathBuf], depth: ScanDepth, control: &ScanControl) -> Catalog {
    scan_bounded(roots, depth, control, MAX_ASSETS, MAX_ENTRIES)
}

fn scan_bounded(
    roots: &[PathBuf],
    depth: ScanDepth,
    control: &ScanControl,
    max_assets: usize,
    max_entries: usize,
) -> Catalog {
    let mut out = Catalog::default();
    let mut seen_dirs = HashSet::new();
    let mut visited = 0;
    for given in roots.iter().take(MAX_ROOTS) {
        if control.cancelled() {
            break;
        }
        let root = match given.canonicalize() {
            Ok(root) if root.is_dir() => root,
            _ => {
                out.warn(format!("{}: folder is unavailable", given.display()));
                continue;
            }
        };
        if out.roots.contains(&root) {
            continue;
        }
        out.roots.push(root.clone());
        let mut pending = vec![root.clone()];
        while let Some(dir) = pending.pop() {
            if control.cancelled() {
                break;
            }
            if !seen_dirs.insert(dir.clone()) {
                continue;
            }
            control.folders.fetch_add(1, Ordering::Relaxed);
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) => {
                    out.warn(format!("{}: {e}", dir.display()));
                    continue;
                }
            };
            for entry in entries {
                if control.cancelled() {
                    break;
                }
                visited += 1;
                control.entries.store(visited, Ordering::Relaxed);
                if visited > max_entries || out.assets.len() >= max_assets {
                    out.truncated = true;
                    break;
                }
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(e) => {
                        out.warn(format!("{}: {e}", dir.display()));
                        continue;
                    }
                };
                let path = entry.path();
                if ignored(&path) {
                    continue;
                }
                let kind = match entry.file_type() {
                    Ok(kind) => kind,
                    Err(e) => {
                        out.warn(format!("{}: {e}", path.display()));
                        continue;
                    }
                };
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() {
                    if depth == ScanDepth::Deep {
                        pending.push(path);
                    }
                } else if kind.is_file() {
                    let relative = path
                        .strip_prefix(root.parent().unwrap_or(&root))
                        .unwrap_or(&path);
                    // Classify from the folders inside the root, so a pack's own name
                    // (e.g. "Overlays Pack") does not recategorise every video in it.
                    let inside = path.strip_prefix(&root).unwrap_or(&path);
                    if let Some(kind) = classify(inside) {
                        let relative = relative.to_string_lossy().into_owned();
                        out.assets.push(Asset {
                            bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
                            name_key: path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_lowercase(),
                            search: format!("{} {}", relative, kind.label()).to_lowercase(),
                            relative,
                            path,
                            kind,
                        });
                        control.assets.store(out.assets.len(), Ordering::Relaxed);
                    }
                }
            }
            if out.truncated {
                break;
            }
        }
        if out.truncated {
            break;
        }
    }
    if roots.len() > MAX_ROOTS {
        out.warn(format!(
            "Only the first {MAX_ROOTS} library folders were scanned"
        ));
    }
    out.cancelled = control.cancelled();
    if out.cancelled {
        return out;
    }
    out.assets
        .sort_by(|a, b| a.search.cmp(&b.search).then_with(|| a.path.cmp(&b.path)));
    out.index();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scan_all(roots: &[PathBuf]) -> Catalog {
        scan(roots, ScanDepth::Deep, &ScanControl::default())
    }

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("picasso_assets_{}_{n}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self, name: &str) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"fixture").unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn categorises_nested_packs_and_searches_folder_names() {
        let f = Fixture::new();
        for name in [
            "LUTs/Film.CUBE",
            "Overlays/Light.mp4",
            "Film Textures/Grain.mov",
            "Transitions/Rush.mp4",
            "SFX/Hit.WAV",
            "Titles/Pack.drfx",
            "Titles/Icon.png",
            "More.zip",
            "Loose.mp4",
            "Fonts.rtf",
            "manual.pdf",
        ] {
            f.file(name);
        }
        let c = scan_all(std::slice::from_ref(&f.0));
        assert_eq!(c.assets.len(), 9);
        for kind in Kind::ALL {
            assert_eq!(
                c.assets.iter().filter(|a| a.kind == kind).count(),
                1,
                "{kind:?}"
            );
        }
        let light = c.assets.iter().find(|a| a.kind == Kind::Overlay).unwrap();
        assert!(light.matches(Some(Kind::Overlay), "overlays light"));
        assert!(!light.matches(Some(Kind::Sound), "light"));
        assert!(!light.matches(None, "missing"));
    }

    #[test]
    fn root_folder_name_does_not_change_categories() {
        let f = Fixture::new();
        let pack = f.0.join("Overlays Pack");
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(pack.join("Loose.mp4"), b"fixture").unwrap();
        std::fs::create_dir_all(pack.join("Transitions")).unwrap();
        std::fs::write(pack.join("Transitions/Rush.mp4"), b"fixture").unwrap();
        let c = scan_all(std::slice::from_ref(&pack));
        let kind_of = |name: &str| c.assets.iter().find(|a| a.name() == name).unwrap().kind;
        assert_eq!(kind_of("Loose.mp4"), Kind::Video);
        assert_eq!(kind_of("Rush.mp4"), Kind::Transition);
        // The pack name stays searchable.
        assert!(c.assets.iter().all(|a| a.matches(None, "overlays")));
    }

    #[test]
    fn skips_metadata_and_deduplicates_overlapping_roots() {
        let f = Fixture::new();
        for name in [
            "LUTs/Good.cube",
            "LUTs/._Good.cube",
            "__MACOSX/Fake.cube",
            ".hidden/Fake.wav",
        ] {
            f.file(name);
        }
        let c = scan_all(&[f.0.clone(), f.0.join("LUTs"), f.0.clone()]);
        assert_eq!(c.assets.len(), 1);
        assert_eq!(c.roots.len(), 2);
    }

    #[test]
    fn invalid_roots_are_reported_without_losing_valid_assets() {
        let f = Fixture::new();
        f.file("Sound.wav");
        let c = scan_all(&[f.0.join("gone"), f.0.clone()]);
        assert_eq!(c.assets.len(), 1);
        assert_eq!(c.warnings.len(), 1);
        assert!(!c.truncated);
    }

    #[test]
    fn scan_limits_stop_traversal_and_report_partial_results() {
        let f = Fixture::new();
        for n in 0..10 {
            f.file(&format!("{n}.wav"));
        }
        let c = scan_bounded(
            std::slice::from_ref(&f.0),
            ScanDepth::Deep,
            &ScanControl::default(),
            3,
            100,
        );
        assert_eq!(c.assets.len(), 3);
        assert!(c.truncated);
        assert!(
            scan_bounded(
                std::slice::from_ref(&f.0),
                ScanDepth::Deep,
                &ScanControl::default(),
                100,
                2
            )
            .truncated
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_cannot_loop_or_leave_the_library() {
        let f = Fixture::new();
        let outside = Fixture::new();
        f.file("Good.wav");
        outside.file("Outside.wav");
        std::os::unix::fs::symlink(&f.0, f.0.join("loop")).unwrap();
        std::os::unix::fs::symlink(&outside.0, f.0.join("outside")).unwrap();
        std::os::unix::fs::symlink(outside.0.join("Outside.wav"), f.0.join("alias.wav")).unwrap();
        assert_eq!(scan_all(std::slice::from_ref(&f.0)).assets.len(), 1);
    }
    #[test]
    fn shallow_mode_reads_only_root_files_and_deep_reaches_nested_packs() {
        let f = Fixture::new();
        f.file("Root.wav");
        f.file("Pack/More/Deep.cube");
        let shallow = scan(
            std::slice::from_ref(&f.0),
            ScanDepth::Shallow,
            &ScanControl::default(),
        );
        assert_eq!(shallow.assets.len(), 1);
        assert_eq!(shallow.assets[0].name(), "Root.wav");
        let deep = scan_all(std::slice::from_ref(&f.0));
        assert_eq!(deep.assets.len(), 2);
        assert_eq!(ScanDepth::default(), ScanDepth::Deep);
    }

    #[test]
    fn shallow_overlapping_roots_are_scanned_once_each() {
        let f = Fixture::new();
        f.file("Root.wav");
        f.file("Pack/Child.wav");
        f.file("Pack/More/Deep.wav");
        let c = scan(
            &[f.0.clone(), f.0.join("Pack"), f.0.clone()],
            ScanDepth::Shallow,
            &ScanControl::default(),
        );
        assert_eq!(c.assets.len(), 2);
        assert_eq!(c.counts[Kind::Sound as usize], 2);
    }

    #[test]
    fn folder_counts_include_descendants_without_overlapping_root_duplicates() {
        let f = Fixture::new();
        f.file("Pack/First.wav");
        f.file("Pack/More/Look.cube");
        f.file("Pack Other/Second.wav");
        let c = scan_all(&[f.0.clone(), f.0.join("Pack")]);
        let root = c.folder_index(&f.0.canonicalize().unwrap()).unwrap();
        assert_eq!(c.folders[root].total(), 3);
        assert_eq!(c.folders[root].children.len(), 2);
        let pack_path = f.0.join("Pack").canonicalize().unwrap();
        let pack = c.folder_index(&pack_path).unwrap();
        assert_eq!(c.folders[pack].total(), 2);
        assert_eq!(c.folders[pack].counts[Kind::Lut as usize], 1);
        assert_eq!(c.filtered(None, "", Some(&pack_path), Sort::Name).len(), 2);
        assert_eq!(
            c.filtered(Some(Kind::Sound), "FIRST", Some(&pack_path), Sort::Name)
                .len(),
            1
        );
        assert!(c
            .filtered(None, "missing", Some(&pack_path), Sort::Name)
            .is_empty());
    }

    #[test]
    fn sorting_is_stable_and_search_handles_case_and_multiple_words() {
        let f = Fixture::new();
        f.file("A/Zebra.wav");
        f.file("Z/alpha.wav");
        std::fs::write(f.0.join("A/Zebra.wav"), [0; 20]).unwrap();
        let c = scan_all(std::slice::from_ref(&f.0));
        let names = |sort| {
            c.filtered(None, "", None, sort)
                .into_iter()
                .map(|i| c.assets[i].name())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(Sort::Name), ["alpha.wav", "Zebra.wav"]);
        assert_eq!(names(Sort::Folder), ["Zebra.wav", "alpha.wav"]);
        assert_eq!(names(Sort::Largest), ["Zebra.wav", "alpha.wav"]);
        assert_eq!(
            c.filtered(Some(Kind::Sound), "A ZEBRA", None, Sort::Name)
                .len(),
            1
        );
    }

    #[test]
    fn progress_counts_metadata_and_cancel_is_distinct_from_truncation() {
        let f = Fixture::new();
        f.file("Pack/Hit.wav");
        let control = ScanControl::default();
        let c = scan(std::slice::from_ref(&f.0), ScanDepth::Deep, &control);
        assert_eq!(control.progress(), (2, 2, 1));
        assert!(!c.cancelled);
        let cancelled = ScanControl::default();
        cancelled.cancel();
        let c = scan(std::slice::from_ref(&f.0), ScanDepth::Deep, &cancelled);
        assert!(c.cancelled);
        assert!(!c.truncated);
        assert!(c.assets.is_empty());
        assert_eq!(cancelled.progress(), (0, 0, 0));
    }

    #[test]
    fn large_catalogue_indexes_and_filters_without_reading_media() {
        let root = PathBuf::from("/synthetic-library");
        let mut c = Catalog {
            roots: vec![root.clone()],
            ..Catalog::default()
        };
        for n in 0..50_000 {
            let name = format!("asset-{n:05}.wav");
            c.assets.push(Asset {
                path: root.join(format!("pack-{}", n % 100)).join(&name),
                relative: name.clone(),
                kind: Kind::Sound,
                bytes: n,
                search: name.clone(),
                name_key: name,
            });
        }
        c.index();
        assert_eq!(c.folders.len(), 101);
        assert_eq!(c.counts[Kind::Sound as usize], 50_000);
        assert_eq!(c.filtered(None, "asset-49999", None, Sort::Name).len(), 1);
        assert_eq!(
            c.filtered(None, "", Some(&root.join("pack-1")), Sort::Name)
                .len(),
            500
        );
        assert_eq!(c.filtered(None, "", None, Sort::Largest)[0], 49_999);
        assert!(Sort::ALL.iter().all(|s| !s.label().is_empty()));
        assert!(Kind::Sound.can_import());
    }
}
