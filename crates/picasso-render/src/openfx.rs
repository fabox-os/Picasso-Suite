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
    source_frame: u64,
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
                    time: source_frame as f64,
                    frame_rate: project.fps.as_f64(),
                },
            )
            .map_err(RenderError::OpenFx)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::{Command, MediaSource, Outcome, Project, Transition, TransitionKind};
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Default)]
    struct Times(Mutex<Vec<f64>>);
    impl OpenFxProcessor for Times {
        fn process(
            &self,
            _: &OpenFxEffect,
            _: &mut [u8],
            frame: OpenFxFrame,
        ) -> Result<(), String> {
            self.0.lock().map_err(|e| e.to_string())?.push(frame.time);
            Ok(())
        }
    }

    #[test]
    fn transition_filter_time_matches_the_clamped_source_picture(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut project = Project::start("Transition");
        project.width = 2;
        project.height = 2;
        let Outcome::Media(media) = (Command::AddMedia {
            name: "Ten frames".into(),
            source: MediaSource::Solid { rgb: [100, 0, 0] },
            length: Some(10),
            default_duration: 10,
        })
        .apply(&mut project)?
        else {
            return Err("media outcome".into());
        };
        let mut clips = Vec::new();
        for start in [0, 10] {
            let Outcome::Clip(clip) = (Command::AddClip {
                track: project.tracks[0].id,
                media,
                start,
                duration: Some(10),
                with_sound: false,
            })
            .apply(&mut project)?
            else {
                return Err("clip outcome".into());
            };
            clips.push(clip);
        }
        Command::SetTransition {
            clip: clips[1],
            transition: Some(Transition {
                kind: TransitionKind::CrossDissolve,
                frames: 4,
            }),
        }
        .apply(&mut project)?;
        Command::SetOpenFxEffects {
            clip: clips[0],
            effects: vec![OpenFxEffect {
                binary: "test.ofx".into(),
                identifier: "test.time".into(),
                plugin_index: 0,
                version: [1, 0],
                label: "Time".into(),
                enabled: true,
                parameters: Default::default(),
                controls: vec![],
            }],
        }
        .apply(&mut project)?;
        let times = Arc::new(Times::default());
        let cache = crate::MediaCache::new().with_openfx_processor(times.clone());
        for at in [9, 10, 11] {
            crate::render_frame(&project, &cache, at, 2, 2)?;
        }
        assert_eq!(*times.0.lock().map_err(|e| e.to_string())?, [9.0, 9.0, 9.0]);
        Ok(())
    }
}
