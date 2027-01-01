//! Explicit optional IMF authoring action. This snapshot render has its own progress and cancel
//! window, independent from ordinary video file queue settings or project changes.
#[cfg(not(target_arch = "wasm32"))]
mod native {
    use crate::{
        app::StudioApp,
        platform::{self, Incoming},
    };
    use std::{
        path::Path,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
        time::Duration,
    };
    #[derive(Debug)]
    pub(crate) struct ImfJob {
        id: u64,
        path: String,
        picture_frames: u64,
        done: Arc<AtomicU64>,
        total: Arc<AtomicU64>,
        cancel: Arc<AtomicBool>,
    }
    #[derive(Debug)]
    struct AudioRow {
        id: u64,
        language: String,
        path: String,
    }
    #[derive(Debug)]
    struct ImfConfig {
        epoch: u64,
        open: bool,
        primary: String,
        rows: Vec<AudioRow>,
        next: u64,
        browsing: Option<u64>,
        pending: Option<picasso_export::imf::AudioOptions>,
        error: String,
    }
    fn config_id() -> egui::Id {
        egui::Id::new("imf_audio_config")
    }
    type SharedConfig = Arc<Mutex<ImfConfig>>;
    #[cfg(test)]
    pub(super) fn set_test_config(ctx: &egui::Context, options: picasso_export::imf::AudioOptions) {
        let state = ctx
            .data(|d| d.get_temp::<SharedConfig>(config_id()))
            .unwrap();
        let mut state = state.lock().unwrap();
        state.pending = Some(options);
        state.open = false;
    }

    impl StudioApp {
        pub(crate) fn pick_imf_export(&mut self, ctx: &egui::Context) {
            if self.imf_job.is_some() {
                self.fail("An IMF export is already running");
                return;
            }
            if let Err(e) =
                picasso_export::imf::validate_profile(self.project(), 0, self.project().duration())
            {
                self.fail(e);
                return;
            }
            if let Err(e) = picasso_export::imf::Tools::from_env() {
                self.fail(e);
                return;
            }
            ctx.data_mut(|d| {
                d.insert_temp(
                    config_id(),
                    Arc::new(Mutex::new(ImfConfig {
                        epoch: self.epoch,
                        open: true,
                        primary: "und".into(),
                        rows: Vec::new(),
                        next: 0,
                        browsing: None,
                        pending: None,
                        error: String::new(),
                    })),
                )
            });
            ctx.request_repaint();
        }
        pub(crate) fn start_imf_export(&mut self, path: String, epoch: u64) {
            if self.epoch != epoch || self.imf_job.is_some() {
                return;
            }
            let tools = match picasso_export::imf::Tools::from_env() {
                Ok(t) => t,
                Err(e) => {
                    self.fail(e);
                    return;
                }
            };
            let project = self.project().clone();
            let end = project.duration();
            if let Err(e) = picasso_export::imf::validate_profile(&project, 0, end) {
                self.fail(e);
                return;
            }
            let audio_options = self
                .ctx
                .data(|d| d.get_temp::<SharedConfig>(config_id()))
                .and_then(|state| {
                    state.lock().ok().and_then(|mut s| {
                        if s.epoch == epoch {
                            s.pending.take()
                        } else {
                            None
                        }
                    })
                })
                .unwrap_or_default();
            if let Err(e) = picasso_export::imf::validate_audio_options(&audio_options) {
                self.fail(e);
                return;
            }
            let cache = self.cache.originals().blocking(); // no proxy substitution for delivery
            let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
            static SERIAL: AtomicU64 = AtomicU64::new(0);
            let id = SERIAL.fetch_add(1, Ordering::Relaxed);
            let done = Arc::new(AtomicU64::new(0));
            let total = Arc::new(AtomicU64::new(
                end + 4 + audio_options.alternate.len() as u64,
            ));
            let cancel = Arc::new(AtomicBool::new(false));
            self.imf_job = Some(ImfJob {
                id,
                path: path.clone(),
                picture_frames: end,
                done: done.clone(),
                total: total.clone(),
                cancel: cancel.clone(),
            });
            self.info("Authoring and validating IMF package");
            std::thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    picasso_export::imf::render_with_audio(
                        &project,
                        &cache,
                        0,
                        end,
                        Path::new(&path),
                        &tools,
                        &audio_options,
                        &mut |d, t| {
                            done.store(d, Ordering::Relaxed);
                            total.store(t, Ordering::Relaxed);
                            ctx.request_repaint();
                            !cancel.load(Ordering::Relaxed)
                        },
                    )
                }))
                .map_err(|_| "IMF export stopped unexpectedly".to_string())
                .and_then(|r| r.map_err(|e| e.to_string()))
                .map(|()| path);
                inbox.push(&ctx, Incoming::ImfCompleted { id, result });
            });
        }
        pub(crate) fn finish_imf_export(&mut self, id: u64, result: Result<String, String>) {
            if !self.imf_job.as_ref().is_some_and(|job| job.id == id) {
                return;
            }
            self.imf_job = None;
            match result {
                Ok(path) => self.info(format!("IMF package validated: {path}")),
                Err(e) => self.fail(e),
            }
        }
        fn imf_audio_config_window(&self, ctx: &egui::Context) {
            let Some(shared) = ctx.data(|d| d.get_temp::<SharedConfig>(config_id())) else {
                return;
            };
            let Ok(mut state) = shared.lock() else { return };
            if state.epoch != self.epoch || !state.open {
                return;
            }
            let mut open = state.open;
            let mut browse = None;
            let mut remove = None;
            let mut ready = false;
            egui::Window::new("IMF delivery — audio masters")
                .collapsible(false).resizable(true).default_width(560.0).open(&mut open)
                .show(ctx,|ui|{
                    ui.strong(picasso_export::imf::PROFILE);
                    ui.label("The timeline's complete mix is the primary stereo track. Optional alternate mixes remain separate virtual audio tracks, not summed.");
                    ui.horizontal(|ui|{
                        ui.label("Primary language");ui.add(egui::TextEdit::singleline(&mut state.primary).desired_width(90.0));ui.label("e.g. en, pt-PT, und");
                    });
                    ui.separator();
                    ui.label("Alternate audio masters • exact timeline length, 48 kHz stereo PCM24 WAV");
                    let busy=state.browsing.is_some();
                    for row in &mut state.rows{
                        ui.horizontal(|ui|{
                            ui.add(egui::TextEdit::singleline(&mut row.language).desired_width(75.0).hint_text("Language"));
                            ui.add(egui::TextEdit::singleline(&mut row.path).desired_width(260.0).hint_text("Master.wav"));
                            if ui.add_enabled(!busy,egui::Button::new("Browse…")).clicked(){browse=Some(row.id);}
                            if ui.small_button("Remove").clicked(){remove=Some(row.id);}
                        });
                    }
                    if let Some(id)=remove{state.rows.retain(|r|r.id!=id);}
                    if ui.add_enabled(state.rows.len()<picasso_export::imf::MAX_ALTERNATE_AUDIO,egui::Button::new("Add alternate master")).clicked(){
                        let id=state.next;state.next+=1;state.rows.push(AudioRow{id,language:String::new(),path:String::new()});
                    }
                    if !state.error.is_empty(){ui.colored_label(ui.visuals().error_fg_color,&state.error);}
                    if ui.add_enabled(!busy,egui::Button::new("Choose package destination…")).clicked(){
                        let options=picasso_export::imf::AudioOptions{primary_language:state.primary.trim().to_owned(),alternate:state.rows.iter().map(|r|picasso_export::imf::AlternateAudio{language:r.language.trim().to_owned(),path:r.path.trim().into()}).collect()};
                        match picasso_export::imf::validate_audio_options(&options) {
                            Ok(())=>{state.pending=Some(options);state.error.clear();ready=true;}
                            Err(e)=>state.error=e.to_string()
                        }
                    }
                });
            state.open = open && !ready;
            if let Some(id) = browse {
                state.browsing = Some(id);
            }
            drop(state);
            if let Some(id) = browse {
                let ctx = ctx.clone();
                let shared = shared.clone();
                std::thread::spawn(move || {
                    let selected = rfd::FileDialog::new()
                        .set_title("Choose alternate full-length PCM24 WAV master")
                        .add_filter("WAV audio", &["wav"])
                        .pick_file();
                    if let Ok(mut state) = shared.lock() {
                        if let Some(path) = selected {
                            if let Some(row) = state.rows.iter_mut().find(|r| r.id == id) {
                                row.path = path.to_string_lossy().into_owned();
                            }
                        }
                        state.browsing = None;
                    }
                    ctx.request_repaint();
                });
            }
            if ready {
                let name = format!("{}-IMF", crate::autosave::slug(&self.project().name));
                platform::pick_imf_destination(self.inbox.clone(), ctx.clone(), self.epoch, name);
            }
        }
        pub(crate) fn imf_progress_window(&self, ctx: &egui::Context) {
            self.imf_audio_config_window(ctx);
            let Some(job) = &self.imf_job else {
                return;
            };
            let done = job.done.load(Ordering::Relaxed);
            let total = job.total.load(Ordering::Relaxed).max(1);
            egui::Window::new("IMF Package")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(picasso_export::imf::PROFILE);
                    ui.label(&job.path);
                    ui.add(
                        egui::ProgressBar::new((done as f32 / total as f32).clamp(0., 1.))
                            .show_percentage(),
                    );
                    ui.label(if job.cancel.load(Ordering::Relaxed) {
                        "Cancelling…"
                    } else if done < job.picture_frames {
                        "Encoding JPEG2000 pictures"
                    } else {
                        "Writing and independently validating the package"
                    });
                    if ui
                        .add_enabled(
                            !job.cancel.load(Ordering::Relaxed),
                            egui::Button::new("Cancel"),
                        )
                        .clicked()
                    {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                });
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::ImfJob;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use crate::{app::StudioApp, menu::Act, platform::Incoming};
    use picasso_core::{Command, MediaSource, Outcome};
    #[test]
    #[ignore = "requires explicit IMF external tool environment"]
    fn gui_imf_destination_authors_valid_package_from_actual_project() {
        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        app.run(Command::SetFormat {
            width: 1920,
            height: 1080,
            fps: picasso_core::Fps { num: 24, den: 1 },
        })
        .unwrap();
        let Outcome::Media(media) = app
            .run(Command::AddMedia {
                name: "blue".into(),
                source: MediaSource::Solid { rgb: [0, 0, 255] },
                length: None,
                default_duration: 1,
            })
            .unwrap()
        else {
            panic!()
        };
        app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media,
            start: 0,
            duration: Some(1),
            with_sound: false,
        })
        .unwrap();
        assert!(app.act_enabled(Act::ExportImf));
        let dir = std::env::temp_dir().join(format!("picasso-gui-imf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let target = dir.join("master");
        app.inbox.push(
            &ctx,
            Incoming::ImfDestination {
                path: target.to_string_lossy().into_owned(),
                epoch: app.epoch,
            },
        );
        app.process_inbox();
        assert!(app.imf_job.is_some());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while app.imf_job.is_some() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
            app.process_inbox();
        }
        assert!(target.join("ASSETMAP.xml").is_file());
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 5);
        // The actual menu configuration/destination handoff carries alternate audio options.
        app.pick_imf_export(&ctx);
        let alternate = dir.join("pt.wav");
        let mut wave = picasso_audio::wav_header(picasso_audio::WavFormat::Pcm24, 48_000, 2000)
            .unwrap()
            .to_vec();
        let mut pcm = Vec::new();
        picasso_audio::encode_wav(
            picasso_audio::WavFormat::Pcm24,
            &vec![0.125; 4000],
            &mut pcm,
        );
        wave.extend(pcm);
        std::fs::write(&alternate, wave).unwrap();
        super::native::set_test_config(
            &ctx,
            picasso_export::imf::AudioOptions {
                primary_language: "en".into(),
                alternate: vec![picasso_export::imf::AlternateAudio {
                    language: "pt".into(),
                    path: alternate,
                }],
            },
        );
        let multi = dir.join("multilingual");
        app.inbox.push(
            &ctx,
            Incoming::ImfDestination {
                path: multi.to_string_lossy().into_owned(),
                epoch: app.epoch,
            },
        );
        app.process_inbox();
        assert!(app.imf_job.is_some());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while app.imf_job.is_some() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
            app.process_inbox();
        }
        assert_eq!(std::fs::read_dir(&multi).unwrap().count(), 6);
        assert!(multi.join("AUDIO-002.mxf").is_file());

        std::fs::remove_dir_all(dir).unwrap();
    }
}
