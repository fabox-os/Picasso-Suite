//! Explicit, offline AI foreground matte on a still or short exact frame range. Results are saved as raster power
//! windows; neither the model file nor any network service is needed to play/export them.
use super::*;

#[derive(Default)]
pub(super) struct SubjectMatte {
    #[cfg(not(target_arch = "wasm32"))]
    model: Option<std::path::PathBuf>,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    face_runtime: Option<std::path::PathBuf>,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    face_model: Option<std::path::PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Option<Pending>,
    #[cfg(not(target_arch = "wasm32"))]
    range_pending: Option<RangePending>,

    status: Option<String>,
}
#[cfg(not(target_arch = "wasm32"))]
struct Pending {
    title: &'static str,
    stamp: (u64, u64, picasso_core::ClipId, u64),
    result: Receiver<Result<Vec<u8>, String>>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct RangePending {
    stamp: (u64, u64, picasso_core::ClipId),
    start: u64,
    count: usize,
    face: bool,
    progress: Arc<std::sync::atomic::AtomicUsize>,
    result: Receiver<Result<Vec<Vec<u8>>, String>>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for RangePending {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl StudioApp {
    #[cfg(not(target_arch = "wasm32"))]
    fn begin_subject_matte(&mut self, ctx: &Context, face: bool) {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        let runtime = self.color.subject_matte.face_runtime.clone();
        let model = if face {
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            {
                if runtime.is_none() {
                    return;
                }
                self.color.subject_matte.face_model.clone()
            }
            #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
            {
                None
            }
        } else {
            self.color.subject_matte.model.clone()
        };
        let Some(model) = model else {
            return;
        };
        let Some(id) = self.current_clip() else {
            return;
        };
        let Some((track, clip)) = self.project().clip(id) else {
            return;
        };
        if track.kind != picasso_core::TrackKind::Video
            || clip.node_count() >= picasso_core::MAX_NODES
            || self.project().media(clip.media).is_none_or(|m| {
                !matches!(
                    m.source,
                    picasso_core::MediaSource::Image { .. }
                        | picasso_core::MediaSource::Video { .. }
                )
            })
        {
            self.color.subject_matte.status =
                Some("Select an ordinary image or video clip with space for a new node".into());
            return;
        }
        // Decode the exact footage in the coordinates used by the grade, before creative
        // effects and placement. Never analyse another overlapping timeline clip or a stale preview.
        let mut raw = clip.clone();
        raw.grade = ColorGrade::default();
        raw.nodes.clear();
        raw.effects.clear();
        raw.ofx_effects.clear();
        raw.spectra_branch = None;
        raw.transform = Default::default();
        raw.keyframes.clear();
        raw.stabilization = Default::default();
        raw.tracking_data.clear();
        raw.opacity = 1.;
        raw.enabled = true;
        let (w, h) = (self.project().width.max(1), self.project().height.max(1));
        let long = w.max(h);
        let width = ((w as u64 * 640) / long as u64).max(1) as u32;
        let height = ((h as u64 * 640) / long as u64).max(1) as u32;
        let Ok((frame, true)) = picasso_render::render_clip_thumbnail_exact(
            self.project(),
            &raw,
            &self.cache.for_thumbnails(),
            self.playhead,
            width,
            height,
        ) else {
            self.color.subject_matte.status =
                Some("Wait for the exact source frame to decode, then try again".into());
            return;
        };
        let Ok(exe) = std::env::current_exe() else {
            self.color.subject_matte.status =
                Some("Cannot locate the local segmentation worker".into());
            return;
        };
        let stamp = (self.epoch, self.session.revision(), id, self.playhead);
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancelled = cancel.clone();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let launch = std::thread::Builder::new()
            .name("Picasso subject matte".into())
            .spawn(move || {
                let result = if face {
                    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
                    {
                        if let Some(runtime) = runtime {
                            picasso_segment::run_face_matte(
                                &exe,
                                &runtime,
                                &model,
                                &frame.rgba,
                                frame.width,
                                frame.height,
                                std::time::Duration::from_secs(90),
                                &cancelled,
                            )
                        } else {
                            Err("Choose the verified MediaPipe runtime".into())
                        }
                    }
                    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
                    {
                        Err("Face retouch analysis currently supports Linux x86-64".into())
                    }
                } else {
                    picasso_segment::run(
                        &exe,
                        &model,
                        &frame.rgba,
                        frame.width,
                        frame.height,
                        std::time::Duration::from_secs(90),
                        &cancelled,
                    )
                };
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        if let Err(e) = launch {
            self.color.subject_matte.status = Some(e.to_string());
            return;
        }
        self.playing = false;
        self.color.subject_matte.pending = Some(Pending {
            title: if face {
                "Face Retouch"
            } else {
                "Subject Matte"
            },
            stamp,
            result: rx,
            cancel,
        });
        self.color.subject_matte.status = Some(
            if face {
                "Analysing face landmarks locally…"
            } else {
                "Analysing the selected frame locally…"
            }
            .into(),
        );
    }

    pub(super) fn poll_subject_matte(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.poll_subject_range();
            let Some(pending) = self.color.subject_matte.pending.as_ref() else {
                return;
            };
            let answer = match pending.result.try_recv() {
                Ok(r) => r,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("Local segmentation worker ended unexpectedly".into()),
            };
            let stamp = pending.stamp;
            let title = pending.title;
            self.color.subject_matte.pending = None;
            if stamp.0 != self.epoch
                || stamp.1 != self.session.revision()
                || self.current_clip() != Some(stamp.2)
                || self.playhead != stamp.3
            {
                self.color.subject_matte.status =
                    Some("The project or frame changed; regenerate the matte".into());
                return;
            }
            match answer {
                Ok(data) => self.commit_static_matte(stamp.2, data, title),
                Err(e) => self.color.subject_matte.status = Some(e),
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn begin_subject_range(&mut self, ctx: &Context, face: bool) {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        let runtime = self.color.subject_matte.face_runtime.clone();
        let model = if face {
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            {
                if runtime.is_none() {
                    return;
                }
                self.color.subject_matte.face_model.clone()
            }
            #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
            {
                None
            }
        } else {
            self.color.subject_matte.model.clone()
        };
        let Some(model) = model else {
            return;
        };
        let Some(id) = self.current_clip() else {
            return;
        };
        let Some((track, clip)) = self.project().clip(id) else {
            return;
        };
        if track.kind != picasso_core::TrackKind::Video
            || clip.node_count() >= picasso_core::MAX_NODES
            || clip.freeze
            || (clip.speed - 1.).abs() > 1e-6
            || !self
                .project()
                .media(clip.media)
                .is_some_and(|m| matches!(m.source, picasso_core::MediaSource::Video { .. }))
        {
            self.color.subject_matte.status =
                Some("Select a normal-speed video clip with space for a color node".into());
            return;
        }
        let (start, end) = match (self.project().mark_in, self.project().mark_out) {
            (None, None) => (clip.start, clip.end()),
            (Some(a), Some(b)) => (a, b),
            _ => {
                self.color.subject_matte.status =
                    Some("Set both In and Out marks inside the selected clip".into());
                return;
            }
        };
        let count = end.saturating_sub(start) as usize;
        if start < clip.start
            || end > clip.end()
            || !(2..=picasso_segment::MAX_SEQUENCE_FRAMES).contains(&count)
        {
            self.color.subject_matte.status = Some(
                "Select a clip or marked In/Out range of 2–24 frames, wholly inside that clip"
                    .into(),
            );
            return;
        }
        // A 320² base raster still serializes as numeric values; sequence frames are compact
        // hex. Conservatively reserve 4 MiB for the base/window plus the exact sequence size
        // so creating this range cannot itself push the project beyond the loader's limit.
        let extra_bytes = 4 * 1024 * 1024 + count * picasso_color::MATTE_SEQUENCE_BYTES * 2;
        if self.project().to_json().map_or(true, |json| {
            json.len().saturating_add(extra_bytes) > picasso_core::project::MAX_FILE_BYTES
        }) {
            self.color.subject_matte.status=Some("This matte range would exceed the project file limit; shorten it or remove an old range".into());
            return;
        }
        let local = start - clip.start;
        let mut raw = clip.clone();
        raw.grade = ColorGrade::default();
        raw.nodes.clear();
        raw.effects.clear();
        raw.ofx_effects.clear();
        raw.spectra_branch = None;
        raw.transform = Default::default();
        raw.keyframes.clear();
        raw.stabilization = Default::default();
        raw.tracking_data.clear();
        raw.opacity = 1.;
        raw.enabled = true;
        let project = self.project().clone();
        let cache = self.cache.for_thumbnails().originals().blocking();
        let long = project.width.max(project.height).max(1);
        let width = ((u64::from(project.width) * 640) / u64::from(long)).max(1) as u32;
        let height = ((u64::from(project.height) * 640) / u64::from(long)).max(1) as u32;
        let Ok(exe) = std::env::current_exe() else {
            self.color.subject_matte.status =
                Some("Cannot locate local segmentation worker".into());
            return;
        };
        let stamp = (self.epoch, self.session.revision(), id);
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancelled = cancel.clone();
        let progress = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let done = progress.clone();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let launch = std::thread::Builder::new()
            .name("Picasso semantic matte range".into())
            .spawn(move || {
                let answer = if face {
                    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
                    {
                        (|| {
                            let runtime = runtime
                                .as_ref()
                                .ok_or("Choose verified MediaPipe runtime")?;
                            let mut maps = Vec::with_capacity(count);
                            for i in 0..count {
                                if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                                    return Err("Face range cancelled".into());
                                }
                                let (frame, exact) = picasso_render::render_clip_thumbnail_exact(
                                    &project,
                                    &raw,
                                    &cache,
                                    start + i as u64,
                                    width,
                                    height,
                                )
                                .map_err(|e| e.to_string())?;
                                if !exact {
                                    return Err(
                                        "Source frame not exact; no partial face range saved"
                                            .into(),
                                    );
                                }
                                maps.push(picasso_segment::run_face_matte(
                                    &exe,
                                    runtime,
                                    &model,
                                    &frame.rgba,
                                    frame.width,
                                    frame.height,
                                    std::time::Duration::from_secs(90),
                                    &cancelled,
                                )?);
                                done.store(i + 1, std::sync::atomic::Ordering::Relaxed);
                                ctx.request_repaint();
                            }
                            Ok(maps)
                        })()
                    }
                    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
                    {
                        Err("Face ranges currently support Linux x86-64".into())
                    }
                } else {
                    picasso_segment::run_sequence(
                        &exe,
                        &model,
                        count,
                        |i| {
                            let (frame, exact) = picasso_render::render_clip_thumbnail_exact(
                                &project,
                                &raw,
                                &cache,
                                start + i as u64,
                                width,
                                height,
                            )
                            .map_err(|e| e.to_string())?;
                            if !exact {
                                return Err(format!(
                                    "Source frame {} is not exact; no partial range was saved",
                                    start + i as u64 + 1
                                ));
                            }
                            Ok((frame.rgba, frame.width, frame.height))
                        },
                        |finished, _| {
                            done.store(finished, std::sync::atomic::Ordering::Relaxed);
                            ctx.request_repaint();
                        },
                        &cancelled,
                    )
                };
                let _ = tx.send(answer);
                ctx.request_repaint();
            });
        if let Err(e) = launch {
            self.color.subject_matte.status = Some(e.to_string());
            return;
        }
        self.playing = false;
        self.color.subject_matte.range_pending = Some(RangePending {
            stamp,
            start: local,
            count,
            face,
            progress,
            result: rx,
            cancel,
        });
        self.color.subject_matte.status =
            Some("Analysing each selected frame independently…".into());
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_subject_range(&mut self) {
        let Some(pending) = self.color.subject_matte.range_pending.as_ref() else {
            return;
        };
        if pending.stamp.0 != self.epoch
            || pending.stamp.1 != self.session.revision()
            || self.current_clip() != Some(pending.stamp.2)
        {
            self.color.subject_matte.range_pending = None;
            self.color.subject_matte.status =
                Some("Project or selected clip changed; no partial mask range was saved".into());
            return;
        }
        let answer = match pending.result.try_recv() {
            Ok(a) => a,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Local segmentation range worker ended unexpectedly".into()),
        };
        let (id, start, count, face) =
            (pending.stamp.2, pending.start, pending.count, pending.face);
        self.color.subject_matte.range_pending = None;
        match answer {
            Ok(frames) if frames.len() == count => {
                self.commit_subject_range(id, start, frames, face)
            }
            Ok(_) => {
                self.color.subject_matte.status =
                    Some("Incomplete segmentation range; nothing was saved".into())
            }
            Err(e) => self.color.subject_matte.status = Some(e),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn commit_subject_range(
        &mut self,
        id: picasso_core::ClipId,
        start: u64,
        frames: Vec<Vec<u8>>,
        face: bool,
    ) {
        let Some(first) = frames.first().cloned() else {
            return;
        };
        let count = frames.len();
        let Some(sequence) = picasso_color::RasterSequence::new(start, frames) else {
            return;
        };
        let Some(mut window) = picasso_color::PowerWindow::from_subject_matte(first) else {
            return;
        };
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        if clip.node_count() >= picasso_core::MAX_NODES
            || start.saturating_add(count as u64) > clip.duration
        {
            return;
        }
        let after = clip.node_count() - 1;
        let first_frame = clip.start + start;
        window.raster_reference_frame = Some(start);
        window.raster_sequence = Some(sequence);
        let grade = ColorGrade {
            label: if face {
                "AI Face Retouch Range"
            } else {
                "AI Foreground Range"
            }
            .into(),
            midtone_detail: if face { -35. } else { 0. },
            windows: vec![window],
            ..Default::default()
        };
        self.run_all(vec![
            Command::AddSerialNode { clip: id, after },
            Command::SetGrade {
                clip: id,
                node: after + 1,
                grade,
            },
        ]);
        if self
            .project()
            .clip(id)
            .is_some_and(|(_, clip)| clip.node_count() == after + 2)
        {
            self.color_node = after + 1;
            self.color.window = 0;
            self.color.highlight = !face;
            self.color.palette = Palette::Window;
            if self.playhead < first_frame || self.playhead >= first_frame + count as u64 {
                self.go_to(first_frame);
            }
            self.info(format!("Saved {count} independently inferred frame mattes"));
            self.color.subject_matte.status = Some(format!(
                "{count} exact frame masks saved; outside the range no mask correction"
            ));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn commit_static_matte(&mut self, id: picasso_core::ClipId, data: Vec<u8>, title: &str) {
        let Some(mut window) = picasso_color::PowerWindow::from_subject_matte(data) else {
            self.color.subject_matte.status = Some("Invalid matte".into());
            return;
        };
        let Some((track, clip)) = self.project().clip(id) else {
            return;
        };
        if track.kind != picasso_core::TrackKind::Video
            || clip.node_count() >= picasso_core::MAX_NODES
        {
            return;
        }
        let after = clip.node_count() - 1;
        window.raster_reference_frame = Some(
            self.playhead
                .saturating_sub(clip.start)
                .min(clip.duration.saturating_sub(1)),
        );
        let grade = ColorGrade {
            label: title.into(),
            midtone_detail: if title == "Face Retouch" { -35.0 } else { 0.0 },
            windows: vec![window],
            ..Default::default()
        };
        self.run_all(vec![
            Command::AddSerialNode { clip: id, after },
            Command::SetGrade {
                clip: id,
                node: after + 1,
                grade,
            },
        ]);
        if self
            .project()
            .clip(id)
            .is_some_and(|(_, clip)| clip.node_count() == after + 2)
        {
            self.color_node = after + 1;
            self.color.window = 0;
            self.color.highlight = title != "Face Retouch";
            self.color.palette = Palette::Window;
            self.info(if title == "Face Retouch" {
                "Face retouch saved as a masked color node"
            } else {
                "Static matte saved as a new color node"
            });
            self.color.subject_matte.status =
                Some(if title=="Face Retouch"{"Static face retouch applied. Adjust Midtone Detail in Wheels; this is not face tracking."}else{"Matte saved. Use the Window tracker for geometric motion; not semantic resegmentation."}.into());
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn import_static_matte(&mut self, path: &std::path::Path) {
        use std::io::Read;
        let Some(id) = self.current_clip() else {
            return;
        };
        let result = (|| -> Result<Vec<u8>, String> {
            let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
            let mut data = Vec::new();
            file.take(32 * 1024 * 1024 + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.len() > 32 * 1024 * 1024 {
                return Err("Matte image exceeds 32 MiB".into());
            }
            let source = picasso_render::Decoded::from_bytes(&data).map_err(|e| e.to_string())?;
            Ok(resample_matte(&source))
        })();
        match result {
            Ok(data) => self.commit_static_matte(id, data, "Imported Matte"),
            Err(e) => self.color.subject_matte.status = Some(e),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn face_matte_controls(&mut self, ui: &mut Ui, ctx: &Context, c: &Cv, running: bool) {
        c.vline(760., 730., 945.);
        c.label(
            786.,
            747.,
            Align2::LEFT_CENTER,
            "Face Retouch - Local AI",
            14.,
            TEXT,
            true,
        );
        c.label(
            786.,
            773.,
            Align2::LEFT_CENTER,
            "MediaPipe landmarks • one face, eyes and lips excluded",
            12.,
            LABEL,
            false,
        );
        c.label(
            786.,
            797.,
            Align2::LEFT_CENTER,
            "One frame or 2–24 frame range • no upload",
            12.,
            LABEL,
            false,
        );
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            let choose = ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(c.rect(786., 827., 1110., 859.)),
                    |ui| {
                        ui.add_enabled(
                            !running,
                            egui::Button::new("Choose MediaPipe 0.10.32 runtime…"),
                        )
                        .clicked()
                    },
                )
                .inner;
            if choose {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose official Linux x64 libmediapipe.so (0.10.32)")
                    .add_filter("MediaPipe runtime", &["so"])
                    .pick_file()
                {
                    self.color.subject_matte.face_runtime = Some(path);
                }
            }
            let shown = self
                .color
                .subject_matte
                .face_runtime
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("No runtime selected");
            c.label(1125., 842., Align2::LEFT_CENTER, shown, 11., TEXT, false);
            let choose = ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(c.rect(786., 866., 1110., 898.)),
                    |ui| {
                        ui.add_enabled(
                            !running,
                            egui::Button::new("Choose verified Face Landmarker model…"),
                        )
                        .clicked()
                    },
                )
                .inner;
            if choose {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose official face_landmarker.task version 1")
                    .add_filter("MediaPipe model", &["task"])
                    .pick_file()
                {
                    self.color.subject_matte.face_model = Some(path);
                }
            }
            let shown = self
                .color
                .subject_matte
                .face_model
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("No model selected");
            c.label(1125., 882., Align2::LEFT_CENTER, shown, 11., TEXT, false);
            let retouch = ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(c.rect(786., 912., 1110., 944.)),
                    |ui| {
                        ui.add_enabled(
                            !running
                                && self.current_clip().is_some()
                                && self.color.subject_matte.face_runtime.is_some()
                                && self.color.subject_matte.face_model.is_some(),
                            egui::Button::new("Generate face retouch"),
                        )
                        .clicked()
                    },
                )
                .inner;
            if retouch {
                self.begin_subject_matte(ctx, true);
            }
            if !running
                && self.current_clip().is_some()
                && self.color.subject_matte.face_runtime.is_some()
                && self.color.subject_matte.face_model.is_some()
                && ui
                    .put(
                        c.rect(1120., 912., 1410., 944.),
                        egui::Button::new("Retouch video range"),
                    )
                    .clicked()
            {
                self.begin_subject_range(ctx, true);
            }
        }
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        {
            let _ = (ui, ctx, running);
            c.label(
                786.,
                845.,
                Align2::LEFT_CENTER,
                "Face analysis currently supports Linux x86-64 only.",
                12.,
                LABEL,
                false,
            );
        }
    }

    pub(super) fn color_subject_matte(&mut self, ui: &mut Ui, ctx: &Context, c: &Cv) {
        let c = &c.fresh();
        c.band(0., 693., 1439., 717., BAR);
        c.label(
            11.,
            705.,
            Align2::LEFT_CENTER,
            "Subject Matte - Local AI",
            12.,
            TEXT,
            true,
        );
        c.vline(1439.5, 693., 1004.);
        c.label(
            24.,
            747.,
            Align2::LEFT_CENTER,
            "Automatic foreground matte",
            14.,
            TEXT,
            true,
        );
        c.label(
            24.,
            773.,
            Align2::LEFT_CENTER,
            "Explicit local U²-NetP model • still or exact frame range, no upload",
            12.,
            LABEL,
            false,
        );
        c.label(
            24.,
            797.,
            Align2::LEFT_CENTER,
            "Foreground probabilities, not object identity. Use In/Out for up to 24 exact frames.",
            12.,
            LABEL,
            false,
        );
        #[cfg(not(target_arch = "wasm32"))]
        {
            let running = self.color.subject_matte.pending.is_some()
                || self.color.subject_matte.range_pending.is_some();
            let choice = ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(c.rect(24., 827., 390., 859.)),
                    |ui| {
                        ui.add_enabled(
                            !running,
                            egui::Button::new(crate::i18n::tr_ui(
                                "Choose local U²-NetP ONNX model…",
                            )),
                        )
                        .clicked()
                    },
                )
                .inner;
            if choice {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose verified local U²-NetP model")
                    .add_filter("ONNX model", &["onnx"])
                    .pick_file()
                {
                    self.color.subject_matte.model = Some(path);
                    self.color.subject_matte.status = None;
                }
            }
            let shown = self
                .color
                .subject_matte
                .model
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|p| p.to_str())
                .unwrap_or("No model selected");
            c.label(411., 842., Align2::LEFT_CENTER, shown, 12., TEXT, false);
            let generate = ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(c.rect(24., 880., 390., 912.)),
                    |ui| {
                        ui.add_enabled(
                            !running
                                && self.color.subject_matte.model.is_some()
                                && self.current_clip().is_some(),
                            egui::Button::new(crate::i18n::tr_ui("Generate static matte")),
                        )
                        .clicked()
                    },
                )
                .inner;
            if generate {
                self.begin_subject_matte(ctx, false);
            }
            if !running
                && ui
                    .put(
                        c.rect(410., 880., 725., 912.),
                        egui::Button::new(crate::i18n::tr_ui("Import grayscale matte image…")),
                    )
                    .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose PNG/JPEG matte in clip coordinates")
                    .add_filter("Mask image", &["png", "jpg", "jpeg"])
                    .pick_file()
                {
                    self.import_static_matte(&path);
                }
            }
            if !running {
                let analyse = ui
                    .scope_builder(
                        egui::UiBuilder::new().max_rect(c.rect(24., 920., 390., 951.)),
                        |ui| {
                            ui.add_enabled(
                                self.color.subject_matte.model.is_some()
                                    && self.current_clip().is_some(),
                                egui::Button::new("Analyse clip / In-Out (2–24 frames)"),
                            )
                            .clicked()
                        },
                    )
                    .inner;
                if analyse {
                    self.begin_subject_range(ctx, false);
                }
            }
            // Separate face retouch panel, same non-destructive color-node workflow.
            self.face_matte_controls(ui, ctx, c, running);
            if running {
                if ui
                    .put(c.rect(410., 880., 560., 912.), egui::Button::new("Cancel"))
                    .clicked()
                {
                    if let Some(p) = &self.color.subject_matte.pending {
                        p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if let Some(p) = &self.color.subject_matte.range_pending {
                        p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (ui, ctx);
            c.label(
                24.,
                849.,
                Align2::LEFT_CENTER,
                "Local model inference is available in the native desktop build.",
                12.,
                LABEL,
                false,
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(p) = &self.color.subject_matte.range_pending {
            c.label(
                24.,
                962.,
                Align2::LEFT_CENTER,
                &format!(
                    "Mask inference: {} / {} exact frames",
                    p.progress.load(std::sync::atomic::Ordering::Relaxed),
                    p.count
                ),
                12.,
                TEXT,
                false,
            );
            return;
        }
        if let Some(status) = &self.color.subject_matte.status {
            c.label(
                24.,
                962.,
                Align2::LEFT_CENTER,
                &shorten_caption(status, 135),
                12.,
                TEXT,
                false,
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn resample_matte(source: &picasso_render::Decoded) -> Vec<u8> {
    let (w, h) = (source.width as usize, source.height as usize);
    let at = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        let c = &source.rgba[i..i + 4];
        (f32::from(c[0]) * 0.2126 + f32::from(c[1]) * 0.7152 + f32::from(c[2]) * 0.0722)
            * f32::from(c[3])
            / 255.
    };
    let mut out = vec![0; 320 * 320];
    for y in 0..320 {
        let fy = ((y as f32 + 0.5) * h as f32 / 320. - 0.5).clamp(0., (h - 1) as f32);
        let y0 = fy as usize;
        let y1 = (y0 + 1).min(h - 1);
        let dy = fy - y0 as f32;
        for x in 0..320 {
            let fx = ((x as f32 + 0.5) * w as f32 / 320. - 0.5).clamp(0., (w - 1) as f32);
            let x0 = fx as usize;
            let x1 = (x0 + 1).min(w - 1);
            let dx = fx - x0 as f32;
            out[y * 320 + x] = ((at(x0, y0) * (1. - dx) + at(x1, y0) * dx) * (1. - dy)
                + (at(x0, y1) * (1. - dx) + at(x1, y1) * dx) * dy)
                .round()
                .clamp(0., 255.) as u8;
        }
    }
    out
}
#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn imported_matte_resamples_luminance_and_alpha() {
    let source = picasso_render::Decoded {
        width: 2,
        height: 1,
        rgba: vec![255, 255, 255, 255, 255, 255, 255, 0],
    };
    let data = resample_matte(&source);
    assert_eq!(data.len(), 102400);
    assert_eq!(data[0], 255);
    assert_eq!(data[319], 0);
    assert!((1..=254).contains(&data[159]));
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
#[test]
fn face_retouch_result_commits_masked_node_and_undoes() {
    let ctx = Context::default();
    let mut app = StudioApp::new(&ctx);
    app.manager.open = false;
    app.load_demo();
    app.go_to(2);
    let Some(id) = app.current_clip() else {
        panic!("fixture clip")
    };
    let count = app.project().clip(id).unwrap().1.node_count();
    // Test-only raster verifies the GUI result/commit pathway; actual inference is separately
    // tested using the official runtime, model and a real public-domain photograph.
    let mut mask = vec![0; picasso_segment::MATTE_BYTES];
    mask[320 * 120 + 100..320 * 120 + 200].fill(255);
    let (tx, rx) = channel();
    tx.send(Ok(mask)).unwrap();
    app.color.subject_matte.pending = Some(Pending {
        title: "Face Retouch",
        stamp: (app.epoch, app.session.revision(), id, app.playhead),
        result: rx,
        cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    });
    app.poll_subject_matte();
    let clip = app.project().clip(id).unwrap().1;
    assert_eq!(clip.node_count(), count + 1);
    let node = clip.node(count).expect("new color node");
    assert_eq!(node.label, "Face Retouch");
    assert_eq!(node.midtone_detail, -35.0);
    assert_eq!(node.windows.len(), 1);
    assert!(!app.color.highlight);
    assert!(app.session.undo());
    assert_eq!(app.project().clip(id).unwrap().1.node_count(), count);
}
