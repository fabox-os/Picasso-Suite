//! Native hosting is injected so the compositor and project model remain platform independent.
use crate::RenderError;
use picasso_core::OpenFxEffect;

#[derive(Clone, Copy, Debug)]
pub struct OpenFxFrame {
    pub width: u32,
    pub height: u32,
    pub time: f64,
    pub frame_rate: f64,
}
pub trait OpenFxProcessor: Send + Sync + std::fmt::Debug {
    /// Packed straight-alpha RGBA, top row first. Implementations must not publish
    /// partially processed pixels on failure. Time follows the media frame, preserving phase across a split.
    fn process(
        &self,
        effect: &OpenFxEffect,
        rgba: &mut [u8],
        frame: OpenFxFrame,
    ) -> Result<(), String>;
}

pub(crate) fn apply(
    project: &picasso_core::Project,
    clip: &picasso_core::Clip,
    cache: &crate::MediaCache,
    at: u64,
    size: (usize, usize),
    rgba: &mut [u8],
) -> Result<(), RenderError> {
    if clip.openfx.len() > picasso_core::MAX_OPENFX_EFFECTS {
        return Err(RenderError::OpenFx(
            "too many OpenFX filters on this clip".into(),
        ));
    }
    for effect in clip.openfx.iter().filter(|e| e.enabled) {
        if !effect.valid() {
            return Err(RenderError::OpenFx("invalid saved filter settings".into()));
        }
        let processor = cache.openfx_processor().ok_or_else(|| {
            RenderError::OpenFx(
                "native OpenFX hosting is unavailable; bypass the filters to render this project"
                    .into(),
            )
        })?;
        processor
            .process(
                effect,
                rgba,
                OpenFxFrame {
                    width: size.0 as u32,
                    height: size.1 as u32,
                    time: clip.source_frame_at(at) as f64,
                    frame_rate: project.fps.as_f64(),
                },
            )
            .map_err(RenderError::OpenFx)?;
    }
    Ok(())
}
