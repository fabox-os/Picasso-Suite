//! Explicit local relative-depth analysis on one selected source frame. No model or Python
//! dependency is downloaded automatically; the persisted map renders without a runtime.
use super::*;

#[derive(Default)]
pub(super) struct DepthState {
    #[cfg(not(target_arch = "wasm32"))]
    model: Option<std::path::PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    python: Option<std::path::PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Option<Pending>,
    status: Option<String>,
}
#[cfg(not(target_arch = "wasm32"))]
struct Pending {
    stamp: (u64, u64, picasso_core::ClipId, u64),
    reference: Option<u64>,
    range: Option<(u64, usize)>,
    progress: Arc<std::sync::atomic::AtomicUsize>,
    result: Receiver<Result<Vec<Vec<u16>>, String>>,

    cancel: Arc<std::sync::atomic::AtomicBool>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl StudioApp {
    #[cfg(not(target_arch = "wasm32"))]
    fn begin_depth(&mut self, ctx: &Context) {
        let (Some(model), Some(python)) = (
            self.color.depth.model.clone(),
            self.color.depth.python.clone(),
        ) else {
            return;
        };
        let Some(id) = self.current_clip() else {
            return;
        };
        let Some((track, clip)) = self.project().clip(id) else {
            return;
        };
        let Some(media) = self.project().media(clip.media) else {
            return;
        };
        let still = matches!(media.source, picasso_core::MediaSource::Image { .. });
        if track.kind != picasso_core::TrackKind::Video
            || clip.node_count() >= picasso_core::MAX_NODES
            || !(still || matches!(media.source, picasso_core::MediaSource::Video { .. }))
            || !clip.contains(self.playhead)
        {
            self.color.depth.status = Some(
                "Select an ordinary still or video frame with room for a new color node".into(),
            );
            return;
        }
        let reference = (!still).then_some(self.playhead - clip.start);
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
        let (pw, ph) = (self.project().width, self.project().height);
        let long = pw.max(ph).max(1);
        let width = ((u64::from(pw) * 640) / u64::from(long)).max(1) as u32;
        let height = ((u64::from(ph) * 640) / u64::from(long)).max(1) as u32;
        // Exact thumbnail decode before grade/placement; no composite from overlapping clips.
        let Ok((frame, true)) = picasso_render::render_clip_thumbnail_exact(
            self.project(),
            &raw,
            &self.cache.for_thumbnails().originals(),
            self.playhead,
            width,
            height,
        ) else {
            self.color.depth.status =
                Some("Wait for the exact source frame to decode, then try again".into());
            return;
        };
        let stamp = (self.epoch, self.session.revision(), id, self.playhead);
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancelled = cancel.clone();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let launch = std::thread::Builder::new()
            .name("Picasso local depth".into())
            .spawn(move || {
                let result = picasso_segment::run_depth(
                    &python,
                    &model,
                    &frame.rgba,
                    frame.width,
                    frame.height,
                    std::time::Duration::from_secs(120),
                    &cancelled,
                );
                let _ = tx.send(result.map(|map| vec![map]));
                ctx.request_repaint();
            });
        if let Err(e) = launch {
            self.color.depth.status = Some(e.to_string());
            return;
        }
        self.playing = false;
        self.color.depth.pending = Some(Pending {
            stamp,
            reference,
            range: None,
            progress: Default::default(),
            result: rx,
            cancel,
        });
        self.color.depth.status = Some("Estimating relative inverse depth locally…".into());
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn begin_depth_range(&mut self, ctx: &Context) {
        let (Some(model), Some(python)) = (
            self.color.depth.model.clone(),
            self.color.depth.python.clone(),
        ) else {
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
            self.color.depth.status =
                Some("Select a normal-speed video clip with space for a color node".into());
            return;
        }
        let (start, end) = match (self.project().mark_in, self.project().mark_out) {
            (None, None) => (clip.start, clip.end()),
            (Some(a), Some(b)) => (a, b),
            _ => {
                self.color.depth.status =
                    Some("Set both In and Out marks inside the selected clip".into());
                return;
            }
        };
        let count = end.saturating_sub(start) as usize;
        if start < clip.start
            || end > clip.end()
            || !(2..=picasso_color::MAX_DEPTH_FRAMES).contains(&count)
        {
            self.color.depth.status = Some("Choose clip or In/Out range of 2–12 frames".into());
            return;
        }
        let extra = 2 * 1024 * 1024 + (count + 1) * picasso_color::DEPTH_SAMPLES * 4;
        if self.project().to_json().map_or(true, |j| {
            j.len().saturating_add(extra) > picasso_core::project::MAX_FILE_BYTES
        }) {
            self.color.depth.status = Some("Depth range would exceed project size limit".into());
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
        let stamp = (self.epoch, self.session.revision(), id, self.playhead);
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancelled = cancel.clone();
        let progress = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let done = progress.clone();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let launch = std::thread::Builder::new()
            .name("Picasso local video depth".into())
            .spawn(move || {
                let answer = (|| {
                    let mut maps = Vec::with_capacity(count);
                    for i in 0..count {
                        if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                            return Err("Depth range cancelled".into());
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
                            return Err("Source frame was not exact; no partial range saved".into());
                        }
                        maps.push(picasso_segment::run_depth(
                            &python,
                            &model,
                            &frame.rgba,
                            frame.width,
                            frame.height,
                            std::time::Duration::from_secs(120),
                            &cancelled,
                        )?);
                        done.store(i + 1, std::sync::atomic::Ordering::Relaxed);
                        ctx.request_repaint();
                    }
                    Ok(maps)
                })();
                let _ = tx.send(answer);
                ctx.request_repaint();
            });
        if let Err(e) = launch {
            self.color.depth.status = Some(e.to_string());
            return;
        }
        self.playing = false;
        self.color.depth.pending = Some(Pending {
            stamp,
            reference: None,
            range: Some((local, count)),
            progress,
            result: rx,
            cancel,
        });
        self.color.depth.status = Some("Analysing every selected frame independently…".into());
    }

    pub(super) fn poll_depth(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(pending) = self.color.depth.pending.as_ref() else {
                return;
            };
            if pending.stamp.0 != self.epoch
                || pending.stamp.1 != self.session.revision()
                || self.current_clip() != Some(pending.stamp.2)
                || (pending.range.is_none() && self.playhead != pending.stamp.3)
            {
                self.color.depth.pending = None;
                self.color.depth.status =
                    Some("Project or selected frame changed; regenerate depth".into());
                return;
            }
            let answer = match pending.result.try_recv() {
                Ok(a) => a,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("Local depth worker ended unexpectedly".into()),
            };
            let (id, reference, range) = (pending.stamp.2, pending.reference, pending.range);
            self.color.depth.pending = None;
            let mut maps = match answer {
                Ok(maps) => maps,
                Err(e) => {
                    self.color.depth.status = Some(e);
                    return;
                }
            };
            let effect = if let Some((start, count)) = range {
                if maps.len() != count {
                    None
                } else {
                    picasso_color::DepthEffect::new_sequence(start, maps)
                }
            } else if maps.len() == 1 {
                picasso_color::DepthEffect::new(maps.remove(0), reference)
            } else {
                None
            };
            let Some(effect) = effect else {
                self.color.depth.status = Some("Invalid depth result".into());
                return;
            };
            let Some((_, clip)) = self.project().clip(id) else {
                return;
            };
            if clip.node_count() >= picasso_core::MAX_NODES {
                return;
            }
            let after = clip.node_count() - 1;
            let grade = ColorGrade {
                label: "Relative Depth".into(),
                depth: Some(effect),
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
                self.color.palette = Palette::Depth;
                self.color.highlight = false;
                self.info("Relative depth saved as a new color node");
                self.color.depth.status = Some(
                    if range.is_some() {
                        "Depth range saved: exact frame maps, no correction outside range"
                    } else if reference.is_some() {
                        "Depth saved for this exact video frame, not other frames"
                    } else {
                        "Depth saved for the still image"
                    }
                    .into(),
                );
            }
        }
    }

    pub(super) fn color_depth_panel(&mut self, ui: &mut Ui, ctx: &Context, c: &Cv) {
        let c = &c.fresh();
        c.band(0., 693., 1439., 717., BAR);
        c.label(
            11.,
            705.,
            Align2::LEFT_CENTER,
            "Depth Map - Local AI",
            12.,
            TEXT,
            true,
        );
        c.vline(760., 717., 1004.);
        c.label(
            24.,
            742.,
            Align2::LEFT_CENTER,
            "Depth Anything V2 Small (Apache-2.0)",
            14.,
            TEXT,
            true,
        );
        c.label(
            24.,
            770.,
            Align2::LEFT_CENTER,
            "Relative inverse depth • near white, far black • no upload",
            13.,
            LABEL,
            false,
        );
        c.label(
            24.,
            795.,
            Align2::LEFT_CENTER,
            "Still or short video range. Independent relative depth, not metric distance.",
            12.,
            LABEL,
            false,
        );
        #[cfg(not(target_arch = "wasm32"))]
        {
            let running = self.color.depth.pending.is_some();
            let pick_model = ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(c.rect(24., 820., 360., 852.)),
                    |ui| {
                        ui.add_enabled(
                            !running,
                            egui::Button::new("Choose official local model folder…"),
                        )
                        .clicked()
                    },
                )
                .inner;
            if pick_model {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose pinned Depth Anything V2 Small HF folder")
                    .pick_folder()
                {
                    self.color.depth.model = Some(path);
                }
            }
            let model = self
                .color
                .depth
                .model
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|p| p.to_str())
                .unwrap_or("No model selected");
            c.label(375., 836., Align2::LEFT_CENTER, model, 12., TEXT, false);
            let pick_python = ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(c.rect(24., 858., 360., 890.)),
                    |ui| {
                        ui.add_enabled(
                            !running,
                            egui::Button::new("Choose local Python executable…"),
                        )
                        .clicked()
                    },
                )
                .inner;
            if pick_python {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose Python with Torch and Transformers")
                    .pick_file()
                {
                    self.color.depth.python = Some(path);
                }
            }
            let python = self
                .color
                .depth
                .python
                .as_ref()
                .map(|p| p.to_string_lossy())
                .unwrap_or_else(|| "No Python runtime".into());
            c.label(
                375.,
                874.,
                Align2::LEFT_CENTER,
                &shorten_caption(&python, 50),
                12.,
                TEXT,
                false,
            );
            let generate = ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(c.rect(24., 900., 360., 932.)),
                    |ui| {
                        ui.add_enabled(
                            !running
                                && self.color.depth.model.is_some()
                                && self.color.depth.python.is_some()
                                && self.current_clip().is_some(),
                            egui::Button::new("Generate depth on selected frame"),
                        )
                        .clicked()
                    },
                )
                .inner;
            if generate {
                self.begin_depth(ctx);
            }
            if !running
                && self.color.depth.model.is_some()
                && self.color.depth.python.is_some()
                && self.current_clip().is_some()
                && ui
                    .put(
                        c.rect(375., 900., 735., 932.),
                        egui::Button::new("Analyse video range (2–12 frames)"),
                    )
                    .clicked()
            {
                self.begin_depth_range(ctx);
            }
            if running {
                if let Some(p) = &self.color.depth.pending {
                    if let Some((_, count)) = p.range {
                        c.label(
                            530.,
                            916.,
                            Align2::LEFT_CENTER,
                            &format!(
                                "{}/{}",
                                p.progress.load(std::sync::atomic::Ordering::Relaxed),
                                count
                            ),
                            12.,
                            TEXT,
                            false,
                        );
                    }
                }
                if ui
                    .put(c.rect(375., 900., 520., 932.), egui::Button::new("Cancel"))
                    .clicked()
                {
                    if let Some(p) = &self.color.depth.pending {
                        p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        #[cfg(target_arch = "wasm32")]
        c.label(
            24.,
            850.,
            Align2::LEFT_CENTER,
            "Native local inference only; saved maps render normally.",
            12.,
            LABEL,
            false,
        );
        if let Some(status) = &self.color.depth.status {
            c.label(
                24.,
                966.,
                Align2::LEFT_CENTER,
                &shorten_caption(status, 85),
                12.,
                TEXT,
                false,
            );
        }
        // The entire node, including its original 16-bit depth map, stays undoable.
        let Some(id) = self.current_clip() else {
            return;
        };
        let node = self.node_for(id);
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        let Some(mut grade) = clip.node(node).cloned() else {
            return;
        };
        let Some(effect) = grade.depth.as_mut() else {
            c.label(
                785.,
                750.,
                Align2::LEFT_CENTER,
                "Generate depth to create an editable color node.",
                14.,
                LABEL,
                false,
            );
            return;
        };
        let duration = clip.duration;
        let outside = effect.reference_frame.is_some_and(|a| a >= duration)
            || effect.range().is_some_and(|(a, _)| a >= duration);
        let prev = effect.clone();
        let mut remove = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(c.rect(785.,730.,1408.,988.)),|ui|{
            ui.vertical(|ui|{
                ui.heading("Depth effect");
                ui.add_enabled_ui(!outside,|ui|{ui.checkbox(&mut effect.enabled,"Enabled");});
                ui.horizontal(|ui|{
                    for mode in picasso_color::DepthMode::ALL{ui.selectable_value(&mut effect.mode,mode,mode.label());}
                });
                match effect.mode {
                    picasso_color::DepthMode::Fog=>{
                        ui.add(egui::Slider::new(&mut effect.amount,0.0..=100.0).text("Fog strength"));
                        ui.add(egui::Slider::new(&mut effect.falloff,0.25..=4.0).text("Far-depth falloff"));
                        ui.horizontal(|ui|{ui.label("Fog color");ui.color_edit_button_srgb(&mut effect.fog_color);});
                    },
                    picasso_color::DepthMode::View=>{ui.small("Normalized inverse-depth view, not distance in metres.");},
                    picasso_color::DepthMode::Relight=>{
                        ui.add(egui::Slider::new(&mut effect.amount,0.0..=100.0).text("Light strength"));
                        ui.add(egui::Slider::new(&mut effect.light_angle,0.0..=360.0).text("Light direction"));
                        ui.add(egui::Slider::new(&mut effect.falloff,0.25..=4.0).text("Depth relief"));
                        ui.small("Screen-space shading derived from relative depth gradients.");
                    }
                    picasso_color::DepthMode::Defocus=>{
                        ui.add(egui::Slider::new(&mut effect.amount,0.0..=100.0).text("Defocus strength"));
                        ui.add(egui::Slider::new(&mut effect.focus,0.0..=1.0).text("Relative focus (near = 1)"));
                        ui.add(egui::Slider::new(&mut effect.falloff,0.25..=4.0).text("Depth separation"));
                        ui.small("Approximate depth-guided two-scale blur, not a physical lens model.");
                    }
                }
                if outside{ui.label("Reference was trimmed away. Generate a new depth map.");}
                else if let Some((start,count))=effect.range(){ui.label(format!("Exact clip frames {}–{} only",start+1,start+count as u64));}
                else if let Some(frame)=effect.reference_frame{ui.label(format!("Exact clip frame {} only",frame+1));}
                else{ui.label("Still image: active across the clip");}
                if ui.button("Remove depth map").clicked(){remove=true;}
            });
        });
        let changed = prev != *effect;
        if remove {
            grade.depth = None;
        }
        if remove || changed {
            self.run_gesture(
                ctx,
                Command::SetGrade {
                    clip: id,
                    node,
                    grade,
                },
            );
        }
    }
}
