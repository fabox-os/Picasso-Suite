//! Local MCP stdio endpoint. Only explicitly named files under a required workspace may be
//! opened; edits are in-memory native commands and output always goes to a new file.
#[path = "mcp_asr_tools.rs"]
mod asr_tools;
#[path = "mcp_audio_tools.rs"]
mod audio_tools;
#[path = "mcp_caption_tools.rs"]
mod caption_tools;
#[path = "mcp_color_tools.rs"]
mod color_tools;
#[path = "mcp_delivery_tools.rs"]
mod delivery;
#[path = "mcp_edit_tools.rs"]
mod edit_tools;
#[path = "mcp_interchange_tools.rs"]
mod interchange;
#[path = "mcp_scope.rs"]
mod scope;
#[path = "mcp_video.rs"]
mod video;
#[path = "mcp_workspace_tools.rs"]
mod workspace_tools;

use picasso_core::{Command, MediaId, Outcome, Project, Session};
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_MESSAGE: u64 = 512 * 1024;
const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_PROJECT: usize = 8 * 1024 * 1024;
const MAX_HISTORY_BYTES: usize = 128 * 1024 * 1024;
const MAX_EDITS: usize = 64;

type Result<T> = std::result::Result<T, String>;

struct Workspace {
    root: PathBuf,
    scope: scope::Scope,
    session: Option<Session>,
    metadata: Vec<picasso_media::MediaMetadata>,
    revision: u64,
    history_bytes: usize,
    initialized: bool,
}

impl Workspace {
    fn new(root: &Path) -> Result<Self> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        if !root.is_dir() {
            return Err("Workspace must be an existing directory".into());
        }
        let scope = scope::Scope::new(&root)?;
        Ok(Self {
            root,
            scope,
            session: None,
            metadata: Vec::new(),
            revision: 0,
            history_bytes: 0,
            initialized: false,
        })
    }

    /// Reject absolute, traversal, hidden, and symlink components; output must be new.
    fn path(&self, name: &str, extension: &str, existing: bool) -> Result<PathBuf> {
        if name.is_empty() || name.len() > 4096 || name.contains(['\\', '\0']) {
            return Err("Choose a workspace-relative file path".into());
        }
        let rel = Path::new(name);
        if rel.extension().and_then(|x| x.to_str()) != Some(extension) {
            return Err(format!("Expected a .{extension} file"));
        }
        let components: Vec<_> = rel.components().collect();
        let mut path = self.root.clone();
        for (i, c) in components.iter().enumerate() {
            let Component::Normal(part) = c else {
                return Err("Only workspace-relative paths are allowed".into());
            };
            if part.to_string_lossy().starts_with('.') {
                return Err("Hidden paths are not allowed".into());
            }
            path.push(part);
            let final_component = i + 1 == components.len();
            match std::fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => {
                    return Err("Symbolic links are not allowed".into())
                }
                Ok(m) if !final_component && m.is_dir() => {}
                Ok(m) if final_component && existing && m.is_file() => {}
                Err(e)
                    if final_component && !existing && e.kind() == std::io::ErrorKind::NotFound => {
                }
                _ => {
                    return Err(if existing {
                        "Missing or invalid workspace file"
                    } else {
                        "Output must be a new file in an existing workspace directory"
                    }
                    .into())
                }
            }
        }
        let check = if existing {
            path.as_path()
        } else {
            path.parent().ok_or("Missing output parent")?
        };
        if !check
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(&self.root)
        {
            return Err("Path is outside workspace".into());
        }
        Ok(path)
    }

    pub(super) fn open_scoped_read(&self, path: &Path) -> Result<std::fs::File> {
        self.scope.open_read(path)
    }
    pub(super) fn write_scoped_new(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.scope.write_new(path, bytes)
    }

    fn session(&self) -> Result<&Session> {
        self.session
            .as_ref()
            .ok_or("Open or create a project first".into())
    }
    fn check_revision(&self, a: &Value) -> Result<()> {
        if a["revision"].as_u64() != Some(self.revision) {
            return Err("Project revision changed; inspect it again".into());
        }
        Ok(())
    }
    fn check_switch(&self, a: &Value) -> Result<()> {
        if self.session.as_ref().is_some_and(Session::is_dirty)
            && a["discard_unsaved"].as_bool() != Some(true)
        {
            return Err(
                "Unsaved in-memory edits; save a snapshot first or explicitly set discard_unsaved"
                    .into(),
            );
        }
        Ok(())
    }
    fn replace(
        &mut self,
        project: Project,
        metadata: Vec<picasso_media::MediaMetadata>,
    ) -> Result<Value> {
        size(&project)?;
        self.session = Some(Session::new(project));
        self.metadata = metadata;
        self.revision += 1;
        self.history_bytes = 0;
        self.summary()
    }
    fn summary(&self) -> Result<Value> {
        let s = self.session()?;
        let p = s.project();
        Ok(
            json!({"revision":self.revision,"name":short(&p.name),"timeline":short(&p.timeline_name),"timeline_id":p.timeline_id,
            "width":p.width,"height":p.height,"fps":{"num":p.fps.num,"den":p.fps.den},
            "duration_frames":p.duration(),"duration_timecode":p.fps.timecode(p.duration()),
            "mark_in":p.mark_in,"mark_out":p.mark_out,"track_count":p.tracks.len(),
            "media_count":p.media.len(),"marker_count":p.markers.len(),
            "dirty":s.is_dirty(),"undo":s.undo_label(),"redo":s.redo_label()}),
        )
    }

    /// Preload only ordinary scoped stills, not arbitrary video/audio containers or plugins.
    /// The renderer uses this cache, so it never needs an untrusted source path/decoder.
    fn safe_render_cache(
        &self,
        source: Option<&std::sync::Arc<IsolatedTimelineSource>>,
    ) -> Result<picasso_render::MediaCache> {
        let p = self.session()?.project();
        if p.tracks
            .iter()
            .chain(p.timelines.iter().flat_map(|t| t.tracks.iter()))
            .flat_map(|t| &t.clips)
            .any(|c| !c.ofx_effects.is_empty())
        {
            return Err(
                "MCP rendering refuses external OpenFX plugins; use the desktop app".into(),
            );
        }
        if p.tracks
            .iter()
            .chain(p.timelines.iter().flat_map(|t| t.tracks.iter()))
            .flat_map(|t| &t.clips)
            .any(|c| !c.hdr_grade.is_identity())
        {
            return Err("MCP SDR preview/delivery cannot represent native HDR clip grading; use desktop Native PQ/HLG Deliver".into());
        }
        let mut cache = source.map_or_else(picasso_render::MediaCache::new, |v| {
            picasso_render::MediaCache::with_video_source(v.clone())
        });
        let mut pixels = 0u64;
        for m in &p.media {
            match &m.source{
                picasso_core::MediaSource::Video{path} if source.is_some()=>{
                    let raw=Path::new(path);
                    let relative=if raw.is_absolute(){raw.strip_prefix(&self.root).map_err(|_|"Video is outside the configured workspace")?}else{raw};
                    let relative=relative.to_str().ok_or("Video path is not UTF-8")?;
                    let ext=relative.rsplit_once('.').map(|(_,e)|e).ok_or("Missing video extension")?;
                    if !matches!(ext.to_ascii_lowercase().as_str(),"mp4"|"mov"){return Err("Isolated timeline preview accepts MP4/MOV only".into());}
                    let full=self.path(relative,ext,true)?;
                    let file=self.open_scoped_read(&full)?;
                    let bytes=file.metadata().map_err(|e|e.to_string())?.len();
                    if bytes==0||bytes>MAX_FILE{return Err("Choose a non-empty local video at most 64 MiB (private isolated review snapshot)".into());}
                    source.ok_or("Missing decoder")?.register(m.id,file)?;
                }
                // No sound is decoded, and audio-only tracks have no pixels. Audio-reactive effects
                // still return a genuine unavailable error from FrameSource::audio_window.
                picasso_core::MediaSource::Audio{..} if source.is_some()=>{}
                picasso_core::MediaSource::Video{..}|picasso_core::MediaSource::Audio{..}=>return Err("MCP rendering is restricted to generated and still-image projects; save the edit and render arbitrary video/audio containers in Picasso Suite".into()),
                picasso_core::MediaSource::Image{path}=>{
                    let raw=Path::new(path);
                    let relative=if raw.is_absolute(){raw.strip_prefix(&self.root).map_err(|_|"Still is outside the configured workspace")?}else{raw};
                    let relative=relative.to_str().ok_or("Still path is not UTF-8")?;
                    let ext=relative.rsplit_once('.').map(|(_,e)|e).ok_or("Missing still extension")?;
                    let format=match ext.to_ascii_lowercase().as_str(){"png"=>image::ImageFormat::Png,"jpg"|"jpeg"=>image::ImageFormat::Jpeg,_=>return Err("Only PNG and JPEG stills can render locally".into())};
                    let full=self.path(relative,ext,true)?;
                    let file=self.open_scoped_read(&full)?;
                    if file.metadata().map_err(|e|e.to_string())?.len()>MAX_FILE{return Err("Still file exceeds 64 MB".into());}
                    let mut data=Vec::new();file.take(MAX_FILE+1).read_to_end(&mut data).map_err(|e|e.to_string())?;
                    if data.len()as u64>MAX_FILE{return Err("Still file exceeds 64 MB".into());}
                    let (w,h)=image::ImageReader::with_format(std::io::Cursor::new(&data),format).into_dimensions().map_err(|e|e.to_string())?;
                    pixels=pixels.saturating_add(u64::from(w)*u64::from(h));
                    if w==0||h==0||w>4096||h>4096||pixels>16_777_216{return Err("Scoped stills exceed the bounded render image budget".into());}
                    let decoded=picasso_render::Decoded::from_bytes(&data).map_err(|e|e.to_string())?;
                    cache.insert(m.id,decoded);
                }
                _=>{}
            }
        }
        Ok(cache)
    }
    fn scoped_video(&self, a: &Value) -> Result<(PathBuf, std::fs::File)> {
        let relative = string(a, "path")?;
        let ext = Path::new(relative)
            .extension()
            .and_then(|e| e.to_str())
            .ok_or("Choose MP4 or MOV")?;
        if !matches!(ext.to_ascii_lowercase().as_str(), "mp4" | "mov") {
            return Err("Only ordinary MP4 and MOV are supported by the isolated decoder".into());
        }
        let full = self.path(relative, ext, true)?;
        let file = self.open_scoped_read(&full)?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        if size == 0 || size > MAX_FILE {
            return Err(
                "Choose a non-empty local video at most 64 MiB (private isolated review snapshot)"
                    .into(),
            );
        }
        Ok((full, file))
    }
    fn call(&mut self, name: &str, a: &Value) -> Result<Value> {
        if !a.is_object() {
            return Err("Tool arguments must be an object".into());
        }
        if let Some(result) = workspace_tools::call(self, name, a) {
            return result;
        }
        if let Some(result) = caption_tools::call(self, name, a) {
            return result;
        }
        if let Some(result) = delivery::call(self, name, a) {
            return result;
        }
        if let Some(result) = interchange::call(self, name, a) {
            return result;
        }
        if let Some(session) = &self.session {
            if let Some(result) = edit_tools::read(name, session.project(), a) {
                return result;
            }
        }
        match name {
            "create_project" => {
                self.check_switch(a)?;
                let name = string(a, "name")?;
                if name.is_empty() || name.len() > 120 {
                    return Err("Project name must be 1–120 bytes".into());
                }
                let p = Project::start(name);
                let mut result = self.replace(p, Vec::new())?;
                if let Some(s) = self.session.as_mut() {
                    s.mark_dirty();
                }
                result["dirty"] = json!(true);
                Ok(result)
            }
            "open_project" => {
                self.check_switch(a)?;
                let path = self.path(string(a, "path")?, "picasso", true)?;
                let input = self.open_scoped_read(&path)?;
                if input.metadata().map_err(|e| e.to_string())?.len() > MAX_FILE {
                    return Err("Project file exceeds 64 MB".into());
                }
                let mut bytes = Vec::new();
                input
                    .take(MAX_FILE + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() as u64 > MAX_FILE {
                    return Err("Project file exceeds 64 MB".into());
                }
                let (text, metadata) = if picasso_media::is_database(&bytes) {
                    picasso_media::from_bytes(&bytes).map_err(|e| e.to_string())?
                } else {
                    (
                        String::from_utf8(bytes).map_err(|_| "Invalid project file")?,
                        Vec::new(),
                    )
                };
                if text.len() > MAX_PROJECT {
                    return Err("Project JSON exceeds 8 MB".into());
                }
                let p = Project::from_json(&text).map_err(|e| e.to_string())?;
                self.replace(p, metadata)
            }
            "inspect_project" => self.summary(),
            "list_tracks" => {
                let p = self.session()?.project();
                let (skip, limit) = page(a);
                let rows:Vec<_>=p.tracks.iter().skip(skip).take(limit).map(|t|json!({"id":t.id.0,"name":short(&t.name),"kind":t.kind,"locked":t.locked,"muted":t.muted,"solo":t.solo,"picture":t.picture,"gain_db":t.gain_db,"pan":t.pan,"clip_count":t.clips.len()})).collect();
                Ok(
                    json!({"revision":self.revision,"total":p.tracks.len(),"offset":skip,"items":rows}),
                )
            }
            "list_clips" => {
                let p = self.session()?.project();
                let (skip, limit) = page(a);
                let track = a["track"].as_u64();
                let iter = p
                    .tracks
                    .iter()
                    .filter(|t| track.is_none_or(|id| t.id.0 == id))
                    .flat_map(|t| t.clips.iter().map(move |c| (t, c)));
                let total = iter.clone().count();
                let rows:Vec<_>=iter.skip(skip).take(limit).map(|(t,c)|json!({"id":c.id.0,"track":t.id.0,"media":c.media.0,"name":short(&c.name),"start":c.start,"end":c.end(),"source_in":c.source_in,"duration":c.duration,"enabled":c.enabled,"speed":c.speed,"opacity":c.opacity,"gain_db":c.audio.gain_db,"fade_in":c.audio.fade_in,"fade_out":c.audio.fade_out,"transition":c.transition})).collect();
                Ok(json!({"revision":self.revision,"total":total,"offset":skip,"items":rows}))
            }
            "inspect_clip" => {
                let p = self.session()?.project();
                let id = a["clip"].as_u64().ok_or("Missing clip ID")?;
                let (track, clip) = p
                    .clip(picasso_core::ClipId(id))
                    .ok_or("Clip is not on the active timeline")?;
                let (skip, limit) = page(a);
                let nodes:Vec<_>=(0..clip.node_count()).skip(skip).take(limit.min(16)).filter_map(|index|clip.node(index).map(|g|json!({"index":index,"label":short(&g.label),"enabled":g.enabled,"mode":g.mode,"mix":g.mix,"contrast":g.contrast,"pivot":g.pivot,"saturation":g.saturation,"temperature":g.temperature,"tint":g.tint,"color_boost":g.color_boost,"shadows":g.shadows,"highlights":g.highlights,"lift":g.lift,"gamma":g.gamma,"gain":g.gain,"offset":g.offset,"has_lut":g.lut.is_some(),"has_qualifier":g.qualifier.is_some(),"windows":g.windows.len(),"has_depth":g.depth.is_some(),"animated_parameters":g.animation.tracks.iter().map(|t|json!({"param":t.param,"keys":t.keys.len()})).collect::<Vec<_>>()}))).collect();
                let effects:Vec<_>=clip.effects.iter().take(64).enumerate().map(|(index,e)|json!({"index":index,"kind":e.kind,"enabled":e.enabled,"amount":e.amount,"params":e.params,"warp_points":e.warp_points})).collect();
                Ok(
                    json!({"revision":self.revision,"clip":id,"track":track.id.0,"media":clip.media.0,"name":short(&clip.name),"start":clip.start,"duration":clip.duration,"source_in":clip.source_in,"speed":clip.speed,"reverse":clip.reverse,"freeze":clip.freeze,"locked":clip.locked,"enabled":clip.enabled,"sound":clip.sound,"link":clip.link,"audio":clip.audio,"voice_dip":clip.voice_dip,"transform":clip.transform,"blend":clip.blend,"opacity":clip.opacity,"transition":clip.transition,"high_precision_grade":clip.high_precision_grade,"native_hdr_grade":clip.hdr_grade,"native_hdr_grade_scope":"desktop native PQ/HLG export only; ordinary viewer is SDR","node_count":clip.node_count(),"node_offset":skip,"nodes":nodes,"effect_count":clip.effects.len(),"effects":effects,"external_effect_count":clip.ofx_effects.len(),"spectra_branch":clip.spectra_branch,"keyframe_tracks":clip.keyframes.iter().take(128).map(|t|json!({"param":t.param,"keys":t.keys.len()})).collect::<Vec<_>>()}),
                )
            }
            "inspect_color_node" => {
                let p = self.session()?.project();
                let id = a["clip"].as_u64().ok_or("Missing clip ID")?;
                let n = a["node"]
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or("Missing node index")?;
                let (_, clip) = p
                    .clip(picasso_core::ClipId(id))
                    .ok_or("Unknown active clip")?;
                let grade = clip.node(n).ok_or("Unknown color node")?;
                let detail = color_tools::safe_grade_details(grade);
                if serde_json::to_vec(&detail)
                    .map_err(|e| e.to_string())?
                    .len()
                    > 480 * 1024
                {
                    return Err("Color-node metadata exceeds the safe response budget".into());
                }
                Ok(json!({"revision":self.revision,"clip":id,"node":n,"details":detail}))
            }
            "inspect_keyframes" => {
                let p = self.session()?.project();
                let id = a["clip"].as_u64().ok_or("Missing clip ID")?;
                let (_, clip) = p
                    .clip(picasso_core::ClipId(id))
                    .ok_or("Unknown active clip")?;
                let (skip, limit) = page(a);
                let rows: Vec<Value> = if let Some(index) = a["node"].as_u64() {
                    let node = clip
                        .node(index.try_into().map_err(|_| "Invalid node")?)
                        .ok_or("Unknown color node")?;
                    node.animation
                        .tracks
                        .iter()
                        .flat_map(|t| t.keys.iter().map(|k| json!({"param":t.param,"key":k})))
                        .collect()
                } else {
                    clip.keyframes
                        .iter()
                        .flat_map(|t| t.keys.iter().map(|k| json!({"param":t.param,"key":k})))
                        .collect()
                };
                let total = rows.len();
                Ok(
                    json!({"revision":self.revision,"clip":id,"node":a["node"],"total":total,"offset":skip,"items":rows.into_iter().skip(skip).take(limit).collect::<Vec<_>>(),"timing":"clip-local timeline frames"}),
                )
            }
            "list_generators" => Ok(
                json!({"generators":picasso_core::GeneratorKind::ALL.iter().map(|kind|json!({"kind":kind,"label":kind.label(),"default_colors":kind.default_colors(),"default_settings":picasso_core::GeneratorSettings::default()})).collect::<Vec<_>>()}),
            ),
            "list_media" => {
                let p = self.session()?.project();
                let (skip, limit) = page(a);
                let items:Vec<_>=p.media.iter().skip(skip).take(limit).map(|m|{
                    // No raw paths are returned; media labels, type and timeline facts suffice.
                    let kind=match &m.source {picasso_core::MediaSource::Video{..}=>"video",picasso_core::MediaSource::Audio{..}=>"audio",picasso_core::MediaSource::Image{..}=>"image",picasso_core::MediaSource::Title(..)=>"title",picasso_core::MediaSource::Compound{..}=>"compound",_=>"generated"};
                    json!({"id":m.id.0,"name":short(&m.name),"kind":kind,"length":m.length,"default_duration":m.default_duration,"bin":m.bin,"facts":self.metadata.iter().find(|f|metadata_matches(f,m)).map(|f|json!({"width":f.width,"height":f.height,"fps":f.fps,"duration_us":f.duration_us,"video_codec":f.video_codec.as_deref().map(short),"audio_codec":f.audio_codec.as_deref().map(short)}))})
                }).collect();
                Ok(
                    json!({"revision":self.revision,"total":p.media.len(),"offset":skip,"items":items}),
                )
            }
            "speech_recognition_status" => Ok(asr_tools::status()),
            "analyse_timeline_mix" | "export_timeline_wav" | "transcribe_timeline_audio" => {
                self.check_revision(a)?;
                let p = self.session()?.project();
                let start = a["start"].as_u64().ok_or("Missing start frame")?;
                let end = a["end"].as_u64().ok_or("Missing end frame")?;
                let mut resolver = |path: &str| -> Result<std::fs::File> {
                    let raw = Path::new(path);
                    let relative = if raw.is_absolute() {
                        raw.strip_prefix(&self.root)
                            .map_err(|_| "Audio source outside workspace")?
                    } else {
                        raw
                    };
                    let relative = relative.to_str().ok_or("Audio path is not UTF-8")?;
                    let ext = Path::new(relative)
                        .extension()
                        .and_then(|e| e.to_str())
                        .ok_or("Expected WAV source")?;
                    if !ext.eq_ignore_ascii_case("wav") {
                        return Err(
                            "Native mix analysis accepts only validated PCM WAV sources".into()
                        );
                    }
                    self.open_scoped_read(&self.path(relative, ext, true)?)
                };
                if name == "transcribe_timeline_audio" {
                    let language = a.get("language").and_then(Value::as_str);
                    let max_words =
                        a.get("max_words").and_then(Value::as_u64).unwrap_or(8) as usize;
                    let mode = a
                        .get("audio_mode")
                        .and_then(Value::as_str)
                        .unwrap_or("scoped_pcm_mix");
                    let mut result = match mode {
                        "scoped_pcm_mix" => asr_tools::transcribe_timeline(
                            p,
                            start,
                            end,
                            language,
                            max_words,
                            &mut resolver,
                        )?,
                        "scoped_av_mix" => asr_tools::transcribe_timeline_av(
                            self, p, start, end, language, max_words,
                        )?,
                        _ => return Err("Unknown speech audio mode".into()),
                    };
                    result["revision"] = json!(self.revision);
                    Ok(result)
                } else if name == "export_timeline_wav" {
                    let requested = string(a, "path")?;
                    let path = self.path(requested, "wav", false)?;
                    let bytes = audio_tools::render_mix_wav(p, start, end, &mut resolver)?;
                    let samples = (bytes.len().saturating_sub(44)) / 6;
                    self.write_scoped_new(&path, &bytes)?;
                    Ok(
                        json!({"revision":self.revision,"output":requested,"format":"PCM24 stereo WAV","sample_rate":48000,"samples_per_channel":samples,"start":start,"end":end,"bytes":bytes.len()}),
                    )
                } else {
                    Ok(
                        json!({"revision":self.revision,"measurement":audio_tools::analyze_mix(p,start,end,&mut resolver)?}),
                    )
                }
            }
            "import_pcm_wav" => {
                self.check_revision(a)?;
                let relative = string(a, "path")?;
                let ext = Path::new(relative)
                    .extension()
                    .and_then(|e| e.to_str())
                    .ok_or("Choose WAV")?;
                if !ext.eq_ignore_ascii_case("wav") {
                    return Err("Choose PCM WAV".into());
                }
                let path = self.path(relative, ext, true)?;
                let (samples, bits) = audio_tools::probe_pcm_wav(self.open_scoped_read(&path)?)?;
                if samples == 0 {
                    return Err("Empty PCM WAV".into());
                }
                let name = string(a, "name")?;
                if name.trim().is_empty() || name.len() > 240 {
                    return Err("Choose a non-empty sound name".into());
                }
                let duration = self
                    .session()?
                    .project()
                    .fps
                    .frames_in(samples as f64 / 48000.0)
                    .max(1);
                let path = path.to_str().ok_or("Audio path not UTF-8")?.to_owned();
                let cmd = Command::AddMedia {
                    name: name.into(),
                    source: picasso_core::MediaSource::Audio { path: path.clone() },
                    length: Some(duration),
                    default_duration: duration,
                };
                let before = size(self.session()?.project())?;
                if self.history_bytes.saturating_add(before) > MAX_HISTORY_BYTES {
                    return Err("Session undo memory limit reached; save and reopen".into());
                }
                let mut draft = self.session()?.project().clone();
                cmd.clone().apply(&mut draft).map_err(|e| e.to_string())?;
                draft.validate().map_err(|e| e.to_string())?;
                size(&draft)?;
                let result = self
                    .session
                    .as_mut()
                    .ok_or("No project")?
                    .dispatch(cmd)
                    .map_err(|e| e.to_string())?;
                let Outcome::Media(id) = result else {
                    return Err("Audio registration failed".into());
                };
                self.metadata.retain(|m| m.media != id.0);
                let duration_us = (u128::from(samples) * 1_000_000 / 48000) as i64;
                self.metadata.push(picasso_media::MediaMetadata {
                    media: id.0,
                    kind: "audio".into(),
                    file_size: std::fs::metadata(&path).ok().map(|v| v.len()),
                    path,
                    duration_us: Some(duration_us),
                    audio_codec: Some(format!("PCM s{bits}le")),
                    ..Default::default()
                });
                self.history_bytes += before;
                self.revision += 1;
                Ok(
                    json!({"revision":self.revision,"result":outcome(&Outcome::Media(id)),"media_verified":true,"sample_rate":48000,"channels":2,"samples_per_channel":samples,"bits":bits,"duration_frames":duration,"duration_us":duration_us}),
                )
            }
            "list_audio_buses" => {
                let p = self.session()?.project();
                Ok(json!({"revision":self.revision,"buses":audio_tools::buses(p)}))
            }
            "inspect_audio_bus" => {
                let p = self.session()?.project();
                let id = a["bus"].as_u64().ok_or("Missing audio bus ID")?;
                Ok(json!({"revision":self.revision,"bus":audio_tools::inspect_bus(p,id)?}))
            }
            "inspect_track_audio" => {
                let p = self.session()?.project();
                let track = a["track"].as_u64().ok_or("Missing track ID")?;
                Ok(json!({"revision":self.revision,"track":audio_tools::inspect_track(p,track)?}))
            }
            "list_audio_effects" => Ok(audio_tools::effect_catalog()),
            "list_video_effects" => {
                let catalog = color_tools::effects_catalog();
                let rows = catalog.as_array().ok_or("Native catalog unavailable")?;
                let (skip, limit) = page(a);
                let query = a["search"].as_str().unwrap_or("").to_ascii_lowercase();
                let selected = rows
                    .iter()
                    .filter(|v| {
                        query.is_empty() || v.to_string().to_ascii_lowercase().contains(&query)
                    })
                    .collect::<Vec<_>>();
                let total = selected.len();
                Ok(
                    json!({"total":total,"offset":skip,"items":selected.into_iter().skip(skip).take(limit.min(50)).collect::<Vec<_>>()}),
                )
            }
            "export_edit_request" => {
                self.check_revision(a)?;
                if self.session()?.is_dirty() {
                    return Err("Save the base snapshot first; reviewed desktop edits must target a clean exact base project".into());
                }
                let requested = string(a, "path")?;
                if !requested.ends_with(".picasso-edit.json") {
                    return Err("Choose a new .picasso-edit.json file".into());
                }
                let path = self.path(requested, "json", false)?;
                let commands = parse_edits(a)?;
                let bytes =
                    picasso_core::edit_handoff::encode(self.session()?.project(), &commands)
                        .map_err(|e| e.to_string())?;
                let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                self.write_scoped_new(&path, &bytes)?;
                Ok(
                    json!({"revision":self.revision,"file":requested,"command_count":commands.len(),"base_project_hash":value["base_project_hash"],"applied":false,"note":"Open Review AI Edit Request in Picasso desktop and explicitly apply to the matching clean base. Original unchanged."}),
                )
            }
            "list_markers" => {
                let p = self.session()?.project();
                let (skip, limit) = page(a);
                let items: Vec<_> = p
                    .markers
                    .iter()
                    .skip(skip)
                    .take(limit)
                    .map(|m| json!({"frame":m.frame,"name":short(&m.name),"color":m.color}))
                    .collect();
                Ok(
                    json!({"revision":self.revision,"total":p.markers.len(),"offset":skip,"items":items}),
                )
            }
            "list_edit_commands" => {
                let requested = a["category"].as_str().unwrap_or("all");
                let search = a["search"].as_str().unwrap_or("").to_ascii_lowercase();
                let (skip, limit) = page(a);
                if !["all", "timeline", "audio", "color", "project_media"].contains(&requested) {
                    return Err("Unknown edit category".into());
                }
                let specs: Vec<_> = edit_specs()
                    .into_iter()
                    .filter(|(k, _, _)| {
                        (requested == "all" || edit_category(k) == requested) && k.contains(&search)
                    })
                    .collect();
                let total = specs.len();
                let items:Vec<_>=specs.into_iter().skip(skip).take(limit.min(20)).map(|spec|json!({"command":spec.0,"category":edit_category(spec.0),"schema":edit_variant(spec)})).collect();
                Ok(
                    json!({"total":total,"offset":skip,"items":items,"note":"Submit commands in preview_edits/apply_edits or domain edit tools; native frame units; transaction is one undo step."}),
                )
            }
            "preview_edits" | "apply_edits" | "edit_timeline" | "edit_audio" | "edit_color"
            | "edit_project_media" => {
                self.check_revision(a)?;
                if let Some(category) = name.strip_prefix("edit_") {
                    if a["dry_run"].as_bool().is_none() {
                        return Err(
                            "Explicit dry_run true (preview) or false (apply) is required".into(),
                        );
                    }
                    if a["edits"].as_array().is_none_or(|edits| {
                        edits.iter().any(|e| {
                            e["command"]
                                .as_str()
                                .is_none_or(|k| edit_category(k) != category)
                        })
                    }) {
                        return Err("Command does not belong to this edit domain; use combined apply_edits for cross-domain transactions".into());
                    }
                }
                let commands = parse_edits(a)?;
                let s = self.session()?;
                let before = size(s.project())?;
                let mut draft = s.project().clone();
                let mut outcomes = Vec::new();
                for c in &commands {
                    outcomes.push(c.clone().apply(&mut draft).map_err(|e| e.to_string())?);
                }
                draft.validate().map_err(|e| e.to_string())?;
                size(&draft)?;
                let preview = json!({"revision":self.revision,"preview":true,"operations":outcomes.iter().map(outcome).collect::<Vec<_>>(),
                    "duration_frames":draft.duration(),"clip_count":draft.tracks.iter().map(|t|t.clips.len()).sum::<usize>()});
                if name == "preview_edits"
                    || name.starts_with("edit_") && a["dry_run"].as_bool() == Some(true)
                {
                    return Ok(preview);
                }
                if self.history_bytes.saturating_add(before) > MAX_HISTORY_BYTES {
                    return Err(
                        "Session undo memory limit reached; save a snapshot and reopen".into(),
                    );
                }
                let s = self.session.as_mut().ok_or("No project")?;
                let results = s.dispatch_all(commands).map_err(|e| e.to_string())?;
                self.history_bytes += before;
                self.revision += 1;
                Ok(
                    json!({"revision":self.revision,"operations":results.iter().map(outcome).collect::<Vec<_>>(),"project":self.summary()?}),
                )
            }
            "undo" | "redo" => {
                self.check_revision(a)?;
                let s = self.session.as_mut().ok_or("No project")?;
                let changed = if name == "undo" { s.undo() } else { s.redo() };
                if !changed {
                    return Err("No corresponding undo/redo step".into());
                }
                self.revision += 1;
                self.summary()
            }
            "list_timelines" => {
                let p = self.session()?.project();
                let (skip, limit) = page(a);
                let timelines = p.timeline_list();
                let rows: Vec<_> = timelines.iter().skip(skip).take(limit).map(|(id,name)|
                    json!({"id":id,"name":short(name),"active":*id==p.timeline_id})).collect();
                Ok(
                    json!({"revision":self.revision,"total":timelines.len(),"offset":skip,"items":rows}),
                )
            }
            "import_video" => {
                self.check_revision(a)?;
                let (path, file) = self.scoped_video(a)?;
                let name = string(a, "name")?;
                if name.is_empty() || name.len() > 240 {
                    return Err("Invalid media name".into());
                }
                let raw = scope::with_video_snapshot(&file, video::inspect)?;
                let streams = raw["streams"].as_array().ok_or("Missing video streams")?;
                let stream = streams
                    .iter()
                    .find(|s| s["codec_type"] == "video")
                    .ok_or("No video stream")?;
                let dim = |key: &str| {
                    stream[key]
                        .as_u64()
                        .and_then(|v| u32::try_from(v).ok())
                        .filter(|v| (1..=16384).contains(v))
                        .ok_or("Invalid video dimensions")
                };
                let (width, height) = (dim("width")?, dim("height")?);
                let duration = stream["duration"]
                    .as_str()
                    .and_then(|v| v.parse::<f64>().ok())
                    .or_else(|| {
                        raw["format"]["duration"]
                            .as_str()
                            .and_then(|v| v.parse::<f64>().ok())
                    })
                    .filter(|v| v.is_finite() && *v > 0.0 && *v <= 7200.0)
                    .ok_or("Video duration must be positive and no longer than two hours")?;
                let rate = stream["avg_frame_rate"]
                    .as_str()
                    .and_then(|v| v.split_once('/'))
                    .and_then(|(n, d)| Some((n.parse::<u32>().ok()?, d.parse::<u32>().ok()?)))
                    .filter(|(n, d)| *n > 0 && *d > 0 && u64::from(*n) <= 1000 * u64::from(*d))
                    .ok_or("Video frame rate is unavailable")?;
                // Validate actual decodability, not merely a plausible container header.
                let png = video::preview(&path, 0)?;
                let decoded =
                    picasso_render::Decoded::from_bytes(&png).map_err(|e| e.to_string())?;
                if decoded.width == 0
                    || decoded.height == 0
                    || decoded.width > 640
                    || decoded.height > 640
                {
                    return Err("Invalid isolated decoded frame".into());
                }
                let frames = self.session()?.project().fps.frames_in(duration).max(1);
                let path = path
                    .to_str()
                    .ok_or("Media path is not representable as UTF-8")?
                    .to_owned();
                let cmd = Command::AddMedia {
                    name: name.into(),
                    source: picasso_core::MediaSource::Video { path: path.clone() },
                    length: Some(frames),
                    default_duration: frames,
                };
                let before = size(self.session()?.project())?;
                if self.history_bytes.saturating_add(before) > MAX_HISTORY_BYTES {
                    return Err(
                        "Session undo memory limit reached; save a snapshot and reopen".into(),
                    );
                }
                let mut draft = self.session()?.project().clone();
                cmd.clone().apply(&mut draft).map_err(|e| e.to_string())?;
                draft.validate().map_err(|e| e.to_string())?;
                size(&draft)?;
                let result = self
                    .session
                    .as_mut()
                    .ok_or("No project")?
                    .dispatch(cmd)
                    .map_err(|e| e.to_string())?;
                let Outcome::Media(id) = result else {
                    return Err("Media registration did not return an ID".into());
                };
                self.metadata.retain(|m| m.media != id.0);
                self.metadata.push(picasso_media::MediaMetadata {
                    media: id.0,
                    kind: "video".into(),
                    path,
                    width: Some(width),
                    height: Some(height),
                    fps: Some(rate),
                    duration_us: Some((duration * 1_000_000.0).round() as i64),
                    video_codec: stream["codec_name"].as_str().map(short),
                    audio_codec: streams
                        .iter()
                        .find(|s| s["codec_type"] == "audio")
                        .and_then(|s| s["codec_name"].as_str())
                        .map(short),
                    file_size: raw["format"]["size"].as_str().and_then(|s| s.parse().ok()),
                    timecode: None,
                });
                self.history_bytes += before;
                self.revision += 1;
                Ok(
                    json!({"revision":self.revision,"result":outcome(&Outcome::Media(id)),"media_verified":true,"first_frame_decoded":true,"duration_frames":frames,"width":width,"height":height,"fps":rate,"duration_us":(duration*1_000_000.0).round() as i64,"note":"Isolated probe and first-frame decode verified; full-file decode/audio is not certified."}),
                )
            }
            "register_media" => {
                self.check_revision(a)?;
                let relative = string(a, "path")?;
                let kind = string(a, "kind")?;
                let ext = Path::new(relative)
                    .extension()
                    .and_then(|x| x.to_str())
                    .ok_or("Media extension required")?;
                let allowed = match kind {
                    "video" => matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "mp4" | "mov" | "mkv" | "webm" | "mxf" | "avi"
                    ),
                    "audio" => matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "wav" | "flac" | "mp3" | "aac" | "m4a" | "ogg"
                    ),
                    "image" => matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"),
                    _ => false,
                };
                if !allowed {
                    return Err("Unsupported media kind or extension".into());
                }
                let path = self.path(relative, ext, true)?;
                let path = path
                    .to_str()
                    .ok_or("Media path is not representable as UTF-8")?
                    .to_owned();
                let duration = a["duration_frames"]
                    .as_u64()
                    .filter(|n| *n > 0)
                    .ok_or("Supply a positive declared duration in timeline frames")?;
                let name = string(a, "name")?;
                if name.is_empty() || name.len() > 240 {
                    return Err("Invalid media name".into());
                }
                // Registration does NOT decode arbitrary containers (which can reference other
                // files or networks) nor claim codec/probe success. Native editor can verify later.
                let source = match kind {
                    "video" => picasso_core::MediaSource::Video { path },
                    "audio" => picasso_core::MediaSource::Audio { path },
                    _ => picasso_core::MediaSource::Image { path },
                };
                let cmd = Command::AddMedia {
                    name: name.into(),
                    source,
                    length: (kind != "image").then_some(duration),
                    default_duration: duration,
                };
                let before = size(self.session()?.project())?;
                if self.history_bytes.saturating_add(before) > MAX_HISTORY_BYTES {
                    return Err(
                        "Session undo memory limit reached; save a snapshot and reopen".into(),
                    );
                }
                let mut draft = self.session()?.project().clone();
                cmd.clone().apply(&mut draft).map_err(|e| e.to_string())?;
                size(&draft)?;
                let result = self
                    .session
                    .as_mut()
                    .ok_or("No project")?
                    .dispatch(cmd)
                    .map_err(|e| e.to_string())?;
                self.history_bytes += before;
                self.revision += 1;
                Ok(
                    json!({"revision":self.revision,"result":outcome(&result),"media_verified":false,"note":"Declared timeline-frame duration; media not decoded or probed by the MCP server"}),
                )
            }
            "inspect_video" => {
                let (_path, file) = self.scoped_video(a)?;
                let result = scope::with_video_snapshot(&file, video::inspect)?;
                Ok(json!({"path":string(a,"path")?,"isolated":true,"metadata":result}))
            }
            "preview_video_frame" => {
                let (_path, file) = self.scoped_video(a)?;
                let time = a["time_ms"]
                    .as_u64()
                    .filter(|v| *v <= 7_200_000)
                    .ok_or("Choose a non-negative time in milliseconds, at most two hours")?;
                let png = scope::with_video_snapshot(&file, |path| video::preview(path, time))?;
                Ok(
                    json!({"path":string(a,"path")?,"time_ms":time,"isolated":true,"_mcp_image":picasso_core::base64::encode(&png)}),
                )
            }
            "preview_frame" | "preview_timeline_video" => {
                self.check_revision(a)?;
                let p = self.session()?.project();
                let frame = a["frame"]
                    .as_u64()
                    .filter(|n| *n < p.duration())
                    .ok_or("Frame is outside the timeline")?;
                let isolated = (name == "preview_timeline_video")
                    .then(|| std::sync::Arc::new(IsolatedTimelineSource::new()));
                if isolated.is_some() && !video::available() {
                    return Err(
                        "Isolated timeline video preview is unavailable on this system".into(),
                    );
                }
                let cache = self.safe_render_cache(isolated.as_ref())?;

                let w = 640u32;
                let h = (u64::from(p.height) * u64::from(w) / u64::from(p.width.max(1)))
                    .clamp(2, 640) as u32;
                let w = if h == 640 {
                    (u64::from(p.width) * 640 / u64::from(p.height.max(1))).clamp(2, 640) as u32
                } else {
                    w
                };
                let (frame_image, exact) =
                    picasso_render::render_frame_exact(p, &cache, frame, w, h)
                        .map_err(|e| e.to_string())?;
                if let Some(source) = &isolated {
                    source.check()?;
                }
                if !exact {
                    return Err(
                        "A source or effect cannot produce a final picture in this MCP render"
                            .into(),
                    );
                }
                let png = picasso_render::encode_png(&frame_image).map_err(|e| e.to_string())?;
                Ok(
                    json!({"revision":self.revision,"frame":frame,"width":w,"height":h,"_mcp_image":picasso_core::base64::encode(&png),"isolated_video":isolated.is_some(),"preview_only":isolated.is_some(),"source_timing":if isolated.is_some(){"FFmpeg timestamp seek, preview approximation; use desktop for frame-accurate delivery"}else{"native generated/still render"}}),
                )
            }
            "export_video" => {
                self.check_revision(a)?;
                let p = self.session()?.project();
                let start = a["start"].as_u64().ok_or("Missing start frame")?;
                let end = a["end"].as_u64().ok_or("Missing exclusive end frame")?;
                if end <= start
                    || end > p.duration()
                    || end - start > 240
                    || (end - start) as f64 / p.fps.as_f64() > 10.0
                {
                    return Err(
                        "Choose a non-empty range of at most 240 frames and 10 seconds".into(),
                    );
                }
                let path = self.path(string(a, "path")?, "mp4", false)?;
                let cache = self.safe_render_cache(None)?;
                let w = a["width"].as_u64().unwrap_or(640);
                let h = a["height"].as_u64().unwrap_or(360);
                if !(16..=1280).contains(&w)
                    || !(16..=720).contains(&h)
                    || !w.is_multiple_of(2)
                    || !h.is_multiple_of(2)
                {
                    return Err("Width and height must be even, up to 1280 × 720".into());
                }
                let tmp = RenderTemp::new(&std::env::temp_dir())?;
                let target = tmp.0.join("video.mp4");
                let settings = picasso_export::Settings {
                    preset: picasso_export::Preset::H264Web,
                    path: target.clone(),
                    start,
                    end,
                    options: picasso_export::Options {
                        audio: false,
                        size: Some((w as u32, h as u32)),
                        speed: picasso_export::Speed::Faster,
                        ..Default::default()
                    },
                };
                let began = Instant::now();
                picasso_export::render(p, &cache, &settings, &mut |_, _| {
                    began.elapsed() < Duration::from_secs(60)
                })
                .map_err(|e| e.to_string())?;
                let mut bytes = Vec::new();
                std::fs::File::open(&target)
                    .map_err(|e| e.to_string())?
                    .take(MAX_FILE + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() as u64 > MAX_FILE {
                    return Err("Encoded output exceeds 64 MiB".into());
                }
                self.write_scoped_new(&path, &bytes)?;
                Ok(
                    json!({"revision":self.revision,"output":string(a,"path")?,"frames":end-start,"width":w,"height":h,"audio":false,"codec":"H.264"}),
                )
            }
            "save_project" => {
                self.check_revision(a)?;
                let path = self.path(string(a, "path")?, "picasso", false)?;
                let p = self.session()?.project();
                let text = p.to_json().map_err(|e| e.to_string())?;
                let facts: Vec<_> = self
                    .metadata
                    .iter()
                    .filter(|m| {
                        p.media(MediaId(m.media))
                            .is_some_and(|item| metadata_matches(m, item))
                    })
                    .cloned()
                    .collect();
                let bytes = picasso_media::to_bytes(&text, &facts).map_err(|e| e.to_string())?;
                self.write_scoped_new(&path, &bytes)?;
                if let Some(s) = self.session.as_mut() {
                    s.mark_saved();
                }
                Ok(
                    json!({"saved":string(a,"path")?,"revision":self.revision,"bytes":bytes.len(),"original_unchanged":true}),
                )
            }
            "export_timeline" => {
                self.check_revision(a)?;
                let p = self.session()?.project();
                let format = string(a, "format")?;
                let (text, skipped, ext) = match format {
                    "otio" => {
                        let v = picasso_core::otio::to_otio_report(p);
                        (v.text, v.skipped_nested, "otio")
                    }
                    "xml" => {
                        let v = picasso_core::xmeml::to_xmeml(p);
                        (v.text, v.skipped, "xml")
                    }
                    _ => return Err("Choose otio or xml".into()),
                };
                let path = self.path(string(a, "path")?, ext, false)?;
                if text.len() as u64 > MAX_FILE {
                    return Err("Export exceeds 64 MB".into());
                }
                self.write_scoped_new(&path, text.as_bytes())?;
                Ok(
                    json!({"exported":string(a,"path")?,"format":format,"revision":self.revision,"unsupported_clips":skipped}),
                )
            }
            _ => Err("Unknown tool".into()),
        }
    }
}

/// Per-request scoped video reader. It will never inspect a path supplied by the renderer itself:
/// only the prevalidated ID->path map can be opened. No shared decoder or network survives a call.
#[derive(Debug)]
struct IsolatedTimelineSource {
    started: Instant,
    state: std::sync::Mutex<IsolatedTimelineState>,
}
#[derive(Debug, Default)]
struct IsolatedTimelineState {
    paths: std::collections::HashMap<MediaId, std::sync::Arc<std::fs::File>>,
    frames: std::collections::HashMap<(MediaId, u64), std::sync::Arc<picasso_render::Decoded>>,
    failure: Option<String>,
    requests: usize,
}
impl IsolatedTimelineSource {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            state: std::sync::Mutex::new(IsolatedTimelineState::default()),
        }
    }
    fn register(&self, id: MediaId, file: std::fs::File) -> Result<()> {
        let mut s = self
            .state
            .lock()
            .map_err(|_| "Video preview state unavailable")?;
        if s.paths.len() >= 16 {
            return Err("Timeline preview supports at most 16 scoped video media items".into());
        }
        s.paths.insert(id, std::sync::Arc::new(file));
        Ok(())
    }
    fn check(&self) -> Result<()> {
        let s = self
            .state
            .lock()
            .map_err(|_| "Video preview state unavailable")?;
        if let Some(error) = &s.failure {
            Err(error.clone())
        } else {
            Ok(())
        }
    }
}
impl picasso_render::FrameSource for IsolatedTimelineSource {
    fn video_frame(
        &self,
        id: MediaId,
        _path: &str,
        time_us: i64,
        _reduce: u32,
        _wait: bool,
    ) -> picasso_render::VideoFrame {
        use picasso_render::VideoFrame;
        let Ok(mut s) = self.state.lock() else {
            return VideoFrame::Offline;
        };
        let time_ms = (time_us.max(0) as u64) / 1000;
        if let Some(frame) = s.frames.get(&(id, time_ms)) {
            return VideoFrame::Ready(frame.clone());
        }
        if s.failure.is_some() {
            return VideoFrame::Offline;
        }
        if time_ms > 7_200_000
            || s.requests >= 6
            || self.started.elapsed() > Duration::from_secs(30)
        {
            s.failure = Some("Isolated preview reached its time or six-frame decode budget".into());
            return VideoFrame::Offline;
        }
        let Some(file) = s.paths.get(&id).cloned() else {
            s.failure = Some("An unscoped video source was requested".into());
            return VideoFrame::Offline;
        };
        s.requests += 1;
        // FFmpeg seeks to a presentation timestamp; this is a low-resolution review image, not
        // a guarantee of matching desktop VFR frame selection. The tool response says so.
        match scope::with_video_snapshot(&file, |path| video::preview(path, time_ms))
            .and_then(|png| picasso_render::Decoded::from_bytes(&png).map_err(|e| e.to_string()))
        {
            Ok(frame) => {
                let frame = std::sync::Arc::new(frame);
                s.frames.insert((id, time_ms), frame.clone());
                VideoFrame::Ready(frame)
            }
            Err(e) => {
                s.failure = Some(e);
                VideoFrame::Offline
            }
        }
    }
}

struct RenderTemp(PathBuf);
impl RenderTemp {
    fn new(parent: &Path) -> Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..32 {
            let path = parent.join(format!(
                ".picasso-mcp-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("Cannot allocate a unique render folder".into())
    }
}
impl Drop for RenderTemp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("video.mp4"));
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn metadata_matches(facts: &picasso_media::MediaMetadata, item: &picasso_core::MediaItem) -> bool {
    if facts.media != item.id.0 {
        return false;
    }
    match &item.source {
        picasso_core::MediaSource::Video { path } => facts.kind == "video" && facts.path == *path,
        picasso_core::MediaSource::Audio { path } => facts.kind == "audio" && facts.path == *path,
        picasso_core::MediaSource::Image { path } => facts.kind == "image" && facts.path == *path,
        _ => false,
    }
}
fn short(s: &str) -> String {
    s.chars().take(240).collect()
}
fn string<'a>(a: &'a Value, k: &str) -> Result<&'a str> {
    a[k].as_str()
        .ok_or_else(|| format!("Missing string property: {k}"))
}
fn page(a: &Value) -> (usize, usize) {
    (
        a["offset"].as_u64().unwrap_or(0).min(1_000_000) as usize,
        a["limit"].as_u64().unwrap_or(50).clamp(1, 100) as usize,
    )
}
fn size(p: &Project) -> Result<usize> {
    let n = p.to_json().map_err(|e| e.to_string())?.len();
    if n > MAX_PROJECT {
        Err("Project JSON exceeds 8 MB".into())
    } else {
        Ok(n)
    }
}
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    if let Err(e) = f.write_all(bytes).and_then(|_| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(path);
        return Err(e.to_string());
    }
    Ok(())
}
fn outcome(v: &Outcome) -> Value {
    match v {
        Outcome::Nothing => json!({"ok":true}),
        Outcome::Media(id) => json!({"media":id.0}),
        Outcome::Clip(id) => json!({"clip":id.0}),
        Outcome::Track(id) => json!({"track":id.0}),
        Outcome::Split(a, b) => json!({"left":a.0,"right":b.0}),
    }
}

// Only the named native editing commands are exposed. No path, execution or plugin commands.
type EditSpec = (&'static str, Vec<(&'static str, Value)>, Vec<&'static str>);
fn edit_specs() -> Vec<EditSpec> {
    let id = json!({"type":"integer","minimum":1});
    let frame = json!({"type":"integer","minimum":0});
    let duration = json!({"type":"integer","minimum":1});
    let boolean = json!({"type":"boolean"});
    let name = json!({"type":"string","maxLength":240});
    let mut out = vec![
        ("rename_project", vec![("name", name.clone())], vec!["name"]),
        (
            "set_format",
            vec![
                (
                    "width",
                    json!({"type":"integer","minimum":16,"maximum":7680}),
                ),
                (
                    "height",
                    json!({"type":"integer","minimum":16,"maximum":4320}),
                ),
                (
                    "fps",
                    object(
                        vec![
                            (
                                "num",
                                json!({"type":"integer","minimum":1,"maximum":120000}),
                            ),
                            ("den", json!({"type":"integer","minimum":1,"maximum":1001})),
                        ],
                        vec!["num", "den"],
                    ),
                ),
            ],
            vec!["width", "height", "fps"],
        ),
        (
            "add_track",
            vec![("kind", json!({"enum":["video","audio"]}))],
            vec!["kind"],
        ),
        (
            "add_media",
            vec![
                ("name", name.clone()),
                (
                    "source",
                    json!({"oneOf":[{"type":"object","properties":{"kind":{"const":"solid"},"rgb":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"integer","minimum":0,"maximum":255}}},"required":["kind","rgb"],"additionalProperties":false},{"type":"object","properties":{"kind":{"const":"gradient"},"from":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"integer","minimum":0,"maximum":255}},"to":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"integer","minimum":0,"maximum":255}}},"required":["kind","from","to"],"additionalProperties":false},{"type":"object","properties":{"kind":{"const":"color_bars"}},"required":["kind"],"additionalProperties":false},{"type":"object","properties":{"kind":{"const":"title"},"text":{"type":"string","maxLength":2000},"size":{"type":"integer","minimum":1,"maximum":1000},"x":{"type":"integer","minimum":0,"maximum":1000},"y":{"type":"integer","minimum":0,"maximum":1000},"bold":{"type":"boolean"}},"required":["kind","text"],"additionalProperties":false}]}),
                ),
                ("default_duration", duration.clone()),
                ("length", json!({"type":["integer","null"],"minimum":1})),
            ],
            vec!["name", "source", "default_duration"],
        ),
        (
            "move_clip",
            vec![
                ("clip", id.clone()),
                ("track", id.clone()),
                ("start", frame.clone()),
            ],
            vec!["clip", "track", "start"],
        ),
        (
            "trim_start",
            vec![("clip", id.clone()), ("start", frame.clone())],
            vec!["clip", "start"],
        ),
        (
            "trim_end",
            vec![("clip", id.clone()), ("end", frame.clone())],
            vec!["clip", "end"],
        ),
        (
            "slip_clip",
            vec![("clip", id.clone()), ("source_in", frame.clone())],
            vec!["clip", "source_in"],
        ),
        (
            "split",
            vec![("clip", id.clone()), ("at", frame.clone())],
            vec!["clip", "at"],
        ),
        ("delete", vec![("clip", id.clone())], vec!["clip"]),
        ("ripple_delete", vec![("clip", id.clone())], vec!["clip"]),
        (
            "rename_clip",
            vec![("clip", id.clone()), ("name", name.clone())],
            vec!["clip", "name"],
        ),
        (
            "set_opacity",
            vec![
                ("clip", id.clone()),
                ("opacity", json!({"type":"number","minimum":0,"maximum":1})),
            ],
            vec!["clip", "opacity"],
        ),
        (
            "set_clip_enabled",
            vec![("clip", id.clone()), ("enabled", boolean.clone())],
            vec!["clip", "enabled"],
        ),
        (
            "set_clip_speed",
            vec![
                ("clip", id.clone()),
                (
                    "speed",
                    json!({"type":"number","minimum":0.05,"maximum":20}),
                ),
            ],
            vec!["clip", "speed"],
        ),
        (
            "set_clip_audio",
            vec![
                ("clip", id.clone()),
                (
                    "audio",
                    json!({"type":"object","properties":{"gain_db":{"type":"number"},"fade_in":{"type":"integer","minimum":0},"fade_out":{"type":"integer","minimum":0}},"required":["gain_db","fade_in","fade_out"],"additionalProperties":false}),
                ),
            ],
            vec!["clip", "audio"],
        ),
        (
            "replace_clip",
            vec![("clip", id.clone()), ("media", id.clone())],
            vec!["clip", "media"],
        ),
        (
            "set_marker",
            vec![
                ("frame", frame.clone()),
                ("name", name.clone()),
                ("color", json!({"type":"integer","minimum":0,"maximum":255})),
            ],
            vec!["frame", "name", "color"],
        ),
        (
            "delete_marker",
            vec![("frame", frame.clone())],
            vec!["frame"],
        ),
        (
            "set_marks",
            vec![
                ("mark_in", json!({"type":["integer","null"],"minimum":0})),
                ("mark_out", json!({"type":["integer","null"],"minimum":0})),
            ],
            vec!["mark_in", "mark_out"],
        ),
    ];
    // Native editorial commands: these go through precisely the same transactional actions as the GUI.
    for (command, property) in [
        ("set_track_locked", "locked"),
        ("set_track_muted", "muted"),
        ("set_track_solo", "solo"),
        ("set_track_picture", "picture"),
    ] {
        out.push((
            command,
            vec![("track", id.clone()), (property, boolean.clone())],
            vec!["track", property],
        ));
    }
    out.extend([
        ("set_track_mix",vec![("track",id.clone()),("gain_db",json!({"type":"number","minimum":-60,"maximum":24})),("pan",json!({"type":"number","minimum":-1,"maximum":1}))],vec!["track","gain_db","pan"]),
        ("roll_trim",vec![("left",id.clone()),("right",id.clone()),("to",frame.clone())],vec!["left","right","to"]),
        ("slide_clip",vec![("clip",id.clone()),("start",frame.clone())],vec!["clip","start"]),
        ("fit_to_fill",vec![("track",id.clone()),("media",id.clone()),("start",frame.clone()),("duration",duration.clone()),("with_sound",boolean.clone())],vec!["track","media","start","duration"]),
        ("place_on_top",vec![("media",id.clone()),("start",frame.clone()),("with_sound",boolean.clone())],vec!["media","start"]),
        ("set_reverse",vec![("clip",id.clone()),("reverse",boolean.clone())],vec!["clip","reverse"]),
        ("set_freeze",vec![("clip",id.clone()),("frame",json!({"type":["integer","null"],"minimum":0}))],vec!["clip","frame"]),
        ("set_clip_locked",vec![("clip",id.clone()),("locked",boolean.clone())],vec!["clip","locked"]),
        ("set_linked_selection",vec![("on",boolean.clone())],vec!["on"]),
        ("new_timeline",vec![("name",name.clone())],vec!["name"]),
        ("switch_timeline",vec![("id",frame.clone())],vec!["id"]),
        ("rename_timeline",vec![("id",frame.clone()),("name",name.clone())],vec!["id","name"]),
        ("add_serial_node",vec![("clip",id.clone()),("after",frame.clone())],vec!["clip","after"]),
        ("set_node_enabled",vec![("clip",id.clone()),("node",frame.clone()),("enabled",boolean.clone())],vec!["clip","node","enabled"]),
        ("set_grade_precision",vec![("clip",id.clone()),("high_precision",boolean.clone())],vec!["clip","high_precision"]),
        ("set_grade_key",vec![("clip",id.clone()),("node",frame.clone()),("param",json!({"enum":["exposure","contrast","saturation","hue","pivot","temperature","tint","midtone_detail","color_boost","shadows","highlights","luma_mix","lift_r","lift_g","lift_b","gamma_r","gamma_g","gamma_b","gain_r","gain_g","gain_b","offset_r","offset_g","offset_b"]})),("at",frame.clone()),("value",json!({"type":["number","null"]})),("curve",json!({"enum":["linear","hold","smooth"]}))],vec!["clip","node","param","at","value"]),
    ]);
    for command in ["link_clips", "unlink_clips"] {
        out.push((
            command,
            vec![(
                "clips",
                json!({"type":"array","minItems":1,"maxItems":64,"items":id.clone()}),
            )],
            vec!["clips"],
        ));
    }
    out.push(("set_transition",vec![("clip",id.clone()),("transition",json!({"oneOf":[{"type":"null"},{"type":"object","properties":{"kind":{"enum":["CrossDissolve","DipToBlack","ZoomIn","BrightnessFlash"]},"frames":{"type":"integer","minimum":1}},"required":["kind","frames"],"additionalProperties":false}]}))],vec!["clip","transition"]));
    out.push(("add_effect",vec![("clip",id.clone()),("kind",json!({"enum":["GaussianBlur","Sharpen","Mosaic","Invert","BlackAndWhite","Sepia","Glow","Vignette","FilmGrain","ColorTemperature"]}))],vec!["clip","kind"]));
    out.push((
        "remove_effect",
        vec![("clip", id.clone()), ("index", frame.clone())],
        vec!["clip", "index"],
    ));
    out.push(("set_grade",vec![("clip",id.clone()),("node",frame.clone()),("grade",json!({"type":"object","description":"Replace the selected grade node with basic primary settings (unspecified settings reset to neutral).","properties":{"contrast":{"type":"number"},"saturation":{"type":"number"},"temperature":{"type":"number"},"tint":{"type":"number"},"pivot":{"type":"number"},"color_boost":{"type":"number"},"shadows":{"type":"number"},"highlights":{"type":"number"}},"additionalProperties":false}))],vec!["clip","grade"]));
    out.push((
        "set_clip_transform",
        vec![
            ("clip", id.clone()),
            (
                "transform",
                object(
                    [
                        "x",
                        "y",
                        "scale_x",
                        "scale_y",
                        "rotation",
                        "crop_left",
                        "crop_right",
                        "crop_top",
                        "crop_bottom",
                    ]
                    .into_iter()
                    .map(|k| (k, json!({"type":"number"})))
                    .collect(),
                    vec![
                        "x",
                        "y",
                        "scale_x",
                        "scale_y",
                        "rotation",
                        "crop_left",
                        "crop_right",
                        "crop_top",
                        "crop_bottom",
                    ],
                ),
            ),
        ],
        vec!["clip", "transform"],
    ));
    for command in ["add_clip", "insert_clip", "overwrite_clip"] {
        out.push((
            command,
            vec![
                ("track", id.clone()),
                ("media", id.clone()),
                ("start", frame.clone()),
                ("duration", json!({"type":["integer","null"],"minimum":1})),
                ("with_sound", boolean.clone()),
            ],
            vec!["track", "media", "start"],
        ));
    }
    out.push((
        "place_source_range",
        vec![
            ("track", id.clone()),
            ("media", id.clone()),
            ("start", frame.clone()),
            ("source_in", frame.clone()),
            ("duration", json!({"type":["integer","null"],"minimum":1})),
            ("insert", boolean.clone()),
            ("with_sound", boolean.clone()),
        ],
        vec!["track", "media", "start", "source_in"],
    ));
    out.push((
        "ripple_overwrite",
        vec![
            ("clip", id.clone()),
            ("media", id.clone()),
            ("source_in", frame.clone()),
            ("duration", json!({"type":["integer","null"],"minimum":1})),
            ("with_sound", boolean.clone()),
        ],
        vec!["clip", "media", "source_in"],
    ));
    let palette = json!({"type":"array","minItems":4,"maxItems":4,"items":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"integer","minimum":0,"maximum":255}}});
    let generator_settings = object(
        vec![
            (
                "scale",
                json!({"type":"integer","minimum":10,"maximum":400}),
            ),
            (
                "height",
                json!({"type":"integer","minimum":10,"maximum":400}),
            ),
            (
                "line_width",
                json!({"type":"integer","minimum":10,"maximum":400}),
            ),
            (
                "angle",
                json!({"type":"integer","minimum":-180,"maximum":180}),
            ),
            (
                "countdown_start",
                json!({"type":"integer","minimum":1,"maximum":120}),
            ),
        ],
        vec![],
    );
    if let Some((_, fields, _)) = out.iter_mut().find(|(kind, _, _)| *kind == "add_media") {
        if let Some((_, source)) = fields.iter_mut().find(|(name, _)| *name == "source") {
            if let Some(variants) = source["oneOf"].as_array_mut() {
                variants.push(object(
                    vec![
                        ("kind", json!({"const":"generator"})),
                        ("pattern", json!({"enum":picasso_core::GeneratorKind::ALL})),
                        ("colors", palette.clone()),
                        ("settings", generator_settings.clone()),
                    ],
                    vec!["kind", "pattern", "colors"],
                ));
            }
        }
    }
    out.push((
        "set_generator",
        vec![
            ("media", id.clone()),
            ("colors", palette),
            ("settings", generator_settings),
        ],
        vec!["media", "colors", "settings"],
    ));
    out.push((
        "set_clip_sound",
        vec![("clip", id.clone()), ("sound", boolean.clone())],
        vec!["clip", "sound"],
    ));
    for spec in audio_tools::specs()
        .into_iter()
        .chain(edit_tools::specs())
        .chain(color_tools::specs())
    {
        out.retain(|(kind, _, _)| *kind != spec.0);
        out.push(spec);
    }
    out
}
fn edit_category(kind: &str) -> &'static str {
    if kind == "create_effects_clip" {
        return "timeline";
    }
    if kind == "set_blend" {
        return "color";
    }

    if matches!(
        kind,
        "set_track_mix"
            | "set_track_muted"
            | "set_track_solo"
            | "set_clip_audio"
            | "set_clip_sound"
    ) || kind.contains("audio")
        || matches!(
            kind,
            "set_track_fx" | "set_voice_dip" | "set_track_output_bus" | "set_track_recording_input"
        )
    {
        return "audio";
    }
    if matches!(
        kind,
        "set_opacity"
            | "set_clip_transform"
            | "set_transition"
            | "set_title"
            | "set_effect"
            | "set_spectra_branch"
            | "insert_effect"
            | "swap_effects"
            | "set_keyframe"
            | "set_key_curve"
            | "clear_keyframes"
    ) || kind.contains("grade")
        || kind.contains("node")
        || kind.contains("effect")
        || kind.contains("color") && kind != "set_clip_color"
    {
        return "color";
    }
    if matches!(
        kind,
        "rename_project"
            | "set_format"
            | "add_media"
            | "remove_media"
            | "set_media_timecode"
            | "set_generator"
    ) || kind.contains("bin")
    {
        return "project_media";
    }
    "timeline"
}
fn edit_variant((kind, mut props, mut required): EditSpec) -> Value {
    props.push(("command", json!({"const":kind})));
    required.push("command");
    object(props, required)
}
fn parse_edits(a: &Value) -> Result<Vec<Command>> {
    let edits = a["edits"].as_array().ok_or("Supply edits as an array")?;
    if edits.is_empty() || edits.len() > MAX_EDITS {
        return Err("Supply 1–64 edits per transaction".into());
    }
    let specs = edit_specs();
    edits
        .iter()
        .map(|e| {
            let obj = e.as_object().ok_or("Each edit must be an object")?;
            let kind = string(e, "command")?;
            let (_, fields, required) = specs
                .iter()
                .find(|(k, _, _)| *k == kind)
                .ok_or("Unsupported editing command")?;
            if obj
                .keys()
                .any(|k| k != "command" && !fields.iter().any(|(f, _)| *f == k))
                || required.iter().any(|k| !obj.contains_key(*k))
            {
                return Err("Unexpected or missing edit property".into());
            }
            audio_tools::validate(kind, obj)?;
            edit_tools::validate(kind, obj)?;
            color_tools::validate(kind, obj)?;
            for (field, schema) in fields {
                if let Some(value) = obj.get(*field) {
                    validate_schema(value, schema, field)?;
                }
            }
            if matches!(kind, "link_clips" | "unlink_clips")
                && obj["clips"]
                    .as_array()
                    .is_none_or(|a| a.is_empty() || a.len() > 64)
            {
                return Err("Choose 1–64 clips".into());
            }
            if kind == "add_media" {
                let source = obj
                    .get("source")
                    .and_then(Value::as_object)
                    .ok_or("Missing source")?;
                match source.get("kind").and_then(Value::as_str) {
                    Some("solid") if source.len() == 2 && source.contains_key("rgb") => {}
                    Some("gradient")
                        if source.len() == 3
                            && source.contains_key("from")
                            && source.contains_key("to") => {}
                    Some("color_bars") if source.len() == 1 => {}
                    Some("generator")
                        if source.keys().all(|k| {
                            ["kind", "pattern", "colors", "settings"].contains(&k.as_str())
                        }) && source.contains_key("pattern")
                            && source.contains_key("colors") => {}
                    Some("title")
                        if source.keys().all(|k| {
                            ["kind", "text", "size", "x", "y", "bold"].contains(&k.as_str())
                        }) && source
                            .get("text")
                            .and_then(Value::as_str)
                            .is_some_and(|t| t.len() <= 4096) => {}
                    _ => {
                        return Err(
                            "Only native generated media and plain title sources are allowed"
                                .into(),
                        )
                    }
                }
            }
            if obj
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|s| s.len() > 240)
            {
                return Err("Name too long".into());
            }
            serde_json::from_value::<Command>(e.clone())
                .map_err(|err| format!("Invalid edit: {err}"))
        })
        .collect()
}

/// Runtime enforcement of the structural subset used by the advertised native edit schemas.
/// Command-specific validators and the native project transaction still perform semantic checks.
fn validate_schema(value: &Value, schema: &Value, field: &str) -> Result<()> {
    let bad = || format!("Invalid edit value for {field}");
    if let Some(variants) = schema["oneOf"].as_array() {
        if variants
            .iter()
            .filter(|v| validate_schema(value, v, field).is_ok())
            .count()
            != 1
        {
            return Err(bad());
        }
    }
    if let Some(variants) = schema["anyOf"].as_array() {
        if !variants
            .iter()
            .any(|v| validate_schema(value, v, field).is_ok())
        {
            return Err(bad());
        }
    }
    if let Some(expected) = schema.get("const") {
        if value != expected {
            return Err(bad());
        }
    }
    if let Some(choices) = schema["enum"].as_array() {
        if !choices.contains(value) {
            return Err(bad());
        }
    }
    let is_type = |ty: &str| match ty {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "string" => value.is_string(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        _ => false,
    };
    if let Some(ty) = schema["type"].as_str() {
        if !is_type(ty) {
            return Err(bad());
        }
    }
    if let Some(types) = schema["type"].as_array() {
        if !types.iter().filter_map(Value::as_str).any(is_type) {
            return Err(bad());
        }
    }
    if let Some(n) = value.as_f64() {
        if !n.is_finite()
            || schema["minimum"].as_f64().is_some_and(|min| n < min)
            || schema["maximum"].as_f64().is_some_and(|max| n > max)
        {
            return Err(bad());
        }
    }
    if let Some(text) = value.as_str() {
        let count = text.chars().count() as u64;
        if schema["minLength"].as_u64().is_some_and(|v| count < v)
            || schema["maxLength"].as_u64().is_some_and(|v| count > v)
        {
            return Err(bad());
        }
    }
    if let Some(items) = value.as_array() {
        let count = items.len() as u64;
        if schema["minItems"].as_u64().is_some_and(|v| count < v)
            || schema["maxItems"].as_u64().is_some_and(|v| count > v)
        {
            return Err(bad());
        }
        if schema["uniqueItems"].as_bool() == Some(true)
            && items
                .iter()
                .enumerate()
                .any(|(i, v)| items[..i].contains(v))
        {
            return Err(bad());
        }
        let prefix = schema["prefixItems"].as_array();
        for (i, item) in items.iter().enumerate() {
            if let Some(ty) = prefix.and_then(|v| v.get(i)) {
                validate_schema(item, ty, field)?;
            } else if let Some(ty) = schema.get("items") {
                if ty.as_bool() == Some(false) {
                    return Err(bad());
                }
                if ty.is_object() {
                    validate_schema(item, ty, field)?;
                }
            }
        }
    }
    if let Some(obj) = value.as_object() {
        if let Some(required) = schema["required"].as_array() {
            if required
                .iter()
                .filter_map(Value::as_str)
                .any(|k| !obj.contains_key(k))
            {
                return Err(bad());
            }
        }
        if let Some(props) = schema["properties"].as_object() {
            for (k, v) in obj {
                if let Some(ty) = props.get(k) {
                    validate_schema(v, ty, field)?;
                } else if schema["additionalProperties"].as_bool() == Some(false) {
                    return Err(bad());
                }
            }
        }
    }
    Ok(())
}

fn object(fields: Vec<(&str, Value)>, required: Vec<&str>) -> Value {
    let props: serde_json::Map<String, Value> =
        fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    json!({"type":"object","properties":props,"required":required,"additionalProperties":false})
}
fn tool(name: &str, description: &str, schema: Value, read_only: bool) -> Value {
    json!({"name":name,"description":description,"inputSchema":schema,"annotations":{"readOnlyHint":read_only,"destructiveHint":!read_only,"openWorldHint":false}})
}
fn tools() -> Vec<Value> {
    let path = json!({"type":"string","description":"Workspace-relative file path, no hidden paths or symlinks"});
    let revision = json!({"type":"integer","minimum":0});
    let discard = json!({"type":"boolean","default":false});
    let pages = || {
        vec![
            ("offset", json!({"type":"integer","minimum":0})),
            ("limit", json!({"type":"integer","minimum":1,"maximum":100})),
        ]
    };
    // The full list is queryable through list_edit_commands; don't inflate every MCP host's
    // context with two copies of the large native command schema. All fields are still validated.
    let command_names: Vec<_> = edit_specs().iter().map(|(name, _, _)| *name).collect();
    let edits = json!({"type":"array","minItems":1,"maxItems":64,"items":{"type":"object","properties":{"command":{"enum":command_names}},"required":["command"],"description":"Use list_edit_commands to retrieve exact per-command parameters; every field is validated."}});
    let mut clips = pages();
    clips.push(("track", json!({"type":"integer","minimum":1})));
    let mut list=vec![
        tool("create_project","Create a new in-memory project. Save a snapshot explicitly.",object(vec![("name",json!({"type":"string","maxLength":120})),("discard_unsaved",discard.clone())],vec!["name"]),false),
        tool("open_project","Open a native .picasso JSON or SQLite project in the workspace; original is never changed.",object(vec![("path",path.clone()),("discard_unsaved",discard)],vec!["path"]),false),
        tool("inspect_project","Read active timeline summary, frame rate, duration and revision.",object(vec![],vec![]),true),
        tool("list_tracks","Paged active timeline tracks and IDs.",object(pages(),vec![]),true),
        tool("list_clips","Paged editable clips with record/source frame positions and IDs.",object(clips,vec![]),true),
        tool("inspect_clip","Inspect one active clip's native edit and mixer state, paged color nodes and bounded native-effect parameters, without revealing file paths or embedded image payloads.",object(vec![("clip",json!({"type":"integer","minimum":1})),("offset",json!({"type":"integer","minimum":0})),("limit",json!({"type":"integer","minimum":1,"maximum":16}))],vec!["clip"]),true),
        tool("list_media","Paged project media metadata (no filesystem paths).",object(pages(),vec![]),true),
        tool("list_timelines","Paged real project timelines and active timeline ID.",object(pages(),vec![]),true),
        tool("list_markers","Paged timeline markers.",object(pages(),vec![]),true),
        tool("preview_edits","Validate and simulate an atomic transaction without changing the open project. Use native frame units.",object(vec![("revision",revision.clone()),("edits",edits.clone())],vec!["revision","edits"]),true),
        tool("apply_edits","Apply a bounded validated transaction as one undo step. Requires current revision; original file untouched.",object(vec![("revision",revision.clone()),("edits",edits)],vec!["revision","edits"]),false),
        tool("undo","Undo the last edit transaction.",object(vec![("revision",revision.clone())],vec!["revision"]),false),
        tool("redo","Redo the last edit transaction.",object(vec![("revision",revision.clone())],vec!["revision"]),false),
        tool("register_media","Register an explicitly named local workspace media file with a declared timeline-frame length. Does not probe or decode the media; verify footage in the desktop app.",object(vec![("revision",revision.clone()),("path",path.clone()),("kind",json!({"enum":["video","audio","image"]})),("name",json!({"type":"string","maxLength":240})),("duration_frames",json!({"type":"integer","minimum":1}))],vec!["revision","path","kind","name","duration_frames"]),false),
        tool("preview_frame","Render a real PNG image of a timeline frame (generated/still-only projects; local scoped PNG/JPEG; no OpenFX). Image is returned to the connected client.",object(vec![("revision",revision.clone()),("frame",json!({"type":"integer","minimum":0}))],vec!["revision","frame"]),true),
        tool("export_video","Render a bounded silent H.264 MP4 via the native export engine from generated/still-only projects. At most 240 frames/10 seconds, no external plugins or containers; never overwrite.",object(vec![("revision",revision.clone()),("path",path.clone()),("start",json!({"type":"integer","minimum":0})),("end",json!({"type":"integer","minimum":1})),("width",json!({"type":"integer","minimum":16,"maximum":1280})),("height",json!({"type":"integer","minimum":16,"maximum":720}))],vec!["revision","path","start","end"]),false),
        tool("save_project","Save a new native SQLite .picasso snapshot; never overwrite existing files.",object(vec![("revision",revision.clone()),("path",path.clone())],vec!["revision","path"]),false),
        tool("export_timeline","Export editable active timeline to a new OTIO or FCP XML file; reports unsupported clips.",object(vec![("revision",revision),("path",path.clone()),("format",json!({"enum":["otio","xml"]}))],vec!["revision","path","format"]),false),
    ];
    if video::available() {
        list.push(tool("preview_timeline_video","Compose a real low-resolution review PNG of an edited timeline with scoped MP4/MOV footage and native effects. Isolated timestamp seek; approximate source timing, no audio, no external plugins, no final delivery. At most six decoded source pictures per call.",object(vec![("revision",json!({"type":"integer","minimum":0})),("frame",json!({"type":"integer","minimum":0}))],vec!["revision","frame"]),true));
        list.push(tool("import_video","Probe and decode the first frame of an explicitly selected local MP4/MOV inside an isolated Linux decoder, then register actual video facts and frame duration in the active project. No full-file or audio certification.",object(vec![("revision",json!({"type":"integer","minimum":0})),("path",path.clone()),("name",json!({"type":"string","maxLength":240}))],vec!["revision","path","name"]),false));
        list.push(tool("inspect_video","Inspect actual stream codec/dimensions/frame rate/duration of an explicitly selected local MP4/MOV file, using an isolated Linux decoder with no network. No media or project registration.",object(vec![("path",path.clone())],vec!["path"]),true));
        list.push(tool("preview_video_frame","Return an actual PNG picture of an explicitly selected local MP4/MOV at the requested time in ms. Decoder is isolated, no network/other workspace files; connected client receives the image.",object(vec![("path",path),("time_ms",json!({"type":"integer","minimum":0,"maximum":7200000}))],vec!["path","time_ms"]),true));
    }
    list.push(tool("list_edit_commands","Discover actual supported native edit commands with paged exact argument schemas. Filter by category or command name. Read this before constructing a transaction.",object(vec![("category",json!({"enum":["all","timeline","audio","color","project_media"],"default":"all"})),("search",json!({"type":"string","maxLength":128})),("offset",json!({"type":"integer","minimum":0})),("limit",json!({"type":"integer","minimum":1,"maximum":20}))],vec![]),true));
    for (name,category,description) in [("edit_timeline","timeline","Native timeline edit transaction: placement, trim, split, speed, markers, multicam and compound operations."),("edit_audio","audio","Native Decibel transaction: track/clip mixer, buses, native inserts and automation."),("edit_color","color","Native Color/Spectra transaction: editable grades, effects, transitions, transforms and keyframes."),("edit_project_media","project_media","Native project and media pool transaction: format, generator media, bins and metadata.")] {
        let variants:Vec<_>=edit_specs().into_iter().filter(|(k,_,_)|edit_category(k)==category).map(edit_variant).collect();
        let domain_edits=json!({"type":"array","minItems":1,"maxItems":64,"items":{"oneOf":variants}});
        list.push(tool(name,&format!("{description} Set dry_run true to preview or false to commit as one Undo step. Mixed-domain transactions use apply_edits."),object(vec![("revision",json!({"type":"integer","minimum":0})),("dry_run",json!({"type":"boolean"})),("edits",domain_edits)],vec!["revision","dry_run","edits"]),false));
    }
    list.push(tool("inspect_color_node","Read one native Color node's editable settings; explicitly indicate any omitted LUT, raster, depth, animation or unsupported payload. Don't blindly replace a partial grade.",object(vec![("clip",json!({"type":"integer","minimum":1})),("node",json!({"type":"integer","minimum":0}))],vec!["clip","node"]),true));
    list.push(tool("inspect_keyframes","Paged exact native keyframe values, timing and curves for a clip, or for one selected Color node. Clip-local frame positions.",object(vec![("clip",json!({"type":"integer","minimum":1})),("node",json!({"type":"integer","minimum":0})),("offset",json!({"type":"integer","minimum":0})),("limit",json!({"type":"integer","minimum":1,"maximum":100}))],vec!["clip"]),true));
    list.push(tool("list_generators","List all actual native generators and their default palettes/settings; use add_media generator source and set_generator to create/edit.",object(vec![],vec![]),true));
    list.extend(delivery::tools());
    list.extend(caption_tools::tools());
    list.push(tool("list_video_effects","Paged real built-in video effect catalog with native defaults and parameter descriptions. Filter by effect name or parameter.",object(vec![("offset",json!({"type":"integer","minimum":0})),("limit",json!({"type":"integer","minimum":1,"maximum":50})),("search",json!({"type":"string","maxLength":128}))],vec![]),true));
    list.push(tool("export_edit_request","Validate and export a new reviewed desktop edit request against an exact clean base snapshot. The user must explicitly review and Apply in Picasso; no automatic live writes. Only supported review-safe native commands.",object(vec![("revision",json!({"type":"integer","minimum":0})),("path",json!({"type":"string","description":"New workspace-relative .picasso-edit.json path"})),("edits",json!({"type":"array","minItems":1,"maxItems":64,"items":{"type":"object","required":["command"],"description":"Use list_edit_commands for exact schema"}}))],vec!["revision","path","edits"]),false));
    list.extend(workspace_tools::tools());
    list.extend(interchange::tools());
    list.extend(edit_tools::read_specs());
    list.push(tool("import_pcm_wav","Validate actual scoped stereo 48 kHz RIFF PCM16/24 WAV, derive sample-exact source duration, and register it in the active media pool. No other codecs or arbitrary file access.",object(vec![("revision",json!({"type":"integer","minimum":0})),("path",json!({"type":"string"})),("name",json!({"type":"string","maxLength":240}))],vec!["revision","path","name"]),false));
    list.push(tool("export_timeline_wav","Render actual native mixed audio to a new PCM24 stereo WAV at 48 kHz, with real track/bus effects and pre-roll. Strict validated scoped PCM16/24 stereo WAV sources only; max 15s range within first 60s. No fallback or overwrite.",object(vec![("revision",json!({"type":"integer","minimum":0})),("start",json!({"type":"integer","minimum":0})),("end",json!({"type":"integer","minimum":1})),("path",json!({"type":"string"}))],vec!["revision","start","end","path"]),false));
    list.push(tool("analyse_timeline_mix","Measure actual native mixed audio (peak/RMS/LUFS/estimated true peak/clipping) using validated scoped stereo 48 kHz PCM16/24 WAV only, real track/bus effects, at most 15s range within first 60s. No raw audio returned.",object(vec![("revision",json!({"type":"integer","minimum":0})),("start",json!({"type":"integer","minimum":0})),("end",json!({"type":"integer","minimum":1}))],vec!["revision","start","end"]),true));
    list.push(tool("speech_recognition_status","Check whether an explicitly configured local speech model/runtime is available. Configuration is not proof of actual successful inference. No provider, credentials or runtime paths are exposed.",object(vec![],vec![]),true));
    #[cfg(target_os = "linux")]
    if asr_tools::status()["configured"].as_bool() == Some(true) {
        list.push(tool("transcribe_timeline_audio","Transcribe the actual scoped native timeline mix using the launch-configured local Faster-Whisper model in Linux isolation. Default scoped_pcm_mix accepts validated WAV; explicit scoped_av_mix additionally accepts one contiguous zero-origin 48k mono/stereo AAC or PCM16/24 stream per approved short MP4/MOV source. Returns model-derived absolute frame cues for review and create_caption_track; no edit, raw audio or model download. Max 15s selection within first 60s.",object(vec![("revision",json!({"type":"integer","minimum":0})),("start",json!({"type":"integer","minimum":0})),("end",json!({"type":"integer","minimum":1})),("language",json!({"enum":picasso_asr::languages()})),("max_words",json!({"type":"integer","minimum":1,"maximum":15,"default":8})),("audio_mode",json!({"enum":["scoped_pcm_mix","scoped_av_mix"],"default":"scoped_pcm_mix"}))],vec!["revision","start","end"]),true));
    }
    list.push(tool(
        "list_audio_buses",
        "List real project mix buses and routing.",
        object(vec![], vec![]),
        true,
    ));
    list.push(tool(
        "inspect_audio_bus",
        "Inspect one actual audio bus mixer, routing and insert/automation state.",
        object(
            vec![("bus", json!({"type":"integer","minimum":1}))],
            vec!["bus"],
        ),
        true,
    ));
    list.push(tool(
        "inspect_track_audio",
        "Inspect one real native track mixer and effects state.",
        object(
            vec![("track", json!({"type":"integer","minimum":1}))],
            vec!["track"],
        ),
        true,
    ));
    list.push(tool(
        "list_audio_effects",
        "List actual built-in Decibel audio effects and native parameter ranges/defaults.",
        object(vec![], vec![]),
        true,
    ));
    list
}

fn advertised_tools() -> &'static [Value] {
    static TOOLS: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    TOOLS.get_or_init(tools).as_slice()
}
fn error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn reply(id: Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}
fn dispatch(w: &mut Workspace, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = msg["method"].as_str() else {
        return Some(error(id, -32600, "Invalid request"));
    };
    if msg["jsonrpc"] != "2.0" {
        return Some(error(id, -32600, "Invalid JSON-RPC version"));
    }
    msg.get("id")?;
    if !(id.is_string() || id.is_number()) {
        return Some(error(Value::Null, -32600, "Invalid request ID"));
    }
    let p = &msg["params"];
    Some(match method {
        "initialize" => {
            let Some(requested) = p["protocolVersion"].as_str() else {
                return Some(error(id, -32602, "Missing protocolVersion"));
            };
            let version =
                if ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"].contains(&requested) {
                    requested
                } else {
                    "2025-06-18"
                };
            w.initialized = true;
            reply(
                id,
                json!({"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"picasso-suite","version":env!("CARGO_PKG_VERSION")},"instructions":"Local video editing workspace. Inspect project and use preview_edits before apply_edits. All changes remain in memory until a new snapshot is saved. No cloud provider or network service is required."}),
            )
        }
        "ping" => reply(id, json!({})),
        _ if !w.initialized => error(id, -32002, "Initialize first"),
        "tools/list" => reply(id, json!({"tools":advertised_tools()})),
        "tools/call" => {
            let name = p["name"].as_str().unwrap_or("");
            let empty = json!({});
            let args = p.get("arguments").unwrap_or(&empty);
            // Validate the advertised argument contract at the wire boundary, then apply the
            // native command-specific semantic validation inside the tool.
            let result = advertised_tools()
                .iter()
                .find(|t| t["name"] == name)
                .ok_or_else(|| "Unknown or unavailable tool".to_owned())
                .and_then(|t| validate_schema(args, &t["inputSchema"], "tool arguments"))
                .and_then(|()| w.call(name, args));
            let (mut body, is_error) = match result {
                Ok(v) => (v, false),
                Err(e) => (json!({"error":e}), true),
            };
            let image = body.as_object_mut().and_then(|o| o.remove("_mcp_image"));
            let mut content = vec![json!({"type":"text","text":body.to_string()})];
            if let Some(data) = image {
                content.push(json!({"type":"image","mimeType":"image/png","data":data}));
            }
            reply(id, json!({"content":content,"isError":is_error}))
        }
        _ => error(id, -32601, "Method not found"),
    })
}

pub(crate) fn serve(root: &Path) -> Result<()> {
    let mut workspace = Workspace::new(root)?;
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    loop {
        let mut line = Vec::new();
        // Bound each line before parsing. If oversized, terminate instead of buffering untrusted data.
        let n = (&mut input)
            .take(MAX_MESSAGE + 1)
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if n as u64 > MAX_MESSAGE {
            return Err("MCP message exceeds 512 KiB".into());
        }
        let result = match serde_json::from_slice::<Value>(&line) {
            Ok(msg) => dispatch(&mut workspace, msg),
            Err(_) => Some(error(Value::Null, -32700, "Parse error")),
        };
        if let Some(result) = result {
            serde_json::to_writer(&mut output, &result).map_err(|e| e.to_string())?;
            output
                .write_all(b"\n")
                .and_then(|()| output.flush())
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
