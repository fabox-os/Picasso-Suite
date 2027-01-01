//! Session-only OpenFX permissions and rendering through an isolated native worker.
//!
//! Projects never name executable paths. The UI explicitly chooses a trusted local binary;
//! loading a project cannot discover or authorize native code. Process isolation is not a
//! security sandbox. Only the approved binary may run, and its identity and file stamp are
//! checked before rendering.

use picasso_core::project::OpenFxEffect;
use picasso_ofx::{BinaryStamp,cpu::{EffectDescription, FrameRequest, ParameterKind}};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

const MAX_PLUGINS: usize = 64;
const MAX_PROBE_PLUGINS: usize = 32;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(2);
const EXPORT_TIMEOUT: Duration = Duration::from_secs(10);
type Identity = (String, u32);

#[derive(Clone, Debug)]
struct Loaded {
    description: EffectDescription,
    binary: PathBuf,
    executable: PathBuf,
    index: usize,
    stamp: BinaryStamp,
}

/// The result of explicitly inspecting a trusted native binary; it does not yet affect any
/// project. Fields are private so arbitrary project data cannot forge authorization.
#[derive(Debug)]
pub struct OpenFxInspection {
    plugins: Vec<Loaded>,
    pub warnings: Vec<String>,
}

impl OpenFxInspection {
    /// Call only after the user deliberately selects a native binary they trust. The worker
    /// executes that plugin's descriptor actions, never code from a project's stored identity.
    pub fn inspect(executable: &Path, binary: &Path) -> Result<Self, String> {
        let binary = binary.canonicalize().map_err(|e| e.to_string())?;
        if binary
            .extension()
            .is_none_or(|x| !x.eq_ignore_ascii_case("ofx"))
        {
            return Err("Choose an OpenFX .ofx binary".into());
        }
        let executable = executable.canonicalize().map_err(|e| e.to_string())?;
        let stamp = BinaryStamp::read(&binary)?;
        let inventory = picasso_ofx::inspect_pinned(&executable, &binary,&stamp, PROBE_TIMEOUT)?;
        let mut plugins = Vec::new();
        let mut warnings = Vec::new();
        if inventory.len() > MAX_PROBE_PLUGINS {
            warnings.push("Only the first 32 plugins of this binary were inspected".into());
        }
        for (index, plugin) in inventory.into_iter().enumerate().take(MAX_PROBE_PLUGINS) {
            // Avoid executing context negotiation on a non-image-effect plugin.
            if plugin.api != "OfxImageEffectPluginAPI" || plugin.api_version != 1 {
                continue;
            }
            match picasso_ofx::cpu::describe_pinned(&executable, &binary,&stamp,index, PROBE_TIMEOUT) {
                Ok(description) if description.plugin == plugin => {
                    let candidate = OpenFxEffect {
                        identifier: description.plugin.identifier.clone(),
                        version_major: description.plugin.version_major,
                        enabled: true,
                        parameters: BTreeMap::new(),
                        animation: Default::default(),
                        auxiliary: None,
                    };
                    if candidate.is_valid() {
                        plugins.push(Loaded {
                            description,
                            binary: binary.clone(),
                            executable: executable.clone(),
                            stamp: stamp.clone(),
                            index,
                        });
                    } else {
                        warnings.push("A plugin has an unsupported identifier".into());
                    }
                }
                Ok(_) => warnings.push("OpenFX plugin identity changed during inspection".into()),
                Err(error) => warnings.push(format!("{}: {error}", plugin.identifier)),
            }
        }
        if BinaryStamp::read(&binary)? != stamp {
            return Err("OpenFX binary changed during inspection; select it again".into());
        }
        if plugins.is_empty() {
            return Err(warnings.first().cloned().unwrap_or_else(|| {
                "No supported OpenFX V1 CPU Filter or General effect found in this binary".into()
            }));
        }
        Ok(Self { plugins, warnings })
    }
}

#[derive(Debug, Default)]
struct State {
    plugins: BTreeMap<Identity, Loaded>,
    /// A crashing or timed-out plugin is not launched for every subsequent frame.
    failed: BTreeMap<Identity, String>,
}

/// Local permissions shared by the viewer and an export. There is deliberately no on-disk
/// registry: reopening a project requires authorizing its plugins for that session again.
#[derive(Debug, Default)]
pub struct OpenFxHost(Mutex<State>);

impl OpenFxHost {
    pub fn register(&self, inspection: OpenFxInspection) -> Result<usize, String> {
        let mut state = self.0.lock().map_err(|_| "OpenFX host unavailable")?;
        let added = inspection.plugins.len();
        // Bound the runtime inventory even if a binary contains duplicates.
        let mut identities: std::collections::BTreeSet<_> = state.plugins.keys().cloned().collect();
        for plugin in &inspection.plugins {
            identities.insert(identity_of(&plugin.description));
            if BinaryStamp::read(&plugin.binary)? != plugin.stamp {
                return Err("OpenFX binary changed after inspection; select it again".into());
            }
        }
        if identities.len() > MAX_PLUGINS {
            return Err("At most 64 OpenFX plugin identities may be approved in a session".into());
        }
        for plugin in inspection.plugins {
            let id = identity_of(&plugin.description);
            state.failed.remove(&id);
            state.plugins.insert(id, plugin);
        }
        Ok(added)
    }

    pub fn descriptions(&self) -> Vec<EffectDescription> {
        let mut found = self
            .0
            .lock()
            .map(|state| {
                state
                    .plugins
                    .values()
                    .map(|p| p.description.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        found.sort_by(|a, b| a.label.cmp(&b.label));
        found
    }

    pub fn description(&self, effect: &OpenFxEffect) -> Option<EffectDescription> {
        self.0
            .lock()
            .ok()?
            .plugins
            .get(&identity(effect))
            .map(|p| p.description.clone())
    }

    /// An absent or failed plugin is bypassed in a preview, but stops a final export.
    pub fn problem(&self, effect: &OpenFxEffect) -> Option<String> {
        let Ok(state) = self.0.lock() else {
            return Some("OpenFX host unavailable".into());
        };
        let id = identity(effect);
        let Some(plugin) = state.plugins.get(&id) else {
            return Some("Plugin not approved in this project session".into());
        };
        if let Some(error) = auxiliary_problem(effect, &plugin.description) {
            return Some(error);
        }
        state.failed.get(&id).cloned()
    }

    pub fn retry(&self, effect: &OpenFxEffect) {
        if let Ok(mut state) = self.0.lock() {
            state.failed.remove(&identity(effect));
        }
    }

    /// Render one frame without holding the registry lock across the child process. The
    /// compositor's row order is converted to the host's public OFX row order and back. The
    /// caller's layer is changed only on a complete successful render.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply(
        &self,
        effect: &OpenFxEffect,
        layer: &mut [u8],
        (width, height): (usize, usize),
        time: f64,
        fps: f64,
        blocking: bool,
        source_range: Option<[f64; 2]>,
        neighbors: &[(i8, &[u8])],
        auxiliary: Option<&[u8]>,
    ) -> Result<(), String> {
        if !effect.is_valid() {
            return Err("Invalid OpenFX clip settings".into());
        }
        let id = identity(effect);
        let plugin = {
            let state = self.0.lock().map_err(|_| "OpenFX host unavailable")?;
            if let Some(error) = state.failed.get(&id) {
                return Err(error.clone());
            }
            state
                .plugins
                .get(&id)
                .cloned()
                .ok_or("Plugin not approved in this project session")?
        };
        if let Some(error) = auxiliary_problem(effect, &plugin.description) {
            return Err(error);
        }
        if effect.auxiliary.is_some() != auxiliary.is_some() {
            return Err("Selected auxiliary image is offline or unavailable".into());
        }
        let result: Result<(), String> = (|| {
            let mut request = FrameRequest::new(
                u32::try_from(width).map_err(|_| "Invalid OpenFX width")?,
                u32::try_from(height).map_err(|_| "Invalid OpenFX height")?,
            );
            request.plugin_index = plugin.index;
            request.context = Some(plugin.description.context);
            request.pixel_depth = Some(plugin.description.pixel_depth);
            request.time = time;
            request.frame_rate = fps;
            request.parameters = effect.parameters.clone();
            request.source_range = source_range;
            request.neighbor_offsets = neighbors.iter().map(|(offset, _)| *offset).collect();
            request.auxiliary_name = effect.auxiliary.as_ref().map(|a| a.name.clone());
            for name in effect.animation.keys() {
                let parameter = plugin
                    .description
                    .parameters
                    .iter()
                    .find(|p| &p.name == name)
                    .ok_or("Unknown animated OpenFX parameter")?;
                let hold = matches!(
                    parameter.kind,
                    ParameterKind::Boolean | ParameterKind::Choice
                );
                if let Some(mut value) = effect.animated_value(name, time.round() as i64, hold) {
                    if parameter.kind == ParameterKind::Integer {
                        value = value.round();
                    }
                    request.parameters.insert(name.clone(), value);
                }
            }
            if request.byte_len()? != layer.len() {
                return Err("Invalid OpenFX layer size".into());
            }
            let mut input = layer.to_vec();
            flip_rows(&mut input, width, height);
            let mut neighboring = Vec::new();
            for (offset, bytes) in neighbors {
                if bytes.len() != layer.len() {
                    return Err("Invalid OpenFX temporal Source dimensions".into());
                }
                let mut pixels = bytes.to_vec();
                flip_rows(&mut pixels, width, height);
                neighboring.push((*offset, pixels));
            }
            let refs = neighboring
                .iter()
                .map(|(offset, bytes)| (*offset, bytes.as_slice()))
                .collect::<Vec<_>>();
            let mut aux = auxiliary.map(<[u8]>::to_vec);
            if let Some(pixels) = &mut aux {
                if pixels.len() != layer.len() {
                    return Err("Invalid auxiliary image dimensions".into());
                }
                flip_rows(pixels, width, height);
            }
            let mut rendered = picasso_ofx::cpu::render_inputs_pinned(
                &plugin.executable,
                &plugin.binary,
                &plugin.stamp,
                request,
                &input,
                &refs,
                aux.as_deref(),
                if blocking {
                    EXPORT_TIMEOUT
                } else {
                    PREVIEW_TIMEOUT
                },
            )?;
            if rendered.effect.plugin != plugin.description.plugin
                || rendered.effect.context != plugin.description.context
                || rendered.effect.pixel_depth != plugin.description.pixel_depth
                || rendered.effect.temporal_access != plugin.description.temporal_access
                || rendered.effect.auxiliary_input != plugin.description.auxiliary_input
            {
                return Err(
                    "Plugin identity, context or pixel depth changed; select it again".into(),
                );
            }
            // Reject a response from an approval replaced while this worker ran.
            let state=self.0.lock().map_err(|_|"OpenFX host unavailable")?;
            if !state.plugins.get(&id).is_some_and(|p| p.stamp==plugin.stamp&&p.binary==plugin.binary&&p.index==plugin.index){return Err("OpenFX approval changed while rendering; retry".into());}
            flip_rows(&mut rendered.rgba, width, height);
            layer.copy_from_slice(&rendered.rgba);
            Ok(())
        })();
        if let Err(error) = &result {
            if let Ok(mut state) = self.0.lock() {
                // A new explicit inspection might have happened during the render; do not mark
                // a different binary instance as failed.
                if state
                    .plugins
                    .get(&id)
                    .is_some_and(|p| p.stamp == plugin.stamp && p.binary == plugin.binary)
                {
                    state.failed.insert(id, error.clone());
                }
            }
        }
        result
    }
}

fn auxiliary_problem(effect: &OpenFxEffect, description: &EffectDescription) -> Option<String> {
    match (&effect.auxiliary, &description.auxiliary_input) {
        (None, Some(input)) if !input.optional => Some(format!(
            "Connect a still image to required input {}",
            input.name
        )),
        (Some(route), Some(input)) if route.name == input.name => None,
        (Some(_), _) => {
            Some("Saved auxiliary routing does not match the approved effect input".into())
        }
        _ => None,
    }
}

fn identity(effect: &OpenFxEffect) -> Identity {
    (effect.identifier.clone(), effect.version_major)
}
fn identity_of(description: &EffectDescription) -> Identity {
    (
        description.plugin.identifier.clone(),
        description.plugin.version_major,
    )
}

/// OFX images have their bottom row first while Picasso frames start with the top row.
fn flip_rows(bytes: &mut [u8], width: usize, height: usize) {
    let stride = width * 4;
    for y in 0..height / 2 {
        let opposite = height - 1 - y;
        let (before, after) = bytes.split_at_mut(opposite * stride);
        before[y * stride..(y + 1) * stride].swap_with_slice(&mut after[..stride]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_rows_are_reversed_without_channel_swapping() {
        let mut pixels = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let original = pixels;
        flip_rows(&mut pixels, 1, 3);
        assert_eq!(pixels, [9, 10, 11, 12, 5, 6, 7, 8, 1, 2, 3, 4]);
        flip_rows(&mut pixels, 1, 3);
        assert_eq!(pixels, original);
    }
}
