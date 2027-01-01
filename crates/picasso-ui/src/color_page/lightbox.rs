//! The Color page's shot browser. Only visible tiles are rendered; a bounded cache avoids
//! repeated work, and unfinished video requests are retried without blocking the GUI.
use std::collections::HashMap;

use egui::{
    pos2, vec2, Align2, Color32, ColorImage, Context, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions,
};
use picasso_core::ClipId;

use crate::app::{Page, StudioApp};
use crate::theme;

const MAX_CACHED: usize = 96;

struct ShotThumb {
    texture: TextureHandle,
    exact: bool,
    video_generation: u64,
}

pub(super) struct Lightbox {
    open: bool,
    search: String,
    columns: usize,
    graded_only: bool,
    stamp: Option<(u64, u64, u64)>,
    thumbs: HashMap<ClipId, ShotThumb>,
}

impl Default for Lightbox {
    fn default() -> Self {
        Self {
            open: false,
            search: String::new(),
            columns: 4,
            graded_only: false,
            stamp: None,
            thumbs: HashMap::new(),
        }
    }
}

#[derive(Clone)]
struct Shot {
    id: ClipId,
    name: String,
    track: String,
    start: u64,
    end: u64,
    graded: bool,
}

impl StudioApp {
    pub(crate) fn toggle_lightbox(&mut self) {
        let was_color = self.page == Page::Color;
        self.page = Page::Color;
        self.playing = false;
        self.color.lightbox.open = !was_color || !self.color.lightbox.open;
        if !self.color.lightbox.open {
            self.color.lightbox.thumbs.clear();
        }
    }

    fn lightbox_shots(&self) -> Vec<Shot> {
        let query = self.color.lightbox.search.trim().to_lowercase();
        self.strip_clips()
            .into_iter()
            .filter_map(|s| {
                let (_, clip) = self.project().clip(s.id)?;
                let name = self
                    .project()
                    .media(s.media)
                    .map_or_else(|| clip.name.clone(), |m| m.name.clone());
                let graded = clip.is_graded();
                if self.color.lightbox.graded_only && !graded {
                    return None;
                }
                if !query.is_empty()
                    && !name.to_lowercase().contains(&query)
                    && !s.track.to_lowercase().contains(&query)
                    && !self.tc(s.start as i64).contains(&query)
                {
                    return None;
                }
                Some(Shot {
                    id: s.id,
                    name,
                    track: s.track,
                    start: s.start,
                    end: s.end,
                    graded,
                })
            })
            .collect()
    }

    fn lightbox_thumb(
        &mut self,
        ctx: &Context,
        shot: &Shot,
        budget: &mut usize,
    ) -> Option<(egui::TextureId, egui::Vec2, bool)> {
        let generation = self.cache.thumbnail_generation();
        if let Some(t) = self.color.lightbox.thumbs.get(&shot.id) {
            if t.exact || t.video_generation == generation || *budget == 0 {
                if !t.exact {
                    *budget = 0;
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                return Some((t.texture.id(), t.texture.size_vec2(), t.exact));
            }
        }
        if *budget == 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return None;
        }
        *budget -= 1;
        let (_, clip) = self.project().clip(shot.id)?;
        let at = shot.start + shot.end.saturating_sub(shot.start) / 2;
        let p = self.project();
        let scale = 192.0 / p.width.max(p.height).max(1) as f32;
        let width = (p.width as f32 * scale).round().max(1.0) as u32;
        let height = (p.height as f32 * scale).round().max(1.0) as u32;
        let (frame, exact) = picasso_render::render_clip_thumbnail_exact(
            p,
            clip,
            &self.cache.for_thumbnails(),
            at,
            width,
            height,
        )
        .ok()?;
        let image =
            ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &frame.rgba);
        let texture = ctx.load_texture(
            format!("lightbox-{}", shot.id.0),
            image,
            TextureOptions::LINEAR,
        );
        let out = (texture.id(), texture.size_vec2(), exact);
        let thumbs = &mut self.color.lightbox.thumbs;
        if thumbs.len() >= MAX_CACHED && !thumbs.contains_key(&shot.id) {
            if let Some(key) = thumbs.keys().copied().find(|id| *id != shot.id) {
                thumbs.remove(&key);
            }
        }
        thumbs.insert(
            shot.id,
            ShotThumb {
                texture,
                exact,
                video_generation: generation,
            },
        );
        if !exact {
            // Avoid asking one video decoder for several different positions in the same frame.
            *budget = 0;
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        Some(out)
    }

    pub(super) fn show_lightbox(&mut self, ctx: &Context) {
        if !self.color.lightbox.open {
            return;
        }
        let stamp = (self.epoch, self.session.revision(), self.media_generation);
        if self.color.lightbox.stamp != Some(stamp) {
            self.color.lightbox.stamp = Some(stamp);
            self.color.lightbox.thumbs.clear();
        }
        let mut open = true;
        let mut choose = None;
        let mut done = false;
        egui::Window::new("Lightbox — Color shots")
            .id(egui::Id::new("color-lightbox"))
            .default_size(vec2(890.0, 580.0)).min_width(330.0)
            .open(&mut open).collapsible(false).resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Search shots");
                    ui.add(egui::TextEdit::singleline(&mut self.color.lightbox.search).hint_text("Name, track or timecode").desired_width(180.0));
                    ui.checkbox(&mut self.color.lightbox.graded_only, "Graded only");
                    ui.add(egui::Slider::new(&mut self.color.lightbox.columns, 2..=6).text("Columns"));
                });
                let shots = self.lightbox_shots();
                let selected = self.current_clip();
                ui.horizontal(|ui| {
                    ui.label(format!("{} shots", shots.len()));
                    ui.weak("Click to select • double-click to return to Color");
                });
                ui.separator();
                if shots.is_empty() {
                    ui.centered_and_justified(|ui| { ui.weak("No video shots match this view."); });
                    return;
                }
                let columns = self.color.lightbox.columns.min(((ui.available_width() / 120.0).floor() as usize).max(1));
                let spacing = ui.spacing().item_spacing.x;
                let width = ((ui.available_width() - spacing * (columns.saturating_sub(1)) as f32) / columns as f32).max(70.0);
                let height = (width * 9.0 / 16.0).clamp(48.0, 154.0) + 35.0;
                let rows = shots.len().div_ceil(columns);
                let mut budget = 2;
                egui::ScrollArea::vertical().id_salt("lightbox-shots").show_rows(ui, height, rows, |ui, row_range| {
                    for row in row_range {
                        ui.horizontal(|ui| {
                            for (i, shot) in shots.iter().enumerate().skip(row * columns).take(columns) {
                                let (card, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
                                let painter = ui.painter_at(card);
                                painter.rect_filled(card, 4.0, if selected == Some(shot.id) { Color32::from_rgb(62, 45, 45) } else { Color32::from_rgb(34, 34, 39) });
                                painter.rect_stroke(card, 4.0, Stroke::new(if selected == Some(shot.id) { 2.0 } else { 1.0 }, if selected == Some(shot.id) { theme::ACCENT } else { Color32::from_gray(68) }), StrokeKind::Inside);
                                let image_box = Rect::from_min_max(card.min + vec2(4.0, 4.0), pos2(card.right() - 4.0, card.bottom() - 32.0));
                                painter.rect_filled(image_box, 2.0, Color32::BLACK);
                                if let Some((texture, size, exact)) = self.lightbox_thumb(ctx, shot, &mut budget) {
                                    let scale = (image_box.width() / size.x).min(image_box.height() / size.y);
                                    let rect = Rect::from_center_size(image_box.center(), size * scale);
                                    painter.image(texture, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                                    if !exact { painter.text(image_box.left_bottom() + vec2(4.0, -4.0), Align2::LEFT_BOTTOM, "Loading…", theme::regular(10.0), Color32::WHITE); }
                                } else {
                                    painter.text(image_box.center(), Align2::CENTER_CENTER, "Loading…", theme::regular(11.0), Color32::GRAY);
                                }
                                let font = theme::regular(11.0);
                                let max = ((width - 13.0) / 6.0).max(6.0) as usize;
                                let caption = format!("{:02}  {}", i + 1, super::shorten_caption(&shot.name, max.saturating_sub(4)));
                                painter.text(pos2(card.left() + 5.0, card.bottom() - 17.0), Align2::LEFT_BOTTOM, caption, font, Color32::WHITE);
                                painter.text(pos2(card.left() + 5.0, card.bottom() - 3.0), Align2::LEFT_BOTTOM, format!("{} · {}", shot.track, self.tc(shot.start as i64)), theme::regular(9.0), Color32::GRAY);
                                if shot.graded {
                                    painter.circle_filled(pos2(card.right() - 7.0, card.bottom() - 7.0), 2.5, theme::ACCENT);
                                }
                                if response.clicked() || response.double_clicked() {
                                    choose = Some((shot.id, shot.start));
                                    done = response.double_clicked();
                                }
                            }
                        });
                    }
                });
                ui.weak("Graded clip thumbnails include built-in corrections. External OpenFX is omitted from thumbnail rendering.");
            });
        if let Some((id, start)) = choose {
            self.playing = false;
            self.go_to(start);
            self.select_only(id);
            self.color_node = 0;
        }
        self.color.lightbox.open = open && !done;
        if !self.color.lightbox.open {
            self.color.lightbox.thumbs.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightbox_is_real_shot_grid_and_filters_by_media_and_grade() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.manager.open = false;
        app.load_demo();
        app.toggle_lightbox();
        assert_eq!(app.page, Page::Color);
        let shots = app.lightbox_shots();
        assert!(shots.len() >= 3);
        let first = &shots[0];
        let mut budget = 2;
        let mut drew = false;
        // Real egui textures and the clip compositor, not fabricated thumbnails.
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {
            drew = app
                .lightbox_thumb(&ctx, first, &mut budget)
                .is_some_and(|(_, _, exact)| exact);
        });
        out.textures_delta.clear();
        assert!(drew);
        // Draw the actual Lightbox window, including rendered shot textures.
        fn paints_texture(shape: &egui::Shape, ids: &[egui::TextureId]) -> bool {
            match shape {
                egui::Shape::Mesh(mesh) => ids.contains(&mesh.texture_id),
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| paints_texture(s, ids)),
                _ => false,
            }
        }
        let mut rendered = false;
        for i in 0..5 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1920.0, 1080.0))),
                    time: Some((i + 1) as f64 / 60.0),
                    ..Default::default()
                },
                |ui| app.ui(ui),
            );
            let ids: Vec<_> = app
                .color
                .lightbox
                .thumbs
                .values()
                .map(|t| t.texture.id())
                .collect();
            rendered |= out.shapes.iter().any(|s| paints_texture(&s.shape, &ids));
            out.textures_delta.clear();
        }
        assert!(rendered, "actual Lightbox tiles draw graded thumbnails");
        app.color.lightbox.search = "not a real shot name".into();
        assert!(app.lightbox_shots().is_empty());
        app.color.lightbox.search.clear();
        app.color.lightbox.graded_only = true;
        let n = app.lightbox_shots().len();
        app.run(picasso_core::Command::SetGrade {
            clip: first.id,
            node: 0,
            grade: picasso_core::ColorGrade {
                gain: [2.0; 3],
                ..Default::default()
            },
        });
        assert!(app.lightbox_shots().len() >= n);
        assert!(app.lightbox_shots().iter().any(|shot| shot.id == first.id));
        app.toggle_lightbox();
        assert!(!app.color.lightbox.open);
        assert!(app.color.lightbox.thumbs.is_empty());
    }
}
