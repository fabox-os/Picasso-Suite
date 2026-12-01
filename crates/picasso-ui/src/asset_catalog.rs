//! A linked asset catalogue. Scanning reads directory metadata, never media bytes.
//! Kept independent of the UI so traversal and filtering can be tested without a window.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_ASSETS: usize = 50_000;
const MAX_ENTRIES: usize = 200_000;
const MAX_ROOTS: usize = 32;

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
}

impl Asset {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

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
}

impl Catalog {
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
pub(crate) fn scan(roots: &[PathBuf]) -> Catalog {
    scan_bounded(roots, MAX_ASSETS, MAX_ENTRIES)
}

fn scan_bounded(roots: &[PathBuf], max_assets: usize, max_entries: usize) -> Catalog {
    let mut out = Catalog::default();
    let mut seen_dirs = HashSet::new();
    let mut visited = 0;
    for given in roots.iter().take(MAX_ROOTS) {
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
            if !seen_dirs.insert(dir.clone()) {
                continue;
            }
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) => {
                    out.warn(format!("{}: {e}", dir.display()));
                    continue;
                }
            };
            for entry in entries {
                visited += 1;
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
                    pending.push(path);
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
                            search: format!("{} {}", relative, kind.label()).to_lowercase(),
                            relative,
                            path,
                            kind,
                        });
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
    out.assets
        .sort_by(|a, b| a.search.cmp(&b.search).then_with(|| a.path.cmp(&b.path)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let c = scan(&[f.0.clone()]);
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
        let c = scan(&[pack.clone()]);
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
        let c = scan(&[f.0.clone(), f.0.join("LUTs"), f.0.clone()]);
        assert_eq!(c.assets.len(), 1);
        assert_eq!(c.roots.len(), 2);
    }

    #[test]
    fn invalid_roots_are_reported_without_losing_valid_assets() {
        let f = Fixture::new();
        f.file("Sound.wav");
        let c = scan(&[f.0.join("gone"), f.0.clone()]);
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
        let c = scan_bounded(&[f.0.clone()], 3, 100);
        assert_eq!(c.assets.len(), 3);
        assert!(c.truncated);
        assert!(scan_bounded(&[f.0.clone()], 100, 2).truncated);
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
        assert_eq!(scan(&[f.0.clone()]).assets.len(), 1);
    }
}
