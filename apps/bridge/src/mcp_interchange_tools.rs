//! Explicitly scoped, metadata-only interchange. External locators are never opened.
use super::{object, size, string, tool, Result, Workspace, MAX_HISTORY_BYTES, MAX_PROJECT};
use picasso_core::otio::{OtioClip, OtioMedia, OtioTimeline};
use picasso_core::{
    Command, ImportedClip, ImportedTrack, MediaId, MediaSource, Outcome, Project, TrackKind,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_CLIPS: usize = 1024;
const MAX_INPUT: u64 = 8 * 1024 * 1024;

pub(super) fn tools() -> Vec<Value> {
    let path = json!({"type":"string","description":"Explicit workspace-relative .otio, .xml or .aaf file"});
    let rev = json!({"type":"integer","minimum":0});
    let mapping = json!({"type":"array","maxItems":1024,"items":{"type":"object","properties":{"reference":{"type":"integer","minimum":1},"media":{"type":"integer","minimum":1}},"required":["reference","media"],"additionalProperties":false}});
    vec![
        tool(
            "inspect_interchange",
            "Read timeline metadata only; list source references and IDs for explicit mapping. No source media is opened.",
            object(
                vec![("path", path.clone()), ("revision", rev.clone())],
                vec!["path", "revision"],
            ),
            true,
        ),
        tool(
            "import_interchange",
            "Import a timeline as one native undo step, using explicit existing scoped media IDs from inspect_interchange. Unmapped sources remain offline with no locator. No source decoder is invoked.",
            object(
                vec![
                    ("path", path.clone()),
                    ("revision", rev.clone()),
                    ("mappings", mapping),
                    (
                        "fingerprint",
                        json!({"type":"string","description":"Fingerprint returned by inspect_interchange; required when mapping references"}),
                    ),
                    ("allow_omissions", json!({"type":"boolean","default":false})),
                ],
                vec!["path", "revision"],
            ),
            false,
        ),
        tool(
            "export_interchange",
            "Export active timeline metadata to a new .otio, .xml or .aaf file. No source decoder invoked. Reject external/offline locators; report unsupported interchange items.",
            object(
                vec![
                    ("path", path),
                    ("revision", rev),
                    ("allow_omissions", json!({"type":"boolean","default":false})),
                ],
                vec!["path", "revision"],
            ),
            false,
        ),
    ]
}

#[derive(Clone, Debug)]
struct Ref {
    key: String,
    name: String,
    kinds: Vec<TrackKind>,
}
fn key(c: &OtioClip) -> Option<String> {
    match &c.media {
        OtioMedia::File { path } => Some(format!("file:{path}")),
        OtioMedia::Missing => Some(format!("missing:{}", c.media_name)),
        _ => None,
    }
}
fn collect(
    t: &OtioTimeline,
    refs: &mut Vec<Ref>,
    count: &mut usize,
    skipped: &mut usize,
) -> Result<()> {
    *skipped = skipped.saturating_add(t.skipped);
    for tr in &t.tracks {
        for c in &tr.clips {
            *count += 1;
            if *count > MAX_CLIPS {
                return Err("Interchange clip limit exceeded (1024)".into());
            }
            if let OtioMedia::Nested(n) = &c.media {
                collect(n, refs, count, skipped)?;
            }
            if let Some(key) = key(c) {
                if let Some(r) = refs.iter_mut().find(|r| r.key == key) {
                    if !r.kinds.contains(&tr.kind) {
                        r.kinds.push(tr.kind);
                    }
                } else {
                    refs.push(Ref {
                        key,
                        name: c.media_name.clone(),
                        kinds: vec![tr.kind],
                    });
                }
            }
        }
    }
    Ok(())
}
fn format(name: &str) -> Result<&str> {
    Path::new(name)
        .extension()
        .and_then(|x| x.to_str())
        .filter(|x| matches!(*x, "otio" | "xml" | "aaf"))
        .ok_or("Expected .otio, .xml or .aaf".into())
}
fn read(w: &Workspace, a: &Value) -> Result<(OtioTimeline, Vec<Ref>, usize, usize, String)> {
    w.check_revision(a)?;
    let name = string(a, "path")?;
    let ext = format(name)?;
    let f = w.open_scoped_read(&w.path(name, ext, true)?)?;
    let mut bytes = Vec::new();
    f.take(MAX_INPUT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err("Interchange metadata exceeds 8 MB".into());
    }
    let fps = w.session()?.project().fps;
    let t = match ext {
        "otio" => picasso_core::otio::read_otio(
            std::str::from_utf8(&bytes).map_err(|_| "Invalid UTF-8")?,
            fps,
        ),
        "xml" => picasso_core::xmeml::read_xmeml(
            std::str::from_utf8(&bytes).map_err(|_| "Invalid UTF-8")?,
            fps,
        ),
        _ => picasso_aaf::read_aaf(&bytes, fps),
    }?;
    let (mut refs, mut count, mut skipped) = (Vec::new(), 0, 0);
    collect(&t, &mut refs, &mut count, &mut skipped)?;
    if count == 0 {
        return Err("No importable clips found".into());
    }
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hash);
    Ok((t, refs, count, skipped, format!("{:016x}", hash.finish())))
}
fn scoped(w: &Workspace, path: &str) -> Result<PathBuf> {
    let p = Path::new(path);
    let rel = if p.is_absolute() {
        p.strip_prefix(&w.root)
            .map_err(|_| "Media outside workspace")?
    } else {
        p
    };
    let name = rel.to_str().ok_or("Invalid media path")?;
    let ext = rel
        .extension()
        .and_then(|s| s.to_str())
        .ok_or("Invalid media extension")?;
    if !matches!(
        ext.to_ascii_lowercase().as_str(),
        "mov"
            | "mp4"
            | "mkv"
            | "avi"
            | "mxf"
            | "webm"
            | "wav"
            | "aif"
            | "aiff"
            | "flac"
            | "ogg"
            | "mp3"
            | "m4a"
            | "png"
            | "jpg"
            | "jpeg"
            | "tif"
            | "tiff"
            | "bmp"
            | "webp"
            | "exr"
            | "dpx"
            | "gif"
    ) {
        return Err("Unsupported scoped media extension".into());
    }
    w.path(name, ext, true)
}
fn locator(s: &MediaSource) -> Option<&str> {
    match s {
        MediaSource::Video { path } | MediaSource::Audio { path } | MediaSource::Image { path } => {
            Some(path)
        }
        _ => None,
    }
}

struct Build<'a> {
    refs: &'a [Ref],
    mapped: BTreeMap<usize, MediaId>,
    draft: Project,
    commands: Vec<Command>,
    offline: usize,
    expected: usize,
}
impl Build<'_> {
    fn run(&mut self, c: Command) -> Result<Outcome> {
        let out = c
            .clone()
            .apply(&mut self.draft)
            .map_err(|e| e.to_string())?;
        self.commands.push(c);
        Ok(out)
    }
    fn media(&mut self, c: &OtioClip, kind: TrackKind) -> Result<MediaId> {
        let source = match &c.media {
            OtioMedia::Generated(s)
                if locator(s).is_none() && !matches!(s, MediaSource::Compound { .. }) =>
            {
                s.clone()
            }
            OtioMedia::File { .. } | OtioMedia::Missing => {
                let k = key(c).ok_or("Missing source reference")?;
                let i = self
                    .refs
                    .iter()
                    .position(|r| r.key == k)
                    .ok_or("Unknown source reference")?
                    + 1;
                if let Some(m) = self.mapped.get(&i) {
                    return Ok(*m);
                }
                self.offline += 1;
                // Empty locator cannot resolve to a file, protocol or traversal when later opened.
                if kind == TrackKind::Audio {
                    MediaSource::Audio {
                        path: String::new(),
                    }
                } else {
                    MediaSource::Video {
                        path: String::new(),
                    }
                }
            }
            _ => return Err("Unsupported generated source".into()),
        };
        let span = if c.freeze {
            1
        } else {
            (c.duration as f64 * f64::from(c.speed)).ceil() as u64
        };
        let end = c.source_in.checked_add(span).ok_or("Invalid source span")?;
        let length = locator(&source).map(|_| c.available.unwrap_or(end).max(end).max(1));
        match self.run(Command::AddMedia {
            name: c.media_name.chars().take(200).collect(),
            source,
            length,
            default_duration: c.duration.max(1),
        })? {
            Outcome::Media(id) => Ok(id),
            _ => Err("Media creation failed".into()),
        }
    }
    fn tracks(&mut self, t: &OtioTimeline) -> Result<Vec<ImportedTrack>> {
        let mut tracks = Vec::new();
        for tr in &t.tracks {
            let mut clips = Vec::new();
            for c in &tr.clips {
                let id = if let OtioMedia::Nested(n) = &c.media {
                    let inner = self.tracks(n)?;
                    let span = if c.freeze {
                        1
                    } else {
                        (c.duration as f64 * f64::from(c.speed)).ceil() as u64
                    };
                    let length = c.available.unwrap_or(c.source_in.saturating_add(span));
                    match self.run(Command::ImportCompound {
                        name: display_name(&n.name, "Nested timeline"),
                        tracks: inner,
                        markers: n.markers.clone(),
                        length,
                    })? {
                        Outcome::Media(id) => id,
                        _ => return Err("Compound creation failed".into()),
                    }
                } else {
                    self.media(c, tr.kind)?
                };
                self.expected += 1;
                clips.push(ImportedClip {
                    media: id,
                    name: display_name(&c.name, "Imported clip"),
                    start: c.record,
                    source_in: c.source_in,
                    duration: c.duration,
                    speed: c.speed,
                    reverse: c.reverse,
                    freeze: c.freeze,
                    enabled: c.enabled,
                    picture_only: c.picture_only,
                    audio_gain_db: c.audio_gain_db,
                    transition: c.transition,
                });
            }
            tracks.push(ImportedTrack {
                kind: tr.kind,
                muted: !tr.enabled,
                clips,
            });
        }
        Ok(tracks)
    }
}
fn display_name(name: &str, fallback: &str) -> String {
    if name.trim().is_empty() {
        fallback.into()
    } else {
        name.chars().take(200).collect()
    }
}
fn total(p: &Project) -> usize {
    p.tracks
        .iter()
        .chain(p.timelines.iter().flat_map(|t| t.tracks.iter()))
        .map(|t| t.clips.len())
        .sum()
}
fn import(w: &mut Workspace, a: &Value) -> Result<Value> {
    let (t, refs, _, skipped, fingerprint) = read(w, a)?;
    let s = w.session()?;
    let before = size(s.project())?;
    if w.history_bytes.saturating_add(before) > MAX_HISTORY_BYTES {
        return Err("Session undo memory limit reached; save a snapshot and reopen".into());
    }
    let mut mapped = BTreeMap::new();
    if let Some(list) = a.get("mappings") {
        let list = list.as_array().ok_or("Mappings must be an array")?;
        if !list.is_empty() && a["fingerprint"].as_str() != Some(fingerprint.as_str()) {
            return Err("Interchange file changed or fingerprint missing; inspect it again".into());
        }
        if list.len() > MAX_CLIPS {
            return Err("Too many mappings".into());
        }
        for m in list {
            let i = m["reference"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|i| *i > 0 && *i <= refs.len())
                .ok_or("Unknown reference")?;
            let id = MediaId(m["media"].as_u64().ok_or("Missing media ID")?);
            let item = s.project().media(id).ok_or("Mapped media not found")?;
            scoped(
                w,
                locator(&item.source).ok_or("Map only existing file media")?,
            )?;
            if !refs[i - 1].kinds.iter().all(|k| item.source.fits(*k)) {
                return Err("Mapped media incompatible with source track".into());
            }
            if mapped.insert(i, id).is_some() {
                return Err("Duplicate reference mapping".into());
            }
        }
    }
    let old_count = total(s.project());
    let mut b = Build {
        refs: &refs,
        mapped,
        draft: s.project().clone(),
        commands: Vec::new(),
        offline: 0,
        expected: 0,
    };
    let tracks = b.tracks(&t)?;
    b.run(Command::ImportTimeline {
        name: display_name(&t.name, "Imported timeline"),
        tracks,
        markers: t.markers,
    })?;
    b.draft.validate().map_err(|e| e.to_string())?;
    size(&b.draft)?;
    let placed = total(&b.draft).saturating_sub(old_count);
    let omitted = skipped + b.expected.saturating_sub(placed);
    if omitted > 0 && a["allow_omissions"] != true {
        return Err(format!(
            "{omitted} unsupported or unplaceable items; inspect timeline and explicitly allow omissions to import partial result"
        ));
    }
    w.session
        .as_mut()
        .ok_or("No project")?
        .dispatch_all(b.commands)
        .map_err(|e| e.to_string())?;
    w.history_bytes += before;
    w.revision += 1;
    Ok(
        json!({"project":w.summary()?,"revision":w.revision,"placed":placed,"offline":b.offline,"omitted":omitted}),
    )
}
fn export(w: &Workspace, a: &Value) -> Result<Value> {
    w.check_revision(a)?;
    let name = string(a, "path")?;
    let ext = format(name)?;
    let path = w.path(name, ext, false)?;
    let mut p = w.session()?.project().clone();
    // Normalize explicit scoped locators, never expose arbitrary project source paths.
    for item in &mut p.media {
        match &mut item.source {
            MediaSource::Image { path }
            | MediaSource::Video { path }
            | MediaSource::Audio { path } => {
                if path.is_empty() {
                    return Err(
                        "Offline media must be explicitly relinked before interchange export"
                            .into(),
                    );
                }
                *path = scoped(w, path)?
                    .to_str()
                    .ok_or("Invalid scoped media path")?
                    .to_owned();
            }
            _ => {}
        }
    }
    let (bytes, skipped, retimed, unverified) = match ext {
        "otio" => {
            let out = picasso_core::otio::to_otio_report(&p);
            (out.text.into_bytes(), out.skipped_nested, 0, 0)
        }
        "xml" => {
            let out = picasso_core::xmeml::to_xmeml(&p);
            (out.text.into_bytes(), out.skipped, 0, 0)
        }
        _ => {
            let out = picasso_aaf::to_aaf(&p).map_err(|e| e.to_string())?;
            (
                out.bytes,
                out.skipped,
                out.retimed,
                picasso_aaf::embedded_audio_candidates(&p).len(),
            )
        }
    };
    if skipped + retimed + unverified > 0 && a["allow_omissions"] != true {
        return Err(format!(
            "Export has {skipped} skipped, {retimed} retiming/transition omissions and {unverified} unverified embedded sound sources; explicitly allow omissions for partial export"
        ));
    }
    if bytes.len() > MAX_PROJECT {
        return Err("Interchange output exceeds 8 MB".into());
    }
    w.write_scoped_new(&path, &bytes)?;
    Ok(
        json!({"revision":w.revision,"path":name,"format":ext,"bytes":bytes.len(),"skipped":skipped,"retimed":retimed,"unverified_embedded_sound":unverified,"source_media_decoded":false,"warning":"Native interchange carries supported timeline metadata, not arbitrary plugin/grade state."}),
    )
}
pub(super) fn call(w: &mut Workspace, name: &str, a: &Value) -> Option<Result<Value>> {
    Some(match name{
        "inspect_interchange"=>read(w,a).map(|(t,refs,count,skipped,fingerprint)|json!({"revision":w.revision,"fingerprint":fingerprint,"name":super::short(&t.name),"clips":count,"skipped":skipped,"references":refs.iter().enumerate().map(|(i,r)|json!({"reference":i+1,"name":super::short(&r.name),"track_kinds":r.kinds})).collect::<Vec<_>>()})),
        "import_interchange"=>import(w,a),
        "export_interchange"=>export(w,a),
        _=>return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn workspace() -> (tempfile_stub::Dir, Workspace, MediaId) {
        let d = tempfile_stub::Dir::new();
        // This is intentionally not decodable video. The tool must only check the explicit
        // locator and use native media metadata, never open source payloads.
        std::fs::write(d.0.join("media.mov"), b"not a video").unwrap();
        let mut p = Project::start("Exchange");
        let Outcome::Media(id) = (Command::AddMedia {
            name: "Source".into(),
            source: MediaSource::Video {
                path: d.0.join("media.mov").to_string_lossy().into(),
            },
            length: Some(100),
            default_duration: 20,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        (Command::ImportTimeline {
            name: "Edited".into(),
            tracks: vec![ImportedTrack {
                kind: TrackKind::Video,
                muted: false,
                clips: vec![ImportedClip {
                    media: id,
                    name: "Cut".into(),
                    start: 7,
                    source_in: 3,
                    duration: 20,
                    speed: 1.,
                    reverse: false,
                    freeze: false,
                    enabled: true,
                    picture_only: true,
                    audio_gain_db: None,
                    transition: None,
                }],
            }],
            markers: vec![picasso_core::Marker {
                frame: 12,
                name: "Review".into(),
                color: 2,
            }],
        })
        .apply(&mut p)
        .unwrap();
        let mut w = Workspace::new(&d.0).unwrap();
        w.replace(p, Vec::new()).unwrap();
        (d, w, id)
    }
    #[test]
    fn native_roundtrip_formats_and_undo() {
        for ext in ["otio", "xml", "aaf"] {
            let (d, mut w, id) = workspace();
            let path = format!("roundtrip.{ext}");
            let args = json!({"path":path,"revision":w.revision,"allow_omissions":true});
            assert!(export(&w, &args).is_ok(), "{ext}");
            assert!(export(&w, &args).is_err(), "no overwrite");
            let inspected = call(&mut w, "inspect_interchange", &args).unwrap().unwrap();
            assert_eq!(inspected["references"].as_array().unwrap().len(), 1);
            let revision = w.revision;
            let out = import(
                &mut w,
                &json!({"path":path,"revision":revision,"fingerprint":inspected["fingerprint"],"mappings":[{"reference":1,"media":id.0}]}),
            )
            .unwrap();
            assert_eq!(out["offline"], 0);
            let p = w.session().unwrap().project();
            let c = p.tracks.iter().flat_map(|t| t.clips.iter()).next().unwrap();
            assert_eq!(
                (c.media, c.start, c.source_in, c.duration),
                (id, 7, 3, 20),
                "{ext}"
            );
            assert_eq!(p.markers[0].frame, 12);
            assert!(w.session.as_mut().unwrap().undo());
            assert_eq!(w.session().unwrap().project().timeline_name, "Edited");
            assert!(d.0.join(path).exists());
        }
    }
    #[test]
    fn independent_aaf_and_unmapped_locators_stay_offline() {
        let (d, mut w, _) = workspace();
        std::fs::write(
            d.0.join("external.aaf"),
            include_bytes!("../../../crates/picasso-aaf/tests/data/pyaaf2-edit.aaf"),
        )
        .unwrap();
        let args = json!({"path":"external.aaf","revision":w.revision,"allow_omissions":true});
        let out = import(&mut w, &args).unwrap();
        assert!(out["offline"].as_u64().unwrap() > 0);
        let p = w.session().unwrap().project();
        for c in p.tracks.iter().flat_map(|t| t.clips.iter()) {
            let m = p.media(c.media).unwrap();
            if let Some(path) = locator(&m.source) {
                assert!(path.is_empty());
            }
        }
        let rev = w.revision;
        assert!(import(&mut w, &json!({"path":"../external.aaf","revision":rev})).is_err());
        assert_eq!(w.revision, rev);
    }
    mod tempfile_stub {
        use std::{
            path::PathBuf,
            sync::atomic::{AtomicU64, Ordering},
        };
        pub struct Dir(pub PathBuf);
        impl Dir {
            pub fn new() -> Self {
                static NEXT: AtomicU64 = AtomicU64::new(0);
                let path = std::env::temp_dir().join(format!(
                    "picasso-mcp-exchange-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                std::fs::create_dir(&path).unwrap();
                Self(path)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}
