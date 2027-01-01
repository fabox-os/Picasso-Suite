//! Compositing the tracks of a project into a frame.

use std::fmt;

use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use picasso_core::{MediaItem, MediaSource, PictureWarp, Project, TrackKind};

use crate::cache::MediaCache;
use crate::source;
use crate::temporal;
use crate::transform;
use picasso_core::BlendMode;

/// Largest picture that will be rendered, in pixels.
const MAX_PIXELS: u64 = 100_000_000;

/// Why a frame could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderError {
    /// The size is zero or too big.
    Size,
    Decode(String),
    Encode(String),
    /// A native OpenFX filter was requested but could not render.
    OpenFx(String),
    /// A temporal effect stack exceeds the bounded intermediate-frame budget.
    TemporalBudget,
    /// An exported frame could not be written.
    Sink(String),
    Cancelled,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size => f.write_str("the picture size is zero or too big"),
            Self::Decode(e) => write!(f, "the image cannot be read: {e}"),
            Self::Encode(e) => write!(f, "the frame cannot be encoded: {e}"),
            Self::OpenFx(e) => write!(f, "OpenFX filter: {e}"),
            Self::TemporalBudget => f.write_str("temporal effects exceed the intermediate frame budget; reduce effect stack or output resolution"),
            Self::Sink(e) => write!(f, "the frame cannot be written: {e}"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for RenderError {}

/// A picture: 8 bits per channel, RGBA, straight alpha, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Renders timeline frame `at` of `project` at `width` x `height`.
///
/// Tracks are drawn from the bottom up over black. A muted track, a track whose picture is off
/// and a track without a clip at that frame add nothing.
pub fn render_frame(
    project: &Project,
    cache: &MediaCache,
    at: u64,
    width: u32,
    height: u32,
) -> Result<Frame, RenderError> {
    render_frame_exact(project, cache, at, width, height).map(|(frame, _)| frame)
}

/// Like [`render_frame`], and also says whether every picture in it was final (no video stand-in
/// or placeholder, no image still loading), so the frame may be kept in a cache.
pub fn render_frame_exact(
    project: &Project,
    cache: &MediaCache,
    at: u64,
    width: u32,
    height: u32,
) -> Result<(Frame, bool), RenderError> {
    render_frame_alpha(project, cache, at, width, height, false)
}

/// Like [`render_frame_exact`]; with `alpha`, what no clip covers is left transparent (alpha 0,
/// partly covered pixels partly transparent) instead of black, so a viewer can show a
/// checkerboard behind it.
pub fn render_frame_alpha(
    project: &Project,
    cache: &MediaCache,
    at: u64,
    width: u32,
    height: u32,
    alpha: bool,
) -> Result<(Frame, bool), RenderError> {
    let pixels = u64::from(width) * u64::from(height);
    if width == 0 || height == 0 || pixels > MAX_PIXELS {
        return Err(RenderError::Size);
    }
    let (w, h) = (width as usize, height as usize);
    let (rgba, exact) = compose_tracks(project, &project.tracks, cache, at, (w, h), alpha, 0)?;
    Ok((
        Frame {
            width,
            height,
            rgba,
        },
        exact,
    ))
}

/// How many compound clips deep pictures are drawn; deeper ones (or a compound clip that holds
/// itself) are left empty.
const MAX_DEPTH: u32 = 8;

/// Draws frame `at` of `tracks` (a timeline of `project`), as [`render_frame_alpha`] does.
fn compose_tracks(
    project: &Project,
    tracks: &[picasso_core::Track],
    cache: &MediaCache,
    at: u64,
    (w, h): (usize, usize),
    alpha: bool,
    depth: u32,
) -> Result<(Vec<u8>, bool), RenderError> {
    let mut out = [0u8, 0, 0, 255].repeat(w * h);
    let mut layer = vec![0u8; w * h * 4];
    let mut moved = Vec::new();
    let mut exact = true;
    // How much of each pixel the clips cover, 0 to 1 (only kept with `alpha`).
    let mut coverage = if alpha { vec![0f32; w * h] } else { Vec::new() };
    for (track_index, track) in tracks
        .iter().enumerate()
        .filter(|(_, t)| t.kind == TrackKind::Video && !t.muted && t.picture)
    {
        if let Some((left, right, kind, t)) = picasso_core::transition_at(track, at) {
            // Both pictures, then one made of the two.
            // A disabled clip contributes nothing, in a transition as anywhere else.
            let mut first = vec![0u8; w * h * 4];
            if left.enabled {
                exact &= draw_clip(
                    project,
                    left,
                    cache,
                    at,
                    (w, h),
                    depth,
                    &mut first,
                    &mut moved,
                )?;
            }
            if right.enabled {
                exact &= draw_clip(
                    project,
                    right,
                    cache,
                    at,
                    (w, h),
                    depth,
                    &mut layer,
                    &mut moved,
                )?;
            } else {
                layer.fill(0);
            }
            let transition = right.transition.unwrap_or(picasso_core::Transition {
                kind, frames: 2, settings: Default::default()
            });
            let frames = picasso_core::transition_frames(left, right).unwrap_or(transition.frames);
            mix_configured_transition(&first, &mut layer, kind, t, (w, h), frames, transition.settings);
            let (lo, ro) = (left.opacity_at(at), right.opacity_at(at));
            let opacity = lo + (ro - lo) * t;
            transform::blend(&mut out, &layer, opacity, right.blend);
            for (c, px) in coverage.iter_mut().zip(layer.chunks_exact(4)) {
                let a = f32::from(px[3]) / 255.0 * opacity;
                *c += a * (1.0 - *c);
            }
            continue;
        }
        let Some(clip) = Project::clip_at(track, at) else {
            continue;
        };
        let Some(item) = project.media(clip.media) else {
            continue;
        };
        let opacity = clip.opacity_at(at);
        if opacity <= 0.0 || !clip.enabled {
            continue;
        }
        // An effects clip takes what has been composited below it, applies its own grade and
        // effects, and blends the result back. It has no footprint of its own.
        if matches!(item.source, MediaSource::EffectsClip) {
            layer.copy_from_slice(&out);
            if alpha {
                // What is below is kept over black; straighten it so the grade and the effects
                // see the colours themselves, and hand its coverage on as the alpha.
                for (px, c) in layer.chunks_exact_mut(4).zip(&coverage) {
                    if *c > 0.0 && *c < 1.0 {
                        for v in &mut px[..3] {
                            *v = (f32::from(*v) / c).round().min(255.0) as u8;
                        }
                    }
                    px[3] = (c * 255.0).round() as u8;
                }
            } else {
                for px in layer.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
            clip.apply_nodes_at(&mut layer, w, h, at);
            exact &= apply_clip_effects(project, clip, cache, at, (w,h,depth), &mut layer, |frame, picture| {
                if depth >= MAX_DEPTH { return Err(RenderError::TemporalBudget); }
                let (below, exact) = compose_tracks(project, &tracks[..track_index], cache, frame, (w,h), alpha, depth+1)?;
                picture.copy_from_slice(&below);
                clip.apply_nodes_at(picture, w, h, frame);
                Ok(exact)
            })?;
            exact &= apply_openfx_effects(project, clip,cache,at,(w,h,depth),&mut layer,|frame,picture| {
                if depth>=MAX_DEPTH{return Err(RenderError::TemporalBudget);}
                let (below,mut exact)=compose_tracks(project,&tracks[..track_index],cache,frame,(w,h),alpha,depth+1)?;
                picture.copy_from_slice(&below);
                clip.apply_nodes_at(picture,w,h,frame);
                exact &= apply_clip_effects(project,clip,cache,frame,(w,h,depth+1),picture,|sample,base| {
                    let (below,exact)=compose_tracks(project,&tracks[..track_index],cache,sample,(w,h),alpha,depth+1)?;
                    base.copy_from_slice(&below);clip.apply_nodes_at(base,w,h,sample);Ok(exact)
                })?;
                Ok(exact)
            })?;
            let placed = clip.transform_at(at);
            let warp = clip_warp(clip, at, (w, h));
            if !placed.is_identity() || warp.is_some() {
                moved.resize(w * h * 4, 0);
                transform::apply(&layer, &mut moved, (w, h), &placed, warp.as_ref());
                layer.copy_from_slice(&moved);
            }
            // It replaces the composite below rather than painting over it, so a transform moves
            // the picture instead of leaving a copy of it behind.
            transform::cover(&mut out, &layer, opacity, clip.blend, &mut coverage);
        } else {
            // A compound clip's own timeline is drawn with what it leaves empty transparent.
            exact &= draw_clip(
                project,
                clip,
                cache,
                at,
                (w, h),
                depth,
                &mut layer,
                &mut moved,
            )?;
            transform::blend(&mut out, &layer, opacity, clip.blend);
            for (c, px) in coverage.iter_mut().zip(layer.chunks_exact(4)) {
                let a = f32::from(px[3]) / 255.0 * opacity;
                *c += a * (1.0 - *c);
            }
        }
    }
    // Drawn over black, the colours are the covered colour times its coverage: dividing by the
    // coverage gives the colour itself, with the coverage as its alpha.
    for (px, c) in out.chunks_exact_mut(4).zip(&coverage) {
        if *c <= 0.0 {
            px.copy_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        for v in &mut px[..3] {
            *v = (f32::from(*v) / c).round().min(255.0) as u8;
        }
        px[3] = (c * 255.0).round() as u8;
    }
    Ok((out, exact))
}

/// The stabilization and match-move warp of `clip` at timeline frame `at`, on a picture of
/// `(w, h)` pixels. The clip's frames are counted from its first frame.
fn clip_warp(clip: &picasso_core::Clip, at: u64, (w, h): (usize, usize)) -> Option<PictureWarp> {
    if clip.stabilization.analyzed_transforms.is_empty() && clip.tracking_data.is_empty() {
        return None;
    }
    let frame = at.saturating_sub(clip.start) as i64;
    let aspect = if w == 0 { 1.0 } else { h as f32 / w as f32 };
    picasso_core::warp_for_frame(&clip.stabilization, &clip.tracking_data, frame, aspect)
}

/// Draws the picture of `clip` at timeline frame `at` into `layer`, with its grade and
/// transform. Past either end of the clip (in a transition) it shows the footage beyond it
/// where there is some, else holds its first or last frame. Returns whether it was final.
#[allow(clippy::too_many_arguments)]
fn draw_clip(
    project: &Project,
    clip: &picasso_core::Clip,
    cache: &MediaCache,
    at: u64,
    (w, h): (usize, usize),
    depth: u32,
    layer: &mut [u8],
    moved: &mut Vec<u8>,
) -> Result<bool, RenderError> {
    let Some(item) = project.media(clip.media) else {
        layer.fill(0);
        return Ok(true);
    };
    let mut exact = draw_clip_base(project, clip, item, cache, at, (w,h), depth, layer)?;
    exact &= apply_clip_effects(project, clip, cache, at, (w,h,depth), layer, |frame, picture| {
        draw_clip_base(project, clip, item, cache, frame, (w,h), depth, picture)
    })?;
    exact &= apply_openfx_effects(project,clip,cache,at,(w,h,depth),layer,|frame,picture| {
        let mut exact=draw_clip_base(project,clip,item,cache,frame,(w,h),depth,picture)?;
        exact &= apply_clip_effects(project,clip,cache,frame,(w,h,depth),picture,|sample,base|draw_clip_base(project,clip,item,cache,sample,(w,h),depth,base))?;
        Ok(exact)
    })?;
    let placed = clip.transform_at(at);
    let warp = clip_warp(clip, at, (w, h));
    if !placed.is_identity() || warp.is_some() {
        moved.resize(w * h * 4, 0);
        transform::apply(layer, moved, (w, h), &placed, warp.as_ref());
        layer.copy_from_slice(moved);
    }
    if let Some(warp) = picasso_core::tracking::overlay_warp(
        &clip.tracking_data, at.saturating_sub(clip.start) as i64,
    ) {
        moved.resize(w * h * 4, 0);
        transform::apply(layer, moved, (w, h), &picasso_core::Transform::default(), Some(&warp));
        layer.copy_from_slice(moved);
    }
    Ok(exact)
}

/// Render only footage and grade, before intrinsic effects and placement. This same path is
/// used for every sampled frame, including titles and nested compounds; its exactness propagates
/// to the final frame's cache status.
#[allow(clippy::too_many_arguments)]
fn draw_clip_base(
    project: &Project, clip: &picasso_core::Clip, item: &picasso_core::MediaItem,
    cache: &MediaCache, at: u64, (w,h): (usize,usize), depth: u32, layer: &mut [u8],
) -> Result<bool, RenderError> {
    let mut frame = clip.source_frame_at(at);
    if item.length.is_some_and(|l| frame >= l) {
        frame = clip.source_frame_at(clip.end().saturating_sub(1).max(clip.start));
    }
    let smoothing=clip.effects.iter().enumerate()
        .filter(|(_,e)|e.kind==picasso_color::EffectKind::MotionSmoothing)
        .filter_map(|(index,_)|clip.effect_at(index,at)).filter(|e|e.enabled)
        .map(|e|e.amount.clamp(0.0,100.0)/100.0).fold(0.0f32,f32::max);
    let exact;
    // Retime interpolation belongs to source sampling (like a clip's speed), before its grades,
    // built-in effects, plugin filters and placement. No invented frames for stills or titles.
    if smoothing>0.0 && matches!(item.source,MediaSource::Video{..}|MediaSource::Compound{..}|MediaSource::Generator{..}) {
        if let Some((lower,upper,fraction))=motion_source_frames(clip,item,at) {
            // Extra pictures remain bounded at extreme output sizes; do not silently degrade export.
            if layer.len().saturating_mul(4) > (MAX_TEMPORAL_FRAME_BYTES >> depth.min(MAX_DEPTH)) {
                return Err(RenderError::TemporalBudget);
            }
            let mut first=vec![0;layer.len()];
            let first_exact=draw_clip_footage(project,clip,item,cache,at,lower,(w,h),depth,&mut first)?;
            let second_exact=draw_clip_footage(project,clip,item,cache,at,upper,(w,h),depth,layer)?;
            exact=first_exact && second_exact;
            let held=if frame<=lower {0.0}else{1.0};
            if exact {
                let t=held+(fraction-held)*smoothing;
                crate::smooth_cut::mix_into(picasso_core::TransitionKind::SmoothCut,&first,layer,w,h,t);
            } else if cache.is_blocking() {
                return Err(RenderError::Decode("motion smoothing needs both exact source frames".into()));
            } else if first_exact || (!second_exact && held==0.0) {
                // A preview can show one decoded frame while the other arrives, but never
                // fabricate motion between placeholders or cache it as an interpolated result.
                layer.copy_from_slice(&first);
            }
        } else {
            exact=draw_clip_footage(project,clip,item,cache,at,frame,(w,h),depth,layer)?;
        }
    } else {
        exact=draw_clip_footage(project,clip,item,cache,at,frame,(w,h),depth,layer)?;
    }
    clip.apply_nodes_at(layer,w,h,at);
    Ok(exact)
}

/// Returns two actual source frames around a fractional retimed position. Clamp to footage used
/// by the clip. Normal speed, freeze frames, exact source positions and exhausted footage need
/// no interpolation. Reverse uses the same fractional position counted backwards.
fn motion_source_frames(clip:&picasso_core::Clip,item:&MediaItem,at:u64)->Option<(u64,u64,f32)> {
    if clip.freeze || !clip.speed.is_finite() || clip.speed<=0.0 || !clip.contains(at) {return None;}
    let last=clip.source_in.saturating_add(clip.source_span().saturating_sub(1))
        .min(item.length.map_or(u64::MAX,|l|l.saturating_sub(1)));
    if last<=clip.source_in {return None;}
    let along=(at.saturating_sub(clip.start) as f64)*f64::from(clip.speed);
    let position=if clip.reverse {last as f64-along}else{clip.source_in as f64+along};
    let position=position.clamp(clip.source_in as f64,last as f64);
    let lower=position.floor() as u64;
    let upper=lower.saturating_add(1).min(last);
    let fraction=(position-lower as f64) as f32;
    if lower==upper || fraction<=1e-5 || fraction>=1.0-1e-5 {return None;}
    Some((lower,upper,fraction))
}

#[allow(clippy::too_many_arguments)]
fn draw_clip_footage(project:&Project,clip:&picasso_core::Clip,item:&MediaItem,cache:&MediaCache,at:u64,frame:u64,(w,h):(usize,usize),depth:u32,layer:&mut[u8])->Result<bool,RenderError>{
    let mut exact = true;
    if let MediaSource::Compound { timeline, .. } = item.source {
        match project.timeline_tracks(timeline) {
            Some(inner) if depth < MAX_DEPTH => {
                let (nested, ok) =
                    compose_tracks(project, inner, cache, frame, (w, h), true, depth + 1)?;
                layer.copy_from_slice(&nested);
                exact = ok;
            }
            _ => layer.fill(0),
        }
    } else if let MediaSource::Generator {pattern,colors,settings}=&item.source {
        let (colors,settings)=clip.generator_at(at,*colors,*settings);
        crate::generators::draw(*pattern,&colors,settings,(w,h),
            crate::generators::Moment {time_us:frame_time_us(project,frame),fps:project.fps.nominal()},layer);
    } else if let MediaSource::Title(title) = &item.source {
        layer.fill(0);
        let last = clip.end().saturating_sub(1);
        crate::text::draw_title_timed(
            layer, w, h, &clip.title_at(at,title),
            frame_time_us(project, at.saturating_sub(clip.start)),
            Some(frame_time_us(project, last.saturating_sub(at))),
        );
    } else {
        exact = source::draw(
            item,
            cache,
            (w, h),
            frame_time_us(project, frame),
            project.fps.nominal(),
            layer,
        );
    }
    Ok(exact)
}

/// A temporal stage consumes frames after *every* preceding stage, never raw footage.
/// Compute the necessary frame sets backwards then evaluate the pipeline forwards. This prevents
/// exponential recursive re-rendering of identical prefixes and makes stateless preview/export
/// identical. Only two adjacent stages are resident; refuse excessive requests instead of
/// silently falling back to incorrect raw frames.
const MAX_TEMPORAL_FRAME_BYTES: usize = 512 * 1024 * 1024;
const MAX_TEMPORAL_FRAMES: usize = 256;
const MAX_TEMPORAL_STAGE_REQUESTS: usize = 4096;

#[derive(Clone,Copy)]
enum NativeStage {
    Single(usize),
    SplitMerge(picasso_core::SpectraBranch),
}

fn native_stages(clip:&picasso_core::Clip)->Result<Vec<NativeStage>,RenderError>{
    if let Some(branch)=clip.spectra_branch {
        if !branch.is_valid(&clip.effects){
            return Err(RenderError::Decode("invalid Spectra split/merge routing".into()));
        }
        Ok((0..branch.start).map(NativeStage::Single)
            .chain(std::iter::once(NativeStage::SplitMerge(branch)))
            .chain((branch.end..clip.effects.len()).map(NativeStage::Single)).collect())
    }else{Ok((0..clip.effects.len()).map(NativeStage::Single).collect())}
}

fn apply_clip_effects(
    project: &Project,
    clip: &picasso_core::Clip,
    cache:&MediaCache,
    at: u64,
    (w,h,depth): (usize,usize,u32),
    layer: &mut [u8],
    mut draw_base: impl FnMut(u64, &mut [u8]) -> Result<bool, RenderError>,
) -> Result<bool, RenderError> {
    use std::collections::{BTreeMap, BTreeSet};
    let rate = project.fps.as_f64() as f32;
    let effects = &clip.effects;
    let stages=native_stages(clip)?;
    let effect_at=|index:usize,frame:u64|clip.effect_at(index,frame).unwrap_or(effects[index]);
    let temporal_enabled = |e: &picasso_color::Effect| e.enabled && e.amount > 0.0 && e.kind.is_temporal();
    let temporal_at=|stage:NativeStage,frame:u64|match stage{
        NativeStage::Single(index)=>Some(effect_at(index,frame)).filter(temporal_enabled),
        NativeStage::SplitMerge(_)=>None,
    };
    // A branch is one spatial stage: both lanes see the exact same prefix output. A temporal
    // effect before or after it still uses the normal bounded frame-demand evaluator.
    let spatial_stage=|stage:NativeStage,frame:u64,picture:&mut [u8]|->Result<bool,RenderError>{
        match stage{
            NativeStage::Single(i)=>apply_spatial_effect(project,clip,cache,&effect_at(i,frame),picture,(w,h),frame,rate),
            NativeStage::SplitMerge(branch)=>{
                if branch.mix==0.0 {
                    let mut exact=true;
                    for i in branch.start..branch.split{
                        exact &= apply_spatial_effect(project,clip,cache,&effect_at(i,frame),picture,(w,h),frame,rate)?;
                    }
                    return Ok(exact);
                }
                if picture.len().saturating_mul(2)>(MAX_TEMPORAL_FRAME_BYTES>>depth.min(MAX_DEPTH)){
                    return Err(RenderError::Decode("Spectra split/merge exceeds the intermediate picture budget".into()));
                }
                let mut other=picture.to_vec();
                let mut exact=true;
                for i in branch.start..branch.split{
                    exact &= apply_spatial_effect(project,clip,cache,&effect_at(i,frame),picture,(w,h),frame,rate)?;
                }
                for i in branch.split..branch.end {
                    exact &= apply_spatial_effect(project,clip,cache,&effect_at(i,frame),&mut other,(w,h),frame,rate)?;
                }
                crate::spectra::merge(picture,&other,branch.mode,branch.mix);
                Ok(exact)
            }
        }
    };
    if !effects.iter().any(|e|e.enabled&&e.kind.is_temporal()) {
        let mut exact=true;
        for &stage in &stages {exact &= spatial_stage(stage,at,layer)?;}
        return Ok(exact);
    }
    let last = clip.end().saturating_sub(1).max(clip.start);
    let sample_frames = |e: &picasso_color::Effect, frame: u64| {
        temporal::offsets(e.kind, e.amount / 100.0, frame.saturating_sub(clip.start))
            .into_iter().map(|offset| frame.saturating_add_signed(offset).clamp(clip.start,last))
            .collect::<Vec<_>>()
    };
    let mut needed = vec![BTreeSet::<u64>::new(); stages.len()+1];
    needed[stages.len()].insert(at);
    let mut work = 1usize;
    for i in (0..stages.len()).rev() {
        let mut input = needed[i+1].clone();
        for &frame in &needed[i+1] {
            if let Some(e)=temporal_at(stages[i],frame){input.extend(sample_frames(&e,frame));}
        }
        let count = input.len().saturating_add(needed[i+1].len()).saturating_add(6);
        work = work.saturating_add(input.len());
        if input.len() > MAX_TEMPORAL_FRAMES || work > MAX_TEMPORAL_STAGE_REQUESTS
            || count.saturating_mul(layer.len()) > (MAX_TEMPORAL_FRAME_BYTES >> depth.min(MAX_DEPTH)) {
            return Err(RenderError::TemporalBudget);
        }
        needed[i] = input;
    }
    let mut exact = true;
    let mut frames = BTreeMap::<u64, Vec<u8>>::new();
    for &frame in &needed[0] {
        let picture = if frame == at { layer.to_vec() } else {
            let mut picture = vec![0u8;layer.len()];
            exact &= draw_base(frame,&mut picture)?;
            picture
        };
        frames.insert(frame,picture);
    }
    for (i,&stage) in stages.iter().enumerate() {
        let mut next = BTreeMap::new();
        // One frame may be both output and a neighbor for a different frame. Keep the
        // previous stage immutable until the whole current stage is done when temporal.
        let has_temporal=needed[i+1].iter().any(|&frame|temporal_at(stage,frame).is_some());
        for &frame in &needed[i+1] {
            let mut picture=if has_temporal{frames.get(&frame).cloned()}else{frames.remove(&frame)}.ok_or(RenderError::TemporalBudget)?;
            if let Some(e)=temporal_at(stage,frame){
                let neighbors=sample_frames(&e,frame).into_iter()
                    .map(|requested|frames.get(&requested).map(Vec::as_slice).ok_or(RenderError::TemporalBudget))
                    .collect::<Result<Vec<_>,_>>()?;
                temporal::apply(e.kind,e.amount/100.0,&mut picture,(w,h),frame.saturating_sub(clip.start),&neighbors);
            } else {
                exact &= spatial_stage(stage,frame,&mut picture)?;
            }
            next.insert(frame,picture);
        }
        frames=next;
    }
    let picture=frames.remove(&at).ok_or(RenderError::TemporalBudget)?;
    layer.copy_from_slice(&picture);
    Ok(exact)
}

#[allow(clippy::too_many_arguments)]
fn apply_spatial_effect(project:&Project,clip:&picasso_core::Clip,cache:&MediaCache,e:&picasso_color::Effect,layer:&mut[u8],(w,h):(usize,usize),at:u64,rate:f32)->Result<bool,RenderError>{
    use picasso_color::EffectKind;
    if !e.enabled || e.amount<=0.0 {return Ok(true);}
    if matches!(e.kind,EffectKind::AudioSpectrumBars|EffectKind::AudioWaveformLine) {
        // Compound-local clocks cannot be used as if they were the root timeline clock.
        if !project.tracks.iter().flat_map(|t|t.clips.iter()).any(|c|c.id==clip.id) {
            return Err(RenderError::Decode("audio visualizers currently require a top-level timeline clip".into()));
        }
        match cache.audio_window(project,at) {
            crate::AudioWindow::Ready(samples)=>{
                if !crate::audio_visualizer::draw(e.kind,e.amount/100.0,&samples,layer,w,h) {
                    return Err(RenderError::Decode("invalid audio visualization samples".into()));
                }
                Ok(true)
            }
            crate::AudioWindow::Pending if !cache.is_blocking()=>Ok(false),
            crate::AudioWindow::Pending=>Err(RenderError::Decode("audio visualizer samples are not ready".into())),
            crate::AudioWindow::Unavailable(reason)=>Err(RenderError::Decode(reason)),
        }
    } else{
        picasso_color::apply_effects_at(std::slice::from_ref(e),layer,w,h,at,rate);
        Ok(true)
    }
}

/// Native OpenFX filters are applied after the clip's intrinsic effects. Preview may show
/// the unfiltered picture if a plugin is missing or fails; the Inspector and viewer identify
/// the bypass. Never cache a preview with active native filters: cached pixels must not survive
/// a change of binary or a new, unapproved project session. A blocking export never bypasses.
#[cfg(not(target_arch="wasm32"))]
fn openfx_auxiliary(project:&Project,effect:&picasso_core::project::OpenFxEffect,cache:&MediaCache,(w,h):(usize,usize))->Result<Option<Vec<u8>>,String>{
    let Some(route)=&effect.auxiliary else{return Ok(None);};
    let item=project.media(route.media).filter(|m|matches!(m.source,MediaSource::Image{..})).ok_or("Selected auxiliary still is missing from the media pool")?;
    if w.saturating_mul(h).saturating_mul(4)>picasso_ofx::cpu::MAX_FRAME_BYTES {return Err("Auxiliary frame exceeds the OpenFX memory limit".into());}
    let mut buffer=vec![0;w*h*4];
    if !source::draw(item,cache,(w,h),0,project.fps.nominal(),&mut buffer){return Err("Selected auxiliary still is offline or unavailable".into());}
    Ok(Some(buffer))
}

#[allow(clippy::too_many_arguments)]
fn apply_openfx_effects(
    project:&Project, clip:&picasso_core::Clip, cache:&MediaCache, at:u64,
    (w,h,depth):(usize,usize,u32), layer:&mut [u8],
    #[allow(unused_variables)] mut source:impl FnMut(u64,&mut[u8])->Result<bool,RenderError>,
)->Result<bool,RenderError>{
    if cache.skips_openfx(){return Ok(true);}
    let effects=clip.ofx_effects.iter().filter(|e|e.enabled).collect::<Vec<_>>();
    if effects.is_empty(){return Ok(true);}
    #[cfg(target_arch="wasm32")]
    {
        let _=(project,at,w,h,depth,layer,&mut source);
        if cache.is_blocking(){return Err(RenderError::OpenFx("OpenFX requires the native desktop host".into()));}
        Ok(false)
    }
    #[cfg(not(target_arch="wasm32"))]
    {
        let temporal=effects.iter().map(|effect|cache.openfx().description(effect).is_some_and(|d|d.temporal_access)).collect::<Vec<_>>();
        if !temporal.iter().any(|&v|v){
            for effect in effects {
                let result=openfx_auxiliary(project,effect,cache,(w,h)).and_then(|aux|cache.openfx().apply(effect,layer,(w,h),at.saturating_sub(clip.start) as f64,project.fps.as_f64(),cache.is_blocking(),None,&[],aux.as_deref()));
                if let Err(error)=result{
                    if cache.is_blocking(){return Err(RenderError::OpenFx(format!("{}: {error}",effect.identifier)));}
                }
            }
            return Ok(false);
        }
        // Request only the exact neighboring samples required by the bounded stage stack.
        // Each earlier native plugin is evaluated on those same samples, never raw or stale.
        use std::collections::{BTreeMap,BTreeSet};
        if at<clip.start || at>=clip.end(){return Err(RenderError::OpenFx("Temporal OpenFX sample is outside the clip extent".into()));}
        let mut needed=vec![BTreeSet::new();effects.len()+1];
        needed[effects.len()].insert(at);
        let mut work=0usize;
        for i in (0..effects.len()).rev(){
            let out=needed[i+1].clone();
            needed[i]=out.clone();
            if temporal[i] {
                for frame in out {
                    if frame > clip.start { needed[i].insert(frame-1); }
                    if frame.saturating_add(1) < clip.end() { needed[i].insert(frame+1); }
                }
            }
            work=work.saturating_add(needed[i].len());
            if work>MAX_TEMPORAL_STAGE_REQUESTS || needed[i].len().saturating_add(needed[i+1].len()).saturating_add(6).saturating_mul(layer.len())>(MAX_TEMPORAL_FRAME_BYTES>>depth.min(MAX_DEPTH)){
                return Err(RenderError::TemporalBudget);
            }
        }
        let mut previous=BTreeMap::new();
        for &frame in &needed[0] {
            let pixels=if frame==at{layer.to_vec()}else{let mut p=vec![0;layer.len()];let _=source(frame,&mut p)?;p};
            previous.insert(frame,pixels);
        }
        let range=[0.0,clip.duration.saturating_sub(1) as f64];
        for (i,effect) in effects.iter().enumerate(){
            let mut output=BTreeMap::new();
            let auxiliary=openfx_auxiliary(project,effect,cache,(w,h));
            for &frame in &needed[i+1]{
                let mut buffer=previous.get(&frame).ok_or(RenderError::TemporalBudget)?.clone();
                let mut neighbors=Vec::new();
                if temporal[i]{
                    if frame>clip.start{neighbors.push((-1,previous.get(&(frame-1)).ok_or(RenderError::TemporalBudget)?.as_slice()));}
                    if frame.saturating_add(1)<clip.end(){neighbors.push((1,previous.get(&(frame+1)).ok_or(RenderError::TemporalBudget)?.as_slice()));}
                }
                let result=auxiliary.as_ref().map_err(Clone::clone).and_then(|aux|cache.openfx().apply(effect,&mut buffer,(w,h),frame.saturating_sub(clip.start) as f64,project.fps.as_f64(),cache.is_blocking(),temporal[i].then_some(range),&neighbors,aux.as_deref()));
                if let Err(error)=result{
                    if cache.is_blocking(){return Err(RenderError::OpenFx(format!("{}: {error}",effect.identifier)));}
                }
                output.insert(frame,buffer);
            }
            previous=output;
        }
        layer.copy_from_slice(previous.get(&at).ok_or(RenderError::TemporalBudget)?);
        Ok(false)
    }
}

/// Render the shutter samples in premultiplied RGBA; reverse is genuine time reversal
/// with the clips swapped, so endpoints never change.
fn mix_configured_transition(first: &[u8], second: &mut [u8], kind: picasso_core::TransitionKind,
    t: f32, (w, h): (usize, usize), frames: u64, settings: picasso_core::TransitionSettings) {
    let settings = settings.sanitized();
    if t<=0.0 {second.copy_from_slice(first);return;}
    if t>=1.0 {return;}
    if settings.is_default() {
        mix_transition(first, second, kind, t, (w, h));
        return;
    }
    let incoming = second.to_vec();
    let (a, b, t) = if settings.reverse { (&incoming[..], first, 1.0-t) } else { (first, &incoming[..], t) };
    let sample = |out: &mut [u8], time: f32| {
        out.copy_from_slice(b);
        if kind==picasso_core::TransitionKind::DipToBlack && settings.dip_color.is_some() {
            let color=settings.dip_color.unwrap_or([0;3]);
            let level=(time*2.0-1.0).abs();
            if time<0.5 {out.copy_from_slice(a);}
            for px in out.chunks_exact_mut(4) {
                let alpha=f32::from(px[3])/255.0;
                let final_alpha=1.0-level+alpha*level;
                for c in 0..3 {
                    px[c]=if final_alpha>0.0 {((f32::from(px[c])*alpha*level+f32::from(color[c])*(1.0-level))/final_alpha).round() as u8} else {0};
                }
                px[3]=(final_alpha*255.0).round() as u8;
            }
        } else if matches!(kind, picasso_core::TransitionKind::CrossDissolve | picasso_core::TransitionKind::DipToBlack) {
            mix_transition(a, out, kind, time, (w, h));
        } else {
            crate::transitions::mix_configured(kind, a, out, w, h, time, settings);
            if let Some(strength)=settings.strength.filter(|s|*s<100) {
                let k=f32::from(strength)/100.0;
                for ((px,a),b) in out.chunks_exact_mut(4).zip(a.chunks_exact(4)).zip(b.chunks_exact(4)){
                    let alpha_a=f32::from(a[3])/255.0;let alpha_b=f32::from(b[3])/255.0;
                    let alpha_effect=f32::from(px[3])/255.0;
                    let alpha_dissolve=alpha_a*(1.0-time)+alpha_b*time;
                    let alpha=alpha_effect*k+alpha_dissolve*(1.0-k);
                    for c in 0..3{
                        let dissolve=f32::from(a[c])*alpha_a*(1.0-time)+f32::from(b[c])*alpha_b*time;
                        px[c]=if alpha>0.0{((f32::from(px[c])*alpha_effect*k+dissolve*(1.0-k))/alpha).round().clamp(0.0,255.0) as u8}else{0};
                    }
                    px[3]=(alpha*255.0).round() as u8;
                }
            }
        }
    };
    if settings.motion_blur == 0 || t <= 0.0 || t >= 1.0 {
        sample(second, t);
    } else {
        let span = f32::from(settings.motion_blur) / 100.0 / frames.max(1) as f32;
        let mut sums = vec![0f32; second.len()];
        for offset in [-0.5, 0.0, 0.5] {
            sample(second, (t+offset*span).clamp(0.0, 1.0));
            for (p, acc) in second.chunks_exact(4).zip(sums.chunks_exact_mut(4)) {
                let alpha = f32::from(p[3]) / 255.0;
                for c in 0..3 { acc[c] += f32::from(p[c]) * alpha; }
                acc[3] += alpha;
            }
        }
        for (p, acc) in second.chunks_exact_mut(4).zip(sums.chunks_exact(4)) {
            for c in 0..3 { p[c] = if acc[3] > 0.0 { (acc[c]/acc[3]).round() as u8 } else { 0 }; }
            p[3] = (acc[3] * 85.0).round() as u8;
        }
    }
}

/// Makes `second` the picture `t` (0 to 1) of the way through a transition from `first`.
fn mix_transition(
    first: &[u8],
    second: &mut [u8],
    kind: picasso_core::TransitionKind,
    t: f32,
    (w, h): (usize, usize),
) {
    use picasso_core::TransitionKind;
    match kind {
        TransitionKind::CrossDissolve => {
            for (b, a) in second.iter_mut().zip(first) {
                *b = (f32::from(*a) * (1.0 - t) + f32::from(*b) * t).round() as u8;
            }
        }
        TransitionKind::DipToBlack => {
            // Down to black by the middle, then up into the second picture.
            let (source, level) = if t < 0.5 {
                (Some(first), 1.0 - t * 2.0)
            } else {
                (None, t * 2.0 - 1.0)
            };
            if let Some(first) = source {
                second.copy_from_slice(first);
            }
            for px in second.chunks_exact_mut(4) {
                for v in &mut px[..3] {
                    *v = (f32::from(*v) * level).round() as u8;
                }
            }
        }
        // The more transitions are drawn pixel by pixel.
        other => crate::transitions::mix_into(other, first, second, w, h, t),
    }
}

/// Where frame `frame` of the source starts, in microseconds, at the project's frame rate.
fn frame_time_us(project: &Project, frame: u64) -> i64 {
    let fps = project.fps;
    let us = u128::from(frame) * 1_000_000 * u128::from(fps.den) / u128::from(fps.num.max(1));
    i64::try_from(us).unwrap_or(i64::MAX)
}

/// A graded clip thumbnail at a timeline frame. The Lightbox uses this instead of a complete
/// timeline render, so a lower track's shot remains visible even when another track covers it.
/// The result has the clip's transforms, built-in effects and grade over black. Native external
/// plugins are skipped deliberately in UI-thread thumbnails (they may hang or be slow).
/// An adjustment clip has no independent picture; its thumbnail shows the timeline composite.
pub fn render_clip_thumbnail_exact(
    project: &Project,
    clip: &picasso_core::Clip,
    cache: &MediaCache,
    at: u64,
    width: u32,
    height: u32,
) -> Result<(Frame, bool), RenderError> {
    let pixels = u64::from(width) * u64::from(height);
    if width == 0 || height == 0 || pixels > MAX_PIXELS {
        return Err(RenderError::Size);
    }
    let cache = cache.without_openfx();
    let at = at.clamp(clip.start, clip.end().saturating_sub(1).max(clip.start));
    if project.media(clip.media).is_some_and(|m| matches!(m.source, MediaSource::EffectsClip)) {
        return render_frame_exact(project, &cache, at, width, height);
    }
    let (w, h) = (width as usize, height as usize);
    let mut layer = vec![0u8; w * h * 4];
    let mut out = [0u8, 0, 0, 255].repeat(w * h);
    let exact = draw_clip(project, clip, &cache, at, (w, h), 0, &mut layer, &mut Vec::new())?;
    transform::blend(&mut out, &layer, 1.0, BlendMode::Normal);
    Ok((Frame { width, height, rgba: out }, exact))
}

/// A small picture of one media item over black, for the media pool. A compound clip shows
/// the first frame of its timeline, which is in `project`.
pub fn render_thumbnail(
    project: &Project,
    item: &MediaItem,
    cache: &MediaCache,
    width: u32,
    height: u32,
) -> Result<Frame, RenderError> {
    render_thumbnail_exact(project, item, cache, width, height).map(|(frame, _)| frame)
}

/// Like [`render_thumbnail`], and also says whether the picture is final (see
/// [`render_frame_exact`]). It never waits for a video: a picture still being decoded shows
/// what is there, so the caller can make the thumbnail again once the real one arrives.
pub fn render_thumbnail_exact(
    project: &Project,
    item: &MediaItem,
    cache: &MediaCache,
    width: u32,
    height: u32,
) -> Result<(Frame, bool), RenderError> {
    let pixels = u64::from(width) * u64::from(height);
    if width == 0 || height == 0 || pixels > MAX_PIXELS {
        return Err(RenderError::Size);
    }
    let (w, h) = (width as usize, height as usize);
    let mut out = [0u8, 0, 0, 255].repeat(w * h);
    let mut layer = vec![0u8; w * h * 4];
    let mut exact = true;
    if let MediaSource::Compound { timeline, .. } = item.source {
        if let Some(inner) = project.timeline_tracks(timeline) {
            let (nested, ok) =
                compose_tracks(project, inner, &cache.without_openfx(), 0, (w, h), true, 1)?;
            layer.copy_from_slice(&nested);
            exact = ok;
        }
    } else {
        exact = source::draw(item, cache, (w, h), 0, project.fps.nominal(), &mut layer);
    }
    transform::blend(&mut out, &layer, 1.0, BlendMode::Normal);
    Ok((
        Frame {
            width,
            height,
            rgba: out,
        },
        exact,
    ))
}

/// The picture of one media item at frame `frame` of the media (for the source viewer). A
/// video picture still being decoded shows the nearest one, or nothing yet.
pub fn render_media_frame(
    project: &Project,
    item: &MediaItem,
    cache: &MediaCache,
    frame: u64,
    width: u32,
    height: u32,
) -> Result<Frame, RenderError> {
    let pixels = u64::from(width) * u64::from(height);
    if width == 0 || height == 0 || pixels > MAX_PIXELS {
        return Err(RenderError::Size);
    }
    let (w, h) = (width as usize, height as usize);
    let mut out = [0u8, 0, 0, 255].repeat(w * h);
    let mut layer = vec![0u8; w * h * 4];
    if let MediaSource::Compound { timeline, .. } = item.source {
        if let Some(inner) = project.timeline_tracks(timeline) {
            let (nested, _) = compose_tracks(
                project,
                inner,
                &cache.without_openfx(),
                frame,
                (w, h),
                true,
                1,
            )?;
            layer.copy_from_slice(&nested);
        }
    } else {
        source::draw(
            item,
            cache,
            (w, h),
            frame_time_us(project, frame),
            project.fps.nominal(),
            &mut layer,
        );
    }
    transform::blend(&mut out, &layer, 1.0, BlendMode::Normal);
    Ok(Frame {
        width,
        height,
        rgba: out,
    })
}

/// Encodes a frame as a PNG file.
pub fn encode_png(frame: &Frame) -> Result<Vec<u8>, RenderError> {
    let expected = u64::from(frame.width) * u64::from(frame.height) * 4;
    if frame.rgba.len() as u64 != expected {
        return Err(RenderError::Encode(
            "the buffer does not match the size".into(),
        ));
    }
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(
            &frame.rgba,
            frame.width,
            frame.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| RenderError::Encode(e.to_string()))?;
    Ok(bytes)
}

/// Renders the frames `start..end` at `(width, height)` and hands each as PNG bytes to `sink` with its frame number.
///
/// `progress` is called after each frame with the number done and the total; it returns `false`
/// to stop (the result is then [`RenderError::Cancelled`]).
pub fn export_sequence(
    project: &Project,
    cache: &MediaCache,
    start: u64,
    end: u64,
    (width, height): (u32, u32),
    mut sink: impl FnMut(u64, Vec<u8>) -> Result<(), String>,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64, RenderError> {
    let total = end.saturating_sub(start);
    // Every exported frame must be the exact picture, so wait for the decoder.
    let cache = &cache.blocking();
    for (done, frame_no) in (start..end).enumerate() {
        let frame = render_frame(project, cache, frame_no, width, height)?;
        sink(frame_no, encode_png(&frame)?).map_err(RenderError::Sink)?;
        if !progress(done as u64 + 1, total) {
            return Err(RenderError::Cancelled);
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {

    #[test]
    fn keyframed_opacity_fades_the_picture_in() {
        let mut p = Project::demo();
        let a = p.tracks[0].clips[0].id;
        for (at, v) in [(0, 0.0), (40, 1.0)] {
            picasso_core::Command::SetKeyframe {
                clip: a,
                param: picasso_core::KeyParam::Opacity,
                at,
                value: Some(v),
                ease: false,
            }
            .apply(&mut p)
            .unwrap();
        }
        let cache = MediaCache::new();
        let bright = |f: u64| -> u64 {
            render_frame(&p, &cache, f, 16, 16)
                .unwrap()
                .rgba
                .iter()
                .map(|v| u64::from(*v))
                .sum()
        };
        let (dark, half, full) = (bright(0), bright(20), bright(40));
        assert!(dark < half && half < full, "{dark} {half} {full}");
    }

    use super::*;
    use crate::cache::Decoded;
    use picasso_color::ColorGrade;
    use picasso_core::{Command, MediaSource, Outcome};

    fn px(f: &Frame, x: usize, y: usize) -> [u8; 4] {
        let i = (y * f.width as usize + x) * 4;
        [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
    }

    /// An empty project with a solid-colour media item, and its track ids.
    fn project_with(rgb: [u8; 3]) -> (Project, picasso_core::MediaId) {
        let mut p = Project::new("t");
        let Outcome::Media(m) = (Command::AddMedia {
            name: "c".into(),
            source: MediaSource::Solid { rgb },
            length: None,
            default_duration: 10,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        (p, m)
    }

    fn place(
        p: &mut Project,
        track: usize,
        media: picasso_core::MediaId,
        start: u64,
    ) -> picasso_core::ClipId {
        let t = p.tracks[track].id;
        let Outcome::Clip(c) = (Command::AddClip {
            track: t,
            media,
            start,
            duration: None,
            with_sound: false,
        })
        .apply(p)
        .unwrap() else {
            panic!()
        };
        c
    }

    #[test]
    fn a_title_comes_in_over_its_animation_and_then_stays() {
        let mut p = Project::new("t");
        let title = picasso_core::TitleText {
            text: "Hi".into(),
            size: 300,
            style: picasso_core::TextStyle {
                animation: picasso_core::TitleAnimation::Fade,
                animation_ms: 1000,
                ..Default::default()
            },
            ..Default::default()
        };
        let Outcome::Media(m) = (Command::AddMedia {
            name: "t".into(),
            source: MediaSource::Title(title),
            length: None,
            default_duration: 120,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        place(&mut p, 0, m, 0);
        let light = |frame| {
            let f = render_frame(&p, &MediaCache::new(), frame, 160, 90).unwrap();
            f.rgba
                .chunks_exact(4)
                .map(|px| u32::from(px[1]))
                .sum::<u32>()
        };
        let fps = p.fps.nominal();
        let (start, middle, end, later) = (light(0), light(fps / 2), light(fps), light(fps * 2));
        assert_eq!(start, 0, "the first frame is empty");
        assert!(middle > start && end > middle, "{start} {middle} {end}");
        assert_eq!(end, later, "after its animation the title stays as it is");
    }

    #[test]
    fn configured_wipe_has_border_and_reverses_without_swapping_endpoints() {
        use picasso_core::{TransitionKind, TransitionSettings};
        let (w,h) = (100,10);
        let a = [255,0,0,255].repeat(w*h);
        let b = [0,0,255,255].repeat(w*h);
        let configured = TransitionSettings { border: 10, border_color: [0,255,0], feather: 2, motion_blur: 0, ..Default::default() };
        let mut result = b.clone();
        mix_configured_transition(&a, &mut result, TransitionKind::WipeLeft, 0.5, (w,h), 12, configured);
        assert!(result.chunks_exact(4).any(|p| p[1] > 220));
        let mut blurred = b.clone();
        mix_configured_transition(&a, &mut blurred, TransitionKind::WipeLeft, 0.5, (w,h), 12,
            TransitionSettings { motion_blur: 100, ..configured });
        assert_ne!(result, blurred);
        let mut reversed = b.clone();
        mix_configured_transition(&a, &mut reversed, TransitionKind::WipeLeft, 0.5, (w,h), 12,
            TransitionSettings { reverse: true, ..configured });
        assert_ne!(result, reversed);
        for (t, expected) in [(0.0, &a),(1.0,&b)] {
            let mut out = b.clone();
            mix_configured_transition(&a, &mut out, TransitionKind::WipeLeft, t, (w,h), 12, TransitionSettings { reverse: true, ..configured });
            assert_eq!(&out, expected);
        }
    }

    #[test]
    fn slide_split_barn_door_and_push_have_real_moving_colored_edges() {
        use picasso_core::{TransitionKind as K, TransitionSettings as S};
        let (w,h) = (100,100);
        let a = [255,0,0,255].repeat(w*h);
        let b = [0,0,255,255].repeat(w*h);
        let settings = S {border:8, border_color:[0,255,0], ..Default::default()};
        for kind in [K::SlideOutLeft,K::SlideOutDown,K::BarnDoorHorizontal,K::BarnDoorVerticalReverse,K::SplitHorizontal,K::SplitVerticalReverse,K::PushLeft] {
            let mut out = b.clone();
            mix_configured_transition(&a,&mut out,kind,0.3,(w,h),24,settings);
            assert!(out.chunks_exact(4).any(|px| px[1]>220), "{kind:?}");
            let earlier = out;
            let mut out = b.clone();
            mix_configured_transition(&a,&mut out,kind,0.7,(w,h),24,settings);
            assert_ne!(earlier,out,"{kind:?}");
            for (p,expected) in [(0.0,&a),(1.0,&b)] {
                let mut out=b.clone();
                mix_configured_transition(&a,&mut out,kind,p,(w,h),24,settings);
                assert_eq!(&out,expected,"{kind:?}");
            }
        }
    }

    #[test]
    fn native_effect_animation_is_real_and_survives_split_reorder_remove_and_save(){
        use picasso_core::{EffectKind as K,EffectProperty as P,KeyParam};
        let (mut project,m)=project_with([180,80,40]);
        let id=place(&mut project,0,m,0);
        // Two independent effects, including a real color-temperature parameter.
        for kind in [K::Invert,K::ColorTemperature]{Command::AddEffect{clip:id,kind}.apply(&mut project).unwrap();}
        let key=|index,property|KeyParam::Effect{index,property};
        for (index,property,a,b) in [(0,P::Amount,0.0,100.0),(1,P::Param(0),-100.0,100.0)]{
            for (at,value) in [(0,a),(9,b)]{Command::SetKeyframe{clip:id,param:key(index,property),at,value:Some(value),ease:false}.apply(&mut project).unwrap();}
        }
        let cache=MediaCache::new();
        let render=|p:&Project,at|render_frame(p,&cache,at,32,24).unwrap().rgba;
        let expected=[0,3,5,8,9].map(|at|render(&project,at));
        for w in expected.windows(2){assert_ne!(w[0],w[1]);}
        let mut back=Project::from_json(&project.to_json().unwrap()).unwrap();
        assert_eq!(render(&back,5),expected[2]);
        let Outcome::Split(_,right)=Command::Split{clip:id,at:5}.apply(&mut back).unwrap()else{panic!()};
        for (i,frame) in [0,3,5,8,9].into_iter().enumerate(){assert_eq!(render(&back,frame),expected[i]);}
        Command::SwapEffects{clip:right,first:0,second:1}.apply(&mut back).unwrap();
        let c=back.clip(right).unwrap().1;
        assert_eq!(c.effects[0].kind,K::ColorTemperature);
        assert!(c.keys(key(0,P::Param(0))).is_some());
        assert!(c.keys(key(1,P::Amount)).is_some());
        Command::InsertEffect{clip:right,index:0,kind:K::Sepia}.apply(&mut back).unwrap();
        assert!(back.clip(right).unwrap().1.keys(key(2,P::Amount)).is_some());
        Command::RemoveEffect{clip:right,index:1}.apply(&mut back).unwrap();
        let c=back.clip(right).unwrap().1;
        assert!(c.keys(key(0,P::Param(0))).is_none());
        assert!(c.keys(key(1,P::Amount)).is_some());
        let mut appended=c.effects.clone();
        appended.push(picasso_core::Effect::new(K::Glow));
        Command::SetEffects{clip:right,effects:appended}.apply(&mut back).unwrap();
        assert!(back.clip(right).unwrap().1.keys(key(1,P::Amount)).is_some(),"ApplyLook-style unchanged prefix retains its automation");
        Command::SetEffects{clip:right,effects:vec![picasso_core::Effect::new(K::Invert)]}.apply(&mut back).unwrap();
        assert!(back.clip(right).unwrap().1.keyframes.iter().all(|t|!matches!(t.param,KeyParam::Effect{..})));
    }

    #[test]
    fn animated_temporal_strength_samples_earlier_effect_keys_at_the_neighbor_frame(){
        use picasso_core::{EffectKind as K,EffectProperty as P,KeyParam};
        let mut p=noisy_clip_with(K::Invert);
        let id=p.tracks[0].clips[0].id;
        Command::AddEffect{clip:id,kind:K::StopMotion}.apply(&mut p).unwrap();
        for index in 0..=1 {
            for (at,value) in [(0,0.0),(12,100.0)]{
                Command::SetKeyframe{clip:id,param:KeyParam::Effect{index,property:P::Amount},at,value:Some(value),ease:false}.apply(&mut p).unwrap();
            }
        }
        Command::SetKeyframe{clip:id,param:KeyParam::Effect{index:1,property:P::Amount},at:11,value:Some(0.0),ease:false}.apply(&mut p).unwrap();
        let cache=MediaCache::new();
        let frame=|p:&Project,at|render_frame(p,&cache,at,64,36).unwrap().rgba;
        // At frame 12 the stop-motion stage holds frame 0, whose preceding Invert amount
        // is zero, rather than evaluating the preceding effect with frame 12's full amount.
        assert_eq!(frame(&p,12),frame(&p,0));
        assert_ne!(frame(&p,11),frame(&p,0));
    }

    #[test]
    fn particle_overlay_composites_above_footage_and_survives_reload() {
        let (mut p,bg)=project_with([32,48,64]);
        let Outcome::Media(fx)=Command::AddMedia{
            name:"Particles".into(),source:MediaSource::Generator{
                pattern:picasso_core::GeneratorKind::Particles,
                colors:[[255,0,0],[0;3],[0;3],[0;3]],
                settings:picasso_core::GeneratorSettings{scale:300,height:180,..Default::default()},
            },length:None,default_duration:60,
        }.apply(&mut p).unwrap() else {panic!()};
        place(&mut p,0,bg,0);
        place(&mut p,1,fx,0);
        let cache=MediaCache::new();
        let first=render_frame(&p,&cache,0,320,180).unwrap();
        let next=render_frame(&p,&cache,8,320,180).unwrap();
        assert_ne!(first.rgba,next.rgba);
        assert!(first.rgba.chunks_exact(4).any(|p|p==[32,48,64,255]));
        assert!(first.rgba.chunks_exact(4).any(|p|p[0]>100 && p[1]<48 && p[3]==255));
        let p=Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(next.rgba,render_frame(&p,&cache,8,320,180).unwrap().rgba);
    }

    #[test]
    fn generator_keyframes_change_actual_clip_frames_and_survive_save_split() {
        use picasso_core::{GeneratorKind as G,GeneratorParam as P,KeyParam};
        let mut p=Project::new("animated generator");
        let pattern=G::VerticalGradient;
        let Outcome::Media(m)=(Command::AddMedia{name:"Gradient".into(),source:MediaSource::Generator{pattern,colors:pattern.default_colors(),settings:Default::default()},length:None,default_duration:24}).apply(&mut p).unwrap() else{panic!()};
        let clip=place(&mut p,0,m,0);
        for (param,at,value) in [(P::Angle,0,0.0),(P::Angle,20,90.0),(P::Color1R,0,20.0),(P::Color1R,20,240.0)]{
            (Command::SetKeyframe{clip,param:KeyParam::Generator(param),at,value:Some(value),ease:false}).apply(&mut p).unwrap();
        }
        let cache=MediaCache::new();
        let render=|p:&Project,at|render_frame(p,&cache,at,64,48).unwrap().rgba;
        let pictures=[0,5,10,15,20].map(|at|render(&p,at));
        for w in pictures.windows(2){assert_ne!(w[0],w[1]);}
        let mut reopened=Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(render(&reopened,10),pictures[2]);
        let Outcome::Split(_,right)=(Command::Split{clip,at:10}).apply(&mut reopened).unwrap()else{panic!()};
        assert!(reopened.clip(right).unwrap().1.keys(KeyParam::Generator(P::Angle)).is_some());
        for (i,frame) in [0,5,10,15,20].into_iter().enumerate(){assert_eq!(render(&reopened,frame),pictures[i],"split frame {frame}");}
        assert!(matches!(&reopened.media(m).unwrap().source,MediaSource::Generator{colors,..} if *colors==pattern.default_colors()));
        assert!((Command::SetKeyframe{clip:right,param:KeyParam::Generator(P::CountdownStart),at:0,value:Some(4.0),ease:false}).apply(&mut reopened).is_err());
    }

    #[test]
    fn every_exposed_transition_parameter_affects_real_pixels() {
        use picasso_core::{TransitionDirection as D,TransitionKind as K,TransitionSettings as S};
        let (w,h)=(64,48);
        let a=(0..w*h).flat_map(|i|[((i%w)*4) as u8,((i/w)*5) as u8,(i%160) as u8,255]).collect::<Vec<_>>();
        let b=(0..w*h).flat_map(|i|[(255-(i%w)*4) as u8,(255-(i/w)*5) as u8,(255-i%160) as u8,255]).collect::<Vec<_>>();
        for kind in K::ALL {
            let frame=|settings,t| {let mut out=b.clone();mix_configured_transition(&a,&mut out,kind,t,(w,h),24,settings);out};
            let before=frame(S::default(),0.42);
            let mut cases=Vec::new();
            if kind.supports_direction(){cases.push(("direction",S{direction:Some(D::Up),..S::default()}));}
            if kind.supports_zoom(){cases.push(("zoom",S{zoom:Some(25),..S::default()}));}
            if kind.supports_angle(){cases.push(("angle",S{angle:Some(-35),..S::default()}));}
            if kind.supports_strength(){cases.push(("strength",S{strength:Some(20),..S::default()}));}
            if kind.default_elements().is_some(){cases.push(("elements",S{elements:Some(17),..S::default()}));}
            if kind.default_effect_color().is_some(){cases.push(("effect color",S{effect_color:Some([10,230,180]),..S::default()}));}
            for (name,settings) in cases{
                let mut out=frame(settings,0.42);
                if name=="direction"&&out==before{out=frame(S{direction:Some(D::Right),..settings},0.42);}
                assert_ne!(out,before,"{kind:?} {name} has no effect");
                assert_eq!(frame(settings,0.0),a,"{kind:?} {name} start");
                assert_eq!(frame(settings,1.0),b,"{kind:?} {name} end");
            }
        }
    }

    #[test]
    fn dip_to_color_uses_chosen_color_at_midpoint() {
        let a=[10,20,30,255].repeat(50);
        let b=[50,60,70,255].repeat(50);
        let color=[220,25,100];
        let settings=picasso_core::TransitionSettings{dip_color:Some(color),..Default::default()};
        for (t,expected) in [(0.0,a.clone()),(0.5,[220,25,100,255].repeat(50)),(1.0,b.clone())] {
            let mut out=b.clone();
            mix_configured_transition(&a,&mut out,picasso_core::TransitionKind::DipToBlack,t,(10,5),30,settings);
            assert_eq!(out,expected);
        }
    }

    #[test]
    fn title_typography_keys_render_and_survive_save_split() {
        use picasso_core::{TitleParam as P,KeyParam,TitleText};
        let mut p=Project::new("animated typography");
        let title=TitleText{text:"HELLO WORLD\nSECOND LINE".into(),size:80,color:[150,180,210],..Default::default()};
        let Outcome::Media(m)=Command::AddMedia{name:"Title".into(),source:MediaSource::Title(title.clone()),length:None,default_duration:24}.apply(&mut p).unwrap()else{panic!()};
        let clip=place(&mut p,0,m,0);
        let cache=MediaCache::new();
        let render=|p:&Project,at|render_frame(p,&cache,at,320,180).unwrap().rgba;
        let base=render(&p,0);
        let original=p.clone();
        for (param,next) in [(P::Size,125.),(P::X,620.),(P::Y,650.),(P::Opacity,40.),(P::Tracking,300.),(P::LineSpacing,170.),(P::Red,220.),(P::Green,80.),(P::Blue,40.)]{
            let mut independent=original.clone();
            for (at,value) in [(0,param.get(&title)),(20,next)]{Command::SetKeyframe{clip,param:KeyParam::Title(param),at,value:Some(value),ease:false}.apply(&mut independent).unwrap();}
            assert_eq!(render(&independent,0),base);
            assert_ne!(render(&independent,10),base,"{} should affect real pixels",param.label());
            assert_ne!(render(&independent,20),render(&independent,10));
            for (at,value) in [(0,param.get(&title)),(20,next)]{Command::SetKeyframe{clip,param:KeyParam::Title(param),at,value:Some(value),ease:false}.apply(&mut p).unwrap();}
        }
        let pictures=[0,5,10,15,20].map(|at|render(&p,at));
        let mut reopened=Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(render(&reopened,10),pictures[2]);
        let Outcome::Split(_,right)=Command::Split{clip,at:10}.apply(&mut reopened).unwrap()else{panic!()};
        assert!(reopened.clip(right).unwrap().1.keys(KeyParam::Title(P::Size)).is_some());
        for (i,frame) in [0,5,10,15,20].into_iter().enumerate(){assert_eq!(render(&reopened,frame),pictures[i],"split frame {frame}");}
        assert!(matches!(&reopened.media(m).unwrap().source,MediaSource::Title(t) if t==&title));
        let Outcome::Media(solid)=Command::AddMedia{name:"Solid".into(),source:MediaSource::Solid{rgb:[0;3]},length:None,default_duration:24}.apply(&mut reopened).unwrap()else{panic!()};
        let solid=place(&mut reopened,0,solid,24);
        assert!(Command::SetKeyframe{clip:solid,param:KeyParam::Title(P::Size),at:0,value:Some(4.),ease:false}.apply(&mut reopened).is_err());
    }

    #[test]
    fn title_exit_and_stagger_are_rendered_on_the_actual_timeline() {
        let mut p = Project::new("t");
        let title = picasso_core::TitleText { text: "ONE TWO THREE".into(), size: 150,
            style: picasso_core::TextStyle { animation: picasso_core::TitleAnimation::StaggerWords, animation_ms: 1000,
                animation_out: picasso_core::TitleAnimation::Fade, animation_out_ms: 1000, ..Default::default() }, ..Default::default() };
        let Outcome::Media(m) = (Command::AddMedia { name: "t".into(), source: MediaSource::Title(title), length: None, default_duration: 120 }).apply(&mut p).unwrap() else { panic!() };
        place(&mut p, 0, m, 0);
        let light = |frame| render_frame(&p, &MediaCache::new(), frame, 240, 120).unwrap().rgba.chunks_exact(4).map(|p| u64::from(p[0])).sum::<u64>();
        let fps = p.fps.nominal();
        assert_eq!(light(0),0);
        assert!(light(fps/3)>0 && light(fps/3)<light(fps));
        assert!(light(119-fps/2)<light(fps));
        assert_eq!(light(119),0);
    }

    #[test]
    fn empty_timeline_is_black() {
        let (p, _) = project_with([9, 9, 9]);
        let f = render_frame(&p, &MediaCache::new(), 0, 4, 2).unwrap();
        assert!(f.rgba.chunks_exact(4).all(|px| px == [0, 0, 0, 255]));
    }

    #[test]
    fn a_clip_shows_only_inside_its_frames() {
        let (mut p, m) = project_with([10, 200, 30]);
        place(&mut p, 0, m, 5);
        let cache = MediaCache::new();
        assert_eq!(
            px(&render_frame(&p, &cache, 4, 2, 2).unwrap(), 0, 0),
            [0, 0, 0, 255]
        );
        assert_eq!(
            px(&render_frame(&p, &cache, 5, 2, 2).unwrap(), 1, 1),
            [10, 200, 30, 255]
        );
        assert_eq!(
            px(&render_frame(&p, &cache, 14, 2, 2).unwrap(), 0, 0),
            [10, 200, 30, 255]
        );
        assert_eq!(
            px(&render_frame(&p, &cache, 15, 2, 2).unwrap(), 0, 0),
            [0, 0, 0, 255]
        );
    }

    #[test]
    fn a_tracked_point_is_held_still_on_an_untransformed_clip() {
        let (mut p, m) = project_with([10, 200, 30]);
        let clip = place(&mut p, 0, m, 0);
        // The point has moved half the picture width to the right by this frame, so the picture
        // is drawn half a width to the left to hold it where it was: the left half shows the
        // footage, the right half is empty.
        Command::SetTrackingData {
            clip,
            tracking_data: vec![picasso_core::TrackData {
                analyzed_frames: vec![picasso_core::FrameTransform {
                    frame_number: 0,
                    matrix: [[1.0, 0.0, 0.5], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                }],
                ..Default::default()
            }],
        }
        .apply(&mut p)
        .unwrap();
        let f = render_frame(&p, &MediaCache::new(), 0, 4, 2).unwrap();
        assert_eq!(px(&f, 0, 0), [10, 200, 30, 255]);
        assert_eq!(px(&f, 3, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn copied_motion_moves_a_placed_overlay_and_survives_reload() {
        let (mut p,m)=project_with([200,0,0]);
        let Outcome::Media(blue)= (Command::AddMedia {
            name:"Overlay".into(),source:MediaSource::Solid{rgb:[0,0,200]},length:None,default_duration:10,
        }).apply(&mut p).unwrap() else {panic!()};
        place(&mut p,0,m,0);
        let top=place(&mut p,1,blue,0);
        p.clip_mut(top).unwrap().transform=picasso_core::Transform{x:-0.25,scale_x:0.25,scale_y:0.5,..Default::default()};
        let mut source=picasso_core::TrackData {tracker_type:picasso_core::TrackerType::MotionSurface,..Default::default()};
        source.analyzed_frames=(0..10).map(|i|picasso_core::FrameTransform {
            frame_number:i,matrix:[[1.,0.,i as f32 * 0.125],[0.,1.,0.],[0.,0.,1.]]
        }).collect();
        Command::SetTrackingData{clip:top,tracking_data:vec![picasso_core::tracking::overlay_track(&source,0,10).unwrap()]}.apply(&mut p).unwrap();
        let p=Project::from_json(&p.to_json().unwrap()).unwrap();
        let cache=MediaCache::new();
        let first=render_frame(&p,&cache,0,16,8).unwrap();
        let later=render_frame(&p,&cache,4,16,8).unwrap();
        assert_eq!(px(&first,4,4),[0,0,200,255]);
        assert_eq!(px(&later,4,4),[200,0,0,255]);
        assert_eq!(px(&later,12,4),[0,0,200,255]);
    }

    #[test]
    fn upper_tracks_cover_lower_ones_and_opacity_blends() {
        let (mut p, red) = project_with([200, 0, 0]);
        let Outcome::Media(blue) = (Command::AddMedia {
            name: "b".into(),
            source: MediaSource::Solid { rgb: [0, 0, 100] },
            length: None,
            default_duration: 10,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        place(&mut p, 0, red, 0);
        let top = place(&mut p, 1, blue, 0);
        let cache = MediaCache::new();
        assert_eq!(
            px(&render_frame(&p, &cache, 0, 2, 2).unwrap(), 0, 0),
            [0, 0, 100, 255]
        );
        Command::SetOpacity {
            clip: top,
            opacity: 0.5,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(
            px(&render_frame(&p, &cache, 0, 2, 2).unwrap(), 0, 0),
            [100, 0, 50, 255]
        );
        Command::SetOpacity {
            clip: top,
            opacity: 0.0,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(
            px(&render_frame(&p, &cache, 0, 2, 2).unwrap(), 0, 0),
            [200, 0, 0, 255]
        );
    }

    #[test]
    fn a_green_screen_clip_shows_the_track_below_through_it() {
        let (mut p, under) = project_with([200, 0, 0]);
        let Outcome::Media(screen) = (Command::AddMedia {
            name: "screen".into(),
            source: MediaSource::Solid { rgb: [0, 177, 64] },
            length: None,
            default_duration: 10,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        place(&mut p, 0, under, 0);
        let top = place(&mut p, 1, screen, 0);
        let cache = MediaCache::new();
        assert_eq!(
            px(&render_frame(&p, &cache, 0, 2, 2).unwrap(), 0, 0),
            [0, 177, 64, 255]
        );
        Command::AddEffect {
            clip: top,
            kind: picasso_core::EffectKind::GreenScreen,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(
            px(&render_frame(&p, &cache, 0, 2, 2).unwrap(), 0, 0),
            [200, 0, 0, 255],
            "the screen is keyed out"
        );
    }

    #[test]
    fn muted_tracks_are_skipped() {
        let (mut p, m) = project_with([50, 60, 70]);
        place(&mut p, 0, m, 0);
        let t = p.tracks[0].id;
        Command::SetTrackMuted {
            track: t,
            muted: true,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(
            px(
                &render_frame(&p, &MediaCache::new(), 0, 2, 2).unwrap(),
                0,
                0
            ),
            [0, 0, 0, 255]
        );
    }

    #[test]
    fn tracks_whose_picture_is_off_are_skipped() {
        let (mut p, m) = project_with([50, 60, 70]);
        place(&mut p, 0, m, 0);
        let t = p.tracks[0].id;
        Command::SetTrackPicture {
            track: t,
            picture: false,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(
            px(
                &render_frame(&p, &MediaCache::new(), 0, 2, 2).unwrap(),
                0,
                0
            ),
            [0, 0, 0, 255]
        );
        // The sound is not what the picture switch turns off.
        Command::SetTrackPicture {
            track: t,
            picture: true,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(
            px(
                &render_frame(&p, &MediaCache::new(), 0, 2, 2).unwrap(),
                0,
                0
            ),
            [50, 60, 70, 255]
        );
    }

    #[test]
    fn the_grade_of_the_clip_is_applied() {
        let (mut p, m) = project_with([100, 100, 100]);
        let c = place(&mut p, 0, m, 0);
        let grade = ColorGrade {
            gain: [2.0, 1.0, 0.5],
            ..Default::default()
        };
        Command::SetGrade {
            clip: c,
            grade,
            node: 0,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(
            px(
                &render_frame(&p, &MediaCache::new(), 0, 2, 2).unwrap(),
                0,
                0
            ),
            [200, 100, 50, 255]
        );
    }

    #[test]
    fn with_alpha_what_no_clip_covers_is_transparent() {
        let (mut p, m) = project_with([200, 100, 50]);
        let v1 = p.tracks[0].id;
        Command::AddClip {
            track: v1,
            media: m,
            start: 0,
            duration: Some(10),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap();
        let cache = MediaCache::new();
        let (covered, _) = render_frame_alpha(&p, &cache, 0, 4, 4, true).unwrap();
        assert_eq!(px(&covered, 1, 1), [200, 100, 50, 255]);
        let (empty, _) = render_frame_alpha(&p, &cache, 20, 4, 4, true).unwrap();
        assert_eq!(px(&empty, 1, 1), [0, 0, 0, 0]);
        let id = p.tracks[0].clips[0].id;
        Command::SetOpacity {
            clip: id,
            opacity: 0.5,
        }
        .apply(&mut p)
        .unwrap();
        let (half, _) = render_frame_alpha(&p, &cache, 0, 4, 4, true).unwrap();
        let [r, g, b, a] = px(&half, 1, 1);
        assert!(
            a.abs_diff(128) <= 1
                && r.abs_diff(200) <= 2
                && g.abs_diff(100) <= 2
                && b.abs_diff(50) <= 2
        );
        // Without alpha, the same frame is over black, as exports want.
        assert_eq!(
            px(&render_frame(&p, &cache, 20, 4, 4).unwrap(), 1, 1),
            [0, 0, 0, 255]
        );
    }

    #[test]
    fn a_dissolve_mixes_the_two_pictures_around_the_cut() {
        let (mut p, red) = project_with([200, 0, 0]);
        let Ok(picasso_core::Outcome::Media(blue)) = (Command::AddMedia {
            name: "b".into(),
            source: MediaSource::Solid { rgb: [0, 0, 200] },
            length: None,
            default_duration: 10,
        })
        .apply(&mut p) else {
            panic!()
        };
        let v1 = p.tracks[0].id;
        for (media, start) in [(red, 0), (blue, 10)] {
            Command::AddClip {
                track: v1,
                media,
                start,
                duration: Some(10),
                with_sound: false,
            }
            .apply(&mut p)
            .unwrap();
        }
        let second = p.tracks[0].clips[1].id;
        Command::SetTransition {
            clip: second,
            transition: Some(picasso_core::Transition { kind: picasso_core::TransitionKind::CrossDissolve, frames: 4, settings: Default::default() }),
        }
        .apply(&mut p)
        .unwrap();
        let cache = MediaCache::new();
        let at = |p: &Project, f| px(&render_frame(p, &cache, f, 2, 2).unwrap(), 0, 0);
        assert_eq!(at(&p, 7), [200, 0, 0, 255], "before the transition");
        let [r, _, b, _] = at(&p, 9);
        assert!(
            r > b && b > 0,
            "early on, mostly the first picture: {r} {b}"
        );
        let [r, _, b, _] = at(&p, 11);
        assert!(b > r && r > 0, "late on, mostly the second: {r} {b}");
        assert_eq!(at(&p, 12), [0, 0, 200, 255], "after it");
        Command::SetTransition {
            clip: second,
            transition: Some(picasso_core::Transition { kind: picasso_core::TransitionKind::DipToBlack, frames: 4, settings: Default::default() }),
        }
        .apply(&mut p)
        .unwrap();
        let [r, _, b, _] = at(&p, 9);
        assert!(r < 200 && b == 0, "the first picture going dark: {r}");
        // A split clip keeps no transition at the cut.
        Command::Split {
            clip: second,
            at: 15,
        }
        .apply(&mut p)
        .unwrap();
        assert!(p.tracks[0].clips[2].transition.is_none());
    }

    #[test]
    fn the_extra_transitions_play_between_two_clips_and_leave_the_ends_alone() {
        for kind in picasso_core::TransitionKind::extra()
            .iter()
            .chain(picasso_core::TransitionKind::wipes())
            .chain(picasso_core::TransitionKind::looks())
        {
            let (mut p, m) = project_with([200, 0, 0]);
            let v1 = p.tracks[0].id;
            let Outcome::Media(blue) = (Command::AddMedia {
                name: "b".into(),
                source: MediaSource::Solid { rgb: [0, 0, 200] },
                length: None,
                default_duration: 10,
            })
            .apply(&mut p)
            .unwrap() else {
                panic!()
            };
            for (media, start) in [(m, 0), (blue, 10)] {
                Command::AddClip {
                    track: v1,
                    media,
                    start,
                    duration: Some(10),
                    with_sound: false,
                }
                .apply(&mut p)
                .unwrap();
            }
            let second = p.tracks[0].clips[1].id;
            Command::SetTransition {
                clip: second,
                transition: Some(picasso_core::Transition { kind: *kind, frames: 8, settings: Default::default() }),
            }
            .apply(&mut p)
            .unwrap();
            let cache = MediaCache::new();
            let frame = |f| render_frame(&p, &cache, f, 64, 36).unwrap().rgba;
            assert_eq!(&frame(5)[..4], [200, 0, 0, 255], "{kind:?} before");
            assert_eq!(&frame(15)[..4], [0, 0, 200, 255], "{kind:?} after");
            // Every frame of it is a whole, opaque picture (what each does to a picture with
            // something in it is checked in `transitions`).
            for f in 6..14 {
                let rgba = frame(f);
                assert_eq!(rgba.len(), 64 * 36 * 4);
                assert!(
                    rgba.chunks_exact(4).all(|px| px[3] == 255),
                    "{kind:?} frame {f}"
                );
            }
        }
    }

    #[test]
    fn a_compound_clip_shows_its_clips() {
        let (mut p, m) = project_with([10, 200, 30]);
        let v1 = p.tracks[0].id;
        let Ok(picasso_core::Outcome::Clip(inner)) = (Command::AddClip {
            track: v1,
            media: m,
            start: 0,
            duration: Some(10),
            with_sound: false,
        })
        .apply(&mut p) else {
            panic!()
        };
        let Ok(picasso_core::Outcome::Clip(compound)) = (Command::CreateCompound {
            clips: vec![inner],
            name: "C".into(),
        })
        .apply(&mut p) else {
            panic!()
        };
        let cache = MediaCache::new();
        assert_eq!(
            px(&render_frame(&p, &cache, 5, 4, 4).unwrap(), 1, 1),
            [10, 200, 30, 255]
        );
        // Half opacity on the compound clip: half of its picture over black.
        Command::SetOpacity {
            clip: compound,
            opacity: 0.5,
        }
        .apply(&mut p)
        .unwrap();
        let [_, g, _, _] = px(&render_frame(&p, &cache, 5, 4, 4).unwrap(), 1, 1);
        assert!(g.abs_diff(100) <= 1, "{g}");
        let item = p.media.last().unwrap().clone();
        let thumb = render_thumbnail(&p, &item, &cache, 4, 4).unwrap();
        assert_eq!(px(&thumb, 1, 1), [10, 200, 30, 255]);
    }

    #[test]
    fn a_disabled_clip_stays_out_of_a_dissolve() {
        let (mut p, red) = project_with([200, 0, 0]);
        let Outcome::Media(blue) = (Command::AddMedia {
            name: "b".into(),
            source: MediaSource::Solid { rgb: [0, 0, 200] },
            length: None,
            default_duration: 10,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let v1 = p.tracks[0].id;
        for (media, start) in [(red, 0), (blue, 10)] {
            Command::AddClip {
                track: v1,
                media,
                start,
                duration: Some(10),
                with_sound: false,
            }
            .apply(&mut p)
            .unwrap();
        }
        let first = p.tracks[0].clips[0].id;
        let second = p.tracks[0].clips[1].id;
        Command::SetTransition {
            clip: second,
            transition: Some(picasso_core::Transition { kind: picasso_core::TransitionKind::CrossDissolve, frames: 4, settings: Default::default() }),
        }
        .apply(&mut p)
        .unwrap();
        Command::SetClipEnabled {
            clip: first,
            enabled: false,
        }
        .apply(&mut p)
        .unwrap();
        let cache = MediaCache::new();
        // Frame 9 is inside the dissolve, which starts two frames before the cut at 10.
        let [r, _, b, _] = px(&render_frame(&p, &cache, 9, 2, 2).unwrap(), 0, 0);
        assert_eq!(r, 0, "the disabled clip does not show in the dissolve");
        assert!(b > 0, "the enabled clip does");
    }

    #[test]
    fn letterbox_bars_are_black_not_transparent() {
        let mut p = Project::new("t");
        let Outcome::Media(m) = (Command::AddMedia {
            name: "i".into(),
            source: MediaSource::Image {
                path: "x.png".into(),
            },
            length: None,
            default_duration: 10,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        place(&mut p, 0, m, 0);
        let mut cache = MediaCache::new();
        cache.insert(
            m,
            Decoded {
                width: 2,
                height: 1,
                rgba: vec![255, 255, 255, 255, 255, 255, 255, 255],
            },
        );
        let f = render_frame(&p, &cache, 0, 8, 8).unwrap();
        assert_eq!(px(&f, 0, 0), [0, 0, 0, 255]);
        assert_eq!(px(&f, 4, 4), [255, 255, 255, 255]);
    }

    /// A video source that paints the time it was asked for into the red channel (in tenths of
    /// a second) so a test can see which time the compositor asked for.
    #[derive(Debug)]
    struct Clock;

    impl crate::FrameSource for Clock {
        fn video_frame(
            &self,
            _: picasso_core::MediaId,
            _: &str,
            time_us: i64,
            _: u32,
            _: bool,
        ) -> crate::VideoFrame {
            let tenths = u8::try_from(time_us / 100_000).unwrap_or(255);
            crate::VideoFrame::Ready(std::sync::Arc::new(Decoded {
                width: 1,
                height: 1,
                rgba: vec![tenths, 0, 0, 255],
            }))
        }
    }

    #[test]
    fn a_video_clip_asks_for_the_time_inside_the_source() {
        let mut p = Project::new("t");
        let Outcome::Media(m) = (Command::AddMedia {
            name: "v".into(),
            source: MediaSource::Video {
                path: "v.mp4".into(),
            },
            length: Some(1000),
            default_duration: 100,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let clip = place(&mut p, 0, m, 50);
        Command::TrimStart { clip, start: 60 }.apply(&mut p).ok();
        let cache = MediaCache::with_video_source(std::sync::Arc::new(Clock));
        // The project runs at 24 fps. Timeline frame 70 is 10 frames into the visible part of
        // the clip, which starts at source frame `source_in`.
        let c = p.tracks[0].clips[0].clone();
        let f = render_frame(&p, &cache, 70, 2, 2).unwrap();
        let source_frame = c.source_in + (70 - c.start);
        let expected = (source_frame * 10 / 24) as u8; // tenths of a second
        assert_eq!(px(&f, 0, 0), [expected, 0, 0, 255]);
        // Without a video source the clip shows the offline picture, not a crash.
        let f = render_frame(&p, &MediaCache::new(), 70, 48, 48).unwrap();
        assert_eq!(px(&f, 0, 0), [200, 0, 200, 255]);
    }

    #[test]
    fn thumbnails_show_the_media_over_black() {
        let (p, m) = project_with([5, 6, 7]);
        let item = p.media(m).unwrap();
        let t = render_thumbnail(&p, item, &MediaCache::new(), 3, 2).unwrap();
        assert_eq!(px(&t, 2, 1), [5, 6, 7, 255]);
        assert_eq!(
            render_thumbnail(&p, item, &MediaCache::new(), 0, 2),
            Err(RenderError::Size)
        );
    }

    #[test]
    fn bad_sizes_are_refused() {
        let (p, _) = project_with([0; 3]);
        let c = MediaCache::new();
        assert_eq!(render_frame(&p, &c, 0, 0, 10), Err(RenderError::Size));
        assert_eq!(render_frame(&p, &c, 0, 10, 0), Err(RenderError::Size));
        assert_eq!(
            render_frame(&p, &c, 0, u32::MAX, u32::MAX),
            Err(RenderError::Size)
        );
    }

    #[test]
    fn png_round_trip() {
        let (mut p, m) = project_with([12, 34, 56]);
        place(&mut p, 0, m, 0);
        let frame = render_frame(&p, &MediaCache::new(), 0, 6, 4).unwrap();
        let png = encode_png(&frame).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        let back = Decoded::from_bytes(&png).unwrap();
        assert_eq!((back.width, back.height, back.rgba), (6, 4, frame.rgba));
        assert!(encode_png(&Frame {
            width: 3,
            height: 3,
            rgba: vec![0; 4]
        })
        .is_err());
    }

    #[test]
    fn export_sequence_writes_every_frame_and_can_be_cancelled() {
        let (mut p, m) = project_with([1, 2, 3]);
        place(&mut p, 0, m, 0);
        let cache = MediaCache::new();
        let mut written = Vec::new();
        let n = export_sequence(
            &p,
            &cache,
            2,
            6,
            (4, 4),
            |no, bytes| {
                assert!(!bytes.is_empty());
                written.push(no);
                Ok(())
            },
            |_, _| true,
        )
        .unwrap();
        assert_eq!((n, written), (4, vec![2, 3, 4, 5]));

        let mut count = 0;
        let cancelled = export_sequence(
            &p,
            &cache,
            0,
            10,
            (4, 4),
            |_, _| {
                count += 1;
                Ok(())
            },
            |done, total| {
                assert_eq!(total, 10);
                done < 3
            },
        );
        assert_eq!(cancelled, Err(RenderError::Cancelled));
        assert_eq!(count, 3);

        let failed = export_sequence(
            &p,
            &cache,
            0,
            3,
            (4, 4),
            |_, _| Err("disk full".into()),
            |_, _| true,
        );
        assert_eq!(failed, Err(RenderError::Sink("disk full".into())));
        assert_eq!(
            export_sequence(&p, &cache, 5, 5, (4, 4), |_, _| Ok(()), |_, _| true),
            Ok(0)
        );
    }

    #[test]
    fn a_disabled_clip_is_not_drawn() {
        let (mut p, m) = project_with([90, 80, 70]);
        let c = place(&mut p, 0, m, 0);
        Command::SetClipEnabled {
            clip: c,
            enabled: false,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(
            px(
                &render_frame(&p, &MediaCache::new(), 0, 2, 2).unwrap(),
                0,
                0
            ),
            [0, 0, 0, 255]
        );
        Command::SetClipEnabled {
            clip: c,
            enabled: true,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(
            px(
                &render_frame(&p, &MediaCache::new(), 0, 2, 2).unwrap(),
                0,
                0
            ),
            [90, 80, 70, 255]
        );
    }

    #[test]
    fn a_clips_transform_and_blend_apply_when_it_is_drawn() {
        let (mut p, red) = project_with([200, 0, 0]);
        let blue = {
            let Outcome::Media(m) = (Command::AddMedia {
                name: "b".into(),
                source: MediaSource::Solid { rgb: [0, 0, 100] },
                length: None,
                default_duration: 10,
            })
            .apply(&mut p)
            .unwrap() else {
                panic!()
            };
            m
        };
        place(&mut p, 0, red, 0);
        let top = place(&mut p, 1, blue, 0);
        // A quarter-size blue square in the middle over red.
        Command::SetClipTransform {
            clip: top,
            transform: picasso_core::Transform {
                scale_x: 0.5,
                scale_y: 0.5,
                ..Default::default()
            },
        }
        .apply(&mut p)
        .unwrap();
        let f = render_frame(&p, &MediaCache::new(), 0, 16, 16).unwrap();
        assert_eq!(px(&f, 0, 0)[..3], [200, 0, 0], "the corner is red");
        assert_eq!(px(&f, 8, 8)[..3], [0, 0, 100], "the middle is blue");
        // Added, the middle is both.
        Command::SetBlend {
            clip: top,
            blend: BlendMode::Add,
        }
        .apply(&mut p)
        .unwrap();
        let f = render_frame(&p, &MediaCache::new(), 0, 16, 16).unwrap();
        assert_eq!(px(&f, 8, 8)[..3], [200, 0, 100]);
        assert_eq!(px(&f, 0, 0)[..3], [200, 0, 0]);
    }

    #[test]
    fn a_fast_clip_asks_for_later_footage() {
        let mut p = Project::new("t");
        let Outcome::Media(m) = (Command::AddMedia {
            name: "v".into(),
            source: MediaSource::Video {
                path: "v.mp4".into(),
            },
            length: Some(1000),
            default_duration: 100,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let clip = place(&mut p, 0, m, 0);
        Command::SetClipSpeed { clip, speed: 2.0 }
            .apply(&mut p)
            .unwrap();
        let cache = MediaCache::with_video_source(std::sync::Arc::new(Clock));
        // At 24 fps and twice the speed, timeline frame 12 shows footage frame 24: one second in.
        let f = render_frame(&p, &cache, 12, 2, 2).unwrap();
        assert_eq!(px(&f, 0, 0)[0], 10, "one second is ten tenths");
    }

    #[test]
    fn an_effects_clip_applies_its_effect_to_clips_below() {
        let (mut p, red) = project_with([200, 0, 0]);
        // Red clip on V1.
        place(&mut p, 0, red, 0);
        // An effects clip on V2, above red.
        let Outcome::Clip(effects) = (Command::CreateEffectsClip {
            start: 0,
            name: "Effects Clip 1".into(),
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        // An invert effect on the effects clip: 200 -> 55, 0 -> 255.
        Command::AddEffect {
            clip: effects,
            kind: picasso_core::EffectKind::Invert,
        }
        .apply(&mut p)
        .unwrap();
        let cache = MediaCache::new();
        let f = render_frame(&p, &cache, 0, 2, 2).unwrap();
        // Red 200 inverts to ~55; the empty blue channel inverts to 255.
        assert_eq!(f.rgba[0], 55, "red channel inverted");
        assert_eq!(f.rgba[2], 255, "blue channel inverted");
    }

    #[test]
    fn an_effects_clip_with_no_effect_leaves_clips_below_unchanged() {
        let (mut p, red) = project_with([200, 0, 0]);
        place(&mut p, 0, red, 0);
        let Outcome::Clip(effects) = (Command::CreateEffectsClip {
            start: 0,
            name: "Effects Clip 1".into(),
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let _ = effects;
        let cache = MediaCache::new();
        let f = render_frame(&p, &cache, 0, 2, 2).unwrap();
        assert_eq!(px(&f, 0, 0), [200, 0, 0, 255]);
    }

    #[test]
    fn an_effects_clip_moves_the_composite_instead_of_doubling_it() {
        let (mut p, red) = project_with([200, 0, 0]);
        place(&mut p, 0, red, 0);
        let Outcome::Clip(effects) = (Command::CreateEffectsClip {
            start: 0,
            name: "Effects Clip 1".into(),
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        // Moved half the frame to the right: the left half is empty, not the picture again.
        Command::SetClipTransform {
            clip: effects,
            transform: picasso_core::Transform {
                x: 0.5,
                ..picasso_core::Transform::default()
            },
        }
        .apply(&mut p)
        .unwrap();
        let f = render_frame(&p, &MediaCache::new(), 0, 4, 2).unwrap();
        assert_eq!(px(&f, 0, 0), [0, 0, 0, 255], "the gap is empty");
        assert_eq!(px(&f, 3, 0), [200, 0, 0, 255], "the picture moved");
    }

    #[test]
    fn an_effects_clip_with_no_grade_changes_nothing_in_the_alpha_viewer() {
        let (mut p, red) = project_with([200, 0, 0]);
        let clip = place(&mut p, 0, red, 0);
        // Half transparent: the viewer keeps it over black until the coverage is divided out.
        Command::SetOpacity { clip, opacity: 0.5 }
            .apply(&mut p)
            .unwrap();
        let cache = MediaCache::new();
        let before = render_frame_alpha(&p, &cache, 0, 2, 2, true).unwrap().0;
        let Outcome::Clip(_effects) = (Command::CreateEffectsClip {
            start: 0,
            name: "Effects Clip 1".into(),
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let after = render_frame_alpha(&p, &cache, 0, 2, 2, true).unwrap().0;
        let (was, now) = (px(&before, 0, 0), px(&after, 0, 0));
        assert_eq!(now[3], was[3], "the coverage stays");
        for c in 0..3 {
            assert!(
                i16::from(now[c]).abs_diff(i16::from(was[c])) <= 1,
                "a clip with no grade leaves the colour alone: {was:?} {now:?}"
            );
        }
    }

    #[test]
    fn an_effects_clip_does_not_make_its_own_timeline() {
        let (mut p, _red) = project_with([200, 0, 0]);
        let before = p.timelines.len();
        let Outcome::Clip(_) = (Command::CreateEffectsClip {
            start: 0,
            name: "Effects Clip 1".into(),
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        assert_eq!(p.timelines.len(), before, "no timeline added");
    }

    /// A clip of changing noise (a new picture every frame) with `kind` on it.
    fn noisy_clip_with(kind: picasso_color::EffectKind) -> Project {
        let mut p = Project::new("t");
        let Outcome::Media(m) = (Command::AddMedia {
            name: "n".into(),
            source: MediaSource::Generator {
                pattern: picasso_core::GeneratorKind::Noise,
                colors: [[0; 3]; 4],
                settings: Default::default(),
            },
            length: None,
            default_duration: 30,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        place(&mut p, 0, m, 0);
        if let Some(clip) = p.tracks[0].clips.first_mut() {
            clip.effects.push(picasso_color::Effect::new(kind));
        }
        p
    }

    #[test]
    fn motion_smoothing_interpolates_real_fractional_source_frames_and_exports_them() {
        use picasso_color::{Effect,EffectKind as K};
        const W:usize=160;
        const H:usize=96;
        fn pattern(shift:f32)->Vec<u8>{
            (0..W*H).flat_map(|i|{
                let x=(i%W) as f32+shift;
                let y=(i/W) as f32;
                let g=(125.0+38.0*(x*0.23+y*0.17).sin()+29.0*(x*0.37-y*0.31).cos()+31.0*(x*0.11+y*0.43).sin()).round().clamp(0.0,255.0) as u8;
                [g,g,g,255]
            }).collect()
        }
        #[derive(Debug)]
        struct Pan;
        impl crate::FrameSource for Pan {
            fn video_frame(&self,_:picasso_core::MediaId,_:&str,time_us:i64,_:u32,_:bool)->crate::VideoFrame{
                let frame=((time_us as f64)*24.0/1_000_000.0).round().max(0.0) as f32;
                crate::VideoFrame::Ready(std::sync::Arc::new(Decoded{width:W as u32,height:H as u32,rgba:pattern(frame*8.0)}))
            }
        }
        let mut p=Project::new("Fractional footage");
        p.width=W as u32;p.height=H as u32;
        let Outcome::Media(m)=(Command::AddMedia{name:"moving texture".into(),source:MediaSource::Video{path:"test-pan.mp4".into()},length:Some(24),default_duration:12}).apply(&mut p).unwrap() else {panic!()};
        let id=place(&mut p,0,m,0);
        Command::SetClipSpeed{clip:id,speed:0.5}.apply(&mut p).unwrap();
        let cache=MediaCache::with_video_source(std::sync::Arc::new(Pan));
        let render=|p:&Project,at|render_frame(p,&cache,at,W as u32,H as u32).unwrap();
        let held=render(&p,1);
        let whole=render(&p,2);
        let first=render(&p,0);
        p.clip_mut(id).unwrap().effects.push(Effect::new(K::MotionSmoothing));
        let smooth=render(&p,1);
        assert_ne!(smooth.rgba,held.rgba);
        assert_eq!(render(&p,0),first);
        assert_eq!(render(&p,2),whole);
        let ideal=pattern(4.0);
        let error=|picture:&[u8]| (0..H).flat_map(|y|(16..W-16).map(move|x|(y*W+x)*4))
            .map(|i|u64::from(picture[i].abs_diff(ideal[i]))).sum::<u64>();
        let dissolve:Vec<u8>=first.rgba.iter().zip(&whole.rgba).map(|(a,b)|((u16::from(*a)+u16::from(*b))/2)as u8).collect();
        assert!(error(&smooth.rgba)<error(&held.rgba) && error(&smooth.rgba)<error(&dissolve),"motion warp {} vs held {} vs dissolve {}",error(&smooth.rgba),error(&held.rgba),error(&dissolve));
        let mut png=Vec::new();
        export_sequence(&p,&cache,1,2,(W as u32,H as u32),|_,bytes|{png=bytes;Ok(())},|_,_|true).unwrap();
        assert_eq!(Decoded::from_bytes(&png).unwrap().rgba,smooth.rgba);
        let saved=Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(render(&saved,1),smooth);
        p.clip_mut(id).unwrap().effects[0].enabled=false;
        assert_eq!(render(&p,1),held);
        let clip=p.clip_mut(id).unwrap();clip.effects[0].enabled=true;clip.freeze=true;
        assert_eq!(render(&p,1),first);
    }

    #[test]
    fn motion_smoothing_waits_for_both_real_frames_instead_of_warping_placeholders() {
        #[derive(Debug)]
        struct Missing;
        impl crate::FrameSource for Missing {
            fn video_frame(&self,_:picasso_core::MediaId,_:&str,time_us:i64,_:u32,_:bool)->crate::VideoFrame{
                if time_us>0 {crate::VideoFrame::Pending}else{crate::VideoFrame::Ready(std::sync::Arc::new(Decoded{width:1,height:1,rgba:vec![10,20,30,255]}))}
            }
        }
        let mut p=Project::new("Pending source");
        let Outcome::Media(m)=(Command::AddMedia{name:"waiting".into(),source:MediaSource::Video{path:"test.mp4".into()},length:Some(12),default_duration:10}).apply(&mut p).unwrap() else {panic!()};
        let id=place(&mut p,0,m,0);
        Command::SetClipSpeed{clip:id,speed:0.5}.apply(&mut p).unwrap();
        p.clip_mut(id).unwrap().effects.push(picasso_color::Effect::new(picasso_color::EffectKind::MotionSmoothing));
        let cache=MediaCache::with_video_source(std::sync::Arc::new(Missing));
        let (preview,exact)=render_frame_exact(&p,&cache,1,1,1).unwrap();
        assert!(!exact);
        assert_eq!(preview.rgba,vec![10,20,30,255]);
        assert!(matches!(render_frame(&p,&cache.blocking(),1,1,1),Err(RenderError::Decode(_))));
    }

    #[test]
    fn temporal_stage_budget_refuses_before_decoding_extra_frames() {
        let p=noisy_clip_with(picasso_color::EffectKind::Echo);
        let clip=&p.tracks[0].clips[0];
        let mut pixels=vec![0;512*512*4];
        let result=apply_clip_effects(&p,clip,&MediaCache::new(),12,(512,512,MAX_DEPTH),&mut pixels,|_,_|panic!("over-budget stage attempted decode"));
        assert_eq!(result,Err(RenderError::TemporalBudget));
    }

    #[test]
    fn temporal_effects_sample_the_complete_preceding_stack() {
        use picasso_color::{Effect, EffectKind as K};
        let cache=MediaCache::new();
        let mut p=noisy_clip_with(K::Invert);
        let id=p.tracks[0].clips[0].id;
        let frame=|p:&Project,at| render_frame(p,&cache,at,64,36).unwrap().rgba;
        let invert_previous=frame(&p,11);
        p.clip_mut(id).unwrap().effects.push(Effect::new(K::FrameReplacerPrevious));
        assert_eq!(frame(&p,12),invert_previous,"replacer reads the already inverted prior frame");
        // Previous then Next cancel away from both edges, including any earlier spatial effect.
        p.clip_mut(id).unwrap().effects.push(Effect::new(K::FrameReplacerNext));
        let shifted=frame(&p,12);
        p.clip_mut(id).unwrap().effects.truncate(1);
        assert_eq!(shifted,frame(&p,12));
        // A time-varying effect before the replacer must sample its own earlier evaluated time.
        p.clip_mut(id).unwrap().effects=vec![Effect::new(K::Flicker)];
        let prior=frame(&p,11);
        p.clip_mut(id).unwrap().effects.push(Effect::new(K::FrameReplacerPrevious));
        assert_eq!(frame(&p,12),prior);
        p.clip_mut(id).unwrap().effects.swap(0,1);
        assert_ne!(frame(&p,12),prior,"order changes the time-varying pixels");
    }

    #[test]
    fn compound_temporal_effect_reads_its_real_neighbor_not_current_picture() {
        use picasso_color::{Effect,EffectKind as K};
        let mut p=noisy_clip_with(K::Invert);
        let cache=MediaCache::new();
        let wanted=render_frame(&p,&cache,11,64,36).unwrap().rgba;
        let id=p.tracks[0].clips[0].id;
        let Outcome::Clip(compound)=(Command::CreateCompound {clips:vec![id],name:"Temporal compound".into()}).apply(&mut p).unwrap() else {panic!()};
        p.clip_mut(compound).unwrap().effects.push(Effect::new(K::FrameReplacerPrevious));
        assert_eq!(render_frame(&p,&cache,12,64,36).unwrap().rgba,wanted);
    }

    #[test]
    fn temporal_adjustment_samples_the_composite_below_it() {
        use picasso_color::{Effect,EffectKind as K};
        let mut p=noisy_clip_with(K::Invert);
        let cache=MediaCache::new();
        let expected=render_frame(&p,&cache,11,64,36).unwrap().rgba;
        let Outcome::Clip(adjustment)=(Command::CreateEffectsClip {start:0,name:"Temporal adjustment".into()}).apply(&mut p).unwrap() else {panic!()};
        p.clip_mut(adjustment).unwrap().effects.push(Effect::new(K::FrameReplacerPrevious));
        assert_eq!(render_frame(&p,&cache,12,64,36).unwrap().rgba,expected);
    }

    #[test]
    fn effects_that_read_other_frames_get_them_from_the_clip() {
        use picasso_color::EffectKind as K;
        let cache = MediaCache::new();
        let plain = {
            let mut p = noisy_clip_with(K::Echo);
            if let Some(c) = p.tracks[0].clips.first_mut() {
                c.effects.clear();
            }
            p
        };
        let frame = |p: &Project, at: u64| render_frame(p, &cache, at, 64, 36).unwrap().rgba;
        for kind in [
            K::Echo,
            K::MotionTrails,
            K::Smear,
            K::FrameReplacerPrevious,
            K::FrameReplacerNext,
            K::FrameReplacerMix,
        ] {
            let p = noisy_clip_with(kind);
            assert_ne!(frame(&p, 12), frame(&plain, 12), "{kind:?} did nothing");
            // The same frame draws the same way every time.
            assert_eq!(frame(&p, 12), frame(&p, 12), "{kind:?}");
        }
        // Strobe holds three frames: 12, 13 and 14 are one picture, 15 the next.
        let p = noisy_clip_with(K::Strobe);
        assert_eq!(frame(&p, 12), frame(&p, 13));
        assert_eq!(frame(&p, 12), frame(&p, 14));
        assert_ne!(frame(&p, 12), frame(&p, 15));
        // Stop Motion at the default amount holds seven real source frames per exposure.
        let p=noisy_clip_with(K::StopMotion);
        assert_eq!(frame(&p,7),frame(&p,13));
        assert_ne!(frame(&p,7),frame(&p,14));
        // The rest run on the first and last frames of the clip, where a neighbour is missing.
        for kind in [
            K::MotionBlur,
            K::Deflicker,
            K::ColorStabilizer,
            K::DirtRemoval,
        ] {
            let p = noisy_clip_with(kind);
            for at in [0, 12, 29] {
                assert_eq!(frame(&p, at).len(), 64 * 36 * 4, "{kind:?} at {at}");
            }
        }
    }
}
