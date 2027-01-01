use std::{collections::BTreeSet, path::PathBuf};

#[derive(Debug, Default)]
pub struct Discovery {
    pub binaries: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

/// OFX_PLUGIN_PATH augments the platform's standard installation directories.
pub fn standard_roots() -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = std::env::var_os("OFX_PLUGIN_PATH")
        .map(|value| {
            std::env::split_paths(&value)
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default();
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    let mut roots = roots;
    #[cfg(target_os = "linux")]
    roots.push(PathBuf::from("/usr/OFX/Plugins"));
    #[cfg(target_os = "macos")]
    roots.push(PathBuf::from("/Library/OFX/Plugins"));
    #[cfg(target_os = "windows")]
    if let Some(common) = std::env::var_os("CommonProgramFiles") {
        roots.push(PathBuf::from(common).join("OFX/Plugins"));
    }
    roots
}

fn architecture_directory() -> Option<&'static str> {
    architecture_for(std::env::consts::OS, std::env::consts::ARCH)
}

// OpenFX packaging: https://openfx.readthedocs.io/en/latest/Reference/ofxPackaging.html
// Since OFX 1.5, macOS uses MacOS for both Intel and Apple Silicon binaries.
fn architecture_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("Linux-x86-64"),
        ("linux", "x86") => Some("Linux-x86"),
        ("macos", "x86_64" | "aarch64") => Some("MacOS"),
        ("windows", "x86_64") => Some("Win64"),
        ("windows", "x86") => Some("Win32"),
        _ => None,
    }
}

/// Discover architecture-matching bundles without opening or executing binaries.
/// Traversal skips symlinks, stops at bundles, and is bounded against huge trees.
pub fn discover(roots: &[PathBuf]) -> Discovery {
    let mut result = Discovery::default();
    let Some(architecture) = architecture_directory() else {
        result
            .warnings
            .push("No OpenFX bundle layout is supported on this architecture".into());
        return result;
    };
    let mut pending: Vec<_> = roots.iter().cloned().map(|p| (p, 0usize)).collect();
    let mut visited = BTreeSet::new();
    let mut binaries = BTreeSet::new();
    let mut entries = 0usize;
    while let Some((path, depth)) = pending.pop() {
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                result.warnings.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            result
                .warnings
                .push(format!("Skipped symlink: {}", path.display()));
            continue;
        }
        if !metadata.is_dir() {
            continue;
        }
        let canonical = match path.canonicalize() {
            Ok(p) => p,
            Err(_) => continue,
        };
        if !visited.insert(canonical) {
            continue;
        }
        if path.extension().is_some_and(|ext| ext == "bundle")
            && path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".ofx.bundle"))
        {
            let contents=path.join("Contents");
            let directory = contents.join(architecture);
            // read_dir follows symlinks, including symlinked ancestor components. Never
            // offer an architecture directory redirected outside the discovered bundle.
            if [&contents,&directory].iter().any(|component|std::fs::symlink_metadata(component).is_ok_and(|m|m.file_type().is_symlink())) {
                result.warnings.push(format!("Skipped symlink in bundle layout: {}",path.display()));
                continue;
            }
            let expected_bundle=path.canonicalize().ok();
            match std::fs::read_dir(&directory) {
                Ok(files) => {
                    for entry in files {
                        entries += 1;
                        if entries > 100_000 {
                            result
                                .warnings
                                .push("Discovery stopped after 100000 entries".into());
                            result.binaries = binaries.into_iter().collect();
                            return result;
                        }
                        match entry {
                            Ok(entry) => {
                                let file = entry.path();
                                if entry.file_type().is_ok_and(|t| t.is_symlink()) {
                                    result
                                        .warnings
                                        .push(format!("Skipped symlink: {}", file.display()));
                                    continue;
                                }
                                if file.extension().is_some_and(|ext| ext == "ofx")
                                    && entry.file_type().is_ok_and(|t| t.is_file())
                                {
                                    if let Ok(file) = file.canonicalize() {
                                        if expected_bundle.as_ref().is_some_and(|bundle|file.starts_with(bundle)) {binaries.insert(file);} else {result.warnings.push("Skipped binary outside its discovered bundle".into());}
                                    }
                                }
                            }
                            Err(error) => result
                                .warnings
                                .push(format!("{}: {error}", directory.display())),
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => result
                    .warnings
                    .push(format!("{}: {error}", directory.display())),
            }
            continue;
        }
        if depth >= 16 {
            result
                .warnings
                .push(format!("Depth limit: {}", path.display()));
            continue;
        }
        match std::fs::read_dir(&path) {
            Ok(files) => {
                for entry in files {
                    entries += 1;
                    if entries > 100_000 {
                        result
                            .warnings
                            .push("Discovery stopped after 100000 entries".into());
                        result.binaries = binaries.into_iter().collect();
                        return result;
                    }
                    match entry {
                        Ok(entry) => pending.push((entry.path(), depth + 1)),
                        Err(error) => result.warnings.push(format!("{}: {error}", path.display())),
                    }
                }
            }
            Err(error) => result.warnings.push(format!("{}: {error}", path.display())),
        }
    }
    result.binaries = binaries.into_iter().collect();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn macos_uses_the_specified_universal_bundle_directory() {
        assert_eq!(architecture_for("macos", "x86_64"), Some("MacOS"));
        assert_eq!(architecture_for("macos", "aarch64"), Some("MacOS"));
    }

    #[test]
    fn discovers_bundles_once_and_skips_other_architectures(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let root = crate::process::scratch_directory()?;
        let Some(arch) = architecture_directory() else {
            return Ok(());
        };
        let bundle = root.path().join("Vendor/Filter.ofx.bundle/Contents");
        std::fs::create_dir_all(bundle.join(arch))?;
        std::fs::create_dir_all(bundle.join("Wrong-architecture"))?;
        std::fs::write(bundle.join(arch).join("Filter.ofx"), [])?;
        std::fs::write(bundle.join("Wrong-architecture/Filter.ofx"), [])?;
        let found = discover(&[root.path().into(), root.path().join("Vendor")]);
        assert_eq!(found.binaries.len(), 1);
        assert!(found.warnings.is_empty());
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn skips_symlink_cycles_and_binaries() -> Result<(), Box<dyn std::error::Error>> {
        let root = crate::process::scratch_directory()?;
        std::os::unix::fs::symlink(root.path(), root.path().join("cycle"))?;
        let found = discover(&[root.path().into()]);
        assert!(found.binaries.is_empty());
        assert!(found
            .warnings
            .iter()
            .any(|w| w.contains("Skipped symlink") && w.contains("cycle")));
        let linked_root = discover(&[root.path().join("cycle")]);
        assert_eq!(linked_root.warnings.len(), 1);
        if let Some(arch)=architecture_directory(){
            let external=root.path().join("External");std::fs::create_dir_all(external.join(arch))?;std::fs::write(external.join(arch).join("Outside.ofx"),[])?;
            let first=root.path().join("First.ofx.bundle");std::fs::create_dir(&first)?;std::os::unix::fs::symlink(&external,first.join("Contents"))?;
            let second=root.path().join("Second.ofx.bundle/Contents");std::fs::create_dir_all(&second)?;std::os::unix::fs::symlink(external.join(arch),second.join(arch))?;
            let found=discover(&[first,second.parent().ok_or("bundle")?.to_path_buf()]);assert!(found.binaries.is_empty());assert_eq!(found.warnings.len(),2);
        }
        Ok(())
    }
}
