//! The source viewer of the Edit page: the media chosen in the pool, played and scrubbed on its
//! own (silently), with Match Frame between it and the timeline.

use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use picasso_core::{MediaId, TrackKind};

use crate::app::StudioApp;

/// The longest side of the source viewer's picture.
const SIDE: u32 = 640;

#[derive(Default)]
pub(crate) struct SourceViewer {
    /// The media shown, and the frame of it.
    pub media: Option<MediaId>,
    pub frame: u64,
    pub playing: bool,
    pub looping: bool,
    pub reverse: bool,
    /// Marked source range belongs to the project epoch and specific pool media.
    pub(crate) cut_marks: Option<(u64,MediaId,Option<u64>,Option<u64>)>,
    /// Zoom steps: fit, 150%, 200%, 300% of fit.
    pub zoom: usize,
    /// Frames to move, carried between repaints.
    accum: f32,
    texture: Option<TextureHandle>,
    /// What the picture was made from: media, frame, picture generation.
    key: Option<(MediaId, u64, u64)>,
}

impl StudioApp {
    /// How many frames the source has (a still or generator: its default length).
    pub(crate) fn source_length(&self) -> u64 {
        self.source
            .media
            .and_then(|m| self.project().media(m))
            .map_or(0, |m| m.length.unwrap_or(m.default_duration))
            .max(1)
    }

    /// Follows the pool's choice; plays on while playing.
    pub(crate) fn tick_source(&mut self, ctx: &Context) {
        if self.selected_media != self.source.media {
            self.source.media = self.selected_media;
            self.source.frame = 0;
            self.source.playing = false;
            self.source.accum = 0.0;
        }
        if !self.source.playing {
            return;
        }
        let fps = self.project().fps;
        let rate = fps.num as f32 / fps.den.max(1) as f32;
        self.source.accum += ctx.input(|i| i.stable_dt).min(0.1) * rate;
        let whole = self.source.accum.floor();
        if whole >= 1.0 {
            self.source.accum -= whole;
            let length = self.source_length();
            self.step_source_playback(whole as u64, length);
        }
        ctx.request_repaint();
    }

    /// Moves the source to `frame`, stopping it.
    pub(crate) fn source_go_to(&mut self, frame: u64) {
        self.source.playing = false;
        self.source.frame = frame.min(self.source_length() - 1);
    }

    pub(crate) fn source_toggle_play(&mut self) {
        self.source_play_direction(false);
    }

    pub(crate) fn source_play_direction(&mut self, reverse: bool) {
        if self.source.media.is_none() {
            self.fail("choose a clip in the media pool first");
            return;
        }
        let length = self.source_length();
        if self.source.playing && self.source.reverse == reverse {
            self.source.playing = false;
        } else {
            if reverse && self.source.frame == 0 {
                self.source.frame = length - 1;
            } else if !reverse && self.source.frame + 1 >= length {
                self.source.frame = 0;
            }
            self.source.reverse = reverse;
            self.source.playing = true;
        }
        self.source.accum = 0.0;
    }

    fn step_source_playback(&mut self, frames: u64, length: u64) {
        let length = length.max(1);
        let at = self.source.frame.min(length - 1);
        if self.source.reverse {
            if frames > at {
                if self.source.looping {
                    self.source.frame = (at + length - frames % length) % length;
                } else {
                    self.source.frame = 0;
                    self.source.playing = false;
                }
            } else {
                self.source.frame = at - frames;
            }
        } else if frames >= length - at {
            if self.source.looping {
                self.source.frame = (at + frames % length) % length;
            } else {
                self.source.frame = length - 1;
                self.source.playing = false;
            }
        } else {
            self.source.frame = at + frames;
        }
    }

    pub(crate) fn cycle_source_zoom(&mut self) {
        self.source.zoom = (self.source.zoom + 1) % 4;
    }

    pub(crate) fn source_zoom_menu(&mut self, ui: &mut egui::Ui) {
        for (index, label) in ["Fit", "150% of fit", "200% of fit", "300% of fit"].into_iter().enumerate() {
            if ui.selectable_label(self.source.zoom == index, label).clicked() {
                self.source.zoom = index;
                ui.close();
            }
        }
    }

    pub(crate) fn source_options_menu(&mut self, ui: &mut egui::Ui) {
        if ui.button("Go to source start").clicked() { self.source_go_to(0); ui.close(); }
        if ui.button("Go to source end").clicked() { self.source_go_to(u64::MAX); ui.close(); }
        ui.checkbox(&mut self.source.looping, "Loop source");
        ui.separator();
        self.source_zoom_menu(ui);
    }

    pub(crate) fn source_zoom_label(&self) -> &'static str {
        ["Fit", "150%", "200%", "300%"][self.source.zoom.min(3)]
    }

    pub(crate) fn source_picture_rect(&self, area: egui::Rect, aspect: f32) -> egui::Rect {
        let fit = if area.width() / area.height().max(1.0) > aspect {
            egui::vec2(area.height() * aspect, area.height())
        } else {
            egui::vec2(area.width(), area.width() / aspect.max(0.001))
        };
        let zoom = [1.0, 1.5, 2.0, 3.0][self.source.zoom.min(3)];
        egui::Rect::from_center_size(area.center(), fit * zoom)
    }

    /// The source viewer's picture, made again when the frame or the media changed, or when a
    /// picture of its own arrives. Its videos are decoded apart from the timeline's
    /// ([`picasso_render::MediaCache::for_source_viewer`]), so a playing timeline neither takes
    /// its picture away nor makes it draw again on every frame.
    pub(crate) fn source_texture(&mut self, ctx: &Context) -> Option<TextureId> {
        let media = self.source.media?;
        let key = (media, self.source.frame, self.cache.source_generation());
        if self.source.key == Some(key) {
            return self.source.texture.as_ref().map(TextureHandle::id);
        }
        let item = self.project().media(media)?.clone();
        let (pw, ph) = (self.project().width.max(1), self.project().height.max(1));
        let scale = SIDE as f32 / pw.max(ph) as f32;
        let (w, h) = (
            ((pw as f32 * scale) as u32).max(16),
            ((ph as f32 * scale) as u32).max(16),
        );
        let frame = picasso_render::render_media_frame(
            self.project(),
            &item,
            &self.cache.for_source_viewer(),
            self.source.frame,
            w,
            h,
        )
        .ok()?;
        let image = ColorImage::from_rgba_unmultiplied(
            [frame.width as usize, frame.height as usize],
            &frame.rgba,
        );
        match &mut self.source.texture {
            Some(t) => t.set(image, TextureOptions::LINEAR),
            None => {
                self.source.texture =
                    Some(ctx.load_texture("source_viewer", image, TextureOptions::LINEAR));
            }
        }
        self.source.key = Some(key);
        self.source.texture.as_ref().map(TextureHandle::id)
    }

    /// Match Frame from the timeline: the source viewer shows the media of the clip at the
    /// playhead, at the frame the timeline shows.
    pub(crate) fn match_frame_to_source(&mut self) {
        let at = self.playhead;
        let project = self.project();
        let clip = self
            .current_clip()
            .and_then(|id| project.clip(id))
            .map(|(_, c)| c)
            .or_else(|| {
                project
                    .tracks
                    .iter()
                    .filter(|t| t.kind == TrackKind::Audio)
                    .find_map(|t| picasso_core::Project::clip_at(t, at))
            })
            .map(|c| (c.media, c.source_frame_at(at)));
        let Some((media, frame)) = clip else {
            self.fail("there is no clip at the playhead");
            return;
        };
        self.selected_media = Some(media);
        self.source.media = Some(media);
        self.source_go_to(frame);
        self.page = crate::app::Page::Edit;
    }

    /// Match Frame from the source: the playhead goes to where the timeline shows the source's
    /// frame, in the first clip of that media that holds it.
    pub(crate) fn match_frame_to_timeline(&mut self) {
        let Some(media) = self.source.media else {
            self.fail("choose a clip in the media pool first");
            return;
        };
        let wanted = self.source.frame;
        let found = self
            .project()
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.media == media && !c.freeze && !c.reverse)
            .find_map(|c| {
                let span = c.source_span();
                (wanted >= c.source_in && wanted < c.source_in + span).then(|| {
                    // From the source frame back to the timeline frame, at the clip's speed.
                    let along = ((wanted - c.source_in) as f64 / f64::from(c.speed.max(0.01)))
                        .floor() as u64;
                    (c.start + along.min(c.duration.saturating_sub(1)), c.id)
                })
            });
        match found {
            Some((frame, clip)) => {
                self.go_to(frame);
                self.select_only(clip);
            }
            None => self.fail("that frame of the clip is not on the timeline"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_transport_reverses_wraps_and_zooms_independently_of_timeline() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.load_demo();
        app.selected_media = app.project().media.first().map(|m| m.id);
        app.tick_source(&ctx);
        assert!(app.source.media.is_some());
        app.go_to(12);
        app.source_go_to(6);
        app.source_play_direction(true);
        assert!(app.source.playing && app.source.reverse);
        let length = app.source_length();
        app.step_source_playback(2, length);
        assert_eq!(app.source.frame, 4);
        app.step_source_playback(5, length);
        assert_eq!(app.source.frame, 0);
        assert!(!app.source.playing);
        app.source_play_direction(true);
        assert_eq!(app.source.frame, length - 1);
        app.source.looping = true;
        app.source_go_to(1);
        app.source_play_direction(true);
        app.step_source_playback(3, length);
        assert_eq!(app.source.frame, length - 2);
        app.source_play_direction(false);
        assert!(!app.source.reverse && app.source.playing);
        app.step_source_playback(3, length);
        assert_eq!(app.source.frame, 1);
        assert_eq!(app.playhead, 12);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 180.0));
        assert_eq!(app.source_picture_rect(rect, 16.0 / 9.0), rect);
        app.cycle_source_zoom();
        assert_eq!(app.source_picture_rect(rect, 16.0 / 9.0).width(), 480.0);
        for _ in 0..3 { app.cycle_source_zoom(); }
        assert_eq!(app.source_picture_rect(rect, 16.0 / 9.0), rect);
    }
}
