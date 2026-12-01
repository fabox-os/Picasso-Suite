//! Labeled Edit toolbar and the blade's command-backed click action.
use egui::{Context, Ui};
use picasso_core::{ClipId, Command, Outcome};

use crate::{
    app::StudioApp,
    menu::{self, Act},
};

impl StudioApp {
    fn edit_tool_button(&mut self, ui: &mut Ui, ctx: &Context, label: &str, act: Act, hint: &str) {
        // The frame translator runs after layout. Measure localized labels now,
        // reserving the widest translation so toolbar geometry stays stable when
        // the language changes. The theme installs every language's fallback fonts.
        let shown = crate::i18n::translate_ui(crate::i18n::current(), label).unwrap_or(label);
        let font = egui::TextStyle::Button.resolve(ui.style());
        let widest = crate::i18n::Language::ALL
            .into_iter()
            .map(|language| {
                let text = crate::i18n::translate_ui(language, label).unwrap_or(label);
                ui.painter()
                    .layout_no_wrap(text.to_string(), font.clone(), egui::Color32::WHITE)
                    .size()
                    .x
            })
            .fold(0.0_f32, f32::max);
        let width = widest + 2.0 * ui.spacing().button_padding.x;
        let keys = menu::keys_of(act).join(" / ");
        let tooltip = if keys.is_empty() {
            hint.to_string()
        } else {
            format!("{hint}\n{keys}")
        };
        if ui
            .add_enabled(
                self.act_enabled(act),
                egui::Button::new(shown)
                    .selected(self.act_checked(act).unwrap_or(false))
                    .min_size(egui::vec2(width, 0.0)),
            )
            .on_hover_text(tooltip)
            .clicked()
        {
            self.do_act(ctx, act);
        }
    }

    pub(crate) fn edit_tools(&mut self, ui: &mut Ui, ctx: &Context) {
        // Keep the tools reachable when the media pool is widened or the window is small.
        egui::ScrollArea::horizontal()
            .id_salt("edit_labeled_tools")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding = egui::vec2(9.0, 6.0);
                    self.edit_tool_button(
                        ui,
                        ctx,
                        "Select",
                        Act::SelectionMode,
                        "Select and move clips; drag edges to trim",
                    );
                    self.edit_tool_button(
                        ui,
                        ctx,
                        "Trim",
                        Act::TrimMode,
                        "Drag a clip to slip it; drag an edge to ripple trim",
                    );
                    self.edit_tool_button(
                        ui,
                        ctx,
                        "Blade",
                        Act::BladeMode,
                        "Click a clip to cut at the pointer; linked clips are cut together",
                    );
                    ui.separator();
                    self.edit_tool_button(
                        ui,
                        ctx,
                        "Split",
                        Act::SplitClip,
                        "Split at the playhead",
                    );
                    self.edit_tool_button(ui, ctx, "Undo", Act::Undo, "Undo the last edit");
                    self.edit_tool_button(ui, ctx, "Redo", Act::Redo, "Redo the last edit");
                    ui.separator();
                    for (label, hint) in [
                        ("Insert", "Insert clip (F9)"),
                        ("Overwrite", "Overwrite clip (F10)"),
                        ("Replace", "Replace clip (F11)"),
                    ] {
                        if ui.button(label).on_hover_text(hint).clicked() {
                            match label {
                                "Insert" => self.insert_edit(),
                                "Overwrite" => self.overwrite_edit(),
                                _ => self.replace_edit(),
                            }
                        }
                    }
                    ui.separator();
                    self.edit_tool_button(
                        ui,
                        ctx,
                        "Snap",
                        Act::ToggleSnap,
                        "Snap edits to nearby clip edges and the playhead",
                    );
                    self.edit_tool_button(
                        ui,
                        ctx,
                        "Linked",
                        Act::ToggleLinkedSelection,
                        "Select linked clips together",
                    );
                    self.edit_tool_button(
                        ui,
                        ctx,
                        "Lock",
                        Act::PositionLock,
                        "Prevent timeline moves and trims",
                    );
                    self.edit_tool_button(
                        ui,
                        ctx,
                        "Marker",
                        Act::AddMarker,
                        "Add a marker at the playhead",
                    );
                    ui.separator();
                    if ui
                        .button("Fit")
                        .on_hover_text("Fit the whole timeline")
                        .clicked()
                    {
                        let duration = self.project().duration();
                        let fps = self.project().fps.nominal() as f32;
                        let width =
                            (ui.clip_rect().width() - crate::timeline::EDIT_HEADER_W).max(1.0);
                        self.timeline.fit(duration, width, fps);
                    }
                    let mut level = self.timeline.zoom_level();
                    if ui.button("−").on_hover_text("Zoom out").clicked() {
                        level -= 0.06;
                    }
                    ui.add_sized(
                        [100.0, 24.0],
                        egui::Slider::new(&mut level, 0.0..=1.0).show_value(false),
                    )
                    .on_hover_text("Timeline zoom");
                    if ui.button("+").on_hover_text("Zoom in").clicked() {
                        level += 0.06;
                    }
                    self.timeline.set_zoom_level(level);
                    ui.menu_button("More", |ui| {
                        self.edit_tool_button(
                            ui,
                            ctx,
                            "Inspector / keyframes",
                            Act::ShowInspector,
                            "Show or hide the Inspector",
                        );
                        self.edit_tool_button(
                            ui,
                            ctx,
                            "Timeline index / flags",
                            Act::ShowEditIndex,
                            "Show or hide the timeline index",
                        );
                        if ui.button("Voice over").clicked() {
                            self.voice_over();
                            ui.close();
                        }
                    });
                });
            });
    }

    pub(crate) fn blade_cut(&mut self, clip: ClipId, at: u64) {
        if self.extra.position_lock {
            self.fail("Position Lock is on (Timeline > Timeline Settings)");
            return;
        }
        let Some((track, original)) = self.project().clip(clip) else {
            return;
        };
        if track.locked || original.locked {
            self.fail("the clip or its track is locked");
            return;
        }
        // Edges are already cuts. Never fall back to another clip or the playhead.
        if at <= original.start || at >= original.end() {
            return;
        }
        self.playing = false;
        if let Some(Outcome::Split(_, right)) = self.run(Command::Split { clip, at }) {
            self.select_only(right);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo(ctx: &Context) -> StudioApp {
        let mut app = StudioApp::new(ctx);
        app.load_demo();
        app.manager.open = false;
        app
    }

    #[test]
    fn blade_cuts_the_clicked_clip_and_undo_restores_it() {
        let ctx = Context::default();
        let mut app = demo(&ctx);
        let clip = app.project().tracks[0].clips[0].clone();
        let before = app.project().clone();
        app.playhead = clip.end() + 10;
        app.do_act(&ctx, Act::BladeMode);
        let at = clip.start + clip.duration / 2;
        app.blade_cut(clip.id, at);
        assert_eq!(app.project().clip(clip.id).unwrap().1.end(), at);
        assert!(app.project().tracks[0].clips.iter().any(|c| c.start == at));
        assert_eq!(app.playhead, clip.end() + 10);
        assert!(app.session.undo());
        assert_eq!(app.project(), &before);
        assert!(app.session.redo());
        assert_eq!(app.project().clip(clip.id).unwrap().1.end(), at);
    }

    #[test]
    fn blade_splits_linked_picture_and_sound_in_one_undo_step() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        let Some(Outcome::Media(media)) = app.run(Command::AddMedia {
            name: "Linked".into(),
            source: picasso_core::MediaSource::Video {
                path: "test.mp4".into(),
            },
            length: Some(100),
            default_duration: 100,
        }) else {
            panic!("media");
        };
        let Some(Outcome::Clip(clip)) = app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media,
            start: 0,
            duration: Some(100),
            with_sound: true,
        }) else {
            panic!("clip");
        };
        let sound = app.project().linked_to(clip)[0];
        let before = app.project().clone();
        app.blade_cut(clip, 40);
        assert_eq!(app.project().clip(clip).unwrap().1.end(), 40);
        assert_eq!(app.project().clip(sound).unwrap().1.end(), 40);
        assert!(app.session.undo());
        assert_eq!(app.project(), &before);
    }

    #[test]
    fn blade_refuses_boundaries_and_locks_without_adding_history() {
        let ctx = Context::default();
        for lock in [0, 1, 2, 3] {
            let mut app = demo(&ctx);
            let clip = app.project().tracks[0].clips[0].clone();
            if lock == 1 {
                app.extra.position_lock = true;
            }
            if lock == 2 {
                app.run(Command::SetTrackLocked {
                    track: app.project().tracks[0].id,
                    locked: true,
                });
            }
            if lock == 3 {
                app.run(Command::SetClipLocked {
                    clip: clip.id,
                    locked: true,
                });
            }
            let before = app.project().clone();
            let revision = app.session.revision();
            for at in [clip.start, clip.end()] {
                app.blade_cut(clip.id, at);
            }
            if lock != 0 {
                app.blade_cut(clip.id, clip.start + clip.duration / 2);
            }
            assert_eq!(app.project(), &before);
            assert_eq!(app.session.revision(), revision);
        }
    }

    #[test]
    fn toolbar_buttons_switch_exclusive_tools() {
        let _language = crate::i18n::CHANGING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = crate::i18n::current();
        crate::i18n::set(crate::i18n::Language::English);
        let ctx = Context::default();
        let mut app = demo(&ctx);
        let frame = |app: &mut StudioApp, events: Vec<egui::Event>, label: &str| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 100.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.edit_tools(ui, &ctx),
            );
            let point = output.shapes.iter().find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            });
            output.textures_delta.clear();
            point
        };
        for (label, act) in [
            ("Blade", Act::BladeMode),
            ("Trim", Act::TrimMode),
            ("Select", Act::SelectionMode),
        ] {
            let point = frame(&mut app, vec![], label).expect("toolbar button is visible");
            for pressed in [true, false] {
                frame(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    label,
                );
            }
            assert_eq!(app.act_checked(act), Some(true));
            assert_eq!(
                [Act::BladeMode, Act::TrimMode, Act::SelectionMode]
                    .into_iter()
                    .filter(|a| app.act_checked(*a) == Some(true))
                    .count(),
                1
            );
        }
        crate::i18n::set(previous);
    }
}
