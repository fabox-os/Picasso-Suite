//! The clip Inspector's native OpenFX stack. User-selected libraries execute in disposable
//! processes; nothing in a loaded project can authorize a plugin binary or name its path.

use crate::app::StudioApp;
use egui::{Context, Ui};
use picasso_core::{ClipId, TrackKind};

#[cfg(not(target_arch = "wasm32"))]
use picasso_core::{
    project::{OpenFxAuxiliary, OpenFxEffect, MAX_OPENFX_EFFECTS},
    Command,
};
#[cfg(not(target_arch = "wasm32"))]
use picasso_ofx::cpu::{EffectDescription, ParameterKind};
#[cfg(not(target_arch = "wasm32"))]
use picasso_render::openfx::OpenFxInspection;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};

#[cfg(not(target_arch = "wasm32"))]
type Pending = Arc<Mutex<Option<Result<Option<OpenFxInspection>, String>>>>;

#[cfg(not(target_arch = "wasm32"))]
fn start_inspection(ctx: Context) -> Pending {
    let pending = Pending::default();
    let done = pending.clone();
    std::thread::spawn(move || {
        let result = pollster::block_on(async {
            let mut dialog = rfd::AsyncFileDialog::new()
                .set_title("Choose a trusted native OpenFX binary")
                .add_filter("OpenFX binary", &["ofx"]);
            // Standard roots are a convenience only. The dialog does not load any of them.
            if let Some(root) = picasso_ofx::standard_roots()
                .into_iter()
                .find(|p| p.is_dir())
            {
                dialog = dialog.set_directory(root);
            }
            let Some(chosen) = dialog.pick_file().await else {
                return Ok(None);
            };
            let executable = std::env::current_exe().map_err(|e| e.to_string())?;
            OpenFxInspection::inspect(&executable, chosen.path()).map(Some)
        });
        if let Ok(mut slot) = done.lock() {
            *slot = Some(result);
        }
        ctx.request_repaint();
    });
    pending
}

/// Keep plugin-provided labels legible without letting control characters reshape the Inspector.
#[cfg(not(target_arch = "wasm32"))]
fn plain_label(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(180)
        .collect()
}

impl StudioApp {
    pub(crate) fn openfx_controls(&mut self, ui: &mut Ui, ctx: &Context, clip: ClipId) {
        let Some((track, data)) = self.project().clip(clip) else {
            return;
        };
        if track.kind != TrackKind::Video {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            ui.label("OpenFX: native desktop only; filters cannot render here");
            if !data.ofx_effects.is_empty() {
                ui.weak("The native filter settings remain saved with this clip.");
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let local = self
                .playhead
                .saturating_sub(data.start)
                .min(data.duration.saturating_sub(1)) as i64;
            let mut effects = data.ofx_effects.clone();
            let before = effects.clone();
            // Key the pending selection to the open project's epoch; changing projects never
            // grants a library chosen for a different project.
            let pending_id = egui::Id::new(("openfx_inspection", self.epoch));
            let mut pending = ctx.data(|d| d.get_temp::<Pending>(pending_id));
            if let Some(job) = &pending {
                let ready = job.lock().ok().and_then(|mut slot| slot.take());
                if let Some(result) = ready {
                    pending = None;
                    ctx.data_mut(|d| {
                        d.remove::<Pending>(pending_id);
                    });
                    match result {
                        Ok(Some(inspection)) => {
                            let warning = inspection.warnings.first().map(|w| plain_label(w));
                            match self.cache.openfx().register(inspection) {
                                Ok(count) => {
                                    self.media_generation = self.media_generation.wrapping_add(1);
                                    self.info(match warning {
                                        Some(w) => {
                                            format!("Approved {count} OpenFX filter(s); {w}")
                                        }
                                        None => format!(
                                            "Approved {count} OpenFX filter(s) for this project"
                                        ),
                                    });
                                }
                                Err(error) => self.fail(error),
                            }
                        }
                        Ok(None) => {}
                        Err(error) => self.fail(error),
                    }
                }
            }
            let mut structural = false;
            let mut move_up = None;
            let mut remove = None;
            let mut add = None;
            ui.separator();
            egui::CollapsingHeader::new("OpenFX · CPU Effects")
                .id_salt(("clip_openfx", clip.0))
                .default_open(!effects.is_empty())
                .show(ui, |ui| {
                    ui.weak("Native plugins run with your permissions in an isolated process, not a sandbox. Only choose libraries you trust. Approvals apply to this project session only.");
                    if pending.is_some() {
                        ui.horizontal(|ui| { ui.spinner(); ui.label("Waiting for selection or inspecting supported filters…"); });
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    } else if ui.button("Choose trusted OpenFX binary…").clicked() {
                        let job = start_inspection(ctx.clone());
                        ctx.data_mut(|d| d.insert_temp(pending_id, job));
                    }
                    ui.weak("CPU Filter or General effect; one named still-image auxiliary input where declared, and bounded previous/next Source access. Supports 8-bit, 16-bit integer and 32-bit float inside the worker. The timeline boundary is RGBA8 (not HDR). Applied after built-in effects. Use the diamond to animate a parameter on the current clip frame. Numeric values interpolate; switches and choices hold. Unsupported, missing or failed plugins are bypassed only in preview; exports stop with an error.");
                    let descriptions = self.cache.openfx().descriptions();
                    if descriptions.is_empty() {
                        ui.label("No approved CPU effects in this session");
                    } else {
                        ui.add_enabled_ui(effects.len() < MAX_OPENFX_EFFECTS, |ui| {
                            egui::ComboBox::from_id_salt(("add_openfx", clip.0))
                                .selected_text("Add OpenFX filter…")
                                .show_ui(ui, |ui| {
                                    for description in &descriptions {
                                        let text = format!("{} · {} · v{}", plain_label(&description.label), description.context.label(), description.plugin.version_major);
                                        if ui.selectable_label(false, text).on_hover_text(plain_label(&description.plugin.identifier)).clicked() {
                                            add = Some(new_effect(description));
                                        }
                                    }
                                });
                            });
                    }
                    for (index, effect) in effects.iter_mut().enumerate() {
                        ui.push_id(("openfx_effect", clip.0, index), |ui| {
                            ui.separator();
                            let description = self.cache.openfx().description(effect);
                            let label = description.as_ref().map(|p| plain_label(&p.label)).unwrap_or_else(|| plain_label(&effect.identifier));
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut effect.enabled, label).changed() { structural = true; }
                                if ui.add_enabled(index > 0, egui::Button::new("↑").small()).on_hover_text("Move earlier").clicked() {
                                    move_up = Some(index);
                                }
                                if ui.small_button("×").on_hover_text("Remove filter").clicked() {
                                    remove = Some(index);
                                }
                            });
                            if let Some(error) = self.cache.openfx().problem(effect) {
                                ui.colored_label(egui::Color32::from_rgb(241, 161, 88), format!("Bypassed: {}", plain_label(&error)));
                                if description.is_some() && ui.small_button("Retry filter").clicked() {
                                    self.cache.openfx().retry(effect);
                                    self.media_generation = self.media_generation.wrapping_add(1);
                                }
                            }
                            if let Some(description) = description {
                                ui.weak(format!("{} · {} context · {}", plain_label(&description.plugin.identifier), description.context.label(), description.pixel_depth.label()));
                                if description.temporal_access {ui.weak("Temporal Source · one frame before/after per stage");}
                                if let Some(input)=&description.auxiliary_input {
                                    let chosen=effect.auxiliary.as_ref().and_then(|route|self.project().media(route.media)).map(|m|m.name.clone()).unwrap_or_else(||"Disconnected".into());
                                    let images=self.project().media.iter().filter(|m|matches!(m.source,picasso_core::MediaSource::Image{..})).map(|m|(m.id,m.name.clone())).collect::<Vec<_>>();
                                    ui.label(format!("{} · {} still input",plain_label(&input.name),if input.optional{"optional"}else{"required"}));
                                    let before=effect.auxiliary.clone();
                                    egui::ComboBox::from_id_salt("ofx_auxiliary").selected_text(chosen).show_ui(ui,|ui|{
                                        ui.selectable_value(&mut effect.auxiliary,None,"Disconnected");
                                        for (media,name) in images {ui.selectable_value(&mut effect.auxiliary,Some(OpenFxAuxiliary{name:input.name.clone(),media}),name);}
                                    });
                                    if effect.auxiliary!=before {structural=true;self.cache.openfx().retry(effect);}
                                    if effect.auxiliary.as_ref().is_some_and(|a|self.cache.get(a.media).is_none()){ui.colored_label(egui::Color32::from_rgb(241,161,88),"Auxiliary still is offline or unavailable");}
                                } else if effect.auxiliary.is_some() && ui.small_button("Clear incompatible auxiliary routing").clicked(){effect.auxiliary=None;structural=true;self.cache.openfx().retry(effect);}
                                if ui.small_button("Reset parameters").clicked() {
                                    effect.parameters.clear();
                                    effect.animation.clear();
                                    structural = true;
                                    self.cache.openfx().retry(effect);
                                }
                                for parameter in &description.parameters {
                                    ui.push_id(&parameter.name, |ui| {
                                        let hold = matches!(parameter.kind, ParameterKind::Boolean | ParameterKind::Choice);
                                        let animated = effect.animation.contains_key(&parameter.name);
                                        let keyed = effect.animation.get(&parameter.name).is_some_and(|keys| keys.iter().any(|key| key.frame == local));
                                        let mut current = effect.animated_value(&parameter.name, local, hold)
                                            .unwrap_or_else(|| effect.parameters.get(&parameter.name).copied().unwrap_or(parameter.default));
                                        if parameter.kind == ParameterKind::Integer { current = current.round(); }
                                        let mut value = current;
                                        let label = if parameter.label.is_empty() { plain_label(&parameter.name) } else { plain_label(&parameter.label) };
                                        let min = parameter.minimum;
                                        let max = parameter.maximum;
                                        if !min.is_finite() || !max.is_finite() || min > max || !current.is_finite() {
                                            ui.weak(format!("{label}: invalid parameter range"));
                                            return;
                                        }
                                        match parameter.kind {
                                            ParameterKind::Boolean => {
                                                let mut enabled = current != 0.0;
                                                if ui.checkbox(&mut enabled, label).changed() {
                                                    structural = true;
                                                    value = if enabled { 1.0 } else { 0.0 };
                                                }
                                            }
                                            ParameterKind::Choice => {
                                                ui.horizontal(|ui| {
                                                    ui.label(label);
                                                    let name = parameter.choices.get(value as usize).map(|name| plain_label(name)).unwrap_or_else(|| "Unknown choice".into());
                                                    egui::ComboBox::from_id_salt("choice").selected_text(name).show_ui(ui, |ui| {
                                                        for (i, choice) in parameter.choices.iter().enumerate() {
                                                            if ui.selectable_value(&mut value, i as f64, plain_label(choice)).changed() { structural = true; }
                                                        }
                                                    });
                                                });
                                            }
                                            ParameterKind::Double | ParameterKind::Integer => {
                                                let response = ui.horizontal(|ui| {
                                                    ui.label(label);
                                                    let mut drag = egui::DragValue::new(&mut value)
                                                        .range(min..=max).clamp_existing_to_range(false);
                                                    if parameter.kind == ParameterKind::Integer { drag = drag.speed(1.0).fixed_decimals(0); }
                                                    else { drag = drag.speed(0.01).max_decimals(4); }
                                                    ui.add(drag)
                                                }).inner;
                                                if !response.changed() { value = current; }
                                                else if parameter.kind == ParameterKind::Integer { value = value.round(); }
                                            }
                                        }
                                        let key_button = ui.horizontal(|ui| {
                                            let response = ui.small_button(if keyed { "◆" } else { "◇" })
                                                .on_hover_text(if keyed { "Remove key at playhead" } else { "Add key at playhead" });
                                            if let Some(keys) = effect.animation.get(&parameter.name) {
                                                ui.weak(format!("{} key(s) · frame {}", keys.len(), local));
                                            } else {
                                                ui.weak(format!("Keyframe · frame {local}"));
                                            }
                                            response.clicked()
                                        }).inner;
                                        if key_button {
                                            structural = true;
                                            if keyed {
                                                effect.remove_key(&parameter.name, local);
                                                if !effect.animation.contains_key(&parameter.name) {
                                                    effect.parameters.insert(parameter.name.clone(), current);
                                                }
                                            } else if let Err(why) = effect.set_key(&parameter.name, local, value) {
                                                self.fail(why);
                                            }
                                            self.cache.openfx().retry(effect);
                                        } else if value != current {
                                            if animated {
                                                if let Err(why) = effect.set_key(&parameter.name, local, value) { self.fail(why); }
                                            } else {
                                                effect.parameters.insert(parameter.name.clone(), value);
                                            }
                                            self.cache.openfx().retry(effect);
                                        }
                                    });
                                }
                            }
                        });
                    }
                });
            if let Some(index) = remove {
                effects.remove(index);
                structural = true;
            } else if let Some(index) = move_up {
                effects.swap(index, index - 1);
                structural = true;
            } else if let Some(effect) = add {
                effects.push(effect);
                structural = true;
            }
            if effects != before {
                let command = Command::SetOpenFxEffects { clip, effects };
                if structural {
                    self.run(command);
                } else {
                    self.run_gesture(ctx, command);
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn new_effect(description: &EffectDescription) -> OpenFxEffect {
    OpenFxEffect {
        identifier: description.plugin.identifier.clone(),
        version_major: description.plugin.version_major,
        enabled: true,
        parameters: Default::default(),
        animation: Default::default(),
        auxiliary: None,
    }
}
