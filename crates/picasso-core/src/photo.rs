//! Non-destructive Photo page adjustments, independent of edits to timeline clips.
use crate::ColorGrade;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhotoEdit {
    pub grade: ColorGrade,
    /// Left, top, right, bottom crop margins in thousandths of the original image.
    pub crop: [u16; 4],
    /// Clockwise quarter turns after cropping.
    pub turns: u8,
    pub flip_horizontal: bool,
    pub favourite: bool,
    pub rating: u8,
    /// -1: rejected; 0: unrated; 1: kept.
    pub pick: i8,
}
impl PhotoEdit {
    pub fn sanitized(mut self) -> Self {
        self.grade = self.grade.sanitized();
        self.grade.highlight = false;
        self.crop = self.crop.map(|v| v.min(950));
        self.crop[2] = self.crop[2].min(990 - self.crop[0]);
        self.crop[3] = self.crop[3].min(990 - self.crop[1]);
        self.turns %= 4;
        self.rating = self.rating.min(5);
        self.pick = self.pick.clamp(-1, 1);
        self
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, MediaSource, Outcome, Project, Session};

    #[test]
    fn photo_edits_persist_undo_and_do_not_change_source_or_timeline() {
        let mut session = Session::new(Project::new("Album"));
        let Outcome::Media(media) = session
            .dispatch(Command::AddMedia {
                name: "photo".into(),
                source: MediaSource::Image {
                    path: "photo.png".into(),
                },
                length: None,
                default_duration: 24,
            })
            .unwrap()
        else {
            panic!()
        };
        let edit = PhotoEdit {
            crop: [100, 200, 300, 400],
            turns: 1,
            favourite: true,
            rating: 4,
            pick: 1,
            ..Default::default()
        };
        session
            .dispatch(Command::SetPhotoEdit {
                media,
                edit: edit.clone(),
            })
            .unwrap();
        assert_eq!(session.project().photo_edits[&media], edit);
        let back: Project =
            serde_json::from_str(&serde_json::to_string(session.project()).unwrap()).unwrap();
        assert_eq!(back.photo_edits[&media], edit);
        assert!(matches!(
            back.media(media).unwrap().source,
            MediaSource::Image { .. }
        ));
        assert!(back.tracks.iter().all(|t| t.clips.is_empty()));
        assert!(session.undo());
        assert!(!session.project().photo_edits.contains_key(&media));
        assert!(session.redo());
        session.dispatch(Command::RemoveMedia { media }).unwrap();
        assert!(session.project().photo_edits.is_empty());
    }
}
