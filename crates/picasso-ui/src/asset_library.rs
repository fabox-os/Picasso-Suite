//! Desktop asset browser. Libraries link to folders; originals are never copied or modified.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};

use egui::{ColorImage, Context, ScrollArea, TextureHandle, TextureOptions};

use crate::app::StudioApp;
use crate::asset_catalog::{self, Asset, Catalog, Kind, ScanControl, ScanDepth, Sort};
use crate::platform::{self, ImportedFile, Incoming};

const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const AUDITION_SECONDS: u64 = 15;

enum Preview {
    Picture(picasso_render::Decoded),
    Sound,
    Description(String),
}

type PreviewReply = (u64, PathBuf, Result<Preview, String>);

enum Action {
    ChooseFolder,
    Import(Asset),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedLibrary {
    roots: Vec<PathBuf>,
    #[serde(default = "deep_by_default")]
    deep_scan: bool,
}
fn deep_by_default() -> bool {
    true
}
fn decode_settings(bytes: &[u8]) -> Result<SavedLibrary, serde_json::Error> {
    serde_json::from_slice(bytes).or_else(|_| {
        serde_json::from_slice(bytes).map(|roots| SavedLibrary {
            roots,
            deep_scan: true,
        })
    })
}

#[derive(PartialEq, Eq)]
struct FilterKey {
    query: String,
    category: Option<Kind>,
    folder: Option<PathBuf>,
    sort: Sort,
}

#[derive(Default)]
pub(crate) struct AssetLibrary {
    pub open: bool,
    loaded: bool,
    roots: Vec<PathBuf>,
    folder: String,
    depth: ScanDepth,
    scan_control: Option<Arc<ScanControl>>,
    scope: Option<PathBuf>,
    sort: Sort,
    reset_scroll: bool,
    folder_scroll_scope: Option<Option<PathBuf>>,
    preview_generation: u64,
    catalog: Catalog,
    scan_rx: Option<mpsc::Receiver<Catalog>>,
    query: String,
    category: Option<Kind>,
    filtered: Vec<usize>,
    filter_key: Option<FilterKey>,
    selected: Option<usize>,
    preview_rx: Option<mpsc::Receiver<PreviewReply>>,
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
                if let Ok(settings) = decode_settings(&bytes) {
                    self.roots = settings.roots.into_iter().take(32).collect();
                    self.depth = if settings.deep_scan {
                        ScanDepth::Deep
                    } else {
                        ScanDepth::Shallow
                    };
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
        if self.scan_rx.is_some() {
            return;
        }
        self.stop_sound();
        // Keep the last complete catalogue usable while a replacement is built.
        let roots = self.roots.clone();
        let depth = self.depth;
        let control = Arc::new(ScanControl::default());
        self.scan_control = Some(control.clone());
        let settings = save.then(settings_path).flatten();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.scan_rx = Some(rx);
        self.message.clear();
        std::thread::spawn(move || {
            let mut warning = None;
            if let Some(path) = settings {
                let saved = (|| -> Result<(), String> {
                    let bytes = serde_json::to_vec_pretty(&SavedLibrary {
                        roots: roots.clone(),
                        deep_scan: depth == ScanDepth::Deep,
                    })
                    .map_err(|e| e.to_string())?;
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    std::fs::write(path, bytes).map_err(|e| e.to_string())
                })();
                if let Err(e) = saved {
                    warning = Some(format!("Could not remember library folders: {e}"));
                }
            }
            let mut catalog = asset_catalog::scan(&roots, depth, &control);
            if let Some(warning) = warning {
                catalog.warnings.push(warning);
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
        self.preview_generation = self.preview_generation.wrapping_add(1);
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
                    let cancelled = catalog.cancelled
                        || self.scan_control.as_ref().is_some_and(|c| c.cancelled());
                    self.scan_rx = None;
                    self.scan_control = None;
                    if cancelled {
                        self.message = if self.catalog.assets.is_empty() {
                            "Scan cancelled. Rescan to build the catalogue."
                        } else {
                            "Scan cancelled. The previous catalogue is still available."
                        }
                        .into();
                    } else {
                        self.clear_selection();
                        self.catalog = catalog;
                        self.filter_key = None;
                        if self
                            .scope
                            .as_ref()
                            .is_some_and(|p| self.catalog.folder_index(p).is_none())
                        {
                            self.scope = None;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.scan_rx = None;
                    self.scan_control = None;
                    self.message = "The library scan stopped unexpectedly. Try Rescan.".into();
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.preview_rx {
            match rx.try_recv() {
                Ok((generation, path, result)) => {
                    self.preview_rx = None;
                    if generation == self.preview_generation
                        && self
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
                let generation = self.preview_generation;
                let (tx, rx) = mpsc::channel();
                self.preview_rx = Some(rx);
                std::thread::spawn(move || {
                    let result = preview(&asset);
                    let _ = tx.send((generation, asset.path, result));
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

    fn clear_selection(&mut self) {
        self.stop_sound();
        self.selected = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview_wanted = None;
        self.texture = None;
        self.audio_ready = false;
        self.description.clear();
    }

    fn update_filter(&mut self) {
        let key = FilterKey {
            query: self.query.to_lowercase(),
            category: self.category,
            folder: self.scope.clone(),
            sort: self.sort,
        };
        if self.filter_key.as_ref() != Some(&key) {
            self.filtered =
                self.catalog
                    .filtered(key.category, &key.query, key.folder.as_deref(), key.sort);
            if self
                .selected
                .is_some_and(|index| !self.filtered.contains(&index))
            {
                self.clear_selection();
            }
            self.filter_key = Some(key);
            self.reset_scroll = true;
        }
    }

    fn folder_navigation(&mut self, ui: &mut egui::Ui) {
        ui.strong("Folders");
        if ui
            .selectable_label(self.scope.is_none(), "All folders")
            .clicked()
        {
            self.scope = None;
        }
        if let Some(path) = &self.scope {
            let path = path.clone();
            ui.add(
                egui::Label::new(path.file_name().unwrap_or_default().to_string_lossy()).truncate(),
            )
            .on_hover_text(path.display().to_string());
            if ui.button("Up one folder").clicked() {
                self.scope = path
                    .parent()
                    .filter(|p| self.catalog.folder_index(p).is_some())
                    .map(Path::to_path_buf);
            }
        }
        let children = self
            .scope
            .as_ref()
            .and_then(|p| self.catalog.folder_index(p))
            .map_or(&self.catalog.root_folders, |i| {
                &self.catalog.folders[i].children
            });
        let mut chosen = None;
        let mut scroll = ScrollArea::vertical()
            .id_salt("asset_folders")
            .max_height(280.0);
        if self.folder_scroll_scope.as_ref() != Some(&self.scope) {
            scroll = scroll.vertical_scroll_offset(0.0);
            self.folder_scroll_scope = Some(self.scope.clone());
        }
        let row_height =
            ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
        let row_height = row_height.max(ui.spacing().interact_size.y).max(28.0);
        scroll.show_rows(ui, row_height, children.len(), |ui, rows| {
            for row in rows {
                let folder = &self.catalog.folders[children[row]];
                let label = format!(
                    "{} ({})",
                    folder
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                    folder.total()
                );
                if ui
                    .add_sized(
                        [ui.available_width(), row_height],
                        egui::Button::new(label).wrap_mode(egui::TextWrapMode::Truncate),
                    )
                    .on_hover_text(folder.path.display().to_string())
                    .clicked()
                {
                    chosen = Some(folder.path.clone());
                }
            }
        });
        if let Some(path) = chosen {
            self.scope = Some(path);
        }
    }

    fn asset_rows(&mut self, ui: &mut egui::Ui) {
        self.update_filter();
        let mut selected = None;
        let mut scroll = ScrollArea::vertical()
            .id_salt("asset_list")
            .max_height(330.0)
            .min_scrolled_height(160.0);
        if self.reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.0);
            self.reset_scroll = false;
        }
        let row_height =
            ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
        let row_height = row_height.max(ui.spacing().interact_size.y).max(30.0);
        scroll.show_rows(ui, row_height, self.filtered.len(), |ui, rows| {
            for row in rows {
                let index = self.filtered[row];
                let asset = &self.catalog.assets[index];
                let width = ui.available_width();
                let columns = width >= 420.0;
                let name_width = if columns { width * 0.56 } else { width };
                let hint = format!(
                    "{} · {:.1} MiB\n{}",
                    asset.kind.label(),
                    asset.bytes as f64 / (1024.0 * 1024.0),
                    asset.path.display()
                );
                let clicked = ui
                    .horizontal(|ui| {
                        let mut clicked = ui
                            .add_sized(
                                [name_width, row_height],
                                egui::Button::selectable(
                                    self.selected == Some(index),
                                    asset.name(),
                                )
                                .wrap_mode(egui::TextWrapMode::Truncate),
                            )
                            .on_hover_text(&hint)
                            .clicked();
                        if columns {
                            let parent =
                                Path::new(&asset.relative).parent().unwrap_or(Path::new(""));
                            let folder = self
                                .scope
                                .as_ref()
                                .and_then(|scope| {
                                    asset.path.parent().and_then(|p| p.strip_prefix(scope).ok())
                                })
                                .unwrap_or(parent);
                            clicked |= ui
                                .add_sized(
                                    [ui.available_width(), row_height],
                                    egui::Label::new(
                                        egui::RichText::new(folder.display().to_string()).small(),
                                    )
                                    .truncate()
                                    .sense(egui::Sense::click()),
                                )
                                .on_hover_text(&hint)
                                .clicked();
                        }
                        clicked
                    })
                    .inner;
                if clicked {
                    selected = Some(index);
                }
            }
        });
        if let Some(index) = selected {
            self.select(index);
        }
    }

    fn details(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &Context,
        can_apply_lut: bool,
        action: &mut Option<Action>,
    ) {
        ui.strong("Preview");
        if self.selected.is_none() {
            ui.label("Select an asset to see its preview and import options.");
        }
        if let Some(asset) = self
            .selected
            .and_then(|i| self.catalog.assets.get(i))
            .cloned()
        {
            ui.separator();
            ui.strong(asset.name());
            ui.add(egui::Label::new(asset.path.display().to_string()).truncate())
                .on_hover_text(asset.path.display().to_string());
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
                    *action = Some(Action::Import(asset));
                }
                if !can_apply_lut {
                    ui.label("Select a timeline clip to apply a LUT.");
                }
            } else if asset.kind.can_import() && ui.button("Import into Media Pool").clicked() {
                *action = Some(Action::Import(asset));
            }
        }
    }

    fn ui(&mut self, ctx: &Context, can_apply_lut: bool) -> Option<Action> {
        self.poll(ctx);
        if !self.open {
            if let Some(control) = &self.scan_control {
                control.cancel();
            }
            self.stop_sound();
            self.audio = None;
            return None;
        }
        let mut open = self.open;
        let mut action = None;
        egui::Window::new("Asset Library")
            .id(egui::Id::new("asset_library"))
            .open(&mut open)
            .default_size([1100.0, 700.0])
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
                    let mut deep = self.depth == ScanDepth::Deep;
                    if ui.checkbox(&mut deep, "Deep scan subfolders")
                        .on_hover_text("On: include every nested subfolder. Off: scan files directly in the linked root folders.")
                        .changed() {
                        self.depth = if deep { ScanDepth::Deep } else { ScanDepth::Shallow };
                        self.rescan(ctx, true);
                    }
                    ui.collapsing(format!("Linked folders ({})", self.roots.len()), |ui| {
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
                });
                if self.scan_rx.is_some() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        if let Some(control) = &self.scan_control {
                            let (folders, entries, assets) = control.progress();
                            ui.label(format!("{folders} folders · {entries} entries · {assets} assets"));
                            if ui.add_enabled(!control.cancelled(), egui::Button::new("Cancel scan")).clicked() { control.cancel(); }
                        }
                    });
                    ui.small(if self.catalog.assets.is_empty() {
                        "New assets will appear when the scan finishes."
                    } else { "Showing the previous catalogue until the scan finishes." });
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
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
                        "Partial catalogue: the 50,000-asset / 200,000-entry scan limit was reached. Link a narrower set of root folders to scan the remaining files.",
                    );
                }
                ui.separator();
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Search names and folders")
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal_wrapped(|ui| {
                    let counts = self.scope.as_ref().and_then(|path| self.catalog.folder_index(path))
                        .map_or(&self.catalog.counts, |i| &self.catalog.folders[i].counts);
                    egui::ComboBox::from_id_salt("asset_category")
                        .selected_text(self.category.map_or("All types", Kind::label))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.category, None, format!("All types ({})", counts.iter().sum::<usize>()));
                            for kind in Kind::ALL {
                                ui.selectable_value(&mut self.category, Some(kind), format!("{} ({})", kind.label(), counts[kind as usize]));
                            }
                        });
                    egui::ComboBox::from_id_salt("asset_sort")
                        .selected_text(self.sort.label()).show_ui(ui, |ui| {
                            for sort in Sort::ALL { ui.selectable_value(&mut self.sort, sort, sort.label()); }
                        });
                    if ui.button("Clear filters").clicked() { self.query.clear(); self.category = None; self.scope = None; }
                });
                self.update_filter();
                ui.label(format!("{} matching assets · {} in catalogue", self.filtered.len(), self.catalog.assets.len()));
                let wide_preview = ui.available_width() >= 1000.0;
                if wide_preview {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(egui::vec2(210.0, 330.0), egui::Layout::top_down(egui::Align::Min), |ui| self.folder_navigation(ui));
                        ui.separator();
                        let list_width = (ui.available_width() - 322.0).max(200.0);
                        ui.allocate_ui_with_layout(egui::vec2(list_width, 330.0), egui::Layout::top_down(egui::Align::Min), |ui| self.asset_rows(ui));
                        ui.separator();
                        ui.allocate_ui_with_layout(egui::vec2(300.0, 330.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ScrollArea::vertical().id_salt("asset_details").max_height(400.0).show(ui, |ui| self.details(ui, ctx, can_apply_lut, &mut action));
                        });
                    });
                } else if ui.available_width() >= 700.0 {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(egui::vec2(210.0, 330.0), egui::Layout::top_down(egui::Align::Min), |ui| self.folder_navigation(ui));
                        ui.separator();
                        ui.vertical(|ui| { self.asset_rows(ui); });
                    });
                } else {
                    ui.collapsing("Browse folders", |ui| self.folder_navigation(ui));
                    self.asset_rows(ui);
                }
                if self.filtered.is_empty() && self.scan_rx.is_none() {
                    ui.label("No matching assets. Clear filters, choose another folder, or enable Deep scan for nested packs.");
                }
                if !wide_preview { self.details(ui, ctx, can_apply_lut, &mut action); }
            });
        self.open = open;
        if !open {
            if let Some(control) = &self.scan_control {
                control.cancel();
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "picasso_asset_ui_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(root.join("Pack")).unwrap();
        std::fs::write(root.join("One.wav"), b"fixture").unwrap();
        std::fs::write(root.join("Pack/Two.cube"), b"fixture").unwrap();
        let catalog = asset_catalog::scan(
            std::slice::from_ref(&root),
            ScanDepth::Deep,
            &ScanControl::default(),
        );
        std::fs::remove_dir_all(root).unwrap();
        catalog
    }

    #[test]
    fn settings_migrate_old_roots_and_remember_scan_depth() {
        let roots = vec![PathBuf::from("library")];
        let legacy = decode_settings(&serde_json::to_vec(&roots).unwrap()).unwrap();
        assert_eq!(legacy.roots, roots);
        assert!(legacy.deep_scan);
        let settings = SavedLibrary {
            roots: roots.clone(),
            deep_scan: false,
        };
        let reopened = decode_settings(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(reopened.roots, roots);
        assert!(!reopened.deep_scan);
        assert!(decode_settings(br#"{"roots":[]}"#).unwrap().deep_scan);
        assert_eq!(AssetLibrary::default().depth, ScanDepth::Deep);
    }

    #[test]
    fn cancelled_scan_keeps_the_previous_catalogue_and_selection() {
        let ctx = Context::default();
        let mut library = AssetLibrary {
            catalog: catalog(),
            selected: Some(0),
            ..Default::default()
        };
        library.update_filter();
        let before = library.catalog.assets[0].path.clone();
        let control = Arc::new(ScanControl::default());
        control.cancel();
        library.scan_control = Some(control);
        let (tx, rx) = mpsc::channel();
        library.scan_rx = Some(rx);
        // A cancellation arriving after traversal also must not publish the replacement.
        tx.send(Catalog::default()).unwrap();
        library.poll(&ctx);
        assert_eq!(library.catalog.assets[0].path, before);
        assert_eq!(library.selected, Some(0));
        assert!(library.scan_rx.is_none());
        assert!(library.message.contains("cancelled"));
    }

    #[test]
    fn completed_scan_replaces_indices_and_invalid_folder_scope() {
        let ctx = Context::default();
        let mut library = AssetLibrary {
            catalog: catalog(),
            selected: Some(0),
            scope: Some(PathBuf::from("gone")),
            ..Default::default()
        };
        let (tx, rx) = mpsc::channel();
        library.scan_rx = Some(rx);
        tx.send(Catalog::default()).unwrap();
        library.poll(&ctx);
        assert!(library.catalog.assets.is_empty());
        assert!(library.selected.is_none());
        assert!(library.scope.is_none());
        assert!(library.filter_key.is_none());
    }

    #[test]
    fn folder_and_category_filtering_clear_hidden_selections() {
        let mut library = AssetLibrary {
            catalog: catalog(),
            ..Default::default()
        };
        library.update_filter();
        assert_eq!(library.filtered.len(), 2);
        let lut = library
            .catalog
            .assets
            .iter()
            .position(|a| a.kind == Kind::Lut)
            .unwrap();
        library.selected = Some(lut);
        library.category = Some(Kind::Sound);
        library.update_filter();
        assert_eq!(library.filtered.len(), 1);
        assert!(library.selected.is_none());
        library.category = None;
        library.scope = Some(
            library.catalog.assets[lut]
                .path
                .parent()
                .unwrap()
                .to_path_buf(),
        );
        library.update_filter();
        assert_eq!(library.filtered, [lut]);
        assert!(library.reset_scroll);
    }

    #[test]
    fn replaced_catalogue_does_not_accept_an_old_preview_of_the_same_path() {
        let ctx = Context::default();
        let mut library = AssetLibrary {
            catalog: catalog(),
            selected: Some(0),
            preview_generation: 1,
            ..Default::default()
        };
        let path = library.catalog.assets[0].path.clone();
        let (tx, rx) = mpsc::channel();
        library.preview_rx = Some(rx);
        tx.send((0, path, Ok(Preview::Description("obsolete preview".into()))))
            .unwrap();
        library.poll(&ctx);
        assert!(library.description.is_empty());
    }

    #[test]
    fn closing_the_window_requests_scan_cancellation() {
        let ctx = Context::default();
        let control = Arc::new(ScanControl::default());
        let (_tx, rx) = mpsc::channel();
        let mut library = AssetLibrary {
            scan_control: Some(control.clone()),
            scan_rx: Some(rx),
            ..Default::default()
        };
        assert!(library.ui(&ctx, false).is_none());
        assert!(control.cancelled());
    }

    #[test]
    fn browser_draws_narrow_and_wide_without_loading_previews() {
        for width in [380.0, 1300.0] {
            let ctx = Context::default();
            crate::theme::install(&ctx);
            let mut library = AssetLibrary {
                open: true,
                loaded: true,
                catalog: catalog(),
                ..Default::default()
            };
            let mut labels = Vec::new();
            for _ in 0..3 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 900.0),
                        )),
                        ..Default::default()
                    },
                    |_| {
                        assert!(library.ui(&ctx, false).is_none());
                    },
                );
                labels = output
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::epaint::Shape::Text(text) => Some(text.galley.job.text.clone()),
                        _ => None,
                    })
                    .collect();
                output.textures_delta.clear();
            }
            let navigation = if width < 700.0 {
                "Browse folders"
            } else {
                "Folders"
            };
            assert!(
                labels.iter().any(|label| label == navigation),
                "{width}: {labels:?}"
            );
            assert_eq!(library.filtered.len(), 2);
            assert!(library.preview_rx.is_none());
            assert!(library.scan_rx.is_none());
        }
    }
}
