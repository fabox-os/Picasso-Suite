//! The EQ and Dynamics windows of a sound track, opened from the Audio page's mixer, the
//! Effects > Audio FX menu and the Inspector.

use egui::{pos2, Color32, Context, Rect, Sense, Stroke, Ui};
use picasso_core::{
    AudioEffect, AudioEffectGroup, AudioEffectKind, Command, TrackFx, TrackId, TrackKind,
    EQ_RANGE_DB, MAX_CHAIN,
};
#[cfg(not(target_arch = "wasm32"))]
use std::io::{Read, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

use crate::app::StudioApp;

/// A saved preset restores the entire track's EQ, dynamics, effects and ordering.
#[derive(Default)]
pub(crate) struct AudioPresetPanel {
    #[cfg(not(target_arch = "wasm32"))]
    name: String,
    #[cfg(not(target_arch = "wasm32"))]
    names: Option<Vec<String>>,
    #[cfg(not(target_arch = "wasm32"))]
    status: String,
}

#[cfg(not(target_arch = "wasm32"))]
fn audio_preset_dir() -> Option<PathBuf> {
    crate::project_manager::data_dir().map(|d| d.join("presets").join("audio"))
}

#[cfg(not(target_arch = "wasm32"))]
fn preset_path(dir: &Path, name: &str) -> Option<PathBuf> {
    Some(dir.join(crate::effect_presets::file_name_with(name, "json")?))
}

#[cfg(not(target_arch = "wasm32"))]
const MAX_PRESET_SIZE: u64 = 65_536;

#[cfg(not(target_arch = "wasm32"))]
fn list_audio_presets(dir: &Path) -> Vec<String> {
    let mut list = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.take(1024).flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_file() {
                continue;
            }
            let name = entry.file_name();
            let Some(stem) = name.to_str().and_then(|v| v.strip_suffix(".json")) else {
                continue;
            };
            if preset_path(dir, stem).is_some_and(|p| p == entry.path()) {
                list.push(stem.to_owned());
            }
        }
    }
    list.sort();
    list.truncate(500);
    list
}

#[cfg(not(target_arch = "wasm32"))]
fn save_audio_preset(dir: &Path, name: &str, fx: &TrackFx) -> Result<(), String> {
    let path = preset_path(dir, name).ok_or("Enter a valid preset name.")?;
    let data = serde_json::to_vec_pretty(&fx.clone().sanitized()).map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_PRESET_SIZE {
        return Err("The preset is too large.".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // Never replace a preset without explicit approval. A fresh name is required.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "A preset with that name already exists. Choose another name.".into()
            } else {
                e.to_string()
            }
        })?;
    if let Err(e) = file.write_all(&data).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(e.to_string());
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn load_audio_preset(dir: &Path, name: &str) -> Result<TrackFx, String> {
    let path = preset_path(dir, name).ok_or("Invalid preset name.")?;
    let meta = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_PRESET_SIZE {
        return Err("Invalid or oversized preset file.".into());
    }
    let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_PRESET_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_PRESET_SIZE {
        return Err("The preset is too large.".into());
    }
    let fx: TrackFx = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok(fx.sanitized())
}

impl AudioPresetPanel {
    #[cfg(not(target_arch = "wasm32"))]
    fn show(&mut self, ui: &mut Ui, fx: &mut TrackFx) -> bool {
        let Some(dir) = audio_preset_dir() else {
            ui.weak("Audio FX presets need the desktop app.");
            return false;
        };
        let mut loaded_preset = false;
        ui.collapsing("Track FX presets", |ui| {
            let names = self.names.get_or_insert_with(|| list_audio_presets(&dir));
            ui.horizontal(|ui| {
                ui.menu_button("Load preset", |ui| {
                    if names.is_empty() { ui.weak("No saved presets yet"); }
                    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                        for name in names.iter() {
                            if ui.button(name).clicked() {
                                match load_audio_preset(&dir, name) {
                                    Ok(loaded) => { *fx = loaded; loaded_preset = true; self.status = format!("Loaded {name}"); }
                                    Err(e) => self.status = format!("Cannot load: {e}"),
                                }
                                ui.close();
                            }
                        }
                    });
                });
                if ui.button("Refresh").clicked() { *names = list_audio_presets(&dir); }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.name).hint_text("New preset name").desired_width(160.0).char_limit(100));
                if ui.button("Save current").clicked() {
                    match save_audio_preset(&dir, &self.name, fx) {
                        Ok(()) => {
                            self.status = format!("Saved {}", self.name.trim());
                            self.name.clear();
                            *names = list_audio_presets(&dir);
                        }
                        Err(e) => self.status = e,
                    }
                }
            });
            ui.weak("Includes EQ, dynamics, effect chain and automation. Loading replaces the current track's effects (Undo to restore). Existing presets are not overwritten.");
            if !self.status.is_empty() { ui.label(&self.status); }
        });
        loaded_preset
    }

    #[cfg(target_arch = "wasm32")]
    fn show(&mut self, ui: &mut Ui, _fx: &mut TrackFx) -> bool {
        ui.weak("Audio FX presets need the desktop app.");
        false
    }
}

/// Which of the three the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FxTab {
    Eq,
    Dynamics,
    /// The sound effects: reverb, echo, voice changers...
    Effects,
}

/// The frequencies on the EQ graph, log spaced.
const LOW_HZ: f32 = 20.0;
const HIGH_HZ: f32 = 20_000.0;

/// Draws the EQ's curve in `rect` (20 Hz to 20 kHz across, +-20 dB up and down).
pub(crate) fn draw_eq_curve(
    painter: &egui::Painter,
    rect: Rect,
    eq: &picasso_core::Equalizer,
    color: Color32,
) {
    let points: Vec<egui::Pos2> = (0..=80)
        .map(|i| {
            let t = i as f32 / 80.0;
            let hz = LOW_HZ * (HIGH_HZ / LOW_HZ).powf(t);
            let db = picasso_audio::dsp::eq_response_db(eq, hz).clamp(-EQ_RANGE_DB, EQ_RANGE_DB);
            pos2(
                rect.left() + rect.width() * t,
                rect.center().y - db / EQ_RANGE_DB * rect.height() / 2.0,
            )
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.5, color)));
}

impl StudioApp {
    /// Opens the window for the track of the clip being worked on, or the first sound track.
    pub(crate) fn open_track_fx(&mut self, tab: FxTab) {
        let project = self.project();
        let from_clip = self
            .target_clip()
            .and_then(|id| project.clip(id))
            .filter(|(t, _)| t.kind == TrackKind::Audio)
            .map(|(t, _)| t.id);
        let track = from_clip.or_else(|| {
            project
                .tracks
                .iter()
                .find(|t| t.kind == TrackKind::Audio)
                .map(|t| t.id)
        });
        match track {
            Some(t) => self.extra.track_fx = Some((t, tab)),
            None => self.fail("there is no sound track"),
        }
    }

    pub(crate) fn track_fx_window(&mut self, ctx: &Context) {
        let Some((track, mut tab)) = self.extra.track_fx else {
            return;
        };
        let Some((name, mut fx)) = self
            .project()
            .track(track)
            .map(|t| (t.name.clone(), t.fx.clone()))
        else {
            self.extra.track_fx = None;
            return;
        };
        let before = fx.clone();
        let mut open = true;
        let mut loaded_preset = false;
        let play_sample = picasso_audio::frames_to_samples(self.project(), self.playhead);
        let mut key_edit = false;
        egui::Window::new(format!("{name} - Audio FX"))
            .id(egui::Id::new("track_fx_window"))
            .open(&mut open)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut tab, FxTab::Eq, "EQ");
                    ui.selectable_value(&mut tab, FxTab::Dynamics, "Dynamics");
                    ui.selectable_value(&mut tab, FxTab::Effects, "Effects");
                });
                ui.separator();
                loaded_preset = self.extra.audio_fx_presets.show(ui, &mut fx);
                ui.separator();
                match tab {
                    FxTab::Eq => eq_controls(ui, &mut fx),
                    FxTab::Dynamics => dynamics_controls(ui, &mut fx),
                    FxTab::Effects => {
                        key_edit = chain_controls(ui, &mut fx, play_sample);
                    }
                }
            });
        if fx != before {
            if loaded_preset || key_edit {
                self.run(Command::SetTrackFx { track, fx });
            } else {
                self.run_gesture(ctx, Command::SetTrackFx { track, fx });
            }
        }
        self.extra.track_fx = open.then_some((track, tab));
        if !open {
            self.extra.audio_fx_presets = AudioPresetPanel::default();
        }
    }

    /// The effects of track `track`, for the strip's curve.
    pub(crate) fn track_fx_of(&self, track: TrackId) -> TrackFx {
        self.project()
            .track(track)
            .map(|t| t.fx.clone())
            .unwrap_or_default()
    }

    /// Adds sound effect `kind` to the track of the clip being worked on (or the first sound
    /// track) and opens its Effects list.
    pub(crate) fn add_audio_effect(&mut self, kind: AudioEffectKind) {
        self.open_track_fx(FxTab::Effects);
        let Some((track, _)) = self.extra.track_fx else {
            return;
        };
        let mut fx = self.track_fx_of(track);
        if fx.chain.len() >= MAX_CHAIN {
            self.fail(format!("a track has at most {MAX_CHAIN} sound effects"));
            return;
        }
        fx.chain.push(AudioEffect::new(kind));
        if self.run(Command::SetTrackFx { track, fx }).is_some() {
            self.info(format!("Added {} to the track", kind.label()));
        }
    }
}

/// The sound effects of the track: each with its switch, its knobs and buttons to move or remove
/// it, and a menu to add another.
pub(crate) fn chain_controls(ui: &mut Ui, fx: &mut TrackFx, play_sample: u64) -> bool {
    let mut key_edit = false;
    let tail = fx.natural_tail_seconds();
    ui.add_enabled_ui(tail > 0.0 || fx.ring_out, |ui| {
        ui.checkbox(
            &mut fx.ring_out,
            "Ring out after last clip (extend timeline)",
        );
    });
    if fx.ring_out && tail > 0.0 {
        ui.weak(format!(
            "Up to {tail:.2} s of FX decay; explicit In/Out still trims output."
        ));
    } else if tail > 0.0 {
        ui.weak(
            "Audio FX decay is clipped at the existing timeline end unless ring-out is enabled.",
        );
    }
    ui.separator();
    if fx.chain.is_empty() {
        ui.weak("No sound effects yet. Add one below, or from Effects > Audio FX.");
    }
    let count = fx.chain.len();
    ui.weak(format!(
        "Keyframes at {:.3} s · ◇ add / ◆ remove at playhead; keyed knobs interpolate linearly.",
        play_sample as f64 / f64::from(picasso_audio::SAMPLE_RATE)
    ));
    let mut remove = None;
    let mut swap = None;
    egui::ScrollArea::vertical()
        .max_height(360.0)
        .show(ui, |ui| {
            for i in 0..count {
                let mut effect = fx.chain[i];
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut effect.enabled, "");
                        ui.label(egui::RichText::new(effect.kind.label()).strong());
                        ui.weak(effect.kind.group().label());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Remove").clicked() {
                                remove = Some(i);
                            }
                            if ui
                                .add_enabled(i + 1 < count, egui::Button::new("Down").small())
                                .clicked()
                            {
                                swap = Some((i, i + 1));
                            }
                            if ui
                                .add_enabled(i > 0, egui::Button::new("Up").small())
                                .clicked()
                            {
                                swap = Some((i - 1, i));
                            }
                            if ui.small_button("Reset").clicked() {
                                effect = AudioEffect { enabled: effect.enabled, ..AudioEffect::new(effect.kind) };
                                fx.clear_effect_keys(i);
                                key_edit = true;
                            }
                        });
                    });
                    ui.add_enabled_ui(effect.enabled, |ui| {
                        for (knob, spec) in effect.kind.params().iter().enumerate() {
                            ui.push_id(knob, |ui| {
                                let lane = fx.lane(i, knob);
                                let keyed = lane.is_some();
                                let key_here = lane.is_some_and(|lane| lane.keys.binary_search_by_key(&play_sample, |k| k.sample).is_ok());
                                let mut value = lane.and_then(|lane| lane.value_at(play_sample)).unwrap_or(effect.params[knob]);
                                ui.horizontal(|ui| {
                                    if ui.add(egui::Slider::new(&mut value, spec.min..=spec.max).logarithmic(spec.log).text(spec.label).suffix(spec.unit)).changed() {
                                        if keyed { let _ = fx.set_effect_key(i, knob, play_sample, value); }
                                        else { effect.params[knob] = value; }
                                    }
                                    let can_add = key_here || fx.lane(i,knob).is_none_or(|lane| lane.keys.len() < picasso_core::MAX_AUDIO_FX_KEYS);
                                    if ui.add_enabled(can_add, egui::Button::new(if key_here { "◆" } else { "◇" }).small()).on_hover_text(if key_here { "Remove keyframe at playhead" } else { "Add keyframe at playhead" }).clicked() {
                                        if key_here { fx.remove_effect_key(i,knob,play_sample); }
                                        else { let _ = fx.set_effect_key(i,knob,play_sample,value); }
                                        key_edit = true;
                                    }
                                    if keyed && ui.small_button("Clear").on_hover_text("Remove all keyframes for this knob (Undo to restore)").clicked() {
                                        fx.clear_effect_lane(i,knob);
                                        effect.params[knob] = value;
                                        key_edit = true;
                                    }
                                });
                            });
                        }
                    });
                    ui.separator();
                });
                fx.chain[i] = effect;
            }
        });
    if let Some(i) = remove {
        fx.remove_effect(i);
        key_edit = true;
    } else if let Some((a, b)) = swap {
        fx.swap_effects(a, b);
        key_edit = true;
    }
    ui.add_enabled_ui(fx.chain.len() < MAX_CHAIN, |ui| {
        ui.menu_button("Add sound effect", |ui| {
            for group in AudioEffectGroup::ALL {
                ui.menu_button(group.label(), |ui| {
                    for kind in AudioEffectKind::ALL.iter().filter(|k| k.group() == group) {
                        if ui.button(kind.label()).clicked() {
                            fx.chain.push(AudioEffect::new(*kind));
                            ui.close();
                        }
                    }
                });
            }
        });
    });
    key_edit
}

pub(crate) fn eq_controls(ui: &mut Ui, fx: &mut TrackFx) {
    let eq = &mut fx.eq;
    ui.checkbox(&mut eq.enabled, "EQ on");
    let (rect, _) = ui.allocate_exact_size(egui::vec2(340.0, 120.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, Color32::from_rgb(20, 20, 23));
    for db in [-12.0f32, 0.0, 12.0] {
        let y = rect.center().y - db / EQ_RANGE_DB * rect.height() / 2.0;
        painter.line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(1.0, Color32::from_gray(if db == 0.0 { 70 } else { 45 })),
        );
    }
    for hz in [100.0f32, 1000.0, 10_000.0] {
        let x = rect.left() + rect.width() * (hz / LOW_HZ).ln() / (HIGH_HZ / LOW_HZ).ln();
        painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(1.0, Color32::from_gray(45)),
        );
        crate::i18n::paint_text(
            &painter,
            pos2(x + 3.0, rect.bottom() - 3.0),
            egui::Align2::LEFT_BOTTOM,
            if hz >= 1000.0 {
                format!("{}k", hz / 1000.0)
            } else {
                format!("{hz}")
            },
            egui::FontId::proportional(10.0),
            Color32::from_gray(110),
        );
    }
    draw_eq_curve(
        &painter,
        rect,
        eq,
        if eq.enabled {
            Color32::from_rgb(90, 200, 120)
        } else {
            Color32::from_gray(90)
        },
    );
    ui.add_enabled_ui(eq.enabled, |ui| {
        egui::Grid::new("eq_bands").num_columns(3).show(ui, |ui| {
            ui.strong("Low");
            ui.add(
                egui::Slider::new(&mut eq.low_freq, 20.0..=1000.0)
                    .logarithmic(true)
                    .suffix(" Hz"),
            );
            ui.add(egui::Slider::new(&mut eq.low_gain, -EQ_RANGE_DB..=EQ_RANGE_DB).suffix(" dB"));
            ui.end_row();
            ui.strong("Mid");
            ui.add(
                egui::Slider::new(&mut eq.mid_freq, 100.0..=10_000.0)
                    .logarithmic(true)
                    .suffix(" Hz"),
            );
            ui.add(egui::Slider::new(&mut eq.mid_gain, -EQ_RANGE_DB..=EQ_RANGE_DB).suffix(" dB"));
            ui.end_row();
            ui.label("");
            ui.add(egui::Slider::new(&mut eq.mid_q, 0.3..=8.0).text("Q"));
            ui.label("");
            ui.end_row();
            ui.strong("High");
            ui.add(
                egui::Slider::new(&mut eq.high_freq, 1000.0..=20_000.0)
                    .logarithmic(true)
                    .suffix(" Hz"),
            );
            ui.add(egui::Slider::new(&mut eq.high_gain, -EQ_RANGE_DB..=EQ_RANGE_DB).suffix(" dB"));
            ui.end_row();
        });
        if ui.button("Flat").clicked() {
            *eq = picasso_core::Equalizer {
                enabled: true,
                ..Default::default()
            };
        }
    });
}

pub(crate) fn dynamics_controls(ui: &mut Ui, fx: &mut TrackFx) {
    let c = &mut fx.dynamics;
    ui.checkbox(&mut c.enabled, "Compressor on");
    // The transfer curve: input level across, output level up, -60 to 0 dB.
    let (rect, _) = ui.allocate_exact_size(egui::vec2(160.0, 160.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, Color32::from_rgb(20, 20, 23));
    let at = |db_in: f32, db_out: f32| {
        pos2(
            rect.left() + (db_in + 60.0) / 60.0 * rect.width(),
            rect.bottom() - (db_out + 60.0) / 60.0 * rect.height(),
        )
    };
    painter.line_segment(
        [at(-60.0, -60.0), at(0.0, 0.0)],
        Stroke::new(1.0, Color32::from_gray(55)),
    );
    let curve: Vec<egui::Pos2> = (0..=60)
        .map(|i| {
            let x = -60.0 + i as f32;
            let y = if c.enabled {
                x + c.reduction_db(x) + c.makeup
            } else {
                x
            };
            at(x, y.clamp(-60.0, 0.0))
        })
        .collect();
    painter.add(egui::Shape::line(
        curve,
        Stroke::new(
            1.5,
            if c.enabled {
                Color32::from_rgb(230, 170, 60)
            } else {
                Color32::from_gray(90)
            },
        ),
    ));
    ui.add_enabled_ui(c.enabled, |ui| {
        ui.add(
            egui::Slider::new(&mut c.threshold, -60.0..=0.0)
                .text("Threshold")
                .suffix(" dB"),
        );
        ui.add(
            egui::Slider::new(&mut c.ratio, 1.0..=20.0)
                .text("Ratio")
                .suffix(":1"),
        );
        ui.add(
            egui::Slider::new(&mut c.attack_ms, 0.1..=200.0)
                .logarithmic(true)
                .text("Attack")
                .suffix(" ms"),
        );
        ui.add(
            egui::Slider::new(&mut c.release_ms, 5.0..=2000.0)
                .logarithmic(true)
                .text("Release")
                .suffix(" ms"),
        );
        ui.add(
            egui::Slider::new(&mut c.makeup, 0.0..=24.0)
                .text("Make Up")
                .suffix(" dB"),
        );
    });
}

#[cfg(test)]
mod preset_tests {
    use super::*;

    #[test]
    fn audio_fx_presets_keep_chain_eq_and_dynamics_without_overwriting() {
        let dir =
            std::env::temp_dir().join(format!("picasso-audio-preset-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut fx = TrackFx::default();
        fx.eq.enabled = true;
        fx.eq.mid_gain = 4.0;
        fx.dynamics.enabled = true;
        fx.dynamics.threshold = -16.0;
        fx.chain.push(AudioEffect::new(AudioEffectKind::ALL[0]));
        fx.chain.push(AudioEffect {
            enabled: false,
            ..AudioEffect::new(AudioEffectKind::ALL[1])
        });
        assert!(save_audio_preset(&dir, "Dialogue Mix", &fx).is_ok());
        assert_eq!(list_audio_presets(&dir), ["Dialogue-Mix"]);
        assert_eq!(load_audio_preset(&dir, "Dialogue-Mix").unwrap(), fx);
        assert!(save_audio_preset(&dir, "Dialogue Mix", &TrackFx::default()).is_err());
        assert_eq!(load_audio_preset(&dir, "Dialogue-Mix").unwrap(), fx);
        assert!(save_audio_preset(&dir, "..", &fx).is_err());
        std::fs::write(dir.join("Invalid.json"), "not json").unwrap();
        assert!(load_audio_preset(&dir, "Invalid").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
