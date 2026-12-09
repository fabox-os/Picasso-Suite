//! The media pool: thumbnails of the media, and the Media page.

use std::collections::HashMap;

use egui::{
    pos2, vec2, Color32, ColorImage, Context, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureId, TextureOptions, Ui,
};
use picasso_core::{Command, MediaId, MediaItem, MediaSource};
use picasso_render::{render_thumbnail_exact, MediaCache};

use crate::app::StudioApp;
use crate::theme;

const THUMB: egui::Vec2 = vec2(112.0, 63.0);

/// How the pool orders its media.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PoolSort {
    /// In the order they were added.
    #[default]
    Added,
    Name,
    Kind,
    Duration,
}

impl PoolSort {
    pub(crate) fn label(self) -> &'static str {
        match self {
            PoolSort::Added => "Date Added",
            PoolSort::Name => "Clip Name",
            PoolSort::Kind => "Type",
            PoolSort::Duration => "Duration",
        }
    }

    fn next(self) -> Self {
        match self {
            PoolSort::Added => PoolSort::Name,
            PoolSort::Name => PoolSort::Kind,
            PoolSort::Kind => PoolSort::Duration,
            PoolSort::Duration => PoolSort::Added,
        }
    }
}

/// The bin the pool shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BinView {
    /// Every media item.
    #[default]
    Master,
    Bin(u64),
    Smart(u64),
}

/// Thumbnails or a list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PoolView {
    #[default]
    Thumbnails,
    List,
}

/// The type of a media item, as the pool names it.
pub(crate) fn kind_name(source: &MediaSource) -> &'static str {
    picasso_core::media_kind(source)
}

struct Thumb {
    source: MediaSource,
    generation: u64,
    /// Whether the picture was final. One still waiting for a video picture is made again when
    /// one arrives (`video`, the video generation it was made at changes).
    exact: bool,
    video: u64,
    texture: TextureHandle,
}

pub(crate) struct Pool {
    thumbs: HashMap<MediaId, Thumb>,
    solid: [u8; 3],
    from: [u8; 3],
    to: [u8; 3],
    /// The size of the thumbnails, 0 … 1; the Media page's slider sets it.
    pub(crate) zoom: f32,
    /// The search field is shown, and what it holds (names containing it are shown).
    pub(crate) searching: bool,
    pub(crate) search: String,
    /// The search field takes the keys on the next frame (it was just opened).
    focus_search: bool,
    pub(crate) sort: PoolSort,
    pub(crate) view: PoolView,
    pub(crate) bin: BinView,
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            thumbs: HashMap::new(),
            solid: [20, 140, 150],
            from: [250, 120, 40],
            to: [60, 20, 110],
            zoom: 0.333,
            searching: false,
            search: String::new(),
            focus_search: false,
            sort: PoolSort::Added,
            view: PoolView::Thumbnails,
            bin: BinView::Master,
        }
    }
}

impl Pool {
    pub(crate) fn solid_color(&self) -> [u8; 3] {
        self.solid
    }

    pub(crate) fn gradient_colors(&self) -> ([u8; 3], [u8; 3]) {
        (self.from, self.to)
    }

    /// The thumbnail of a media item, made again when the item or the images changed.
    fn thumb(
        &mut self,
        ctx: &Context,
        project: &picasso_core::Project,
        item: &MediaItem,
        cache: &MediaCache,
        generation: u64,
    ) -> Option<TextureId> {
        let video = cache.thumbnail_generation();
        if let Some(t) = self.thumbs.get(&item.id) {
            if t.source == item.source
                && t.generation == generation
                && (t.exact || t.video == video)
            {
                return Some(t.texture.id());
            }
        }
        let (frame, exact) = render_thumbnail_exact(
            project,
            item,
            &cache.for_thumbnails(),
            THUMB.x as u32,
            THUMB.y as u32,
        )
        .ok()?;
        let image = ColorImage::from_rgba_unmultiplied(
            [frame.width as usize, frame.height as usize],
            &frame.rgba,
        );
        let texture =
            ctx.load_texture(format!("thumb{}", item.id.0), image, TextureOptions::LINEAR);
        let id = texture.id();
        self.thumbs.insert(
            item.id,
            Thumb {
                source: item.source.clone(),
                generation,
                exact,
                video,
                texture,
            },
        );
        Some(id)
    }
}

impl StudioApp {
    /// The thumbnails of the media, to click, double-click or drag to a timeline.
    /// The thumbnail of one media item, for the source viewer.
    pub(crate) fn media_thumb(&mut self, ctx: &Context, id: MediaId) -> Option<TextureId> {
        let item = self.project().media(id)?.clone();
        let Self {
            pool,
            cache,
            media_generation,
            session,
            ..
        } = self;
        pool.thumb(ctx, session.project(), &item, cache, *media_generation)
    }

    /// A button of a media pool bar: search, sort and the views. Returns false for anything
    /// else.
    pub(crate) fn pool_tool(&mut self, what: &str) -> bool {
        match what {
            "Search" | "Search media" => {
                self.pool.searching = !self.pool.searching;
                self.pool.focus_search = self.pool.searching;
                if !self.pool.searching {
                    self.pool.search.clear();
                }
            }
            "Sort" | "Sorting" | "Sort media" => {
                self.pool.sort = self.pool.sort.next();
                self.info(format!("Media pool sorted by {}", self.pool.sort.label()));
            }
            "Thumbnails" | "The thumbnail view" | "Thumbnail view" => {
                self.pool.view = PoolView::Thumbnails;
            }
            "The filmstrip view" => {
                self.pool.view = PoolView::Thumbnails;
                self.pool.zoom = 1.0;
            }
            "List" | "The list view" => self.pool.view = PoolView::List,
            "Media pool view" | "View options" => {
                self.pool.view = match self.pool.view {
                    PoolView::Thumbnails => PoolView::List,
                    PoolView::List => PoolView::Thumbnails,
                };
            }
            _ => return false,
        }
        true
    }

    /// The media the pool shows: those whose names match the search, in the chosen order.
    pub(crate) fn pool_items(&self) -> Vec<MediaItem> {
        let needle = self.pool.search.trim().to_lowercase();
        let smart = match self.pool.bin {
            BinView::Smart(id) => self.project().smart_bins.iter().find(|b| b.id == id),
            _ => None,
        };
        let mut items: Vec<MediaItem> = self
            .project()
            .media
            .iter()
            .filter(|m| needle.is_empty() || m.name.to_lowercase().contains(&needle))
            .filter(|m| match self.pool.bin {
                BinView::Master => true,
                BinView::Bin(id) => m.bin == Some(id),
                BinView::Smart(_) => smart.is_some_and(|s| s.matches(m)),
            })
            .cloned()
            .collect();
        match self.pool.sort {
            PoolSort::Added => {}
            PoolSort::Name => items.sort_by_key(|m| m.name.to_lowercase()),
            PoolSort::Kind => items.sort_by_key(|m| kind_name(&m.source)),
            PoolSort::Duration => items.sort_by_key(|m| std::cmp::Reverse(m.length.unwrap_or(0))),
        }
        items
    }

    /// Whether the pool shows `id` as chosen: the main pick or one of the Ctrl/Cmd+click ones.
    pub(crate) fn pool_is_selected(&self, id: MediaId) -> bool {
        self.selected_media == Some(id) || self.pool_more.contains(&id)
    }

    /// A plain pick in the pool: one clip, the extra picks forgotten.
    pub(crate) fn pool_select_only(&mut self, id: MediaId) {
        self.selected_media = Some(id);
        self.pool_more.clear();
    }

    /// Ctrl/Cmd+click on a pool clip: it joins the selection, or leaves it when it is in it.
    pub(crate) fn pool_toggle(&mut self, id: MediaId) {
        if self.selected_media == Some(id) {
            self.selected_media = self.pool_more.pop_first();
        } else if self.pool_more.contains(&id) {
            self.pool_more.remove(&id);
        } else if self.selected_media.is_some() {
            self.pool_more.insert(id);
        } else {
            self.selected_media = Some(id);
        }
    }

    /// Shift+click on a pool clip: every item between the selection's anchor and `id`, in the
    /// order the pool shows them.
    pub(crate) fn pool_select_range(&mut self, id: MediaId) {
        let items = self.pool_items();
        let at = |x: MediaId| items.iter().position(|m| m.id == x);
        let anchor = self
            .selected_media
            .or_else(|| self.pool_more.iter().next().copied());
        let Some((a, b)) = anchor.and_then(|a| at(a).zip(at(id))) else {
            self.pool_select_only(id);
            return;
        };
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let ids: Vec<MediaId> = items[lo..=hi].iter().map(|m| m.id).collect();
        if let Some((first, rest)) = ids.split_first() {
            self.selected_media = Some(*first);
            self.pool_more = rest.iter().copied().collect();
        }
    }

    /// Ctrl+A over the pool: every item it shows, in its order.
    pub(crate) fn pool_select_all(&mut self) {
        let ids: Vec<MediaId> = self.pool_items().iter().map(|m| m.id).collect();
        self.pool_set_selection(ids);
    }

    /// The pool's selection becomes `ids` (in the pool's order): the first is the main pick.
    fn pool_set_selection(&mut self, ids: Vec<MediaId>) {
        if let Some((first, rest)) = ids.split_first() {
            self.selected_media = Some(*first);
            self.pool_more = rest.iter().copied().collect();
        } else {
            self.selected_media = None;
            self.pool_more.clear();
        }
    }

    /// The drag-selection marquee: every pool clip whose drawn rect meets `rect`.
    pub(crate) fn pool_marquee_select(&mut self, a: Pos2, b: Pos2) {
        let rect = Rect::from_two_pos(a, b);
        // A drag that barely moved is a click on the empty pool: the selection stays.
        if rect.width() < 4.0 && rect.height() < 4.0 {
            return;
        }
        // `pool_item_rects` is in the pool's order already (the draw order).
        let ids: Vec<MediaId> = self
            .pool_item_rects
            .iter()
            .filter(|(_, r)| r.intersects(rect))
            .map(|(id, _)| *id)
            .collect();
        self.pool_set_selection(ids);
    }

    /// The name of the bin the pool shows.
    pub(crate) fn pool_bin_title(&self) -> String {
        let project = self.project();
        match self.pool.bin {
            BinView::Master => None,
            BinView::Bin(id) => project
                .bins
                .iter()
                .find(|b| b.id == id)
                .map(|b| b.name.clone()),
            BinView::Smart(id) => project
                .smart_bins
                .iter()
                .find(|b| b.id == id)
                .map(|b| b.name.clone()),
        }
        .unwrap_or_else(|| "Master".to_string())
    }

    /// Makes a new bin ("Bin 1", "Bin 2"...) and shows it.
    pub(crate) fn new_bin(&mut self) {
        let n = (1..)
            .find(|n| {
                !self
                    .project()
                    .bins
                    .iter()
                    .any(|b| b.name == format!("Bin {n}"))
            })
            .unwrap_or(1);
        if self
            .run(Command::AddBin {
                name: format!("Bin {n}"),
            })
            .is_some()
        {
            if let Some(b) = self.project().bins.last() {
                self.pool.bin = BinView::Bin(b.id);
            }
            self.info("Added a bin: right click a clip to move it in");
        }
    }

    /// Goes to the next bin (Master, the bins, the smart bins, and round again).
    pub(crate) fn next_bin(&mut self) {
        let mut all = vec![BinView::Master];
        all.extend(self.project().bins.iter().map(|b| BinView::Bin(b.id)));
        all.extend(
            self.project()
                .smart_bins
                .iter()
                .map(|b| BinView::Smart(b.id)),
        );
        let at = all.iter().position(|b| *b == self.pool.bin).unwrap_or(0);
        self.pool.bin = all.get(at + 1).copied().unwrap_or(BinView::Master);
        self.info(format!("Showing the {} bin", self.pool_bin_title()));
    }

    /// The right-click menu of a clip in the pool: which bin it is kept in.
    fn media_menu(&mut self, ui: &mut Ui, id: MediaId) {
        let bins: Vec<(u64, String)> = self
            .project()
            .bins
            .iter()
            .map(|b| (b.id, b.name.clone()))
            .collect();
        let current = self.project().media(id).and_then(|m| m.bin);
        ui.menu_button("Move to Bin", |ui| {
            if ui.selectable_label(current.is_none(), "Master").clicked() {
                self.run(Command::SetMediaBin {
                    media: id,
                    bin: None,
                });
                ui.close();
            }
            for (b, name) in &bins {
                if ui.selectable_label(current == Some(*b), name).clicked() {
                    self.run(Command::SetMediaBin {
                        media: id,
                        bin: Some(*b),
                    });
                    ui.close();
                }
            }
        });
        if ui.button("New Bin with This Clip").clicked() {
            self.new_bin();
            if let Some(b) = self.project().bins.last().map(|b| b.id) {
                self.run(Command::SetMediaBin {
                    media: id,
                    bin: Some(b),
                });
            }
            ui.close();
        }
        if ui.button("Insert at Playhead").clicked() {
            self.insert_media(id);
            ui.close();
        }
        if ui.button("New Multicam Clip...").clicked() {
            self.open_new_multicam();
            ui.close();
        }
        self.relink_entry(ui);
    }

    /// "Relink Missing Media" in a menu. Off when nothing is missing, so a click always does
    /// something: the same rule as the button in Media Management.
    fn relink_entry(&mut self, ui: &mut Ui) {
        let missing = self.missing_media().len();
        let label = if missing == 0 {
            "Relink Missing Media".to_string()
        } else {
            format!("Relink {missing} Missing Media...")
        };
        let button = ui.add_enabled(missing > 0, egui::Button::new(label));
        if missing == 0 {
            button.clone().on_disabled_hover_text("Every media file is where the project says it is");
        }
        if button.clicked() {
            self.relink_missing(ui.ctx());
            ui.close();
        }
    }

    /// The right-click menu of the empty part of the pool: what can be done with no clip chosen.
    pub(crate) fn pool_background_menu(&mut self, ui: &mut Ui) {
        if ui.button("Import Media...").clicked() {
            self.do_act(ui.ctx(), crate::menu::Act::ImportMedia);
            ui.close();
        }
        if ui.button("New Bin").clicked() {
            self.new_bin();
            ui.close();
        }
        self.relink_entry(ui);
    }

    pub(crate) fn pool_grid(&mut self, ui: &mut Ui, ctx: &Context) {
        // Right-clicking the empty part of the pool: the clips drawn over this take their own
        // right-click first, so this only answers where there is no clip. A drag on it is the
        // selection marquee, as in Resolve.
        self.pool_item_rects.clear();
        let background = ui.interact(
            ui.max_rect(),
            ui.id().with("pool_background"),
            Sense::click_and_drag(),
        );
        background.context_menu(|ui| self.pool_background_menu(ui));
        // A click on the empty part of the pool clears the choice, as Resolve's does; a drag
        // there is the marquee and does not count as a click.
        if background.clicked() {
            self.pool_set_selection(Vec::new());
        }
        if self.pool.searching {
            ui.horizontal(|ui| {
                ui.label("Search");
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.pool.search)
                        .hint_text("Clip name")
                        .desired_width(ui.available_width() - 30.0),
                );
                if std::mem::take(&mut self.pool.focus_search) {
                    field.request_focus();
                }
                if ui
                    .small_button("x")
                    .on_hover_text("Close the search")
                    .clicked()
                {
                    self.pool.searching = false;
                    self.pool.search.clear();
                }
            });
        }
        let items: Vec<(MediaId, String, MediaItem)> = self
            .pool_items()
            .into_iter()
            .map(|m| (m.id, m.name.clone(), m))
            .collect();
        if items.is_empty() {
            if !self.pool.search.is_empty() {
                ui.label(egui::RichText::new("No clips match").color(theme::TEXT_DIM));
            }
            self.pool_marquee_tick(&background, ui);
            return;
        }
        if self.pool.view == PoolView::List {
            self.pool_list(ui, &items);
            self.pool_marquee_tick(&background, ui);
            return;
        }
        let textures: Vec<Option<TextureId>> = {
            let Self {
                pool,
                cache,
                media_generation,
                session,
                ..
            } = self;
            items
                .iter()
                .map(|(_, _, item)| {
                    pool.thumb(ctx, session.project(), item, cache, *media_generation)
                })
                .collect()
        };
        let scale = 0.7 + 0.9 * self.pool.zoom.clamp(0.0, 1.0);
        let thumb = THUMB * scale;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for ((id, name, item), texture) in items.iter().zip(textures) {
                        let (rect, response) = ui.allocate_exact_size(
                            vec2(thumb.x + 8.0, thumb.y + 28.0),
                            Sense::click_and_drag(),
                        );
                        // Clips scrolled out of view are not drawn.
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        self.pool_item_rects.push((*id, rect));
                        let painter = ui.painter_at(rect);
                        let selected = self.pool_is_selected(*id);
                        let picture = Rect::from_min_size(rect.min + vec2(4.0, 4.0), thumb);
                        painter.rect_filled(picture, 3.0, Color32::from_rgb(20, 20, 23));
                        if let Some(texture) = texture {
                            painter.image(
                                texture,
                                picture,
                                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        if matches!(item.source, MediaSource::Audio { .. }) {
                            crate::icons::paint(
                                &painter,
                                picture.center(),
                                crate::icons::Icon::PageAudio,
                                Color32::from_rgb(150, 215, 205),
                            );
                        }
                        // As in the reference: an orange edge for the chosen clip, its name
                        // centred under the picture, shortened to fit.
                        let edge = if selected {
                            egui::Stroke::new(2.0, Color32::from_rgb(232, 120, 60))
                        } else if response.hovered() {
                            egui::Stroke::new(1.0, Color32::from_rgb(110, 110, 116))
                        } else {
                            egui::Stroke::new(1.0, theme::LINE)
                        };
                        painter.rect_stroke(picture, 3.0, edge, StrokeKind::Outside);
                        let shown = if name.chars().count() > 13 {
                            format!("{}...", name.chars().take(10).collect::<String>())
                        } else {
                            name.clone()
                        };
                        crate::i18n::paint_text(&painter,
                            egui::pos2(picture.center().x, picture.bottom() + 6.0),
                            egui::Align2::CENTER_TOP,
                            shown,
                            crate::theme::regular(14.0),
                            Color32::from_rgb(176, 176, 182),
                        );
                        if response.drag_started() {
                            if !self.pool_is_selected(*id) {
                                self.pool_select_only(*id);
                            }
                            self.pool_drag = Some((*id, texture));
                            response.dnd_set_drag_payload(*id);
                        }
                        if response.clicked() {
                            let mods = ui.input(|i| i.modifiers);
                            if mods.command {
                                self.pool_toggle(*id);
                            } else if mods.shift {
                                self.pool_select_range(*id);
                            } else {
                                self.pool_select_only(*id);
                            }
                        }
                        if response.double_clicked() {
                            self.insert_media(*id);
                        }
                        let facts = self
                            .media_facts
                            .get(id)
                            .map(|f| f.summary())
                            .filter(|t| !t.is_empty())
                            .map_or(String::new(), |t| format!("\n{t}"));
                        let response = response.on_hover_text(format!(
                            "{name}{facts}\nDouble-click to add at the playhead, or drag to the timeline"
                        ));
                        response.context_menu(|ui| self.media_menu(ui, *id));
                    }
                });
            });
        self.pool_marquee_tick(&background, ui);
    }

    /// Advances the drag-selection marquee one frame. Runs after the clips are drawn, so
    /// `pool_item_rects` holds this frame's rects and clips enter the selection as the
    /// rectangle reaches them.
    fn pool_marquee_tick(&mut self, background: &egui::Response, ui: &mut Ui) {
        // The pointer positions are global; the pool's rects are in its layer's coordinates
        // (the Media page draws the pool scaled), so both ends are brought into it.
        let to_layer = |p: Pos2| {
            ui.ctx()
                .layer_transform_from_global(ui.layer_id())
                .map_or(p, |t| t * p)
        };
        if background.drag_started() {
            self.pool_marquee = ui
                .input(|i| i.pointer.press_origin())
                .map(to_layer);
        }
        if background.dragged() {
            if let (Some(a), Some(b)) = (
                self.pool_marquee,
                ui.input(|i| i.pointer.interact_pos()).map(to_layer),
            ) {
                self.pool_marquee_select(a, b);
            }
        }
        if background.drag_stopped() {
            self.pool_marquee = None;
        }
        self.draw_pool_marquee(ui);
    }

    /// The drag-selection rectangle, while a marquee drag on the pool's empty part lasts.
    fn draw_pool_marquee(&self, ui: &mut Ui) {
        let to_layer = |p: Pos2| {
            ui.ctx()
                .layer_transform_from_global(ui.layer_id())
                .map_or(p, |t| t * p)
        };
        let (Some(a), Some(b)) = (
            self.pool_marquee,
            ui.input(|i| i.pointer.interact_pos()).map(to_layer),
        ) else {
            return;
        };
        // A marquee left over from a drag that ended elsewhere (a page switch mid-drag)
        // is not drawn: there is no button down to move it.
        if !ui.input(|i| i.pointer.primary_down()) {
            return;
        }
        let rect = Rect::from_two_pos(a, b);
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(70, 140, 240, 40));
        painter.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, Color32::from_rgb(120, 175, 250)),
            StrokeKind::Inside,
        );
    }

    /// The floating preview of a pool clip being dragged: its thumbnail under the pointer,
    /// with a badge when the drag carries the whole selection.
    pub(crate) fn paint_pool_drag(&self, ctx: &Context) {
        let Some((id, texture)) = self.pool_drag else {
            return;
        };
        let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("pool_drag_preview"),
        ));
        let size = vec2(132.0, 74.0);
        let rect = Rect::from_min_size(pos + vec2(14.0, 14.0), size);
        painter.rect_filled(rect, 4.0, Color32::from_black_alpha(200));
        let picture = rect.shrink(2.0);
        painter.rect_filled(picture, 2.0, Color32::from_rgb(20, 20, 23));
        if let Some(texture) = texture {
            painter.image(
                texture,
                picture,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        painter.rect_stroke(
            picture,
            2.0,
            Stroke::new(1.5, Color32::from_rgb(232, 120, 60)),
            StrokeKind::Outside,
        );
        let name = self
            .project()
            .media(id)
            .map_or_else(|| "?".to_owned(), |m| m.name.clone());
        let shown = if name.chars().count() > 16 {
            format!("{}...", name.chars().take(13).collect::<String>())
        } else {
            name
        };
        crate::i18n::paint_text(
            &painter,
            pos2(picture.center().x, picture.bottom() + 2.0),
            egui::Align2::CENTER_TOP,
            shown,
            theme::regular(12.0),
            Color32::from_rgb(220, 220, 224),
        );
        let count = if self.pool_is_selected(id) {
            self.pool_more.len() + usize::from(self.selected_media.is_some())
        } else {
            1
        };
        if count > 1 {
            let badge = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(26.0, 16.0));
            painter.rect_filled(badge, 3.0, Color32::from_rgb(232, 120, 60));
            crate::i18n::paint_text(
                &painter,
                badge.center(),
                egui::Align2::CENTER_CENTER,
                format!("+{}", count - 1),
                theme::regular(11.0),
                Color32::BLACK,
            );
        }
    }

    /// The list view: one row per item with its type, length and size.
    fn pool_list(&mut self, ui: &mut Ui, items: &[(MediaId, String, MediaItem)]) {
        let fps = self.project().fps;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("pool_list")
                    .striped(true)
                    .num_columns(4)
                    .min_col_width(60.0)
                    .show(ui, |ui| {
                        for h in ["Clip Name", "Type", "Duration", "Details"] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for (id, name, item) in items {
                            let selected = self.pool_is_selected(*id);
                            let r = ui.selectable_label(selected, name);
                            let r = r.interact(Sense::click_and_drag());
                            // The whole row counts for the marquee, not only the name's width.
                            self.pool_item_rects.push((
                                *id,
                                Rect::from_min_max(
                                    pos2(ui.clip_rect().left(), r.rect.top()),
                                    pos2(ui.clip_rect().right(), r.rect.bottom()),
                                ),
                            ));
                            if r.drag_started() {
                                if !self.pool_is_selected(*id) {
                                    self.pool_select_only(*id);
                                }
                                self.pool_drag = Some((*id, None));
                                r.dnd_set_drag_payload(*id);
                            }
                            if r.clicked() {
                                let mods = ui.input(|i| i.modifiers);
                                if mods.command {
                                    self.pool_toggle(*id);
                                } else if mods.shift {
                                    self.pool_select_range(*id);
                                } else {
                                    self.pool_select_only(*id);
                                }
                            }
                            if r.double_clicked() {
                                self.insert_media(*id);
                            }
                            r.context_menu(|ui| self.media_menu(ui, *id));
                            ui.label(kind_name(&item.source));
                            ui.monospace(item.length.map_or("--".into(), |l| fps.timecode(l)));
                            let facts = self
                                .media_facts
                                .get(id)
                                .map_or(String::new(), |f| f.summary());
                            ui.label(facts);
                            ui.end_row();
                        }
                    });
            });
    }

    pub(crate) fn add_generated(&mut self, name: &str, source: MediaSource) {
        let default_duration = self.project().fps.nominal() * 4;
        if let Some(picasso_core::Outcome::Media(id)) = self.run(Command::AddMedia {
            name: name.to_string(),
            source,
            length: None,
            default_duration,
        }) {
            self.pool_select_only(id);
        }
    }
}
