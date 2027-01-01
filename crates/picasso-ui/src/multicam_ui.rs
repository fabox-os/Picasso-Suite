//! Multicam clips: synchronise cameras by embedded timecode, their recorded sound or manual
//! offsets, then cut between synchronized live angle previews without leaving the timeline.

use egui::{
    pos2, Color32, ColorImage, Context, Rect, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions,
};
use picasso_core::{
    Angle, Command, MediaId, MediaSource, Multicam, Outcome, TrackKind, MAX_ANGLES,
};
use picasso_render::MediaCache;
use std::collections::HashMap;

use crate::app::StudioApp;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};

#[cfg(not(target_arch = "wasm32"))]
const MAX_WAVE_SECONDS: f64 = 60.0;

/// The New Multicam Clip window: a name, and each video of the media pool with a tick and the
/// frame of it that shows the sync moment.
pub(crate) struct NewMulticam {
    epoch: u64,
    name: String,
    picks: Vec<(MediaId, String, bool, i64)>,
    note: String,
    #[cfg(not(target_arch = "wasm32"))]
    work: Option<SyncWork>,
}

#[cfg(not(target_arch = "wasm32"))]
type SyncResult = Result<Vec<(MediaId, i64)>, String>;

#[cfg(not(target_arch = "wasm32"))]
struct SyncWork {
    result: mpsc::Receiver<SyncResult>,
    cancel: Arc<AtomicBool>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for SyncWork {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl NewMulticam {
    fn angles(&self) -> Vec<(MediaId, i64)> {
        self.picks
            .iter()
            .filter(|p| p.2)
            .map(|p| (p.0, p.3))
            .collect()
    }

    fn busy(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.work.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    fn apply_offsets(
        &mut self,
        project: &picasso_core::Project,
        angles: Vec<(MediaId, i64)>,
        method: &str,
    ) {
        let mc = Multicam {
            id: 0,
            name: String::new(),
            angles: angles
                .iter()
                .map(|&(media, offset)| Angle { media, offset })
                .collect(),
        };
        if let Some((_, span)) = mc.common_range(project) {
            for (id, _, used, offset) in &mut self.picks {
                if *used {
                    if let Some((_, value)) = angles.iter().find(|(media, _)| media == id) {
                        *offset = *value;
                    }
                }
            }
            self.note = format!("{method}: synchronized · {} common frames", span);
        } else {
            self.note =
                "The synchronized cameras have no common footage; no offsets changed.".into();
        }
    }
}

/// An independent video pool for the multicam viewer. It cannot interrupt the source view or
/// the timeline's decode requests. Closing the window drops the pool and its background readers.
struct AnglePreview {
    epoch: u64,
    multicam: u64,
    cache: MediaCache,
    textures: HashMap<MediaId, (u64, u64, TextureHandle)>,
}

/// The state of both windows.
#[derive(Default)]
pub(crate) struct MulticamUi {
    pub viewer: bool,
    pub selected: Option<u64>,
    pub creating: Option<NewMulticam>,
    switch_sound: bool,
    preview: Option<AnglePreview>,
}

#[cfg(not(target_arch = "wasm32"))]
struct SyncCamera {
    media: MediaId,
    name: String,
    path: String,
    length: u64,
}

#[cfg(not(target_arch = "wasm32"))]
fn sync_camera_waveforms(
    cameras: &[SyncCamera],
    fps: picasso_core::Fps,
    cancel: &AtomicBool,
) -> SyncResult {
    use picasso_core::sync::{best_lag, SYNC_RATE};
    let decode = |cam: &SyncCamera| {
        if cancel.load(Ordering::Relaxed) {
            return Err("Waveform sync cancelled.".into());
        }
        let seconds = (cam.length as f64 / fps.as_f64()).min(MAX_WAVE_SECONDS);
        crate::waveform_align::clip_sound(&cam.path, 0.0, seconds)
    };
    let anchor = cameras.first().ok_or("Choose at least two cameras")?;
    let reference = decode(anchor)?;
    // One anchor and one other recording in memory at a time; FFTs are on the worker.
    let mut starts = vec![0i64];
    for cam in cameras.iter().skip(1) {
        let samples = decode(cam)?;
        let lag = best_lag(&reference, &samples).ok_or_else(|| {
            format!(
                "Could not reliably match {} to {}; no offsets changed.",
                cam.name, anchor.name
            )
        })?;
        let common = if lag.samples >= 0 {
            reference
                .len()
                .saturating_sub(lag.samples as usize)
                .min(samples.len())
        } else {
            samples
                .len()
                .saturating_sub(lag.samples.unsigned_abs() as usize)
                .min(reference.len())
        };
        if common < SYNC_RATE as usize / 2 {
            return Err(format!(
                "{} and {} share less than half a second of audio; no offsets changed.",
                cam.name, anchor.name
            ));
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Waveform sync cancelled.".into());
        }
        let frames = (lag.samples as f64 * fps.as_f64() / f64::from(SYNC_RATE)).round() as i64;
        starts.push(frames);
    }
    let offsets = picasso_core::multicam::offsets_from_starts(&starts)
        .ok_or("Camera offsets were outside the supported range")?;
    Ok(cameras
        .iter()
        .zip(offsets)
        .map(|(cam, offset)| (cam.media, offset))
        .collect())
}

impl StudioApp {
    /// Opens the New Multicam Clip window with every video of the pool ticked (up to 16).
    pub(crate) fn open_new_multicam(&mut self) {
        let picks: Vec<(MediaId, String, bool, i64)> = self
            .project()
            .media
            .iter()
            .filter(|m| matches!(m.source, MediaSource::Video { .. }))
            .enumerate()
            .map(|(i, m)| (m.id, m.name.clone(), i < MAX_ANGLES, 0))
            .collect();
        if picks.len() < 2 {
            self.fail("a multicam clip needs two videos in the media pool");
            return;
        }
        let name = format!("Multicam {}", self.project().multicams.len() + 1);
        self.multicam.creating = Some(NewMulticam {
            epoch: self.epoch,
            name,
            picks,
            note: "Choose a synchronization method, or set offsets manually.".into(),
            #[cfg(not(target_arch = "wasm32"))]
            work: None,
        });
    }

    pub(crate) fn toggle_multicam_viewer(&mut self) {
        self.multicam.viewer = !self.multicam.viewer;
        if self.multicam.viewer && self.multicam.selected.is_none() {
            self.multicam.selected = self.project().multicams.first().map(|m| m.id);
        }
        if !self.multicam.viewer {
            self.multicam.preview = None;
        }
    }

    pub(crate) fn multicam_windows(&mut self, ctx: &Context) {
        self.new_multicam_window(ctx);
        self.multicam_viewer_window(ctx);
    }

    fn new_multicam_window(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.multicam.creating.take() else {
            return;
        };
        if dialog.epoch != self.epoch {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(work) = &dialog.work {
            let finished = match work.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Waveform worker ended unexpectedly.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = finished {
                dialog.work = None;
                match result {
                    Ok(angles) => dialog.apply_offsets(self.project(), angles, "Waveform"),
                    Err(error) => dialog.note = error,
                }
            }
        }
        let mut open = true;
        let mut done = None;
        let mut timecode = false;
        let mut waveform = false;
        let mut cancel_sync = false;
        let busy = dialog.busy();
        let chosen = dialog.picks.iter().filter(|p| p.2).count();
        let valid = (2..=MAX_ANGLES).contains(&chosen);
        egui::Window::new("New Multicam Clip")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(430.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut dialog.name);
                });
                ui.separator();
                ui.label(egui::RichText::new("Synchronization").strong());
                ui.horizontal_wrapped(|ui| {
                    timecode = ui
                        .add_enabled(valid && !busy, egui::Button::new("Match timecode"))
                        .on_hover_text("Uses the recorded start timecode of every chosen camera")
                        .clicked();
                    waveform = ui
                        .add_enabled(
                            valid && !busy && cfg!(not(target_arch = "wasm32")),
                            egui::Button::new("Match waveform"),
                        )
                        .on_hover_text("Compares the first minute of each camera's recorded sound")
                        .clicked();
                    if busy {
                        ui.spinner();
                        cancel_sync = ui.button("Stop").clicked();
                    }
                });
                ui.label(&dialog.note);
                ui.separator();
                ui.label("Cameras · frame of each that shows the same moment");
                ui.add_enabled_ui(!busy, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(280.0)
                        .show(ui, |ui| {
                            egui::Grid::new("new_multicam")
                                .striped(true)
                                .show(ui, |ui| {
                                    for (_, name, used, offset) in &mut dialog.picks {
                                        ui.checkbox(used, name.as_str());
                                        ui.add(
                                            egui::DragValue::new(offset)
                                                .range(
                                                    -picasso_core::multicam::MAX_ANGLE_OFFSET
                                                        ..=picasso_core::multicam::MAX_ANGLE_OFFSET,
                                                )
                                                .suffix(" fr"),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(format!("{chosen} / {MAX_ANGLES} cameras"));
                    if ui
                        .add_enabled(valid && !busy, egui::Button::new("Create"))
                        .clicked()
                    {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        done = Some(false);
                    }
                });
            });
        if done == Some(true) {
            let angles = dialog.angles();
            let made = self.run(Command::CreateMulticam {
                name: dialog.name.clone(),
                angles,
            });
            if made.is_some() {
                self.multicam.selected = self.project().multicams.last().map(|m| m.id);
                self.multicam.viewer = true;
                self.info("Multicam clip made; place it on the timeline from the Multicam window");
            } else {
                self.multicam.creating = Some(dialog);
            }
        } else if open && done.is_none() {
            if timecode {
                let media: Vec<_> = dialog.angles().into_iter().map(|(id, _)| id).collect();
                if let Some(offsets) =
                    picasso_core::multicam::timecode_offsets(self.project(), &media)
                {
                    dialog.apply_offsets(
                        self.project(),
                        media.into_iter().zip(offsets).collect(),
                        "Timecode",
                    );
                } else {
                    dialog.note = "Missing or invalid timecodes, or no overlapping camera footage; no offsets changed.".into();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                if cancel_sync {
                    dialog.work = None;
                    dialog.note = "Waveform sync cancelled.".into();
                }
                if waveform {
                    self.start_multicam_waveform(ctx, &mut dialog);
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = (cancel_sync, waveform);
            }
            self.multicam.creating = Some(dialog);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_multicam_waveform(&self, ctx: &Context, dialog: &mut NewMulticam) {
        let cameras: Option<Vec<_>> = dialog
            .angles()
            .into_iter()
            .map(|(id, _)| {
                let item = self.project().media(id)?;
                let MediaSource::Video { path } = &item.source else {
                    return None;
                };
                Some(SyncCamera {
                    media: id,
                    name: item.name.clone(),
                    path: path.clone(),
                    length: item.length?,
                })
            })
            .collect();
        let Some(cameras) = cameras else {
            dialog.note = "Every camera needs a readable video with a known duration.".into();
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let fps = self.project().fps;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = sync_camera_waveforms(&cameras, fps, &worker_cancel);
            let _ = sender.send(result);
            ctx.request_repaint();
        });
        dialog.work = Some(SyncWork {
            result: receiver,
            cancel,
        });
        dialog.note = "Comparing the cameras' recorded sound…".into();
    }

    /// The angle the timeline shows at the playhead and its sync-relative frame.
    fn shown_angle(&self, mc: &Multicam) -> Option<(usize, i64)> {
        let at = self.playhead;
        self.project()
            .tracks
            .iter()
            .rev()
            .filter(|t| t.kind == TrackKind::Video)
            .flat_map(|t| t.clips.iter())
            .find(|c| c.contains(at) && mc.angle_of(c.media).is_some())
            .and_then(|c| {
                let angle = mc.angle_of(c.media)?;
                Some((
                    angle,
                    c.source_frame_at(at) as i64 - mc.angles[angle].offset,
                ))
            })
    }

    /// Switches to `angle` at the playhead, optionally changing the linked sound too.
    pub(crate) fn switch_angle(&mut self, multicam: u64, angle: usize) {
        let at = self.playhead;
        let command = if self.multicam.switch_sound {
            Command::SwitchAngleWithSound {
                multicam,
                angle,
                at,
            }
        } else {
            Command::SwitchAngle {
                multicam,
                angle,
                at,
            }
        };
        if self.run(command).is_some() {
            self.info(format!("Angle {}", angle + 1));
        }
    }

    fn place_multicam(&mut self, mc: &Multicam) {
        let Some((_, duration)) = mc.common_range(self.project()) else {
            self.fail("the cameras have no common footage");
            return;
        };
        let Some(track) = self
            .project()
            .tracks
            .iter()
            .find(|t| {
                t.kind == TrackKind::Video
                    && !t.locked
                    && self
                        .project()
                        .can_place(t.id, self.playhead, duration, None)
            })
            .map(|t| t.id)
        else {
            self.fail("there is no free video track at the playhead for the shared footage");
            return;
        };
        self.run(Command::PlaceMulticam {
            multicam: mc.id,
            track,
            start: self.playhead,
        });
    }

    fn angle_previews(
        &mut self,
        ctx: &Context,
        mc: &Multicam,
        sync: i64,
    ) -> Vec<Option<egui::TextureId>> {
        let mut preview = self
            .multicam
            .preview
            .take()
            .filter(|p| p.epoch == self.epoch && p.multicam == mc.id)
            .unwrap_or_else(|| AnglePreview {
                epoch: self.epoch,
                multicam: mc.id,
                cache: crate::video::new_cache(ctx).with_reduction(8),
                textures: HashMap::new(),
            });
        let generation = preview.cache.video_generation();
        let mut ids = Vec::new();
        for (i, angle) in mc.angles.iter().enumerate() {
            let Some(frame) = mc.frame_for_angle(self.project(), i, sync) else {
                ids.push(None);
                continue;
            };
            let Some(media) = self.project().media(angle.media) else {
                ids.push(None);
                continue;
            };
            if preview
                .textures
                .get(&angle.media)
                .is_none_or(|(f, g, _)| *f != frame || *g != generation)
            {
                if let Ok(picture) = picasso_render::render_media_frame(
                    self.project(),
                    media,
                    &preview.cache,
                    frame,
                    264,
                    148,
                ) {
                    let image = ColorImage::from_rgba_unmultiplied(
                        [picture.width as usize, picture.height as usize],
                        &picture.rgba,
                    );
                    match preview.textures.get_mut(&angle.media) {
                        Some((f, g, texture)) => {
                            texture.set(image, TextureOptions::LINEAR);
                            *f = frame;
                            *g = generation;
                        }
                        None => {
                            preview.textures.insert(
                                angle.media,
                                (
                                    frame,
                                    generation,
                                    ctx.load_texture(
                                        format!("multicam-{}-{}", mc.id, i),
                                        image,
                                        TextureOptions::LINEAR,
                                    ),
                                ),
                            );
                        }
                    }
                }
            }
            ids.push(
                preview
                    .textures
                    .get(&angle.media)
                    .map(|(_, _, tex)| tex.id()),
            );
        }
        self.multicam.preview = Some(preview);
        ids
    }

    fn multicam_viewer_window(&mut self, ctx: &Context) {
        if !self.multicam.viewer {
            self.multicam.preview = None;
            return;
        }
        let multicams: Vec<(u64, String)> = self
            .project()
            .multicams
            .iter()
            .map(|m| (m.id, m.name.clone()))
            .collect();
        let selected = self
            .multicam
            .selected
            .filter(|id| multicams.iter().any(|m| m.0 == *id))
            .or_else(|| multicams.first().map(|m| m.0));
        self.multicam.selected = selected;
        let mc = selected.and_then(|id| {
            self.project()
                .multicams
                .iter()
                .find(|m| m.id == id)
                .cloned()
        });
        let mut open = true;
        let mut choose = None;
        let mut sync = None;
        let mut place = false;
        let mut delete = false;
        let mut new = false;
        let shown = mc.as_ref().and_then(|m| self.shown_angle(m));
        let preview_sync = shown.map(|(_, sync)| sync).or_else(|| {
            mc.as_ref()?
                .common_range(self.project())
                .map(|(sync, _)| sync)
        });
        let thumbs = match (&mc, preview_sync) {
            (Some(mc), Some(sync)) => self.angle_previews(ctx, mc, sync),
            _ => {
                self.multicam.preview = None;
                Vec::new()
            }
        };
        egui::Window::new("Multicam")
            .open(&mut open)
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("multicam_pick")
                        .selected_text(
                            mc.as_ref()
                                .map_or("No multicam clip".to_string(), |m| m.name.clone()),
                        )
                        .show_ui(ui, |ui| {
                            for (id, name) in &multicams {
                                ui.selectable_value(&mut self.multicam.selected, Some(*id), name);
                            }
                        });
                    if ui.button("New...").clicked() {
                        new = true;
                    }
                    if let Some(mc) = &mc {
                        place = ui
                            .add_enabled(
                                mc.common_range(self.project()).is_some(),
                                egui::Button::new("Place on Timeline"),
                            )
                            .clicked();
                        delete = ui.button("Delete").clicked();
                    }
                });
                let Some(mc) = &mc else {
                    ui.label("Make a multicam clip from the videos of the media pool.");
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.multicam.switch_sound, false, "Picture only")
                        .on_hover_text("Keeps the linked camera sound");
                    ui.selectable_value(&mut self.multicam.switch_sound, true, "Picture + sound")
                        .on_hover_text("Switch the linked camera sound together with the picture");
                });
                ui.label("Play or scrub, then click an angle (or press 1 to 9) to cut.");
                if shown.is_none() {
                    ui.label("Place the multicam on the timeline to switch angles.");
                }
                ui.separator();
                let size = egui::vec2(132.0, 74.0);
                ui.horizontal_wrapped(|ui| {
                    for (i, angle) in mc.angles.iter().enumerate() {
                        ui.vertical(|ui| {
                            let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                            ui.painter()
                                .rect_filled(rect, 2.0, Color32::from_rgb(16, 16, 18));
                            if let Some(Some(tex)) = thumbs.get(i) {
                                ui.painter().image(
                                    *tex,
                                    rect,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                crate::i18n::paint_text(
                                    &ui.painter(),
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "No footage",
                                    egui::FontId::proportional(11.0),
                                    Color32::GRAY,
                                );
                            }
                            let live = shown.is_some_and(|(active, _)| active == i);
                            ui.painter().rect_stroke(
                                rect,
                                2.0,
                                if live {
                                    Stroke::new(2.5, Color32::from_rgb(226, 62, 52))
                                } else {
                                    Stroke::new(1.0, Color32::from_gray(90))
                                },
                                StrokeKind::Inside,
                            );
                            crate::i18n::paint_text(
                                &ui.painter(),
                                rect.left_top() + egui::vec2(5.0, 3.0),
                                egui::Align2::LEFT_TOP,
                                format!("{}", i + 1),
                                egui::FontId::proportional(14.0),
                                Color32::WHITE,
                            );
                            if shown.is_some()
                                && r.on_hover_text("Cut to this angle at the playhead")
                                    .clicked()
                            {
                                choose = Some(i);
                            }
                            let name = self
                                .project()
                                .media(angle.media)
                                .map_or(String::new(), |m| m.name.clone());
                            ui.label(egui::RichText::new(name).small());
                            let mut offset = angle.offset;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut offset)
                                        .range(
                                            -picasso_core::multicam::MAX_ANGLE_OFFSET
                                                ..=picasso_core::multicam::MAX_ANGLE_OFFSET,
                                        )
                                        .prefix("sync ")
                                        .suffix(" fr"),
                                )
                                .changed()
                            {
                                sync = Some((i, offset));
                            }
                        });
                    }
                });
            });
        if choose.is_none() && shown.is_some() && !ctx.egui_wants_keyboard_input() {
            let keys = [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
                egui::Key::Num5,
                egui::Key::Num6,
                egui::Key::Num7,
                egui::Key::Num8,
                egui::Key::Num9,
            ];
            let count = mc.as_ref().map_or(0, |m| m.angles.len());
            choose = keys
                .iter()
                .take(count)
                .position(|k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, *k)));
        }
        self.multicam.viewer = open;
        if !open {
            self.multicam.preview = None;
        }
        if new {
            self.open_new_multicam();
        }
        let Some(mc) = mc else {
            return;
        };
        if let Some(angle) = choose {
            self.switch_angle(mc.id, angle);
        }
        if let Some((angle, offset)) = sync {
            self.run_gesture(
                ctx,
                Command::SetAngleOffset {
                    multicam: mc.id,
                    angle,
                    offset,
                },
            );
        }
        if place {
            self.place_multicam(&mc);
        }
        if delete
            && matches!(
                self.run(Command::DeleteMulticam { id: mc.id }),
                Some(Outcome::Nothing)
            )
        {
            self.multicam.selected = None;
            self.multicam.preview = None;
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn multicam_real_camera_waveform_and_playhead_preview_sync() {
        use picasso_core::{Fps, Project};
        use std::{
            path::PathBuf,
            process::Command as Process,
            time::{Duration, Instant, SystemTime, UNIX_EPOCH},
        };
        let dir = std::env::temp_dir().join(format!(
            "picasso-multicam-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let fixture = Fixture(dir);
        let a = fixture.0.join("wide.mov");
        let b = fixture.0.join("close.mov");
        // Two genuine camera files: a red wide camera starts 1.5 seconds before the blue camera.
        // Their audio contains the same nonperiodic synthetic noise at different levels.
        let make = Process::new("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=320x180:r=24:d=6",
                "-f",
                "lavfi",
                "-i",
                "anoisesrc=d=6:c=pink:r=48000:seed=5",
                "-c:v",
                "mpeg4",
                "-c:a",
                "pcm_s16le",
                "-shortest",
            ])
            .arg(&a)
            .status();
        if !make.is_ok_and(|s| s.success()) {
            return;
        }
        let ok = Process::new("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=320x180:r=24:d=4",
                "-ss",
                "1.5",
                "-i",
            ])
            .arg(&a)
            .args([
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-af",
                "volume=0.4",
                "-c:v",
                "mpeg4",
                "-c:a",
                "pcm_s16le",
                "-t",
                "4",
                "-shortest",
            ])
            .arg(&b)
            .status()
            .unwrap();
        assert!(ok.success());
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.replace_session(Project::new("real multicam"), None);
        assert_eq!(app.project().fps, Fps::FPS_24);
        let add = |app: &mut StudioApp, path: &std::path::Path, n: u64| {
            let Outcome::Media(media) = app
                .session
                .dispatch(Command::AddMedia {
                    name: path.file_name().unwrap().to_string_lossy().to_string(),
                    source: MediaSource::Video {
                        path: path.to_string_lossy().into_owned(),
                    },
                    length: Some(n),
                    default_duration: n,
                })
                .unwrap()
            else {
                panic!("media")
            };
            media
        };
        let wide = add(&mut app, &a, 144);
        let close = add(&mut app, &b, 96);
        let cameras = [
            SyncCamera {
                media: wide,
                name: "wide".into(),
                path: a.to_string_lossy().into_owned(),
                length: 144,
            },
            SyncCamera {
                media: close,
                name: "close".into(),
                path: b.to_string_lossy().into_owned(),
                length: 96,
            },
        ];
        let offsets = sync_camera_waveforms(&cameras, Fps::FPS_24, &AtomicBool::new(false))
            .expect("actual camera audio match");
        assert_eq!(offsets, vec![(wide, 36), (close, 0)]);
        assert!(sync_camera_waveforms(&cameras, Fps::FPS_24, &AtomicBool::new(true)).is_err());
        app.open_new_multicam();
        let mut dialog = app.multicam.creating.take().expect("dialog");
        dialog.apply_offsets(app.project(), offsets, "Waveform");
        assert_eq!(dialog.angles(), vec![(wide, 36), (close, 0)]);
        app.session
            .dispatch(Command::CreateMulticam {
                name: dialog.name.clone(),
                angles: dialog.angles(),
            })
            .unwrap();
        let mc = app.project().multicams[0].clone();
        app.multicam.viewer = true;
        app.multicam.selected = Some(mc.id);
        app.place_multicam(&mc);
        app.go_to(24);
        assert_eq!(app.shown_angle(&mc), Some((0, 24)));
        assert_eq!(mc.frame_for_angle(app.project(), 0, 24), Some(60));
        assert_eq!(mc.frame_for_angle(app.project(), 1, 24), Some(24));
        // Exercise the real angle window: it requests decoded frames from an independent pool
        // and uploads textures. Wait for both video decoders, not merely static thumbnails.
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut red = false;
        let mut blue = false;
        while Instant::now() < deadline && !(red && blue) {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                app.multicam_viewer_window(&ui.ctx().clone())
            });
            let preview = app.multicam.preview.as_ref().expect("preview pool");
            let (f, _, wide_tex) = preview.textures.get(&wide).expect("wide texture");
            assert_eq!(*f, 60);
            let (f, _, close_tex) = preview.textures.get(&close).expect("close texture");
            assert_eq!(*f, 24);
            for (id, deltas) in &output.textures_delta.set {
                let Some(delta) = deltas.last() else {
                    continue;
                };
                let egui::ImageData::Color(image) = &delta.image;
                let pixel = image.pixels[image.size[0] * (image.size[1] / 2) + image.size[0] / 2];
                if *id == wide_tex.id() && pixel.r() > 150 && pixel.b() < 60 {
                    red = true;
                }
                if *id == close_tex.id() && pixel.b() > 150 && pixel.r() < 60 {
                    blue = true;
                }
            }
            output.textures_delta.clear();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            red && blue,
            "both actual camera images have reached the viewer: red={red}, blue={blue}"
        );
        app.multicam.switch_sound = true;
        app.switch_angle(mc.id, 1);
        assert_eq!(app.shown_angle(&mc), Some((1, 24)));
        app.go_to(48);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.multicam_viewer_window(&ui.ctx().clone())
        });
        output.textures_delta.clear();
        let preview = app.multicam.preview.as_ref().unwrap();
        assert_eq!(preview.textures.get(&wide).unwrap().0, 84);
        assert_eq!(preview.textures.get(&close).unwrap().0, 48);
        assert!(app.session.undo());
        assert_eq!(app.shown_angle(&mc), Some((0, 48)));
        app.toggle_multicam_viewer();
        assert!(app.multicam.preview.is_none());
    }
}
