//! Desktop OpenFX Inspector. Discovery and native inspection run outside the UI thread.
use crate::app::StudioApp;
use egui::{Context, Ui};
use picasso_core::{ClipId, Command, OpenFxEffect, OpenFxParameterKind, TrackKind};
use picasso_ofx::{cpu, editor::OpenFxHost, Plugin};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
};

#[derive(Clone, Copy)]
pub(crate) enum PictureAction {
    Gallery,
    Pool,
    Export,
}

enum Reply {
    Picture {
        action: PictureAction,
        result: Result<Vec<u8>, String>,
        revision: u64,
        frame: u64,
        clip: Option<ClipId>,
    },
    Files(picasso_ofx::Discovery),
    Picked(Option<PathBuf>),
    Inventory(PathBuf, Vec<Plugin>),
    Added {
        clip: ClipId,
        binary: PathBuf,
        index: usize,
        description: cpu::EffectDescription,
    },
}
pub(crate) struct OpenFxUi {
    pub(crate) host: Arc<OpenFxHost>,
    epoch: u64,
    host_revision: u64,
    files: Vec<PathBuf>,
    candidates: Option<(PathBuf, Vec<Plugin>)>,
    rx: Option<mpsc::Receiver<Result<Reply, String>>>,
    message: String,
    last_error: String,
}
impl OpenFxUi {
    pub(crate) fn new(epoch: u64) -> Self {
        Self {
            host: Arc::new(OpenFxHost::new(std::env::current_exe().unwrap_or_default())),
            epoch,
            host_revision: 0,
            files: Vec::new(),
            candidates: None,
            rx: None,
            message: String::new(),
            last_error: String::new(),
        }
    }
    fn start(
        &mut self,
        ctx: &Context,
        job: impl FnOnce() -> Result<Reply, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }
    fn inspect(&mut self, ctx: &Context, binary: PathBuf) {
        self.start(ctx, move || {
            let executable = std::env::current_exe().map_err(|e| e.to_string())?;
            let plugins =
                picasso_ofx::inspect(&executable, &binary, std::time::Duration::from_secs(5))?;
            Ok(Reply::Inventory(binary, plugins))
        });
    }
}
impl StudioApp {
    /// Per-project session authorization. In-flight work from an old project keeps
    /// its old host/receiver, so it cannot attach effects or report errors here.
    pub(crate) fn poll_openfx(&mut self, ctx: &Context) {
        if self.openfx_ui.epoch != self.epoch {
            self.openfx_ui = OpenFxUi::new(self.epoch);
        }
        let revision = self.session.revision();
        if self.openfx_ui.host_revision != revision {
            self.openfx_ui.host = Arc::new(self.openfx_ui.host.for_revision());
            self.openfx_ui.host_revision = revision;
            self.openfx_ui.last_error.clear();
        }
        // Relinking/reloading media can replace MediaCache without changing epoch.
        self.cache = self
            .cache
            .clone()
            .with_openfx_processor(self.openfx_ui.host.clone());
        while let Some(error) = self.openfx_ui.host.take_error() {
            if error != self.openfx_ui.last_error {
                self.openfx_ui.last_error = error.clone();
                self.openfx_ui.message = error.clone();
                self.playing = false;
                self.fail(error);
            }
        }
        let result = self.openfx_ui.rx.as_ref().map(|rx| rx.try_recv());
        match result {
            Some(Ok(reply)) => {
                self.openfx_ui.rx = None;
                match reply {
                    Err(error) => {
                        self.openfx_ui.message = error.clone();
                        self.fail(error);
                    }
                    Ok(Reply::Picture {
                        action,
                        result,
                        revision,
                        frame,
                        clip,
                    }) => {
                        if revision != self.session.revision() {
                            self.info(
                                "The project changed while the still was rendering. Try again.",
                            );
                        } else if let Err(error) = result.as_ref() {
                            self.openfx_ui.message = error.clone();
                            self.fail(error);
                        } else if let Ok(png) = result {
                            match action {
                                PictureAction::Pool => self.finish_pool_picture(png, frame),
                                PictureAction::Export => crate::platform::save_as(
                                    self.inbox.clone(),
                                    ctx.clone(),
                                    format!("frame_{frame:06}.png"),
                                    ("PNG image", vec!["png"]),
                                    png,
                                    false,
                                ),
                                PictureAction::Gallery => {
                                    if let Some((grade, nodes)) = clip.and_then(|id| {
                                        self.project()
                                            .clip(id)
                                            .map(|(_, c)| (c.grade.clone(), c.nodes.clone()))
                                    }) {
                                        self.finish_gallery_picture(grade, nodes, png, frame);
                                    }
                                }
                            }
                        }
                    }
                    Ok(Reply::Files(files)) => {
                        self.openfx_ui.files = files.binaries;
                        self.openfx_ui.message = files.warnings.join("\n");
                    }
                    Ok(Reply::Picked(Some(binary))) => self.openfx_ui.inspect(ctx, binary),
                    Ok(Reply::Picked(None)) => {}
                    Ok(Reply::Inventory(path, plugins)) => {
                        self.openfx_ui.message =
                            format!("{} exported effects. Choose one to add.", plugins.len());
                        self.openfx_ui.candidates = Some((path, plugins));
                    }
                    Ok(Reply::Added {
                        clip,
                        binary,
                        index,
                        description,
                    }) => match picasso_ofx::editor::effect_settings(&binary, index, description) {
                        Ok(effect) => self.finish_openfx_add(clip, effect),
                        Err(error) => self.fail(error),
                    },
                }
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.openfx_ui.rx = None;
                self.fail("OpenFX inspection worker disconnected");
            }
            _ => {}
        }
        if self.openfx_ui.rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
    pub(crate) fn queue_openfx_picture(&mut self, action: PictureAction) -> bool {
        let has_filters = self
            .project()
            .tracks
            .iter()
            .chain(
                self.project()
                    .timelines
                    .iter()
                    .flat_map(|t| t.tracks.iter()),
            )
            .flat_map(|t| &t.clips)
            .any(|c| c.openfx.iter().any(|e| e.enabled));
        if !has_filters {
            return false;
        }
        if self.openfx_ui.rx.is_some() {
            self.info("Wait for the current OpenFX operation to finish");
            return true;
        }
        if matches!(action, PictureAction::Gallery) && self.current_clip().is_none() {
            self.fail("there is no clip at the playhead");
            return true;
        }
        let project = self.project().clone();
        let cache = self.export_cache().blocking();
        let frame = self.playhead;
        let revision = self.session.revision();
        let clip = self.current_clip();
        let ctx = self.ctx.clone();
        self.openfx_ui.start(&ctx, move || {
            let (width, height) = if matches!(action, PictureAction::Gallery) {
                (
                    320,
                    (320 * project.height.max(1) / project.width.max(1)).clamp(16, 640),
                )
            } else {
                (project.width, project.height)
            };
            let result = picasso_render::render_frame(&project, &cache, frame, width, height)
                .and_then(|picture| picasso_render::encode_png(&picture))
                .map_err(|e| e.to_string());
            Ok(Reply::Picture {
                action,
                result,
                revision,
                frame,
                clip,
            })
        });
        true
    }

    fn finish_openfx_add(&mut self, clip: ClipId, effect: OpenFxEffect) {
        let Some((track, original)) = self.project().clip(clip) else {
            return;
        };
        if track.kind != TrackKind::Video {
            return;
        }
        let mut effects = original.openfx.clone();
        if effects.len() >= picasso_core::MAX_OPENFX_EFFECTS {
            self.fail("A clip has at most 16 OpenFX filters");
            return;
        }
        if let Err(error) = self.openfx_ui.host.allow(Path::new(&effect.binary)) {
            self.fail(error);
            return;
        }
        effects.push(effect);
        self.openfx_ui.last_error.clear();
        self.run(Command::SetOpenFxEffects { clip, effects });
        self.media_generation = self.media_generation.wrapping_add(1);
        self.info("Added OpenFX filter");
    }
    pub(crate) fn openfx_controls(&mut self, ui: &mut Ui, ctx: &Context, clip: ClipId) {
        let Some((track, original)) = self.project().clip(clip) else {
            return;
        };
        if track.kind != TrackKind::Video {
            return;
        }
        let mut effects = original.openfx.clone();
        let original_effects = effects.clone();
        let busy = self.openfx_ui.rx.is_some();
        ui.separator();
        ui.heading("OpenFX filters");
        ui.label("CPU RGBA filters. Inspect only plugins you trust; they execute native code.");
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Find installed plugins"))
                .clicked()
            {
                self.openfx_ui.start(ctx, || {
                    Ok(Reply::Files(picasso_ofx::discover(
                        &picasso_ofx::standard_roots(),
                    )))
                });
            }
            if ui
                .add_enabled(!busy, egui::Button::new("Choose and inspect .ofx…"))
                .clicked()
            {
                self.openfx_ui.start(ctx, || {
                    let picked = pollster::block_on(
                        rfd::AsyncFileDialog::new()
                            .add_filter("OpenFX binary", &["ofx"])
                            .pick_file(),
                    );
                    Ok(Reply::Picked(picked.map(|file| file.path().to_path_buf())))
                });
            }
        });
        if busy {
            ui.spinner();
            ui.label("Working on OpenFX…");
        }
        let count = self.openfx_ui.files.len();
        egui::ScrollArea::vertical()
            .id_salt(("ofx_binaries", clip.0))
            .max_height(120.0)
            .show_rows(ui, 24.0, count, |ui, rows| {
                for index in rows {
                    let path = self.openfx_ui.files[index].clone();
                    ui.horizontal(|ui| {
                        ui.label(path.file_name().unwrap_or_default().to_string_lossy())
                            .on_hover_text(path.display().to_string());
                        if ui
                            .add_enabled(!busy, egui::Button::new("Inspect"))
                            .clicked()
                        {
                            self.openfx_ui.inspect(ctx, path);
                        }
                    });
                }
            });
        if let Some((binary, candidates)) = &self.openfx_ui.candidates {
            let binary = binary.clone();
            let count = candidates.len();
            egui::ScrollArea::vertical()
                .id_salt(("ofx_candidates", clip.0))
                .max_height(200.0)
                .show_rows(ui, 24.0, count, |ui, rows| {
                    for index in rows {
                        let identifier = self
                            .openfx_ui
                            .candidates
                            .as_ref()
                            .and_then(|(_, p)| p.get(index))
                            .map(|p| p.identifier.clone())
                            .unwrap_or_default();
                        ui.push_id(("ofx_candidate", index), |ui| {
                            ui.horizontal(|ui| {
                                ui.label(identifier);
                                if ui
                                    .add_enabled(!busy, egui::Button::new("Add filter"))
                                    .clicked()
                                {
                                    let binary = binary.clone();
                                    self.openfx_ui.start(ctx, move || {
                                        let executable =
                                            std::env::current_exe().map_err(|e| e.to_string())?;
                                        let description = cpu::describe(
                                            &executable,
                                            &binary,
                                            index,
                                            std::time::Duration::from_secs(5),
                                        )?;
                                        Ok(Reply::Added {
                                            clip,
                                            binary,
                                            index,
                                            description,
                                        })
                                    });
                                }
                            });
                        });
                    }
                });
        }
        if !self.openfx_ui.message.is_empty() {
            ui.label(&self.openfx_ui.message);
        }
        let mut remove = None;
        let mut move_up = None;
        for (index, effect) in effects.iter_mut().enumerate() {
            ui.push_id(("openfx_filter", index), |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut effect.enabled, &effect.label);
                    if ui.add_enabled(index > 0, egui::Button::new("Up")).clicked() {
                        move_up = Some(index);
                    }
                    if ui.button("Remove").clicked() {
                        remove = Some(index);
                    }
                });
                ui.label(&effect.identifier).on_hover_text(&effect.binary);
                if !self.openfx_ui.host.is_allowed(Path::new(&effect.binary))
                    && ui.button("Authorize for this project session").clicked()
                {
                    match self.openfx_ui.host.allow(Path::new(&effect.binary)) {
                        Ok(()) => {
                            self.openfx_ui.host = Arc::new(self.openfx_ui.host.for_revision());
                            self.openfx_ui.last_error.clear();
                            self.media_generation = self.media_generation.wrapping_add(1);
                            self.info("OpenFX plugin authorized for this project session");
                        }
                        Err(error) => self.fail(error),
                    }
                }
                if !effect.valid() {
                    ui.label("Invalid saved filter settings. Remove this filter.");
                    return;
                }
                for control in &effect.controls {
                    let initial = *effect
                        .parameters
                        .get(&control.name)
                        .unwrap_or(&control.default);
                    let mut editable = initial;
                    let value = &mut editable;
                    ui.push_id(&control.name, |ui| match control.kind {
                        OpenFxParameterKind::Boolean => {
                            let mut flag = *value != 0.0;
                            if ui.checkbox(&mut flag, &control.label).changed() {
                                *value = f64::from(flag);
                            }
                        }
                        OpenFxParameterKind::Choice => {
                            egui::ComboBox::from_label(&control.label)
                                .selected_text(
                                    control
                                        .choices
                                        .get(*value as usize)
                                        .map_or("", String::as_str),
                                )
                                .show_ui(ui, |ui| {
                                    for (choice, label) in control.choices.iter().enumerate() {
                                        ui.selectable_value(value, choice as f64, label);
                                    }
                                });
                        }
                        _ => {
                            ui.horizontal(|ui| {
                                let mut drag = egui::DragValue::new(value)
                                    .range(control.minimum..=control.maximum);
                                if control.kind == OpenFxParameterKind::Integer {
                                    drag = drag.speed(1.0).max_decimals(0);
                                } else {
                                    drag = drag.speed(0.01);
                                }
                                ui.add(drag);
                                ui.label(&control.label);
                            });
                        }
                    });
                    if *value != initial {
                        effect.parameters.insert(control.name.clone(), *value);
                    }
                }
                if ui.button("Reset parameters").clicked() {
                    effect.parameters = effect
                        .controls
                        .iter()
                        .map(|p| (p.name.clone(), p.default))
                        .collect();
                }
            });
        }
        if let Some(index) = remove {
            effects.remove(index);
        }
        if let Some(index) = move_up.filter(|i| *i < effects.len()) {
            effects.swap(index, index - 1);
        }
        if !effects.is_empty() && ui.button("Remove all OpenFX filters").clicked() {
            effects.clear();
        }
        if effects != original_effects {
            self.run_gesture(ctx, Command::SetOpenFxEffects { clip, effects });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settings() -> Result<OpenFxEffect, Box<dyn std::error::Error>> {
        let description = cpu::EffectDescription {
            plugin: Plugin {
                identifier: "test.inspector".into(),
                api: "OfxImageEffectPluginAPI".into(),
                api_version: 1,
                version_major: 1,
                version_minor: 0,
            },
            label: "Inspector reference".into(),
            parameters: vec![
                cpu::Parameter {
                    name: "mix".into(),
                    label: "Mix".into(),
                    kind: cpu::ParameterKind::Double,
                    default: 1.0,
                    minimum: 0.0,
                    maximum: 1.0,
                    choices: vec![],
                },
                cpu::Parameter {
                    name: "offset".into(),
                    label: "Offset".into(),
                    kind: cpu::ParameterKind::Integer,
                    default: 0.0,
                    minimum: -10.0,
                    maximum: 10.0,
                    choices: vec![],
                },
                cpu::Parameter {
                    name: "on".into(),
                    label: "On".into(),
                    kind: cpu::ParameterKind::Boolean,
                    default: 1.0,
                    minimum: 0.0,
                    maximum: 1.0,
                    choices: vec![],
                },
                cpu::Parameter {
                    name: "channels".into(),
                    label: "Channels".into(),
                    kind: cpu::ParameterKind::Choice,
                    default: 0.0,
                    minimum: 0.0,
                    maximum: 1.0,
                    choices: vec!["RGB".into(), "Red only".into()],
                },
            ],
        };
        Ok(picasso_ofx::editor::effect_settings(
            &std::env::current_exe()?,
            0,
            description,
        )?)
    }
    fn app(ctx: &Context) -> StudioApp {
        let mut app = StudioApp::new(ctx);
        app.session = picasso_core::Session::new(picasso_core::Project::demo());
        app
    }
    #[test]
    fn delayed_attachment_keeps_original_clip_and_undo_history(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let ctx = Context::default();
        let mut app = app(&ctx);
        let first = app.project().tracks[0].clips[0].id;
        let second = app.project().tracks[0].clips[1].id;
        app.selection = Some(second);
        app.finish_openfx_add(first, settings()?);
        assert_eq!(app.project().clip(first).ok_or("clip")?.1.openfx.len(), 1);
        assert!(app
            .project()
            .clip(second)
            .ok_or("clip")?
            .1
            .openfx
            .is_empty());
        assert!(app.session.undo());
        assert!(app.project().clip(first).ok_or("clip")?.1.openfx.is_empty());
        Ok(())
    }
    #[test]
    fn new_project_discards_old_async_results_and_authorization(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let ctx = Context::default();
        let mut app = app(&ctx);
        let binary = std::env::current_exe()?;
        app.openfx_ui.host.allow(&binary)?;
        let (tx, rx) = mpsc::channel();
        app.openfx_ui.rx = Some(rx);
        tx.send(Ok(Reply::Inventory(binary.clone(), vec![])))?;
        app.epoch += 1;
        app.poll_openfx(&ctx);
        assert!(app.openfx_ui.candidates.is_none());
        assert!(!app.openfx_ui.host.is_allowed(&binary));
        Ok(())
    }
    #[test]
    fn inspector_can_draw_saved_controls_without_loading_plugins(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let ctx = Context::default();
        let mut app = app(&ctx);
        let clip = app.project().tracks[0].clips[0].id;
        app.run(Command::SetOpenFxEffects {
            clip,
            effects: vec![settings()?],
        });
        let revision = app.session.revision();
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                app.openfx_controls(ui, &ctx, clip)
            });
            output.textures_delta.clear();
        }
        assert_eq!(app.session.revision(), revision);
        assert!(!app.openfx_ui.host.is_allowed(&std::env::current_exe()?));
        Ok(())
    }
}

#[cfg(test)]
mod revision_tests {
    use super::*;
    use picasso_render::OpenFxProcessor;
    #[test]
    fn failed_stills_only_report_errors_for_the_current_revision(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        for stale in [true, false] {
            let revision = app.session.revision();
            let (tx, rx) = mpsc::channel();
            app.openfx_ui.rx = Some(rx);
            tx.send(Ok(Reply::Picture {
                action: PictureAction::Export,
                result: Err("still rendering failed".into()),
                revision,
                frame: 0,
                clip: None,
            }))?;
            if stale {
                app.run(Command::RenameProject {
                    name: "Edited".into(),
                });
            }
            app.poll_openfx(&ctx);
            assert_eq!(app.openfx_ui.message == "still rendering failed", !stale);
            assert!(app.openfx_ui.rx.is_none());
        }
        Ok(())
    }
    #[test]
    fn obsolete_render_errors_do_not_stop_the_new_revision(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.session = picasso_core::Session::new(picasso_core::Project::demo());
        let effect = OpenFxEffect {
            binary: std::env::current_exe()?.to_string_lossy().into_owned(),
            identifier: "test".into(),
            plugin_index: 0,
            version: [1, 0],
            label: "Test".into(),
            enabled: true,
            controls: vec![],
            parameters: Default::default(),
        };
        assert!(app
            .openfx_ui
            .host
            .process(
                &effect,
                &mut [0; 4],
                picasso_render::OpenFxFrame {
                    width: 1,
                    height: 1,
                    time: 0.0,
                    frame_rate: 24.0
                }
            )
            .is_err());
        app.run(Command::RenameProject {
            name: "New revision".into(),
        });
        app.playing = true;
        app.poll_openfx(&ctx);
        assert!(app.playing);
        Ok(())
    }
}
