//! Project files. On the desktop a project is a SQLite database (the project as JSON next to a
//! table of facts about its media); the browser keeps plain JSON text. Reading accepts both, so
//! older projects, and projects saved in the browser, still open.

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use picasso_media::MediaMetadata;

/// What is known about a media item; the browser knows nothing beyond the picture itself.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MediaMetadata {
    pub media: u64,
}

#[cfg(target_arch = "wasm32")]
impl MediaMetadata {
    pub(crate) fn summary(&self) -> String {
        String::new()
    }
}

/// The bytes of a project file: the project's JSON and the facts about its media.
pub(crate) fn encode(json: &str, facts: &[MediaMetadata]) -> Result<Vec<u8>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        picasso_media::to_bytes(json, facts).map_err(|e| e.to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = facts;
        Ok(json.as_bytes().to_vec())
    }
}

/// The project's JSON and the facts about its media from the bytes of a project file, which is a
/// database or JSON text.
pub(crate) fn decode(bytes: Vec<u8>) -> Result<(String, Vec<MediaMetadata>), String> {
    #[cfg(not(target_arch = "wasm32"))]
    if picasso_media::is_database(&bytes) {
        return picasso_media::from_bytes(&bytes).map_err(|e| e.to_string());
    }
    String::from_utf8(bytes)
        .map(|text| (text, Vec::new()))
        .map_err(|_| "that file is not a project (it is neither a database nor text)".to_string())
}

/// The project in a file the user opened, and the way back when the file is damaged: a
/// database that fails SQLite's own check is reported with the newest autosave beside it, which
/// is what to open instead. Files that are not damaged are read exactly as `decode` reads them.
pub(crate) fn decode_open(
    bytes: Vec<u8>,
    project: Option<&std::path::Path>,
) -> Result<(String, Vec<MediaMetadata>), String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if picasso_media::is_database(&bytes) {
            return picasso_media::from_bytes(&bytes).map_err(|e| damaged(e, project));
        }
    }
    let _ = project;
    decode(bytes)
}

/// What to tell someone whose project file is damaged: SQLite's own reason, and the newest
/// autosave copy to recover from (the project's, kept beside it, or none at all).
#[cfg(not(target_arch = "wasm32"))]
fn damaged(e: picasso_media::MediaError, project: Option<&std::path::Path>) -> String {
    if !matches!(e, picasso_media::MediaError::Corrupt(_)) {
        return e.to_string();
    }
    match project.and_then(|path| crate::autosave::newest(Some(path), "")) {
        Some(copy) => format!(
            "{e}; the newest autosave copy to recover from is {}",
            copy.display()
        ),
        None => format!("{e}; there is no autosave copy to recover from"),
    }
}

/// The facts of a still image.
pub(crate) fn image_facts(
    media: u64,
    path: &str,
    width: u32,
    height: u32,
) -> Option<MediaMetadata> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Some(MediaMetadata::image(media, path, width, height))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (media, path, width, height);
        None
    }
}

// Browser stills cannot be re-read by filename after a tab closes. A self-contained, bounded
// stream keeps the project JSON and real lossless PNG copies; no file paths are extracted from
// the bundle. This is deliberately separate from native SQLite and portable media archives.
const BROWSER_MAGIC: &[u8] = b"PICASSO-WEB-STILLS-1\n";
const MAX_BROWSER_BUNDLE: usize = 64 * 1024 * 1024;
const MAX_BROWSER_STILLS: usize = 128;
const MAX_BROWSER_PIXELS: u64 = 32 * 1024 * 1024;

pub(crate) struct BrowserStill {
    pub(crate) id: picasso_core::MediaId,
    pub(crate) png: Vec<u8>,
    pub(crate) decoded: picasso_render::Decoded,
}

pub(crate) fn is_browser_bundle(bytes: &[u8]) -> bool {
    bytes.starts_with(BROWSER_MAGIC)
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn encode_browser_bundle(
    project: &picasso_core::Project,
    cache: &picasso_render::MediaCache,
    json: &str,
) -> Result<Vec<u8>, String> {
    use picasso_core::MediaSource;
    use picasso_render::{encode_png, Frame};
    let images: Vec<_> = project
        .media
        .iter()
        .filter(|m| matches!(m.source, MediaSource::Image { .. }))
        .collect();
    if images.is_empty() {
        return Ok(json.as_bytes().to_vec());
    }
    if project.media.iter().any(|m| {
        matches!(
            m.source,
            MediaSource::Video { .. } | MediaSource::Audio { .. }
        )
    }) {
        return Err(
            "A portable browser still bundle cannot include external audio or video".into(),
        );
    }
    if images.len() > MAX_BROWSER_STILLS || json.len() > MAX_BROWSER_BUNDLE {
        return Err("Browser still project exceeds its safe size limit".into());
    }
    let mut output = Vec::new();
    output.extend_from_slice(BROWSER_MAGIC);
    output.extend_from_slice(&(json.len() as u32).to_le_bytes());
    output.extend_from_slice(json.as_bytes());
    output.extend_from_slice(&(images.len() as u32).to_le_bytes());
    let mut pixels = 0u64;
    for media in images {
        let source = cache.get(media.id).ok_or_else(|| {
            format!(
                "Cannot save a portable browser project: {} is offline",
                media.name
            )
        })?;
        let (w, h) = (source.width, source.height);
        if w == 0 || h == 0 || w > 1280 || h > 720 {
            return Err("Browser still exceeds its 1280×720 proxy limit".into());
        }
        pixels += u64::from(w) * u64::from(h);
        if pixels > MAX_BROWSER_PIXELS {
            return Err("Browser still project exceeds its decoded pixel budget".into());
        }
        let png = encode_png(&Frame {
            width: w,
            height: h,
            rgba: source.rgba.clone(),
        })
        .map_err(|e| e.to_string())?;
        if output.len().saturating_add(12).saturating_add(png.len()) > MAX_BROWSER_BUNDLE {
            return Err("Browser still project exceeds 64 MiB".into());
        }
        output.extend_from_slice(&media.id.0.to_le_bytes());
        output.extend_from_slice(&(png.len() as u32).to_le_bytes());
        output.extend_from_slice(&png);
    }
    Ok(output)
}

/// Validates the entire file before callers replace a project or write any derivatives.
pub(crate) fn decode_browser_bundle(
    bytes: &[u8],
) -> Result<(picasso_core::Project, Vec<BrowserStill>), String> {
    use picasso_core::{MediaId, MediaSource, Project};
    use std::{
        collections::BTreeSet,
        io::{Cursor, Read},
    };
    if !is_browser_bundle(bytes) || bytes.len() > MAX_BROWSER_BUNDLE {
        return Err("Invalid or oversized browser still bundle".into());
    }
    let mut reader = Cursor::new(&bytes[BROWSER_MAGIC.len()..]);
    let u32read = |r: &mut Cursor<&[u8]>| -> Result<u32, String> {
        let mut b = [0; 4];
        r.read_exact(&mut b)
            .map_err(|_| "Truncated browser still bundle".to_string())?;
        Ok(u32::from_le_bytes(b))
    };
    let take = |r: &mut Cursor<&[u8]>, len: usize| -> Result<Vec<u8>, String> {
        let left = r.get_ref().len().saturating_sub(r.position() as usize);
        if len > left {
            return Err("Truncated browser still bundle".into());
        }
        let mut b = vec![0; len];
        r.read_exact(&mut b).map_err(|e| e.to_string())?;
        Ok(b)
    };
    let json_len = u32read(&mut reader)? as usize;
    let json = take(&mut reader, json_len)?;
    let project =
        Project::from_json(std::str::from_utf8(&json).map_err(|_| "Invalid project text")?)
            .map_err(|e| e.to_string())?;
    if project.media.iter().any(|m| {
        matches!(
            m.source,
            MediaSource::Video { .. } | MediaSource::Audio { .. }
        )
    }) {
        return Err(
            "Browser still bundles cannot contain external audio or video references".into(),
        );
    }
    let expected: BTreeSet<_> = project
        .media
        .iter()
        .filter(|m| matches!(m.source, MediaSource::Image { .. }))
        .map(|m| m.id)
        .collect();
    let count = u32read(&mut reader)? as usize;
    if count == 0 || count > MAX_BROWSER_STILLS || count != expected.len() {
        return Err("Browser still bundle does not cover every image media item".into());
    }
    let mut seen = BTreeSet::new();
    let mut images = Vec::with_capacity(count);
    let mut pixels = 0u64;
    for _ in 0..count {
        let mut b = [0; 8];
        reader
            .read_exact(&mut b)
            .map_err(|_| "Truncated image ID".to_string())?;
        let id = MediaId(u64::from_le_bytes(b));
        if !expected.contains(&id) || !seen.insert(id) {
            return Err("Unknown or duplicated browser still ID".into());
        }
        let len = u32read(&mut reader)? as usize;
        if len > 8 * 1024 * 1024 {
            return Err("Embedded browser PNG is too large".into());
        }
        let png = take(&mut reader, len)?;
        // Inspect PNG IHDR before allocating pixels; no alternate codecs or huge PNG bombs.
        if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
            return Err("Invalid embedded browser PNG".into());
        }
        let width = u32::from_be_bytes(png[16..20].try_into().map_err(|_| "PNG width")?);
        let height = u32::from_be_bytes(png[20..24].try_into().map_err(|_| "PNG height")?);
        if width == 0 || height == 0 || width > 1280 || height > 720 {
            return Err("Embedded browser PNG exceeds proxy dimensions".into());
        }
        pixels += u64::from(width) * u64::from(height);
        if pixels > MAX_BROWSER_PIXELS {
            return Err("Browser still bundle exceeds decoded pixel budget".into());
        }
        let decoded = picasso_render::Decoded::from_bytes(&png).map_err(|e| e.to_string())?;
        if (decoded.width, decoded.height) != (width, height) {
            return Err("Embedded PNG dimension mismatch".into());
        }
        images.push(BrowserStill { id, png, decoded });
    }
    if reader.position() as usize != reader.get_ref().len() {
        return Err("Unexpected trailing browser bundle data".into());
    }
    Ok((project, images))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn materialize_browser_stills(
    project: &mut picasso_core::Project,
    images: &[BrowserStill],
    root: &std::path::Path,
) -> Result<Vec<MediaMetadata>, String> {
    use std::{
        io::Write,
        sync::atomic::{AtomicU64, Ordering},
    };
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let folder = root.join(format!(
        "browser-{now}-{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
    let result = (|| {
        let mut facts = Vec::new();
        for still in images {
            let path = folder.join(format!("media-{}.png", still.id.0));
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| e.to_string())?;
            file.write_all(&still.png).map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
            let media = project
                .media
                .iter_mut()
                .find(|m| m.id == still.id)
                .ok_or("Missing browser media")?;
            let path = path.to_string_lossy().into_owned();
            media.source = picasso_core::MediaSource::Image { path: path.clone() };
            facts.push(MediaMetadata::image(
                still.id.0,
                &path,
                still.decoded.width,
                still.decoded.height,
            ));
        }
        Ok(facts)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&folder);
    }
    result
}

#[cfg(test)]
mod browser_tests {
    use super::*;
    use picasso_core::{Command, MediaSource, Outcome, Project};
    use picasso_render::{Decoded, MediaCache};
    #[test]
    fn browser_stills_are_portable_and_invalid_bundle_is_refused() {
        let mut project = Project::new("browser test");
        project.width = 2;
        project.height = 1;
        let track = project.tracks[0].id;
        let Outcome::Media(id) = Command::AddMedia {
            name: "red".into(),
            source: MediaSource::Image {
                path: "not-a-disk-path.png".into(),
            },
            length: None,
            default_duration: 24,
        }
        .apply(&mut project)
        .unwrap() else {
            panic!("media")
        };
        Command::AddClip {
            track,
            media: id,
            start: 0,
            duration: Some(24),
            with_sound: false,
        }
        .apply(&mut project)
        .unwrap();
        let mut cache = MediaCache::new();
        cache.insert(
            id,
            Decoded {
                width: 2,
                height: 1,
                rgba: vec![255, 0, 0, 255, 0, 255, 0, 255],
            },
        );
        let json = project.to_json().unwrap();
        let bundle = encode_browser_bundle(&project, &cache, &json).unwrap();
        assert!(is_browser_bundle(&bundle));
        if let Some(path) = std::env::var_os("PICASSO_WEB_BUNDLE_FIXTURE") {
            std::fs::write(path, &bundle).unwrap();
        }
        let (mut reopened, stills) = decode_browser_bundle(&bundle).unwrap();
        assert_eq!(reopened.to_json().unwrap(), json);
        assert_eq!(stills[0].decoded.rgba, cache.get(id).unwrap().rgba);
        assert!(decode_browser_bundle(&bundle[..bundle.len() - 1]).is_err());
        let mut trailing = bundle.clone();
        trailing.push(0);
        assert!(decode_browser_bundle(&trailing).is_err());
        assert!(encode_browser_bundle(&project, &MediaCache::new(), &json).is_err());
        #[cfg(not(target_arch = "wasm32"))]
        {
            let root = std::env::temp_dir()
                .join(format!("picasso-web-bundle-test-{}", std::process::id()));
            let facts = materialize_browser_stills(&mut reopened, &stills, &root).unwrap();
            assert_eq!(facts.len(), 1);
            let MediaSource::Image { path } = &reopened.media(id).unwrap().source else {
                panic!("still")
            };
            assert_eq!(
                Decoded::from_bytes(&std::fs::read(path).unwrap())
                    .unwrap()
                    .rgba,
                cache.get(id).unwrap().rgba
            );
            let _ = std::fs::remove_dir_all(root);
            let ctx = egui::Context::default();
            let mut app = crate::app::StudioApp::new(&ctx);
            app.open_bytes("browser.picasso", None, bundle.clone());
            assert_eq!(app.project().name, "browser test");
            let picture = picasso_render::render_frame(app.project(), &app.cache, 0, 2, 1).unwrap();
            assert_eq!(picture.rgba, cache.get(id).unwrap().rgba);
            let original = app.project().to_json().unwrap();
            app.open_bytes("bad.picasso", None, trailing.clone());
            assert_eq!(app.project().to_json().unwrap(), original);
            if let Some(path) = app.project().media(id).and_then(|m| {
                if let MediaSource::Image { path } = &m.source {
                    Some(std::path::PathBuf::from(path))
                } else {
                    None
                }
            }) {
                if let Some(folder) = path.parent() {
                    let _ = std::fs::remove_dir_all(folder);
                }
            }
        }
    }
}
