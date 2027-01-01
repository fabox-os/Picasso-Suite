//! Desktop asset browser. Libraries link to folders; originals are never copied or modified.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};

use egui::{ColorImage, Context, ScrollArea, TextureHandle, TextureOptions};

use crate::app::StudioApp;
use crate::asset_catalog::{self, Asset, Catalog, Kind};
use crate::platform::{self, ImportedFile, Incoming};

const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const AUDITION_SECONDS: u64 = 15;

enum Preview {
    Picture(picasso_render::Decoded),
    Sound,
    Description(String),
}

enum Action {
    ChooseFolder,
    Import(Asset),
}

#[derive(Default)]
pub(crate) struct AssetLibrary {
    pub open: bool,
    loaded: bool,
    roots: Vec<PathBuf>,
    folder: String,
    catalog: Catalog,
    scan_rx: Option<mpsc::Receiver<Catalog>>,
    query: String,
    category: Option<Kind>,
    filtered: Vec<usize>,
    filter_key: Option<(String, Option<Kind>)>,
    selected: Option<usize>,
    preview_rx: Option<mpsc::Receiver<(PathBuf, Result<Preview, String>)>>,
    preview_wanted: Option<Asset>,
    texture: Option<TextureHandle>,
    description: String,
    audio_ready: bool,
    audio: Option<(Arc<picasso_audio::AudioPool>, picasso_audio::AudioOutput)>,
    audition_end: Option<u64>,
    message: String,
}

fn settings_path() -> Option<PathBuf> {
    crate::project_manager::data_dir().map(|p| p.join("asset-library.json"))
}

/// Bound text/image reads independently of scanning, which never reads file contents.
fn read_small(path: &Path) -> Result<Vec<u8>, String> {
    if let Some(reason) = picasso_decode::refuse_path(&path.to_string_lossy()) {
        return Err(reason);
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > MAX_FILE_BYTES {
        return Err("The file is too large to preview or read as a LUT/image".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("The file grew beyond the read limit".into());
    }
    Ok(bytes)
}

fn preview(asset: &Asset) -> Result<Preview, String> {
    match asset.kind {
        Kind::Lut => {
            let bytes = read_small(&asset.path)?;
            let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
            let lut = picasso_color::Lut::parse_cube(text, &asset.name()).map_err(|e| e.to_string())?;
            // Before/after colour ramps: the lower half has the selected LUT applied.
            let (width, height) = (384, 96);
            let mut rgba = Vec::with_capacity(width * height * 4);
            for y in 0..height {
                for x in 0..width {
                    let t = x as f32 / (width - 1) as f32;
                    let rgb = [t, (t * 2.0).min(1.0), 1.0 - t];
                    let rgb = if y >= height / 2 { lut.apply(rgb) } else { rgb };
                    rgba.extend(rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
                    rgba.push(255);
                }
            }
            Ok(Preview::Picture(picasso_render::Decoded { width: width as u32, height: height as u32, rgba }))
        }
        Kind::Image => picasso_render::Decoded::from_bytes(&read_small(&asset.path)?)
            .map(|image| Preview::Picture(image.fit_within(480, 270)))
            .map_err(|e| e.to_string()),
        Kind::Sound => picasso_decode::audio::probe_audio(&asset.path)
            .map_err(|e| e.to_string())?
            .map(|_| Preview::Sound)
            .ok_or_else(|| "The file has no readable sound".into()),
        Kind::Template => Ok(Preview::Description(
            "Fusion templates are catalogued only. DRFX/.setting rendering is not supported yet; importing a bundle does not make its animations playable.".into(),
        )),
        Kind::Archive => Ok(Preview::Description(
            "ZIP pack: extract it outside Picasso, then add the extracted folder to the library. Archives are not installed or executed.".into(),
        )),
        _ => {
            let info = picasso_decode::probe(&asset.path).map_err(|e| e.to_string())?;
            let reduce = info.width.max(info.height).div_ceil(480).max(1);
            let mut decoder = picasso_decode::VideoDecoder::open(&asset.path).map_err(|e| e.to_string())?;
            let at = info.duration_us.unwrap_or(0).max(0) / 2;
            let frame = decoder.frame_at_reduced(at, reduce).map_err(|e| e.to_string())?;
            Ok(Preview::Picture(picasso_render::Decoded {
                width: frame.width, height: frame.height, rgba: frame.rgba,
            }))
        }
    }
}

impl AssetLibrary {
    pub fn show_sounds(&mut self, ctx: &Context) { self.category = Some(Kind::Sound); self.show(ctx, false); }

    pub fn show(&mut self, ctx: &Context, luts: bool) {
        self.open = true;
        if luts {
            self.category = Some(Kind::Lut);
        }
        if !self.loaded {
            self.loaded = true;
            // A damaged settings file must not cause an unbounded allocation.
            if let Some(bytes) = settings_path().and_then(|p| read_small(&p).ok()) {
                if let Ok(roots) = serde_json::from_slice::<Vec<PathBuf>>(&bytes) {
                    self.roots = roots.into_iter().take(32).collect();
                }
            }
            if !self.roots.is_empty() {
                self.rescan(ctx, false);
            }
        }
        ctx.request_repaint();
    }

    pub fn add_folder(&mut self, path: PathBuf, ctx: &Context) {
        if self.scan_rx.is_some() {
            self.message = "A scan is already running. Add the folder when it finishes.".into();
            return;
        }
        let path = match path.canonicalize() {
            Ok(path) if path.is_dir() => path,
            _ => {
                self.message = "That folder is unavailable.".into();
                return;
            }
        };
        if self.roots.contains(&path) {
            self.message = "That folder is already in the library.".into();
            return;
        }
        if self.roots.len() >= 32 {
            self.message = "The library supports up to 32 root folders.".into();
            return;
        }
        self.roots.push(path);
        self.folder.clear();
        self.rescan(ctx, true);
    }

    fn rescan(&mut self, ctx: &Context, save: bool) {
        self.stop_sound();
        // Old row indices must never refer to a replacement catalogue while a scan finishes.
        self.catalog = Catalog::default();
        self.filtered.clear();
        self.filter_key = None;
        self.selected = None;
        self.texture = None;
        self.preview_wanted = None;
        self.audio_ready = false;
        self.description.clear();
        let roots = self.roots.clone();
        let settings = save.then(settings_path).flatten();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.scan_rx = Some(rx);
        self.message.clear();
        std::thread::spawn(move || {
            let mut catalog = asset_catalog::scan(&roots);
            if let Some(path) = settings {
                let saved = (|| -> Result<(), String> {
                    let bytes = serde_json::to_vec_pretty(&roots).map_err(|e| e.to_string())?;
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    std::fs::write(path, bytes).map_err(|e| e.to_string())
                })();
                if let Err(e) = saved {
                    catalog
                        .warnings
                        .push(format!("Could not remember library folders: {e}"));
                }
            }
            let _ = tx.send(catalog);
            ctx.request_repaint();
        });
    }

    fn select(&mut self, index: usize) {
        if self.selected == Some(index) {
            return;
        }
        self.stop_sound();
        self.selected = Some(index);
        self.texture = None;
        self.audio_ready = false;
        self.description = "Loading preview…".into();
        self.preview_wanted = self.catalog.assets.get(index).cloned();
    }

    fn stop_sound(&mut self) {
        if let Some((_, output)) = &self.audio {
            output.pause();
        }
        self.audition_end = None;
    }

    fn play_sound(&mut self, asset: &Asset, ctx: &Context) {
        if self.audio.is_none() {
            let notify = ctx.clone();
            let pool = Arc::new(picasso_audio::AudioPool::new(move || {
                notify.request_repaint()
            }));
            match picasso_audio::AudioOutput::new(pool.clone()) {
                Ok(output) => self.audio = Some((pool, output)),
                Err(e) => {
                    self.message = e;
                    return;
                }
            }
        }
        if let Some((pool, output)) = &self.audio {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            asset.path.hash(&mut hasher);
            let end = AUDITION_SECONDS * u64::from(picasso_audio::SAMPLE_RATE);
            let plan = picasso_audio::AudioPlan {
                clips: vec![picasso_audio::ClipSound::plain(
                    picasso_core::MediaId(hasher.finish()),
                    &asset.path.to_string_lossy(),
                    0,
                    end,
                    0,
                )],
                tracks: vec![Default::default()],
                ..Default::default()
            };
            pool.prefetch(&plan, 0, AUDITION_SECONDS);
            output.set_plan(plan);
            output.play(0);
            self.audition_end = Some(end);
        }
    }

    fn poll(&mut self, ctx: &Context) {
        if let Some(rx) = &self.scan_rx {
            match rx.try_recv() {
                Ok(catalog) => {
                    self.catalog = catalog;
                    self.scan_rx = None;
                    self.filter_key = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.scan_rx = None;
                    self.message = "The library scan stopped unexpectedly. Try Rescan.".into();
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.preview_rx {
            match rx.try_recv() {
                Ok((path, result)) => {
                    self.preview_rx = None;
                    if self
                        .selected
                        .and_then(|i| self.catalog.assets.get(i))
                        .is_some_and(|a| a.path == path)
                    {
                        self.description.clear();
                        match result {
                            Ok(Preview::Picture(image)) => {
                                let image = ColorImage::from_rgba_unmultiplied(
                                    [image.width as usize, image.height as usize],
                                    &image.rgba,
                                );
                                self.texture = Some(ctx.load_texture(
                                    "asset_preview",
                                    image,
                                    TextureOptions::LINEAR,
                                ));
                            }
                            Ok(Preview::Sound) => self.audio_ready = true,
                            Ok(Preview::Description(text)) | Err(text) => self.description = text,
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.preview_rx = None;
                    self.description = "The preview stopped unexpectedly.".into();
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        // Only one preview worker at a time; rapid selections keep just the latest request.
        if self.preview_rx.is_none() {
            if let Some(asset) = self.preview_wanted.take() {
                let ctx = ctx.clone();
                let (tx, rx) = mpsc::channel();
                self.preview_rx = Some(rx);
                std::thread::spawn(move || {
                    let result = preview(&asset);
                    let _ = tx.send((asset.path, result));
                    ctx.request_repaint();
                });
            }
        }
        if let Some(end) = self.audition_end {
            if self
                .audio
                .as_ref()
                .is_some_and(|(_, output)| output.position() >= end)
            {
                self.stop_sound();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    fn ui(&mut self, ctx: &Context, can_apply_lut: bool) -> Option<Action> {
        self.poll(ctx);
        if !self.open {
            self.stop_sound();
            self.audio = None;
            return None;
        }
        let mut open = self.open;
        let mut action = None;
        egui::Window::new("Asset Library")
            .id(egui::Id::new("asset_library"))
            .open(&mut open)
            .default_size([850.0, 620.0])
            .min_width(320.0)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label(
                    "Link folders of LUTs, sounds, overlays and textures. Originals stay in place.",
                );
                let scanning = self.scan_rx.is_some();
                ui.add_enabled_ui(!scanning, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.folder)
                                .hint_text("Folder path")
                                .desired_width(300.0),
                        );
                        if ui.button("Add folder").clicked() {
                            self.add_folder(PathBuf::from(&self.folder), ctx);
                        }
                        if ui.button("Browse…").clicked() {
                            action = Some(Action::ChooseFolder);
                        }
                        if ui.button("Rescan").clicked() {
                            self.rescan(ctx, false);
                        }
                    });
                    let mut remove = None;
                    for (i, root) in self.roots.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .small_button("Remove")
                                .on_hover_text("Unlink this folder; files stay on disk")
                                .clicked()
                            {
                                remove = Some(i);
                            }
                            ui.label(root.to_string_lossy());
                        });
                    }
                    if let Some(i) = remove {
                        self.roots.remove(i);
                        self.rescan(ctx, true);
                    }
                });
                if scanning {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Scanning folders…");
                    });
                }
                if !self.message.is_empty() {
                    ui.label(&self.message);
                }
                if !self.catalog.warnings.is_empty() {
                    ui.collapsing("Scan warnings", |ui| {
                        for warning in &self.catalog.warnings {
                            ui.label(warning);
                        }
                    });
                }
                if self.catalog.truncated {
                    ui.label(
                        "Scan limit reached. Add smaller folders to see the remaining assets.",
                    );
                }
                ui.separator();
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Search names and folders")
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(
                        &mut self.category,
                        None,
                        format!("All ({})", self.catalog.assets.len()),
                    );
                    for kind in Kind::ALL {
                        let count = self
                            .catalog
                            .assets
                            .iter()
                            .filter(|a| a.kind == kind)
                            .count();
                        if count > 0 {
                            ui.selectable_value(
                                &mut self.category,
                                Some(kind),
                                format!("{} ({count})", kind.label()),
                            );
                        }
                    }
                });
                let key = (self.query.to_lowercase(), self.category);
                if self.filter_key.as_ref() != Some(&key) {
                    self.filtered = self
                        .catalog
                        .assets
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| a.matches(self.category, &key.0))
                        .map(|(i, _)| i)
                        .collect();
                    self.filter_key = Some(key);
                }
                ui.label(format!("{} matching assets", self.filtered.len()));
                let mut selected = None;
                ScrollArea::vertical()
                    .id_salt("asset_list")
                    .max_height(240.0)
                    .show_rows(ui, 24.0, self.filtered.len(), |ui, rows| {
                        for row in rows {
                            let index = self.filtered[row];
                            let asset = &self.catalog.assets[index];
                            let response = ui
                                .add_sized(
                                    [ui.available_width(), 24.0],
                                    egui::Button::selectable(
                                        self.selected == Some(index),
                                        &asset.relative,
                                    )
                                    .wrap_mode(egui::TextWrapMode::Truncate),
                                )
                                .on_hover_text(format!(
                                    "{}\n{}",
                                    asset.kind.label(),
                                    asset.path.display()
                                ));
                            if response.clicked() {
                                selected = Some(index);
                            }
                        }
                    });
                if let Some(index) = selected {
                    self.select(index);
                }
                if let Some(asset) = self
                    .selected
                    .and_then(|i| self.catalog.assets.get(i))
                    .cloned()
                {
                    ui.separator();
                    ui.strong(asset.name());
                    ui.label(format!(
                        "{} · {:.1} MiB",
                        asset.kind.label(),
                        asset.bytes as f64 / (1024.0 * 1024.0)
                    ));
                    if let Some(texture) = &self.texture {
                        ui.add(
                            egui::Image::new(texture)
                                .max_width(ui.available_width().min(480.0))
                                .max_height(270.0),
                        );
                        if asset.kind == Kind::Lut {
                            ui.label("Colour ramp: original above, LUT below.");
                        }
                    }
                    if !self.description.is_empty() {
                        ui.label(&self.description);
                    }
                    if self.audio_ready {
                        ui.horizontal(|ui| {
                            if ui.button("Play sound (15 s max)").clicked() {
                                self.play_sound(&asset, ctx);
                            }
                            if ui.button("Stop").clicked() {
                                self.stop_sound();
                            }
                        });
                    }
                    if asset.kind == Kind::Lut {
                        if ui
                            .add_enabled(can_apply_lut, egui::Button::new("Apply to selected clip"))
                            .clicked()
                        {
                            action = Some(Action::Import(asset));
                        }
                        if !can_apply_lut {
                            ui.label("Select a timeline clip to apply a LUT.");
                        }
                    } else if asset.kind.can_import()
                        && ui.button("Import into Media Pool").clicked()
                    {
                        action = Some(Action::Import(asset));
                    }
                }
            });
        self.open = open;
        if !open {
            self.stop_sound();
            self.audio = None;
        }
        action
    }
}

impl StudioApp {
    pub(crate) fn asset_library_window(&mut self, ctx: &Context) {
        let can_apply = self.target_clip().is_some();
        // Pause the timeline once, when an audition starts, not on every frame after.
        let was_auditioning = self.asset_library.audition_end.is_some();
        let action = self.asset_library.ui(ctx, can_apply);
        if !was_auditioning && self.asset_library.audition_end.is_some() {
            self.playing = false;
        }
        match action {
            Some(Action::ChooseFolder) => {
                platform::pick_asset_folder(self.inbox.clone(), ctx.clone())
            }
            Some(Action::Import(asset)) => {
                // Video/audio stay path-based; images and LUTs are read on a worker.
                let inbox = self.inbox.clone();
                let ctx = ctx.clone();
                let epoch = self.epoch;
                let revision = self.session.revision();
                let target = self.target_clip().map(|id| (id, self.node_for(id)));
                std::thread::spawn(move || {
                    let bytes = if matches!(asset.kind, Kind::Lut | Kind::Image) {
                        read_small(&asset.path)
                    } else {
                        Ok(Vec::new())
                    };
                    match bytes {
                        Ok(bytes) => {
                            let name = asset.name();
                            let item = if asset.kind == Kind::Lut {
                                let Some((clip, node)) = target else { return };
                                let lut = std::str::from_utf8(&bytes)
                                    .map_err(|e| e.to_string())
                                    .and_then(|text| {
                                        picasso_color::Lut::parse_cube(text, &name)
                                            .map_err(|e| e.to_string())
                                    });
                                match lut {
                                    Ok(lut) => Incoming::LibraryLut {
                                        lut,
                                        clip,
                                        node,
                                        epoch,
                                        revision,
                                    },
                                    Err(e) => Incoming::Error(format!("{name}: {e}")),
                                }
                            } else {
                                Incoming::LibraryMedia {
                                    file: ImportedFile {
                                        name,
                                        path: Some(asset.path.to_string_lossy().into_owned()),
                                        bytes,
                                    },
                                    epoch,
                                }
                            };
                            inbox.push(&ctx, item);
                        }
                        Err(e) => {
                            inbox.push(&ctx, Incoming::Error(format!("{}: {e}", asset.name())))
                        }
                    }
                });
            }
            None => {}
        }
    }

    /// Keep a slow read attached to the project, clip and node which requested it.
    pub(crate) fn finish_library_lut(
        &mut self,
        lut: picasso_color::Lut,
        clip: picasso_core::ClipId,
        node: usize,
        epoch: u64,
        revision: u64,
    ) {
        if epoch != self.epoch {
            return;
        }
        if revision != self.session.revision() {
            self.info("The project changed while the LUT was loading. Apply it again.");
            return;
        }
        let Some(mut grade) = self
            .project()
            .clip(clip)
            .and_then(|(_, c)| c.node(node))
            .cloned()
        else {
            return;
        };
        let title = lut.title.clone();
        grade.lut = Some(lut);
        self.run(picasso_core::Command::SetGrade { clip, grade, node });
        self.info(format!("Applied the LUT {title}"));
    }
}
