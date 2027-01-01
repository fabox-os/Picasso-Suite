//! Beat-synchronised and editable picture/title looks, plus access to real saved effect stacks.
use crate::app::StudioApp;
use egui::Context;
use picasso_core::{BeatLookKind, Command, MediaSource, Outcome, TitleLook, TitleText};

pub(crate) struct LooksPanel {
    kind: BeatLookKind,
    strength: f32,
    title: String,
    name: String,
    template: usize,
}
impl Default for LooksPanel {
    fn default() -> Self {
        Self {
            kind: BeatLookKind::Punch,
            strength: 0.6,
            title: "Your title".into(),
            name: "My look".into(),
            template: 0,
        }
    }
}

impl StudioApp {
    pub(crate) fn open_looks(&mut self) {
        self.extra.looks_panel = Some(LooksPanel::default());
    }
    pub(crate) fn apply_beat_look(&mut self, kind: BeatLookKind, strength: f32) {
        let Some(clip) = self.target_clip() else {
            self.fail("Select a picture clip first");
            return;
        };
        let beats = crate::beat_markers::analysed_beat_frames(self.project());
        if self
            .run(Command::ApplyBeatLook {
                clip,
                kind,
                beats,
                strength,
            })
            .is_some()
        {
            self.info("Applied editable beat animation; Undo removes the entire look");
        }
    }
    pub(crate) fn picture_title_template(&mut self, template: usize, text: String) {
        let Some(id) = self.target_clip() else {
            self.fail("Select a picture clip first");
            return;
        };
        let Some((track, clip)) = self.project().clip(id) else {
            return;
        };
        if track.kind != picasso_core::TrackKind::Video || clip.locked || track.locked {
            self.fail("Select an unlocked video clip");
            return;
        }
        let (look, style, name) = match template {
            1 => (2, TitleLook::Neon, "Neon callout"),
            2 => (4, TitleLook::LowerThird, "Warm lower third"),
            _ => (0, TitleLook::Plain, "Cinematic intro"),
        };
        let mut effects = clip.effects.clone();
        effects.extend(picasso_core::effect_looks::LOOKS[look].effect_list());
        if effects.len() > picasso_core::MAX_EFFECTS {
            self.fail("The selected clip cannot hold another complete look");
            return;
        }
        let start = clip.start;
        let duration = clip.duration.min(self.project().fps.nominal().max(1) * 5);
        let title = TitleText {
            text,
            bold: true,
            style: picasso_core::TextStyle {
                look: style,
                animation: picasso_core::TitleAnimation::Fade,
                animation_ms: 250,
                ..Default::default()
            },
            ..Default::default()
        };
        let result = self.session.dispatch_all_then(
            vec![
                Command::SetEffects { clip: id, effects },
                Command::AddMedia {
                    name: name.into(),
                    source: MediaSource::Title(title),
                    length: None,
                    default_duration: duration,
                },
            ],
            |outcomes| match outcomes.get(1) {
                Some(Outcome::Media(media)) => vec![Command::PlaceOnTop {
                    media: *media,
                    start,
                    with_sound: false,
                }],
                _ => vec![],
            },
        );
        match result {
            Ok(_) => self.info("Picture look and editable title added as one undo step"),
            Err(e) => self.fail(e),
        }
    }
    pub(crate) fn looks_window(&mut self, ctx: &Context) {
        let Some(mut panel) = self.extra.looks_panel.take() else {
            return;
        };
        let mut open = true;
        let mut apply = false;
        let mut template = false;
        #[cfg(not(target_arch = "wasm32"))]
        let mut save = false;
        #[cfg(not(target_arch = "wasm32"))]
        let mut load = None;
        let clip = self.target_clip().and_then(|id| {
            self.project()
                .clip(id)
                .map(|(_, c)| (id, c.name.clone(), c.effects.clone()))
        });
        let beat_count = crate::beat_markers::analysed_beat_frames(self.project()).len();
        egui::Window::new("Looks • Beat / Custom / Title")
            .id(egui::Id::new("beat_looks_panel"))
            .open(&mut open)
            .default_width(420.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(
                    clip.as_ref()
                        .map_or_else(|| "No picture selected".into(), |(_, name, _)| name.clone()),
                );
                ui.separator();
                ui.heading("Beat-driven look");
                ui.weak(format!(
                    "{beat_count} analysed timeline markers. Existing animation is protected."
                ));
                egui::ComboBox::from_id_salt("beat_look")
                    .selected_text(panel.kind.label())
                    .show_ui(ui, |ui| {
                        for kind in BeatLookKind::ALL {
                            ui.selectable_value(&mut panel.kind, kind, kind.label());
                        }
                    });
                ui.add(egui::Slider::new(&mut panel.strength, 0.02..=1.0).text("Strength"));
                apply = ui
                    .add_enabled(
                        clip.is_some() && beat_count > 0,
                        egui::Button::new("Apply to selected clip"),
                    )
                    .clicked();
                if beat_count == 0 && ui.button("Analyse audio beats").clicked() {
                    self.mark_beats();
                }
                ui.separator();
                ui.heading("Picture + editable title");
                egui::ComboBox::from_id_salt("picture_title_look")
                    .selected_text(
                        ["Cinematic intro", "Neon callout", "Warm lower third"]
                            [panel.template.min(2)],
                    )
                    .show_ui(ui, |ui| {
                        for (i, name) in ["Cinematic intro", "Neon callout", "Warm lower third"]
                            .into_iter()
                            .enumerate()
                        {
                            ui.selectable_value(&mut panel.template, i, name);
                        }
                    });
                ui.text_edit_singleline(&mut panel.title);
                template = ui
                    .add_enabled(
                        clip.is_some() && !panel.title.trim().is_empty(),
                        egui::Button::new("Add picture and title"),
                    )
                    .clicked();
                #[cfg(not(target_arch = "wasm32"))]
                {
                    ui.separator();
                    ui.heading("My looks");
                    ui.weak(
                        "Save the selected clip's native effect stack; apply it to another clip.",
                    );
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut panel.name);
                        save = ui
                            .add_enabled(
                                clip.as_ref().is_some_and(|(_, _, fx)| !fx.is_empty()),
                                egui::Button::new("Save new"),
                            )
                            .clicked();
                    });
                    egui::ScrollArea::vertical()
                        .max_height(140.0)
                        .show(ui, |ui| {
                            for name in crate::effect_presets::list_presets() {
                                if ui
                                    .add_enabled(clip.is_some(), egui::Button::new(&name))
                                    .clicked()
                                {
                                    load = Some(name);
                                }
                            }
                        });
                }
            });
        if apply {
            self.apply_beat_look(panel.kind, panel.strength);
        }
        if template {
            self.picture_title_template(panel.template, panel.title.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if save {
                if let Some((_, _, effects)) = &clip {
                    let path = crate::effect_presets::preset_dir().and_then(|d| {
                        crate::effect_presets::file_name_with(&panel.name, "json")
                            .map(|name| d.join(name))
                    });
                    if path.as_ref().is_none_or(|p| p.exists()) {
                        self.fail(
                            "Choose a valid new look name; existing looks are not overwritten",
                        );
                    } else if crate::effect_presets::save_preset(&panel.name, effects) {
                        self.info("Saved custom look");
                    } else {
                        self.fail("Could not save look");
                    }
                }
            }
            if let Some(name) = load {
                if let (Some((id, _, _)), Some(preset)) =
                    (clip, crate::effect_presets::load_preset(&name))
                {
                    if self
                        .run(Command::SetEffects {
                            clip: id,
                            effects: preset.effects,
                        })
                        .is_some()
                    {
                        self.info(format!("Applied {name}"));
                    }
                }
            }
        }
        if open {
            self.extra.looks_panel = Some(panel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::TrackKind;
    #[test]
    fn editable_beat_look_changes_actual_frame_and_title_template_undoes() {
        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        let Some(Outcome::Media(media)) = app.run(Command::AddMedia {
            name: "Test gradient".into(),
            source: MediaSource::Gradient {
                from: [0, 0, 20],
                to: [120, 30, 0],
            },
            length: None,
            default_duration: 72,
        }) else {
            panic!("media")
        };
        let track = app
            .project()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Video)
            .unwrap()
            .id;
        let Some(Outcome::Clip(id)) = app.run(Command::AddClip {
            track,
            media,
            start: 0,
            duration: Some(72),
            with_sound: false,
        }) else {
            panic!("clip")
        };
        app.select_only(id);
        for (frame, name, color) in [
            (12, "Bar 1", 3),
            (24, "Bar 1 · Beat 2", 0),
            (36, "Bar 1 · Beat 3", 0),
        ] {
            app.run(Command::SetMarker {
                frame,
                name: name.into(),
                color,
            });
        }
        let before = picasso_render::render_frame(app.project(), &app.cache, 12, 120, 68).unwrap();
        app.apply_beat_look(BeatLookKind::Flash, 0.5);
        let after = picasso_render::render_frame(app.project(), &app.cache, 12, 120, 68).unwrap();
        assert_ne!(before.rgba, after.rgba);
        assert!(app.session.undo());
        assert_eq!(
            before.rgba,
            picasso_render::render_frame(app.project(), &app.cache, 12, 120, 68)
                .unwrap()
                .rgba
        );
        let before = app.project().clone();
        app.picture_title_template(1, "Actual editable title".into());
        assert!(app.project().media.iter().any(|m|matches!(&m.source,MediaSource::Title(t) if t.text=="Actual editable title" && t.style.look==TitleLook::Neon)));
        assert!(!app.project().clip(id).unwrap().1.effects.is_empty());
        assert!(app.session.undo());
        assert_eq!(app.project(), &before);
    }
}
