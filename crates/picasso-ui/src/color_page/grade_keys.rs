//! Clip-relative color animation editor. The curve is evaluated by ColorGrade exactly as in the
//! compositor, and all changes go through project commands and Undo.
use super::*;
use picasso_color::{GradeCurve, GradeParam};

impl StudioApp {
    pub(super) fn show_grade_keyframes(&mut self, ctx: &Context) {
        if !self.color.grade_keyframes {
            return;
        }
        let mut open = true;
        crate::dialog::window(ctx, "Color Keyframes")
            .id(egui::Id::new("color_node_keyframes_window"))
            .open(&mut open)
            .resizable(true)
            .default_size(vec2(640., 390.))
            .min_size(vec2(400., 260.))
            .show(ctx, |ui| {
                crate::dialog::compact(ui);
                let Some(id) = self.current_clip() else {
                    ui.label("Select a picture clip");
                    return;
                };
                let node = self.node_for(id);
                let Some((_, clip)) = self.project().clip(id) else {
                    return;
                };
                let Some(grade) = clip.node(node).cloned() else {
                    return;
                };
                let (start, duration, name) = (clip.start, clip.duration.max(1), clip.name.clone());
                let time = self.playhead.saturating_sub(start).min(duration - 1);
                ui.heading(format!("{} · Node {:02}", name, node + 1));
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::tr_ui("Parameter"));
                    egui::ComboBox::from_id_salt("grade_key_param")
                        .selected_text(self.color.grade_param.label())
                        .show_ui(ui, |ui| {
                            for p in GradeParam::ALL {
                                let count = grade.animation.keys(p).len();
                                let title = if count > 0 {
                                    format!("{} · {}", p.label(), count)
                                } else {
                                    p.label().to_owned()
                                };
                                ui.selectable_value(&mut self.color.grade_param, p, title);
                            }
                        });
                    ui.weak(format!("Frame {} / {}", time + 1, duration));
                });
                let param = self.color.grade_param;
                let keys = grade.animation.keys(param);
                let current = keys.iter().find(|k| k.at == time).copied();
                let mut curve = current.map_or(self.color.grade_curve, |k| k.curve);
                let mut value = grade.value_at(param, time);
                let range = param.range();
                ui.horizontal(|ui| {
                    ui.label(crate::dialog::tr("Value"));
                    let changed = ui
                        .add(
                            egui::DragValue::new(&mut value)
                                .range(range.0..=range.1)
                                .speed(((range.1 - range.0) / 250.).max(0.002))
                                .fixed_decimals(3),
                        )
                        .on_hover_text("Change the value at this frame to create or edit a key")
                        .changed();
                    let mut curve_changed = false;
                    egui::ComboBox::from_id_salt("grade_key_curve")
                        .selected_text(curve.label())
                        .show_ui(ui, |ui| {
                            for mode in GradeCurve::ALL {
                                curve_changed |= ui
                                    .selectable_value(&mut curve, mode, mode.label())
                                    .changed();
                            }
                        });
                    self.color.grade_curve = curve;
                    if changed || (curve_changed && current.is_some()) {
                        self.run_gesture(
                            ctx,
                            Command::SetGradeKey {
                                clip: id,
                                node,
                                param,
                                at: time,
                                value: Some(value),
                                curve,
                            },
                        );
                    }
                    if ui
                        .button(if current.is_some() {
                            crate::dialog::tr("◆ Update key")
                        } else {
                            crate::dialog::tr("◇ Add key")
                        })
                        .clicked()
                    {
                        self.run(Command::SetGradeKey {
                            clip: id,
                            node,
                            param,
                            at: time,
                            value: Some(value),
                            curve,
                        });
                    }
                    if ui
                        .add_enabled(current.is_some(), egui::Button::new("Remove"))
                        .clicked()
                    {
                        self.run(Command::SetGradeKey {
                            clip: id,
                            node,
                            param,
                            at: time,
                            value: None,
                            curve,
                        });
                    }
                });
                let previous = keys
                    .iter()
                    .rev()
                    .find(|k| k.at < time && k.at < duration)
                    .map(|k| k.at);
                let next = keys
                    .iter()
                    .find(|k| k.at > time && k.at < duration)
                    .map(|k| k.at);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            previous.is_some(),
                            egui::Button::new(crate::i18n::tr_ui("← Previous")),
                        )
                        .clicked()
                    {
                        if let Some(at) = previous {
                            self.go_to(start + at);
                        }
                    }
                    if ui
                        .add_enabled(
                            next.is_some(),
                            egui::Button::new(crate::i18n::tr_ui("Next →")),
                        )
                        .clicked()
                    {
                        if let Some(at) = next {
                            self.go_to(start + at);
                        }
                    }
                    ui.weak(format!("{} key(s) · click graph to scrub", keys.len()));
                });
                let size = vec2(
                    ui.available_width().max(200.),
                    (ui.available_height() - 32.).max(115.),
                );
                let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let plot = Rect::from_min_max(area.min + vec2(44., 8.), area.max - vec2(12., 18.));
                let p = ui.painter_at(area);
                p.rect_filled(area, 3., FIELD);
                let mut low = value;
                let mut high = value;
                for key in keys.iter().filter(|k| k.at < duration) {
                    low = low.min(key.value);
                    high = high.max(key.value);
                }
                let pad = ((high - low) * 0.15).max((range.1 - range.0) * 0.025);
                low = (low - pad).max(range.0);
                high = (high + pad).min(range.1);
                if high - low < 1e-6 {
                    high = range.1;
                    low = range.0;
                }
                let xmax = duration.saturating_sub(1).max(1) as f32;
                let x = |at: u64| plot.left() + plot.width() * (at as f32 / xmax).clamp(0., 1.);
                let y = |v: f32| {
                    plot.bottom() - plot.height() * ((v - low) / (high - low)).clamp(0., 1.)
                };
                for i in 0..=4 {
                    let f = i as f32 / 4.;
                    let v = low + (high - low) * f;
                    let yy = y(v);
                    p.line_segment(
                        [pos2(plot.left(), yy), pos2(plot.right(), yy)],
                        Stroke::new(1., Color32::from_gray(57)),
                    );
                    p.text(
                        pos2(plot.left() - 4., yy),
                        Align2::RIGHT_CENTER,
                        format!("{v:.2}"),
                        egui::FontId::proportional(10.),
                        LABEL,
                    );
                }
                let points = (0..=255)
                    .map(|i| {
                        let at = ((duration - 1) as f64 * i as f64 / 255.).round() as u64;
                        pos2(x(at), y(grade.value_at(param, at)))
                    })
                    .collect();
                p.add(egui::Shape::line(
                    points,
                    Stroke::new(1.6, Color32::from_rgb(217, 180, 111)),
                ));
                for key in keys.iter().filter(|k| k.at < duration) {
                    let at = pos2(x(key.at), y(key.value));
                    let col = if key.at == time {
                        Color32::WHITE
                    } else {
                        Color32::from_rgb(217, 180, 111)
                    };
                    p.add(egui::Shape::convex_polygon(
                        vec![
                            at + vec2(0., -5.),
                            at + vec2(5., 0.),
                            at + vec2(0., 5.),
                            at + vec2(-5., 0.),
                        ],
                        col,
                        Stroke::NONE,
                    ));
                }
                p.line_segment(
                    [pos2(x(time), plot.top()), pos2(x(time), plot.bottom())],
                    Stroke::new(1., Color32::from_rgb(240, 110, 88)),
                );
                p.text(
                    pos2(plot.left(), plot.bottom() + 5.),
                    Align2::LEFT_TOP,
                    "0",
                    egui::FontId::proportional(10.),
                    LABEL,
                );
                p.text(
                    pos2(plot.right(), plot.bottom() + 5.),
                    Align2::RIGHT_TOP,
                    format!("{}f", duration - 1),
                    egui::FontId::proportional(10.),
                    LABEL,
                );
                if response.clicked() || response.dragged() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let at = (((pos.x - plot.left()) / plot.width()).clamp(0., 1.)
                            * (duration - 1) as f32)
                            .round() as u64;
                        self.go_to(start + at);
                    }
                }
            });
        self.color.grade_keyframes = open;
    }
}

#[cfg(test)]
impl StudioApp {
    pub(crate) fn set_color_keyframe_window_for_test(&mut self, open: bool) {
        self.color.grade_keyframes = open;
    }
}
