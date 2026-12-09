//! The application: state shared by the pages, commands, shortcuts and the frame loop.

use std::collections::BTreeSet;
use std::path::Path;

use egui::{vec2, Context, Ui};
use picasso_decode::FrameProvider;
use picasso_core::{ClipId, Command, MediaId, MediaSource, Outcome, Project, Session, TrackKind};
use picasso_render::{Decoded, MediaCache};

use crate::actions::{ClipCopy, MarkerDialog, Overlays, PlayRange};
use crate::chrome::{Screen, DESIGN_WIDTH};
use crate::color_page::ColorPage;
use crate::platform::{self, ImportedFile, Inbox, Incoming};
use crate::pool::Pool;
use crate::queue::Deliver;
use crate::theme;
use crate::timeline::{Mode, TimelineView};
use crate::viewer::{preview_size, Viewer, ViewerKey};

/// A page of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Media,
    Cut,
    Edit,
    Color,
    Capture,
    Effects,
    Audio,
    Deliver,
}

/// The timeline starts at this time of day, as in most editing programs (01:00:00:00).
const START_SECONDS: i64 = 3600;

/// The line at the bottom that says what just happened.
#[derive(Default)]
pub(crate) struct Status {
    pub text: String,
    pub error: bool,
}

/// What a highlighted copy of the project was made for: the project's stamp, the clip and node.
type HighlightStamp = ((u64, u64, u64), picasso_core::ClipId, usize);

/// What tracking a Color page window found: one motion matrix per analyzed frame (in normalized
/// picture coordinates, as `TrackData` stores them), and where the tracked region sat on average
/// (fractions of the picture's width and height).
pub(crate) struct WindowTrackResult {
    pub matrices: Vec<[[f32; 3]; 3]>,
    pub center: [f32; 2],
    pub frames: usize,
}

pub struct StudioApp {
    pub(crate) session: Session,
    pub(crate) cache: MediaCache,
    /// Plays the project's sound and measures its level.
    pub(crate) sound: crate::sound::Sound,
    /// The level of the left and right channels, for the meter.
    pub(crate) meter: (f32, f32),
    /// The same for each track, in the order of the project's tracks.
    pub(crate) track_meters: Vec<(f32, f32)>,
    /// Asked to repaint when something finishes in the background.
    pub(crate) ctx: Context,
    /// Changes when a picture is added to `cache`.
    pub(crate) media_generation: u64,
    /// Changes when another project is opened, so renders of the old one are not reused.
    pub(crate) epoch: u64,
    pub(crate) page: Page,
    /// "Change Project Frame Rate?", while it waits for an answer.
    pub(crate) fps_prompt: Option<crate::fps_prompt::FpsPrompt>,
    /// "Exit Picasso Suite?" is on screen: the window was asked to close with unsaved changes.
    pub(crate) exit_prompt: bool,
    /// "Save Project" was chosen in it: the window closes once the project is written.
    pub(crate) exit_after_save: bool,
    /// The project was written for the exit: the window closes on the next frame.
    pub(crate) exit_now: bool,
    /// When the last autosave was written.
    pub(crate) autosave_at: std::time::Instant,
    /// An autosave could not be written: said once, not every minute.
    pub(crate) autosave_failed: bool,
    /// An autosave newer than its project was found: "Recover unsaved changes?" is on screen.
    pub(crate) recover: Option<crate::autosave::Found>,
    /// An autosave is being opened: it must not ask about itself.
    pub(crate) recovering: bool,
    pub(crate) playhead: u64,
    pub(crate) playing: bool,
    pub(crate) play_accum: f64,
    pub(crate) selection: Option<ClipId>,
    /// The other selected clips, when several are selected.
    pub(crate) selected_more: BTreeSet<ClipId>,
    /// The words of the title being typed in the Inspector, kept until the field is left.
    pub(crate) title_draft: Option<(picasso_core::MediaId, String)>,
    /// Sound tracks armed for recording (the R buttons of the Audio page).
    pub(crate) armed: BTreeSet<picasso_core::TrackId>,
    /// Set while the Audio page draws its timeline: only sound tracks, rows this tall.
    pub(crate) audio_row_h: Option<f32>,
    /// The loudness meter of the Audio page, and whether it is paused.
    pub(crate) loudness: picasso_audio::Loudness,
    pub(crate) loudness_paused: bool,
    /// What is heard apart from the project: solo, the bus, the volume and DIM.
    pub(crate) monitor: crate::monitor::Monitor,
    /// Counts the changes of `monitor`, so the sound is planned again.
    monitor_generation: u64,
    /// The project as heard, for the stamp (epoch, revision, monitor generation) it was made for.
    heard: Option<((u64, u64, u64), picasso_core::Project)>,
    /// The project with the Color page's node showing its key (Highlight), for the stamp,
    /// clip and node it was made for, with its content hash.
    pub(crate) highlighted: Option<(HighlightStamp, picasso_core::Project, u64)>,
    /// The codec of each media item as the Deliver page shows it.
    pub(crate) codec_labels: std::collections::HashMap<picasso_core::MediaId, String>,
    /// Videos whose codec is to be read from their file in the background: the media and its
    /// path.
    pub(crate) codec_wanted: Vec<(picasso_core::MediaId, String)>,
    /// How many video and sound files are being read in the background, to be imported when
    /// they arrive.
    pub(crate) probing: usize,
    /// The worker that reads those files, one after another so they arrive in order.
    #[cfg(not(target_arch = "wasm32"))]
    prober: Option<std::sync::mpsc::Sender<(ImportedFile, bool)>>,
    /// Files given on the command line with `--place`: put on the timeline once imported.
    place_paths: Vec<String>,
    /// `--play` on the command line: playback starts from the beginning once the files given
    /// are imported and placed (for timing playback with `PICASSO_PERF`).
    play_when_placed: bool,
    /// Set while `open_path_now` imports: the file is read on the spot, not in the background.
    sync_import: bool,
    pub(crate) clipboard: Vec<ClipCopy>,
    pub(crate) play_speed: f64,
    pub(crate) play_range: Option<PlayRange>,
    pub(crate) overlays: Overlays,
    pub(crate) viewer_full: bool,
    pub(crate) cinema: bool,
    pub(crate) scopes_visible: bool,
    pub(crate) marker_dialog: Option<MarkerDialog>,
    pub(crate) show_about: bool,
    /// Keep the desktop LUT browser open between frames.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) show_luts: bool,
    /// The credits line under About, which shift-clicking the version number opens.
    pub(crate) show_credits: bool,
    /// Help > Check for Updates.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) updater: crate::update::Updater,
    /// The project as last saved or opened, for Revert.
    pub(crate) saved_text: Option<String>,
    /// What is known about each imported file (size, codecs, length), kept in the project file.
    pub(crate) media_facts: std::collections::HashMap<MediaId, crate::projectfile::MediaMetadata>,
    pub(crate) pending_saved: Option<String>,
    pub(crate) selected_media: Option<MediaId>,
    /// The pool's other chosen clips (Ctrl/Cmd+click picks and ranges); `selected_media` is the
    /// main one.
    pub(crate) pool_more: BTreeSet<MediaId>,
    /// Where the media pool was drawn last frame, so Ctrl+A over it picks its clips.
    pub(crate) pool_rect: Option<egui::Rect>,
    /// The pool clips' screen rects as last drawn, for the drag-selection marquee.
    pub(crate) pool_item_rects: Vec<(MediaId, egui::Rect)>,
    /// Where a drag-selection in the pool started, while it lasts.
    pub(crate) pool_marquee: Option<egui::Pos2>,
    /// The pool clip being dragged to the timeline, with its thumbnail, for the floating preview.
    pub(crate) pool_drag: Option<(MediaId, Option<egui::TextureId>)>,
    pub(crate) viewer: Viewer,
    pub(crate) timeline: TimelineView,
    pub(crate) cut_detail: TimelineView,
    pub(crate) cut_overview: TimelineView,
    /// The rows the Cut page's timelines showed last frame: name, sound or not, a selected clip
    /// on the track, the track's index, top and height (screen points), for the labels beside
    /// them and for selecting a track's clips by clicking its name.
    pub(crate) cut_rows_overview: Vec<(String, bool, bool, usize, f32, f32)>,
    pub(crate) cut_rows_detail: Vec<(String, bool, bool, usize, f32, f32)>,
    pub(crate) looping: bool,
    /// Timeline proxy mode: the viewer shows video this many times smaller on each side
    /// (1 is off, then 2, 4 or 8). Exports always use the whole picture.
    pub(crate) proxy: u32,
    /// Small copies of video files, made for smooth editing, and where they are.
    pub(crate) proxies: crate::proxy::Store,
    /// The copies being made now, and the files waiting for theirs.
    pub(crate) proxy_jobs: crate::proxy::Jobs,
    /// Whether the viewer reads those copies instead of the files (Playback > Use Optimised
    /// Media). Exports read them only when the Deliver page says so.
    pub(crate) use_optimised: bool,
    /// What the cache's copies were last worked out from, so they are worked out only when the
    /// media or the copies change.
    pub(crate) proxy_stamp: u64,
    /// The colour node the Color page edits (0 is the first), kept within the clip's nodes.
    pub(crate) color_node: usize,
    /// Viewer pictures already made, in memory and on disk.
    pub(crate) render_cache: crate::render_cache::RenderCache,
    /// The graphics card and the graphics interface the window draws with, when the platform
    /// says.
    pub(crate) graphics: Option<(String, String)>,
    pub(crate) show_settings: bool,
    /// Whether the Edit page shows the inspector in place of the timeline viewer.
    pub(crate) inspector_open: bool,
    /// Whether the Edit page shows the Effects Library in place of the media pool.
    pub(crate) effects_library_open: bool,
    pub(crate) effects_library: crate::effects_library::EffectsLibrary,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) asset_library: crate::asset_library::AssetLibrary,
    /// The window title last sent, so it is sent again only when it changes.
    window_title: String,
    pub(crate) show_projects: bool,
    /// The project manager shown before the editor.
    pub(crate) manager: crate::project_manager::ProjectManager,
    pub(crate) pool: Pool,
    pub(crate) media: crate::media::MediaPage,
    pub(crate) deliver_ui: crate::deliver::DeliverUi,
    pub(crate) color: ColorPage,
    /// The small windows and settings of the menus (Change Clip Speed, Position Lock...).
    pub(crate) extra: crate::menu_extra::Extra,
    pub(crate) multicam: crate::multicam_ui::MulticamUi,
    /// The Edit page's source viewer.
    pub(crate) source: crate::source_viewer::SourceViewer,
    /// A recording in progress on the Audio page.
    pub(crate) recording: crate::recording::Recording,
    pub(crate) deliver: Deliver,
    pub(crate) status: Status,
    pub(crate) inbox: Inbox,
    /// Where the project was opened from or saved to (desktop only).
    pub(crate) project_path: Option<String>,
    pub(crate) show_shortcuts: bool,
    /// Whether the "Save Effects Preset" name dialog is open.
    pub(crate) show_effect_preset_name_dialog: bool,
    /// The name being typed in the "Save Effects Preset" dialog, held between frames.
    pub(crate) preset_name: String,
    /// The saved effects presets as last read from disk, and the time (egui seconds) it was
    /// read at: the folder is not read again on every repaint.
    pub(crate) preset_list: (f64, Vec<String>),
    /// Receiver half of the channel the background stabilization analysis sends its result on
    /// (desktop only): raw per-frame matrices, turned into `StabilizationSettings` on the main
    /// thread.
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::type_complexity)]
    pub(crate) stab_rx: Option<
        std::sync::mpsc::Receiver<(picasso_core::ClipId, Result<Vec<[[f32; 3]; 3]>, String>)>,
    >,
    /// Receiver half of the channel the background match-move analysis sends its result on
    /// (desktop only): raw per-frame matrices, turned into `TrackingData` on the main thread.
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::type_complexity)]
    pub(crate) match_move_rx: Option<
        std::sync::mpsc::Receiver<(
            picasso_core::ClipId,
            picasso_core::TrackPoint,
            Result<Vec<picasso_core::Matrix3>, String>,
        )>,
    >,
    /// Receiver half of the channel the background Color page window tracking sends its result
    /// on (desktop only): the clip, the node, the window's index and what was tracked.
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::type_complexity)]
    pub(crate) window_track_rx: Option<
        std::sync::mpsc::Receiver<(
            picasso_core::ClipId,
            usize,
            usize,
            Result<WindowTrackResult, String>,
        )>,
    >,
}

/// What a video or sound file says about itself (its media id is filled in when it is added).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn probe_file(
    path: &str,
    sound_only: bool,
) -> Result<picasso_media::MediaMetadata, String> {
    let path = std::path::Path::new(path);
    if sound_only {
        picasso_media::MediaMetadata::probe_audio(0, path)
    } else {
        picasso_media::MediaMetadata::probe_video(0, path)
    }
    .map_err(|e| e.to_string())
}

impl StudioApp {
    /// A new app with an empty project.
    pub fn new(ctx: &Context) -> Self {
        theme::install(ctx);
        // The files the last update renamed while they were in use.
        #[cfg(not(target_arch = "wasm32"))]
        crate::update::clean_up();
        #[allow(unused_mut)] // set below outside the tests
        let mut app = Self::with_project(ctx, Project::start("New Project"));
        // The tests keep the defaults: a user's own keys must not change what they check.
        #[cfg(not(test))]
        {
            app.extra.prefs = crate::prefs::Preferences::load();
            app.extra.prefs.apply();
            // "Use Optimised Media" is a preference for this computer, like hardware decoding.
            app.use_optimised = app.extra.prefs.optimised_media;
        }
        // Which graphics cards' encoders work here, for the Deliver page.
        #[cfg(not(target_arch = "wasm32"))]
        picasso_export::check_hardware();
        // Work that was never saved and is still here from a crash.
        #[cfg(not(test))]
        app.look_for_orphan_autosave();
        app
    }

    fn with_project(ctx: &Context, project: Project) -> Self {
        let mut app = Self {
            session: Session::new(project),
            cache: crate::video::new_cache(ctx),
            sound: crate::sound::Sound::new(ctx),
            meter: (0.0, 0.0),
            track_meters: Vec::new(),
            ctx: ctx.clone(),
            media_generation: 0,
            epoch: 0,
            page: Page::Cut,
            playhead: 0,
            playing: false,
            play_accum: 0.0,
            selection: None,
            selected_more: BTreeSet::new(),
            audio_row_h: None,
            armed: BTreeSet::new(),
            title_draft: None,
            loudness: picasso_audio::Loudness::new(),
            loudness_paused: false,
            monitor: crate::monitor::Monitor::default(),
            monitor_generation: 0,
            heard: None,
            highlighted: None,
            codec_labels: std::collections::HashMap::new(),
            codec_wanted: Vec::new(),
            probing: 0,
            #[cfg(not(target_arch = "wasm32"))]
            prober: None,
            place_paths: Vec::new(),
            play_when_placed: false,
            sync_import: false,
            clipboard: Vec::new(),
            play_speed: 1.0,
            play_range: None,
            overlays: Overlays::default(),
            viewer_full: false,
            cinema: false,
            scopes_visible: true,
            marker_dialog: None,
            show_about: false,
            #[cfg(not(target_arch = "wasm32"))]
            show_luts: false,
            show_credits: false,
            #[cfg(not(target_arch = "wasm32"))]
            updater: crate::update::Updater::default(),
            saved_text: None,
            media_facts: std::collections::HashMap::new(),
            pending_saved: None,
            selected_media: None,
            pool_more: BTreeSet::new(),
            pool_rect: None,
            pool_item_rects: Vec::new(),
            pool_marquee: None,
            pool_drag: None,
            viewer: Viewer::default(),
            timeline: TimelineView::new(Mode::Edit),
            cut_detail: TimelineView::new(Mode::Detail),
            cut_overview: TimelineView::new(Mode::Overview),
            cut_rows_overview: Vec::new(),
            cut_rows_detail: Vec::new(),
            looping: false,
            proxy: 1,
            // The tests keep away from the user's data folder; a test that wants copies says
            // where they are.
            proxies: if cfg!(test) {
                crate::proxy::Store::load_from(None)
            } else {
                crate::proxy::Store::load()
            },
            proxy_jobs: crate::proxy::Jobs::default(),
            use_optimised: true,
            proxy_stamp: 0,
            source: crate::source_viewer::SourceViewer::default(),
            recording: crate::recording::Recording::default(),
            extra: crate::menu_extra::Extra::default(),
            fps_prompt: None,
            exit_prompt: false,
            exit_after_save: false,
            exit_now: false,
            autosave_at: std::time::Instant::now(),
            autosave_failed: false,
            recover: None,
            recovering: false,
            multicam: crate::multicam_ui::MulticamUi::default(),
            color_node: 0,
            render_cache: crate::render_cache::RenderCache::new(),
            graphics: None,
            show_settings: false,
            inspector_open: false,
            effects_library_open: false,
            effects_library: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            asset_library: Default::default(),
            window_title: String::new(),
            show_projects: false,
            manager: crate::project_manager::ProjectManager::default(),
            pool: Pool::default(),
            media: crate::media::MediaPage::default(),
            deliver_ui: crate::deliver::DeliverUi::default(),
            color: ColorPage::default(),
            // In the browser `Deliver` has no fields; on the desktop it does.
            #[allow(clippy::default_constructed_unit_structs)]
            deliver: Deliver::default(),
            status: Status::default(),
            inbox: Inbox::default(),
            project_path: None,
            show_shortcuts: false,
            show_effect_preset_name_dialog: false,
            preset_name: String::new(),
            preset_list: (f64::NEG_INFINITY, Vec::new()),
            #[cfg(not(target_arch = "wasm32"))]
            stab_rx: None,
            #[cfg(not(target_arch = "wasm32"))]
            match_move_rx: None,
            #[cfg(not(target_arch = "wasm32"))]
            window_track_rx: None,
        };
        // A project opened at the start may already have copies of its files.
        app.refresh_proxies();
        app
    }

    // ----- status -----

    pub(crate) fn info(&mut self, text: impl Into<String>) {
        self.status = Status {
            text: text.into(),
            error: false,
        };
        #[cfg(not(target_arch = "wasm32"))]
        crate::session_log::status(false, &self.status.text);
    }

    pub(crate) fn fail(&mut self, error: impl std::fmt::Display) {
        self.status = Status {
            text: error.to_string(),
            error: true,
        };
        #[cfg(not(target_arch = "wasm32"))]
        crate::session_log::status(true, &self.status.text);
    }

    // ----- commands -----

    /// Runs a command as one undo step; a refusal is shown in the status line.
    /// Changes what is heard (solo, the bus, the volume, DIM).
    pub(crate) fn set_monitor(&mut self, change: impl FnOnce(&mut crate::monitor::Monitor)) {
        change(&mut self.monitor);
        self.monitor_generation += 1;
    }

    pub(crate) fn run(&mut self, command: Command) -> Option<Outcome> {
        match self.session.dispatch(command) {
            Ok(outcome) => Some(outcome),
            Err(e) => {
                self.fail(e);
                None
            }
        }
    }

    /// Runs several commands as one undo step; a refusal is shown in the status line.
    pub(crate) fn run_all(&mut self, commands: Vec<Command>) {
        if let Err(e) = self.session.dispatch_all(commands) {
            self.fail(e);
        }
    }

    /// Runs a command that is part of a drag: the whole drag is one undo step.
    pub(crate) fn run_gesture(&mut self, ctx: &Context, command: Command) {
        let dragging = ctx.input(|i| i.pointer.any_down() || i.pointer.any_released());
        let result = if dragging {
            self.session.dispatch_gesture(command)
        } else {
            self.session.dispatch(command)
        };
        if let Err(e) = result {
            self.fail(e);
        }
    }

    /// Applies a background stabilization analysis result to the given clip as one undo step.
    /// The measured camera path goes in; the settings the user has now (method, smoothness, crop)
    /// stay as they are, including any change made while the analysis was running.
    pub(crate) fn apply_stabilization_result(&mut self) {
        let Some((clip_id, result)) = self.stab_rx.as_mut().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        let matrices = match result {
            Ok(m) => m,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let Some((_, clip)) = self.project().clip(clip_id) else {
            return;
        };
        let mut settings = clip.stabilization.clone();
        settings.enabled = true;
        settings.analyzed_transforms = frame_transforms(matrices);
        self.run(Command::SetStabilization {
            clip: clip_id,
            stabilization: settings,
        });
    }

    /// Applies a background match-move result to the given clip as one undo step: the tracked
    /// point and its position in every frame replace the clip's point track. Other tracks (the
    /// Color page windows) are kept.
    pub(crate) fn apply_match_move_result(&mut self) {
        let Some((clip_id, point, result)) =
            self.match_move_rx.as_mut().and_then(|rx| rx.try_recv().ok())
        else {
            return;
        };
        let matrices = match result {
            Ok(m) => m,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let Some((_, clip)) = self.project().clip(clip_id) else {
            return;
        };
        let mut tracking_data: Vec<picasso_core::TrackData> = clip
            .tracking_data
            .iter()
            .filter(|t| t.tracker_type != picasso_core::TrackerType::Point)
            .cloned()
            .collect();
        tracking_data.push(picasso_core::TrackData {
            track_id: clip_id.0,
            tracker_type: picasso_core::TrackerType::Point,
            points: vec![point],
            analyzed_frames: frame_transforms(matrices),
        });
        self.run(Command::SetTrackingData {
            clip: clip_id,
            tracking_data,
        });
    }

    /// Applies a background Color page window tracking result as one undo step: the window is
    /// re-centred on the tracked region and the per-frame motion is stored with the clip.
    pub(crate) fn apply_window_track_result(&mut self) {
        let mut finished = false;
        let received = self.window_track_rx.as_mut().and_then(|rx| match rx.try_recv() {
            Ok(result) => {
                finished = true;
                Some(result)
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                finished = true;
                None
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
        });
        if finished {
            self.window_track_rx = None;
        }
        let Some((clip_id, node, index, result)) = received else {
            return;
        };
        let result = match result {
            Ok(result) => result,
            Err(e) => {
                self.fail(format!("window tracking failed: {e}"));
                return;
            }
        };
        let Some((_, clip)) = self.project().clip(clip_id) else {
            return;
        };
        let Some(mut grade) = clip.node(node).cloned() else {
            return;
        };
        let Some(window) = grade.windows.get_mut(index) else {
            return;
        };
        window.center = [
            result.center[0].clamp(-1.0, 2.0),
            result.center[1].clamp(-1.0, 2.0),
        ];
        let tracked = picasso_core::TrackData {
            track_id: index as u64,
            tracker_type: picasso_core::TrackerType::Planar,
            points: vec![picasso_core::TrackPoint {
                id: index as u32,
                x: result.center[0],
                y: result.center[1],
                ..picasso_core::TrackPoint::default()
            }],
            analyzed_frames: result
                .matrices
                .into_iter()
                .enumerate()
                .map(|(i, m)| picasso_core::FrameTransform {
                    frame_number: i as i64,
                    matrix: m,
                })
                .collect(),
        };
        let mut tracking_data: Vec<_> = clip
            .tracking_data
            .iter()
            .filter(|td| {
                !(td.tracker_type == picasso_core::TrackerType::Planar
                    && td.track_id == index as u64)
            })
            .cloned()
            .collect();
        tracking_data.push(tracked);
        self.run_all(vec![
            Command::SetGrade {
                clip: clip_id,
                grade,
                node,
            },
            Command::SetTrackingData {
                clip: clip_id,
                tracking_data,
            },
        ]);
        self.info(format!("Window tracked: {} frames", result.frames));
    }

    /// Measures the camera movement of clip `id` on a background thread, then stores it as one
    /// undo step when it arrives. Desktop only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_stabilization_analysis(
        &mut self,
        ctx: &Context,
        id: picasso_core::ClipId,
        media: String,
        method: picasso_core::StabilizationMethod,
    ) {
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        let times = clip_frame_times_us(self.project(), clip);
        let mode = match method {
            picasso_core::StabilizationMethod::Translation => {
                picasso_track::stabilize::Mode::Translation
            }
            picasso_core::StabilizationMethod::Similarity => {
                picasso_track::stabilize::Mode::Similarity
            }
            picasso_core::StabilizationMethod::Perspective => {
                picasso_track::stabilize::Mode::Perspective
            }
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.stab_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = analyse_camera(&media, &times, mode);
            let _ = tx.send((id, result));
            ctx.request_repaint();
        });
    }

    /// Tracks the point `point` of clip `id` through the clip on a background thread, then
    /// stores the result as one undo step when it arrives. Desktop only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_match_move_analysis(
        &mut self,
        ctx: &Context,
        id: picasso_core::ClipId,
        media: String,
        point: picasso_core::TrackPoint,
    ) {
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        let times = clip_frame_times_us(self.project(), clip);
        let (tx, rx) = std::sync::mpsc::channel();
        self.match_move_rx = Some(rx);
        let ctx = ctx.clone();
        let tracked = point.clone();
        std::thread::spawn(move || {
            let result = track_point(&media, &times, &tracked);
            let _ = tx.send((id, point, result));
            ctx.request_repaint();
        });
    }

    /// Tracks the chosen Color page window's region through the clip on a background thread, then
    /// re-centres the window and stores the motion as one undo step. Desktop only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_window_tracking(
        &mut self,
        ctx: &Context,
        id: picasso_core::ClipId,
        node: usize,
        index: usize,
        media: String,
        window: picasso_color::PowerWindow,
    ) {
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        let times = clip_frame_times_us(self.project(), clip);
        let (tx, rx) = std::sync::mpsc::channel();
        self.window_track_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = track_window(&media, &times, &window);
            let _ = tx.send((id, node, index, result));
            ctx.request_repaint();
        });
    }

    /// Whether a Color page window is being tracked in the background (desktop only).
    pub(crate) fn window_tracking(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.window_track_rx.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    pub(crate) fn project(&self) -> &Project {
        self.session.project()
    }

    /// The node of clip `id` the Color page edits: the chosen one, or the clip's last node when
    /// it has fewer.
    pub(crate) fn node_for(&self, id: ClipId) -> usize {
        self.project()
            .clip(id)
            .map_or(0, |(_, c)| self.color_node.min(c.node_count() - 1))
    }

    /// Sets the timeline proxy mode (1, 2, 4 or 8 times smaller on each side).
    pub(crate) fn set_proxy(&mut self, reduce: u32) {
        self.proxy = reduce.clamp(1, 8);
        self.info(match self.proxy {
            1 => "Timeline proxy mode is off".to_string(),
            n => format!("Timeline proxy mode: 1/{n} resolution while viewing"),
        });
    }

    /// Records the graphics card the window draws with, and warns when it is a software
    /// renderer, which makes playback slow.
    pub fn set_graphics(&mut self, name: &str, api: &str, software: bool) {
        // Shown on the Deliver page and in About; only a software renderer is worth a message.
        if software {
            self.fail(format!(
                "drawing with a software renderer, {name} ({api}): playback will be slow. \
                 Update the graphics driver"
            ));
        }
        self.graphics = Some((name.to_string(), api.to_string()));
    }

    pub(crate) fn go_to(&mut self, frame: u64) {
        self.playhead = frame.min(self.project().duration());
        self.play_accum = 0.0;
    }

    /// Starts playback from the start once the files on the command line are imported and placed
    /// (`--play`).
    pub fn play_when_placed(&mut self) {
        self.play_when_placed = true;
    }

    /// `--play`: starts once nothing is left being read or waiting to be placed.
    fn start_play_when_placed(&mut self) {
        // Nobody is there to answer: the project takes the video's frame rate.
        if self.play_when_placed && self.fps_prompt.is_some() {
            self.answer_fps_prompt(true);
        }
        if self.play_when_placed
            && self.probing == 0
            && self.place_paths.is_empty()
            && self.fps_prompt.is_none()
            && self.project().duration() > 0
        {
            self.play_when_placed = false;
            self.playhead = 0;
            if !self.playing {
                self.toggle_play();
            }
        }
    }

    pub(crate) fn toggle_play(&mut self) {
        if self.playing {
            self.playing = false;
        } else {
            if self.playhead >= self.project().duration() {
                self.playhead = 0;
            }
            self.play_accum = 0.0;
            self.play_speed = 1.0;
            self.play_range = None;
            self.playing = self.project().duration() > 0;
        }
    }

    pub(crate) fn advance(&mut self, ctx: &Context) {
        if !self.playing {
            return;
        }
        let end = self.project().duration();
        self.play_accum +=
            f64::from(ctx.input(|i| i.stable_dt)) * self.project().fps.as_f64() * self.play_speed;
        let whole = self.play_accum.trunc();
        if whole != 0.0 {
            self.play_accum -= whole;
            let next = self.playhead as i64 + whole as i64;
            let limit = self.play_range.map_or(end, |r| r.stop_at.min(end));
            if next <= 0 {
                self.playhead = 0;
                self.finish_playing(end);
            } else if next as u64 >= limit {
                self.playhead = limit;
                self.finish_playing(end);
            } else {
                self.playhead = next as u64;
            }
        }
        ctx.request_repaint();
    }

    /// What happens when playback reaches the end of the timeline or of its range.
    fn finish_playing(&mut self, end: u64) {
        if let Some(range) = self.play_range.take() {
            if let Some(back) = range.return_to {
                self.playhead = back;
            }
            self.playing = false;
        } else if self.looping {
            self.playhead = if self.play_speed < 0.0 { end } else { 0 };
        } else {
            self.playing = false;
        }
    }

    /// The clip the Color page and the inspector work on: the selected clip if the playhead is
    /// in it, else the topmost clip at the playhead.
    pub(crate) fn current_clip(&self) -> Option<ClipId> {
        let project = self.project();
        let at = self.playhead;
        if let Some((_, clip)) = self.selection.and_then(|id| project.clip(id)) {
            if clip.contains(at) {
                return Some(clip.id);
            }
        }
        project
            .tracks
            .iter()
            .rev()
            .filter(|t| t.kind == TrackKind::Video)
            .find_map(|t| Project::clip_at(t, at))
            .map(|c| c.id)
    }

    /// Puts a media item on the timeline at the playhead, on the first track where it fits.
    pub(crate) fn insert_media(&mut self, media: MediaId) {
        let Some(item) = self.project().media(media) else {
            return;
        };
        let duration = item.default_duration;
        let kind = item.source.track_kind();
        let at = self.playhead;
        let fits = |app: &Self| {
            app.project()
                .tracks
                .iter()
                .find(|t| {
                    t.kind == kind && !t.locked && app.project().can_place(t.id, at, duration, None)
                })
                .map(|t| t.id)
        };
        let mut track = fits(self);
        // The first sound on a project that has no audio track makes one.
        if track.is_none()
            && kind == TrackKind::Audio
            && !self.project().tracks.iter().any(|t| t.kind == kind)
        {
            if let Some(Outcome::Track(id)) = self.run(Command::AddTrack { kind }) {
                track = Some(id);
            }
        }
        let Some(track) = track else {
            let what = if kind == TrackKind::Audio {
                "audio"
            } else {
                "video"
            };
            self.fail(format!(
                "there is no free space at the playhead on an unlocked {what} track"
            ));
            return;
        };
        let with_sound = self.has_sound(media);
        if let Some(Outcome::Clip(id)) = self.run(Command::AddClip {
            track,
            media,
            start: at,
            duration: None,
            with_sound,
        }) {
            self.selection = Some(id);
        }
    }

    /// The track an edit at the playhead goes on: the track of the selected clip if it is of the
    /// right kind, else the first unlocked track of that kind.
    fn edit_track(&self, kind: TrackKind) -> Option<picasso_core::TrackId> {
        let project = self.project();
        self.selection
            .and_then(|id| project.clip(id))
            .map(|(t, _)| t)
            .filter(|t| t.kind == kind && !t.locked)
            .or_else(|| project.tracks.iter().find(|t| t.kind == kind && !t.locked))
            .map(|t| t.id)
    }

    /// Insert edit: puts the selected media at the playhead and pushes the rest of the track later.
    pub(crate) fn insert_edit(&mut self) {
        let Some(media) = self.selected_media else {
            self.fail("select media in the pool first");
            return;
        };
        let Some(kind) = self.project().media(media).map(|m| m.source.track_kind()) else {
            return;
        };
        let Some(track) = self.edit_track(kind) else {
            self.fail("there is no unlocked track for that media");
            return;
        };
        let start = self.playhead;
        let with_sound = self.has_sound(media);
        if let Some(Outcome::Clip(id)) = self.run(Command::InsertClip {
            track,
            media,
            start,
            duration: None,
            with_sound,
        }) {
            self.selection = Some(id);
        }
    }

    /// Overwrite edit: puts the selected media at the playhead over what is there.
    pub(crate) fn overwrite_edit(&mut self) {
        let Some(media) = self.selected_media else {
            self.fail("select media in the pool first");
            return;
        };
        let Some(kind) = self.project().media(media).map(|m| m.source.track_kind()) else {
            return;
        };
        let Some(track) = self.edit_track(kind) else {
            self.fail("there is no unlocked track for that media");
            return;
        };
        let start = self.playhead;
        let with_sound = self.has_sound(media);
        if let Some(Outcome::Clip(id)) = self.run(Command::OverwriteClip {
            track,
            media,
            start,
            duration: None,
            with_sound,
        }) {
            self.selection = Some(id);
        }
    }

    /// Fit to Fill: puts all of the selected media between the In and Out marks, over what is
    /// there, at the speed that makes it fit.
    pub(crate) fn fit_to_fill_edit(&mut self) {
        let Some(media) = self.selected_media else {
            self.fail("select media in the pool first");
            return;
        };
        let (Some(start), Some(end)) = (self.project().mark_in, self.project().mark_out) else {
            self.fail("mark an In and an Out on the timeline first");
            return;
        };
        let Some(kind) = self.project().media(media).map(|m| m.source.track_kind()) else {
            return;
        };
        let Some(track) = self.edit_track(kind) else {
            self.fail("there is no unlocked track for that media");
            return;
        };
        let with_sound = self.has_sound(media);
        if let Some(Outcome::Clip(id)) = self.run(Command::FitToFill {
            track,
            media,
            start,
            duration: end.saturating_sub(start),
            with_sound,
        }) {
            self.selection = Some(id);
        }
    }

    /// Place on Top: puts the selected media at the playhead on a free track above the clips
    /// there.
    pub(crate) fn place_on_top_edit(&mut self) {
        let Some(media) = self.selected_media else {
            self.fail("select media in the pool first");
            return;
        };
        let with_sound = self.has_sound(media);
        if let Some(Outcome::Clip(id)) = self.run(Command::PlaceOnTop {
            media,
            start: self.playhead,
            with_sound,
        }) {
            self.selection = Some(id);
        }
    }

    /// Replace edit: swaps the media of the clip at the playhead for the selected media.
    pub(crate) fn replace_edit(&mut self) {
        let Some(media) = self.selected_media else {
            self.fail("select media in the pool first");
            return;
        };
        let Some(kind) = self.project().media(media).map(|m| m.source.track_kind()) else {
            return;
        };
        // The topmost clip of the right kind under the playhead.
        let at = self.playhead;
        let clip = self
            .project()
            .tracks
            .iter()
            .rev()
            .filter(|t| t.kind == kind)
            .find_map(|t| Project::clip_at(t, at))
            .map(|c| c.id);
        let Some(clip) = clip else {
            self.fail("there is no clip at the playhead to replace");
            return;
        };
        self.run(Command::ReplaceClip { clip, media });
    }

    pub(crate) fn split_at_playhead(&mut self) {
        let at = self.playhead;
        let project = self.project();
        let selected = self
            .selection
            .and_then(|id| project.clip(id))
            .filter(|(_, c)| c.start < at && at < c.end())
            .map(|(_, c)| c.id);
        let targets: Vec<ClipId> = match selected {
            Some(id) => vec![id],
            None => project
                .tracks
                .iter()
                .filter(|t| !t.locked)
                .flat_map(|t| t.clips.iter())
                .filter(|c| c.start < at && at < c.end())
                .map(|c| c.id)
                .collect(),
        };
        if targets.is_empty() {
            self.fail("there is no clip to cut at the playhead");
            return;
        }
        for clip in targets {
            // Cutting a clip also cuts the clips linked to it, so a later target may already
            // end at the playhead.
            let still_across = self
                .project()
                .clip(clip)
                .is_some_and(|(_, c)| c.start < at && at < c.end());
            if !still_across {
                continue;
            }
            if let Some(Outcome::Split(_, right)) = self.run(Command::Split { clip, at }) {
                if self.selection == Some(clip) {
                    self.selection = Some(right);
                }
            }
        }
    }

    pub(crate) fn undo(&mut self) {
        if self.session.undo() {
            self.info("Undone");
        }
    }

    pub(crate) fn redo(&mut self) {
        if self.session.redo() {
            self.info("Redone");
        }
    }

    // ----- projects and files -----

    pub(crate) fn new_project(&mut self) {
        self.replace_session(Project::start("New Project"), None);
        self.info("New project");
    }

    pub(crate) fn load_demo(&mut self) {
        self.replace_session(Project::demo(), None);
        self.info("Loaded the demo project");
    }

    /// Timecode of a timeline position, which starts at 01:00:00:00.
    pub(crate) fn tc(&self, frame: i64) -> String {
        let fps = self.project().fps;
        fps.timecode((frame + START_SECONDS * fps.nominal() as i64).max(0) as u64)
    }

    pub(crate) fn replace_session(&mut self, project: Project, path: Option<String>) {
        self.session = Session::new(project);
        // A new project asks about its video layout again.
        self.extra.video_layout = None;
        self.extra.video_layout_decided = false;
        self.epoch += 1;
        self.cache = crate::video::new_cache(&self.ctx);
        self.media_generation += 1;
        self.clear_selection();
        self.selected_media = None;
        self.pool_more.clear();
        self.saved_text = None;
        self.media_facts.clear();
        self.pending_saved = None;
        self.play_range = None;
        self.play_speed = 1.0;
        self.marker_dialog = None;
        self.playhead = 0;
        self.playing = false;
        self.project_path = path;
        // A copy offered for the project before this one does not belong to it.
        self.recover = None;
        // The new project's files may have copies of their own already.
        self.refresh_proxies();
    }

    pub(crate) fn open_text(&mut self, name: &str, path: Option<String>, text: &str) -> bool {
        match Project::from_json(text) {
            Ok(project) => {
                self.replace_session(project, path);
                self.saved_text = Some(text.to_string());
                let offline = self.reload_media();
                self.info(if offline == 0 {
                    format!("Opened {name}")
                } else {
                    format!(
                        "Opened {name}; {offline} image(s) could not be found and show as offline"
                    )
                });
                // Work the project file does not have, kept when the program last stopped.
                self.look_for_autosave();
                true
            }
            Err(e) => {
                self.fail(e);
                false
            }
        }
    }

    /// Opens a project file: a project database or JSON text.
    pub(crate) fn open_bytes(&mut self, name: &str, path: Option<String>, bytes: Vec<u8>) {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".srt") || lower.ends_with(".vtt") {
            self.import_subtitles(name, &String::from_utf8_lossy(&bytes));
            return;
        }
        if lower.ends_with(".edl") {
            self.import_edl(name, &String::from_utf8_lossy(&bytes));
            return;
        }
        use crate::interchange::TimelineFile;
        if lower.ends_with(".otio") {
            self.import_timeline_file(name, TimelineFile::Otio, bytes);
            return;
        }
        if lower.ends_with(".aaf") {
            self.import_timeline_file(name, TimelineFile::Aaf, bytes);
            return;
        }
        // A Final Cut Pro 7 / Premiere sequence (Resolve exports the same) is imported as a
        // timeline; other XML files are read as Resolve's, for their media.
        if lower.ends_with(".xml")
            && picasso_core::xmeml::is_xmeml_timeline(&String::from_utf8_lossy(&bytes))
        {
            self.import_timeline_file(name, TimelineFile::Xml, bytes);
            return;
        }
        if platform::is_resolve_name(name) {
            self.open_resolve_bytes(name, bytes);
            return;
        }
        match crate::projectfile::decode_open(bytes, path.as_deref().map(std::path::Path::new)) {
            Ok((text, facts)) => {
                if self.open_text(name, path, &text) {
                    self.media_facts = facts.into_iter().map(|f| (MediaId(f.media), f)).collect();
                    self.manager.open = false;
                    self.remember_project();
                }
            }
            Err(e) => self.fail(format!("{name}: {e}")),
        }
    }

    /// Opens a DaVinci Resolve file (desktop only: its media is read from disk).
    fn open_resolve_bytes(&mut self, name: &str, bytes: Vec<u8>) {
        #[cfg(not(target_arch = "wasm32"))]
        self.open_resolve(name, bytes);
        #[cfg(target_arch = "wasm32")]
        {
            let _ = bytes;
            self.fail(format!(
                "{name}: DaVinci Resolve files need the desktop app, which can read their media"
            ));
        }
    }

    /// Reads the images of the project again from where they were imported. Returns how many
    /// could not be read (every one of them, in the browser, which cannot read paths).
    pub(crate) fn reload_media(&mut self) -> usize {
        let wanted: Vec<(MediaId, String)> = self
            .project()
            .media
            .iter()
            .filter_map(|m| match &m.source {
                MediaSource::Image { path } => Some((m.id, path.clone())),
                _ => None,
            })
            .collect();
        let mut missing = 0;
        for (id, path) in wanted {
            match platform::read_path(&path).and_then(|bytes| Decoded::from_bytes(&bytes).ok()) {
                Some(image) => self.cache.insert(id, image),
                None => missing += 1,
            }
        }
        self.media_generation += 1;
        missing
    }

    pub(crate) fn import_file(&mut self, file: ImportedFile) {
        // While "Change Project Frame Rate?" waits for an answer, later files wait with it.
        if let Some(prompt) = &mut self.fps_prompt {
            prompt.files.push(file);
            return;
        }
        // A dropped look-up table goes on the clip being graded.
        if platform::is_lut_name(&file.name) {
            self.apply_lut(&file.name, &file.bytes);
            return;
        }
        // A dropped effect bundle installs its templates, titles, transitions and LUTs.
        if platform::is_bundle_name(&file.name) {
            self.install_bundle(&file.name, &file.bytes);
            return;
        }
        if platform::is_project_name(&file.name)
            || platform::is_timeline_name(&file.name)
            || platform::is_resolve_name(&file.name)
        {
            self.open_bytes(&file.name, file.path, file.bytes);
            return;
        }
        if platform::is_video_name(&file.name) {
            self.import_path_media(file, false);
            return;
        }
        if platform::is_audio_name(&file.name) {
            self.import_path_media(file, true);
            return;
        }
        let image = match Decoded::from_bytes(&file.bytes) {
            Ok(image) => image,
            Err(e) => {
                self.fail(format!("{}: {e}", file.name));
                return;
            }
        };
        let name = file
            .name
            .rsplit_once('.')
            .map_or(file.name.as_str(), |(stem, _)| stem)
            .to_string();
        let default_duration = self.project().fps.nominal() * 5;
        let (image_w, image_h) = (image.width, image.height);
        let path = file.path.unwrap_or(file.name);
        let source = MediaSource::Image { path: path.clone() };
        if let Some(Outcome::Media(id)) = self.run(Command::AddMedia {
            name,
            source,
            length: None,
            default_duration,
        }) {
            // The facts keep the picture's own size; the browser keeps a smaller copy.
            self.cache.insert(id, platform::fit_picture(image));
            if let Some(facts) = crate::projectfile::image_facts(id.0, &path, image_w, image_h) {
                self.media_facts.insert(id, facts);
            }
            self.media_generation += 1;
            self.pool_select_only(id);
            self.info("Imported");
        }
    }

    /// Adds a video or sound file to the media pool: its file is read on a thread of its own
    /// (opening it takes tens of milliseconds, which held up the window for every file of a
    /// big import), and when the answer arrives `finish_probed` asks whether the project
    /// should take the frame rate of a video that differs (see [`crate::fps_prompt`]).
    fn import_path_media(&mut self, file: ImportedFile, sound_only: bool) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = sound_only;
            self.fail(format!(
                "{}: video and sound need the desktop app (this browser build only reads images)",
                file.name
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = file.path.as_deref() else {
                self.fail(format!("{}: the file has no path", file.name));
                return;
            };
            // For the callers that go on with the media at once (a take, a render, a bounce).
            if self.sync_import {
                let probed = probe_file(path, sound_only);
                self.probing += 1;
                self.finish_probed(file, sound_only, probed);
                return;
            }
            let prober = self.prober.get_or_insert_with(|| {
                let (tx, rx) = std::sync::mpsc::channel::<(ImportedFile, bool)>();
                let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    for (file, sound_only) in rx {
                        let probed = file.path.as_deref().map_or_else(
                            || Err("the file has no path".to_string()),
                            |p| probe_file(p, sound_only),
                        );
                        inbox.push(
                            &ctx,
                            Incoming::Probed {
                                file,
                                sound_only,
                                probed,
                            },
                        );
                    }
                });
                tx
            });
            if prober.send((file, sound_only)).is_ok() {
                self.probing += 1;
            }
        }
    }

    /// A file read in the background arrived: asks about the frame rate if it needs asking,
    /// or imports it.
    #[cfg(not(target_arch = "wasm32"))]
    fn finish_probed(
        &mut self,
        file: ImportedFile,
        sound_only: bool,
        probed: Result<picasso_media::MediaMetadata, String>,
    ) {
        self.probing = self.probing.saturating_sub(1);
        // Behind a question already being asked: it waits there, and is read again after.
        if let Some(prompt) = &mut self.fps_prompt {
            prompt.files.push(file);
            return;
        }
        if !sound_only {
            let fps = probed
                .as_ref()
                .ok()
                .and_then(|m| m.fps)
                .and_then(|(n, d)| crate::fps_prompt::tidy(n, d));
            if let Some(fps) = fps.filter(|f| self.should_ask_fps(*f)) {
                self.fps_prompt = Some(crate::fps_prompt::FpsPrompt {
                    fps,
                    files: vec![file],
                    probed: Some(probed),
                });
                return;
            }
        }
        self.add_probed(file, sound_only, probed);
    }

    /// Adds a video or sound file, read already, to the media pool, and on the timeline when
    /// it was given with `--place`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn add_probed(
        &mut self,
        file: ImportedFile,
        sound_only: bool,
        probed: Result<picasso_media::MediaMetadata, String>,
    ) {
        let Some(path) = file.path else {
            self.fail(format!("{}: the file has no path", file.name));
            return;
        };
        let mut facts = match probed {
            Ok(facts) => facts,
            Err(e) => {
                self.fail(format!("{}: {e}", file.name));
                return;
            }
        };
        // Its length in project frames, from the duration the file says.
        let fps = self.project().fps;
        let per_second = u64::from(fps.num) / u64::from(fps.den.max(1));
        let length = match facts.duration_us.and_then(|d| u128::try_from(d).ok()) {
            None => per_second.max(1) * 60,
            Some(us) => {
                let frames = us * u128::from(fps.num) / (1_000_000 * u128::from(fps.den.max(1)));
                u64::try_from(frames).unwrap_or(0).max(1)
            }
        };
        let name = file
            .name
            .rsplit_once('.')
            .map_or(file.name.as_str(), |(stem, _)| stem)
            .to_string();
        let place = self.place_paths.iter().position(|p| *p == path).map(|i| {
            self.place_paths.remove(i);
        });
        // Its start timecode counts frames at the file's rate; the project reads it at its own.
        let timecode = facts.timecode.as_deref().and_then(|tc| match facts.fps {
            Some((num, den)) if den > 0 => {
                let own = picasso_core::Fps { num, den };
                fps.retimed_timecode(tc, own)
            }
            _ => Some(tc.to_string()),
        });
        let made = self.session.dispatch_all_then(
            vec![Command::AddMedia {
                name,
                source: if sound_only {
                    MediaSource::Audio { path }
                } else {
                    MediaSource::Video { path }
                },
                length: Some(length),
                default_duration: length,
            }],
            |outcomes| match outcomes.first() {
                Some(Outcome::Media(id)) => timecode
                    .clone()
                    .map(|tc| {
                        vec![Command::SetMediaTimecode {
                            media: *id,
                            timecode: Some(tc),
                        }]
                    })
                    .unwrap_or_default(),
                _ => Vec::new(),
            },
        );
        let id = match made {
            Ok(outcomes) => match outcomes.first() {
                Some(Outcome::Media(id)) => *id,
                _ => return,
            },
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        facts.media = id.0;
        self.media_facts.insert(id, facts);
        self.media_generation += 1;
        self.pool_select_only(id);
        self.info(if sound_only {
            "Imported sound"
        } else {
            "Imported video"
        });
        if place.is_some() {
            self.place_after_import();
        }
    }

    /// Puts the media just imported on the timeline at the playhead, then moves the playhead
    /// past it, so files placed together follow one another.
    pub(crate) fn place_after_import(&mut self) {
        let Some(id) = self.selected_media else {
            return;
        };
        let end = self.project().duration();
        self.insert_media(id);
        if self.project().duration() > end {
            self.playhead = self.project().duration();
        }
    }

    /// Shows the page named on the command line (`--page=photo`), by the tab's name or the
    /// page's own, in any case. Anything else is ignored.
    pub fn show_page(&mut self, name: &str) {
        if let Some(page) = crate::chrome::page_from_name(name) {
            self.page = page;
        }
    }

    /// `open_path` for the callers that go on with the media at once: the file is read now, not
    /// in the background, so it is in the pool when this returns.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_path_now(&mut self, path: &str) {
        self.sync_import = true;
        self.open_path(path, false);
        self.sync_import = false;
    }

    /// Opens a project or imports media from a path given on the command line (desktop only).
    /// With `place`, the imported media is also put on the timeline at the playhead.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_path(&mut self, path: &str, place: bool) {
        let name = std::path::Path::new(path)
            .file_name()
            .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
        let bytes = if platform::is_path_media(&name) {
            Ok(Vec::new())
        } else {
            std::fs::read(path)
        };
        match bytes {
            Ok(bytes) => {
                let before = self.project().media.len();
                let reading = self.probing;
                if place {
                    self.place_paths.push(path.to_string());
                }
                self.import_file(ImportedFile {
                    name,
                    path: Some(path.to_string()),
                    bytes,
                });
                // A video or sound is read in the background and placed when it arrives
                // (`add_probed`); anything else is in the pool already.
                if place && self.probing == reading && self.fps_prompt.is_none() {
                    self.place_paths.retain(|p| p != path);
                    self.place_imported(before, true);
                }
            }
            Err(e) => self.fail(format!("{path}: {e}")),
        }
    }

    /// Puts the media just imported on the timeline when `place` says so and the pool grew from
    /// `before` items.
    pub(crate) fn place_imported(&mut self, before: usize, place: bool) {
        if place && self.project().media.len() > before {
            self.place_after_import();
        }
    }

    /// Waits until the video and sound files being read in the background are imported (and
    /// the question about the frame rate, if there is one, is answered `change`).
    #[cfg(test)]
    pub(crate) fn settle_imports(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline {
            self.process_inbox();
            if self.probing == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    pub(crate) fn import_dialog(&mut self, ctx: &Context) {
        platform::pick_media(self.inbox.clone(), ctx.clone());
    }

    /// Open the LUTs dialog: apply an installed look-up table, or load a `.cube` file.
    pub(crate) fn lut_dialog(&mut self, ctx: &Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.show_luts = true;
            ctx.request_repaint();
        }
        #[cfg(target_arch = "wasm32")]
        platform::pick_lut(self.inbox.clone(), ctx.clone());
    }

    /// Draw the LUT browser every frame until its close button is pressed.
    #[cfg(not(target_arch = "wasm32"))]
    fn lut_window(&mut self, ctx: &Context) {
        if !self.show_luts {
            return;
        }
        let mut open = self.show_luts;
        let mut open_file = false;
        let mut chosen_lut = None;
        egui::Window::new("LUTs")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(300.0)
            .show(ctx, |ui| {
                ui.label("Apply a look-up table to the clip being graded.");
                let installed = crate::effect_bundle::library().luts;
                if installed.is_empty() {
                    ui.label("No LUT is installed yet.");
                } else {
                    ui.label("Installed LUTs:");
                    egui::ScrollArea::vertical()
                        .id_salt("installed_luts")
                        .max_height(200.0)
                        .show(ui, |ui| {
                            for name in &installed {
                                if ui.button(name).clicked() {
                                    chosen_lut = Some(name.clone());
                                }
                            }
                        });
                }
                ui.separator();
                if ui.button("Browse Asset Library…").clicked() {
                    self.asset_library.show(ctx, true);
                }
                if ui.button("Open a .cube file...").clicked() {
                    open_file = true;
                }
            });
        self.show_luts = open;
        if let Some(name) = chosen_lut.take() {
            if let Some(id) = self.target_clip() {
                if let Some(lut) = crate::effect_bundle::load_lut(&name) {
                    self.apply_lut_table(id, lut);
                } else {
                    self.fail(format!("{name}: the LUT could not be read"));
                }
            } else {
                self.fail(format!("{name}: select a clip to put the LUT on"));
            }
        }
        if open_file {
            platform::pick_lut(self.inbox.clone(), ctx.clone());
        }
    }

    /// File > Import > Effect Bundle...: lets the user pick a `.picef` to install.
    pub(crate) fn bundle_dialog(&mut self, ctx: &Context) {
        platform::pick_bundle(self.inbox.clone(), ctx.clone());
    }

    /// Installs an effect bundle into the data folder and says what it held (desktop only: the
    /// browser has no data folder to write to).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn install_bundle(&mut self, name: &str, bytes: &[u8]) {
        match crate::effect_bundle::install(name, bytes) {
            Ok(installed) => {
                if installed.total() == 0 {
                    self.fail(format!("{name}: nothing in the bundle could be installed"));
                } else {
                    self.info(installed.summary());
                }
                for why in installed.skipped.iter().take(5) {
                    self.info(format!("{name}: left out {why}"));
                }
            }
            Err(e) => self.fail(e),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn install_bundle(&mut self, name: &str, _bytes: &[u8]) {
        self.fail(format!(
            "{name}: effect bundles need the desktop app, which can write their files"
        ));
    }

    pub(crate) fn open_dialog(&mut self, ctx: &Context) {
        platform::pick_project(self.inbox.clone(), ctx.clone());
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save_to_known_path(&mut self, ctx: &Context, bytes: Vec<u8>) -> bool {
        let Some(path) = self.project_path.clone() else {
            return false;
        };
        self.info(format!("Saving {path}..."));
        platform::write_project(self.inbox.clone(), ctx.clone(), path, bytes);
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn save_to_known_path(&mut self, _ctx: &Context, _bytes: Vec<u8>) -> bool {
        false
    }

    pub(crate) fn save(&mut self, ctx: &Context, ask_where: bool) {
        let text = match self.project().to_json() {
            Ok(text) => text,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let bytes = match self.project_file_bytes(&text) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        self.pending_saved = Some(text);
        if !ask_where && self.save_to_known_path(ctx, bytes.clone()) {
            return;
        }
        let stem: String = self
            .project()
            .name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        platform::save_as(
            self.inbox.clone(),
            ctx.clone(),
            format!("{stem}.picasso"),
            (
                "Picasso Suite project",
                platform::PROJECT_EXTENSIONS.to_vec(),
            ),
            bytes,
            true,
        );
    }

    /// The bytes of a project file for the project as it is, with what is known of its media.
    pub(crate) fn project_file_bytes(&self, text: &str) -> Result<Vec<u8>, String> {
        let mut facts: Vec<_> = self
            .project()
            .media
            .iter()
            .filter_map(|m| self.media_facts.get(&m.id).cloned())
            .collect();
        facts.sort_by_key(|f| f.media);
        crate::projectfile::encode(text, &facts)
    }

    pub(crate) fn process_inbox(&mut self) {
        for item in self.inbox.take() {
            match item {
                Incoming::Media(files) => files.into_iter().for_each(|f| self.import_file(f)),
                Incoming::Project { name, path, bytes } => self.open_bytes(&name, path, bytes),
                Incoming::Saved {
                    name,
                    path,
                    project,
                } => {
                    if project {
                        // The work is in the project file now: the copies go, both at the place
                        // the project was and at the one it is at now.
                        let before = self.project_path.clone().map(std::path::PathBuf::from);
                        let title = self.project().name.clone();
                        let after = path.clone().map(std::path::PathBuf::from);
                        crate::autosave::clear(before.as_deref(), &title);
                        crate::autosave::clear(after.as_deref(), &title);
                        self.project_path = path;
                        self.session.mark_saved();
                        self.saved_text = self.pending_saved.take();
                        self.remember_project();
                        self.info(format!("Saved {name}"));
                        // Saved for the exit: the window closes (see `exit_prompt`).
                        if self.exit_after_save {
                            self.exit_after_save = false;
                            self.exit_now = true;
                        }
                    } else {
                        self.info(format!("Exported {name}"));
                    }
                }
                Incoming::Folder(path) | Incoming::ExportFile(path) => self.enqueue_export(path),
                Incoming::BinFolder(path) => self.import_folder_as_bin(&path),
                #[cfg(not(target_arch = "wasm32"))]
                Incoming::AssetFolder(path) => self.asset_library.add_folder(path.into(), &self.ctx),
                #[cfg(not(target_arch = "wasm32"))]
                Incoming::LibraryMedia { file, epoch } => {
                    if epoch == self.epoch {
                        self.import_file(file);
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                Incoming::LibraryLut {
                    lut,
                    clip,
                    node,
                    epoch,
                    revision,
                } => self.finish_library_lut(lut, clip, node, epoch, revision),
                Incoming::RelinkFolder(folder) => self.search_for_media(folder),
                Incoming::Relinked {
                    found,
                    absent,
                    ambiguous,
                    facts,
                    folder,
                } => self.apply_relink(found, absent, ambiguous, facts, folder),
                Incoming::ArchiveFolder(folder) => self.start_archive(folder),
                Incoming::ArchiveProgress { done, total } => {
                    self.info(format!("Archiving {done} of {total} file(s)..."));
                }
                Incoming::Archived {
                    folder,
                    copied,
                    missing,
                    failed,
                } => self.finish_archive(folder, copied, missing, failed),
                Incoming::Bounced(path) => self.finish_bounce(&path),
                Incoming::Rendered { clip, path } => self.finish_render_in_place(clip, &path),
                Incoming::Lut { name, bytes } => self.apply_lut(&name, &bytes),
                #[cfg(not(target_arch = "wasm32"))]
                Incoming::Probed {
                    file,
                    sound_only,
                    probed,
                } => self.finish_probed(file, sound_only, probed),
                #[cfg(target_arch = "wasm32")]
                Incoming::Probed { .. } => {}
                #[cfg(not(target_arch = "wasm32"))]
                Incoming::Resolved { name, read, epoch } => self.finish_resolve(&name, read, epoch),
                #[cfg(target_arch = "wasm32")]
                Incoming::Resolved { .. } => {}
                Incoming::OtioRead {
                    name,
                    timeline,
                    probed,
                    epoch,
                } => self.finish_otio(&name, timeline, probed, epoch),
                Incoming::TimelineRead { name, read, epoch } => {
                    if epoch == self.epoch {
                        self.import_read_timeline(&name, read);
                    } else {
                        self.info(format!(
                            "{name} was not imported: another project was opened while it was read"
                        ));
                    }
                }
                Incoming::CodecLabel { media, label } => {
                    self.codec_labels.insert(media, label);
                }
                Incoming::ProxyProgress {
                    source,
                    done,
                    total,
                } => self.proxy_progress(&source, done, total),
                Incoming::ProxyDone { source, made } => self.finish_proxy(source, made),
                Incoming::Error(e) => {
                    // A failed save is not followed by an exit.
                    self.exit_after_save = false;
                    self.fail(e);
                }
                // The place to save to was not chosen: the program stays open.
                Incoming::SaveCancelled => self.exit_after_save = false,
            }
        }
        self.read_wanted_codecs();
        self.apply_stabilization_result();
        self.apply_match_move_result();
        self.apply_window_track_result();
    }

    fn take_dropped_files(&mut self, ctx: &Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            platform::queue_dropped(dropped, self.inbox.clone(), ctx.clone());
        }
    }

    // ----- the frame -----

    /// Draws the whole interface into `ui`, the root of the window.
    /// Shows `page`, as clicking its tab does (for `PICASSO_PERF=pages`, which times each page).
    pub fn set_page(&mut self, page: Page) {
        self.page = page;
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.process_inbox();
        self.refresh_proxies_if_needed();
        self.watch_for_close(&ctx);
        self.tick_autosave(&ctx);
        self.recover_window(&ctx);
        self.start_play_when_placed();
        self.dynamic_trim_tick();
        self.take_dropped_files(&ctx);
        self.deliver.poll(&mut self.status, &ctx);
        self.run_shortcuts(&ctx);
        self.advance(&ctx);
        let normal_speed = self.playing && (self.play_speed - 1.0).abs() < 1e-9;
        // The sound plays the project as the monitor changes it.
        let stamp = (self.epoch, self.session.revision(), self.monitor_generation);
        if !self.monitor.is_plain() && self.heard.as_ref().is_none_or(|(s, _)| *s != stamp) {
            self.heard = Some((stamp, self.monitor.heard(self.session.project())));
        }
        let heard = match &self.heard {
            Some((s, p)) if *s == stamp && !self.monitor.is_plain() => p,
            _ => self.session.project(),
        };
        self.sound.sync(
            heard,
            (
                self.epoch,
                self.session
                    .revision()
                    .wrapping_add(self.monitor_generation << 40),
            ),
            self.playhead,
            normal_speed,
            // A ruler drag let go over another panel is not heard of by its timeline, which
            // would still think it is being dragged: the button must be down too.
            self.extra.prefs.audio_scrubbing
                && ctx.input(|i| i.pointer.primary_down())
                && (self.timeline.scrubbing()
                    || self.cut_detail.scrubbing()
                    || self.cut_overview.scrubbing()),
        );
        let (blocks, true_peak) = self.sound.loudness();
        if !self.loudness_paused {
            for power in blocks {
                self.loudness.push_block(power);
            }
            self.loudness.push_peak(true_peak);
        }
        self.meter = self.sound.meter();
        self.track_meters = self.sound.track_meters();
        if self.meter != (0.0, 0.0) || self.track_meters.iter().any(|m| *m != (0.0, 0.0)) {
            ctx.request_repaint();
        }
        if self
            .selection
            .is_some_and(|id| self.project().clip(id).is_none())
        {
            self.selection = None;
        }
        self.prune_selection();
        self.playhead = self.playhead.min(self.project().duration());
        self.update_viewer(&ctx);

        let title = format!(
            "{}{} - Picasso Suite",
            self.project().name,
            if self.session.is_dirty() { " *" } else { "" }
        );
        // Only when it changes, and not in the browser, which cannot set it (and would warn on
        // every frame).
        if cfg!(not(target_arch = "wasm32")) && title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }

        self.frame_ui(ui, &ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.lut_window(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.asset_library_window(&ctx);
        self.action_windows(&ctx);
        self.paint_pool_drag(&ctx);
        // A drag ends when the pointer is up; the next change is a new undo step.
        if !ctx.input(|i| i.pointer.any_down()) {
            self.pool_drag = None;
            self.session.end_gesture();
        }
        // The text of the pages and windows, in the language chosen (Help > Language).
        crate::i18n::translate_frame(&ctx);
    }

    /// Lays out the window: the rows measured from the reference, then the page in the middle.
    fn frame_ui(&mut self, ui: &mut Ui, ctx: &Context) {
        let rect = ui.max_rect();
        // Scale the interface so the window is always DESIGN_WIDTH points wide; the layout
        // below uses fixed positions of that width.
        // System Preferences > Interface can keep it from growing past a size, and the layout
        // then stays in the middle of a wider window.
        let ppp = ctx.pixels_per_point();
        let native = ctx.native_pixels_per_point().unwrap_or(1.0);
        let target = interface_scale(rect.width() * ppp, self.extra.prefs.ui_size, native);
        if (target / ppp - 1.0).abs() > 0.003 {
            ctx.set_pixels_per_point(target);
        }
        let side = side_margin(rect.width() * ppp / target);
        let s = Screen {
            o: rect.min + vec2(side, 0.0),
            h: rect.height(),
            warp: Default::default(),
        };
        ui.painter().rect_filled(rect, 0.0, theme::MENU_BG);

        // The pool's rect is rewritten by whichever page draws it this frame; anything that
        // hides the pool (the fullscreen viewer, the project manager, the Edit page's
        // Effects Library) must not leave a stale one for Ctrl+A to hit.
        self.pool_rect = None;

        // The project manager comes before the editor.
        if self.manager.open {
            self.project_manager(ui, ctx, &s);
            return;
        }

        // The viewer alone, over the whole window.
        if self.viewer_full {
            let aspect = self.project().width as f32 / self.project().height.max(1) as f32;
            ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
            self.viewer
                .paint(ui, rect, aspect, egui::Color32::BLACK, true, self.overlays);
            let hint = format!(
                "{}   Esc or a click to leave",
                self.tc(self.playhead as i64)
            );
            ui.painter().text(
                rect.left_bottom() + vec2(14.0, -12.0),
                egui::Align2::LEFT_BOTTOM,
                hint,
                theme::regular(15.0),
                egui::Color32::from_white_alpha(70),
            );
            if ui
                .interact(rect, ui.id().with("viewer_full"), egui::Sense::click())
                .clicked()
            {
                self.do_act(ctx, crate::menu::Act::LeaveViewer);
            }
            return;
        }

        // The other pages are still laid out below a 50-point toolbar; Resolve's is thinner.
        let shift = 92.0 - (40.0 + 40.0 * crate::chrome::R);
        let base = s;
        let s = if self.page == Page::Cut {
            s
        } else {
            Screen {
                o: egui::pos2(s.o.x, s.o.y - shift),
                h: s.h + shift,
                warp: Default::default(),
            }
        };
        if self.page == Page::Cut {
            self.cut_page(ui, ctx, &s);
        } else if self.page == Page::Deliver {
            self.deliver_scaled(ctx, &base);
        } else if self.page == Page::Media {
            self.media_scaled(ctx, &base);
        } else if self.page == Page::Capture {
            self.capture_page(ui, ctx, &s);
        } else if self.page == Page::Audio {
            self.decibel_page(ui, ctx, &s);
        } else if self.page == Page::Effects {
            self.effects_page(ui, ctx, &s);
        } else if self.page == Page::Color {
            self.color_page(ui, ctx, &s);
        } else if self.page == Page::Edit {
            self.edit_page(ui, ctx, &s);
        }
        let s = Screen {
            o: egui::pos2(
                s.o.x,
                s.o.y + if self.page == Page::Cut { 0.0 } else { shift },
            ),
            h: s.h - if self.page == Page::Cut { 0.0 } else { shift },
            warp: Default::default(),
        };
        self.toolbar1(ui, ctx, &s);
        self.menu_row(ui, ctx, &s);
        self.page_bar(ui, &s);
        // The window's thin black border.
        ui.painter()
            .rect_filled(s.r(0.0, 0.0, 3.0, s.h), 0.0, theme::WINDOW_BORDER);
        ui.painter().rect_filled(
            s.r(DESIGN_WIDTH - 1.0, 0.0, DESIGN_WIDTH, s.h),
            0.0,
            theme::WINDOW_BORDER,
        );
        #[cfg(not(target_arch = "wasm32"))]
        {
            // The window's own edges, which are further out than the layout's when it is centred.
            let edges = Screen { o: rect.min, ..s };
            self.resize_edges(ui, ctx, &edges, rect.width());
        }
        self.windows(ctx);
    }

    fn update_viewer(&mut self, ctx: &Context) {
        let (width, height) = preview_size(self.project());
        // Videos are decoded at the size the viewer shows them, times the proxy: the decoder
        // thread makes the picture small, and drawing it costs a copy instead of a scale on
        // every frame. The size comes from the footage on screen, not the project: 1080p
        // clips on a 4K timeline decode at preview size, as DaVinci's do, instead of a
        // quarter of it.
        let project_w = self.project().width;
        let media_w = self
            .project()
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Video && !t.muted && t.picture)
            .filter_map(|t| Project::clip_at(t, self.playhead))
            .filter(|c| c.enabled)
            .map(|c| {
                self.media_facts
                    .get(&c.media)
                    .and_then(|f| f.width)
                    .unwrap_or(project_w)
            })
            // The smallest picture sets the reduction: a 4K background must not force a
            // 1080p clip in front of it to decode at a quarter of its size.
            .min()
            .unwrap_or(project_w);
        let fit = (media_w / width.max(1)).max(1);
        let reduce = (fit * self.proxy.max(1)).clamp(1, 8);
        // A proxy renders a smaller picture too; the viewer scales it up to the panel.
        let (width, height) = (
            (width / self.proxy.max(1)).max(16),
            (height / self.proxy.max(1)).max(16),
        );
        let key = ViewerKey {
            epoch: self.epoch,
            revision: self.session.revision(),
            media_generation: self.media_generation,
            video: self.cache.video_generation(),
            frame: self.playhead,
            width,
            height,
            alpha: self.overlays.checkerboard,
            highlight: 0,
        };
        let cache = self.cache.with_reduction(reduce);
        let stamp = (self.epoch, self.session.revision(), self.media_generation);
        self.update_highlight(stamp);
        self.follow_playhead();
        self.tick_recording(ctx);
        let Self {
            viewer,
            session,
            render_cache,
            highlighted,
            ..
        } = self;
        let plain = render_cache.content(stamp, session.project());
        let (project, content) = match highlighted {
            Some((_, project, hash)) => (&*project, *hash),
            None => (session.project(), plain),
        };
        let key = ViewerKey {
            highlight: if content == plain { 0 } else { content },
            ..key
        };
        let frame_key = picasso_render::FrameKey {
            content,
            frame: key.frame,
            width: key.width,
            height: key.height,
            reduce,
            alpha: key.alpha,
        };
        viewer.ensure(ctx, project, &cache, key, render_cache, frame_key);
    }

    /// Makes (or forgets) the copy of the project whose edited node shows its key, when the
    /// Color page's Highlight is on and the node grades only part of the picture.
    pub(crate) fn update_highlight(&mut self, stamp: (u64, u64, u64)) {
        let wanted = (self.page == Page::Color && self.color.highlight)
            .then(|| self.current_clip())
            .flatten()
            .map(|clip| (stamp, clip, self.node_for(clip)))
            .filter(|(_, clip, node)| {
                self.project()
                    .clip(*clip)
                    .and_then(|(_, c)| c.node(*node))
                    .is_some_and(|g| g.enabled && g.is_secondary())
            });
        let Some(wanted) = wanted else {
            self.highlighted = None;
            return;
        };
        if self
            .highlighted
            .as_ref()
            .is_some_and(|(s, _, _)| *s == wanted)
        {
            return;
        }
        let (_, clip, node) = wanted;
        let mut project = self.project().clone();
        if let Some(c) = project.clip_mut(clip) {
            // The node shows its key; the nodes after it are left out.
            let count = c.node_count();
            for n in 0..count {
                if let Some(g) = c.node_mut(n) {
                    if n == node {
                        g.highlight = true;
                    } else if n > node {
                        g.enabled = false;
                    }
                }
            }
        }
        let json = project.to_json().unwrap_or_default();
        let plain = self.render_cache.content(stamp, self.session.project());
        let hash = picasso_render::content_hash(&[json.as_bytes(), &plain.to_le_bytes()]);
        self.highlighted = Some((wanted, project, hash));
    }

    // ----- shared pieces of the pages -----
}

/// One matrix per clip frame, numbered by position.
/// The scale (pixels per point) of the interface in a window `width_px` pixels wide: wide enough
/// for the layout's `DESIGN_WIDTH` points, unless `ui_size` (a percentage of the system's
/// `native` scale, 0 for no limit) keeps it from growing past that.
fn interface_scale(width_px: f32, ui_size: u16, native: f32) -> f32 {
    let fit = (width_px / DESIGN_WIDTH).clamp(0.4, 4.0);
    if ui_size == 0 || !native.is_finite() || native <= 0.0 {
        return fit;
    }
    fit.min(native * f32::from(ui_size) / 100.0).max(0.4)
}

/// How far the layout is moved in from the left of a window `width` points wide, so that it
/// stays in the middle when the scale is limited and the window is wider than the layout.
fn side_margin(width: f32) -> f32 {
    let margin = (width - DESIGN_WIDTH) / 2.0;
    if margin > 0.5 {
        margin
    } else {
        0.0
    }
}

fn frame_transforms(matrices: Vec<picasso_core::Matrix3>) -> Vec<picasso_core::FrameTransform> {
    matrices
        .into_iter()
        .enumerate()
        .map(|(i, matrix)| picasso_core::FrameTransform {
            frame_number: i as i64,
            matrix,
        })
        .collect()
}

/// The presentation time, in microseconds, of each frame of `clip` as the renderer reads it, so
/// the analyses measure exactly the pictures the clip shows.
#[cfg(not(target_arch = "wasm32"))]
fn clip_frame_times_us(project: &picasso_core::Project, clip: &picasso_core::Clip) -> Vec<i64> {
    let fps = project.fps;
    let media_length = project.media(clip.media).and_then(|m| m.length);
    (0..clip.duration)
        .map(|k| {
            let mut frame = clip.source_frame_at(clip.start + k);
            if media_length.is_some_and(|l| frame >= l) {
                frame = clip.source_frame_at(clip.end().saturating_sub(1).max(clip.start));
            }
            let us =
                u128::from(frame) * 1_000_000 * u128::from(fps.den) / u128::from(fps.num.max(1));
            i64::try_from(us).unwrap_or(i64::MAX)
        })
        .collect()
}

/// The picture at `pts_us` as grey, or `None` when it cannot be read.
#[cfg(not(target_arch = "wasm32"))]
fn decode_gray(
    decoder: &mut picasso_decode::VideoDecoder,
    pts_us: i64,
) -> Option<picasso_track::GrayImage> {
    let frame = decoder.frame_at(pts_us).ok()?;
    picasso_track::GrayImage::from_rgba8(frame.width as usize, frame.height as usize, &frame.rgba)
}

/// A measured map as the matrix a clip stores.
#[cfg(not(target_arch = "wasm32"))]
fn homography_matrix(h: &picasso_track::Homography) -> picasso_core::Matrix3 {
    let m = &h.m;
    [
        [m[0] as f32, m[1] as f32, m[2] as f32],
        [m[3] as f32, m[4] as f32, m[5] as f32],
        [m[6] as f32, m[7] as f32, m[8] as f32],
    ]
}

/// The camera path over the clip's frames (see `picasso_track::stabilize::analyse`). Frames are
/// read one at a time, so a long clip does not have to fit in memory.
#[cfg(not(target_arch = "wasm32"))]
fn analyse_camera(
    media: &str,
    times: &[i64],
    mode: picasso_track::stabilize::Mode,
) -> Result<Vec<picasso_core::Matrix3>, String> {
    if times.len() < 2 {
        return Err("stabilization needs at least two frames".into());
    }
    let mut decoder = picasso_decode::VideoDecoder::open(Path::new(media))
        .map_err(|e| format!("cannot open {media}: {e}"))?;
    let path = picasso_track::stabilize::analyse(
        mode,
        times.len(),
        &mut |i| decode_gray(&mut decoder, times[i]),
        &mut |_, _| {},
        None,
    )
    .map_err(|e| format!("stabilization analysis failed: {e:?}"))?;
    Ok(path.frames.iter().map(homography_matrix).collect())
}

/// The position of one point in every frame, as translations from its first position (in
/// normalized picture coordinates). A frame the point is lost in keeps the last position found.
#[cfg(not(target_arch = "wasm32"))]
fn track_point(
    media: &str,
    times: &[i64],
    point: &picasso_core::TrackPoint,
) -> Result<Vec<picasso_core::Matrix3>, String> {
    if times.len() < 2 {
        return Err("tracking needs at least two frames".into());
    }
    let mut decoder = picasso_decode::VideoDecoder::open(Path::new(media))
        .map_err(|e| format!("cannot open {media}: {e}"))?;
    let first = decode_gray(&mut decoder, times[0]).ok_or("cannot read the first frame")?;
    let (w, h) = (first.width() as f64, first.height() as f64);
    let start = picasso_track::Vec2::new(
        (f64::from(point.x) * w).clamp(0.0, w - 1.0),
        (f64::from(point.y) * h).clamp(0.0, h - 1.0),
    );
    let mut tracker = picasso_track::PointTracker::new(picasso_track::TrackerSettings::default());
    if !tracker.reset(&first, start) {
        return Err("the point has too little detail to track".into());
    }
    let mut matrices = vec![picasso_core::IDENTITY];
    let mut at = start;
    for &t in &times[1..] {
        let frame = decode_gray(&mut decoder, t).ok_or("cannot read a frame")?;
        let tracked = tracker.track(&frame);
        if tracked.ok {
            at = tracked.position;
        }
        let (dx, dy) = ((at.x - start.x) / w, (at.y - start.y) / w);
        matrices.push([[1.0, 0.0, dx as f32], [0.0, 1.0, dy as f32], [0.0, 0.0, 1.0]]);
    }
    Ok(matrices)
}

/// Follows the region of a Color page window through the clip (a planar region when it has
/// enough detail, else its centre point) and says where the window's motion took it.
#[cfg(not(target_arch = "wasm32"))]
fn track_window(
    media: &str,
    times: &[i64],
    window: &picasso_color::PowerWindow,
) -> Result<WindowTrackResult, String> {
    if times.len() < 2 {
        return Err("need at least two frames".into());
    }
    let mut decoder = picasso_decode::VideoDecoder::open(Path::new(media))
        .map_err(|e| format!("cannot open {media}: {e}"))?;
    let first = decode_gray(&mut decoder, times[0]).ok_or("cannot read the first frame")?;
    let (w, h) = (first.width() as f64, first.height() as f64);
    let (sin, cos) = (window.rotation as f64).to_radians().sin_cos();
    let cx = window.center[0] as f64 * w;
    let cy = window.center[1] as f64 * h;
    let rx = (window.size[0] as f64 * w / 2.0).max(2.0);
    let ry = (window.size[1] as f64 * h / 2.0).max(2.0);
    let corner = |u: f64, v: f64| {
        picasso_track::Vec2::new(cx + u * cos - v * sin, cy + u * sin + v * cos)
    };
    let quad = [
        corner(-rx, -ry),
        corner(rx, -ry),
        corner(rx, ry),
        corner(-rx, ry),
    ];
    let mut planar = picasso_track::PlanarTracker::new(picasso_track::PlanarSettings::default());
    let use_planar = planar.reset(&first, &quad);
    let mut point = picasso_track::PointTracker::new(picasso_track::TrackerSettings::default());
    let use_point = !use_planar
        && point.reset(
            &first,
            picasso_track::Vec2::new(cx.clamp(0.0, w - 1.0), cy.clamp(0.0, h - 1.0)),
        );
    if !use_planar && !use_point {
        return Err("the window has too little detail to track".into());
    }
    // Pixels <-> normalized picture coordinates (origin at the centre, one unit = the width on
    // both axes), the convention `FrameTransform` stores.
    let to_px = picasso_track::Homography {
        m: [w, 0.0, w / 2.0, 0.0, w, h / 2.0, 0.0, 0.0, 1.0],
    };
    let to_norm = to_px.inverse().unwrap_or_default();
    let mut motion = picasso_track::Homography::default();
    let mut matrices = vec![picasso_core::IDENTITY];
    let mut center_sum = picasso_track::Vec2::new(cx, cy);
    for &t in &times[1..] {
        let frame = decode_gray(&mut decoder, t).ok_or("cannot read a frame")?;
        motion = if use_planar {
            planar.track(&frame).motion
        } else {
            let tracked = point.track(&frame);
            if tracked.ok {
                picasso_track::Homography {
                    m: [
                        1.0,
                        0.0,
                        tracked.position.x - cx,
                        0.0,
                        1.0,
                        tracked.position.y - cy,
                        0.0,
                        0.0,
                        1.0,
                    ],
                }
            } else {
                motion
            }
        };
        let center = motion.map(picasso_track::Vec2::new(cx, cy));
        center_sum.x += center.x;
        center_sum.y += center.y;
        let m = to_norm.after(&motion).after(&to_px);
        matrices.push(homography_matrix(&m));
    }
    let count = matrices.len() as f64;
    Ok(WindowTrackResult {
        frames: matrices.len(),
        center: [
            (center_sum.x / count / w) as f32,
            (center_sum.y / count / h) as f32,
        ],
        matrices,
    })
}

#[cfg(test)]
mod interface_scale_tests {
    use super::*;

    #[test]
    fn fit_window_always_fills_the_width() {
        for width in [936.0, 1872.0, 3840.0] {
            let scale = interface_scale(width, 0, 1.0);
            assert!((scale * DESIGN_WIDTH - width).abs() < 0.01, "{width}");
        }
        // The old limits stay.
        assert_eq!(interface_scale(100.0, 0, 1.0), 0.4);
        assert_eq!(interface_scale(100_000.0, 0, 1.0), 4.0);
    }

    #[test]
    fn a_size_limit_stops_the_growth_but_never_the_shrinking() {
        // A 4K window on a screen with no scaling, limited to 100%: one pixel per point.
        assert_eq!(interface_scale(3840.0, 100, 1.0), 1.0);
        // 150% of a 1.25 scale.
        assert!((interface_scale(5000.0, 150, 1.25) - 1.875).abs() < 1e-6);
        // A window smaller than the limit still shrinks the interface to fit.
        let small = interface_scale(1000.0, 100, 1.0);
        assert!((small * DESIGN_WIDTH - 1000.0).abs() < 0.01);
        // No usable system scale: no limit.
        assert_eq!(
            interface_scale(3840.0, 100, 0.0),
            interface_scale(3840.0, 0, 1.0)
        );
        assert_eq!(
            interface_scale(3840.0, 100, f32::NAN),
            interface_scale(3840.0, 0, 1.0)
        );
    }

    #[test]
    fn the_layout_is_centred_only_when_the_window_is_wider() {
        assert_eq!(side_margin(DESIGN_WIDTH), 0.0);
        assert_eq!(side_margin(DESIGN_WIDTH + 0.2), 0.0);
        assert_eq!(side_margin(DESIGN_WIDTH + 400.0), 200.0);
    }
}

