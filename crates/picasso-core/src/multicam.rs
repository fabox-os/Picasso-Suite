//! Multicam clips: several cameras that filmed the same event, lined up so the editor can cut
//! between them while the timeline plays.
//!
//! A multicam clip is a list of angles. Each angle is a media item and an `offset`: the frame
//! of that media that shows the shared sync moment. Placing the first angle on the timeline
//! and switching angle at a frame (`SwitchAngle`) cuts the clip there and continues with the
//! same moment of another camera.

use serde::{Deserialize, Serialize};

use crate::{MediaId, Project};

/// The most angles one multicam clip has.
pub const MAX_ANGLES: usize = 16;
/// The most multicam clips a project keeps.
pub const MAX_MULTICAMS: usize = 200;
/// The largest offset, in frames, either way.
pub const MAX_ANGLE_OFFSET: i64 = 10_000_000;

/// One camera of a multicam clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Angle {
    pub media: MediaId,
    /// The frame of `media` that shows the sync moment (can be negative: the camera started
    /// rolling after it).
    #[serde(default)]
    pub offset: i64,
}

/// A multicam clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Multicam {
    pub id: u64,
    pub name: String,
    pub angles: Vec<Angle>,
}

impl Multicam {
    /// The angle that shows `media`.
    pub fn angle_of(&self, media: MediaId) -> Option<usize> {
        self.angles.iter().position(|a| a.media == media)
    }

    /// The common stretch of footage all cameras can show, in sync-relative frames.
    /// A negative offset means that camera starts after the sync moment. Never use a frame
    /// before the start or beyond the known end of any camera.
    pub fn common_range(&self, project: &Project) -> Option<(i64, u64)> {
        let mut start = i64::MIN;
        let mut end = i64::MAX;
        if !(2..=MAX_ANGLES).contains(&self.angles.len()) {
            return None;
        }
        for angle in &self.angles {
            if !(-MAX_ANGLE_OFFSET..=MAX_ANGLE_OFFSET).contains(&angle.offset) {
                return None;
            }
            let length = i64::try_from(project.media(angle.media)?.length?).ok()?;
            let first = angle.offset.checked_neg()?;
            start = start.max(first);
            end = end.min(length.checked_add(first)?);
        }
        let duration = u64::try_from(end.checked_sub(start)?).ok()?;
        (duration > 0).then_some((start, duration))
    }

    /// Source frame of an angle for a given sync-relative timeline frame.
    pub fn frame_for_angle(&self, project: &Project, angle: usize, sync: i64) -> Option<u64> {
        let angle = self.angles.get(angle)?;
        let frame = u64::try_from(sync.checked_add(angle.offset)?).ok()?;
        let length = project.media(angle.media)?.length?;
        (frame < length).then_some(frame)
    }

    /// Cleans a name from a file or a dialog.
    pub fn clean_name(name: &str) -> String {
        let n: String = name
            .chars()
            .filter(|c| !c.is_control())
            .take(crate::project::MAX_BIN_NAME)
            .collect();
        if n.trim().is_empty() {
            "Multicam".into()
        } else {
            n.trim().to_string()
        }
    }
}

/// Normalizes the absolute starting frames of the recordings to a common sync moment at the
/// latest camera's start. For every other camera the offset is how many frames have elapsed
/// since its own start. Returns `None` for a spread that cannot be represented in a multicam.
pub fn offsets_from_starts(starts: &[i64]) -> Option<Vec<i64>> {
    if !(2..=MAX_ANGLES).contains(&starts.len()) {
        return None;
    }
    let latest = *starts.iter().max()?;
    starts
        .iter()
        .map(|&start| latest.checked_sub(start).filter(|v| *v <= MAX_ANGLE_OFFSET))
        .collect()
}

/// Timecodes are stored by the importer in project frames, with drop-frame formats parsed by
/// `Fps`. Refuse missing/invalid metadata and non-overlapping footage instead of guessing.
pub fn timecode_offsets(project: &Project, media: &[MediaId]) -> Option<Vec<i64>> {
    let starts: Option<Vec<i64>> = media
        .iter()
        .map(|&id| {
            let item = project.media(id)?;
            i64::try_from(project.fps.parse_timecode(item.timecode.as_deref()?)?).ok()
        })
        .collect();
    let offsets = offsets_from_starts(&starts?)?;
    let mc = Multicam {
        id: 0,
        name: String::new(),
        angles: media
            .iter()
            .copied()
            .zip(offsets.iter().copied())
            .map(|(media, offset)| Angle { media, offset })
            .collect(),
    };
    mc.common_range(project)?;
    Some(offsets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_preserve_recording_start_differences_and_reject_overflow() {
        assert_eq!(offsets_from_starts(&[70, 24, 50]), Some(vec![0, 46, 20]));
        assert_eq!(offsets_from_starts(&[-120, 0, 23]), Some(vec![143, 23, 0]));
        assert_eq!(offsets_from_starts(&[i64::MIN, i64::MAX]), None);
        assert_eq!(offsets_from_starts(&[0, MAX_ANGLE_OFFSET + 1]), None);
        assert_eq!(offsets_from_starts(&[1]), None);
    }

    fn camera(s: &mut crate::Session, name: &str, length: u64, tc: Option<&str>) -> MediaId {
        let crate::Outcome::Media(id) = s
            .dispatch(crate::Command::AddMedia {
                name: name.into(),
                source: crate::MediaSource::Video {
                    path: format!("{name}.mov"),
                },
                length: Some(length),
                default_duration: length,
            })
            .unwrap()
        else {
            panic!("media")
        };
        s.dispatch(crate::Command::SetMediaTimecode {
            media: id,
            timecode: tc.map(str::to_string),
        })
        .unwrap();
        id
    }

    #[test]
    fn multicam_timecode_alignment_placement_sound_switch_and_persistence() {
        use crate::{Command, Outcome, Session, TrackKind};
        let mut s = Session::new(Project::new("multicam"));
        let a = camera(&mut s, "wide", 240, Some("01:00:00:00"));
        let b = camera(&mut s, "close", 180, Some("01:00:02:00"));
        let c = camera(&mut s, "side", 200, Some("01:00:01:00"));
        let offsets = timecode_offsets(s.project(), &[a, b, c]).expect("overlapping timecode");
        assert_eq!(offsets, vec![48, 0, 24]);
        let track = s
            .project()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Video)
            .unwrap()
            .id;
        s.dispatch(Command::CreateMulticam {
            name: "Concert".into(),
            angles: [a, b, c].into_iter().zip(offsets).collect(),
        })
        .unwrap();
        let mc = s.project().multicams[0].id;
        assert_eq!(
            s.project().multicams[0].common_range(s.project()),
            Some((0, 176))
        );
        let before = s.project().clone();
        let Outcome::Clip(video_id) = s
            .dispatch(Command::PlaceMulticam {
                multicam: mc,
                track,
                start: 100,
            })
            .unwrap()
        else {
            panic!("clip")
        };
        let (_, video) = s.project().clip(video_id).unwrap();
        assert_eq!(
            (video.source_in, video.duration, video.sound),
            (48, 176, false)
        );
        let audio_id = s.project().linked_to(video_id)[0];
        let (_, audio) = s.project().clip(audio_id).unwrap();
        assert_eq!(
            (audio.source_in, audio.duration, audio.sound),
            (48, 176, true)
        );
        assert!(s.undo());
        assert_eq!(s.project(), &before);
        assert!(s.redo());
        let Outcome::Clip(v2) = s
            .dispatch(Command::SwitchAngle {
                multicam: mc,
                angle: 1,
                at: 124,
            })
            .unwrap()
        else {
            panic!("switch")
        };
        let (_, video) = s.project().clip(v2).unwrap();
        let a2 = s.project().linked_to(v2)[0];
        let (_, audio) = s.project().clip(a2).unwrap();
        assert_eq!(
            (video.media, video.source_in, audio.media, audio.source_in),
            (b, 24, a, 72)
        );
        let after_video = s.project().clone();
        let Outcome::Clip(v3) = s
            .dispatch(Command::SwitchAngleWithSound {
                multicam: mc,
                angle: 2,
                at: 150,
            })
            .unwrap()
        else {
            panic!("switch")
        };
        let (_, video) = s.project().clip(v3).unwrap();
        let (_, audio) = s.project().clip(s.project().linked_to(v3)[0]).unwrap();
        assert_eq!(
            (video.media, video.source_in, audio.media, audio.source_in),
            (c, 74, c, 74)
        );
        let saved = s.project().to_json().expect("save");
        assert_eq!(Project::from_json(&saved).expect("load"), *s.project());
        assert!(s.undo());
        assert_eq!(s.project(), &after_video);
        assert!(s.redo());
        assert_eq!(Project::from_json(&saved).unwrap(), *s.project());
    }

    #[test]
    fn multicam_negative_offsets_and_missing_timecodes_are_safe() {
        use crate::{Command, Outcome, Session};
        let mut s = Session::new(Project::new("manual"));
        let a = camera(&mut s, "a", 100, Some("01:00:00:00"));
        let b = camera(&mut s, "b", 110, None);
        assert!(timecode_offsets(s.project(), &[a, b]).is_none());
        s.dispatch(Command::CreateMulticam {
            name: "manual".into(),
            angles: vec![(a, 0), (b, -10)],
        })
        .unwrap();
        let mc = s.project().multicams[0].id;
        let track = s.project().tracks[0].id;
        let Outcome::Clip(id) = s
            .dispatch(Command::PlaceMulticam {
                multicam: mc,
                track,
                start: 0,
            })
            .unwrap()
        else {
            panic!("clip")
        };
        let (_, video) = s.project().clip(id).unwrap();
        assert_eq!((video.source_in, video.duration), (10, 90));
        let audio_id = s.project().linked_to(id)[0];
        let audio_track = s.project().clip(audio_id).unwrap().0.id;
        s.dispatch(Command::SetTrackLocked {
            track: audio_track,
            locked: true,
        })
        .unwrap();
        let before = s.project().clone();
        assert!(s
            .dispatch(Command::SwitchAngleWithSound {
                multicam: mc,
                angle: 1,
                at: 4
            })
            .is_err());
        assert_eq!(s.project(), &before);
    }
}
