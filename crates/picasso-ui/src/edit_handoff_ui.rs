//! Explicit, user-reviewed local MCP edit exchange. A base snapshot is copied to the workspace;
//! the client writes a new inert edit document, which the desktop user chooses and reviews.
//! No server, listener, remote application, auto-loading, plugin execution or source access.
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

use egui::{Context, RichText};
use picasso_core::edit_handoff::{self, EditHandoff, Review};

use crate::app::StudioApp;

const REVIEW: &str = "mcp_edit_review";
const BASE: &str = "mcp_edit_base";

#[derive(Clone)]
struct StagedReview {
    document: EditHandoff,
    review: Review,
    file: String,
    epoch: u64,
    revision: u64,
}

impl StudioApp {
    fn handoff_ready(&self) -> Result<(), String> {
        if self.session.is_dirty() {
            return Err("Save the current desktop project first. Unsaved changes are never applied or discarded by an MCP request.".into());
        }
        if self.extra.position_lock {
            return Err(
                "Position Lock is on. Turn it off before reviewing an edit request.".into(),
            );
        }
        Ok(())
    }

    /// User intentionally requests this copy; never overwrite any existing base file and never
    /// alter the desktop's project path or saved state.
    fn export_handoff_base(&self, workspace: &Path) -> Result<PathBuf, String> {
        self.handoff_ready()?;
        let root = workspace.canonicalize().map_err(|e| e.to_string())?;
        if !root.is_dir() {
            return Err("Choose an existing MCP workspace folder".into());
        }
        let hash = edit_handoff::fingerprint(self.project()).map_err(|e| e.to_string())?;
        // A bridge reopens this snapshot through the standard project importer. Refuse an
        // incompatible/sanitized base instead of emitting a fingerprint that cannot match later.
        let json = self.project().to_json().map_err(|e| e.to_string())?;
        let reopened = picasso_core::Project::from_json(&json).map_err(|e| e.to_string())?;
        if edit_handoff::fingerprint(&reopened).map_err(|e| e.to_string())? != hash {
            return Err(
                "The project needs to be saved and reopened before making a reviewed edit base."
                    .into(),
            );
        }
        let bytes = self.project_file_bytes(&json)?;
        let stem = format!("picasso-edit-base-{}", &hash[..12]);
        for n in 0..100u32 {
            let name = if n == 0 {
                format!("{stem}.picasso")
            } else {
                format!("{stem}-{n}.picasso")
            };
            let path = root.join(name);
            let mut f = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            };
            if let Err(e) = f.write_all(&bytes).and_then(|_| f.sync_all()) {
                drop(f);
                let _ = std::fs::remove_file(&path);
                return Err(e.to_string());
            }
            return Ok(path);
        }
        Err("Too many existing review bases; choose a different workspace".into())
    }

    pub(crate) fn mcp_export_review_base(&mut self, ctx: &Context, workspace: &Path) {
        match self.export_handoff_base(workspace) {
            Ok(path) => {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new(BASE), path.clone()));
                self.info(format!("Review base exported: {}", path.display()));
            }
            Err(e) => self.fail(e),
        }
    }

    pub(crate) fn mcp_base_display(&self, ctx: &Context, workspace: &Path) -> Option<String> {
        let path = ctx.data(|d| d.get_temp::<PathBuf>(egui::Id::new(BASE)))?;
        let root = workspace.canonicalize().ok()?;
        path.strip_prefix(root)
            .ok()
            .map(|p| p.display().to_string())
    }

    pub(crate) fn mcp_pick_edit_request(&mut self, ctx: &Context, workspace: &Path) {
        if let Err(e) = self.handoff_ready() {
            self.fail(e);
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Choose a reviewed Picasso edit request")
            .set_directory(workspace)
            .add_filter("Picasso edit request", &["json"])
            .pick_file()
        {
            match read_request(workspace, &path).and_then(|bytes| {
                self.stage_handoff(
                    &bytes,
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    ctx,
                )
            }) {
                Ok(()) => {}
                Err(e) => self.fail(e),
            }
        }
    }

    /// Stage a document without touching the actual editing session. Same project fingerprint
    /// and clean revision are checked again if the user later chooses Apply.
    fn stage_handoff(&self, bytes: &[u8], file: String, ctx: &Context) -> Result<(), String> {
        self.handoff_ready()?;
        let document = edit_handoff::parse(bytes).map_err(|e| e.to_string())?;
        let review = edit_handoff::review(self.project(), &document).map_err(|e| e.to_string())?;
        let state = StagedReview {
            document,
            review,
            file,
            epoch: self.epoch,
            revision: self.session.revision(),
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(REVIEW), state));
        Ok(())
    }

    fn handoff_matches(&self, state: &StagedReview) -> Result<(), String> {
        self.handoff_ready()?;
        if state.epoch != self.epoch || state.revision != self.session.revision() {
            return Err("The desktop project changed since this request was reviewed. Review a new request.".into());
        }
        if edit_handoff::fingerprint(self.project()).map_err(|e| e.to_string())?
            != state.document.base_project_hash
        {
            return Err("The base project fingerprint no longer matches.".into());
        }
        Ok(())
    }

    fn apply_handoff(&mut self, state: StagedReview) -> Result<usize, String> {
        self.handoff_matches(&state)?;
        // Re-run the exact allowlist/transaction immediately before commit, not a mutable cached
        // result from the window. Session::dispatch_all is atomic and one Undo step.
        edit_handoff::review(self.project(), &state.document).map_err(|e| e.to_string())?;
        let count = state.document.edits.len();
        self.session
            .dispatch_all(state.document.edits)
            .map_err(|e| e.to_string())?;
        self.playing = false;
        self.extra.dynamic_trim = false;
        self.extra.dynamic_edit = None;
        self.extra.dynamic_preview = false;
        self.clear_selection();
        if self
            .selected_media
            .is_some_and(|media| self.project().media(media).is_none())
        {
            self.selected_media = None;
            self.source.media = None;
            self.source.playing = false;
        }
        self.go_to(self.playhead);
        Ok(count)
    }

    pub(crate) fn mcp_edit_review_window(&mut self, ctx: &Context) {
        let Some(state) = ctx.data(|d| d.get_temp::<StagedReview>(egui::Id::new(REVIEW))) else {
            return;
        };
        let stale = self.handoff_matches(&state).err();
        let mut open = true;
        let mut apply = false;
        let mut reject = false;
        egui::Window::new("Review AI edit request")
            .id(egui::Id::new("mcp_review_window"))
            .open(&mut open).default_width(640.0).resizable(true).collapsible(false)
            .show(ctx,|ui|{
                ui.heading("AI edit review");
                ui.label(format!("Request: {}",state.file));
                ui.weak("Nothing has changed yet. Review the real commands and predicted timeline changes. Applying creates a single Undo step; your saved file remains unchanged until you save.");
                if let Some(error)=&stale {ui.colored_label(egui::Color32::LIGHT_RED,error);}
                let r=&state.review;
                ui.separator();
                egui::Grid::new("mcp_edit_summary").striped(true).num_columns(3).show(ui,|ui|{
                    ui.strong("Scope");ui.strong("Before");ui.strong("After");ui.end_row();
                    ui.label("Active timeline");ui.label(&r.before.timeline);ui.label(&r.after.timeline);ui.end_row();
                    for (label,b,a) in [
                        ("Timeline frames",r.before.duration_frames,r.after.duration_frames),
                        ("Tracks",r.before.tracks as u64,r.after.tracks as u64),
                        ("Clips",r.before.clips as u64,r.after.clips as u64),
                        ("Media",r.before.media as u64,r.after.media as u64),
                        ("Markers",r.before.markers as u64,r.after.markers as u64),
                        ("Timelines",r.before.timelines as u64,r.after.timelines as u64),
                    ] {ui.label(label);ui.monospace(b.to_string());ui.monospace(a.to_string());ui.end_row();}
                });
                ui.label(format!("Across project: {} clips added, {} removed, {} changed",r.added_clips,r.removed_clips,r.changed_clips));
                ui.separator();
                ui.strong(format!("{} commands",state.document.edits.len()));
                egui::ScrollArea::vertical().max_height(280.0).show(ui,|ui|{
                    for (i,(command,outcome)) in state.document.edits.iter().zip(&r.outcomes).enumerate(){
                        ui.push_id(i,|ui|{
                            ui.collapsing(format!("{}. {}  —  {}",i+1,command.label(),r.targets.get(i).map_or("",String::as_str)),|ui|{
                                ui.weak(format!("Result: {outcome:?}"));
                                if let Ok(text)=serde_json::to_string_pretty(command){
                                    ui.label(RichText::new(text).monospace());
                                }
                            });
                        });
                    }
                });
                ui.separator();
                ui.horizontal(|ui|{
                    reject=ui.button("Reject request").clicked();
                    apply=ui.add_enabled(stale.is_none(),egui::Button::new("Apply reviewed edits")).clicked();
                });
            });
        if apply {
            match self.apply_handoff(state) {
                Ok(n) => {
                    self.info(format!(
                        "Applied {n} reviewed edits. Undo restores the previous project."
                    ));
                }
                Err(e) => self.fail(e),
            }
            ctx.data_mut(|d| d.remove::<StagedReview>(egui::Id::new(REVIEW)));
        } else if reject || !open {
            ctx.data_mut(|d| d.remove::<StagedReview>(egui::Id::new(REVIEW)));
        }
    }
}

fn read_request(workspace: &Path, path: &Path) -> Result<Vec<u8>, String> {
    let root = workspace.canonicalize().map_err(|e| e.to_string())?;
    if !root.is_dir() {
        return Err("Choose an existing MCP workspace folder".into());
    }
    if !path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".picasso-edit.json"))
    {
        return Err("Choose a .picasso-edit.json request".into());
    }
    let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() > edit_handoff::MAX_BYTES as u64
    {
        return Err("Choose a regular non-symlink request under 512 KiB".into());
    }
    let canonical = path.canonicalize().map_err(|e| e.to_string())?;
    if !canonical.starts_with(&root) {
        return Err("Request must be inside the explicitly selected MCP workspace".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(canonical)
        .map_err(|e| e.to_string())?
        .take(edit_handoff::MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > edit_handoff::MAX_BYTES {
        return Err("Request exceeds 512 KiB".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::{Command, MediaSource, Outcome};

    #[test]
    fn native_review_stage_preview_apply_undo_and_dirty_guard() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        let Some(Outcome::Media(media)) = app.run(Command::AddMedia {
            name: "Slate".into(),
            source: MediaSource::Solid { rgb: [90, 80, 40] },
            length: None,
            default_duration: 24,
        }) else {
            panic!("media")
        };
        let track = app.project().tracks[0].id;
        let Some(Outcome::Clip(clip)) = app.run(Command::AddClip {
            track,
            media,
            start: 0,
            duration: None,
            with_sound: false,
        }) else {
            panic!("clip")
        };
        let request =
            edit_handoff::encode(app.project(), &[Command::Split { clip, at: 12 }]).unwrap();
        assert!(app
            .stage_handoff(&request, "test.picasso-edit.json".into(), &ctx)
            .is_err());
        app.session.mark_saved();
        app.stage_handoff(&request, "test.picasso-edit.json".into(), &ctx)
            .unwrap();
        assert_eq!(app.project().tracks[0].clips.len(), 1);
        // Actual native review window draws and does not apply anything on opening.
        let mut output = ctx.run_ui(Default::default(), |ui| {
            app.mcp_edit_review_window(ui.ctx())
        });
        output.textures_delta.clear();
        let state = ctx
            .data(|d| d.get_temp::<StagedReview>(egui::Id::new(REVIEW)))
            .unwrap();
        assert_eq!(state.review.after.clips, 2);
        click_apply(&mut app, &ctx);
        assert_eq!(app.project().tracks[0].clips.len(), 2);
        assert!(app.session.is_dirty());
        assert!(app.apply_handoff(state.clone()).is_err());
        assert!(app.session.undo());
        assert_eq!(app.project().tracks[0].clips.len(), 1);
        // Even after the content is reverted, revision changed and previous review is stale.
        app.session.mark_saved();
        assert!(app.apply_handoff(state).is_err());
    }

    /// Find and click the actual enabled Apply button in the rendered native egui window.
    fn click_apply(app: &mut StudioApp, ctx: &Context) {
        use egui::{vec2, Event, Pos2, RawInput, Rect, Shape};
        fn position(shape: &Shape) -> Option<Pos2> {
            match shape {
                Shape::Text(t) if t.galley.job.text == "Apply reviewed edits" => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                Shape::Vec(shapes) => shapes.iter().find_map(position),
                _ => None,
            }
        }
        let mut time = 0.0;
        let mut frame = |app: &mut StudioApp, events: Vec<Event>| {
            time += 0.016;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 900.0))),
                events,
                time: Some(time),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.mcp_edit_review_window(ui.ctx()));
            let pos = out.shapes.iter().find_map(|s| position(&s.shape));
            out.textures_delta.clear();
            pos
        };
        let mut at = None;
        for _ in 0..4 {
            at = frame(app, vec![]).or(at);
        }
        let at = at.expect("native Review window has Apply button");
        frame(
            app,
            vec![
                Event::PointerMoved(at),
                Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        frame(
            app,
            vec![Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
    }

    /// End-to-end optional test with the real local bridge binary built by the release workflow.
    #[test]
    #[ignore = "requires PICASSO_MCP_BRIDGE_BIN pointing at the built native bridge"]
    fn real_bridge_request_is_reviewed_and_applied_by_native_gui() {
        use serde_json::{json, Value};
        use std::{
            io::{BufRead, BufReader, Write},
            process::{Command as Process, Stdio},
        };
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let workspace =
            Temp(std::env::temp_dir().join(format!("picasso-review-gui-{}", std::process::id())));
        std::fs::create_dir(&workspace.0).unwrap();
        let executable = std::env::var_os("PICASSO_MCP_BRIDGE_BIN").expect("built bridge path");
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        let Some(Outcome::Media(media)) = app.run(Command::AddMedia {
            name: "Bridge slate".into(),
            source: MediaSource::Solid { rgb: [20, 40, 120] },
            length: None,
            default_duration: 24,
        }) else {
            panic!("media")
        };
        let track = app.project().tracks[0].id;
        let Some(Outcome::Clip(clip)) = app.run(Command::AddClip {
            track,
            media,
            start: 0,
            duration: None,
            with_sound: false,
        }) else {
            panic!("clip")
        };
        app.session.mark_saved();
        let base = app.export_handoff_base(&workspace.0).unwrap();
        let base_file = base.file_name().unwrap().to_str().unwrap();
        let original = std::fs::read(&base).unwrap();
        let mut child = Process::new(executable)
            .arg("mcp")
            .arg("--workspace")
            .arg(&workspace.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut id = 0u32;
        let mut request = |method: &str, params: Value| -> Value {
            id += 1;
            writeln!(
                input,
                "{}",
                json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
            )
            .unwrap();
            input.flush().unwrap();
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            let result: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(result["id"], id);
            result
        };
        let init = request(
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"review-test","version":"1"}}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        let opened = request(
            "tools/call",
            json!({"name":"open_project","arguments":{"path":base_file}}),
        );
        assert_eq!(opened["result"]["isError"], false, "{opened}");
        let body: Value =
            serde_json::from_str(opened["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let revision = body["revision"].as_u64().unwrap();
        let exported = request(
            "tools/call",
            json!({"name":"export_edit_request","arguments":{"revision":revision,"path":"request.picasso-edit.json","edits":[{"command":"split","clip":clip.0,"at":12}]}}),
        );
        assert_eq!(exported["result"]["isError"], false, "{exported}");
        drop(request);
        drop(input);
        assert!(child.wait().unwrap().success());
        assert_eq!(std::fs::read(&base).unwrap(), original);
        let bytes =
            read_request(&workspace.0, &workspace.0.join("request.picasso-edit.json")).unwrap();
        app.stage_handoff(&bytes, "request.picasso-edit.json".into(), &ctx)
            .unwrap();
        assert_eq!(app.project().tracks[0].clips.len(), 1);
        click_apply(&mut app, &ctx);
        assert_eq!(app.project().tracks[0].clips.len(), 2);
        assert!(app.session.undo());
        assert_eq!(app.project().tracks[0].clips.len(), 1);
        assert_eq!(std::fs::read(&base).unwrap(), original);
    }
}
