//! Professional review and direct manipulation tools. Secondary windows are native egui
//! viewports: no copy of the project or second audio engine. The same program cache is used.
use crate::app::{Page, StudioApp};
use crate::viewer::{Viewer, ViewerKey};
use egui::{pos2, vec2, Color32, Context, Rect, Sense, Stroke, StrokeKind, Ui};
use picasso_core::{ClipId, Command, KeyParam, TrackKind, Transform};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Transform,
    Crop,
    DynamicZoom,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Handle {
    Move,
    Scale,
    Left,
    Right,
    Top,
    Bottom,
}
#[derive(Clone, Copy)]
struct Drag {
    clip: ClipId,
    handle: Handle,
    origin: egui::Pos2,
    start: Transform,
    at: u64,
}

pub(crate) struct WorkspaceTools {
    pub current_frame: bool,
    pub toolbar: bool,
    pub overlay: bool,
    pub dual_screen: bool,
    pub clean_feed: bool,
    fullscreen_feed: bool,
    mode: Mode,
    zoom_end: bool,
    drag: Option<Drag>,
    review: Viewer,
    tutorials: bool,
    #[cfg(not(target_arch = "wasm32"))]
    mcp_setup: bool,
    #[cfg(not(target_arch = "wasm32"))]
    mcp_workspace: Option<std::path::PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    mcp_executable: Option<std::path::PathBuf>,
    #[cfg(target_os = "linux")]
    mcp_speech_python: Option<std::path::PathBuf>,
    #[cfg(target_os = "linux")]
    mcp_speech_model: Option<std::path::PathBuf>,
    #[cfg(target_os = "linux")]
    mcp_speech_enabled: bool,
    source_review: bool,
    transport_options: bool,
    pool_options: bool,
    queue_options: bool,
    lesson: usize,
    command_query: String,
    grade_nodes: bool,
    render_options: bool,
    audio_mixer: bool,
    audio_meters: bool,
    audio_view: bool,
    pub audio_row_scale: f32,
    pub audio_waveform_scale: f32,
}
impl WorkspaceTools {
    /// A secondary review must never show a stale frame from a previously opened project.
    pub(crate) fn reset_project(&mut self) {
        self.drag = None;
        self.review = Viewer::default();
    }
}

impl Default for WorkspaceTools {
    fn default() -> Self {
        Self {
            current_frame: true,
            toolbar: true,
            overlay: false,
            dual_screen: false,
            clean_feed: false,
            fullscreen_feed: false,
            mode: Mode::Transform,
            zoom_end: false,
            drag: None,
            review: Viewer::default(),
            tutorials: false,
            #[cfg(not(target_arch = "wasm32"))]
            mcp_setup: false,
            #[cfg(not(target_arch = "wasm32"))]
            mcp_workspace: None,
            #[cfg(not(target_arch = "wasm32"))]
            mcp_executable: None,
            #[cfg(target_os = "linux")]
            mcp_speech_python: None,
            #[cfg(target_os = "linux")]
            mcp_speech_model: None,
            #[cfg(target_os = "linux")]
            mcp_speech_enabled: false,
            source_review: false,
            transport_options: false,
            pool_options: false,
            queue_options: false,
            lesson: 0,
            command_query: String::new(),
            grade_nodes: false,
            render_options: false,
            audio_mixer: false,
            audio_meters: false,
            audio_view: false,
            audio_row_scale: 1.0,
            audio_waveform_scale: 1.0,
        }
    }
}

/// Generate a host-side JSON config only after the user picks both existing local paths.
/// No process is launched and no provider settings or credentials are read.
#[cfg(not(target_arch = "wasm32"))]
fn mcp_config(bridge:&std::path::Path,workspace:&std::path::Path)->Option<String>{
    if !bridge.is_absolute()||!workspace.is_absolute()||!bridge.is_file()||!workspace.is_dir(){return None;}
    serde_json::to_string_pretty(&serde_json::json!({"mcpServers":{"picasso":{"command":bridge.to_str()?,"args":["mcp","--workspace",workspace.to_str()?]}}})).ok()
}

/// Configuration is opt-in and only copied to the clipboard. The executable performs the
/// actual sandbox, runtime and model checks when the host launches it.
#[cfg(target_os = "linux")]
fn mcp_config_with_speech(base: String, python: &std::path::Path, model: &std::path::Path) -> Option<String> {
    if !python.is_absolute() || !python.is_file() || python.file_name()?.to_str()? != "python"
        || python.parent()?.file_name()?.to_str()? != "bin" || !model.is_absolute() || !model.is_dir()
        || !picasso_asr::faster::is_model_folder(model) { return None; }
    let mut config:serde_json::Value=serde_json::from_str(&base).ok()?;
    config["mcpServers"]["picasso"]["env"]=serde_json::json!({"PICASSO_MCP_ASR_PYTHON":python.to_str()?,"PICASSO_MCP_ASR_MODEL":model.to_str()?});
    serde_json::to_string_pretty(&config).ok()
}

/// Every visible workspace has a lesson; its shortcut opens a real command and never edits
/// the user's timeline without the normal action/selection checks.
const WORKSPACE_LESSONS: &[(&str,Page,&[&str],crate::menu::Act)] = &[
    ("Media",Page::Media,&["Create or open a project and choose its frame rate and canvas size.","Import clips, make bins and review their metadata before editing.","Use Media Management for optimised copies or relink missing files."],crate::menu::Act::MediaManagement),
    ("Photo",Page::Capture,&["Import a still image, select it in an album and compare its original and edited preview.","Adjust crop, rotation and color without changing the source file.","Export the selected photo as PNG; Undo restores the previous adjustment."],crate::menu::Act::ImportMedia),
    ("Cut",Page::Cut,&["Switch to Source Tape to browse the current bin as one picture-preview strip.","Use Append to add footage at the end, or Smart Insert to insert at the nearest edit point.","Choose Blade Edit Mode and click inside a clip to split at that frame. Return to Selection Mode with A."],crate::menu::Act::BladeMode),
    ("Edit",Page::Edit,&["Drag media into the timeline; use In/Out to mark its playback range.","Use B for Blade, A for Selection and T for Trim. Undo an edit with Ctrl+Z (default).","Select an adjacent edit to audition and apply a precise roll in Trim Editor."],crate::menu::Act::TrimEditor),
    ("Spectra",Page::Effects,&["Select a picture clip and open Spectra to see the ordered effect stages.","Add or rearrange tools; enable/bypass to compare actual output.","Use motion tracking or Corner Pin to position overlays; native third-party effects require explicit approval."],crate::menu::Act::AddCompositingTool),
    ("Color",Page::Color,&["Choose a timeline clip and add a serial color node.","Set exposure and balance with the wheels or primary bars; consult scopes.","Grab a still for split/wipe compare, or use Lightbox to browse graded shots."],crate::menu::Act::ToggleLightbox),
    ("Decibel",Page::Audio,&["Select the recording device; assign mono inputs or a stereo pair to each armed track.","Set tracks' levels, pan and bus routing, and observe live meters.","Analyse beats, add markers or use ADR cues and effect automation where the project calls for them."],crate::menu::Act::AudioBuses),
    ("Deliver",Page::Deliver,&["Select a range, codec and export destination; add a render job and verify the actual output.","Exchange editable timelines with AAF, XML or OTIO within their documented capabilities.","Save a project snapshot before AI-assisted editing through Help > AI Editing / MCP Setup."],crate::menu::Act::ProjectSettings),
];

/// Search every real menu leaf with its full breadcrumb, both English and the current
/// language, plus the active (possibly customised) shortcuts. No command runs on typing.
#[derive(Debug)]
struct CommandMatch {
    path: String,
    act: crate::menu::Act,
    keys: String,
}
fn find_menu_commands(query: &str, language: crate::i18n::Language) -> Vec<CommandMatch> {
    use crate::menu::{self, Entry};
    use std::collections::HashMap;
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() { return Vec::new(); }
    let mut keys_by_action: HashMap<menu::Act, Vec<String>> = HashMap::new();
    for (key, act) in menu::key_texts() {
        let keys = keys_by_action.entry(act).or_default();
        if !keys.iter().any(|k| k == key) { keys.push(key.to_string()); }
    }
    keys_by_action.extend(menu::custom_keys());
    fn walk(entries: &'static [Entry], english: &str, local: &str,
        language: crate::i18n::Language, words: &[String], keys_by_action: &HashMap<menu::Act, Vec<String>>, out: &mut Vec<CommandMatch>) {
        for entry in entries {
            match entry {
                Entry::Sub { label, items } => walk(items, &format!("{english} › {label}"),
                    &format!("{local} › {}", crate::i18n::translate(language, label)), language, words, keys_by_action, out),
                Entry::Item { label, act: Some(act), .. } => {
                    let path = format!("{local} › {}", crate::i18n::translate(language, label));
                    let keys = keys_by_action.get(act).map_or_else(String::new, |k| k.join(" / "));
                    let searchable = format!("{english} {label} {path} {keys}").to_lowercase();
                    if words.iter().all(|word| searchable.contains(word)) {
                        out.push(CommandMatch { path, act: *act, keys });
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for (title, _, items) in menu::MENUS {
        walk(items, title, crate::i18n::menu_name_in(language, title), language, &words, &keys_by_action, &mut out);
    }
    out
}

/// The exact command sequence used by the on-picture overlay. Animated properties get a
/// keyframe at the edited frame, avoiding changes that would be hidden by existing animation.
fn change_transform(
    clip: &picasso_core::Clip,
    mode: Mode,
    handle: Handle,
    at: u64,
    next: Transform,
) -> Vec<Command> {
    let mut base = clip.transform;
    let mut commands = Vec::new();
    let key = |param, value| Command::SetKeyframe {
        clip: clip.id,
        param,
        at,
        value: Some(value),
        ease: false,
    };
    let animated = |param| mode == Mode::DynamicZoom || clip.keys(param).is_some();
    match handle {
        Handle::Move => {
            if animated(KeyParam::PositionX) {
                commands.push(key(KeyParam::PositionX, next.x));
            } else {
                base.x = next.x;
            }
            if animated(KeyParam::PositionY) {
                commands.push(key(KeyParam::PositionY, next.y));
            } else {
                base.y = next.y;
            }
        }
        Handle::Scale => {
            if animated(KeyParam::Zoom) {
                commands.push(key(KeyParam::Zoom, (next.scale_x + next.scale_y) * 0.5));
            } else {
                base.scale_x = next.scale_x;
                base.scale_y = next.scale_y;
            }
        }
        Handle::Left => base.crop_left = next.crop_left,
        Handle::Right => base.crop_right = next.crop_right,
        Handle::Top => base.crop_top = next.crop_top,
        Handle::Bottom => base.crop_bottom = next.crop_bottom,
    }
    if clip.transform != base.sanitized() {
        commands.insert(
            0,
            Command::SetClipTransform {
                clip: clip.id,
                transform: base.sanitized(),
            },
        );
    }
    commands
}

/// The picture's normalized crop and on-canvas transform move with the preview's size.
fn dragged_transform(drag: Drag, pointer: egui::Pos2, picture: Rect) -> Transform {
    let delta = pointer - drag.origin;
    let dx = delta.x / picture.width().max(1.0);
    let dy = delta.y / picture.height().max(1.0);
    let mut t = drag.start;
    match drag.handle {
        Handle::Move => {
            t.x += dx;
            t.y += dy;
        }
        Handle::Scale => {
            let center = picture.center() + vec2(t.x * picture.width(), t.y * picture.height());
            let factor = (pointer.distance(center) / drag.origin.distance(center).max(4.0))
                .clamp(0.01, 16.0);
            t.scale_x *= factor;
            t.scale_y *= factor;
        }
        Handle::Left => t.crop_left = (t.crop_left + dx).clamp(0.0, 0.98 - t.crop_right.min(0.98)),
        Handle::Right => {
            t.crop_right = (t.crop_right - dx).clamp(0.0, 0.98 - t.crop_left.min(0.98))
        }
        Handle::Top => t.crop_top = (t.crop_top + dy).clamp(0.0, 0.98 - t.crop_bottom.min(0.98)),
        Handle::Bottom => {
            t.crop_bottom = (t.crop_bottom - dy).clamp(0.0, 0.98 - t.crop_top.min(0.98))
        }
    }
    t.sanitized()
}

impl StudioApp {
    pub(crate) fn toggle_current_frame(&mut self) {
        let t = &mut self.extra.workspace_tools;
        t.current_frame = !t.current_frame;
        let enabled = t.current_frame;
        self.info(if enabled {
            "Live timeline viewer enabled"
        } else {
            "Timeline viewer holds its last frame during playback"
        });
    }
    pub(crate) fn toggle_page_toolbar(&mut self) {
        self.extra.workspace_tools.toolbar = !self.extra.workspace_tools.toolbar;
        self.ctx.request_repaint();
    }
    pub(crate) fn toggle_transform_overlay(&mut self) {
        self.extra.workspace_tools.overlay = !self.extra.workspace_tools.overlay;
        self.extra.workspace_tools.drag = None;
        if self.extra.workspace_tools.overlay {
            self.page = Page::Edit;
        }
    }
    pub(crate) fn open_sound_library(&mut self, ctx: &Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.page = Page::Audio;
            self.asset_library.show_sounds(ctx);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            self.fail("Sound Library needs the desktop app");
        }
    }
    /// Optional desktop launch flags are useful for users starting a review station.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_review_workspace(&mut self) {
        self.extra.workspace_tools.dual_screen = true;
        self.ctx.request_repaint();
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_clean_feed(&mut self) {
        self.extra.workspace_tools.clean_feed = true;
        self.extra.workspace_tools.fullscreen_feed = false;
        self.ctx.request_repaint();
    }

    pub(crate) fn toggle_dual_screen(&mut self) {
        self.extra.workspace_tools.dual_screen = !self.extra.workspace_tools.dual_screen;
        self.ctx.request_repaint();
    }
    pub(crate) fn toggle_clean_feed(&mut self) {
        let t = &mut self.extra.workspace_tools;
        t.clean_feed = !t.clean_feed;
        t.fullscreen_feed = false;
        self.ctx.request_repaint();
    }
    pub(crate) fn toggle_tutorials(&mut self) {
        self.extra.workspace_tools.tutorials = !self.extra.workspace_tools.tutorials;
    }

    /// Separate normal program preview: it deliberately ignores Color's highlight/matte view,
    /// selection overlays and checkerboard, and keeps playing even if the primary viewer holds.
    pub(crate) fn workspace_review_frame(&mut self, ctx: &Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !(self.extra.workspace_tools.dual_screen || self.extra.workspace_tools.clean_feed) {
                self.extra.workspace_tools.review = Viewer::default();
                return;
            }
            let (w, h) = crate::viewer::preview_size(self.project());
            let reduce = (self.project().width / w.max(1))
                .max(1)
                .saturating_mul(self.proxy.max(1))
                .clamp(1, 8);
            let (w, h) = (
                (w / self.proxy.max(1)).max(16),
                (h / self.proxy.max(1)).max(16),
            );
            let stamp = (self.epoch, self.session.revision(), self.media_generation);
            let key = ViewerKey {
                epoch: self.epoch,
                revision: self.session.revision(),
                media_generation: self.media_generation,
                video: self.cache.video_generation(),
                frame: self.playhead,
                width: w,
                height: h,
                alpha: false,
                highlight: 0,
            };
            let cache = self.cache.with_reduction(reduce);
            let project = self.session.project();
            let content = self.render_cache.content(stamp, project);
            let frame_key = picasso_render::FrameKey {
                content,
                frame: key.frame,
                width: w,
                height: h,
                reduce,
                alpha: false,
            };
            self.extra.workspace_tools.review.ensure(
                ctx,
                project,
                &cache,
                key,
                &mut self.render_cache,
                frame_key,
            );
        }
        #[cfg(target_arch = "wasm32")]
        let _ = ctx;
    }

    /// Reuse existing real workflows for legacy toolbar hitboxes whose labels describe them.
    /// A cloud/RAW/hardware-specific button never pretends that local operations implement it.
    pub(crate) fn workspace_toolbar_action(&mut self, name: &str) -> bool {
        let ctx = self.ctx.clone();
        use crate::menu::Act;
        match name {
            "Sync bin" => {
                if self.project().multicams.is_empty() {
                    self.open_new_multicam();
                } else {
                    self.toggle_multicam_viewer();
                }
            }
            "Sound Library" | "Sound library" => self.open_sound_library(&ctx),
            "Nodes" if self.page == Page::Color => {
                self.extra.workspace_tools.grade_nodes = !self.extra.workspace_tools.grade_nodes
            }
            "Render Queue" => {
                self.extra.workspace_tools.queue_options = !self.extra.workspace_tools.queue_options
            }
            "Render Settings" => {
                self.extra.workspace_tools.render_options =
                    !self.extra.workspace_tools.render_options
            }
            "Groups" if self.page == Page::Audio => self.audio_link_group(),
            "Index" if self.page == Page::Audio => self.do_act(&ctx, Act::ShowEditIndex),
            "Mixer" | "Track options" if self.page == Page::Audio => {
                self.extra.workspace_tools.audio_mixer = !self.extra.workspace_tools.audio_mixer
            }
            "Meters" if self.page == Page::Audio => {
                self.extra.workspace_tools.audio_meters = !self.extra.workspace_tools.audio_meters
            }
            "Timeline view" | "Waveform zoom" | "Track height" if self.page == Page::Audio => {
                self.extra.workspace_tools.audio_view = !self.extra.workspace_tools.audio_view
            }
            "Range mode" if self.page == Page::Audio => {
                self.extra.workspace_tools.transport_options =
                    !self.extra.workspace_tools.transport_options
            }
            "Selection mode" if self.page == Page::Audio => self.do_act(&ctx, Act::SelectionMode),
            "Edit mode" if self.page == Page::Audio => self.do_act(&ctx, Act::TrimMode),
            "Razor" if self.page == Page::Audio => self.do_act(&ctx, Act::SplitClip),
            "Snapping" if self.page == Page::Audio => self.do_act(&ctx, Act::ToggleSnap),
            "Linked selection" if self.page == Page::Audio => {
                self.do_act(&ctx, Act::ToggleLinkedSelection)
            }
            "Labels" if self.page == Page::Audio => self.open_media_notes(),
            "Edit Index" => self.do_act(&ctx, Act::ShowEditIndex),
            "ADR" => self.open_adr(),
            "Toolbar" => self.toggle_page_toolbar(),
            "Transform overlay" => self.toggle_transform_overlay(),
            "Split screen wipe" => self.toggle_gallery_wipe_from_viewer(),
            "Metadata" => {
                if self.selected_media.is_none() {
                    self.selected_media = self
                        .target_clip()
                        .and_then(|id| self.project().clip(id).map(|(_, c)| c.media));
                }
                self.open_media_notes();
            }
            "Source viewer" | "Source viewer mode" | "Source viewer options" => {
                self.extra.workspace_tools.source_review = !self.extra.workspace_tools.source_review
            }
            "The transport menu" => {
                self.extra.workspace_tools.transport_options =
                    !self.extra.workspace_tools.transport_options
            }
            "Media pool options" => {
                self.extra.workspace_tools.pool_options = !self.extra.workspace_tools.pool_options
            }
            "The render queue menu" => {
                self.extra.workspace_tools.queue_options = !self.extra.workspace_tools.queue_options
            }
            "Import photos" => self.import_dialog(&ctx),
            "New album" => self.new_bin(),
            "Search" | "Sort" | "Thumbnails" if self.page == Page::Capture => {
                if !self.pool_tool(name) {
                    return false;
                }
            }
            "Audio" if self.page == Page::Media => {
                let muted = !self.monitor.bus_muted;
                self.set_monitor(|m| m.bus_muted = muted);
                self.info(if muted {
                    "Sound is muted"
                } else {
                    "Sound is on"
                });
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn show_mcp_setup(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let state=&mut self.extra.workspace_tools;
            state.mcp_setup=true;
            if state.mcp_executable.is_none() {
                let name=if cfg!(target_os="windows") {"picasso-bridge.exe"} else {"picasso-bridge"};
                // An AppImage mount is temporary and its executable path is not a usable
                // persistent host configuration. Prefer an installed bridge in that case.
                let installed=std::env::current_exe().ok().and_then(|exe|exe.parent().map(|p|p.join(name))).filter(|p|p.is_file());
                #[cfg(target_os = "linux")]
                let installed=if std::env::var_os("APPIMAGE").is_some(){None}else{installed}.or_else(||{
                    let p=std::path::PathBuf::from("/usr/bin/picasso-bridge");p.is_file().then_some(p)
                });
                state.mcp_executable=installed;
            }
        }
        #[cfg(target_arch = "wasm32")]
        self.fail("MCP uses a local desktop bridge executable");
    }

    #[cfg(test)]
    pub(crate) fn set_tutorial_search_shot(&mut self, query: &str) {
        self.extra.workspace_tools.tutorials=true;
        self.extra.workspace_tools.command_query=query.into();
    }

    #[cfg(all(test,not(target_arch = "wasm32")))]
    pub(crate) fn set_mcp_shot_paths(&mut self,bridge:std::path::PathBuf,workspace:std::path::PathBuf){
        self.show_mcp_setup();self.extra.workspace_tools.mcp_executable=Some(bridge);self.extra.workspace_tools.mcp_workspace=Some(workspace);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn mcp_setup_window(&mut self,ctx:&Context) {
        if !self.extra.workspace_tools.mcp_setup{return;}
        let mut open=true;
        let mut choose_workspace=false;
        let mut choose_executable=false;
        let mut open_snapshot=false;
        let mut export_review_base=false;
        let mut pick_review_request=false;
        let state=&self.extra.workspace_tools;
        let config=state.mcp_executable.as_deref().zip(state.mcp_workspace.as_deref()).and_then(|(bridge,workspace)|mcp_config(bridge,workspace));
        #[cfg(target_os = "linux")]
        let mut speech_enabled=state.mcp_speech_enabled;
        #[cfg(target_os = "linux")]
        let mut choose_speech_python=false;
        #[cfg(target_os = "linux")]
        let mut choose_speech_model=false;
        let dirty=self.session.is_dirty();
        let viewport=ctx.content_rect().size();
        let max_width=(viewport.x-48.0).clamp(240.0,640.0);
        let max_height=(viewport.y-140.0).clamp(180.0,620.0);
        crate::dialog::window(ctx, "AI Editing / MCP Setup")
            .id(egui::Id::new("mcp_setup_window"))
            .open(&mut open)
            .default_width(470.0_f32.min(max_width)).default_height(620.0_f32.min(max_height))
            .min_width(240.0).max_width(max_width).max_height(max_height)
            .resizable(true).vscroll(true)
            .show(ctx,|ui|{
                crate::dialog::compact(ui);
                ui.heading(crate::dialog::tr("Connect an MCP-compatible AI client"));
                ui.weak(crate::dialog::tr("Cloud editing uses the API key and model in your MCP client. The Picasso bridge needs no provider credential or network listener."));
                ui.weak(crate::dialog::tr("Cloud subtitles use a separate opt-in provider in Create Subtitles from Audio. Local models are optional, not part of this build."));
                ui.separator();
                crate::dialog::section(ui, "1. Dedicated project workspace");
                ui.horizontal(|ui|{
                    choose_workspace=ui.button(crate::dialog::tr("Choose workspace…")).clicked();
                    let path=state.mcp_workspace.as_ref().map_or_else(||crate::dialog::tr("Not selected").into(),|p|p.display().to_string());
                    ui.add(egui::Label::new(&path).truncate()).on_hover_text(path);
                });
                ui.weak(crate::dialog::tr("Copy your saved project and media into this folder to scope the client's access."));
                ui.separator();
                crate::dialog::section(ui, "2. Picasso bridge executable");
                ui.horizontal(|ui|{
                    choose_executable=ui.button(crate::dialog::tr("Choose executable…")).clicked();
                    let path=state.mcp_executable.as_ref().map_or_else(||crate::dialog::tr("Select an installed bridge").into(),|p|p.display().to_string());
                    ui.add(egui::Label::new(&path).truncate()).on_hover_text(path);
                });
                ui.separator();
                crate::dialog::section(ui, "3. Client connection");
                #[cfg(target_os = "linux")]
                ui.collapsing(crate::i18n::tr_ui("Optional local speech recognition"),|ui| {
                    ui.checkbox(&mut speech_enabled,crate::i18n::tr_ui("Include local speech tools"));
                    if speech_enabled {
                        ui.weak(crate::i18n::tr_ui("Select a trusted dedicated Python virtual environment and an installed Faster-Whisper CTranslate2 model. No model is downloaded; the bridge validates Linux sandboxing at execution."));
                        ui.horizontal(|ui| {
                            choose_speech_python=ui.button(crate::i18n::tr_ui("Choose speech Python…")).clicked();
                            let path=state.mcp_speech_python.as_ref().map_or_else(||crate::dialog::tr("Not selected").into(),|p|p.display().to_string());
                            ui.add(egui::Label::new(&path).truncate()).on_hover_text(path);
                        });
                        ui.horizontal(|ui| {
                            choose_speech_model=ui.button(crate::i18n::tr_ui("Choose speech model…")).clicked();
                            let path=state.mcp_speech_model.as_ref().map_or_else(||crate::dialog::tr("Not selected").into(),|p|p.display().to_string());
                            ui.add(egui::Label::new(&path).truncate()).on_hover_text(path);
                        });
                    }
                });
                #[cfg(target_os = "linux")]
                let config=if speech_enabled {
                    config.clone().and_then(|base|mcp_config_with_speech(base,state.mcp_speech_python.as_deref()?,state.mcp_speech_model.as_deref()?))
                } else { config.clone() };
                if let Some(text)=&config {
                    if ui.button(crate::dialog::tr("Copy MCP configuration")).clicked(){ctx.copy_text(text.to_owned());}
                    ui.collapsing(crate::dialog::tr("Show configuration"),|ui|{
                        ui.add(egui::Label::new(egui::RichText::new(text).monospace()).wrap().selectable(true));
                    });
                } else {ui.weak(crate::i18n::tr_ui("Choose an existing executable and workspace, and valid speech paths if enabled."));}
                ui.separator();
                crate::dialog::section(ui, "4. Open an AI-edited snapshot");
                ui.weak(crate::dialog::tr("The client edits a separate project. Open its saved snapshot explicitly; your project never changes automatically."));
                if dirty {ui.colored_label(Color32::LIGHT_RED,crate::dialog::tr("Save the current project first."));}
                open_snapshot=ui.add_enabled(!dirty,egui::Button::new(crate::dialog::tr("Open saved snapshot…"))).clicked();
                ui.separator();
                crate::dialog::section(ui, "5. Review and apply to this project");
                ui.weak(crate::dialog::tr("Export a base copy. Ask the client for an edit request (.picasso-edit.json), then review and apply it as one Undo step."));
                let ready=state.mcp_workspace.is_some()&&!dirty&&!self.extra.position_lock;
                ui.horizontal_wrapped(|ui|{
                    export_review_base=ui.add_enabled(ready,egui::Button::new(crate::dialog::tr("Export review base…"))).clicked();
                    pick_review_request=ui.add_enabled(ready,egui::Button::new(crate::dialog::tr("Review edit request…"))).clicked();
                });
                if let Some(workspace)=state.mcp_workspace.as_deref() {
                    if let Some(base)=self.mcp_base_display(ctx,workspace){
                        let text=format!("Base snapshot: {base}");
                        ui.add(egui::Label::new(&text).truncate()).on_hover_text(text);
                    }
                }
            });
        #[cfg(target_os = "linux")]
        {
            self.extra.workspace_tools.mcp_speech_enabled=speech_enabled;
            if choose_speech_python {
                if let Some(path)=rfd::FileDialog::new().set_title("Choose trusted virtual environment bin/python").pick_file(){self.extra.workspace_tools.mcp_speech_python=Some(path);}
            }
            if choose_speech_model {
                if let Some(path)=rfd::FileDialog::new().set_title("Choose an installed Faster-Whisper CTranslate2 model folder").pick_folder(){self.extra.workspace_tools.mcp_speech_model=Some(path);}
            }
        }
        if choose_workspace {
            if let Some(path)=rfd::FileDialog::new().set_title("Choose an MCP workspace folder").pick_folder(){
                self.extra.workspace_tools.mcp_workspace=Some(path);
            }
        }
        if choose_executable {
            if let Some(path)=rfd::FileDialog::new().set_title("Choose the installed Picasso bridge executable").pick_file(){
                self.extra.workspace_tools.mcp_executable=Some(path);
            }
        }
        if let Some(workspace)=self.extra.workspace_tools.mcp_workspace.clone(){
            if export_review_base{self.mcp_export_review_base(ctx,&workspace);}
            if pick_review_request{self.mcp_pick_edit_request(ctx,&workspace);}
        }
        if open_snapshot {
            // Standard project picker; no automatic use of AI-written files, and never discard
            // an unsaved desktop edit from this setup window.
            self.open_dialog(ctx);
        }
        self.extra.workspace_tools.mcp_setup=open;
    }

    pub(crate) fn workspace_tools_windows(&mut self, ctx: &Context) {
        self.tutorial_window(ctx);
        self.native_hdr_grade_window(ctx);
        self.source_review_window(ctx);
        self.toolbar_option_windows(ctx);
        self.audio_workspace_windows(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.mcp_setup_window(ctx);
            self.mcp_edit_review_window(ctx);
            if self.extra.workspace_tools.dual_screen {
                self.dual_window(ctx);
            }
            if self.extra.workspace_tools.clean_feed {
                self.clean_window(ctx);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn dual_window(&mut self, ctx: &Context) {
        let id = egui::ViewportId::from_hash_of("picasso_review_workspace");
        let duration = self.project().duration();
        let mut frame = self.playhead;
        let mut seek = false;
        let mut toggle = false;
        let mut close = false;
        let mut select = None;
        let aspect = self.project().width as f32 / self.project().height.max(1) as f32;
        let time = self.tc(self.playhead as i64);
        let playing = self.playing;
        let project_name = self.project().name.clone();
        let (clips, tracks): (Vec<_>, Vec<_>) = (
            self.project()
                .tracks
                .iter()
                .flat_map(|t| t.clips.iter())
                .take(200)
                .map(|c| {
                    (
                        c.id,
                        c.start,
                        self.project()
                            .media(c.media)
                            .map(|m| m.name.clone())
                            .unwrap_or_default(),
                    )
                })
                .collect(),
            self.project()
                .tracks
                .iter()
                .map(|t| (t.name.clone(), t.clips.len()))
                .collect(),
        );
        ctx.show_viewport_immediate(
            id,
            egui::ViewportBuilder::default()
                .with_title("Picasso Suite — Review Workspace")
                .with_inner_size([1050.0, 650.0])
                .with_min_inner_size([480.0, 320.0]),
            |ui, _| {
                close |= ui
                    .input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape));
                ui.horizontal(|ui| {
                    ui.heading(&project_name);
                    ui.separator();
                    ui.monospace(&time);
                    if ui.button(if playing { "Pause" } else { "Play" }).clicked() {
                        toggle = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                ui.separator();
                let size = vec2(
                    ui.available_width(),
                    (ui.available_height() * 0.60).max(100.0),
                );
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                self.extra
                    .workspace_tools
                    .review
                    .paint_clean(ui, rect, aspect);
                if ui
                    .add(
                        egui::Slider::new(&mut frame, 0..=duration)
                            .show_value(false)
                            .text("Timeline"),
                    )
                    .changed()
                {
                    seek = true;
                }
                ui.columns(2, |columns| {
                    columns[0].heading("Edit index");
                    egui::ScrollArea::vertical()
                        .id_salt("review_index")
                        .max_height(180.0)
                        .show(&mut columns[0], |ui| {
                            for (id, start, name) in &clips {
                                if ui
                                    .selectable_label(
                                        Some(*id) == self.selection,
                                        format!("{}  {}", self.tc(*start as i64), name),
                                    )
                                    .clicked()
                                {
                                    select = Some((*id, *start));
                                }
                            }
                        });
                    columns[1].heading("Tracks");
                    egui::ScrollArea::vertical()
                        .id_salt("review_tracks")
                        .max_height(180.0)
                        .show(&mut columns[1], |ui| {
                            for (name, count) in &tracks {
                                ui.label(format!("{name} · {count} clips"));
                            }
                        });
                });
            },
        );
        if close {
            self.extra.workspace_tools.dual_screen = false;
        }
        if seek {
            self.playhead = frame;
            self.playing = false;
        }
        if let Some((id, start)) = select {
            self.select_only(id);
            self.playhead = start;
            self.playing = false;
        }
        if toggle {
            self.do_act(ctx, crate::menu::Act::TogglePlay);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn clean_window(&mut self, ctx: &Context) {
        let id = egui::ViewportId::from_hash_of("picasso_clean_feed");
        let aspect = self.project().width as f32 / self.project().height.max(1) as f32;
        let full = self.extra.workspace_tools.fullscreen_feed;
        let mut close = false;
        let mut flip = false;
        // Start movable, allowing the editor to drag it onto a second monitor before
        // double-clicking or pressing F11 to use that monitor's entire screen.
        ctx.show_viewport_immediate(
            id,
            egui::ViewportBuilder::default()
                .with_title("Picasso Suite — Clean Feed (F11 / double-click for fullscreen)")
                .with_inner_size([960.0, 540.0])
                .with_fullscreen(full)
                .with_decorations(!full),
            |ui, _| {
                let rect = ui.max_rect();
                self.extra
                    .workspace_tools
                    .review
                    .paint_clean(ui, rect, aspect);
                let response = ui.interact(rect, ui.id().with("clean_video"), Sense::click());
                flip |= response.double_clicked() || ui.input(|i| i.key_pressed(egui::Key::F11));
                close |= ui
                    .input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape));
            },
        );
        if close {
            self.extra.workspace_tools.clean_feed = false;
            self.extra.workspace_tools.fullscreen_feed = false;
        } else if flip {
            self.extra.workspace_tools.fullscreen_feed = !full;
        }
    }

    fn source_review_window(&mut self, ctx: &Context) {
        if !self.extra.workspace_tools.source_review {
            return;
        }
        if self.page != Page::Edit {
            self.tick_source(ctx);
        }
        let media = self
            .selected_media
            .and_then(|id| self.project().media(id))
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "No source selected".into());
        let texture = self.source_texture(ctx);
        let aspect = self.project().height as f32 / self.project().width.max(1) as f32;
        let mut frame = self.source.frame;
        let mut toggle = false;
        let mut open = true;
        let mut seek = false;
        egui::Window::new("Source viewer")
            .open(&mut open)
            .default_width(520.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.heading(media);
                let w = ui.available_width();
                if let Some(id) = texture {
                    ui.image((id, vec2(w, w * aspect)));
                } else {
                    ui.weak("Select a media item in the pool");
                }
                if ui
                    .add(
                        egui::Slider::new(&mut frame, 0..=self.source_length().saturating_sub(1))
                            .show_value(false)
                            .text("Source position"),
                    )
                    .changed()
                {
                    seek = true;
                }
                ui.horizontal(|ui| {
                    if ui
                        .button(if self.source.playing { "Pause" } else { "Play" })
                        .clicked()
                    {
                        toggle = true;
                    }
                    ui.checkbox(&mut self.source.looping, "Loop source");
                });
            });
        if seek {
            self.source_go_to(frame);
        }
        if toggle {
            self.source_toggle_play();
        }
        self.extra.workspace_tools.source_review = open;
    }

    fn audio_workspace_windows(&mut self, ctx: &Context) {
        use picasso_core::{Command, TrackKind};
        if self.extra.workspace_tools.audio_mixer {
            let mut open = true;
            let tracks: Vec<_> = self
                .project()
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Audio)
                .map(|t| (t.id, t.name.clone(), t.gain_db, t.pan, t.muted))
                .collect();
            egui::Window::new("Decibel • Track mixer")
                .open(&mut open)
                .default_width(430.0)
                .show(ctx, |ui| {
                    if ui.button("Add audio track").clicked() {
                        self.run(Command::AddTrack {
                            kind: TrackKind::Audio,
                        });
                    }
                    egui::ScrollArea::vertical()
                        .max_height(380.0)
                        .show(ui, |ui| {
                            for (id, name, mut gain, mut pan, mut muted) in tracks {
                                ui.separator();
                                ui.horizontal(|ui| {
                                    ui.strong(name);
                                    if ui.checkbox(&mut muted, "Mute").changed() {
                                        self.run(Command::SetTrackMuted { track: id, muted });
                                    }
                                });
                                let changed = ui
                                    .add(
                                        egui::Slider::new(
                                            &mut gain,
                                            picasso_core::MIN_GAIN_DB..=picasso_core::MAX_GAIN_DB,
                                        )
                                        .text("Gain dB"),
                                    )
                                    .changed();
                                let pan_changed = ui
                                    .add(egui::Slider::new(&mut pan, -1.0..=1.0).text("Pan"))
                                    .changed();
                                if changed || pan_changed {
                                    self.run_gesture(
                                        ctx,
                                        Command::SetTrackMix {
                                            track: id,
                                            gain_db: gain,
                                            pan,
                                        },
                                    );
                                }
                            }
                        });
                });
            self.extra.workspace_tools.audio_mixer = open;
        }
        if self.extra.workspace_tools.audio_meters {
            let mut open = true;
            let tracks: Vec<_> = self
                .project()
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.kind == TrackKind::Audio)
                .map(|(i, t)| {
                    (
                        t.name.clone(),
                        self.track_meters.get(i).copied().unwrap_or_default(),
                    )
                })
                .collect();
            let meter = self.meter;
            egui::Window::new("Decibel • Live meters")
                .open(&mut open)
                .default_width(300.0)
                .show(ctx, |ui| {
                    let mut row = |label: &str, (l, r): (f32, f32)| {
                        ui.strong(label);
                        for (name, v) in [("L", l), ("R", r)] {
                            let db = 20.0 * v.max(0.000001).log10();
                            ui.add(
                                egui::ProgressBar::new(((db + 60.0) / 60.0).clamp(0.0, 1.0))
                                    .text(format!("{name} {db:.1} dBFS")),
                            );
                        }
                    };
                    row("Master", meter);
                    for (name, value) in tracks {
                        row(&name, value);
                    }
                });
            self.extra.workspace_tools.audio_meters = open;
        }
        if self.extra.workspace_tools.audio_view {
            let mut open = true;
            let mut zoom = self.timeline.zoom_level();
            let mut row = self.extra.workspace_tools.audio_row_scale;
            let mut wave = self.extra.workspace_tools.audio_waveform_scale;
            egui::Window::new("Decibel • Timeline display")
                .open(&mut open)
                .default_width(310.0)
                .show(ctx, |ui| {
                    ui.add(egui::Slider::new(&mut zoom, 0.0..=1.0).text("Horizontal zoom"));
                    ui.add(egui::Slider::new(&mut row, 1.0..=1.65).text("Track height"));
                    ui.add(egui::Slider::new(&mut wave, 0.5..=4.0).text("Waveform display gain"));
                    ui.weak("Display only; does not change clip audio.");
                    if ui.button("Reset view").clicked() {
                        zoom = 0.4;
                        row = 1.0;
                        wave = 1.0;
                    }
                });
            self.timeline.set_zoom_level(zoom);
            self.extra.workspace_tools.audio_row_scale = row;
            self.extra.workspace_tools.audio_waveform_scale = wave;
            self.extra.workspace_tools.audio_view = open;
        }
    }

    fn toolbar_option_windows(&mut self, ctx: &Context) {
        use crate::menu::Act;
        if self.extra.workspace_tools.grade_nodes {
            let mut open = true;
            let mut selected = None;
            let mut action = None;
            let nodes = self
                .target_clip()
                .and_then(|id| self.project().clip(id).map(|(_, c)| 1 + c.nodes.len()))
                .unwrap_or(0);
            egui::Window::new("Color • Grade nodes")
                .open(&mut open)
                .default_width(260.0)
                .show(ctx, |ui| {
                    if nodes == 0 {
                        ui.weak("Select a video clip in the Color page.");
                    }
                    for index in 0..nodes {
                        if ui
                            .selectable_label(
                                self.color_node == index,
                                format!("Node {}", index + 1),
                            )
                            .clicked()
                        {
                            selected = Some(index);
                        }
                    }
                    for (title, act) in [
                        ("Add serial", Act::AddSerialNode),
                        ("Add parallel", Act::AddParallelNode),
                        ("Add splitter/combiner", Act::AddSplitterCombiner),
                        ("Enable / bypass selected", Act::ToggleNode),
                    ] {
                        if ui
                            .add_enabled(self.act_enabled(act), egui::Button::new(title))
                            .clicked()
                        {
                            action = Some(act);
                        }
                    }
                });
            if let Some(index) = selected {
                self.color_node = index;
            }
            if let Some(act) = action {
                self.do_act(ctx, act);
            }
            self.extra.workspace_tools.grade_nodes = open;
        }
        if self.extra.workspace_tools.render_options {
            let mut open = true;
            egui::Window::new("Deliver • Render settings")
                .open(&mut open)
                .default_width(280.0)
                .show(ctx, |ui| {
                    #[cfg(not(target_arch = "wasm32"))]
                    self.preset_menu(ui);
                    #[cfg(target_arch = "wasm32")]
                    ui.weak("Saved presets require the desktop application.");
                });
            self.extra.workspace_tools.render_options = open;
        }
        if self.extra.workspace_tools.transport_options {
            let mut open = true;
            let mut action = None;
            egui::Window::new("Transport controls")
                .open(&mut open)
                .default_width(270.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        for (label, act) in [
                            ("Reverse", Act::PlayReverse),
                            ("Stop", Act::Stop),
                            ("Play", Act::PlayForward),
                        ] {
                            if ui.button(label).clicked() {
                                action = Some(act);
                            }
                        }
                    });
                    for (label, act) in [
                        ("Loop playback", Act::ToggleLoop),
                        ("Play around current frame", Act::PlayAround),
                        ("Play In to Out", Act::PlayInToOut),
                        ("Mark In", Act::MarkIn),
                        ("Mark Out", Act::MarkOut),
                        ("Go to In", Act::GoIn),
                        ("Go to Out", Act::GoOut),
                    ] {
                        if ui
                            .add_enabled(self.act_enabled(act), egui::Button::new(label))
                            .clicked()
                        {
                            action = Some(act);
                        }
                    }
                });
            if let Some(act) = action {
                self.do_act(ctx, act);
            }
            self.extra.workspace_tools.transport_options = open;
        }
        if self.extra.workspace_tools.pool_options {
            let mut open = true;
            let mut action = None;
            let mut pool = None;
            egui::Window::new("Media pool options")
                .open(&mut open)
                .default_width(270.0)
                .show(ctx, |ui| {
                    for (text, kind) in [
                        ("Thumbnails", "Thumbnails"),
                        ("List view", "List"),
                        ("Search", "Search"),
                        ("Sort", "Sort"),
                    ] {
                        if ui.button(text).clicked() {
                            pool = Some(kind);
                        }
                    }
                    ui.separator();
                    for (text, act) in [
                        ("Import media", Act::ImportMedia),
                        ("Import bin", Act::ImportBin),
                        ("Export bin", Act::ExportBin),
                        ("Manage/relink media", Act::MediaManagement),
                    ] {
                        if ui
                            .add_enabled(self.act_enabled(act), egui::Button::new(text))
                            .clicked()
                        {
                            action = Some(act);
                        }
                    }
                });
            if let Some(act) = action {
                self.do_act(ctx, act);
            }
            if let Some(kind) = pool {
                self.pool_tool(kind);
            }
            self.extra.workspace_tools.pool_options = open;
        }
        if self.extra.workspace_tools.queue_options {
            let mut open = true;
            let mut clear = false;
            let mut render = false;
            let mut cancel = None;
            egui::Window::new("Render queue options")
                .open(&mut open)
                .default_width(320.0)
                .show(ctx, |ui| {
                    let jobs = self.jobs();
                    ui.label(format!("{} job(s)", jobs.len()));
                    if ui.button("Render all queued jobs").clicked() {
                        render = true;
                    }
                    if ui.button("Clear finished jobs").clicked() {
                        clear = true;
                    }
                    for job in jobs.iter().filter(|j| {
                        matches!(
                            j.state,
                            crate::queue::JobState::Queued | crate::queue::JobState::Running
                        )
                    }) {
                        if ui.button(format!("Cancel {}", job.name)).clicked() {
                            cancel = Some(job.id);
                        }
                    }
                });
            if render {
                self.render_all(ctx);
            }
            if clear {
                self.clear_finished_jobs();
            }
            if let Some(id) = cancel {
                self.cancel_job(id);
            }
            self.extra.workspace_tools.queue_options = open;
        }
    }

    fn tutorial_window(&mut self, ctx: &Context) {
        if !self.extra.workspace_tools.tutorials {
            return;
        }
        let lessons=WORKSPACE_LESSONS;
        let mut open = true;
        let mut page = None;
        let mut tool = None;
        let lesson = self.extra.workspace_tools.lesson.min(lessons.len() - 1);
        let mut next = lesson;
        let mut command = None;
        let mut query = std::mem::take(&mut self.extra.workspace_tools.command_query);
        crate::dialog::window(ctx, "Picasso Suite Tutorials")
            .open(&mut open)
            .default_width(520.0)
            .max_width((ctx.content_rect().width()-32.0).clamp(280.0,700.0))
            .resizable(true)
            .show(ctx, |ui| {
                crate::dialog::compact(ui);
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::tr_ui("Search"));
                    ui.add(egui::TextEdit::singleline(&mut query)
                        .hint_text(crate::i18n::tr_ui("Search for a menu command"))
                        .desired_width(310.0));
                    if ui.button("×").on_hover_text(crate::i18n::tr_ui("Clear command search")).clicked() { query.clear(); }
                });
                if !query.trim().is_empty() {
                    let matches = find_menu_commands(&query, crate::i18n::current());
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(crate::i18n::tr_ui("Matching menu commands"));
                        ui.weak(format!("({})",matches.len()));
                    });
                    if matches.is_empty() { ui.label(crate::i18n::tr_ui("No commands match your search")); }
                    let height = (ctx.content_rect().height() - 166.0).clamp(120.0, 360.0);
                    egui::ScrollArea::vertical().id_salt("tutorial_commands")
                        .max_height(height).show(ui, |ui| {
                        for item in matches {
                            let enabled = self.act_enabled(item.act);
                            // A menu row: the command at the left, its shortcut at the right.
                            let row = egui::Button::new(&item.path)
                                .shortcut_text(&item.keys)
                                .frame_when_inactive(false)
                                .wrap()
                                .min_size(vec2(ui.available_width(), 24.0));
                            if ui.add_enabled(enabled, row)
                                .on_disabled_hover_text(crate::i18n::tr_ui("Command unavailable in the current context"))
                                .clicked() { command = Some(item.act); }
                        }
                    });
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    for (i, (title, _, _, _)) in lessons.iter().enumerate() {
                        if ui.selectable_label(i == lesson, crate::i18n::tr_ui(title)).clicked() {
                            next = i;
                        }
                    }
                });
                ui.separator();
                let (title, target, steps, action) = lessons[lesson];
                ui.horizontal(|ui|{
                    ui.heading(crate::i18n::tr_ui(title));
                    ui.weak(format!("{}/{}",lesson+1,lessons.len()));
                });
                ui.add(egui::ProgressBar::new((lesson+1) as f32/lessons.len() as f32));

                ui.add_space(5.0);
                for (i, s) in steps.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("{}.", i + 1));
                        ui.label(crate::i18n::tr_ui(s));
                    });
                    ui.add_space(8.0);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(lesson > 0, egui::Button::new("Previous"))
                        .clicked()
                    {
                        next = lesson.saturating_sub(1);
                    }
                    if ui.button(crate::i18n::tr_ui("Current page")).clicked() {
                        if let Some(i)=lessons.iter().position(|(_,p,_,_)|*p==self.page){next=i;}
                    }
                    if ui.button(crate::i18n::tr_ui("Open workspace")).clicked() {
                        page = Some(target);
                    }
                    if ui
                        .add_enabled(self.act_enabled(action), egui::Button::new(crate::i18n::tr(crate::menu::act_label(action))))
                        .on_disabled_hover_text("Select applicable media or a clip first")
                        .clicked()
                    {
                        page = Some(target);
                        tool = Some(action);
                    }
                    if ui
                        .add_enabled(lesson + 1 < lessons.len(), egui::Button::new("Next"))
                        .clicked()
                    {
                        next = lesson + 1;
                    }
                });
            });
        if let Some(page) = page {
            self.page = page;
        }
        if let Some(action) = tool {
            self.do_act(ctx, action);
        }
        self.extra.workspace_tools.lesson = next;
        self.extra.workspace_tools.command_query = query;
        self.extra.workspace_tools.tutorials = open;
        // Recheck the live context as the real menu would, and close help so the result is visible.
        if let Some(act) = command.filter(|act| self.act_enabled(*act)) {
            self.extra.workspace_tools.tutorials = false;
            if act != crate::menu::Act::Tutorials { self.do_act(ctx, act); }
        }
    }

    pub(crate) fn paint_transform_overlay(&mut self, ui: &mut Ui, ctx: &Context, picture: Rect) {
        if !self.extra.workspace_tools.overlay || picture.width() < 40.0 || picture.height() < 40.0
        {
            return;
        }
        let toolbar = Rect::from_min_size(
            picture.left_top() + vec2(4.0, 4.0),
            vec2(picture.width() - 8.0, 30.0),
        );
        ui.painter()
            .rect_filled(toolbar, 4.0, Color32::from_black_alpha(220));
        let mut controls = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("viewer_overlay_toolbar")
                .max_rect(toolbar.shrink(2.0))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let t = &mut self.extra.workspace_tools;
        for (m, label) in [
            (Mode::Transform, "Transform"),
            (Mode::Crop, "Crop"),
            (Mode::DynamicZoom, "Dynamic Zoom"),
        ] {
            if controls.selectable_label(t.mode == m, label).clicked() {
                t.mode = m;
                t.drag = None;
            }
        }
        if controls.button("×").clicked() {
            t.overlay = false;
            t.drag = None;
            return;
        }
        let mode = t.mode;
        let Some(id) = self.target_clip() else {
            ui.painter().text(
                picture.center(),
                egui::Align2::CENTER_CENTER,
                "Select a video clip",
                egui::FontId::proportional(14.0),
                Color32::WHITE,
            );
            return;
        };
        let Some((track, clip)) = self.project().clip(id) else {
            return;
        };
        if track.kind != TrackKind::Video || track.locked {
            return;
        }
        let clip = clip.clone();
        let mut at = self
            .playhead
            .saturating_sub(clip.start)
            .min(clip.duration.saturating_sub(1));
        if mode == Mode::DynamicZoom {
            let t = &mut self.extra.workspace_tools;
            if controls.selectable_label(!t.zoom_end, "Start").clicked() {
                t.zoom_end = false;
                t.drag = None;
            }
            if controls.selectable_label(t.zoom_end, "End").clicked() {
                t.zoom_end = true;
                t.drag = None;
            }
            at = if t.zoom_end {
                clip.duration.saturating_sub(1)
            } else {
                0
            };
            if controls
                .button("In")
                .on_hover_text("Animate 1× to 1.25× over the clip")
                .clicked()
            {
                self.apply_dynamic_zoom(id, 1.0, 1.25, clip.duration);
            }
            if controls
                .button("Out")
                .on_hover_text("Animate 1.25× to 1× over the clip")
                .clicked()
            {
                self.apply_dynamic_zoom(id, 1.25, 1.0, clip.duration);
            }
        }
        let start = clip.transform_at(clip.start + at);
        let center = picture.center() + vec2(start.x * picture.width(), start.y * picture.height());
        let bounds = if mode == Mode::Crop {
            Rect::from_min_max(
                pos2(
                    picture.left() + start.crop_left * picture.width(),
                    picture.top() + start.crop_top * picture.height(),
                ),
                pos2(
                    picture.right() - start.crop_right * picture.width(),
                    picture.bottom() - start.crop_bottom * picture.height(),
                ),
            )
        } else {
            Rect::from_center_size(
                center,
                vec2(
                    picture.width() * start.scale_x,
                    picture.height() * start.scale_y,
                ),
            )
        };
        let color = if mode == Mode::DynamicZoom {
            if self.extra.workspace_tools.zoom_end {
                Color32::from_rgb(240, 83, 75)
            } else {
                Color32::from_rgb(70, 206, 125)
            }
        } else {
            Color32::from_rgb(245, 193, 78)
        };
        let painter = ui.painter_at(picture);
        painter.rect_stroke(bounds, 0.0, Stroke::new(1.5, color), StrokeKind::Inside);
        let handles: Vec<(Handle, egui::Pos2)> = if mode == Mode::Crop {
            vec![
                (Handle::Left, pos2(bounds.left(), bounds.center().y)),
                (Handle::Right, pos2(bounds.right(), bounds.center().y)),
                (Handle::Top, pos2(bounds.center().x, bounds.top())),
                (Handle::Bottom, pos2(bounds.center().x, bounds.bottom())),
            ]
        } else {
            vec![
                (Handle::Move, center),
                (Handle::Scale, bounds.right_bottom()),
                (Handle::Scale, bounds.left_top()),
            ]
        };
        for (n, (handle, p)) in handles.into_iter().enumerate() {
            // A zoom larger than the canvas may put its handle off-screen; clamp the touch point,
            // but preserve the true source transform and the ability to scale it back down.
            let p = pos2(
                p.x.clamp(picture.left() + 7.0, picture.right() - 7.0),
                p.y.clamp(picture.top() + 36.0, picture.bottom() - 7.0),
            );
            let hit = Rect::from_center_size(p, vec2(15.0, 15.0));
            painter.rect_filled(hit, 2.0, color);
            painter.rect_stroke(
                hit,
                2.0,
                Stroke::new(1.0, Color32::BLACK),
                StrokeKind::Inside,
            );
            let response = ui
                .interact(
                    hit.expand(4.0),
                    ui.id().with(("viewer_transform_handle", id, n)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(if handle == Handle::Move {
                    egui::CursorIcon::Grab
                } else {
                    egui::CursorIcon::ResizeNwSe
                });
            if response.drag_started() {
                if let Some(origin) = response.interact_pointer_pos() {
                    self.extra.workspace_tools.drag = Some(Drag {
                        clip: id,
                        handle,
                        origin,
                        start,
                        at,
                    });
                }
            }
        }
        if let Some(drag) = self.extra.workspace_tools.drag {
            if drag.clip != id || !ctx.input(|i| i.pointer.primary_down()) {
                self.extra.workspace_tools.drag = None;
            } else if let Some(pointer) = ctx.input(|i| i.pointer.interact_pos()) {
                let transformed = dragged_transform(drag, pointer, picture);
                for command in change_transform(&clip, mode, drag.handle, drag.at, transformed) {
                    self.run_gesture(ctx, command);
                }
            }
        }
    }
    fn apply_dynamic_zoom(&mut self, id: ClipId, start: f32, end: f32, duration: u64) {
        if duration < 2 {
            return;
        }
        self.run_all(vec![
            Command::SetKeyframe {
                clip: id,
                param: KeyParam::Zoom,
                at: 0,
                value: Some(start),
                ease: false,
            },
            Command::SetKeyframe {
                clip: id,
                param: KeyParam::Zoom,
                at: duration - 1,
                value: Some(end),
                ease: false,
            },
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_actions_change_overlay_toolbar_video_and_animated_clip() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.load_demo();
        let clip = app
            .project()
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Video)
            .flat_map(|t| &t.clips)
            .next()
            .expect("demo clip")
            .clone();
        let id = clip.id;
        app.select_only(id);
        app.do_act(&ctx, crate::menu::Act::ShowToolbar);
        assert!(!app.extra.workspace_tools.toolbar);
        app.do_act(&ctx, crate::menu::Act::ShowToolbar);
        assert!(app.extra.workspace_tools.toolbar);
        app.do_act(&ctx, crate::menu::Act::ShowCurrentFrame);
        assert!(!app.extra.workspace_tools.current_frame);
        app.do_act(&ctx, crate::menu::Act::ViewerTransformOverlay);
        assert!(app.extra.workspace_tools.overlay);
        assert_eq!(app.page, Page::Edit);
        let mut next = clip.transform;
        next.x = 0.25;
        next.y = -0.1;
        app.run_all(change_transform(
            &clip,
            Mode::Transform,
            Handle::Move,
            0,
            next,
        ));
        assert_eq!(app.project().clip(id).unwrap().1.transform.x, 0.25);
        assert!(app.session.undo());
        assert_eq!(app.project().clip(id).unwrap().1.transform, clip.transform);
        app.apply_dynamic_zoom(id, 1.0, 1.25, clip.duration);
        let current = app.project().clip(id).unwrap().1;
        assert_eq!(current.value_at(KeyParam::Zoom, current.start), 1.0);
        assert_eq!(current.value_at(KeyParam::Zoom, current.end() - 1), 1.25);
        assert!(app.session.undo());
        assert!(app
            .project()
            .clip(id)
            .unwrap()
            .1
            .keys(KeyParam::Zoom)
            .is_none());
        #[cfg(not(target_arch = "wasm32"))]
        {
            app.do_act(&ctx, crate::menu::Act::DualScreen);
            assert!(app.extra.workspace_tools.dual_screen);
            app.do_act(&ctx, crate::menu::Act::VideoCleanFeed);
            assert!(app.extra.workspace_tools.clean_feed);
        }
        app.do_act(&ctx, crate::menu::Act::Tutorials);
        assert!(app.extra.workspace_tools.tutorials);
    }

    #[test]
    fn transform_overlay_updates_the_actual_picture_and_crop() {
        let rect = Rect::from_min_size(pos2(0., 0.), vec2(200., 100.));
        let d = Drag {
            clip: ClipId(1),
            handle: Handle::Move,
            origin: pos2(100., 50.),
            start: Transform::default(),
            at: 0,
        };
        let t = dragged_transform(d, pos2(150., 70.), rect);
        assert!((t.x - 0.25).abs() < 0.001);
        assert!((t.y - 0.2).abs() < 0.001);
        let d = Drag {
            handle: Handle::Left,
            ..d
        };
        let t = dragged_transform(d, pos2(140., 50.), rect);
        assert!((t.crop_left - 0.2).abs() < 0.001);
        let w = WorkspaceTools::default();
        assert!(w.current_frame && w.toolbar && !w.clean_feed);
    }
}


#[cfg(all(test,not(target_arch="wasm32")))]
#[test]
fn mcp_setup_generates_real_config_and_opens_from_help_action(){
    let ctx=Context::default();
    let mut app=StudioApp::new(&ctx);
    app.do_act(&ctx,crate::menu::Act::McpSetup);
    assert!(app.extra.workspace_tools.mcp_setup);
    let executable=std::env::current_exe().unwrap();
    let workspace=std::env::temp_dir();
    let config=mcp_config(&executable,&workspace).unwrap();
    let value:serde_json::Value=serde_json::from_str(&config).unwrap();
    assert_eq!(value["mcpServers"]["picasso"]["command"],executable.to_str().unwrap());
    assert_eq!(value["mcpServers"]["picasso"]["args"],serde_json::json!(["mcp","--workspace",workspace]));
    assert!(mcp_config(std::path::Path::new("missing"),&workspace).is_none());
    app.extra.workspace_tools.mcp_executable=Some(executable);
    app.extra.workspace_tools.mcp_workspace=Some(workspace);
    let mut out=ctx.run_ui(Default::default(),|ui|app.mcp_setup_window(ui.ctx()));
    out.textures_delta.clear();
}


#[cfg(all(test,not(target_arch="wasm32")))]
#[test]
fn mcp_setup_fits_720p_with_long_paths_and_reachable_buttons(){
    use egui::{vec2,Pos2,RawInput,Rect,Shape};
    fn text_position(shape:&Shape,label:&str)->Option<Pos2>{
        match shape {
            Shape::Text(t) if t.galley.job.text==label=>Some(t.pos+t.galley.size()/2.0),
            Shape::Vec(shapes)=>shapes.iter().find_map(|s|text_position(s,label)),
            _=>None,
        }
    }
    let ctx=Context::default();
    let mut app=StudioApp::new(&ctx);
    let executable=std::env::current_exe().unwrap();
    let root=std::env::temp_dir().join(format!("picasso-mcp-layout-{}",std::process::id()));
    let workspace=root.join("workspace".repeat(20)).join("project".repeat(20));
    std::fs::create_dir_all(&workspace).unwrap();
    app.set_mcp_shot_paths(executable,workspace);
    app.session.mark_saved();
    let screen=Rect::from_min_size(Pos2::ZERO,vec2(1280.0,720.0));
    let mut visible=[false;2];
    let mut window=Rect::ZERO;
    for frame in 0..24{
        let events=if frame==5 || frame==12 {
            vec![egui::Event::PointerMoved(window.center()),
                egui::Event::MouseWheel{unit:egui::MouseWheelUnit::Point,delta:vec2(0.,-380.),
                    phase:egui::TouchPhase::Move,modifiers:egui::Modifiers::NONE}]
        } else {Vec::new()};
        let mut output=ctx.run_ui(RawInput{screen_rect:Some(screen),time:Some(frame as f64/60.0),events,..Default::default()},|ui|app.mcp_setup_window(ui.ctx()));
        for (i,label) in ["Copy MCP configuration","Review edit request…"].iter().enumerate(){
            visible[i]|=output.shapes.iter().any(|s|{
                text_position(&s.shape,label).is_some_and(|pos|s.clip_rect.contains(pos)&&screen.contains(pos))
            });
        }
        output.textures_delta.clear();
        window=ctx.memory(|m|m.area_rect(egui::Id::new("mcp_setup_window"))).unwrap();
    }
    let _=std::fs::remove_dir_all(root);
    assert!(window.width()<700.0 && window.height()<700.0,"dialog {window:?}");
    assert!(screen.contains_rect(window),"dialog outside viewport {window:?}");
    assert_eq!(visible,[true,true],"Copy and Review should be accessible by scrolling at 720p");

}


#[cfg(test)]
#[test]
fn all_eight_workspaces_have_real_beginner_lessons(){
    use crate::menu::Act;
    let ctx=Context::default();
    let mut app=StudioApp::new(&ctx);
    let expected=[Page::Media,Page::Capture,Page::Cut,Page::Edit,Page::Effects,Page::Color,Page::Audio,Page::Deliver];
    assert_eq!(WORKSPACE_LESSONS.len(),expected.len());
    for (lesson,page) in WORKSPACE_LESSONS.iter().zip(expected){
        assert_eq!(lesson.1,page);
        assert!(lesson.2.len()>=3);
        assert!(!crate::menu::act_label(lesson.3).is_empty());
    }
    app.do_act(&ctx,Act::PagePhoto);
    assert_eq!(app.page,Page::Capture);
    app.toggle_tutorials();
    app.extra.workspace_tools.lesson=1;
    let mut output=ctx.run_ui(Default::default(),|ui|app.tutorial_window(ui.ctx()));
    output.textures_delta.clear();
}

#[cfg(test)]
#[test]
fn menu_finder_breadcrumbs_localisation_shortcuts_and_context() {
    use crate::{i18n::Language, menu::Act};
    let results = find_menu_commands("edit undo", Language::English);
    assert!(results.iter().any(|r| r.act == Act::Undo && r.path == "Edit › Undo"));
    assert!(find_menu_commands("anular", Language::Portuguese).iter().any(|r| r.act == Act::Undo));
    assert!(find_menu_commands("Ctrl+Z", Language::English).iter().any(|r| r.act == Act::Undo));
    assert!(find_menu_commands("never-exists-838634", Language::English).is_empty());
    let ctx=Context::default(); let mut app=StudioApp::new(&ctx);
    assert!(!app.act_enabled(Act::Undo));
    app.run(Command::AddTrack { kind: TrackKind::Audio });
    assert!(app.act_enabled(Act::Undo));
    app.toggle_tutorials();
    app.extra.workspace_tools.command_query = "edit undo".into();
    // Real GUI click, not a direct call to the command.
    let screen = Rect::from_min_size(egui::Pos2::ZERO,vec2(1280.0,720.0));
    let mut point=None;
    fn position(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape { egui::Shape::Text(t) if t.galley.job.text==label=>Some(t.pos+t.galley.size()/2.0),
            egui::Shape::Vec(v)=>v.iter().find_map(|s|position(s,label)), _=>None }
    }
    let expected=find_menu_commands("edit undo",crate::i18n::current()).into_iter().find(|r|r.act==Act::Undo).unwrap().path;
    for frame in 0..15 {
        let events=if let Some(pos)=point { match frame { 7=>vec![egui::Event::PointerMoved(pos)],
            8|9=>vec![egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed:frame==8,modifiers:egui::Modifiers::NONE}], _=>vec![] } } else { vec![] };
        let mut output=ctx.run_ui(egui::RawInput{screen_rect:Some(screen),time:Some(frame as f64/60.0),events,..Default::default()},|ui|app.tutorial_window(ui.ctx()));
        if frame<7 { point=output.shapes.iter().find_map(|s|position(&s.shape,&expected).filter(|p|s.clip_rect.contains(*p))); }
        output.textures_delta.clear();
    }
    assert!(point.is_some(),"actual command row not visible");
    assert!(!app.extra.workspace_tools.tutorials, "click should close finder");
    assert!(!app.act_enabled(Act::Undo), "click must undo the added track");
    assert!(app.act_enabled(Act::Redo));
}

#[cfg(all(test,target_os="linux"))]
#[test]
fn mcp_speech_config_only_contains_explicit_selected_paths() {
    let root=std::env::temp_dir().join(format!("picasso-mcp-speech-config-{}",std::process::id()));
    let model=root.join("model"); let bin=root.join("venv/bin");
    std::fs::create_dir_all(&model).unwrap(); std::fs::create_dir_all(&bin).unwrap();
    let python=bin.join("python"); std::fs::write(&python,b"config-path-fixture").unwrap();
    for name in ["config.json","model.bin","tokenizer.json","preprocessor_config.json","vocabulary.json"] {std::fs::write(model.join(name),b"fixture").unwrap();}
    let bridge=std::env::current_exe().unwrap();let base=mcp_config(&bridge,&root).unwrap();
    let raw:serde_json::Value=serde_json::from_str(&base).unwrap(); assert!(raw["mcpServers"]["picasso"].get("env").is_none());
    let configured=mcp_config_with_speech(base.clone(),&python,&model).unwrap();
    let config:serde_json::Value=serde_json::from_str(&configured).unwrap();
    assert_eq!(config["mcpServers"]["picasso"]["env"]["PICASSO_MCP_ASR_PYTHON"],python.to_str().unwrap());
    assert_eq!(config["mcpServers"]["picasso"]["env"]["PICASSO_MCP_ASR_MODEL"],model.to_str().unwrap());
    assert!(mcp_config_with_speech(base,&root.join("arbitrary"),&model).is_none());
    std::fs::remove_dir_all(root).unwrap();
}
