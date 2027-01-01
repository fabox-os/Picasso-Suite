//! User-authored editorial metadata, separate from read-only decoded file facts.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaNotes {
    pub reel: String,
    pub scene: String,
    pub take: String,
    pub camera: String,
    pub keywords: String,
    pub description: String,
}

impl MediaNotes {
    pub fn sanitized(mut self) -> Self {
        fn clean(s: &str, max: usize, multiline: bool) -> String {
            s.chars()
                .filter(|c| !c.is_control() || (multiline && *c == '\n'))
                .take(max)
                .collect::<String>()
                .trim()
                .to_owned()
        }
        self.reel = clean(&self.reel, 128, false);
        self.scene = clean(&self.scene, 128, false);
        self.take = clean(&self.take, 128, false);
        self.camera = clean(&self.camera, 128, false);
        self.keywords = clean(&self.keywords, 512, false);
        self.description = clean(&self.description, 4096, true);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, MediaSource, Outcome, Project, Session};
    #[test]
    fn editable_notes_persist_and_follow_undo_and_remove() {
        let mut s = Session::new(Project::new("Metadata"));
        let Outcome::Media(id) = s
            .dispatch(Command::AddMedia {
                name: "Clip".into(),
                source: MediaSource::Audio {
                    path: "/tmp/a.wav".into(),
                },
                length: Some(24),
                default_duration: 24,
            })
            .unwrap()
        else {
            panic!("media")
        };
        let notes = MediaNotes {
            reel: " A001 ".into(),
            scene: "12".into(),
            take: "3".into(),
            camera: "B".into(),
            keywords: "outside, day".into(),
            description: "Director's note\nCamera B".into(),
        };
        s.dispatch(Command::SetMediaNotes {
            media: id,
            notes: notes.clone(),
        })
        .unwrap();
        assert_eq!(
            s.project().media_notes.get(&id),
            Some(&notes.clone().sanitized())
        );
        let json = s.project().to_json().unwrap();
        let p = Project::from_json(&json).unwrap();
        assert_eq!(p.media_notes.get(&id), Some(&notes.sanitized()));
        assert!(s.undo());
        assert!(!s.project().media_notes.contains_key(&id));
        assert!(s.redo());
        s.dispatch(Command::RemoveMedia { media: id }).unwrap();
        assert!(!s.project().media_notes.contains_key(&id));
    }
}
