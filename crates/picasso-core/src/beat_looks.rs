//! Beat looks produce ordinary editable keyframes or transparent flash clips, not hidden DSP.
use crate::{ClipId, Command, EditError, KeyParam, MediaSource, Outcome, Project, TrackKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BeatLookKind {
    Punch,
    Shake,
    Flash,
}
impl BeatLookKind {
    pub const ALL: [Self; 3] = [Self::Punch, Self::Shake, Self::Flash];
    pub fn label(self) -> &'static str {
        match self {
            Self::Punch => "Zoom punch",
            Self::Shake => "Camera jolt",
            Self::Flash => "Flash overlay",
        }
    }
}

/// A complete operation is applied to a candidate first, so even a track-limit/overlap refusal
/// cannot leave half an animation, extra media, or a new track in the real project.
pub(crate) fn apply(
    p: &mut Project,
    id: ClipId,
    kind: BeatLookKind,
    beats: Vec<u64>,
    strength: f32,
) -> Result<Outcome, EditError> {
    let (track, clip) = p.clip(id).ok_or(EditError::NoSuchClip)?;
    if track.kind != TrackKind::Video || clip.locked || track.locked || !strength.is_finite() {
        return Err(EditError::Invalid("Select an unlocked video clip"));
    }
    let clip = clip.clone();
    let strength = strength.clamp(0.02, 1.0);
    let mut beats: Vec<_> = beats
        .into_iter()
        .filter(|b| clip.contains(*b))
        .map(|b| b - clip.start)
        .collect();
    beats.sort_unstable();
    beats.dedup();
    if beats.is_empty() || beats.len() > 300 {
        return Err(EditError::Invalid(
            "Use one to 300 analysed beat markers within the selected clip",
        ));
    }
    let decay = ((p.fps.as_f64() * 0.16).round() as u64).clamp(2, 12);
    let mut candidate = p.clone();
    if kind == BeatLookKind::Flash {
        let Outcome::Track(track) = Command::AddTrack {
            kind: TrackKind::Video,
        }
        .apply(&mut candidate)?
        else {
            return Err(EditError::Invalid("Could not create overlay track"));
        };
        let Outcome::Media(media) = Command::AddMedia {
            name: "Beat flash".into(),
            source: MediaSource::Solid {
                rgb: [255, 255, 255],
            },
            length: None,
            default_duration: decay,
        }
        .apply(&mut candidate)?
        else {
            return Err(EditError::Invalid("Could not create flash media"));
        };
        for (i, &beat) in beats.iter().enumerate() {
            let end = (beat + decay)
                .min(clip.duration)
                .min(beats.get(i + 1).copied().unwrap_or(clip.duration));
            let duration = end - beat;
            if duration == 0 {
                continue;
            }
            let Outcome::Clip(flash) = Command::AddClip {
                track,
                media,
                start: clip.start + beat,
                duration: Some(duration),
                with_sound: false,
            }
            .apply(&mut candidate)?
            else {
                return Err(EditError::Invalid("Could not place flash"));
            };
            Command::SetOpacity {
                clip: flash,
                opacity: strength,
            }
            .apply(&mut candidate)?;
            if duration > 1 {
                for (at, value) in [(0, strength), (duration - 1, 0.0)] {
                    Command::SetKeyframe {
                        clip: flash,
                        param: KeyParam::Opacity,
                        at,
                        value: Some(value),
                        ease: false,
                    }
                    .apply(&mut candidate)?;
                }
            }
        }
    } else {
        let params: &[KeyParam] = if kind == BeatLookKind::Punch {
            &[KeyParam::Zoom]
        } else {
            &[KeyParam::PositionX, KeyParam::PositionY]
        };
        if params.iter().any(|k| clip.keys(*k).is_some()) {
            return Err(EditError::Invalid("This clip already has animation on these properties; remove it explicitly or use another look"));
        }
        if kind == BeatLookKind::Punch
            && (clip.transform.scale_x - clip.transform.scale_y).abs() > 0.0001
        {
            return Err(EditError::Invalid(
                "Zoom punch needs uniform scale; try camera jolt",
            ));
        }
        for &param in params {
            let base = param.base(&clip);
            let mut values = std::collections::BTreeMap::new();
            values.insert(0, base);
            values.insert(clip.duration - 1, base);
            for (i, &beat) in beats.iter().enumerate() {
                let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
                let peak = match param {
                    KeyParam::Zoom => base * (1.0 + 0.18 * strength),
                    KeyParam::PositionX => base + 0.045 * strength * sign,
                    _ => base - 0.027 * strength * sign,
                };
                if beat > 0 && !beats.binary_search(&(beat - 1)).is_ok() {
                    values.entry(beat - 1).or_insert(base);
                }
                values.insert(beat, peak);
                let end = (beat + decay).min(clip.duration - 1).min(
                    beats
                        .get(i + 1)
                        .map(|b| b.saturating_sub(1))
                        .unwrap_or(clip.duration - 1),
                );
                if end > beat {
                    values.insert(end, base);
                }
            }
            for (at, value) in values {
                Command::SetKeyframe {
                    clip: id,
                    param,
                    at,
                    value: Some(value),
                    ease: false,
                }
                .apply(&mut candidate)?;
            }
        }
    }
    *p = candidate;
    Ok(Outcome::Clip(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Session, Transform};
    #[test]
    fn beats_create_editable_keyframes_and_flash_clips_transactionally() {
        let mut s = Session::new(Project::new("Beat"));
        let Outcome::Media(media) = s
            .dispatch(Command::AddMedia {
                name: "Picture".into(),
                source: MediaSource::Solid { rgb: [20, 40, 60] },
                length: None,
                default_duration: 80,
            })
            .unwrap()
        else {
            panic!()
        };
        let track = s.project().tracks[0].id;
        let Outcome::Clip(id) = s
            .dispatch(Command::AddClip {
                track,
                media,
                start: 20,
                duration: Some(80),
                with_sound: false,
            })
            .unwrap()
        else {
            panic!()
        };
        let before = s.project().clone();
        s.dispatch(Command::ApplyBeatLook {
            clip: id,
            kind: BeatLookKind::Punch,
            beats: vec![30, 42, 60, 90],
            strength: 0.8,
        })
        .unwrap();
        let (_, c) = s.project().clip(id).unwrap();
        assert!(c.value_at(KeyParam::Zoom, 30) > Transform::default().scale_x);
        assert_eq!(c.value_at(KeyParam::Zoom, 29), 1.0);
        assert!(s
            .dispatch(Command::ApplyBeatLook {
                clip: id,
                kind: BeatLookKind::Punch,
                beats: vec![30],
                strength: 1.0
            })
            .is_err());
        assert!(s.undo());
        assert_eq!(s.project(), &before);
        s.dispatch(Command::ApplyBeatLook {
            clip: id,
            kind: BeatLookKind::Flash,
            beats: vec![30, 42],
            strength: 0.5,
        })
        .unwrap();
        let overlay = s.project().tracks.last().unwrap();
        assert_eq!(overlay.clips.len(), 2);
        assert_eq!(overlay.clips[0].start, 30);
        assert_eq!(overlay.clips[0].opacity, 0.5);
        assert!(overlay.clips[0].keys(KeyParam::Opacity).is_some());
        assert!(s.undo());
        assert_eq!(s.project(), &before);
    }
}
