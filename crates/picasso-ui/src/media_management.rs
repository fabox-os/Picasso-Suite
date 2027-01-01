//! File > Media Management: what is done to a project's files as a whole.
//!
//! - Relink Missing Media: find the files that moved; the search itself is in
//!   [`crate::relink`].
//! - Archive Project: copy the files the timelines use into a folder, and write a copy of the
//!   project there that points at them, so that folder can be moved, handed over or backed up
//!   as one thing. The project being edited is not touched: the archive is a copy.
//! - Optimised Media: make small copies of the video files that decode quickly, for smooth
//!   editing; the copies themselves are in [`crate::proxy`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use egui::Context;
use picasso_core::{Command, MediaId, MediaSource};

use crate::app::StudioApp;
use crate::platform::{self, Incoming};

#[cfg(not(target_arch = "wasm32"))]
mod portable;

/// A project about to be archived: where the copy goes and what to copy.
pub(crate) struct Archive {
    /// The folder the project copy goes into (`<chosen>/<project>`).
    pub root: PathBuf,
    /// The project file inside it.
    pub project_file: PathBuf,
    /// The folder the media goes into.
    pub media_dir: PathBuf,
    /// The bytes of the project copy, pointing at the copied files.
    pub project: Vec<u8>,
    /// Each file to copy, from where it is to where the copy goes.
    pub copies: Vec<(PathBuf, PathBuf)>,
    /// Media whose file is not here: not copied, and the copy still points at the old path.
    pub missing: Vec<String>,
    pub media_names: std::collections::BTreeMap<u64, String>,
}

impl Archive {
    /// Copies the files and writes the project, saying how far it is. Returns how many files
    /// were copied and what could not be. Run on a background thread.
    #[cfg(not(target_arch = "wasm32"))]
    fn write(&self, inbox: &platform::Inbox, ctx: &Context) -> (usize, Vec<String>) {
        let mut copied = 0;
        let mut failed = Vec::new();
        // Reserve a new archive, never overwrite a previous backup (including symlinks).
        let prepared = self
            .root
            .parent()
            .ok_or_else(|| std::io::Error::other("archive has no parent"))
            .and_then(std::fs::create_dir_all)
            .and_then(|()| std::fs::create_dir(&self.root))
            .and_then(|()| std::fs::create_dir(&self.media_dir));
        if let Err(e) = prepared {
            return (0, vec![format!("{}: {e}", self.root.display())]);
        }
        let total = self.copies.len();
        for (i, (src, dest)) in self.copies.iter().enumerate() {
            let result = portable::regular_open(src)
                .map_err(std::io::Error::other)
                .and_then(|mut source| {
                    let mut target = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(dest)?;
                    match std::io::copy(&mut source, &mut target) {
                        Ok(_) => Ok(()),
                        Err(e) => {
                            drop(target);
                            let _ = std::fs::remove_file(dest);
                            Err(e)
                        }
                    }
                });
            match result {
                Ok(()) => copied += 1,
                Err(e) => failed.push(format!("{}: {e}", src.display())),
            }
            // Every few files, so a large archive says it is still working.
            if i % 8 == 0 || i + 1 == total {
                inbox.push(ctx, Incoming::ArchiveProgress { done: i + 1, total });
            }
        }
        let write_new = |path: &Path, bytes: &[u8]| -> std::io::Result<()> {
            use std::io::Write;
            std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path)?
                .write_all(bytes)
        };
        if let Err(e) = write_new(&self.project_file, &self.project) {
            failed.push(format!("{}: {e}", self.project_file.display()));
        }
        // The manifest carries only relative basenames and media IDs, not machine-specific paths.
        #[cfg(not(target_arch = "wasm32"))]
        match serde_json::to_vec(&self.media_names) {
            Ok(bytes) => {
                if let Err(e) = write_new(&self.root.join("archive-media.json"), &bytes) {
                    failed.push(format!("Archive manifest: {e}"));
                }
            }
            Err(e) => failed.push(format!("Archive manifest: {e}")),
        }
        (copied, failed)
    }
}

impl StudioApp {
    /// File > Media Management opens the window.
    pub(crate) fn show_media_management(&mut self) {
        self.extra.media_management = true;
        // Copies whose file changed or went are of no use to anyone: they go when the window
        // that manages them opens.
        if self.proxies.prune() > 0 {
            self.proxies.save();
            self.refresh_proxies();
        }
    }

    /// The Media Management window: relink, archive, and optimised media.
    pub(crate) fn media_management_window(&mut self, ctx: &Context) {
        if !self.extra.media_management {
            return;
        }
        let mut open = true;
        egui::Window::new("Media Management")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(470.0)
            .show(ctx, |ui| {
                #[cfg(target_arch = "wasm32")]
                ui.label("Relinking paths, project archives and optimised media require the desktop app. The browser does not have direct access to local folders.");
                #[cfg(not(target_arch = "wasm32"))]
                {
                let missing = self.missing_media();
                ui.heading("Relink Missing Media");
                if missing.is_empty() {
                    ui.label("Every media file is where the project says it is.");
                } else {
                    ui.label(format!(
                        "{} media file(s) are not where the project says they are.",
                        missing.len()
                    ));
                }
                if ui
                    .add_enabled(
                        !missing.is_empty(),
                        egui::Button::new("Relink Missing Media..."),
                    )
                    .clicked()
                {
                    self.relink_missing(ui.ctx());
                }
                ui.separator();
                ui.heading("Archive Project");
                ui.label(
                    "Copies the files the timelines use into a folder, and writes a copy of the \
                     project there that points at them. The project you are editing is not \
                     changed.",
                );
                if ui.button("Archive Project...").clicked() {
                    self.archive_project(ui.ctx());
                }
                ui.add_space(5.0);
                ui.label("Single-file portable archive (.picarchive): includes the entire media pool, project and metadata.");
                if let Some(source)=self.managed_archive.as_ref() {
                    let name=Path::new(source).file_name().and_then(|n|n.to_str()).unwrap_or("archive");
                    ui.label(format!("Editing workspace extracted from {name}"));
                    ui.small("Save Project saves the extracted project. Save a new archive version to keep changes portable; the original archive and its media are never overwritten.");
                }
                ui.horizontal(|ui| {
                    let save_label=if self.managed_archive.is_some(){"Save New Archive Version..."}else{"Save Single-file Archive..."};
                    if ui.button(save_label).clicked() { self.zip_archive_dialog(ui.ctx()); }
                    if ui.button("Restore Single-file Archive...").clicked() { self.restore_zip_archive_dialog(ui.ctx()); }
                });
                ui.separator();
                self.optimised_media_section(ui);
                }
                if on_wayland() {
                    ui.separator();
                    ui.heading("Drag and Drop");
                    ui.label(
                        "On Wayland, files dragged from the file manager may not arrive at all, with no \
                         message, above all in large batches: the window gets no word of a drop \
                         that failed on the way. If nothing appears in the Media Pool, use \
                         File > Import, or start a session on Xorg.",
                    );
                }
            });
        if !open {
            self.extra.media_management = false;
        }
    }

    /// The window's Optimised Media part: which files have a copy, and the buttons for them.
    fn optimised_media_section(&mut self, ui: &mut egui::Ui) {
        ui.heading("Optimised Media");
        ui.label(
            "Small copies of the video files of the media pool that decode quickly, so the \
             timeline and the viewer keep up. They are kept in the data folder and shared by \
             every project; exports read the originals unless the Deliver page says otherwise.",
        );
        let mut use_them = self.use_optimised;
        if ui
            .checkbox(&mut use_them, "Use optimised media")
            .on_hover_text("The viewer plays the copies when there are any")
            .changed()
        {
            self.set_optimised(use_them);
        }

        let videos = self.pool_videos();
        if videos.is_empty() {
            ui.label("The media pool has no video files.");
            return;
        }
        let mut rows: Vec<(String, String, String)> = Vec::new();
        for path in &videos {
            let state = if let Some(done) = self.proxy_jobs.fraction(path) {
                format!("Optimising... {:.0}%", done * 100.0)
            } else if self.proxy_jobs.holds(path) {
                "Waiting".to_string()
            } else if self.proxies.path_for(path).is_some() {
                "Optimised".to_string()
            } else if self.proxy_jobs.is_unsuitable(path) {
                "Read as it is".to_string()
            } else {
                "Not optimised".to_string()
            };
            rows.push((crate::proxy::name_of(path), state, path.clone()));
        }
        egui::ScrollArea::vertical()
            .max_height(140.0)
            .show(ui, |ui| {
                for (name, state, path) in &rows {
                    ui.horizontal(|ui| {
                        ui.label(name).on_hover_text(path);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(state).color(if state == "Optimised" {
                                crate::theme::TEXT_DIM
                            } else {
                                crate::theme::TEXT
                            }));
                        });
                    });
                }
            });

        let waiting = self.optimise_wanted().len();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(waiting > 0, egui::Button::new("Optimise All"))
                .on_hover_text("Makes a copy of every video in the media pool")
                .clicked()
            {
                self.optimise_media();
            }
            if ui
                .add_enabled(self.proxy_jobs.busy(), egui::Button::new("Cancel"))
                .on_hover_text("Stops making copies; the ones already made are kept")
                .clicked()
            {
                self.cancel_proxies();
            }
            let made = rows.iter().any(|(_, state, _)| state == "Optimised");
            if ui
                .add_enabled(made, egui::Button::new("Delete Copies"))
                .on_hover_text("Deletes the copies of this project's video files")
                .clicked()
            {
                self.forget_proxies();
            }
            if ui
                .add_enabled(
                    !self.proxies.copies().is_empty(),
                    egui::Button::new("Delete All"),
                )
                .on_hover_text("Deletes every optimised copy, for every project")
                .clicked()
            {
                self.delete_all_copies();
            }
        });
        if let Some(folder) = self.proxies.folder() {
            ui.label(
                egui::RichText::new(format!("Kept in {}", folder.display()))
                    .color(crate::theme::TEXT_DIM)
                    .size(12.0),
            );
        }
    }

    /// Asks for the folder the archive goes into.
    pub(crate) fn archive_project(&mut self, ctx: &Context) {
        if self.project().media_used().is_empty() {
            self.info("Nothing on the timelines uses a file yet");
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            self.fail("archiving needs the desktop app");
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.info("Choose the folder the archive goes into");
            platform::pick_archive_folder(self.inbox.clone(), ctx.clone());
        }
    }

    /// The folder was chosen: copies the files and writes the project there, in the background.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_archive(&mut self, folder: String) {
        let archive = match self.archive_plan(Path::new(&folder)) {
            Ok(archive) => archive,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let shown = archive.root.display().to_string();
        let missing = archive.missing.clone();
        self.info(format!(
            "Archiving {} file(s) to {shown}...",
            archive.copies.len()
        ));
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let (copied, failed) = archive.write(&inbox, &ctx);
            inbox.push(
                &ctx,
                Incoming::Archived {
                    folder: shown,
                    copied,
                    missing,
                    failed,
                },
            );
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn zip_archive_dialog(&mut self, ctx: &Context) {
        let suggested = if let Some(source) = self.managed_archive.as_deref() {
            let stem = Path::new(source)
                .file_stem()
                .and_then(|p| p.to_str())
                .unwrap_or(&self.project().name);
            format!("{}-edited.picarchive", crate::autosave::slug(stem))
        } else {
            format!("{}.picarchive", crate::autosave::slug(&self.project().name))
        };
        platform::pick_archive_zip(self.inbox.clone(), ctx.clone(), self.epoch, suggested);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_zip_archive(&mut self, path: String) {
        // A managed archive version always gets a different name, even if its original file was
        // moved or removed while editing. An existing alias is also refused by the writer.
        if self
            .managed_archive
            .as_deref()
            .is_some_and(|source| portable::same_location(Path::new(source), Path::new(&path)))
        {
            self.fail("Save the edited archive under a new file name; the original is retained");
            return;
        }
        let plan = match portable::ZipPlan::from_app(self) {
            Ok(plan) => plan,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let missing = plan.missing.clone();
        self.info(format!("Archiving {} file(s) to {path}...", plan.count()));
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let result = plan.write(Path::new(&path), &inbox, &ctx);
            let (copied, failed) = match result {
                Ok(n) => (n, Vec::new()),
                Err(e) => (0, vec![e]),
            };
            // Show the actual failure instead of a generic copy count.
            if let Some(e) = failed.first() {
                inbox.push(&ctx, Incoming::Error(format!("Archive failed: {e}")));
            } else {
                inbox.push(
                    &ctx,
                    Incoming::Archived {
                        folder: path,
                        copied,
                        missing,
                        failed,
                    },
                );
            }
        });
    }

    /// The archive file was opened (File > Open or drag/drop). Choose storage for its real
    /// editable workspace rather than loading compressed media into memory or mutating the ZIP.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_zip_archive(&mut self, archive: String, epoch: u64) {
        if self.epoch != epoch || self.session.is_dirty() {
            self.fail("Save the current project before opening an archive");
            return;
        }
        platform::pick_open_archive_workspace(self.inbox.clone(), self.ctx.clone(), archive, epoch);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_managed_archive(&mut self, archive: String, folder: String, epoch: u64) {
        if self.epoch != epoch || self.session.is_dirty() {
            self.fail("Archive open cancelled: the project changed");
            return;
        }
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        self.info("Opening a new editable archive workspace...");
        std::thread::spawn(move || {
            let result = portable::restore(Path::new(&archive), Path::new(&folder), &inbox, &ctx);
            inbox.push(
                &ctx,
                Incoming::ManagedArchiveRestored {
                    result,
                    source: archive,
                    epoch,
                },
            );
        });
    }

    /// Use the real extracted project as the save/autosave destination; keep the original archive
    /// immutable. If the editor changed while extracting, leave the workspace on disk for recovery.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn finish_managed_archive(
        &mut self,
        result: Result<RestoredArchive, String>,
        source: String,
        epoch: u64,
    ) {
        let archive = match result {
            Ok(a) => a,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let path = archive.project_path.to_string_lossy().into_owned();
        if self.epoch != epoch || self.session.is_dirty() {
            self.info(format!(
                "Archive open cancelled: the project changed. Extracted workspace is kept at {path}"
            ));
            return;
        }
        let text = match archive.project.to_json() {
            Ok(t) => t,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        self.replace_session(archive.project, Some(path));
        self.saved_text = Some(text);
        self.media_facts = archive
            .facts
            .into_iter()
            .map(|f| (MediaId(f.media), f))
            .collect();
        self.managed_archive = Some(source);
        self.reload_media();
        self.manager.open = false;
        self.remember_project();
        self.info(format!("Opened editable archive workspace: {} media relinked, {} offline. Save a new archive version to package changes; original retained.",archive.relinked,archive.missing));
    }

    pub(crate) fn restore_zip_archive_dialog(&mut self, ctx: &Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.session.is_dirty() {
                self.fail("Save the current project before restoring an archive");
                return;
            }
            platform::pick_restore_zip_archive(self.inbox.clone(), ctx.clone(), self.epoch);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = ctx;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn restore_zip_archive(&mut self, archive: String, folder: String) {
        if self.session.is_dirty() {
            self.fail("Save the current project before restoring an archive");
            return;
        }
        let (inbox, ctx, epoch) = (self.inbox.clone(), self.ctx.clone(), self.epoch);
        self.info("Validating and extracting the archive...");
        std::thread::spawn(move || {
            let result = portable::restore(Path::new(&archive), Path::new(&folder), &inbox, &ctx);
            inbox.push(&ctx, Incoming::ArchiveRestored { result, epoch });
        });
    }

    pub(crate) fn restore_archive_dialog(&mut self, ctx: &Context) {
        #[cfg(not(target_arch = "wasm32"))]
        platform::pick_restore_archive(self.inbox.clone(), ctx.clone());
        #[cfg(target_arch = "wasm32")]
        let _ = ctx;
    }

    pub(crate) fn restore_archive(&mut self, folder: String) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Do not discard an edited project without requiring a save first.
            if self.session.is_dirty() {
                self.fail("Save the current project before restoring an archive");
                return;
            }
            let (inbox, ctx, epoch) = (self.inbox.clone(), self.ctx.clone(), self.epoch);
            self.info("Reading archive...");
            std::thread::spawn(move || {
                let result = read_archive(Path::new(&folder));
                inbox.push(&ctx, Incoming::ArchiveRestored { result, epoch });
            });
        }
        #[cfg(target_arch = "wasm32")]
        let _ = folder;
    }

    pub(crate) fn finish_restore_archive(
        &mut self,
        result: Result<RestoredArchive, String>,
        epoch: u64,
    ) {
        if self.epoch != epoch || self.session.is_dirty() {
            self.info("Archive restore cancelled: the current project changed");
            return;
        }
        match result {
            Ok(archive) => {
                self.replace_session(archive.project, None);
                self.media_facts = archive
                    .facts
                    .into_iter()
                    .map(|f| (MediaId(f.media), f))
                    .collect();
                let _ = self.reload_media();
                self.manager.open = false;
                self.session.mark_dirty();
                self.info(format!("Archive restored as an unsaved project; {} media relinked, {} missing. Save a new project to keep it.", archive.relinked, archive.missing));
            }
            Err(e) => self.fail(e),
        }
    }

    /// Says how the archive went.
    pub(crate) fn finish_archive(
        &mut self,
        folder: String,
        copied: usize,
        missing: Vec<String>,
        failed: Vec<String>,
    ) {
        let mut note = format!("Archived {copied} file(s) to {folder}");
        if !missing.is_empty() {
            note.push_str(&format!(
                "; {} file(s) were not found and were not copied",
                missing.len()
            ));
        }
        if !failed.is_empty() {
            note.push_str(&format!("; {} could not be copied", failed.len()));
            self.fail(note);
        } else {
            self.info(note);
        }
    }

    /// The plan for archiving the project into `folder`: a copy with the used files beside it.
    #[cfg(not(target_arch = "wasm32"))]
    fn archive_plan(&self, folder: &Path) -> Result<Archive, String> {
        let name = crate::autosave::slug(&self.project().name);
        let root = folder.join(&name);
        let media_dir = root.join("media");
        let project_file = root.join(format!("{name}.picasso"));
        // A copy of the project, never the project being edited.
        let mut copy = self.project().clone();
        let mut copies = Vec::new();
        let mut missing = Vec::new();
        let mut taken: HashSet<String> = HashSet::new();
        let mut new_paths: HashMap<MediaId, String> = HashMap::new();
        let mut media_names = std::collections::BTreeMap::new();
        for media in archived_media(self.project()) {
            let Some(item) = self.project().media(media) else {
                continue;
            };
            let source = match &item.source {
                MediaSource::Video { path }
                | MediaSource::Audio { path }
                | MediaSource::Image { path } => path,
                // A title, a solid or a compound clip has no file to copy.
                _ => continue,
            };
            if (picasso_decode::refuse_path(source).is_none()
                && std::fs::symlink_metadata(source).is_ok_and(|m| m.file_type().is_file())
                && picasso_decode::is_imf_cpl(Path::new(source)))
                || (matches!(
                    &item.source,
                    MediaSource::Video { .. } | MediaSource::Audio { .. }
                ) && source.to_ascii_lowercase().ends_with(".xml"))
            {
                return Err("IMF composition media needs the complete CPL/ASSETMAP/MXF package. Render a standalone file before archiving; archiving only the CPL would lose its media.".into());
            }
            let src = PathBuf::from(source);
            if picasso_decode::refuse_path(source).is_some()
                || !std::fs::symlink_metadata(&src).is_ok_and(|m| m.file_type().is_file())
            {
                missing.push(item.name.clone());
                continue;
            }
            let file_name = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("media-{}", media.0));
            let unique = unique_name(&file_name, &mut taken);
            let dest = media_dir.join(&unique);
            media_names.insert(media.0, unique);
            let dest_path = dest.to_string_lossy().into_owned();
            Command::RelinkMedia {
                media,
                path: dest_path.clone(),
            }
            .apply(&mut copy)
            .map_err(|e| e.to_string())?;
            new_paths.insert(media, dest_path);
            if src != dest {
                copies.push((src, dest));
            }
        }
        // The folder backup intentionally copies used media only. Uncopied or missing pool
        // entries must not retain an executable path outside the backup, even if opened directly.
        for item in &mut copy.media {
            if !new_paths.contains_key(&item.id) {
                match &mut item.source {
                    MediaSource::Image { path }
                    | MediaSource::Video { path }
                    | MediaSource::Audio { path } => path.clear(),
                    _ => {}
                }
            }
        }
        let text = copy.to_json().map_err(|e| e.to_string())?;
        // What is known of the media, with the paths it now has.
        let mut facts: Vec<_> = self
            .media_facts
            .iter()
            .filter_map(|(media, fact)| {
                let path = new_paths.get(media)?;
                let mut fact = fact.clone();
                fact.path = path.clone();
                Some(fact)
            })
            .collect();
        facts.sort_by_key(|f| f.media);
        let project = crate::projectfile::encode(&text, &facts)?;
        Ok(Archive {
            root,
            project_file,
            media_dir,
            project,
            copies,
            missing,
            media_names,
        })
    }
}

pub(crate) struct RestoredArchive {
    project_path: PathBuf,
    project: picasso_core::Project,
    facts: Vec<crate::projectfile::MediaMetadata>,
    relinked: usize,
    missing: usize,
}

/// Resolve an archive copy moved to a different directory, without guessing matching media
/// outside the archive. Legacy backups match only the archive's own media directory name.
#[cfg(not(target_arch = "wasm32"))]
fn read_archive(folder: &Path) -> Result<RestoredArchive, String> {
    use std::io::Read;
    let read_bounded = |path: &Path, limit: u64| -> Result<Vec<u8>, String> {
        let file = portable::regular_open(path)?;
        if file.metadata().map_err(|e| e.to_string())?.len() > limit {
            return Err("Archive metadata exceeds limit".into());
        }
        let mut bytes = Vec::new();
        file.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > limit {
            return Err("Archive metadata exceeds limit".into());
        }
        Ok(bytes)
    };
    if !std::fs::symlink_metadata(folder).is_ok_and(|m| m.file_type().is_dir()) {
        return Err("Archive folder must be a regular directory, not a symlink".into());
    }
    let root = folder.canonicalize().map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for (n, item) in std::fs::read_dir(&root)
        .map_err(|e| e.to_string())?
        .enumerate()
    {
        if n >= 4096 {
            return Err("Archive folder has too many entries".into());
        }
        let item = item.map_err(|e| e.to_string())?;
        if item.file_type().is_ok_and(|t| t.is_file())
            && item
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("picasso"))
        {
            files.push(item.path());
        }
    }
    if files.len() != 1 {
        return Err("Choose an archive folder containing exactly one .picasso project".into());
    }
    let file = &files[0];
    if std::fs::metadata(file).map_err(|e| e.to_string())?.len() > 256 * 1024 * 1024 {
        return Err("Archive project is too large".into());
    }
    let (text, mut facts) = crate::projectfile::decode(read_bounded(file, 256 * 1024 * 1024)?)?;
    let mut project = picasso_core::Project::from_json(&text).map_err(|e| e.to_string())?;
    let manifest = root.join("archive-media.json");
    let names: Option<std::collections::BTreeMap<u64, String>> = if manifest.exists() {
        let meta = std::fs::symlink_metadata(&manifest).map_err(|e| e.to_string())?;
        if !meta.file_type().is_file() || meta.len() > 4 * 1024 * 1024 {
            return Err("Invalid archive manifest".into());
        }
        Some(portable::read_manifest(&read_bounded(
            &manifest,
            4 * 1024 * 1024,
        )?)?)
    } else {
        None
    };
    let media_dir = root.join("media");
    if !std::fs::symlink_metadata(&media_dir).is_ok_and(|m| m.file_type().is_dir()) {
        return Err("Archive needs a regular media folder".into());
    }
    let expected_stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let mut relinked = 0;
    let mut missing = 0;
    let ids: Vec<_> = project.media.iter().map(|m| m.id).collect();
    let mut resolved = HashSet::new();
    for id in ids {
        let Some(item) = project.media(id) else {
            continue;
        };
        let path = match &item.source {
            MediaSource::Video { path }
            | MediaSource::Audio { path }
            | MediaSource::Image { path } => path,
            _ => continue,
        };
        let name = if let Some(names) = &names {
            names.get(&id.0).cloned()
        } else {
            let parts: Vec<_> = path.rsplit(['/', '\\']).take(3).collect();
            (parts.len() == 3 && parts[1] == "media" && parts[2] == expected_stem)
                .then(|| parts[0].to_owned())
        };
        let Some(name) = name else {
            // No manifest mapping is not permission to probe the old machine. All file
            // references, including unused pool media, are offline until explicit relink.
            if let Some(item) = project.media.iter_mut().find(|m| m.id == id) {
                match &mut item.source {
                    MediaSource::Image { path }
                    | MediaSource::Video { path }
                    | MediaSource::Audio { path } => path.clear(),
                    _ => {}
                }
            }
            missing += 1;
            continue;
        };
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', ':', '\0']) {
            return Err("Invalid archive media name".into());
        }
        if !resolved.insert(name.to_lowercase()) {
            return Err("Duplicate archive media mapping".into());
        }
        let dest = media_dir.join(&name);
        match std::fs::symlink_metadata(&dest) {
            Ok(m) if m.file_type().is_file() => relinked += 1,
            Ok(_) => return Err("Archive media is not a regular file".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing += 1,
            Err(e) => return Err(e.to_string()),
        }
        let dest_text = dest.to_string_lossy().into_owned();
        // Even a missing archived file points into this archive, not back to an old machine.
        Command::RelinkMedia {
            media: id,
            path: dest_text.clone(),
        }
        .apply(&mut project)
        .map_err(|e| e.to_string())?;
        for fact in facts.iter_mut().filter(|f| f.media == id.0) {
            fact.path = dest_text.clone();
        }
    }
    facts.retain(|f| {
        project
            .media(MediaId(f.media))
            .is_some_and(|m| match &m.source {
                MediaSource::Image { path }
                | MediaSource::Video { path }
                | MediaSource::Audio { path } => !path.is_empty() && *path == f.path,
                _ => false,
            })
    });
    project.validate().map_err(|e| e.to_string())?;
    Ok(RestoredArchive {
        project_path: file.clone(),
        project,
        facts,
        relinked,
        missing,
    })
}

// A deliberately narrow CSV interchange: export observed source facts and import editable
// start timecode only. File names never cause a file to be opened or media to be added.
fn csv_cell(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn csv_rows(bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Metadata CSV exceeds 4 MB".into());
    }
    let input = std::str::from_utf8(bytes)
        .map_err(|_| "Metadata must be UTF-8 CSV")?
        .trim_start_matches('\u{feff}');
    let mut chars = input.chars().peekable();
    let (mut rows, mut row, mut field) = (Vec::new(), Vec::new(), String::new());
    let (mut quoted, mut closed) = (false, false);
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                    closed = true;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' if field.is_empty() && !closed => quoted = true,
                ',' | '\r' | '\n' => {
                    row.push(std::mem::take(&mut field));
                    closed = false;
                    if row.len() > 128 {
                        return Err("Metadata CSV has too many columns".into());
                    }
                    if c != ',' {
                        if c == '\r' && chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                        rows.push(std::mem::take(&mut row));
                    }
                    if rows.len() > 10000 {
                        return Err("Metadata CSV has too many rows".into());
                    }
                }
                _ if closed || c == '"' => return Err("Invalid quoted CSV cell".into()),
                _ => field.push(c),
            }
        }
        if field.len() > 32768 {
            return Err("Metadata CSV contains an oversized field".into());
        }
    }
    if quoted {
        return Err("Unterminated quoted CSV cell".into());
    }
    if !row.is_empty() || !field.is_empty() || closed {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

fn source_path(m: &picasso_core::MediaItem) -> Option<&str> {
    match &m.source {
        MediaSource::Video { path } | MediaSource::Audio { path } | MediaSource::Image { path } => {
            Some(path)
        }
        _ => None,
    }
}

fn metadata_export(app: &StudioApp) -> String {
    let mut csv = "File Path,Clip Name,Timeline Start TC,Source Start TC,Width,Height,Video Codec,Audio Codec,Reel,Scene,Take,Camera,Keywords,Description\r\n".to_owned();
    for media in &app.project().media {
        let Some(path) = source_path(media) else {
            continue;
        };
        let mut values = vec![
            path.to_owned(),
            media.name.clone(),
            media.timecode.clone().unwrap_or_default(),
        ];
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(f) = app.media_facts.get(&media.id) {
            values.extend([
                f.timecode.clone().unwrap_or_default(),
                f.width.map(|v| v.to_string()).unwrap_or_default(),
                f.height.map(|v| v.to_string()).unwrap_or_default(),
                f.video_codec.clone().unwrap_or_default(),
                f.audio_codec.clone().unwrap_or_default(),
            ]);
        }
        values.resize(8, String::new());
        let notes = app
            .project()
            .media_notes
            .get(&media.id)
            .cloned()
            .unwrap_or_default();
        let literal = |value: String| {
            // Leading formula characters must open as text in a spreadsheet, not execute.
            if value.starts_with(['=', '+', '-', '@', '\'', '\t', '\r']) {
                format!("'{value}")
            } else {
                value
            }
        };
        values.extend(
            [
                notes.reel,
                notes.scene,
                notes.take,
                notes.camera,
                notes.keywords,
                notes.description,
            ]
            .into_iter()
            .map(literal),
        );
        csv.push_str(
            &values
                .iter()
                .map(|value| csv_cell(value))
                .collect::<Vec<_>>()
                .join(","),
        );
        csv.push_str("\r\n");
    }
    csv
}

fn metadata_commands(app: &StudioApp, bytes: &[u8]) -> Result<(Vec<Command>, usize), String> {
    let rows = csv_rows(bytes)?;
    let header = rows.first().ok_or("Empty metadata CSV")?;
    let heading: Vec<_> = header
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let find = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| heading.iter().position(|v| v == name))
    };
    let path_col = find(&[
        "file path",
        "path",
        "file name",
        "filename",
        "clip name",
        "name",
    ])
    .ok_or("CSV needs a File Path or File Name column")?;
    let timeline = find(&["timeline start tc"]);
    let tc_col =
        timeline.or_else(|| find(&["source start tc", "start tc", "start timecode", "timecode"]));
    let note_cols = [
        find(&["reel", "reel name"]),
        find(&["scene"]),
        find(&["take"]),
        find(&["camera", "camera id"]),
        find(&["keywords", "tags"]),
        find(&["description", "comments", "notes"]),
    ];
    if tc_col.is_none() && note_cols.iter().all(Option::is_none) {
        return Err("CSV needs a Timecode or editorial metadata column".into());
    }
    let mut commands = Vec::new();
    let mut skipped = 0;
    let mut seen = HashSet::new();
    let normalize = |s: &str| s.replace('\\', "/");
    for row in rows.iter().skip(1) {
        let Some(key) = row.get(path_col) else {
            skipped += 1;
            continue;
        };
        let key = normalize(key.trim());
        let tc = tc_col
            .and_then(|col| row.get(col))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());
        if key.is_empty() || (tc.is_none() && note_cols.iter().all(Option::is_none)) {
            skipped += 1;
            continue;
        }
        let mut matches: Vec<_> = app
            .project()
            .media
            .iter()
            .filter(|m| source_path(m).is_some_and(|p| normalize(p) == key))
            .collect();
        if matches.is_empty() && !key.contains('/') {
            matches = app
                .project()
                .media
                .iter()
                .filter(|m| {
                    source_path(m)
                        .is_some_and(|p| p.rsplit(['/', '\\']).next() == Some(key.as_str()))
                        || (source_path(m).is_some() && m.name == key)
                })
                .collect();
        }
        if matches.len() != 1 {
            skipped += 1;
            continue;
        }
        let media = matches[0];
        let project_fps = app.project().fps;
        #[allow(unused_mut)]
        let mut from = project_fps;
        #[cfg(not(target_arch = "wasm32"))]
        if timeline.is_none() {
            if let Some((num, den)) = app.media_facts.get(&media.id).and_then(|f| f.fps) {
                if num > 0 && den > 0 && u64::from(num) <= 120 * u64::from(den) {
                    from = picasso_core::Fps { num, den };
                }
            }
        }
        let value = match tc {
            Some(tc) => match project_fps.retimed_timecode(tc, from) {
                Some(value) => Some(value),
                None => {
                    skipped += 1;
                    continue;
                }
            },
            None => None,
        };
        if !seen.insert(media.id) {
            return Err(format!("Duplicate metadata row for {}", media.name));
        }
        if let Some(value) = value {
            if media.timecode.as_deref() != Some(&value) {
                commands.push(Command::SetMediaTimecode {
                    media: media.id,
                    timecode: Some(value),
                });
            }
        }
        let old = app
            .project()
            .media_notes
            .get(&media.id)
            .cloned()
            .unwrap_or_default();
        let mut notes = old.clone();
        let fields = [
            &mut notes.reel,
            &mut notes.scene,
            &mut notes.take,
            &mut notes.camera,
            &mut notes.keywords,
            &mut notes.description,
        ];
        for (field, col) in fields.into_iter().zip(note_cols) {
            if let Some(value) = col.and_then(|idx| row.get(idx)) {
                let text = value
                    .strip_prefix('\'')
                    .filter(|v| v.starts_with(['=', '+', '-', '@', '\'', '\t', '\r']))
                    .unwrap_or(value);
                *field = text.to_owned();
            }
        }
        let notes = notes.sanitized();
        if notes != old {
            commands.push(Command::SetMediaNotes {
                media: media.id,
                notes,
            });
        }
    }
    Ok((commands, skipped))
}

impl StudioApp {
    pub(crate) fn import_metadata_dialog(&mut self, ctx: &Context) {
        platform::pick_metadata_csv(self.inbox.clone(), ctx.clone(), self.epoch);
    }
    pub(crate) fn export_metadata_dialog(&mut self, ctx: &Context) {
        platform::save_as(
            self.inbox.clone(),
            ctx.clone(),
            "Media metadata.csv".to_owned(),
            ("CSV", vec!["csv"]),
            metadata_export(self).into_bytes(),
            false,
        );
    }
    pub(crate) fn import_metadata_csv(&mut self, bytes: &[u8]) {
        match metadata_commands(self, bytes) {
            Ok((commands, skipped)) => {
                let count = commands.len();
                if count > 0 {
                    if let Err(e) = self.session.dispatch_all(commands) {
                        self.fail(e);
                        return;
                    }
                }
                self.info(format!("Metadata: {count} edit(s) applied; {skipped} missing/ambiguous/invalid row(s) skipped"));
            }
            Err(e) => self.fail(e),
        }
    }
}

/// Whether the desktop is a Wayland one, where large drag and drop batches can lose files on the
/// way through XWayland.
fn on_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Preserve camera choices as well as edited clips: another angle may never have been cut
/// into the timeline yet but is still necessary when the archive is restored.
fn archived_media(project: &picasso_core::Project) -> Vec<MediaId> {
    let mut ids = project.media_used();
    ids.extend(
        project
            .multicams
            .iter()
            .flat_map(|m| m.angles.iter().map(|a| a.media)),
    );
    ids.sort_by_key(|m| m.0);
    ids.dedup();
    ids
}

/// A file name no other file in the archive has, adding `-2`, `-3` before the extension.
fn unique_name(file_name: &str, taken: &mut HashSet<String>) -> String {
    let cleaned: String = file_name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_end_matches(['.', ' ']);
    let cleaned = if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "media"
    } else {
        cleaned
    };
    let stem = cleaned
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    let safe = if reserved {
        format!("_{cleaned}")
    } else {
        cleaned.to_owned()
    };
    if taken.insert(safe.to_lowercase()) {
        return safe;
    }
    let path = Path::new(&safe);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "media".into());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut n = 2;
    loop {
        let candidate = format!("{stem}-{n}{ext}");
        if taken.insert(candidate.to_lowercase()) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("picasso-archive-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    #[ignore = "requires official FFmpeg FATE countdown IMF package; set PICASSO_IMF_CPL"]
    #[cfg(not(target_arch = "wasm32"))]
    fn imf_cpl_enters_media_pool_and_archives_do_not_drop_its_track_assets() {
        let cpl = std::env::var("PICASSO_IMF_CPL").unwrap();
        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        app.open_path_now(&cpl);
        app.settle_imports();
        assert_eq!(app.project().media.len(), 1);
        let media = &app.project().media[0];
        assert!(matches!(&media.source, MediaSource::Video {path} if path == &cpl));
        assert_eq!(media.length, Some(41));
        let dir = scratch("imf-archive");
        assert!(
            portable::ZipPlan::from_app(&app)
                .err()
                .unwrap()
                .contains("IMF")
        );
        app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media: media.id,
            start: 0,
            duration: Some(41),
            with_sound: false,
        });
        assert!(app.archive_plan(&dir).err().unwrap().contains("IMF"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn archiving_in_the_background_writes_the_copy_and_says_so() {
        use picasso_core::Outcome;

        let dir = scratch("background");
        let file = dir.join("clip.mov");
        std::fs::write(&file, b"x").unwrap();

        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        let media = match app.run(Command::AddMedia {
            name: "clip".into(),
            source: MediaSource::Video {
                path: file.to_string_lossy().into_owned(),
            },
            length: Some(10),
            default_duration: 10,
        }) {
            Some(Outcome::Media(id)) => id,
            _ => panic!("the media was not added"),
        };
        app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media,
            start: 0,
            duration: Some(10),
            with_sound: false,
        });

        let out = dir.join("out");
        let name = crate::autosave::slug(&app.project().name);
        let project_file = out.join(&name).join(format!("{name}.picasso"));
        // The folder is chosen, and the copy is written on its own thread.
        app.start_archive(out.to_string_lossy().into_owned());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline {
            app.process_inbox();
            if project_file.is_file() && app.status.text.starts_with("Archived") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(project_file.is_file(), "the project copy was written");
        assert!(
            app.status.text.starts_with("Archived"),
            "and said so: {}",
            app.status.text
        );
        // The copy points at the file beside it.
        let (text, _) = crate::projectfile::decode(std::fs::read(&project_file).unwrap()).unwrap();
        let archived = picasso_core::Project::from_json(&text).unwrap();
        let path = match &archived.media(media).unwrap().source {
            MediaSource::Video { path } => path.clone(),
            other => panic!("the media changed kind: {other:?}"),
        };
        // Compared as paths: where the separators are `\` the text of them differs from `/`.
        assert_eq!(
            PathBuf::from(&path),
            out.join(&name).join("media").join("clip.mov")
        );
        assert!(std::path::Path::new(&path).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn metadata_csv_roundtrip_and_undo_skip_ambiguous_names() {
        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        let mut ids = Vec::new();
        for path in [
            "/first/clip, \"quoted\".mov",
            "/second/same.mov",
            "/third/same.mov",
        ] {
            let id = match app.run(Command::AddMedia {
                name: path.to_owned(),
                source: MediaSource::Video { path: path.into() },
                length: Some(50),
                default_duration: 50,
            }) {
                Some(picasso_core::Outcome::Media(id)) => id,
                _ => panic!("media"),
            };
            ids.push(id);
        }
        let before = app.project().media(ids[0]).unwrap().timecode.clone();
        let csv = format!(
            "File Path,Timeline Start TC\r\n{},01:00:00:10\r\nsame.mov,02:00:00:00\r\n/none.mov,invalid\r\n",
            csv_cell("/first/clip, \"quoted\".mov")
        );
        let (commands, skipped) = metadata_commands(&app, csv.as_bytes()).unwrap();
        assert_eq!((commands.len(), skipped), (1, 2));
        app.import_metadata_csv(csv.as_bytes());
        assert_eq!(
            app.project().media(ids[0]).unwrap().timecode.as_deref(),
            Some("01:00:00:10")
        );
        let exported = metadata_export(&app);
        assert_eq!(
            metadata_commands(&app, exported.as_bytes())
                .unwrap()
                .0
                .len(),
            0
        );
        assert!(app.session.undo());
        assert_eq!(app.project().media(ids[0]).unwrap().timecode, before);
        assert!(csv_rows(b"Path,Timecode\n\"bad,00:00:00:00").is_err());
        assert!(csv_rows(b"Path,Timecode\n\"bad\"more,00:00:00:00").is_err());
    }

    #[test]
    fn editorial_csv_works_without_timecode_and_roundtrips_literal_notes() {
        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        let Some(picasso_core::Outcome::Media(id)) = app.run(Command::AddMedia {
            name: "A001".into(),
            source: MediaSource::Video {
                path: "/reel/A001.mov".into(),
            },
            length: Some(24),
            default_duration: 24,
        }) else {
            panic!("media")
        };
        app.import_metadata_csv(b"File Path,Reel,Scene,Take,Camera,Keywords,Description\n/reel/A001.mov,R01,S02,3,B,day,=literal\n");
        let notes = app.project().media_notes.get(&id).unwrap();
        assert_eq!(
            (&notes.reel[..], &notes.scene[..], &notes.description[..]),
            ("R01", "S02", "=literal")
        );
        let exported = metadata_export(&app);
        assert!(exported.contains("'=literal"));
        assert!(
            metadata_commands(&app, exported.as_bytes())
                .unwrap()
                .0
                .is_empty()
        );
        assert!(app.session.undo());
        assert!(!app.project().media_notes.contains_key(&id));
    }

    #[test]
    fn a_name_taken_by_another_file_gets_a_number() {
        let mut taken = HashSet::new();
        assert_eq!(unique_name("A001.mov", &mut taken), "A001.mov");
        assert_eq!(unique_name("a001.MOV", &mut taken), "a001-2.MOV");
        assert_eq!(unique_name("A001.mov", &mut taken), "A001-3.mov");
        assert_eq!(unique_name("still.png", &mut taken), "still.png");
        assert_eq!(unique_name("CON.mov", &mut taken), "_CON.mov");
        assert_eq!(unique_name("bad:name.mov", &mut taken), "bad_name.mov");
    }

    #[test]
    fn the_archive_is_a_copy_that_points_at_the_copied_files() {
        let dir = scratch("copy");
        let source = dir.join("cards");
        std::fs::create_dir_all(&source).unwrap();
        let video = source.join("A001.mov");
        std::fs::write(&video, b"picture").unwrap();
        let image = source.join("still.png");
        std::fs::write(&image, b"png").unwrap();

        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        let video_id = match app.run(Command::AddMedia {
            name: "A001".into(),
            source: MediaSource::Video {
                path: video.to_string_lossy().into_owned(),
            },
            length: Some(100),
            default_duration: 50,
        }) {
            Some(picasso_core::Outcome::Media(id)) => id,
            _ => panic!("the video was not added"),
        };
        let image_id = match app.run(Command::AddMedia {
            name: "still".into(),
            source: MediaSource::Image {
                path: image.to_string_lossy().into_owned(),
            },
            length: None,
            default_duration: 24,
        }) {
            Some(picasso_core::Outcome::Media(id)) => id,
            _ => panic!("the image was not added"),
        };
        // A clip for each, so both count as used.
        app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media: video_id,
            start: 0,
            duration: Some(50),
            with_sound: false,
        });
        app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media: image_id,
            start: 50,
            duration: Some(24),
            with_sound: false,
        });

        let out = dir.join("archive");
        let plan = app.archive_plan(&out).unwrap();
        let (copied, failed) = plan.write(&app.inbox, &ctx);
        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(copied, 2);
        // The files are there, under the project's folder.
        assert!(plan.root.join("media/A001.mov").is_file());
        assert!(plan.root.join("media/still.png").is_file());
        assert!(plan.project_file.is_file());
        // The project copy points at them.
        let (text, _) =
            crate::projectfile::decode(std::fs::read(&plan.project_file).unwrap()).unwrap();
        let archived = picasso_core::Project::from_json(&text).unwrap();
        for media in [video_id, image_id] {
            let source = match &archived.media(media).unwrap().source {
                MediaSource::Video { path } | MediaSource::Image { path } => path,
                other => panic!("the media changed kind: {other:?}"),
            };
            assert!(
                source.starts_with(&plan.root.to_string_lossy().into_owned()),
                "the copy points into the archive: {source}"
            );
            assert!(Path::new(source).is_file());
        }
        let before = std::fs::read(&plan.project_file).unwrap();
        let (_, duplicate) = plan.write(&app.inbox, &ctx);
        assert!(!duplicate.is_empty());
        assert_eq!(std::fs::read(&plan.project_file).unwrap(), before);
        // Moving and renaming the archive relinks both files using the portable manifest.
        let moved = dir.join("moved archive");
        std::fs::rename(&plan.root, &moved).unwrap();
        let restored = read_archive(&moved).unwrap();
        assert_eq!(restored.relinked, 2);
        assert_eq!(restored.missing, 0);
        assert!(
            matches!(&restored.project.media(video_id).unwrap().source, MediaSource::Video { path } if Path::new(path) == moved.join("media/A001.mov"))
        );
        // The project being edited was not touched.
        let live = app.project().media(video_id).unwrap();
        assert!(matches!(
            &live.source,
            MediaSource::Video { path } if *path == video.to_string_lossy()
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_restore_never_resurrects_unmapped_external_pool_paths() {
        let dir = scratch("foreign-archive");
        let archive = dir.join("archive");
        std::fs::create_dir_all(archive.join("media")).unwrap();
        let outside = dir.join("outside.mov");
        std::fs::write(&outside, b"outside synthetic fixture").unwrap();
        let inside = archive.join("media/inside.mov");
        std::fs::write(&inside, b"inside synthetic fixture").unwrap();
        let mut project = picasso_core::Project::start("Untrusted archive");
        let add = |project: &mut picasso_core::Project, name: &str, path: &Path| {
            let picasso_core::Outcome::Media(id) = (Command::AddMedia {
                name: name.into(),
                source: MediaSource::Video {
                    path: path.to_string_lossy().into_owned(),
                },
                length: Some(10),
                default_duration: 10,
            })
            .apply(project)
            .unwrap() else {
                panic!()
            };
            id
        };
        let known = add(&mut project, "inside", &outside);
        let foreign = add(&mut project, "external unused", &outside);
        let bytes = crate::projectfile::encode(&project.to_json().unwrap(), &[]).unwrap();
        std::fs::write(archive.join("archive.picasso"), bytes).unwrap();
        let manifest = archive.join("archive-media.json");
        std::fs::write(&manifest, format!(r#"{{"{}":"inside.mov"}}"#, known.0)).unwrap();
        let restored = read_archive(&archive).unwrap();
        assert_eq!((restored.relinked, restored.missing), (1, 1));
        assert!(
            matches!(&restored.project.media(known).unwrap().source,MediaSource::Video{path} if path==&inside.to_string_lossy())
        );
        assert!(
            matches!(&restored.project.media(foreign).unwrap().source,MediaSource::Video{path} if path.is_empty())
        );
        std::fs::write(
            &manifest,
            format!(
                r#"{{"{}":"inside.mov","{}":"inside.mov"}}"#,
                known.0, known.0
            ),
        )
        .unwrap();
        assert!(read_archive(&archive).is_err());
        #[cfg(unix)]
        {
            std::fs::write(&manifest, format!(r#"{{"{}":"inside.mov"}}"#, known.0)).unwrap();
            std::fs::remove_file(&inside).unwrap();
            std::os::unix::fs::symlink(&outside, &inside).unwrap();
            assert!(read_archive(&archive).is_err());
        }
        assert_eq!(
            std::fs::read(&outside).unwrap(),
            b"outside synthetic fixture"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_missing_file_is_reported_and_the_rest_is_archived() {
        let dir = scratch("missing");
        let here = dir.join("here.mov");
        std::fs::write(&here, b"x").unwrap();

        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        let good = match app.run(Command::AddMedia {
            name: "here".into(),
            source: MediaSource::Video {
                path: here.to_string_lossy().into_owned(),
            },
            length: Some(10),
            default_duration: 10,
        }) {
            Some(picasso_core::Outcome::Media(id)) => id,
            _ => panic!(),
        };
        let gone = match app.run(Command::AddMedia {
            name: "gone".into(),
            source: MediaSource::Video {
                path: dir.join("gone.mov").to_string_lossy().into_owned(),
            },
            length: Some(10),
            default_duration: 10,
        }) {
            Some(picasso_core::Outcome::Media(id)) => id,
            _ => panic!(),
        };
        app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media: good,
            start: 0,
            duration: Some(10),
            with_sound: false,
        });
        app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media: gone,
            start: 10,
            duration: Some(10),
            with_sound: false,
        });

        let plan = app.archive_plan(&dir.join("archive")).unwrap();
        assert_eq!(plan.missing, vec!["gone".to_string()]);
        assert_eq!(plan.copies.len(), 1, "only the file that is here is copied");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_files_with_the_same_name_are_both_kept() {
        let dir = scratch("same-name");
        let a = dir.join("a");
        let b = dir.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("clip.mov"), b"one").unwrap();
        std::fs::write(b.join("clip.mov"), b"two").unwrap();

        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        let mut ids = Vec::new();
        for (folder, name) in [(a.clone(), "one"), (b.clone(), "two")] {
            let id = match app.run(Command::AddMedia {
                name: name.into(),
                source: MediaSource::Video {
                    path: folder.join("clip.mov").to_string_lossy().into_owned(),
                },
                length: Some(10),
                default_duration: 10,
            }) {
                Some(picasso_core::Outcome::Media(id)) => id,
                _ => panic!(),
            };
            ids.push(id);
        }
        app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media: ids[0],
            start: 0,
            duration: Some(10),
            with_sound: false,
        });
        app.run(Command::AddClip {
            track: app.project().tracks[0].id,
            media: ids[1],
            start: 10,
            duration: Some(10),
            with_sound: false,
        });

        let plan = app.archive_plan(&dir.join("archive")).unwrap();
        assert_eq!(plan.copies.len(), 2);
        let names: Vec<String> = plan
            .copies
            .iter()
            .map(|(_, dest)| dest.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert!(names.contains(&"clip.mov".to_string()));
        assert!(names.contains(&"clip-2.mov".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
