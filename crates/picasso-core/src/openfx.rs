//! Serializable clip settings only. Native plugin loading belongs outside the core.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_OPENFX_EFFECTS: usize = 16;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpenFxParameterKind {
    Double,
    Integer,
    Boolean,
    Choice,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenFxControl {
    pub name: String,
    pub label: String,
    pub kind: OpenFxParameterKind,
    pub default: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub choices: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenFxEffect {
    pub binary: String,
    pub identifier: String,
    pub plugin_index: usize,
    pub version: [u32; 2],
    pub label: String,
    pub enabled: bool,
    pub parameters: BTreeMap<String, f64>,
    /// A snapshot for controls; opening a project never needs to load its binaries.
    pub controls: Vec<OpenFxControl>,
}
impl OpenFxEffect {
    pub fn valid(&self) -> bool {
        if self.binary.is_empty()
            || self.binary.len() > 4096
            || self.binary.contains('\0')
            || self.identifier.is_empty()
            || self.identifier.len() > 4096
            || self.identifier.contains('\0')
            || self.plugin_index >= 1024
            || self.label.len() > 2048
            || self.controls.len() > 32
            || self.parameters.len() > 32
        {
            return false;
        }
        let mut names = BTreeSet::new();
        for control in &self.controls {
            if control.name.is_empty()
                || control.name.len() > 255
                || control.name.contains('\0')
                || !names.insert(control.name.as_str())
                || control.label.len() > 2048
                || !control.minimum.is_finite()
                || !control.maximum.is_finite()
                || control.minimum > control.maximum
                || control.choices.len() > 16
                || control.choices.iter().any(|v| v.len() > 2048)
            {
                return false;
            }
            for value in [
                control.default,
                *self
                    .parameters
                    .get(&control.name)
                    .unwrap_or(&control.default),
            ] {
                if !value.is_finite() || value < control.minimum || value > control.maximum {
                    return false;
                }
                match control.kind {
                    OpenFxParameterKind::Double => {}
                    OpenFxParameterKind::Integer
                        if value.fract() == 0.0
                            && value >= i32::MIN as f64
                            && value <= i32::MAX as f64 => {}
                    OpenFxParameterKind::Boolean if value == 0.0 || value == 1.0 => {}
                    OpenFxParameterKind::Choice
                        if value.fract() == 0.0
                            && value >= 0.0
                            && value < control.choices.len() as f64 => {}
                    _ => return false,
                }
            }
        }
        self.parameters
            .keys()
            .all(|name| names.contains(name.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Project, Session};
    fn effect() -> OpenFxEffect {
        OpenFxEffect {
            binary: "reference.ofx".into(),
            identifier: "org.picasso.reference".into(),
            plugin_index: 0,
            version: [1, 0],
            label: "Reference".into(),
            enabled: true,
            parameters: BTreeMap::from([("mix".into(), 0.5)]),
            controls: vec![OpenFxControl {
                name: "mix".into(),
                label: "Mix".into(),
                kind: OpenFxParameterKind::Double,
                default: 1.0,
                minimum: 0.0,
                maximum: 1.0,
                choices: vec![],
            }],
        }
    }
    #[test]
    fn project_round_trip_and_undo_preserve_openfx() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = Session::new(Project::demo());
        let clip = session.project().tracks[0].clips[0].id;
        let setting = effect();
        session.dispatch(Command::SetOpenFxEffects {
            clip,
            effects: vec![setting.clone()],
        })?;
        assert_eq!(
            session
                .project()
                .clip(clip)
                .ok_or("clip")?
                .1
                .openfx
                .as_slice(),
            std::slice::from_ref(&setting)
        );
        let reopened = Project::from_json(&session.project().to_json()?)?;
        assert_eq!(
            reopened.clip(clip).ok_or("clip")?.1.openfx.as_slice(),
            std::slice::from_ref(&setting)
        );
        assert!(session.undo());
        assert!(session
            .project()
            .clip(clip)
            .ok_or("clip")?
            .1
            .openfx
            .is_empty());
        assert!(session.redo());
        assert_eq!(
            session.project().clip(clip).ok_or("clip")?.1.openfx,
            [setting]
        );
        Ok(())
    }
    #[test]
    fn loading_rejects_invalid_settings_in_active_and_stored_timelines(
    ) -> Result<(), Box<dyn std::error::Error>> {
        for stored in [false, true] {
            for too_many in [false, true] {
                let mut project = Project::demo();
                let mut setting = effect();
                // Disabled settings must also be valid so they can be enabled later.
                setting.enabled = false;
                let effects = if too_many {
                    vec![setting; MAX_OPENFX_EFFECTS + 1]
                } else {
                    setting.parameters.insert("mix".into(), 2.0);
                    vec![setting]
                };
                project.tracks[0].clips[0].openfx = effects;
                if stored {
                    project.timelines.push(crate::Timeline {
                        id: 100_000,
                        name: "Stored".into(),
                        tracks: std::mem::take(&mut project.tracks),
                        markers: vec![],
                        mark_in: None,
                        mark_out: None,
                        compound: false,
                    });
                }
                assert!(Project::from_json(&project.to_json()?).is_err());
            }
        }
        Ok(())
    }
    #[test]
    fn old_projects_default_to_no_plugins_and_invalid_edits_are_atomic(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let project = Project::demo();
        let json = project.to_json()?;
        assert!(!json.contains("openfx"));
        let mut legacy: serde_json::Value = serde_json::from_str(&json)?;
        legacy["version"] = serde_json::json!(1);
        assert_eq!(Project::from_json(&legacy.to_string())?.version, 1);
        let mut session = Session::new(Project::from_json(&json)?);
        let clip = session.project().tracks[0].clips[0].id;
        let before = session.project().clone();
        let mut invalid = effect();
        invalid.parameters.insert("mix".into(), 2.0);
        assert!(session
            .dispatch(Command::SetOpenFxEffects {
                clip,
                effects: vec![invalid]
            })
            .is_err());
        assert_eq!(session.project(), &before);
        Ok(())
    }
}
