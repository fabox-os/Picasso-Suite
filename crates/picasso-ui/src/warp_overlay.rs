//! Interactive, resolution-independent overlay for the two native warp effects.
use crate::app::{Page, StudioApp};
use egui::{vec2, Color32, Context, Id, Pos2, Rect, Sense, Stroke, Ui};
use picasso_core::{ClipId, Command, Effect, EffectKind, TrackKind, Transform};

type Selected = (u64, ClipId, usize, EffectKind);
fn selection_id() -> Id {
    Id::new("native_warp_overlay")
}
fn edges(kind: EffectKind) -> &'static [(usize, usize)] {
    match kind {
        EffectKind::FreeCornerPin => &[(0, 1), (1, 2), (2, 3), (3, 0)],
        _ => &[
            (0, 1),
            (1, 2),
            (3, 4),
            (4, 5),
            (6, 7),
            (7, 8),
            (0, 3),
            (3, 6),
            (1, 4),
            (4, 7),
            (2, 5),
            (5, 8),
        ],
    }
}

/// Existing compositor affine transform: scale relative to picture centre, rotate in pixels,
/// then translate. The inverse converts viewer positions to pre-transform warp coordinates.
fn to_screen(point: [f32; 2], rect: Rect, t: Transform) -> Pos2 {
    let v = vec2(
        (point[0] - 0.5) * rect.width() * t.scale_x,
        (point[1] - 0.5) * rect.height() * t.scale_y,
    );
    let (sin, cos) = t.rotation.to_radians().sin_cos();
    rect.center()
        + vec2(
            t.x * rect.width() + v.x * cos - v.y * sin,
            t.y * rect.height() + v.x * sin + v.y * cos,
        )
}
fn from_screen(point: Pos2, rect: Rect, t: Transform) -> [f32; 2] {
    let v = point - rect.center() - vec2(t.x * rect.width(), t.y * rect.height());
    let (sin, cos) = t.rotation.to_radians().sin_cos();
    [
        0.5 + (v.x * cos + v.y * sin) / rect.width() / t.scale_x,
        0.5 + (-v.x * sin + v.y * cos) / rect.height() / t.scale_y,
    ]
}

impl StudioApp {
    pub(crate) fn warp_effect_controls(
        &mut self,
        ui: &mut Ui,
        id: ClipId,
        index: usize,
        effect: &mut Effect,
    ) {
        let selection = (self.epoch, id, index, effect.kind);
        let active = ui
            .ctx()
            .data(|d| d.get_temp::<Selected>(selection_id()) == Some(selection));
        ui.label(
            egui::RichText::new(if effect.kind == EffectKind::MeshWarper {
                "3 × 3 control mesh"
            } else {
                "Perspective corners"
            })
            .strong(),
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    effect.amount > 0.0 && effect.enabled,
                    egui::Button::new(if active {
                        "Close viewer controls"
                    } else {
                        "Edit points in viewer"
                    }),
                )
                .clicked()
            {
                ui.ctx().data_mut(|d| {
                    if active {
                        d.remove::<Selected>(selection_id());
                    } else {
                        d.insert_temp(selection_id(), selection);
                    }
                });
                if !active {
                    self.playing = false;
                    self.page = Page::Edit;
                    self.inspector_open = true;
                    self.selection = Some(id);
                    if let Some((_, clip)) = self.project().clip(id) {
                        if self.playhead < clip.start || self.playhead >= clip.end() {
                            self.go_to(clip.start);
                        }
                    }
                }
            }
            if ui.small_button("Reset points").clicked() {
                effect.warp_points = [0.; 18];
            }
        });
        ui.weak("Drag the handles in the timeline viewer. Folded or crossed edges are rejected.");
        ui.collapsing("Point coordinates", |ui| {
            let points = effect.warp_vertices();
            egui::Grid::new(("warp_points", id.0, index))
                .num_columns(3)
                .striped(true)
                .show(ui, |ui| {
                    ui.weak("Point");
                    ui.weak("X");
                    ui.weak("Y");
                    ui.end_row();
                    for (i, p) in points.iter().enumerate() {
                        let mut p = *p;
                        let name = if effect.kind == EffectKind::FreeCornerPin {
                            ["Top left", "Top right", "Bottom right", "Bottom left"][i].to_owned()
                        } else {
                            format!("{} · {}", i / 3 + 1, i % 3 + 1)
                        };
                        ui.label(name);
                        let x = ui.add(
                            egui::DragValue::new(&mut p[0])
                                .speed(0.005)
                                .range(-0.5..=1.5)
                                .max_decimals(3),
                        );
                        let y = ui.add(
                            egui::DragValue::new(&mut p[1])
                                .speed(0.005)
                                .range(-0.5..=1.5)
                                .max_decimals(3),
                        );
                        if x.changed() || y.changed() {
                            effect.set_warp_vertex(i, p);
                        }
                        ui.end_row();
                    }
                });
        });
    }

    /// Returns true if an explicit native warp editor owns the viewer overlay.
    pub(crate) fn paint_warp_overlay(&mut self, ui: &mut Ui, ctx: &Context, picture: Rect) -> bool {
        let Some((epoch, id, index, kind)) = ctx.data(|d| d.get_temp::<Selected>(selection_id()))
        else {
            return false;
        };
        let Some((track, clip)) = self.project().clip(id) else {
            ctx.data_mut(|d| d.remove::<Selected>(selection_id()));
            return false;
        };
        let Some(effect) = clip.effects.get(index).copied().filter(|e| e.kind == kind) else {
            ctx.data_mut(|d| d.remove::<Selected>(selection_id()));
            return false;
        };
        if epoch != self.epoch
            || self.target_clip() != Some(id)
            || track.kind != TrackKind::Video
            || track.locked
        {
            ctx.data_mut(|d| d.remove::<Selected>(selection_id()));
            return false;
        }
        let painter = ui.painter_at(picture.expand(8.));
        let close = Rect::from_center_size(picture.center_top() + vec2(0., 27.), vec2(122., 22.));
        painter.rect_filled(close, 4., Color32::from_black_alpha(210));
        painter.text(
            close.center(),
            egui::Align2::CENTER_CENTER,
            "Finish warp  ×",
            egui::FontId::proportional(12.),
            Color32::WHITE,
        );
        if ui
            .interact(close, ui.id().with("close_warp_overlay"), Sense::click())
            .clicked()
        {
            ctx.data_mut(|d| d.remove::<Selected>(selection_id()));
            return true;
        }
        if picture.width() < 40. || picture.height() < 40. {
            return true;
        }
        if self.playhead < clip.start
            || self.playhead >= clip.end()
            || !effect.enabled
            || effect.amount <= 0.0
        {
            painter.text(
                picture.center(),
                egui::Align2::CENTER_CENTER,
                "Enable the effect and show its clip",
                egui::FontId::proportional(14.),
                Color32::WHITE,
            );
            return true;
        }
        // The extra non-affine stabilization/track matrix follows the effect. Do not pretend
        // handles match the visible image while a separate tracked warp is acting.
        if picasso_core::warp_for_frame(
            &clip.stabilization,
            &clip.tracking_data,
            self.playhead.saturating_sub(clip.start) as i64,
            picture.height() / picture.width(),
        )
        .is_some()
        {
            painter.text(
                picture.center(),
                egui::Align2::CENTER_CENTER,
                "Use point coordinates with stabilization / tracking",
                egui::FontId::proportional(13.),
                Color32::WHITE,
            );
            return true;
        }
        let transform = clip.transform_at(self.playhead).sanitized();
        let full = effect.warp_vertices();
        let effective = effect.effective_warp_vertices();
        let points: Vec<_> = effective
            .iter()
            .map(|&p| to_screen(p, picture, transform))
            .collect();
        let tint = Color32::from_rgb(103, 201, 232);
        for &(a, b) in edges(kind) {
            painter.line_segment([points[a], points[b]], Stroke::new(1.5, tint));
        }
        let mut next = effect;
        let strength = effect.amount / 100.;
        for (i, &point) in points.iter().enumerate() {
            if !picture.expand(7.).contains(point) {
                continue;
            }
            let hit = Rect::from_center_size(point, vec2(20., 20.));
            let r = ui
                .interact(
                    hit,
                    ui.id().with(("warp_handle", id.0, index, i)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Crosshair);
            painter.circle_filled(
                point,
                5.,
                if r.dragged() || r.hovered() {
                    Color32::WHITE
                } else {
                    Color32::from_rgb(16, 35, 45)
                },
            );
            painter.circle_stroke(point, 5., Stroke::new(1.8, tint));
            painter.text(
                point + vec2(8., -8.),
                egui::Align2::LEFT_BOTTOM,
                format!("{}", i + 1),
                egui::FontId::proportional(10.),
                tint,
            );
            if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged()) {
                let visible = from_screen(p.clamp(picture.min, picture.max), picture, transform);
                let desired = [
                    full[i][0] + (visible[0] - effective[i][0]) / strength,
                    full[i][1] + (visible[1] - effective[i][1]) / strength,
                ];
                next.set_warp_vertex(i, desired);
            }
        }
        if next != effect {
            self.run_gesture(
                ctx,
                Command::SetEffect {
                    clip: id,
                    index,
                    effect: next,
                },
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;
    #[test]
    fn inverse_matches_affine_transform() {
        let r = Rect::from_min_size(pos2(40., 70.), vec2(640., 360.));
        let t = Transform {
            x: 0.1,
            y: -0.08,
            scale_x: 1.2,
            scale_y: 0.7,
            rotation: 27.,
            ..Default::default()
        };
        let p = [0.35, 0.8];
        let q = from_screen(to_screen(p, r, t), r, t);
        assert!((p[0] - q[0]).abs() < 1e-5 && (p[1] - q[1]).abs() < 1e-5);
    }
    #[test]
    fn viewer_drag_updates_only_one_corner_and_undo_restores() {
        exercise_viewer_drag(EffectKind::FreeCornerPin, 0, [0., 0.], [0.2, 0.15]);
    }
    #[test]
    fn viewer_mesh_drag_moves_center_without_touching_other_points() {
        exercise_viewer_drag(EffectKind::MeshWarper, 4, [0.5, 0.5], [0.65, 0.42]);
    }

    fn exercise_viewer_drag(
        kind: EffectKind,
        vertex: usize,
        origin: [f32; 2],
        destination: [f32; 2],
    ) {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.manager.open = false;
        app.load_demo();
        app.go_to(2);
        let id = app.current_clip().unwrap();
        app.selection = Some(id);
        let index = app.project().clip(id).unwrap().1.effects.len();
        app.run(Command::AddEffect { clip: id, kind });
        ctx.data_mut(|d| d.insert_temp(selection_id(), (app.epoch, id, index, kind)));
        let picture = Rect::from_min_size(pos2(100., 100.), vec2(500., 300.));
        let before = app.project().clip(id).unwrap().1.effects[index];
        let t = app.project().clip(id).unwrap().1.transform_at(app.playhead);
        let source = to_screen(origin, picture, t);
        let target = to_screen(destination, picture, t);
        let event = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for (i, events) in [
            vec![],
            vec![egui::Event::PointerMoved(source), event(source, true)],
            vec![egui::Event::PointerMoved(target)],
            vec![event(target, false)],
            vec![],
        ]
        .into_iter()
        .enumerate()
        {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 600.))),
                    time: Some(i as f64 / 60.),
                    events,
                    ..Default::default()
                },
                |ui| {
                    assert!(app.paint_warp_overlay(ui, &ctx, picture));
                },
            );
            out.textures_delta.clear();
        }
        let now = app.project().clip(id).unwrap().1.effects[index];
        for axis in 0..2 {
            assert!((now.warp_vertices()[vertex][axis] - destination[axis]).abs() < 0.02);
        }
        for i in 0..before.warp_vertex_count() {
            if i != vertex {
                assert_eq!(now.warp_vertices()[i], before.warp_vertices()[i]);
            }
        }
        assert!(app.session.undo());
        assert_eq!(app.project().clip(id).unwrap().1.effects[index], before);
    }
}
