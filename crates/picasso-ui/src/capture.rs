//! Photo: browse imported stills in real project bins, edit originals non-destructively,
//! review and export at native cropped resolution.
use crate::app::StudioApp;
use crate::chrome::{Screen, Tool, DESIGN_WIDTH};
use crate::icons::Icon;
use crate::theme::{self, regular, semibold};
use egui::{Color32, Context, FontId, Painter, Rect, TextureHandle, TextureOptions, Ui, UiBuilder};
use picasso_core::{Command, MediaId, MediaSource, PhotoEdit};

/// A font whose text is exactly `width` points wide.
pub(crate) fn fit(p: &Painter, text: &str, width: f32, bold: bool) -> FontId {
    let probe = if bold {
        semibold(100.0)
    } else {
        regular(100.0)
    };
    let w = p
        .layout_no_wrap(text.to_string(), probe, Color32::WHITE)
        .size()
        .x
        .max(1.0);
    let size = 100.0 * width / w;
    if bold {
        semibold(size)
    } else {
        regular(size)
    }
}

#[derive(Clone, Default)]
struct PhotoState {
    epoch: u64,
    selected: Option<MediaId>,
    /// None shows all albums; Some(0) is Master, other values identify real bins.
    album: Option<u64>,
    query: String,
    favourites: bool,
    hide_rejected: bool,
    rating: u8,
    sort: Sort,
    compare: bool,
    show_pool: bool,
    show_inspector: bool,
    initialized: bool,
    new_album: String,
    preview: Option<Preview>,
    thumbnails: Vec<(MediaId, u64, TextureHandle)>,
}
#[derive(Clone)]
struct Preview {
    key: (MediaId, u64, u64, bool),
    texture: TextureHandle,
    dimensions: (u32, u32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Sort {
    #[default]
    Name,
    Newest,
    Rating,
}
fn id() -> egui::Id {
    egui::Id::new("photo_workflow")
}
fn load(ctx: &Context, epoch: u64) -> PhotoState {
    let mut state = ctx
        .data_mut(|d| d.get_temp::<PhotoState>(id()))
        .unwrap_or_default();
    if state.epoch != epoch || !state.initialized {
        state = PhotoState {
            epoch,
            initialized: true,
            show_pool: true,
            show_inspector: true,
            ..Default::default()
        };
    }
    state
}
fn save(ctx: &Context, state: PhotoState) {
    ctx.data_mut(|d| d.insert_temp(id(), state));
}
fn panel(ui: &mut Ui, area: Rect, color: Color32, f: impl FnOnce(&mut Ui)) {
    ui.painter().rect_filled(area, 0.0, color);
    if area.width() > 12.0 && area.height() > 12.0 {
        let area = area.shrink(10.0);
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(area);
            ui.set_max_size(area.size());
            f(ui);
        });
    }
}
/// RAW import development is local machine preference, never a project executable setting.
#[cfg(not(target_arch="wasm32"))]
pub(crate) fn raw_development_controls(ui:&mut Ui,settings:&mut picasso_decode::raw::RawDevelopment){
    use picasso_decode::raw::RawWhiteBalance;
    egui::ComboBox::from_label("White balance").selected_text(settings.white_balance.label()).show_ui(ui,|ui|{
        for wb in RawWhiteBalance::ALL{ui.selectable_value(&mut settings.white_balance,wb,wb.label());}
    });
    let mut ev=f32::from(settings.exposure_tenths)/10.0;
    if ui.add(egui::Slider::new(&mut ev,-2.0..=2.0).step_by(0.1).text("Exposure").suffix(" EV")).changed(){settings.exposure_tenths=(ev*10.0).round() as i16;}
    let labels=["Clip","Unclip","Blend"];
    egui::ComboBox::from_label("Highlights").selected_text(labels[usize::from(settings.highlights.min(2))]).show_ui(ui,|ui|{
        for (i,label) in labels.into_iter().enumerate(){ui.selectable_value(&mut settings.highlights,i as u8,label);}
    });
    ui.checkbox(&mut settings.half_size,"Half-size development");
    if ui.button("Reset RAW settings").clicked(){*settings=Default::default();}
}

fn photo_grade(ui: &mut Ui, edit: &mut PhotoEdit) {
    ui.heading("Light & colour");
    let g = &mut edit.grade;
    let mut exposure = (g.gain[0].max(0.01)).log2();
    if ui
        .add(
            egui::Slider::new(&mut exposure, -2.0..=2.0)
                .text("Exposure")
                .suffix(" EV"),
        )
        .changed()
    {
        g.gain = [2.0f32.powf(exposure); 3];
    }
    ui.add(egui::Slider::new(&mut g.contrast, 0.25..=2.5).text("Contrast"));
    ui.add(egui::Slider::new(&mut g.shadows, -100.0..=100.0).text("Shadows"));
    ui.add(egui::Slider::new(&mut g.highlights, -100.0..=100.0).text("Highlights"));
    ui.add(egui::Slider::new(&mut g.temperature, -4000.0..=4000.0).text("Temperature"));
    ui.add(egui::Slider::new(&mut g.tint, -100.0..=100.0).text("Tint"));
    ui.add(egui::Slider::new(&mut g.saturation, 0.0..=2.0).text("Saturation"));
    ui.add(egui::Slider::new(&mut g.color_boost, -100.0..=100.0).text("Vibrance"));
    ui.add(egui::Slider::new(&mut g.midtone_detail, -100.0..=100.0).text("Midtone detail"));
    if ui.button("Reset colour").clicked() {
        edit.grade = Default::default();
    }
    ui.separator();
    ui.heading("Crop & orientation");
    ui.horizontal(|ui| {
        if ui.button("↶ 90°").clicked() {
            edit.turns = (edit.turns + 3) % 4;
        }
        if ui.button("↷ 90°").clicked() {
            edit.turns = (edit.turns + 1) % 4;
        }
        ui.checkbox(&mut edit.flip_horizontal, "Flip");
    });
    for (n, name) in ["Left", "Top", "Right", "Bottom"].into_iter().enumerate() {
        let mut pct = edit.crop[n] as f32 / 10.0;
        if ui
            .add(
                egui::Slider::new(&mut pct, 0.0..=95.0)
                    .text(name)
                    .suffix(" %"),
            )
            .changed()
        {
            edit.crop[n] = ((pct * 10.0).round() as u16).min(990 - edit.crop[(n + 2) % 4].min(990));
        }
    }
    if ui.button("Reset crop & orientation").clicked() {
        edit.crop = [0; 4];
        edit.turns = 0;
        edit.flip_horizontal = false;
    }
}
impl StudioApp {
    pub(crate) fn photo_top_action(&mut self, ctx: &Context, action: &str) {
        let mut state = load(ctx, self.epoch);
        match action {
            "Photo Album" => state.show_pool = !state.show_pool,
            "Effects" | "Inspector" => state.show_inspector = !state.show_inspector,
            "Quick Export" => if let Some(media) = state.selected { self.export_photo(ctx, media); } else { self.info("Select a photo to export"); },
            _ => {}
        }
        save(ctx, state);
    }

    pub(crate) fn capture_toolbar1(&mut self, ui: &mut Ui, ctx: &Context, s: &Screen, y: f32) {
        let mut state = load(ctx, self.epoch);
        for (x, icon, label) in [
            (40.0, Icon::PhotoMusic, "Import photos"),
            (115.0, Icon::Wand, "Photo adjustments"),
            (190.0, Icon::PhotoStack, "Photo albums"),
            (1686.0, Icon::Export, "Export selected photo as PNG"),
            (1834.0, Icon::Tools, "Project settings"),
        ] {
            if self.tool(ui, s.p(x, y), icon, Tool::new(label)).clicked() {
                match icon {
                    Icon::PhotoMusic => self.import_dialog(ctx),
                    Icon::Wand => state.show_inspector = !state.show_inspector,
                    Icon::PhotoStack => state.show_pool = !state.show_pool,
                    Icon::Export => {
                        if let Some(media) = state.selected {
                            self.export_photo(ctx, media);
                        } else {
                            self.info("Select a photo to export");
                        }
                    }
                    Icon::Tools => self.show_settings = true,
                    _ => {}
                }
            }
        }
        save(ctx, state);
    }
    fn export_photo(&mut self, ctx: &Context, media: MediaId) {
        let Some(item) = self.project().media(media) else {
            return;
        };
        let name = format!(
            "{}-edited.png",
            item.name
                .trim_end_matches(".png")
                .trim_end_matches(".jpg")
                .trim_end_matches(".jpeg")
        );
        let Some(image) = self.cache.get(media).cloned() else {
            self.fail("The original photo is offline; relink before exporting");
            return;
        };
        let edit = self
            .project()
            .photo_edits
            .get(&media)
            .cloned()
            .unwrap_or_default();
        let inbox = self.inbox.clone();
        let ctx = ctx.clone();
        let work = move || match picasso_render::render_photo(&image, &edit, None)
            .and_then(|f| picasso_render::encode_png(&f))
        {
            Ok(bytes) => {
                crate::platform::save_as(inbox, ctx, name, ("PNG image", vec!["png"]), bytes, false)
            }
            Err(error) => inbox.push(&ctx, crate::platform::Incoming::Error(error.to_string())),
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.info("Rendering full-resolution photo…");
            if let Err(error) = std::thread::Builder::new()
                .name("photo-export".into())
                .spawn(work)
            {
                self.fail(error);
            }
        }
        #[cfg(target_arch = "wasm32")]
        work();
    }
    pub(crate) fn capture_page(&mut self, ui: &mut Ui, ctx: &Context, s: &Screen) {
        let mut state = load(ctx, self.epoch);
        if state
            .album
            .is_some_and(|id| id != 0 && !self.project().bins.iter().any(|b| b.id == id))
        {
            state.album = None;
        }
        let bottom = (s.h - 49.0).max(340.0);
        let top = 96.0;
        let strip = (bottom - 156.0).max(top + 140.0);
        let left = if state.show_pool { 395.0 } else { 0.0 };
        let right = if state.show_inspector {
            DESIGN_WIDTH - 370.0
        } else {
            DESIGN_WIDTH
        };
        let bins = self.project().bins.clone();
        let photos: Vec<_> = self
            .project()
            .media
            .iter()
            .filter(|m| matches!(m.source, MediaSource::Image { .. }))
            .map(|m| {
                (
                    m.id,
                    m.name.clone(),
                    m.bin,
                    self.project()
                        .photo_edits
                        .get(&m.id)
                        .cloned()
                        .unwrap_or_default(),
                )
            })
            .collect();
        let filtered = |state: &PhotoState| {
            let query = state.query.to_lowercase();
            let mut list = photos
                .iter()
                .filter(|(_, name, bin, edit)| {
                    state.album.is_none_or(|a| bin.unwrap_or(0) == a)
                        && name.to_lowercase().contains(&query)
                        && (!state.favourites || edit.favourite)
                        && (!state.hide_rejected || edit.pick >= 0)
                        && edit.rating >= state.rating
                })
                .collect::<Vec<_>>();
            match state.sort {
                Sort::Name => list.sort_by(|a, b| {
                    a.1.to_lowercase()
                        .cmp(&b.1.to_lowercase())
                        .then(a.0.cmp(&b.0))
                }),
                Sort::Newest => list.sort_by_key(|a| std::cmp::Reverse(a.0)),
                Sort::Rating => list.sort_by_key(|a| (std::cmp::Reverse(a.3.rating), a.0)),
            }
            list
        };
        // Top toolbar is real, rather than a row of decorative prototype icons.
        panel(
            ui,
            s.r(0.0, top, DESIGN_WIDTH, top + 44.0),
            theme::TOOLBAR2_BG,
            |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Import photos").clicked() {
                        self.import_dialog(ctx);
                    }
                    ui.separator();
                    ui.toggle_value(&mut state.show_pool, "Albums");
                    ui.toggle_value(&mut state.show_inspector, "Inspector");
                    ui.separator();
                    ui.label("Search");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.query)
                            .desired_width(200.0)
                            .hint_text("Name…"),
                    );
                    ui.toggle_value(&mut state.favourites, "♥ Favourites");
                    ui.checkbox(&mut state.hide_rejected, "Hide rejected");
                    ui.label("Minimum stars");
                    ui.add(egui::DragValue::new(&mut state.rating).range(0..=5));
                    egui::ComboBox::from_id_salt("photo_sort")
                        .selected_text(format!("{:?}", state.sort))
                        .show_ui(ui, |ui| {
                            for kind in [Sort::Name, Sort::Newest, Sort::Rating] {
                                ui.selectable_value(&mut state.sort, kind, format!("{kind:?}"));
                            }
                        });
                    ui.separator();
                    ui.label(format!("{} photos", photos.len()));
                });
            },
        );
        let list = filtered(&state);
        if state
            .selected
            .is_none_or(|id| !list.iter().any(|m| m.0 == id))
        {
            state.selected = list.first().map(|m| m.0);
        }
        if left > 0.0 {
            panel(
                ui,
                s.r(0.0, top + 44.0, left - 1.0, strip - 1.0),
                theme::POOL_BG,
                |ui| {
                    ui.heading("Photo albums");
                    ui.small("Albums use your project's media bins.");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.new_album)
                                .hint_text("Album name")
                                .desired_width(180.0),
                        );
                        if ui
                            .add_enabled(
                                !state.new_album.trim().is_empty(),
                                egui::Button::new("New album"),
                            )
                            .clicked()
                        {
                            let name = std::mem::take(&mut state.new_album);
                            if self.run(Command::AddBin { name }).is_some() {
                                state.album = self.project().bins.last().map(|b| b.id);
                            }
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("photo_album_list")
                        .max_height(155.0)
                        .show(ui, |ui| {
                            if ui
                                .selectable_label(
                                    state.album.is_none(),
                                    format!("All photos  ·  {}", photos.len()),
                                )
                                .clicked()
                            {
                                state.album = None;
                            }
                            if ui
                                .selectable_label(
                                    state.album == Some(0),
                                    format!(
                                        "Master  ·  {}",
                                        photos.iter().filter(|m| m.2.is_none()).count()
                                    ),
                                )
                                .clicked()
                            {
                                state.album = Some(0);
                            }
                            for bin in &bins {
                                let count = photos.iter().filter(|m| m.2 == Some(bin.id)).count();
                                if ui
                                    .selectable_label(
                                        state.album == Some(bin.id),
                                        format!("{}  ·  {count}", bin.name),
                                    )
                                    .clicked()
                                {
                                    state.album = Some(bin.id);
                                }
                            }
                        });
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!("PHOTOS  ·  {}", list.len()))
                            .strong()
                            .color(theme::TEXT_DIM),
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("photo_media_list")
                        .show_rows(ui, 25.0, list.len(), |ui, range| {
                            for n in range {
                                let (id, name, _, edit) = list[n];
                                let label = format!(
                                    "{}{}  {}",
                                    if edit.favourite { "♥ " } else { "" },
                                    if edit.pick < 0 {
                                        "×"
                                    } else if edit.pick > 0 {
                                        "✓"
                                    } else {
                                        "·"
                                    },
                                    name
                                );
                                if ui
                                    .selectable_label(state.selected == Some(*id), label)
                                    .clicked()
                                {
                                    state.selected = Some(*id);
                                }
                            }
                        });
                },
            );
        }
        let selected = state.selected;
        let selected_photo = selected.and_then(|id| photos.iter().find(|p| p.0 == id));
        let viewer = s.r(left + 1.0, top + 45.0, right - 1.0, strip - 42.0);
        ui.painter().rect_filled(viewer, 0.0, theme::VIEWER_BG);
        if let Some((id, name, _, edit)) = selected_photo {
            let key = (
                *id,
                self.session.revision(),
                self.media_generation,
                state.compare,
            );
            if state.preview.as_ref().is_none_or(|p| p.key != key) {
                state.preview = self.cache.get(*id).and_then(|image| {
                    let original = PhotoEdit::default();
                    let f = picasso_render::render_photo(
                        image,
                        if state.compare { &original } else { edit },
                        Some(1200),
                    )
                    .ok()?;
                    let tex = ctx.load_texture(
                        "photo_preview",
                        egui::ColorImage::from_rgba_unmultiplied(
                            [f.width as usize, f.height as usize],
                            &f.rgba,
                        ),
                        TextureOptions::LINEAR,
                    );
                    Some(Preview {
                        key,
                        texture: tex,
                        dimensions: (f.width, f.height),
                    })
                });
            }
            if let Some(preview) = &state.preview {
                let area = viewer.shrink(18.0);
                let dim = preview.texture.size_vec2();
                let scale = (area.width() / dim.x).min(area.height() / dim.y);
                ui.painter().image(
                    preview.texture.id(),
                    Rect::from_center_size(area.center(), dim * scale),
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                ui.painter().text(
                    viewer.left_top() + egui::vec2(12.0, 12.0),
                    egui::Align2::LEFT_TOP,
                    if state.compare { "ORIGINAL" } else { "EDITED" },
                    semibold(13.0),
                    theme::WHITE,
                );
            } else {
                ui.painter().text(
                    viewer.center(),
                    egui::Align2::CENTER_CENTER,
                    "Original photo offline · relink in Media",
                    semibold(20.0),
                    theme::TEXT_DIM,
                );
            }
            panel(
                ui,
                s.r(left + 1.0, strip - 41.0, right - 1.0, strip - 1.0),
                theme::TOOLBAR2_BG,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(name).strong());
                        if let Some(preview) = &state.preview {
                            ui.small(format!(
                                "Preview {} × {}",
                                preview.dimensions.0, preview.dimensions.1
                            ));
                        }
                        ui.toggle_value(&mut state.compare, "Original");
                        if ui.button("Export PNG").clicked() {
                            self.export_photo(ctx, *id);
                        }
                        if ui.button("Previous").clicked() {
                            state.selected = list
                                .iter()
                                .position(|m| m.0 == *id)
                                .and_then(|i| i.checked_sub(1))
                                .map(|i| list[i].0)
                                .or(selected);
                        }
                        if ui.button("Next").clicked() {
                            state.selected = list
                                .iter()
                                .position(|m| m.0 == *id)
                                .and_then(|i| list.get(i + 1))
                                .map(|p| p.0)
                                .or(selected);
                        }
                    })
                    .inner
                },
            );
        } else {
            ui.painter().text(
                viewer.center(),
                egui::Align2::CENTER_CENTER,
                if photos.is_empty() {
                    "Import photos to start"
                } else {
                    "No photos match these filters"
                },
                semibold(24.0),
                theme::TEXT_DIM,
            );
        }
        if right < DESIGN_WIDTH {
            panel(
                ui,
                s.r(right + 1.0, top + 44.0, DESIGN_WIDTH, strip - 1.0),
                theme::POOL_BG,
                |ui| {
                    ui.heading("Photo inspector");
                    #[cfg(not(target_arch="wasm32"))]
                    egui::CollapsingHeader::new("Camera RAW development").show(ui,|ui|{
                        let mut settings=self.extra.prefs.raw_development;
                        raw_development_controls(ui,&mut settings);
                        if settings!=self.extra.prefs.raw_development{self.extra.prefs.raw_development=settings;#[cfg(not(test))]self.extra.prefs.save();}
                        ui.weak("Develop a new 16-bit SDR PNG using LibRaw. Existing imports and original RAW files stay unchanged.");
                        let available=picasso_decode::raw::converter_path(self.extra.prefs.raw_converter.as_deref().map(std::path::Path::new)).is_ok();
                        if ui.add_enabled(available,egui::Button::new("Develop RAW stills…")).clicked(){crate::platform::pick_raw_stills(self.inbox.clone(),ctx.clone());}
                        if !available {
                            ui.weak("Choose a trusted local dcraw_emu first.");
                            if ui.button("Choose LibRaw converter…").clicked(){crate::platform::pick_raw_converter(self.inbox.clone(),ctx.clone());}
                        }
                    });
                    if let Some((media, name, bin, edit)) = selected_photo {
                        let mut next = edit.clone();
                        let mut destination = *bin;
                        egui::ScrollArea::vertical().id_salt("photo_adjustments").show(ui,|ui|{
                    ui.label(name);
                    if let Some(image)=self.cache.get(*media){ui.small(format!("Imported still {} × {} · PNG export",image.width,image.height));}
                    if let Some(notes)=self.project().media_notes.get(media).filter(|n|n.description.starts_with("Source RAW header (reported; editable import notes)")){
                        egui::CollapsingHeader::new("Source RAW & developed derivative").show(ui,|ui|{
                            ui.label(&notes.description);
                        });
                    }
                    ui.horizontal(|ui|{
                        ui.toggle_value(&mut next.favourite,"♥ Favourite");
                        ui.selectable_value(&mut next.pick,1,"Keep");
                        ui.selectable_value(&mut next.pick,0,"Clear");
                        ui.selectable_value(&mut next.pick,-1,"Reject");
                    });
                    ui.horizontal(|ui|{
                        ui.label("Rating");
                        for n in 1..=5{if ui.selectable_label(next.rating>=n,"★").clicked(){next.rating=if next.rating==n{0}else{n};}}
                    });
                    egui::ComboBox::from_label("Move to album").selected_text(destination.and_then(|id|bins.iter().find(|b|b.id==id).map(|b|b.name.as_str())).unwrap_or("Master")).show_ui(ui,|ui|{
                        ui.selectable_value(&mut destination,None,"Master");
                        for bin in &bins{ui.selectable_value(&mut destination,Some(bin.id),&bin.name);}
                    });
                    ui.separator();
                    photo_grade(ui,&mut next);
                    if ui.button("Reset all photo adjustments").clicked(){
                        next.grade=Default::default();next.crop=[0;4];next.turns=0;next.flip_horizontal=false;
                    }
                    ui.separator();
                    #[cfg(target_arch="wasm32")]
                    ui.weak("RAW development requires the native desktop application.");
                    ui.small("Edits affect Photo export only; the original file and timeline edits are unchanged.");
                });
                        if next != *edit {
                            self.run_gesture(
                                ctx,
                                Command::SetPhotoEdit {
                                    media: *media,
                                    edit: next,
                                },
                            );
                        }
                        if destination != *bin {
                            self.run(Command::SetMediaBin {
                                media: *media,
                                bin: destination,
                            });
                        }
                    } else {
                        ui.label("Select a photo to inspect.");
                    }
                },
            );
        }
        panel(
            ui,
            s.r(0.0, strip, DESIGN_WIDTH, bottom),
            theme::POOL_BG,
            |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Album strip");
                    ui.label(format!("{} photos", list.len()));
                });
                if list.is_empty() {
                    ui.label("Import a photo or choose another album.");
                    return;
                }
                egui::ScrollArea::horizontal()
                    .id_salt("photo_filmstrip")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            // Keep the filmstrip bounded. All matching items remain available in the album list.
                            let start = state
                                .selected
                                .and_then(|id| list.iter().position(|m| m.0 == id))
                                .unwrap_or(0)
                                .saturating_sub(30);
                            for (id, name, _, edit) in list.iter().skip(start).take(64).copied() {
                                let key_gen = self.media_generation;
                                let texture = state
                                    .thumbnails
                                    .iter()
                                    .find(|t| t.0 == *id && t.1 == key_gen)
                                    .map(|t| t.2.clone())
                                    .or_else(|| {
                                        let f = picasso_render::render_photo(
                                            self.cache.get(*id)?,
                                            &PhotoEdit::default(),
                                            Some(96),
                                        )
                                        .ok()?;
                                        let tex = ctx.load_texture(
                                            "photo_thumb",
                                            egui::ColorImage::from_rgba_unmultiplied(
                                                [f.width as usize, f.height as usize],
                                                &f.rgba,
                                            ),
                                            TextureOptions::LINEAR,
                                        );
                                        if state.thumbnails.len() >= 80 {
                                            drop(state.thumbnails.remove(0));
                                        }
                                        state.thumbnails.push((*id, key_gen, tex.clone()));
                                        Some(tex)
                                    });
                                ui.vertical(|ui| {
                                    let (area, response) = ui.allocate_exact_size(
                                        egui::vec2(110.0, 76.0),
                                        egui::Sense::click(),
                                    );
                                    ui.painter().rect_filled(
                                        area,
                                        3.0,
                                        if state.selected == Some(*id) {
                                            Color32::from_rgb(77, 81, 91)
                                        } else {
                                            theme::VIEWER_BG
                                        },
                                    );
                                    if let Some(tex) = texture {
                                        let size = tex.size_vec2();
                                        let k = (106.0 / size.x).min(72.0 / size.y);
                                        ui.painter().image(
                                            tex.id(),
                                            Rect::from_center_size(area.center(), size * k),
                                            Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            Color32::WHITE,
                                        );
                                    }
                                    if response.clicked() {
                                        state.selected = Some(*id);
                                    }
                                    let mut short = name.chars().take(14).collect::<String>();
                                    if name.chars().count() > 14 {
                                        short.push('…');
                                    }
                                    ui.label(format!(
                                        "{}{}",
                                        if edit.favourite { "♥ " } else { "" },
                                        short
                                    ));
                                });
                            }
                        });
                    });
            },
        );
        save(ctx, state);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Pos2, RawInput, Shape};
    use picasso_core::Outcome;
    fn texts(shape: &Shape, out: &mut Vec<(String, Pos2)>) {
        match shape {
            Shape::Text(t) => out.push((t.galley.job.text.clone(), t.pos + t.galley.size() / 2.0)),
            Shape::Vec(s) => s.iter().for_each(|s| texts(s, out)),
            _ => {}
        }
    }
    fn frame(app: &mut StudioApp, ctx: &Context, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1920.0, 1080.0))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.ui(ui));
        output.textures_delta.clear();
        let mut out = Vec::new();
        for s in &output.shapes {
            texts(&s.shape, &mut out);
        }
        out
    }
    fn click(app: &mut StudioApp, ctx: &Context, label: &str) {
        let t = frame(app, ctx, vec![]);
        let at = t
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("{label} absent in {t:?}"))
            .1;
        frame(
            app,
            ctx,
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
            ctx,
            vec![Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
    }
    #[test]
    fn photo_page_imported_still_preview_and_controls_are_real() {
        let _only = crate::i18n::CHANGING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::i18n::set(crate::i18n::Language::English);
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.manager.open = false;
        app.page = crate::app::Page::Capture;
        let Outcome::Media(media) = app
            .run(Command::AddMedia {
                name: "Portrait.png".into(),
                source: MediaSource::Image {
                    path: "test.png".into(),
                },
                length: None,
                default_duration: 24,
            })
            .unwrap()
        else {
            panic!()
        };
        app.cache.insert(
            media,
            picasso_render::Decoded {
                width: 3,
                height: 2,
                rgba: [10, 100, 200, 255].repeat(6),
            },
        );
        app.media_generation += 1;
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let state = load(&ctx, app.epoch);
        assert_eq!(state.selected, Some(media));
        assert_eq!(state.preview.unwrap().dimensions, (3, 2));
        click(&mut app, &ctx, "♥ Favourite");
        assert!(app.project().photo_edits[&media].favourite);
        // A RAW development section adds height above the selected photo. Check the real
        // scrollable inspector rather than assuming every control is painted at once.
        let mut visible = frame(&mut app, &ctx, vec![]);
        for _ in 0..5 {
            if visible.iter().any(|(text, _)| text == "↷ 90°") { break; }
            let at = visible.iter().find(|(text, _)| text == "Crop & orientation" || text == "Light & colour").map(|(_, p)| *p).unwrap_or(Pos2::new(1680.0, 650.0));
            frame(&mut app, &ctx, vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -340.0), phase:egui::TouchPhase::Move, modifiers: Default::default() }]);
            for _ in 0..4 { visible = frame(&mut app, &ctx, vec![]); }
        }
        click(&mut app, &ctx, "↷ 90°");
        assert_eq!(app.project().photo_edits[&media].turns, 1);
        frame(&mut app, &ctx, vec![]);
        assert_eq!(load(&ctx, app.epoch).preview.unwrap().dimensions, (2, 3));
        click(&mut app, &ctx, "Original");
        frame(&mut app, &ctx, vec![]);
        assert_eq!(load(&ctx, app.epoch).preview.unwrap().dimensions, (3, 2));
        assert!(app.session.undo());
        assert_eq!(app.project().photo_edits[&media].turns, 0);
        assert!(app.project().photo_edits[&media].favourite);
    }
}

#[cfg(all(test,not(target_arch="wasm32")))]
#[test]
fn raw_controls_change_actual_development_setting(){
    use egui::{Context,Event,Modifiers,PointerButton,Pos2,RawInput,Rect,Shape,vec2};
    let ctx=Context::default();
    let mut settings=picasso_decode::raw::RawDevelopment::default();
    fn position(shape:&Shape)->Option<Pos2>{
        match shape{
            Shape::Text(t) if t.galley.job.text=="Half-size development"=>Some(t.pos+t.galley.size()/2.0),
            Shape::Vec(s)=>s.iter().find_map(position),_=>None,
        }
    }
    let draw=|settings:&mut picasso_decode::raw::RawDevelopment,events|{
        let mut output=ctx.run_ui(RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(640.,480.))),events,..Default::default()},|ui|{
            raw_development_controls(ui,settings);
        });
        let at=output.shapes.iter().find_map(|s|position(&s.shape));
        output.textures_delta.clear();at
    };
    let at=draw(&mut settings,Vec::new()).expect("visible RAW half-size control");
    let button=|pressed|Event::PointerButton{pos:at,button:PointerButton::Primary,pressed,modifiers:Modifiers::NONE};
    draw(&mut settings,vec![Event::PointerMoved(at),button(true)]);
    draw(&mut settings,vec![button(false)]);
    assert!(settings.half_size);
    assert_eq!(picasso_decode::raw::RawDevelopment::from_prefs(&settings.prefs()),Some(settings));
}
