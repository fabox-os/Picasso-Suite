//! A dedicated two-up roll-trim editor. Candidate trims are evaluated on a copy and previewed
//! against their actual source frames; Apply makes a single undoable cut, including linked sound.

use egui::{ColorImage, Context, TextureHandle, TextureOptions, Ui};
use picasso_core::{ClipId, Command, Project, TrackKind};
use picasso_render::MediaCache;

use crate::app::StudioApp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EditPoint {
    left: ClipId,
    right: ClipId,
    at: u64,
}

/// Picks the closest unlocked adjoining edit. Prefer the selected clip's track, then a video
/// edit rather than an unrelated audio edit when nothing is selected.
fn near_edit(project: &Project, selected: Option<ClipId>, at: u64) -> Option<EditPoint> {
    let selected_track = selected
        .and_then(|id| project.clip(id))
        .map(|(track, _)| track.id);
    project
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| !track.locked)
        .flat_map(|(i, track)| {
            track
                .clips
                .windows(2)
                .filter(|pair| !pair[0].locked && !pair[1].locked && pair[0].end() == pair[1].start)
                .map(move |pair| {
                    let priority = if selected_track == Some(track.id) {
                        0
                    } else if track.kind == TrackKind::Video {
                        1
                    } else {
                        2
                    };
                    (
                        (priority, at.abs_diff(pair[1].start), std::cmp::Reverse(i)),
                        EditPoint {
                            left: pair[0].id,
                            right: pair[1].id,
                            at: pair[1].start,
                        },
                    )
                })
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, edit)| edit)
}

pub(crate) struct TrimEditor {
    epoch: u64,
    edit: EditPoint,
    candidate: u64,
    checked: Option<(u64, u64)>,
    frames: Option<[(picasso_core::MediaId, u64); 2]>,
    error: Option<String>,
    preview: MediaCache,
    generation: u64,
    textures: [Option<TextureHandle>; 2],
}

impl TrimEditor {
    fn new(ctx: &Context, epoch: u64, edit: EditPoint) -> Self {
        Self {
            epoch,
            edit,
            candidate: edit.at,
            checked: None,
            frames: None,
            error: None,
            preview: crate::video::new_cache(ctx).with_reduction(4),
            generation: u64::MAX,
            textures: [None, None],
        }
    }

    fn command(&self) -> Command {
        Command::RollTrim {
            left: self.edit.left,
            right: self.edit.right,
            to: self.candidate,
        }
    }

    /// Run exactly the same core command as Apply without touching the actual project.
    fn check(&mut self, project: &Project, revision: u64) {
        let key = (revision, self.candidate);
        if self.checked == Some(key) {
            return;
        }
        self.checked = Some(key);
        self.frames = None;
        self.error = None;
        let mut trial = project.clone();
        if let Err(e) = self.command().apply(&mut trial) {
            self.error = Some(e.to_string());
            return;
        }
        let Some((_, left)) = trial.clip(self.edit.left) else {
            return;
        };
        let Some((_, right)) = trial.clip(self.edit.right) else {
            return;
        };
        self.frames = Some([
            (left.media, left.source_frame_at(left.end() - 1)),
            (right.media, right.source_frame_at(right.start)),
        ]);
        self.generation = u64::MAX;
    }

    fn refresh_images(&mut self, ctx: &Context, project: &Project) {
        let generation = self.preview.video_generation();
        if generation == self.generation {
            return;
        }
        self.generation = generation;
        let Some(frames) = self.frames else {
            return;
        };
        for (i, (media, frame)) in frames.into_iter().enumerate() {
            let Some(item) = project.media(media) else {
                continue;
            };
            if let Ok(picture) =
                picasso_render::render_media_frame(project, item, &self.preview, frame, 480, 270)
            {
                let pixels = ColorImage::from_rgba_unmultiplied(
                    [picture.width as usize, picture.height as usize],
                    &picture.rgba,
                );
                match &mut self.textures[i] {
                    Some(texture) => texture.set(pixels, TextureOptions::LINEAR),
                    None => {
                        self.textures[i] = Some(ctx.load_texture(
                            format!("trim-editor-{i}"),
                            pixels,
                            TextureOptions::LINEAR,
                        ))
                    }
                }
            }
        }
    }

    fn preview_panel(&self, ui: &mut Ui, index: usize, title: &str, name: &str, width: f32) {
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .strong()
                    .color(egui::Color32::from_rgb(225, 148, 77)),
            );
            let size = egui::vec2(width, width * 9.0 / 16.0);
            if let Some(texture) = self.textures[index]
                .as_ref()
                .filter(|_| self.frames.is_some())
            {
                ui.add(egui::Image::new((texture.id(), size)));
            } else {
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 3.0, egui::Color32::from_gray(21));
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "No preview",
                    egui::FontId::proportional(14.0),
                    egui::Color32::GRAY,
                );
            }
            ui.label(name);
            if let Some(frames) = self.frames {
                ui.label(format!("Source frame {}", frames[index].1));
            }
        });
    }
}

impl StudioApp {
    pub(crate) fn can_open_trim_editor(&self) -> bool {
        self.extra.trim_editor.is_some()
            || near_edit(self.project(), self.selection, self.playhead).is_some()
    }

    pub(crate) fn toggle_trim_editor(&mut self) {
        if self.extra.trim_editor.take().is_some() {
            return;
        }
        let Some(edit) = near_edit(self.project(), self.selection, self.playhead) else {
            self.fail("choose an unlocked edit between two adjoining clips");
            return;
        };
        // Opening a non-destructive editor must never count as a JKL stop on a previous cut.
        self.playing = false;
        self.extra.was_playing = false;
        self.extra.dynamic_trim = false;
        self.extra.dynamic_edit = None;
        self.extra.dynamic_preview = false;
        self.go_to(edit.at);
        self.extra.trim_editor = Some(TrimEditor::new(&self.ctx, self.epoch, edit));
    }

    pub(crate) fn trim_editor_window(&mut self, ctx: &Context) {
        let Some(mut editor) = self.extra.trim_editor.take() else {
            return;
        };
        if editor.epoch != self.epoch {
            return;
        }
        let Some((track, left)) = self.project().clip(editor.edit.left) else {
            return;
        };
        let Some((right_track, right)) = self.project().clip(editor.edit.right) else {
            return;
        };
        if track.id != right_track.id || left.end() != right.start {
            return;
        }
        let (lo, hi, actual) = (left.start + 1, right.end() - 1, right.start);
        let (left_name, right_name) = (left.name.clone(), right.name.clone());
        if actual != editor.edit.at {
            editor.edit.at = actual;
            editor.candidate = actual;
        }
        editor.candidate = editor.candidate.clamp(lo, hi);
        editor.check(self.project(), self.session.revision());
        editor.refresh_images(ctx, self.project());
        let mut open = true;
        let mut apply = false;
        let mut reset = false;
        let mut find = false;
        let mut audition = false;
        egui::Window::new("Trim Editor")
            .id(egui::Id::new("trim_editor"))
            .default_width(620.0)
            .resizable(true)
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("ROLL EDIT").strong());
                    ui.label(self.tc(actual as i64));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        find = ui.button("Pick nearest edit").clicked();
                    });
                });
                ui.separator();
                let width = ((ui.available_width() - 12.0) / 2.0).clamp(120.0, 480.0);
                ui.horizontal(|ui| {
                    editor.preview_panel(ui, 0, "OUTGOING · last frame", &left_name, width);
                    editor.preview_panel(ui, 1, "INCOMING · first frame", &right_name, width);
                });
                ui.separator();
                ui.horizontal(|ui| {
                    for (label, step) in [("−5", -5i64), ("−1", -1)] {
                        if ui.button(label).clicked() {
                            editor.candidate =
                                editor.candidate.saturating_add_signed(step).clamp(lo, hi);
                        }
                    }
                    ui.add(
                        egui::DragValue::new(&mut editor.candidate)
                            .range(lo..=hi)
                            .speed(1.0)
                            .prefix("Cut frame "),
                    );
                    for (label, step) in [("+1", 1i64), ("+5", 5)] {
                        if ui.button(label).clicked() {
                            editor.candidate =
                                editor.candidate.saturating_add_signed(step).clamp(lo, hi);
                        }
                    }
                    ui.label(format!("{:+} fr", editor.candidate as i64 - actual as i64));
                });
                ui.add(
                    egui::Slider::new(&mut editor.candidate, lo..=hi)
                        .show_value(false)
                        .text("Roll position"),
                );
                // Recheck the edited candidate before drawing Apply; changing the slider cannot
                // leave an enabled Apply button from a previous valid position.
                editor.check(self.project(), self.session.revision());
                if let Some(error) = &editor.error {
                    ui.colored_label(egui::Color32::from_rgb(236, 120, 104), error);
                } else {
                    ui.label("Roll: total timeline length and the sound edit stay synchronized.");
                }
                ui.horizontal(|ui| {
                    apply = ui
                        .add_enabled(
                            editor.frames.is_some()
                                && editor.candidate != actual
                                && !self.extra.position_lock,
                            egui::Button::new("Apply roll trim"),
                        )
                        .clicked();
                    reset = ui.button("Reset").clicked();
                    audition = ui.button("Play current edit").clicked();
                });
            });
        if find {
            if let Some(edit) = near_edit(self.project(), self.selection, self.playhead) {
                editor = TrimEditor::new(ctx, self.epoch, edit);
                self.go_to(edit.at);
            }
        }
        if reset {
            editor.candidate = actual;
        }
        if apply && self.run(editor.command()).is_some() {
            self.go_to(editor.candidate);
            editor.edit.at = editor.candidate;
        }
        if audition {
            self.extra.dynamic_preview = true;
            self.loop_around(actual);
        }
        if editor.checked != Some((self.session.revision(), editor.candidate)) {
            ctx.request_repaint();
        }
        if open {
            self.extra.trim_editor = Some(editor);
        }
    }
}

/// Shared dynamic-trim selection behavior.
pub(crate) fn dynamic_edit(
    project: &Project,
    selected: Option<ClipId>,
    at: u64,
) -> Option<(ClipId, ClipId, u64)> {
    near_edit(project, selected, at).map(|edit| (edit.left, edit.right, edit.at))
}

/// Clamp a dynamic trim's stop position to the closest actual legal edit rather than dropping a
/// user's action when J/L travels beyond a source handle. Every trial is on a project copy.
pub(crate) fn clamp_roll(
    project: &Project,
    left: ClipId,
    right: ClipId,
    wanted: u64,
) -> Option<u64> {
    let (_, l) = project.clip(left)?;
    let (_, r) = project.clip(right)?;
    if l.end() != r.start {
        return None;
    }
    let from = r.start;
    let wanted = wanted.clamp(l.start + 1, r.end() - 1);
    let valid = |to| {
        Command::RollTrim { left, right, to }
            .apply(&mut project.clone())
            .is_ok()
    };
    if valid(wanted) {
        return Some(wanted);
    }
    if !valid(from) {
        return None;
    }
    let mut good = from;
    let mut bad = wanted;
    while good.abs_diff(bad) > 1 {
        let center = good.min(bad) + good.abs_diff(bad) / 2;
        if valid(center) {
            good = center;
        } else {
            bad = center;
        }
    }
    Some(good)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(app: &mut StudioApp, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        fn labels(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::Shape::Text(t) => {
                    let rect = t.visual_bounding_rect();
                    if rect.is_positive() && clip.contains_rect(rect) {
                        out.push((t.galley.job.text.clone(), rect.center()));
                    }
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        labels(shape, clip, out);
                    }
                }
                _ => {}
            }
        }
        let ctx = app.ctx.clone();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                app.trim_editor_window(&ui.ctx().clone());
                app.detached_timeline_window(&ui.ctx().clone());
            },
        );
        let mut found = Vec::new();
        for shape in &output.shapes {
            labels(&shape.shape, shape.clip_rect, &mut found);
        }
        output.textures_delta.clear();
        found
    }

    fn click(app: &mut StudioApp, label: &str) {
        let pos = (0..4)
            .find_map(|_| {
                frame(app, Vec::new())
                    .into_iter()
                    .find(|(t, _)| t == label)
                    .map(|(_, pos)| pos)
            })
            .unwrap_or_else(|| panic!("missing {label}"));
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
    }

    #[test]
    fn trim_editor_two_up_applies_candidate_only_on_click_and_undoes() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.load_demo();
        app.go_to(96);
        app.do_act(&ctx, crate::menu::Act::TrimEditor);
        assert!(app.extra.trim_editor.is_some());
        let old = app.project().clone();
        let mut frames = Vec::new();
        for _ in 0..4 {
            frames = frame(&mut app, Vec::new());
            if frames.iter().any(|(t, _)| t.contains("OUTGOING")) {
                break;
            }
        }
        assert!(
            frames.iter().any(|(t, _)| t.contains("OUTGOING")),
            "rendered labels: {frames:?}"
        );
        let editor = app.extra.trim_editor.as_ref().unwrap();
        let images = editor.frames.expect("two real outgoing/incoming frames");
        assert_ne!(images[0].0, images[1].0);
        assert!(editor.textures.iter().all(Option::is_some));
        click(&mut app, "+5");
        assert_eq!(app.project(), &old, "preview must not edit the project");
        assert_eq!(app.extra.trim_editor.as_ref().unwrap().candidate, 101);
        click(&mut app, "Apply roll trim");
        assert_eq!(app.project().tracks[0].clips[0].end(), 101);
        assert_eq!(app.project().tracks[0].clips[1].start, 101);
        assert_eq!(app.project().duration(), old.duration());
        assert!(app.session.undo());
        assert_eq!(app.project(), &old);
    }

    #[test]
    fn detached_timeline_uses_same_transport_and_has_independent_view() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.load_demo();
        assert!(!app.playing);
        app.do_act(&ctx, crate::menu::Act::TimelineWindow);
        assert!(app.extra.detached_timeline.is_some());
        click(&mut app, "Play");
        assert!(app.playing);
        click(&mut app, "Pause");
        assert!(!app.playing);
        click(&mut app, "Close");
        assert!(app.extra.detached_timeline.is_none());
    }

    #[test]
    fn dynamic_jkl_clamps_to_legal_handle_and_never_rolls_preview() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.load_demo();
        app.go_to(94);
        app.do_act(&ctx, crate::menu::Act::DynamicTrim);
        assert_eq!(app.playhead, 96);
        let before = app.project().clone();
        app.do_act(&ctx, crate::menu::Act::PlayForward);
        assert!(app.playing);
        app.dynamic_trim_tick();
        app.go_to(200); // past the incoming clip's end: must stop at the last legal frame
        app.do_act(&ctx, crate::menu::Act::Stop);
        app.dynamic_trim_tick();
        assert_eq!(app.playhead, 191);
        assert_eq!(app.project().tracks[0].clips[0].end(), 191);
        assert!(app.session.undo());
        assert_eq!(app.project(), &before);
        app.loop_around(96);
        app.dynamic_trim_tick();
        app.go_to(103);
        app.playing = false;
        app.dynamic_trim_tick();
        assert_eq!(
            app.project(),
            &before,
            "audition stop must not apply another trim"
        );
        // Opening the independent editor while JKL is running must not roll the previously
        // selected edit to the nearest other cut when playback is stopped by opening the window.
        app.do_act(&ctx, crate::menu::Act::PlayForward);
        app.dynamic_trim_tick();
        app.go_to(200);
        app.do_act(&ctx, crate::menu::Act::TrimEditor);
        app.dynamic_trim_tick();
        assert_eq!(app.project(), &before);
        assert!(!app.extra.dynamic_trim);
    }
}
