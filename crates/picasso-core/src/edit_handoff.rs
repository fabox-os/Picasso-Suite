//! Reviewed, inert AI-assisted edit handoffs. This is a document exchange, not a server:
//! no file, plugin, network or process access. The GUI must explicitly select and review the
//! document against the current project before applying a single native Session transaction.

use crate::{ColorGrade, Command, MediaSource, Outcome, Project};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const VERSION: u32 = 1;
pub const MAX_BYTES: usize = 512 * 1024;
pub const MAX_EDITS: usize = 64;
const MAX_PROJECT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct HandoffError(String);
type Result<T> = std::result::Result<T, HandoffError>;
fn bad(message: impl Into<String>) -> HandoffError {
    HandoffError(message.into())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditHandoff {
    pub version: u32,
    pub base_project_hash: String,
    pub edits: Vec<Command>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    pub timeline: String,
    pub duration_frames: u64,
    pub tracks: usize,
    pub clips: usize,
    pub media: usize,
    pub markers: usize,
    pub timelines: usize,
}

impl Stats {
    fn from(project: &Project) -> Self {
        Self {
            timeline: project.timeline_name.clone(),
            duration_frames: project.duration(),
            tracks: project.tracks.len(),
            clips: project.tracks.iter().map(|t| t.clips.len()).sum(),
            media: project.media.len(),
            markers: project.markers.len(),
            timelines: project.timelines.len() + 1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Review {
    pub before: Stats,
    pub after: Stats,
    pub added_clips: usize,
    pub removed_clips: usize,
    pub changed_clips: usize,
    pub outcomes: Vec<Outcome>,
    pub targets: Vec<String>,
}

/// SHA-256 binds the edit request to the exact native serialized project state; not a secret or
/// a signature. The explicit local user review is the authority for applying the document.
pub fn fingerprint(project: &Project) -> Result<String> {
    let json = project.to_json().map_err(|e| bad(e.to_string()))?;
    if json.len() > MAX_PROJECT_BYTES {
        return Err(bad("Project exceeds the 8 MiB reviewed-edit budget"));
    }
    Ok(format!("{:x}", Sha256::digest(json.as_bytes())))
}

fn short_name(name: &str) -> bool {
    name.len() <= 240 && !name.chars().any(|c| c.is_control())
}

/// Keep the request a bounded native edit, not a way to smuggle arbitrary raster/LUT data.
/// Native grade primaries, including RGB wheels, are numeric and contain no external reference.
fn primary_grade(grade: &ColorGrade) -> bool {
    let simple = ColorGrade {
        lift: grade.lift,
        gamma: grade.gamma,
        gain: grade.gain,
        offset: grade.offset,
        contrast: grade.contrast,
        saturation: grade.saturation,
        temperature: grade.temperature,
        tint: grade.tint,
        pivot: grade.pivot,
        color_boost: grade.color_boost,
        shadows: grade.shadows,
        highlights: grade.highlights,
        hue: grade.hue,
        midtone_detail: grade.midtone_detail,
        luma_mix: grade.luma_mix,
        color_space: grade.color_space,
        ..Default::default()
    };
    *grade == simple
}

/// Advanced native grading is safe only when every value survives native sanitation unchanged
/// and no generated image, tracking payload, LUT, depth map or animation is included.
/// Explicitly reconstruct the allowlist so future fields cannot silently enter the handoff.
fn safe_grade(grade: &ColorGrade) -> bool {
    use picasso_color::{WindowShape, MAX_BRUSH_POINTS, MAX_WINDOWS, MAX_WINDOW_POINTS};
    if grade.lut.is_some()
        || grade.depth.is_some()
        || !grade.animation.is_empty()
        || grade.highlight
        || !short_name(&grade.label)
        || grade.label.chars().count() > 64
        || grade.windows.len() > MAX_WINDOWS
        || grade
            .curves
            .points
            .iter()
            .chain(&grade.curves.hue_points)
            .any(|points| !(2..=32).contains(&points.len()))
        || grade.windows.iter().any(|w| {
            w.shape == WindowShape::Raster
                || !w.raster.is_empty()
                || w.raster_reference_frame.is_some()
                || w.raster_motion.is_some()
                || w.raster_sequence.is_some()
                || match w.shape {
                    WindowShape::Brush => w.points.len() > MAX_BRUSH_POINTS,
                    WindowShape::Polygon | WindowShape::BSpline => {
                        !(w.shape.min_points()..=MAX_WINDOW_POINTS).contains(&w.points.len())
                    }
                    _ => !w.points.is_empty(),
                }
        })
    {
        return false;
    }
    let allowed = ColorGrade {
        lift: grade.lift,
        gamma: grade.gamma,
        gain: grade.gain,
        offset: grade.offset,
        contrast: grade.contrast,
        pivot: grade.pivot,
        saturation: grade.saturation,
        temperature: grade.temperature,
        tint: grade.tint,
        midtone_detail: grade.midtone_detail,
        color_boost: grade.color_boost,
        shadows: grade.shadows,
        highlights: grade.highlights,
        hue: grade.hue,
        luma_mix: grade.luma_mix,
        color_space: grade.color_space,
        log: grade.log.clone(),
        tonal: grade.tonal.clone(),
        mixer: grade.mixer.clone(),
        hue_warp: grade.hue_warp.clone(),
        curves: grade.curves.clone(),
        enabled: grade.enabled,
        qualifier: grade.qualifier.clone(),
        windows: grade.windows.clone(),
        key_output: grade.key_output,
        matte_alpha: grade.matte_alpha,
        label: grade.label.clone(),
        mode: grade.mode,
        mix: grade.mix,
        ..Default::default()
    };
    *grade == allowed && grade.clone().sanitized() == *grade
}

fn native_audio(fx: &crate::TrackFx) -> bool {
    fx.chain.len() <= crate::MAX_CHAIN
        && fx.automation.len() <= crate::MAX_CHAIN * crate::MAX_PARAMS
        && fx
            .automation
            .iter()
            .all(|lane| lane.keys.len() <= crate::MAX_AUDIO_FX_KEYS)
        && fx
            .automation
            .iter()
            .map(|lane| lane.keys.len())
            .sum::<usize>()
            <= 2048
}
fn imported_tracks(tracks: &[crate::ImportedTrack], markers: &[crate::Marker]) -> bool {
    tracks.len() <= 32
        && tracks.iter().map(|t| t.clips.len()).sum::<usize>() <= 256
        && tracks
            .iter()
            .flat_map(|t| &t.clips)
            .all(|c| short_name(&c.name))
        && markers.len() <= 256
        && markers.iter().all(|m| short_name(&m.name))
}

/// Explicit typed allowlist. It is intentionally broader than the simple MCP menu schemas, but
/// no command can carry a source path, executable, plugin identity, raw raster/LUT, or external
/// model request. The 64-command/512 KiB envelope and native validation remain authoritative.
fn allowed(command: &Command) -> bool {
    use Command::*;
    match command {
        RenameProject { name }
        | RenameClip { name, .. }
        | NewTimeline { name }
        | RenameTimeline { name, .. }
        | SetMarker { name, .. }
        | AddBin { name }
        | RenameBin { name, .. }
        | AddAudioBus { name }
        | CreateEffectsClip { name, .. } => short_name(name),
        SetFormat { width, height, fps } => {
            *width > 0
                && *height > 0
                && *width <= 8192
                && *height <= 8192
                && u64::from(*width) * u64::from(*height) <= 35_389_440
                && fps.is_valid()
                && fps.as_f64() <= 120.0
        }
        AddMedia { name, source, .. } => {
            short_name(name)
                && match source {
                    MediaSource::Solid { .. }
                    | MediaSource::Gradient { .. }
                    | MediaSource::ColorBars
                    | MediaSource::Generator { .. }
                    | MediaSource::EffectsClip => true,
                    MediaSource::Title(title) => title.text.len() <= 4096,
                    _ => false,
                }
        }
        SetTitle { title, .. } => title.text.len() <= 4096,
        LinkClips { clips } | UnlinkClips { clips } | AlignClips { clips } => {
            !clips.is_empty() && clips.len() <= MAX_EDITS
        }
        CreateCompound { clips, name } => {
            short_name(name) && !clips.is_empty() && clips.len() <= MAX_EDITS
        }
        CreateMulticam { name, angles } => {
            short_name(name)
                && (2..=crate::MAX_ANGLES).contains(&angles.len())
                && angles.iter().all(|(_, offset)| {
                    offset.unsigned_abs() <= crate::multicam::MAX_ANGLE_OFFSET as u64
                })
        }
        SetAudioLinkGroup { tracks, .. } => !tracks.is_empty() && tracks.len() <= MAX_EDITS,
        AddSmartBin {
            name,
            contains,
            kind,
        } => {
            short_name(name) && short_name(contains) && kind.as_ref().is_none_or(|k| k.len() <= 64)
        }
        SetHdrGrade { grade, .. } => grade.is_valid(),
        SetGrade { grade, node, .. } => {
            safe_grade(grade)
                && (*node != 0
                    || !matches!(
                        grade.mode,
                        picasso_color::NodeMode::Parallel | picasso_color::NodeMode::Layer
                    ))
        }
        SetPhotoEdit { edit, .. } => primary_grade(&edit.grade),
        SetMediaNotes { notes, .. } => {
            notes.reel.len() <= 512
                && notes.scene.len() <= 512
                && notes.take.len() <= 512
                && notes.camera.len() <= 512
                && notes.keywords.len() <= 2048
                && notes.description.len() <= 4096
        }
        SetMediaTimecode { timecode, .. } => timecode
            .as_ref()
            .is_none_or(|t| t.len() <= 64 && !t.chars().any(|c| c.is_control())),
        SetTransition { transition, .. } => {
            transition.is_none_or(|t| t.settings.sanitized() == t.settings)
        }
        SetTrackFx { fx, .. } => native_audio(fx),
        SetAudioBus { bus } => short_name(&bus.name) && native_audio(&bus.fx),
        SetEffects { effects, .. } => effects.len() <= crate::MAX_EFFECTS,
        PlaceClips { starts } => !starts.is_empty() && starts.len() <= MAX_EDITS,
        ApplyBeatLook { beats, .. } => beats.len() <= 512,
        SetVoiceDip { voice_dip, .. } => voice_dip.as_ref().is_none_or(|d| d.dips.len() <= 512),
        ImportTimeline {
            name,
            tracks,
            markers,
        }
        | ImportCompound {
            name,
            tracks,
            markers,
            ..
        } => short_name(name) && imported_tracks(tracks, markers),
        AddTrack { .. }
        | RemoveTrack { .. }
        | RemoveMedia { .. }
        | SetTrackLocked { .. }
        | SetTrackMuted { .. }
        | SetTrackSolo { .. }
        | SetTrackPicture { .. }
        | SetTrackMix { .. }
        | AddClip { .. }
        | InsertClip { .. }
        | OverwriteClip { .. }
        | PlaceSourceRange { .. }
        | RippleOverwrite { .. }
        | FitToFill { .. }
        | PlaceOnTop { .. }
        | SetLinkedSelection { .. }
        | ReplaceClip { .. }
        | RollTrim { .. }
        | SlipClip { .. }
        | SlideClip { .. }
        | MoveClip { .. }
        | TrimStart { .. }
        | TrimEnd { .. }
        | Split { .. }
        | Delete { .. }
        | RippleDelete { .. }
        | SetOpacity { .. }
        | SetGradeKey { .. }
        | SetGradePrecision { .. }
        | AddSerialNode { .. }
        | DeleteNode { .. }
        | SetNodeEnabled { .. }
        | ResetNodes { .. }
        | SetClipEnabled { .. }
        | SetClipTransform { .. }
        | SetBlend { .. }
        | SetKeyframe { .. }
        | SetKeyCurve { .. }
        | ClearKeyframes { .. }
        | AddEffect { .. }
        | InsertEffect { .. }
        | SetEffect { .. }
        | RemoveEffect { .. }
        | SwapEffects { .. }
        | SetSpectraBranch { .. }
        | SetClipSpeed { .. }
        | SetClipAudio { .. }
        | SetClipSound { .. }
        | SwitchTimeline { .. }
        | DeleteTimeline { .. }
        | SetClipLocked { .. }
        | SetClipColor { .. }
        | SetReverse { .. }
        | SetFreeze { .. }
        | DeleteMarker { .. }
        | ClearMarkers
        | SetMarks { .. }
        | SetGenerator { .. }
        | DecomposeCompound { .. }
        | InsertGap { .. }
        | DeleteMulticam { .. }
        | SetAngleOffset { .. }
        | PlaceMulticam { .. }
        | SwitchAngle { .. }
        | SwitchAngleWithSound { .. }
        | DeleteBin { .. }
        | SetMediaBin { .. }
        | DeleteSmartBin { .. }
        | RemoveAudioBus { .. }
        | SetTrackOutputBus { .. } => true,
        // File/path, device routing, OpenFX, opaque assets, and arbitrary analysis outputs are
        // explicitly excluded, even if a future bridge exposes them for an independent project.
        _ => false,
    }
}

fn validate_envelope(envelope: &EditHandoff) -> Result<()> {
    if envelope.version != VERSION {
        return Err(bad("Unsupported edit handoff version"));
    }
    if envelope.base_project_hash.len() != 64
        || !envelope
            .base_project_hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(bad("Invalid base project fingerprint"));
    }
    if envelope.edits.is_empty() || envelope.edits.len() > MAX_EDITS {
        return Err(bad("A reviewed request needs 1–64 edits"));
    }
    for (i, c) in envelope.edits.iter().enumerate() {
        if !allowed(c) {
            return Err(bad(format!(
                "Edit {} ({}) is not permitted in a reviewed handoff",
                i + 1,
                c.label()
            )));
        }
    }
    Ok(())
}

pub fn parse(bytes: &[u8]) -> Result<EditHandoff> {
    if bytes.len() > MAX_BYTES {
        return Err(bad("Edit request exceeds 512 KiB"));
    }
    let document = serde_json::from_slice::<EditHandoff>(bytes)
        .map_err(|e| bad(format!("Invalid edit request: {e}")))?;
    validate_envelope(&document)?;
    Ok(document)
}

pub fn encode(project: &Project, edits: &[Command]) -> Result<Vec<u8>> {
    let document = EditHandoff {
        version: VERSION,
        base_project_hash: fingerprint(project)?,
        edits: edits.to_vec(),
    };
    review(project, &document)?;
    let bytes = serde_json::to_vec_pretty(&document).map_err(|e| bad(e.to_string()))?;
    if bytes.len() > MAX_BYTES {
        return Err(bad("Edit request exceeds 512 KiB"));
    }
    Ok(bytes)
}

/// Native, human-readable target names and positions at the moment this command is evaluated.
/// Raw project paths are never used. The GUI also exposes the complete allowlisted parameters.
fn target_summary(project: &Project, command: &Command) -> String {
    let Ok(value) = serde_json::to_value(command) else {
        return String::new();
    };
    let mut details = Vec::new();
    let label = |s: &str| {
        s.chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect::<String>()
    };
    for key in ["clip", "left", "right"] {
        if let Some(id) = value[key].as_u64() {
            if let Some((track, clip)) = project.clip(crate::ClipId(id)) {
                details.push(format!(
                    "{} / {} [{}–{}]",
                    label(&track.name),
                    label(&clip.name),
                    clip.start,
                    clip.end()
                ));
            }
        }
    }
    if let Some(id) = value["track"].as_u64() {
        if let Some(track) = project.track(crate::TrackId(id)) {
            details.push(label(&track.name));
        }
    }
    if let Some(id) = value["media"].as_u64() {
        if let Some(media) = project.media(crate::MediaId(id)) {
            details.push(label(&media.name));
        }
    }
    if let Some(frame) = value["frame"].as_u64() {
        details.push(format!("Frame {frame}"));
    }
    details.join(" · ")
}

/// Validate the entire transaction on a private copy, using the exact native commands. No partial
/// edit or source access occurs. The desktop repeats this review immediately before committing.
pub fn review(project: &Project, envelope: &EditHandoff) -> Result<Review> {
    validate_envelope(envelope)?;
    if fingerprint(project)? != envelope.base_project_hash {
        return Err(bad("This request was made for a different project state. Export a fresh base snapshot and ask the client to prepare a new request."));
    }
    let before = Stats::from(project);
    let mut draft = project.clone();
    let mut outcomes = Vec::with_capacity(envelope.edits.len());
    let mut targets = Vec::with_capacity(envelope.edits.len());
    for (i, edit) in envelope.edits.iter().enumerate() {
        targets.push(target_summary(&draft, edit));
        outcomes.push(
            edit.clone()
                .apply(&mut draft)
                .map_err(|e| bad(format!("Edit {} ({}): {e}", i + 1, edit.label())))?,
        );
    }
    draft
        .validate()
        .map_err(|e| bad(format!("Invalid resulting project: {e}")))?;
    fingerprint(&draft)?;
    let after = Stats::from(&draft);
    // Compare all timelines, not only the active one; IDs are native project-wide.
    let clips =
        |p: &Project| -> std::collections::BTreeMap<crate::ClipId, (crate::TrackId, crate::Clip)> {
            p.tracks
                .iter()
                .chain(p.timelines.iter().flat_map(|t| t.tracks.iter()))
                .flat_map(|t| t.clips.iter().map(move |c| (c.id, (t.id, c.clone()))))
                .collect()
        };
    let old = clips(project);
    let new = clips(&draft);
    let added_clips = new.keys().filter(|id| !old.contains_key(id)).count();
    let removed_clips = old.keys().filter(|id| !new.contains_key(id)).count();
    let changed_clips = new
        .iter()
        .filter(|(id, c)| old.get(id).is_some_and(|o| o != *c))
        .count();
    Ok(Review {
        before,
        after,
        added_clips,
        removed_clips,
        changed_clips,
        outcomes,
        targets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MediaId, Session};
    #[test]
    fn exact_base_roundtrip_review_and_one_undo(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut p = Project::start("Editorial base");
        let Outcome::Media(media) = (Command::AddMedia {
            name: "Slate".into(),
            source: MediaSource::Solid { rgb: [20, 40, 120] },
            length: None,
            default_duration: 24,
        })
        .apply(&mut p)?
        else {
            return Err(bad("media").into());
        };
        let track = p.tracks[0].id;
        let Outcome::Clip(clip) = (Command::AddClip {
            track,
            media,
            start: 0,
            duration: None,
            with_sound: false,
        })
        .apply(&mut p)?
        else {
            return Err(bad("clip").into());
        };
        let reopened = Project::from_json(&p.to_json()?)?;
        assert_eq!(fingerprint(&p)?, fingerprint(&reopened)?);
        let edits = vec![
            Command::Split { clip, at: 12 },
            Command::SetMarker {
                frame: 12,
                name: "Review".into(),
                color: 2,
            },
        ];
        let request = parse(&encode(&reopened, &edits)?)?;
        let plan = review(&p, &request)?;
        assert_eq!(plan.before.clips, 1);
        assert_eq!(plan.after.clips, 2);
        assert_eq!(plan.added_clips, 1);
        assert_eq!(p.tracks[0].clips.len(), 1);
        let mut s = Session::new(p.clone());
        s.dispatch_all(request.edits)?;
        assert_eq!(s.project().tracks[0].clips.len(), 2);
        assert!(s.undo());
        assert_eq!(s.project(), &p);
        assert!(encode(
            &p,
            &[Command::RelinkMedia {
                media,
                path: "/etc/passwd".into()
            }]
        )
        .is_err());
        assert!(encode(
            &p,
            &[Command::AddMedia {
                name: "External".into(),
                source: MediaSource::Video {
                    path: "/etc/passwd".into()
                },
                length: Some(10),
                default_duration: 10
            }]
        )
        .is_err());
        assert!(encode(
            &p,
            &[Command::ReplaceClip {
                clip,
                media: MediaId(u64::MAX)
            }]
        )
        .is_err());
        let mut changed = p.clone();
        Command::RenameProject {
            name: "Changed".into(),
        }
        .apply(&mut changed)?;
        let request = parse(&encode(&p, &edits)?)?;
        assert!(review(&changed, &request).is_err());
        Ok(())
    }

    #[test]
    fn reviewed_advanced_grade_has_exact_pixels_and_rejects_raster(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut p = Project::start("Grade review");
        let Outcome::Media(media) = (Command::AddMedia {
            name: "Slate".into(),
            source: MediaSource::Solid {
                rgb: [100, 100, 100],
            },
            length: None,
            default_duration: 24,
        })
        .apply(&mut p)?
        else {
            return Err(bad("media").into());
        };
        let track = p.tracks[0].id;
        let Outcome::Clip(clip) = (Command::AddClip {
            track,
            media,
            start: 0,
            duration: None,
            with_sound: false,
        })
        .apply(&mut p)?
        else {
            return Err(bad("clip").into());
        };
        let mut grade = ColorGrade {
            label: "Local lift".into(),
            offset: [0.25; 3],
            windows: vec![crate::PowerWindow {
                shape: picasso_color::WindowShape::Polygon,
                points: vec![[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]],
                softness: 0.,
                ..Default::default()
            }],
            ..Default::default()
        };
        grade.curves.points[0] = vec![[0., 0.], [0.5, 0.6], [1., 1.]];
        let command = |grade: ColorGrade| Command::SetGrade {
            clip,
            node: 0,
            grade,
        };
        let request = parse(&encode(&p, &[command(grade.clone())])?)?;
        let plan = review(&p, &request)?;
        assert_eq!(plan.changed_clips, 1);
        let mut s = Session::new(p.clone());
        s.dispatch_all(request.edits)?;
        let c = &s.project().tracks[0].clips[0];
        let mut pixels = vec![100u8; 20 * 20 * 4];
        for alpha in pixels.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        c.apply_nodes(&mut pixels, 20, 20);
        assert!(pixels[(10 * 20 + 10) * 4] > 100);
        assert_eq!(pixels[0], 100);
        assert!(s.undo());
        assert_eq!(s.project(), &p);
        let mut bad_grade = grade.clone();
        bad_grade.windows[0].raster = vec![255; 320 * 320];
        assert!(encode(&p, &[command(bad_grade)]).is_err());
        let mut bad_grade = grade.clone();
        bad_grade.windows[0].shape = picasso_color::WindowShape::Raster;
        assert!(encode(&p, &[command(bad_grade)]).is_err());
        let mut bad_grade = grade.clone();
        bad_grade.windows[0].raster_reference_frame = Some(0);
        assert!(encode(&p, &[command(bad_grade)]).is_err());
        let mut bad_grade = grade.clone();
        bad_grade.curves.points[0] = vec![[0., 0.], [0.1, 0.2], [0.1, 0.3], [1., 1.]];
        assert!(encode(&p, &[command(bad_grade)]).is_err());
        let mut bad_grade = grade.clone();
        bad_grade.mode = picasso_color::NodeMode::Parallel;
        assert!(encode(&p, &[command(bad_grade)]).is_err());
        grade.offset = [99.; 3];
        assert!(encode(&p, &[command(grade)]).is_err());
        Ok(())
    }

    #[test]
    fn native_professional_batch_allows_bins_audio_buses_and_generators_not_external_plugins(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let p = Project::start("Professional reviewed base");
        let v1 = p.tracks[0].id;
        let a1 = p
            .tracks
            .iter()
            .find(|t| t.kind == crate::TrackKind::Audio)
            .map(|t| t.id)
            .ok_or("audio track")?;
        let fx = crate::TrackFx {
            chain: vec![crate::AudioEffect::new(crate::AudioEffectKind::Echo)],
            ..Default::default()
        };
        let commands = vec![
            Command::SetFormat {
                width: 1280,
                height: 720,
                fps: crate::Fps::FPS_25,
            },
            Command::AddBin {
                name: "Review bin".into(),
            },
            Command::AddAudioBus {
                name: "Dialogue".into(),
            },
            Command::SetTrackFx { track: a1, fx },
            Command::AddMedia {
                name: "Gradient".into(),
                source: MediaSource::Gradient {
                    from: [0, 0, 0],
                    to: [255, 255, 255],
                },
                length: None,
                default_duration: 24,
            },
            Command::AddMedia {
                name: "Bars".into(),
                source: MediaSource::ColorBars,
                length: None,
                default_duration: 24,
            },
        ];
        let envelope = parse(&encode(&p, &commands)?)?;
        let plan = review(&p, &envelope)?;
        assert_eq!(plan.after.media, 2);
        let mut s = Session::new(p.clone());
        let outcomes = s.dispatch_all(envelope.edits)?;
        let media = outcomes
            .iter()
            .find_map(|o| {
                if let Outcome::Media(id) = o {
                    Some(*id)
                } else {
                    None
                }
            })
            .ok_or("gradient media")?;
        let mut draft = s.project().clone();
        let Outcome::Clip(clip) = (Command::AddClip {
            track: v1,
            media,
            start: 0,
            duration: None,
            with_sound: false,
        })
        .apply(&mut draft)?
        else {
            return Err(bad("clip").into());
        };
        let native_edits = vec![
            Command::AddEffect {
                clip,
                kind: crate::EffectKind::NightVision,
            },
            Command::CreateCompound {
                clips: vec![clip],
                name: "Nested".into(),
            },
        ];
        assert!(encode(&draft, &native_edits).is_ok());
        assert!(encode(
            &draft,
            &[Command::SetOpenFxEffects {
                clip,
                effects: Vec::new()
            }]
        )
        .is_err());
        assert!(encode(
            &p,
            &[Command::SetTrackRecordingInput {
                track: a1,
                input: None
            }]
        )
        .is_err());
        assert!(encode(
            &p,
            &[Command::SetFormat {
                width: 16000,
                height: 16000,
                fps: crate::Fps::FPS_24
            }]
        )
        .is_err());
        assert!(s.undo());
        assert_eq!(s.project(), &p);
        Ok(())
    }
}
