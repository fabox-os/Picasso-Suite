//! Editor adapter: session-only authorization, image orientation and shared render errors.
use crate::cpu::{EffectDescription, FrameRequest, ParameterKind};
use picasso_core::{OpenFxControl, OpenFxEffect, OpenFxParameterKind};
use std::{
    collections::{BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Debug)]
pub struct OpenFxHost {
    executable: PathBuf,
    allowed: Arc<Mutex<BTreeSet<PathBuf>>>,
    errors: Mutex<VecDeque<String>>,
}
impl OpenFxHost {
    pub fn new(executable: PathBuf) -> Self {
        Self {
            executable,
            allowed: Arc::new(Mutex::new(BTreeSet::new())),
            errors: Mutex::new(VecDeque::new()),
        }
    }
    /// Keep authorization while isolating error reports from obsolete render jobs.
    pub fn for_revision(&self) -> Self {
        Self {
            executable: self.executable.clone(),
            allowed: self.allowed.clone(),
            errors: Mutex::new(VecDeque::new()),
        }
    }
    /// Call only after an explicit user inspection/authorization action.
    /// Authorization is deliberately absent from serialized project data.
    pub fn allow(&self, binary: &Path) -> Result<(), String> {
        let canonical = binary.canonicalize().map_err(|e| e.to_string())?;
        self.allowed
            .lock()
            .map_err(|_| "OpenFX authorization lock failed")?
            .insert(canonical);
        Ok(())
    }
    pub fn is_allowed(&self, binary: &Path) -> bool {
        binary.canonicalize().ok().is_some_and(|path| {
            self.allowed
                .lock()
                .is_ok_and(|allowed| allowed.contains(&path))
        })
    }
    pub fn take_error(&self) -> Option<String> {
        self.errors.lock().ok()?.pop_front()
    }
    fn error(&self, error: String) -> String {
        if let Ok(mut errors) = self.errors.lock() {
            if !errors.contains(&error) {
                if errors.len() == 16 {
                    errors.pop_front();
                }
                errors.push_back(error.clone());
            }
        }
        error
    }
}
impl picasso_render::OpenFxProcessor for OpenFxHost {
    fn process(
        &self,
        effect: &OpenFxEffect,
        rgba: &mut [u8],
        frame: picasso_render::OpenFxFrame,
    ) -> Result<(), String> {
        let picasso_render::OpenFxFrame {
            width,
            height,
            time,
            frame_rate: fps,
        } = frame;
        let result = (|| {
            if !effect.valid() {
                return Err("Invalid OpenFX settings".into());
            }
            let binary = Path::new(&effect.binary);
            if !self.is_allowed(binary) {
                return Err(format!(
                    "{}: authorize this plugin in the Inspector for this session",
                    effect.label
                ));
            }
            let mut request = FrameRequest::new(width, height);
            request.plugin_index = effect.plugin_index;
            request.expected_identifier = Some(effect.identifier.clone());
            request.expected_version = Some(effect.version);
            request.time = time;
            request.frame_rate = fps;
            request.parameters = effect.parameters.clone();
            let expected = request.byte_len()?;
            if rgba.len() != expected {
                return Err("Invalid editor RGBA frame size".into());
            }
            let mut input = rgba.to_vec();
            flip_rows(&mut input, width as usize, height as usize);
            let mut output = crate::cpu::render(
                &self.executable,
                binary,
                request,
                &input,
                Duration::from_secs(5),
            )?
            .rgba;
            flip_rows(&mut output, width as usize, height as usize);
            rgba.copy_from_slice(&output);
            Ok(())
        })();
        result.map_err(|error| self.error(error))
    }
}
fn flip_rows(bytes: &mut [u8], width: usize, height: usize) {
    let stride = width * 4;
    for y in 0..height / 2 {
        let (top, lower) = bytes.split_at_mut((height - 1 - y) * stride);
        top[y * stride..(y + 1) * stride].swap_with_slice(&mut lower[..stride]);
    }
}

/// Store a description snapshot so Inspector controls do not require loading code.
pub fn effect_settings(
    binary: &Path,
    plugin_index: usize,
    description: EffectDescription,
) -> Result<OpenFxEffect, String> {
    let binary = binary.canonicalize().map_err(|e| e.to_string())?;
    let binary = binary
        .to_str()
        .ok_or("OpenFX plugin path must be valid UTF-8")?
        .to_owned();
    let controls: Vec<_> = description
        .parameters
        .into_iter()
        .map(|p| OpenFxControl {
            name: p.name,
            label: p.label,
            kind: match p.kind {
                ParameterKind::Double => OpenFxParameterKind::Double,
                ParameterKind::Integer => OpenFxParameterKind::Integer,
                ParameterKind::Boolean => OpenFxParameterKind::Boolean,
                ParameterKind::Choice => OpenFxParameterKind::Choice,
            },
            default: p.default,
            minimum: p.minimum,
            maximum: p.maximum,
            choices: p.choices,
        })
        .collect();
    let effect = OpenFxEffect {
        binary,
        identifier: description.plugin.identifier,
        plugin_index,
        version: [
            description.plugin.version_major,
            description.plugin.version_minor,
        ],
        label: description.label,
        enabled: true,
        parameters: controls
            .iter()
            .map(|p| (p.name.clone(), p.default))
            .collect(),
        controls,
    };
    if !effect.valid() {
        return Err("Unsupported or invalid OpenFX descriptor".into());
    }
    Ok(effect)
}
