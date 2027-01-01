//! "Choose your video layout": a platform (YouTube, Instagram, Facebook, TikTok, More), one of
//! its templates and a quality give the picture size of the project. The window opens by itself
//! on a new, empty project, and from File > Choose Video Layout... at any time. "Decide later"
//! keeps the size the project has.

use egui::{pos2, vec2, Align2, Color32, Context, Rect, RichText, Sense, Stroke, StrokeKind};
use picasso_core::video_layout::{self, Platform, Quality, Template};
use picasso_core::Command;

use crate::app::StudioApp;
use crate::theme;

/// The window's state: what is picked so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VideoLayoutChooser {
    pub platform: Platform,
    pub template: &'static str,
    pub quality: Quality,
    /// Opened from the menu, not by itself on a new project.
    pub from_menu: bool,
    pub custom: Option<(u32, u32)>,
    favorites: Vec<(u32, u32)>,
}

impl VideoLayoutChooser {
    /// What a new project starts the choice with: a YouTube video at 1080p.
    pub(crate) fn first_run() -> Self {
        let template = video_layout::template_by_id(video_layout::DEFAULT.0)
            .unwrap_or(&video_layout::TEMPLATES[0]);
        Self {
            platform: template.platform,
            template: template.id,
            quality: video_layout::DEFAULT.1,
            from_menu: false,
            custom: None,
            favorites: load_favorites(),
        }
    }

    /// The choice that matches a picture of `width` x `height`, for a project that has a size.
    pub(crate) fn matching(width: u32, height: u32) -> Self {
        let (template, quality) = video_layout::nearest(width, height);
        Self {
            platform: template.platform,
            template: template.id,
            quality,
            from_menu: true,
            custom: (video_layout::size_for(template, quality) != (width, height))
                .then_some((width, height)),
            favorites: load_favorites(),
        }
    }

    pub(crate) fn selected(&self) -> &'static Template {
        video_layout::template_by_id(self.template).unwrap_or(&video_layout::TEMPLATES[0])
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.custom
            .unwrap_or_else(|| video_layout::size_for(self.selected(), self.quality))
    }

    fn valid_size(&self) -> bool {
        valid_size(self.size())
    }
    fn save_favorite(&mut self) -> Result<(), String> {
        let size = self.size();
        if !valid_size(size) {
            return Err("Invalid canvas size".into());
        }
        if !self.favorites.contains(&size) {
            self.favorites.insert(0, size);
            self.favorites.truncate(16);
        }
        persist_favorites(&self.favorites)
    }

    /// Picks a platform, and its first template unless the one picked belongs to it.
    pub(crate) fn pick_platform(&mut self, platform: Platform) {
        self.custom = None;
        self.platform = platform;
        if self.selected().platform != platform {
            if let Some(first) = video_layout::templates_of(platform).next() {
                self.template = first.id;
            }
        }
    }
}

fn valid_size((w, h): (u32, u32)) -> bool {
    w > 0 && h > 0 && w <= 16384 && h <= 16384 && u64::from(w) * u64::from(h) <= 100_000_000
}
fn parse_favorites(text: &str) -> Vec<(u32, u32)> {
    let mut favorites = Vec::new();
    for line in text.lines().take(128) {
        if let Some((w, h)) = line
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        {
            if valid_size((w, h)) && !favorites.contains(&(w, h)) {
                favorites.push((w, h));
            }
            if favorites.len() == 16 {
                break;
            }
        }
    }
    favorites
}
fn load_favorites() -> Vec<(u32, u32)> {
    let Some(path) =
        crate::project_manager::data_dir().map(|d| d.join("video-layout-favorites.txt"))
    else {
        return Vec::new();
    };
    if !std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 4096) {
        return Vec::new();
    }
    parse_favorites(&std::fs::read_to_string(path).unwrap_or_default())
}
fn persist_favorites(favorites: &[(u32, u32)]) -> Result<(), String> {
    let Some(dir) = crate::project_manager::data_dir() else {
        return Ok(());
    };
    let text: String = favorites
        .iter()
        .map(|(w, h)| format!("{w}x{h}\n"))
        .collect();
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join("video-layout-favorites.txt"), text))
        .map_err(|e| e.to_string())
}

impl StudioApp {
    /// Opens the window from File > Choose Video Layout...: with the choice that matches the
    /// project's size now.
    pub(crate) fn open_video_layout(&mut self) {
        let (w, h) = (self.project().width, self.project().height);
        self.extra.video_layout = Some(VideoLayoutChooser::matching(w, h));
    }

    /// Sets the project's size to the choice (its frame rate stays) and closes the window.
    pub(crate) fn apply_video_layout(&mut self, chosen: &VideoLayoutChooser) {
        let (width, height) = chosen.size();
        if !chosen.valid_size() {
            self.fail("Invalid canvas size");
            return;
        }
        let fps = self.project().fps;
        if self
            .run(Command::SetFormat { width, height, fps })
            .is_some()
        {
            self.info(format!(
                "The video is {} ({width}x{height})",
                if chosen.custom.is_some() {
                    "Custom canvas"
                } else {
                    chosen.selected().label
                }
            ));
        }
        self.extra.video_layout = None;
        self.extra.video_layout_decided = true;
    }

    /// "Decide later" or Cancel: the size stays, and the window does not come back by itself for
    /// this project.
    pub(crate) fn dismiss_video_layout(&mut self) {
        self.extra.video_layout = None;
        self.extra.video_layout_decided = true;
    }

    /// Whether the project is new: nothing in the media pool and nothing on the timeline.
    fn project_is_blank(&self) -> bool {
        let p = self.project();
        p.media.is_empty() && p.tracks.iter().all(|t| t.clips.is_empty())
    }

    pub(crate) fn video_layout_window(&mut self, ctx: &Context) {
        // A new project asks once, before anything is put in it.
        if self.extra.video_layout.is_none()
            && !self.extra.video_layout_decided
            && self.fps_prompt.is_none()
            && self.project_is_blank()
        {
            self.extra.video_layout = Some(VideoLayoutChooser::first_run());
        }
        // A project that has something in it is past the question.
        if !self.extra.video_layout_decided && !self.project_is_blank() {
            self.extra.video_layout_decided = true;
        }
        let Some(mut chosen) = self.extra.video_layout.take() else {
            return;
        };
        let mut open = true;
        let mut answer = None;
        let mut favorite_error = None;
        egui::Window::new("Choose your video layout")
            .id(egui::Id::new("video_layout_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .fixed_size(vec2(520.0, 0.0))
            .show(ctx, |ui| {
                ui.label(if chosen.from_menu {
                    "Pick a platform template and quality. This updates the project video size."
                } else {
                    "Pick a category, then a template and quality. You can change this anytime in File > Choose Video Layout."
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for platform in Platform::ALL {
                        if ui
                            .selectable_label(chosen.platform == platform, platform.label())
                            .clicked()
                        {
                            chosen.pick_platform(platform);
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label("Template");
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    // A short category should always show all choices; only long lists need
                    // scrolling. Fixed-height windows in egui otherwise collapse the scroller
                    // to a single partially visible row on their first frame.
                    let templates: Vec<_> = video_layout::templates_of(chosen.platform).collect();
                    if templates.len() <= 4 {
                        for t in templates { template_row(ui, &mut chosen, t); }
                    } else {
                        egui::ScrollArea::vertical().min_scrolled_height(142.0).max_height(184.0).show(ui, |ui| {
                            for t in templates { template_row(ui, &mut chosen, t); }
                        });
                    }
                });
                ui.add_space(6.0);
                ui.label("Quality");
                ui.horizontal(|ui| {
                    for q in Quality::ALL {
                        if ui.selectable_value(&mut chosen.quality, q, q.label()).clicked() { chosen.custom = None; }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let mut custom = chosen.custom.is_some();
                    if ui.checkbox(&mut custom, "Custom size").changed() { chosen.custom = custom.then(|| chosen.size()); }
                    if let Some((width, height)) = &mut chosen.custom {
                        ui.add(egui::DragValue::new(width).range(1..=16384).prefix("W "));
                        ui.add(egui::DragValue::new(height).range(1..=16384).prefix("H "));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Favourites");
                    egui::ComboBox::from_id_salt("layout_favourites").selected_text("Choose saved size").show_ui(ui, |ui| {
                        for (w,h) in chosen.favorites.clone() {
                            if ui.selectable_label(chosen.size() == (w,h), format!("{w} × {h}")).clicked() { chosen.custom = Some((w,h)); }
                        }
                    });
                    if ui.add_enabled(chosen.valid_size(), egui::Button::new("Save ★")).clicked() { favorite_error = chosen.save_favorite().err(); }
                    if ui.add_enabled(chosen.favorites.contains(&chosen.size()), egui::Button::new("Remove")).clicked() { let size = chosen.size(); chosen.favorites.retain(|f| *f != size); favorite_error = persist_favorites(&chosen.favorites).err(); }
                });
                if !chosen.valid_size() { ui.colored_label(Color32::LIGHT_RED, "Canvas exceeds 100 million pixels"); }
                ui.add_space(8.0);
                preview(ui, &chosen);
                ui.add_space(8.0);
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(chosen.valid_size(), egui::Button::new(RichText::new("Continue").strong())).clicked() {
                        answer = Some(true);
                    }
                    let later = if chosen.from_menu { "Cancel" } else { "Decide later" };
                    if ui.button(later).clicked() {
                        answer = Some(false);
                    }
                });
            });
        if let Some(error) = favorite_error {
            self.fail(error);
        }
        if answer.is_none() {
            let typing = ctx.egui_wants_keyboard_input();
            answer = ctx.input(|i| {
                if i.key_pressed(egui::Key::Enter) && chosen.valid_size() && !typing {
                    Some(true)
                } else if i.key_pressed(egui::Key::Escape) {
                    Some(false)
                } else {
                    None
                }
            });
        }
        match answer {
            Some(true) => self.apply_video_layout(&chosen),
            Some(false) => self.dismiss_video_layout(),
            None if !open => self.dismiss_video_layout(),
            None => self.extra.video_layout = Some(chosen),
        }
    }
}

/// One template in the list: its name, its shape in words and a small picture of the shape.
fn template_row(ui: &mut egui::Ui, chosen: &mut VideoLayoutChooser, t: &Template) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let selected = chosen.custom.is_none() && chosen.template == t.id;
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 3.0, Color32::from_rgb(52, 42, 16));
    } else if response.hovered() {
        painter.rect_filled(rect, 3.0, Color32::from_rgb(44, 44, 48));
    }
    let accent = if selected {
        Color32::from_rgb(250, 190, 40)
    } else {
        Color32::from_rgb(222, 222, 226)
    };
    painter.text(
        rect.left_top() + vec2(10.0, 8.0),
        Align2::LEFT_TOP,
        t.label,
        theme::semibold(14.0),
        accent,
    );
    painter.text(
        rect.left_top() + vec2(10.0, 26.0),
        Align2::LEFT_TOP,
        t.aspect.label(),
        theme::regular(12.0),
        Color32::from_rgb(146, 146, 150),
    );
    let (rw, rh) = t.aspect.ratio();
    let scale = 26.0 / rw.max(rh) as f32;
    let shape = Rect::from_center_size(
        pos2(rect.right() - 28.0, rect.center().y),
        vec2(rw as f32 * scale, rh as f32 * scale),
    );
    painter.rect_stroke(shape, 3.0, Stroke::new(1.2, accent), StrokeKind::Inside);
    if response.clicked() {
        chosen.template = t.id;
        chosen.custom = None;
    }
}

/// The shape of the picture in a box, and its size in words.
fn preview(ui: &mut egui::Ui, chosen: &VideoLayoutChooser) {
    let (w, h) = chosen.size();
    let template = chosen.selected();
    let label = if chosen.custom.is_some() {
        "Custom canvas"
    } else {
        template.label
    };
    let aspect = if chosen.custom.is_some() {
        "Custom".to_owned()
    } else {
        template.aspect.label().to_owned()
    };
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(88.0, 88.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, 4.0, Color32::from_rgb(24, 24, 27));
        let scale = (88.0 / w.max(1) as f32).min(88.0 / h.max(1) as f32) * 0.9;
        let frame = Rect::from_center_size(
            rect.center(),
            vec2((w as f32 * scale).max(8.0), (h as f32 * scale).max(8.0)),
        );
        painter.rect_filled(frame, 2.0, Color32::from_rgb(38, 38, 42));
        painter.rect_stroke(
            frame,
            2.0,
            Stroke::new(1.2, Color32::from_rgb(250, 190, 40)),
            StrokeKind::Inside,
        );
        painter.text(
            frame.center(),
            Align2::CENTER_CENTER,
            &aspect,
            egui::FontId::monospace(12.0),
            Color32::from_rgb(222, 222, 226),
        );
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(label).strong());
            ui.label(
                RichText::new(format!("{w}×{h} · {aspect}"))
                    .monospace()
                    .weak(),
            );
            ui.label(
                RichText::new("Preview shows the canvas aspect ratio")
                    .small()
                    .weak(),
            );
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_starts_at_a_youtube_video_and_moves_with_the_platform() {
        let mut c = VideoLayoutChooser::first_run();
        assert_eq!(
            (c.platform, c.template, c.size()),
            (Platform::YouTube, "yt_video", (1920, 1080))
        );
        c.pick_platform(Platform::Instagram);
        assert_eq!(c.template, "ig_reel");
        assert_eq!(c.size(), (1080, 1920));
        // Picking the platform again keeps the template picked in it.
        c.template = "ig_post";
        c.pick_platform(Platform::Instagram);
        assert_eq!(c.template, "ig_post");
        c.pick_platform(Platform::TikTok);
        assert_eq!(c.template, "tiktok");
        c.quality = Quality::Uhd4k;
        assert_eq!(c.size(), (2160, 3840));
    }

    #[test]
    fn custom_dimensions_and_favorites_round_trip() {
        let mut c = VideoLayoutChooser::matching(2048, 858);
        assert_eq!(c.custom, Some((2048, 858)));
        assert_eq!(c.size(), (2048, 858));
        assert!(c.valid_size());
        c.custom = Some((16384, 16384));
        assert!(!c.valid_size());
        c.pick_platform(Platform::Instagram);
        assert!(c.custom.is_none());
        assert_eq!(
            parse_favorites("2048x858\n2048x858\n0x720\n16384x16384\n1920x1080\n"),
            vec![(2048, 858), (1920, 1080)]
        );
    }

    #[test]
    fn a_project_size_selects_its_own_layout() {
        let c = VideoLayoutChooser::matching(1080, 1350);
        assert_eq!(
            (c.template, c.quality, c.from_menu),
            ("ig_feed", Quality::P1080, true)
        );
        assert_eq!(c.platform, Platform::Instagram);
    }
}
