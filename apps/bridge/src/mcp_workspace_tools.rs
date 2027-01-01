//! Workspace-scoped media discovery, actual still import and native review/output helpers.
use super::{
    object, outcome, page, short, size, string, tool, IsolatedTimelineSource, Result, Workspace,
    MAX_FILE, MAX_HISTORY_BYTES,
};
use picasso_core::{Command, MediaId, MediaSource, Outcome};
use serde_json::{json, Value};
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

fn dir(w: &Workspace, name: &str) -> Result<PathBuf> {
    if name.is_empty() {
        return Ok(w.root.clone());
    }
    if name.len() > 4096 || name.contains(['\\', '\0']) {
        return Err("Choose an ordinary workspace-relative folder".into());
    }
    let mut path = w.root.clone();
    for component in Path::new(name).components() {
        let Component::Normal(part) = component else {
            return Err("Absolute/traversal folder paths are refused".into());
        };
        if part.to_string_lossy().starts_with('.') {
            return Err("Hidden folders are refused".into());
        }
        path.push(part);
        let f = std::fs::symlink_metadata(&path).map_err(|_| "Folder not found")?;
        if !f.is_dir() || f.file_type().is_symlink() {
            return Err("Directory links and non-folders are refused".into());
        }
    }
    let result = path.canonicalize().map_err(|_| "Folder not accessible")?;
    if !result.starts_with(&w.root) {
        return Err("Folder is outside the configured workspace".into());
    }
    Ok(result)
}
fn file_kind(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "mxf" | "avi" => Some("video"),
        "wav" | "flac" | "mp3" | "aac" | "m4a" | "ogg" => Some("audio"),
        "png" | "jpg" | "jpeg" => Some("image"),
        "picasso" => Some("project"),
        "otio" | "xml" | "aaf" | "edl" => Some("interchange"),
        _ => None,
    }
}
fn scoped_media(w: &Workspace, source: &MediaSource) -> (String, Option<String>) {
    let path = match source {
        MediaSource::Image { path } | MediaSource::Video { path } | MediaSource::Audio { path } => {
            path
        }
        _ => return ("native_generated_or_compound".into(), None),
    };
    let raw = Path::new(path);
    let relative = if raw.is_absolute() {
        match raw.strip_prefix(&w.root) {
            Ok(p) => p,
            Err(_) => return ("outside_workspace".into(), None),
        }
    } else {
        raw
    };
    let Some(relative) = relative.to_str() else {
        return ("unavailable_or_unsafe".into(), None);
    };
    let Some(ext) = Path::new(relative).extension().and_then(|e| e.to_str()) else {
        return ("unavailable_or_unsafe".into(), None);
    };
    match w
        .path(relative, ext, true)
        .and_then(|path| w.open_scoped_read(&path))
    {
        Ok(_) => ("scoped_file_present".into(), Some(relative.to_string())),
        Err(_) => ("unavailable_or_unsafe".into(), None),
    }
}
fn media_info(w: &Workspace, id: MediaId) -> Result<Value> {
    let p = w.session()?.project();
    let m = p.media(id).ok_or("Unknown media ID")?;
    let (state, path) = scoped_media(w, &m.source);
    let mut usage = 0usize;
    for t in p
        .tracks
        .iter()
        .chain(p.timelines.iter().flat_map(|t| t.tracks.iter()))
    {
        usage += t.clips.iter().filter(|c| c.media == id).count();
    }
    let facts=w.metadata.iter().find(|f|super::metadata_matches(f,m)).map(|f|json!({"width":f.width,"height":f.height,"fps":f.fps,"duration_us":f.duration_us,"video_codec":f.video_codec.as_deref().map(short),"audio_codec":f.audio_codec.as_deref().map(short),"file_size":f.file_size}));
    Ok(
        json!({"id":id.0,"name":short(&m.name),"kind":picasso_core::media_kind(&m.source),"declared_length_frames":m.length,"default_duration":m.default_duration,"bin":m.bin,"timecode":m.timecode.as_deref().map(short),"file_status":state,"workspace_path":path,"clip_references":usage,"facts":facts,"facts_are_saved_metadata":true}),
    )
}
fn run(w: &mut Workspace, name: &str, a: &Value) -> Result<Value> {
    match name {
        "list_workspace_media" => {
            let rel = a["folder"].as_str().unwrap_or("");
            let folder = dir(w, rel)?;
            let (skip, limit) = page(a);
            let mut entries = Vec::new();
            for (name, is_dir, bytes) in w.scope.list(&folder)? {
                let path = if rel.is_empty() {
                    name.clone()
                } else {
                    format!("{}/{}", rel.trim_end_matches('/'), name)
                };
                if is_dir {
                    entries.push(json!({"path":path,"kind":"folder"}));
                } else if let Some(kind) = file_kind(Path::new(&name)) {
                    entries.push(json!({"path":path,"kind":kind,"bytes":bytes}));
                }
            }
            entries.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
            let total = entries.len();
            let items: Vec<_> = entries.into_iter().skip(skip).take(limit).collect();
            Ok(
                json!({"folder":rel,"total":total,"offset":skip,"items":items,"scope":"non-recursive, supported media and project files only; no file contents read"}),
            )
        }
        "inspect_media" => {
            let id = a["media"].as_u64().ok_or("Missing media ID")?;
            Ok(json!({"revision":w.revision,"media":media_info(w,MediaId(id))?}))
        }
        "check_project_media" => {
            let p = w.session()?.project();
            let mut checked = p.clone();
            checked.validate().map_err(|e| e.to_string())?;
            let would_normalize = checked != *p;
            let (skip, limit) = page(a);
            let mut present = 0;
            let mut outside = 0;
            let mut missing = 0;
            let mut native = 0;
            for m in &p.media {
                let (status, _) = scoped_media(w, &m.source);
                match status.as_str() {
                    "scoped_file_present" => present += 1,
                    "outside_workspace" => outside += 1,
                    "native_generated_or_compound" => native += 1,
                    _ => missing += 1,
                }
            }
            let items = p
                .media
                .iter()
                .skip(skip)
                .take(limit)
                .map(|m| media_info(w, m.id))
                .collect::<Result<Vec<_>>>()?;
            Ok(
                json!({"revision":w.revision,"structurally_valid":true,"would_normalize":would_normalize,"total":p.media.len(),"scoped_present":present,"outside_workspace":outside,"unavailable_or_unsafe":missing,"generated_or_compound":native,"offset":skip,"items":items,"note":"File presence, not decode or render certification; unscoped paths never inspected."}),
            )
        }
        "import_still" => {
            w.check_revision(a)?;
            let relative = string(a, "path")?;
            let ext = Path::new(relative)
                .extension()
                .and_then(|v| v.to_str())
                .ok_or("Choose PNG/JPEG")?;
            let format = match ext.to_ascii_lowercase().as_str() {
                "png" => image::ImageFormat::Png,
                "jpg" | "jpeg" => image::ImageFormat::Jpeg,
                _ => return Err("Choose PNG/JPEG".into()),
            };
            let path = w.path(relative, ext, true)?;
            let mut data = Vec::new();
            let file = w.open_scoped_read(&path)?;
            if file.metadata().map_err(|e| e.to_string())?.len() > MAX_FILE {
                return Err("Image exceeds 64 MiB input budget".into());
            }
            file.take(MAX_FILE + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.len() as u64 > MAX_FILE {
                return Err("Image exceeds 64 MiB input budget".into());
            }
            let (width, height) =
                image::ImageReader::with_format(std::io::Cursor::new(&data), format)
                    .into_dimensions()
                    .map_err(|e| e.to_string())?;
            if width == 0
                || height == 0
                || width > 4096
                || height > 4096
                || u64::from(width) * u64::from(height) > 16_777_216
            {
                return Err("Image exceeds the decoded pixel budget".into());
            }
            let _pixels = image::ImageReader::with_format(std::io::Cursor::new(&data), format)
                .decode()
                .map_err(|e| e.to_string())?;
            let name = string(a, "name")?;
            if name.trim().is_empty() || name.len() > 240 {
                return Err("Choose a non-empty image name".into());
            }
            let duration = a["duration_frames"]
                .as_u64()
                .filter(|v| *v > 0 && *v <= 1_000_000)
                .ok_or("Choose a still duration of 1–1,000,000 timeline frames")?;
            let path = path
                .to_str()
                .ok_or("Image path is not representable as UTF-8")?
                .to_owned();
            let cmd = Command::AddMedia {
                name: name.into(),
                source: MediaSource::Image { path: path.clone() },
                length: None,
                default_duration: duration,
            };
            let before = size(w.session()?.project())?;
            if w.history_bytes.saturating_add(before) > MAX_HISTORY_BYTES {
                return Err("Session undo memory limit reached; save a snapshot and reopen".into());
            }
            let mut draft = w.session()?.project().clone();
            cmd.clone().apply(&mut draft).map_err(|e| e.to_string())?;
            draft.validate().map_err(|e| e.to_string())?;
            size(&draft)?;
            let result = w
                .session
                .as_mut()
                .ok_or("No project")?
                .dispatch(cmd)
                .map_err(|e| e.to_string())?;
            let Outcome::Media(id) = result else {
                return Err("Image registration failed".into());
            };
            w.metadata.retain(|m| m.media != id.0);
            w.metadata.push(picasso_media::MediaMetadata::image(
                id.0, &path, width, height,
            ));
            w.history_bytes += before;
            w.revision += 1;
            Ok(
                json!({"revision":w.revision,"result":outcome(&Outcome::Media(id)),"decoded_verified":true,"width":width,"height":height,"duration_frames":duration}),
            )
        }
        "export_frame_png" => {
            w.check_revision(a)?;
            let p = w.session()?.project();
            let at = a["frame"]
                .as_u64()
                .filter(|v| *v < p.duration())
                .ok_or("Frame lies outside timeline")?;
            let (width, height) = (p.width, p.height);
            if width == 0 || height == 0 || width > 3840 || height > 2160 {
                return Err("Frame export supports native sizes through 3840 × 2160".into());
            }
            let path = w.path(string(a, "path")?, "png", false)?;
            let cache = w.safe_render_cache(None)?;
            let (frame, exact) = picasso_render::render_frame_exact(p, &cache, at, width, height)
                .map_err(|e| e.to_string())?;
            if !exact {
                return Err("A source or effect cannot produce the requested exact frame".into());
            }
            let png = picasso_render::encode_png(&frame).map_err(|e| e.to_string())?;
            if png.len() as u64 > MAX_FILE {
                return Err("PNG exceeds output budget".into());
            }
            w.write_scoped_new(&path, &png)?;
            Ok(
                json!({"revision":w.revision,"output":string(a,"path")?,"frame":at,"width":width,"height":height,"bytes":png.len(),"source":"native compositor"}),
            )
        }
        "review_contact_sheet" => {
            w.check_revision(a)?;
            let p = w.session()?.project();
            let frames = a["frames"]
                .as_array()
                .filter(|v| (2..=6).contains(&v.len()))
                .ok_or("Choose 2–6 timeline frame numbers")?;
            let at = frames
                .iter()
                .map(|v| {
                    v.as_u64()
                        .filter(|n| *n < p.duration())
                        .ok_or("A frame lies outside the timeline")
                })
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let is_video = a["isolated_video_review"].as_bool().unwrap_or(false);
            if is_video && !super::video::available() {
                return Err("Isolated video preview unavailable on this system".into());
            }
            let source = is_video.then(|| Arc::new(IsolatedTimelineSource::new()));
            let cache = w.safe_render_cache(source.as_ref())?;
            let scale = (320.0 / f64::from(p.width.max(1))).min(240.0 / f64::from(p.height.max(1)));
            let tile_w = (f64::from(p.width) * scale).round().clamp(2.0, 320.0) as u32;
            let tile_h = (f64::from(p.height) * scale).round().clamp(2.0, 240.0) as u32;
            let cols = if at.len() > 4 { 3usize } else { 2usize };
            let rows = at.len().div_ceil(cols);
            let width = tile_w as usize * cols;
            let height = tile_h as usize * rows;
            let mut rgba = vec![0u8; width * height * 4];
            for px in rgba.chunks_exact_mut(4) {
                px[3] = 255;
            }
            for (i, &n) in at.iter().enumerate() {
                let (f, exact) = picasso_render::render_frame_exact(p, &cache, n, tile_w, tile_h)
                    .map_err(|e| e.to_string())?;
                if !exact {
                    return Err("A requested timeline frame could not render".into());
                }
                for y in 0..tile_h as usize {
                    let from = y * tile_w as usize * 4;
                    let to =
                        ((i / cols * tile_h as usize + y) * width + i % cols * tile_w as usize) * 4;
                    rgba[to..to + tile_w as usize * 4]
                        .copy_from_slice(&f.rgba[from..from + tile_w as usize * 4]);
                }
            }
            if let Some(s) = source {
                s.check()?;
            }
            let png = picasso_render::encode_png(&picasso_render::Frame {
                width: width as u32,
                height: height as u32,
                rgba,
            })
            .map_err(|e| e.to_string())?;
            Ok(
                json!({"revision":w.revision,"frames_row_major":at,"columns":cols,"rows":rows,"width":width,"height":height,"isolated_video_review":is_video,"source_timing":if is_video{"approximate timestamp seek, visual review only"}else{"native generated/still render"},"_mcp_image":picasso_core::base64::encode(&png)}),
            )
        }
        _ => Err("Unknown workspace tool".into()),
    }
}
pub(super) fn call(w: &mut Workspace, name: &str, a: &Value) -> Option<Result<Value>> {
    matches!(
        name,
        "list_workspace_media"
            | "inspect_media"
            | "check_project_media"
            | "import_still"
            | "export_frame_png"
            | "review_contact_sheet"
    )
    .then(|| run(w, name, a))
}
pub(super) fn tools() -> Vec<Value> {
    let path = json!({"type":"string","maxLength":4096});
    let rev = json!({"type":"integer","minimum":0});
    let id = json!({"type":"integer","minimum":1});
    let page_args = || {
        vec![
            ("offset", json!({"type":"integer","minimum":0})),
            ("limit", json!({"type":"integer","minimum":1,"maximum":100})),
        ]
    };
    let mut folder = page_args();
    folder.push(("folder", path.clone()));
    vec![tool("list_workspace_media","Discover supported media, project and interchange files directly inside an explicitly selected workspace folder. No recursive traversal or file contents.",object(folder,vec![]),true),
    tool("inspect_media","Read one active project media item, scoped file presence, retained metadata and count of actual clip references. Never inspect unscoped paths.",object(vec![("media",id)],vec!["media"]),true),
    tool("check_project_media","Validate project structure and check for scoped missing/offline or outside-workspace media. File presence only, not decode certification.",object(page_args(),vec![]),true),
    tool("import_still","Decode actual scoped PNG/JPEG pixels before registering image metadata and default timeline duration. Original is untouched.",object(vec![("revision",rev.clone()),("path",path.clone()),("name",json!({"type":"string","maxLength":240})),("duration_frames",json!({"type":"integer","minimum":1,"maximum":1000000}))],vec!["revision","path","name","duration_frames"]),false),
    tool("export_frame_png","Render a lossless native-resolution PNG (up to 3840x2160) from scoped generated/still-image project using actual native grade/effects. New file only; not video/audio containers or OpenFX.",object(vec![("revision",rev.clone()),("frame",json!({"type":"integer","minimum":0})),("path",path)],vec!["revision","frame","path"]),false),
    tool("review_contact_sheet","Render 2–6 actual timeline frames into a row-major PNG contact sheet for visual review. Optional isolated MP4/MOV review uses approximate timestamps, no audio/plugins; defaults to exact generated/still rendering.",object(vec![("revision",rev),("frames",json!({"type":"array","minItems":2,"maxItems":6,"items":{"type":"integer","minimum":0}})),("isolated_video_review",json!({"type":"boolean","default":false}))],vec!["revision","frames"]),true)]
}
