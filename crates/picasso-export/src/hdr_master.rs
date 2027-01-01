//! Bounded native HDR timeline delivery: original matching high-bit-depth BT.2020 PQ or HLG
//! footage, cuts and trims, normal audio mix. No SDR quantization, hidden effects, or retagging.
use crate::{BurnIn, ExportError, Hardware, Levels, PixelAspect, Preset, Settings};
use ffmpeg_next::{self as ff, format::Pixel};
use picasso_core::{BlendMode, Clip, MediaId, MediaSource, Project, TrackKind};
use picasso_decode::hdr_native::{HdrNativeDecoder, HdrSignal};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
fn fail(why: &str) -> ExportError {
    ExportError::Render(format!(
        "Native HDR: {why}. Standard SDR Deliver supports general compositing and grading."
    ))
}

fn source_at(project: &Project, at: u64) -> Result<(&Clip, &str, u64), ExportError> {
    let mut visible = None;
    for track in project
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video && !t.muted && t.picture)
    {
        if picasso_core::transition_at(track, at).is_some() {
            return Err(fail("transitions are not supported"));
        }
        if let Some(c) = Project::clip_at(track, at).filter(|c| c.enabled) {
            if visible.replace(c).is_some() {
                return Err(fail("only one visible video clip per frame is supported"));
            }
        }
    }
    let clip = visible.ok_or_else(|| fail("the selected range contains a visible-track gap"))?;
    if clip.opacity != 1.0
        || clip.blend != BlendMode::Normal
        || !clip.transform.is_identity()
        || !clip.keyframes.is_empty()
        || clip.stabilization.enabled
        || !clip.tracking_data.is_empty()
        || clip.effects.iter().any(|e| e.enabled)
        || !clip.ofx_effects.is_empty()
        || clip.spectra_branch.is_some()
        || !clip.hdr_grade.is_valid()
        || clip.is_graded()
        || std::iter::once(&clip.grade)
            .chain(&clip.nodes)
            .any(|g| !g.precision_compatible())
    {
        return Err(fail(
            "the timeline has active SDR grading, effects, placement or compositing",
        ));
    }
    let item = project
        .media(clip.media)
        .ok_or_else(|| fail("missing media"))?;
    let MediaSource::Video { path } = &item.source else {
        return Err(fail("only original HDR video footage is supported"));
    };
    if !clip.speed.is_finite()
        || !(picasso_core::MIN_SPEED..=picasso_core::MAX_SPEED).contains(&clip.speed)
        || clip.source_in > 1 << 40
        || clip.duration > 1 << 40
    {
        return Err(fail("invalid clip timing"));
    }
    let source = clip.source_frame_at(at);
    if source > 1 << 40 {
        return Err(fail("invalid source position"));
    }
    if item.length.is_some_and(|len| source >= len) {
        return Err(fail(
            "the trimmed source position exceeds the original media",
        ));
    }
    Ok((clip, path, source))
}
fn micros(project: &Project, source: u64) -> i64 {
    i64::try_from(
        u128::from(source) * 1_000_000 * u128::from(project.fps.den)
            / u128::from(project.fps.num.max(1)),
    )
    .unwrap_or(i64::MAX)
}
fn pixel(settings: &Settings) -> Pixel {
    if settings.preset == Preset::Ffv1 {
        Pixel::YUV444P10LE
    } else {
        Pixel::YUV420P10LE
    }
}

/// Check incompatible options, every timeline position and one actual high-depth frame per
/// source before the destination is touched. Frame-level tags are checked again during rendering.
pub(crate) fn validate(
    project: &Project,
    settings: &Settings,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), ExportError> {
    if !project.fps.is_valid()
        || project.fps.num > i32::MAX as u32
        || project.fps.den > i32::MAX as u32
        || project.fps.as_f64() > 120.
    {
        return Err(fail(
            "native HDR requires a valid frame rate at or below 120 fps",
        ));
    }
    if settings.start >= settings.end
        || settings.end > project.duration()
        || settings.end > 1 << 40
        || settings.end - settings.start > 10_000_000
    {
        return Err(fail("invalid export range or more than 10 million frames"));
    }
    let o = &settings.options;
    let signal = o
        .hdr_output
        .signal()
        .ok_or_else(|| fail("no HDR transfer selected"))?;
    if !matches!(settings.preset, Preset::H265 | Preset::Ffv1)
        || o.hardware != Hardware::Native
        || !o.video
    {
        return Err(fail(
            "select native software H.265 Main10 or FFV1 lossless with video enabled",
        ));
    }
    let size = o.picture_size(project);
    if size != (project.width, project.height)
        || size.0 == 0
        || size.1 == 0
        || size.0 > 8192
        || size.1 > 8192
        || u64::from(size.0) * u64::from(size.1) > 33_554_432
    {
        return Err(fail(
            "native even timeline resolution is required (maximum 32 megapixels)",
        ));
    }
    if o.frame_rate(project) != project.fps
        || o.burn_in != BurnIn::Off
        || o.levels == Levels::Full
        || o.pixel_aspect != PixelAspect::Square
        || !(-400..=400).contains(&o.hdr_exposure)
    {
        return Err(fail("use native frame rate, square pixels, limited levels, no burn-in and exposure within ±4 stops"));
    }
    let mut seen = HashSet::new();
    for at in settings.start..settings.end {
        if (at - settings.start).is_multiple_of(256) && !progress(0, settings.end - settings.start)
        {
            return Err(ExportError::Cancelled);
        }
        let (clip, path, source) = source_at(project, at)?;
        if seen.insert(clip.media) {
            if !progress(0, settings.end - settings.start) {
                return Err(ExportError::Cancelled);
            }
            let mut reader = HdrNativeDecoder::open(Path::new(path), signal, o.hdr_exposure)
                .map_err(|e| ExportError::Render(format!("{path}: {e}")))?;
            reader
                .set_grade(clip.hdr_grade)
                .map_err(|e| ExportError::Render(format!("{path}: {e}")))?;
            reader
                .frame_at(micros(project, source), pixel(settings), size)
                .map_err(|e| ExportError::Render(format!("{path}: {e}")))?;
        }
    }
    Ok(())
}
/// Recognise local regular-file destinations and source aliases, including hard links.
#[derive(PartialEq, Eq)]
struct ExistingDestination {
    identity: same_file::Handle,
    length: u64,
    modified: Option<std::time::SystemTime>,
}
fn local_path(path: &Path) -> bool {
    // Windows canonicalize returns a verbatim disk prefix for a normal local drive.
    // Verbatim UNC/device namespaces still fail the checks below.
    if matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::VerbatimDisk(_)))
    {
        return path.is_absolute() && path.to_str().is_some_and(|p| !p.contains('\0'));
    }
    path.to_str().is_some_and(|p| {
        !p.contains('\0')
            && picasso_decode::refuse_path(p).is_none()
            && !p.starts_with("//")
            && !p.starts_with("\\")
    })
}
fn destination_state(
    project: &Project,
    path: &Path,
) -> Result<Option<ExistingDestination>, ExportError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if !meta.is_file() || meta.file_type().is_symlink() {
                return Err(fail(
                    "destination must be a regular file, not a link or device",
                ));
            }
            let identity = same_file::Handle::from_path(path)
                .map_err(|e| ExportError::Write(e.to_string()))?;
            for item in &project.media {
                let source = match &item.source {
                    MediaSource::Video { path }
                    | MediaSource::Audio { path }
                    | MediaSource::Image { path } => Path::new(path),
                    _ => continue,
                };
                if local_path(source)
                    && std::fs::metadata(source).is_ok_and(|m| m.is_file())
                    && same_file::Handle::from_path(source).is_ok_and(|h| h == identity)
                {
                    return Err(fail("output would overwrite original project media"));
                }
            }
            Ok(Some(ExistingDestination {
                identity,
                length: meta.len(),
                modified: meta.modified().ok(),
            }))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ExportError::Write(e.to_string())),
    }
}

/// Render to a private sibling directory. A failed/cancelled encoding never truncates the user
/// destination. Commit atomically on the same filesystem; for a new path use no-clobber link.
pub(crate) fn render_atomic(
    project: &Project,
    cache: &picasso_render::MediaCache,
    settings: &Settings,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), ExportError> {
    if !local_path(&settings.path)
        || !settings
            .path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case(settings.preset.extension()))
    {
        return Err(fail(
            "choose a local file with the preset's container extension",
        ));
    }
    let name = settings
        .path
        .file_name()
        .ok_or_else(|| fail("missing destination filename"))?;
    let parent = settings
        .path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = std::fs::canonicalize(parent).map_err(|e| ExportError::Write(e.to_string()))?;
    if !local_path(&parent) {
        return Err(fail("destination parent is not local"));
    }
    let destination: PathBuf = parent.join(name);
    let initial = destination_state(project, &destination)?;
    validate(project, settings, progress)?;
    let staging = tempfile::Builder::new()
        .prefix(".picasso-hdr-")
        .tempdir_in(&parent)
        .map_err(|e| ExportError::Write(e.to_string()))?;
    let mut staged = settings.clone();
    staged.path = staging
        .path()
        .join(format!("master.{}", settings.preset.extension()));
    crate::init();
    crate::video::encode(project, cache, &staged, progress)?;
    let file = std::fs::File::open(&staged.path).map_err(|e| ExportError::Write(e.to_string()))?;
    file.sync_all()
        .map_err(|e| ExportError::Write(e.to_string()))?;
    drop(file);
    let current = destination_state(project, &destination)?;
    if current != initial {
        return Err(fail(
            "destination changed during export; existing file preserved",
        ));
    }
    let existed = initial.is_some();
    drop(current);
    drop(initial);
    if existed {
        std::fs::rename(&staged.path, &destination)
            .map_err(|e| ExportError::Write(e.to_string()))?;
    } else {
        // hard_link fails atomically if another process created destination meanwhile.
        std::fs::hard_link(&staged.path, &destination)
            .map_err(|e| ExportError::Write(e.to_string()))?;
    }
    Ok(())
}

/// Native HDR grades must not be silently skipped by the ordinary SDR video renderer.
pub(crate) fn has_grade_in_range(project: &Project, start: u64, end: u64) -> bool {
    fn has_grade(
        project: &Project,
        tracks: &[picasso_core::Track],
        range: (u64, u64),
        seen: &mut HashSet<u64>,
    ) -> bool {
        tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Video && !t.muted && t.picture)
            .flat_map(|t| &t.clips)
            .filter(|c| c.enabled && c.start < range.1 && c.end() > range.0)
            .any(|c| {
                if !c.hdr_grade.is_identity() {
                    return true;
                }
                if let Some(MediaSource::Compound {
                    timeline,
                    audio_only: false,
                }) = project.media(c.media).map(|m| &m.source)
                {
                    // Conservatively check all reachable child video clips; compound temporal
                    // remapping may sample outside the nominal range (e.g. transitions/retime).
                    if seen.insert(*timeline) {
                        return project
                            .timeline_tracks(*timeline)
                            .is_some_and(|tracks| has_grade(project, tracks, (0, u64::MAX), seen));
                    }
                }
                false
            })
    }
    has_grade(project, &project.tracks, (start, end), &mut HashSet::new())
}

pub(crate) struct HdrMaster {
    signal: HdrSignal,
    exposure: i16,
    current: Option<(MediaId, HdrNativeDecoder)>,
}
impl HdrMaster {
    pub(crate) fn new(settings: &Settings) -> Option<Self> {
        Some(Self {
            signal: settings.options.hdr_output.signal()?,
            exposure: settings.options.hdr_exposure,
            current: None,
        })
    }
    pub(crate) fn frame_at(
        &mut self,
        project: &Project,
        at: u64,
        pixel: Pixel,
        size: (u32, u32),
    ) -> Result<ff::frame::Video, ExportError> {
        let (clip, path, source) = source_at(project, at)?;
        if self
            .current
            .as_ref()
            .is_none_or(|(id, _)| *id != clip.media)
        {
            self.current = Some((
                clip.media,
                HdrNativeDecoder::open(Path::new(path), self.signal, self.exposure)
                    .map_err(|e| ExportError::Render(format!("{path}: {e}")))?,
            ));
        }
        let reader = &mut self
            .current
            .as_mut()
            .ok_or_else(|| fail("missing source decoder"))?
            .1;
        reader
            .set_grade(clip.hdr_grade)
            .map_err(|e| ExportError::Render(format!("{path}: {e}")))?;
        reader
            .frame_at(micros(project, source), pixel, size)
            .map_err(|e| ExportError::Render(format!("{path}: {e}")))
    }
}
