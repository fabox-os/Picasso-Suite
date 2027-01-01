//! The Effects page (the wand tab): two viewers over a frame ruler, a transport row, a row of
//! effect tools, the node area and the inspector, laid out like the reference screen.
//!
//! Positions are written in pixels of the 2000-pixel-wide reference and scaled to the
//! 1872-point window (`K`). Across the page the bands keep their reference heights; only the
//! viewers and the node area grow or shrink with the window, in the reference's proportions.

#![allow(clippy::too_many_arguments)]

use egui::{pos2, vec2, Align2, Color32, Context, Painter, Pos2, Rect, Sense, Stroke, Ui};
use picasso_core::{ClipId, Command, Effect, EffectKind, MediaId, Project, TrackKind, SpectraBranch, SpectraMergeMode};

use crate::app::StudioApp;
use crate::capture::fit;
use crate::chrome::{Screen, Tool, R};
use crate::icons::Icon;
use crate::menu::Act;
use crate::panels::Split;
use crate::theme;

/// Points per reference pixel.
const K: f32 = 0.936;

const BAR: Color32 = Color32::from_rgb(34, 33, 38);
const VIEWER: Color32 = Color32::from_rgb(26, 26, 26);
const PANEL: Color32 = Color32::from_rgb(41, 40, 47);
const LINE: Color32 = Color32::from_rgb(16, 16, 19);
const TEXT: Color32 = Color32::from_rgb(214, 214, 218);
const GREY: Color32 = Color32::from_rgb(150, 150, 154);
const ICON: Color32 = Color32::from_rgb(120, 120, 124);
const FIELD: Color32 = Color32::from_rgb(31, 31, 31);

/// Reference rows kept for the page's own bands.
const VIEW_TOP: f32 = 146.0;
const VIEW_BOTTOM: f32 = 548.0;
const NODES_TOP: f32 = 800.0;
const NODES_BOTTOM: f32 = 1049.0;
/// The top of the page bar in the reference.
const PAGE_BAR: f32 = 1087.0;

/// Points per reference pixel for widths and radii, and for text and icons: Resolve at 1080p
/// draws the page about two thirds the size of the older reference.
const Q: f32 = 0.64 * R;
const SZ: f32 = 0.68 * R;

/// Where the older reference's columns land on Resolve's at 1080p (x, in its pixels): the
/// viewers and the page's full-width bars...
const COLUMNS: [(f32, f32); 4] = [
    (3.0, 0.0),
    (675.0, 749.0),
    (1347.0, 1497.0),
    (2000.0, 1919.0),
];
/// ...the bar over the viewers...
const HEADER_X: [(f32, f32); 24] = [
    (3.0, 0.0),
    (12.0, 11.0),
    (75.0, 51.0),
    (126.0, 84.0),
    (237.0, 154.0),
    (259.0, 168.0),
    (557.0, 677.0),
    (585.0, 693.0),
    (644.0, 731.0),
    (675.0, 749.0),
    (704.0, 774.0),
    (754.0, 799.0),
    (805.0, 831.0),
    (842.0, 855.0),
    (879.0, 880.0),
    (915.0, 903.0),
    (996.0, 1123.0),
    (1086.0, 1192.0),
    (1122.0, 1216.0),
    (1207.0, 1270.0),
    (1277.0, 1315.0),
    (1316.0, 1340.0),
    (1347.0, 1497.0),
    (2000.0, 1919.0),
];
/// ...the transport row...
const TRANSPORT_X: [(f32, f32); 19] = [
    (3.0, 0.0),
    (29.0, 22.0),
    (67.0, 46.0),
    (106.0, 71.0),
    (122.0, 85.0),
    (162.0, 108.0),
    (201.0, 132.0),
    (237.0, 154.0),
    (540.0, 665.0),
    (592.0, 698.0),
    (642.0, 729.0),
    (690.0, 760.0),
    (743.0, 794.0),
    (803.0, 832.0),
    (1209.0, 1410.0),
    (1262.0, 1442.0),
    (1316.0, 1477.0),
    (1347.0, 1497.0),
    (2000.0, 1919.0),
];
/// ...and the row of tools.
const TOOLS_X: [(f32, f32); 23] = [
    (3.0, 0.0),
    (37.0, 182.0),
    (100.0, 222.0),
    (162.5, 262.0),
    (225.5, 302.0),
    (303.5, 352.0),
    (368.5, 393.0),
    (432.0, 434.0),
    (492.5, 473.0),
    (573.0, 523.0),
    (636.0, 563.0),
    (696.5, 603.0),
    (760.0, 643.0),
    (825.5, 684.0),
    (904.5, 735.0),
    (968.0, 775.0),
    (1031.0, 815.0),
    (1093.0, 855.0),
    (1156.0, 895.0),
    (1237.5, 946.0),
    (1298.5, 986.0),
    (1347.0, 1497.0),
    (2000.0, 1919.0),
];
/// The older reference's rows that land on Resolve's (y, in its pixels): the viewer bar, the
/// viewers, the ruler to the tool row, the node area and the status line.
const ROWS: [(f32, f32); 6] = [
    (107.0, 40.0),
    (146.0, 70.0),
    (548.0, 550.0),
    (800.0, 715.0),
    (1049.0, 980.0),
    (1087.0, 1005.0),
];
/// The inspector's rows: it is a column of fixed height rows in Resolve.
const INSPECTOR_ROWS: [(f32, f32); 15] = [
    (107.0, 43.0),
    (126.0, 55.0),
    (145.0, 67.0),
    (176.0, 83.0),
    (231.0, 119.0),
    (284.0, 153.0),
    (341.0, 190.0),
    (373.0, 210.0),
    (425.0, 243.0),
    (464.0, 268.0),
    (504.0, 293.0),
    (556.0, 327.0),
    (604.0, 358.0),
    (1049.0, 980.0),
    (1087.0, 1005.0),
];

fn piece(map: &[(f32, f32)], v: f32) -> f32 {
    for w in map.windows(2) {
        let ((a0, b0), (a1, b1)) = (w[0], w[1]);
        if v <= a1 {
            return b0 + (v - a0) / (a1 - a0) * (b1 - b0);
        }
    }
    let (a, b) = map[map.len() - 1];
    b + (v - a)
}

/// A drawing surface that takes reference pixels.
struct Fx<'a> {
    p: &'a Painter,
    s: &'a Screen,
    /// Whether it draws in the inspector, whose columns and rows are its own.
    ins: bool,
}

impl<'a> Fx<'a> {
    fn new(p: &'a Painter, s: &'a Screen) -> Self {
        Fx { p, s, ins: false }
    }
    /// The same surface for the inspector.
    fn inspector(&self) -> Fx<'a> {
        Fx {
            p: self.p,
            s: self.s,
            ins: true,
        }
    }
    /// A point given in pixels of Resolve at 1080p: its 965 rows of body fill the window's.
    fn rv(&self, x: f32, y: f32) -> Pos2 {
        let (x, y) = self.rv_points(x, y);
        self.s.p(x, y)
    }
    /// `rv` as the screen's own points, before the dividers move them.
    fn rv_points(&self, x: f32, y: f32) -> (f32, f32) {
        let vf = (self.s.h - 46.8 - 92.0).max(300.0) / 965.0;
        (x * R, 92.0 + (y - 40.0) * vf)
    }
    fn rrect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        self.s
            .between(self.rv_points(x0, y0), self.rv_points(x1, y1))
    }
    fn at(&self, x: f32, y: f32) -> Pos2 {
        let (x, y) = self.at_points(x, y);
        self.s.p(x, y)
    }
    /// `at` as the screen's own points, before the dividers move them.
    fn at_points(&self, x: f32, y: f32) -> (f32, f32) {
        if self.ins {
            return self.rv_points(1498.0 + (x - 1350.0) * 0.648, piece(&INSPECTOR_ROWS, y));
        }
        let map = if (107.0..=146.0).contains(&y) {
            &HEADER_X[..]
        } else if (627.0..=680.0).contains(&y) {
            &TRANSPORT_X[..]
        } else if (682.0..=760.0).contains(&y) {
            &TOOLS_X[..]
        } else {
            &COLUMNS[..]
        };
        self.rv_points(piece(map, x), piece(&ROWS, y))
    }
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        self.s
            .between(self.at_points(x0, y0), self.at_points(x1, y1))
    }
    fn band(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color32) {
        self.p.rect_filled(self.rect(x0, y0, x1, y1), 0.0, c);
    }
    fn text(&self, x: f32, y: f32, align: Align2, text: &str, width: f32, c: Color32, bold: bool) {
        crate::i18n::paint_text(
            &self.p,
            self.at(x, y),
            align,
            text,
            fit(self.p, text, width * Q * self.shrink(x, y), bold),
            c,
        );
    }
    /// How much smaller than usual text and icons at a reference point are drawn: as much as
    /// the dividers squeezed the panel there, so they stay inside it.
    fn shrink(&self, x: f32, y: f32) -> f32 {
        let (x, y) = self.at_points(x, y);
        self.s.shrink(x, y)
    }
    /// Text at a fixed size in points.
    fn label(&self, x: f32, y: f32, align: Align2, text: &str, size: f32, c: Color32, bold: bool) {
        let size = size * SZ * self.shrink(x, y);
        let font = if bold {
            theme::semibold(size)
        } else {
            theme::regular(size)
        };
        crate::i18n::paint_text(&self.p, self.at(x, y), align, text, font, c);
    }
    fn line(&self, a: (f32, f32), b: (f32, f32), w: f32, c: Color32) {
        let ends = self
            .s
            .segment(self.at_points(a.0, a.1), self.at_points(b.0, b.1));
        self.p.line_segment(ends, Stroke::new(w, c));
    }
    fn vline(&self, x: f32, y0: f32, y1: f32, c: Color32) {
        self.line((x, y0), (x, y1), 1.0, c);
    }
    fn icon(&self, x: f32, y: f32, icon: Icon, c: Color32, size: f32) {
        let size = size * SZ * self.shrink(x, y);
        crate::icons::paint_scaled(self.p, self.at(x, y), icon, c, size);
    }
    fn chevron(&self, x: f32, y: f32, c: Color32) {
        let c0 = self.at(x, y);
        let u = SZ;
        self.p.add(egui::Shape::line(
            vec![
                c0 + egui::vec2(-7.0 * u, -4.0 * u),
                c0 + egui::vec2(0.0, 3.5 * u),
                c0 + egui::vec2(7.0 * u, -4.0 * u),
            ],
            Stroke::new(1.3, c),
        ));
    }
    fn dots(&self, x: f32, y: f32, c: Color32) {
        let c0 = self.at(x, y);
        for dx in [-11.0, 0.0, 11.0] {
            self.p
                .circle_filled(c0 + egui::vec2(dx * SZ, 0.0), 3.0 * SZ, c);
        }
    }
    fn field(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let r = self.rect(x0, y0, x1, y1);
        self.p.rect_filled(r, 2.0, FIELD);
        self.p
            .rect_stroke(r, 2.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    }
}

/// The real serial picture-processing graph for the active video clip. Its effect nodes are
/// views of the existing ordered stack, never a second model or a second DSP path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum FxNode {
    #[default]
    MediaIn,
    Grade,
    Split,
    Merge,
    Effect(usize),
    OpenFx(usize),
    OpenFxPanel,
    Transform,
    MediaOut,
}

#[derive(Clone)]
struct FxClip {
    id: ClipId,
    media: MediaId,
    name: String,
    start: u64,
    duration: u64,
    source_frame: u64,
    enabled: bool,
    grade_count: usize,
    grade_active: bool,
    transform_active: bool,
    effects: Vec<Effect>,
    branch: Option<SpectraBranch>,
    openfx: Vec<(String, bool)>,
}

#[derive(Clone)]
struct ToolPicker {
    clip: ClipId,
    query: String,
}

#[derive(Clone)]
struct FxSourcePicture {
    key: (u64, u64, u64, MediaId, u64, u64),
    texture: egui::TextureHandle,
}

fn node_selection_id(epoch: u64, clip: ClipId) -> egui::Id {
    egui::Id::new(("spectra_selected_node", epoch, clip.0))
}
fn picker_id(epoch: u64) -> egui::Id {
    egui::Id::new(("spectra_tool_picker", epoch))
}

/// Layout is derived from the exact stored branch boundaries, including empty pass-through
/// lanes. Each edge represents a real processing dependency, not just a visual connection.
fn spectra_layout(sequence:&[FxNode],branch:Option<&SpectraBranch>)->(std::collections::HashMap<FxNode,(usize,u8)>,Vec<(FxNode,FxNode,u8)>,usize) {
    let mut positions=std::collections::HashMap::new();let mut edges=Vec::new();
    let serial:Vec<_>=sequence.iter().copied().filter(|n|!matches!(n,FxNode::Split|FxNode::Merge)).collect();
    let Some(b)=branch else {for (col,node) in serial.iter().copied().enumerate(){positions.insert(node,(col,1));if col>0{edges.push((serial[col-1],node,1));}}return (positions,edges,serial.len());};
    let prefix=&serial[..2+b.start];let suffix=&serial[2+b.end..];
    for (col,node) in prefix.iter().copied().enumerate(){positions.insert(node,(col,1));if col>0{edges.push((prefix[col-1],node,1));}}
    let split_col=prefix.len();positions.insert(FxNode::Split,(split_col,1));if let Some(&last)=prefix.last(){edges.push((last,FxNode::Split,1));}
    let merge_col=split_col+1+(b.split-b.start).max(b.end-b.split).max(1);
    positions.insert(FxNode::Merge,(merge_col,1));
    for (from,to,row) in [(b.start,b.split,0),(b.split,b.end,2)] {
        let mut last=FxNode::Split;
        for (i,index) in (from..to).enumerate(){let node=FxNode::Effect(index);positions.insert(node,(split_col+1+i,row));edges.push((last,node,row));last=node;}
        edges.push((last,FxNode::Merge,row));
    }
    let mut last=FxNode::Merge;
    for (i,node) in suffix.iter().copied().enumerate(){positions.insert(node,(merge_col+1+i,1));edges.push((last,node,1));last=node;}
    (positions,edges,merge_col+1+suffix.len())
}

/// Shortens `text` to `max` characters with an ellipsis.
fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max.saturating_sub(3)).collect();
        format!("{cut}...")
    }
}

impl StudioApp {
    fn fx_clip(&self) -> Option<FxClip> {
        let id = self
            .current_clip()
            .filter(|id| {
                self.project()
                    .clip(*id)
                    .is_some_and(|(t, _)| t.kind == TrackKind::Video)
            })
            .or_else(|| {
                self.project()
                    .tracks
                    .iter()
                    .rev()
                    .filter(|t| t.kind == TrackKind::Video)
                    .find_map(|t| Project::clip_at(t, self.playhead))
                    .map(|c| c.id)
            })?;
        let (_, clip) = self.project().clip(id)?;
        let name = self
            .project()
            .media(clip.media)
            .map_or_else(|| clip.name.clone(), |m| m.name.clone());
        Some(FxClip {
            id,
            media: clip.media,
            name,
            start: clip.start,
            duration: clip.duration.max(1),
            source_frame: clip.source_frame_at(self.playhead),
            enabled: clip.enabled,
            grade_count: 1 + clip.nodes.len(),
            grade_active: clip.is_graded(),
            transform_active: !clip.transform_at(self.playhead).is_identity()
                || !clip.stabilization.analyzed_transforms.is_empty()
                || !clip.tracking_data.is_empty(),
            effects: clip.effects.clone(),
            branch: clip.spectra_branch.clone().filter(|b|b.is_valid(&clip.effects)),
            openfx: clip
                .ofx_effects
                .iter()
                .map(|e| (e.identifier.clone(), e.enabled))
                .collect(),
        })
    }

    fn selected_fx_node(&self, ctx: &Context, clip: &FxClip) -> FxNode {
        match ctx
            .data(|d| d.get_temp::<FxNode>(node_selection_id(self.epoch, clip.id)))
            .unwrap_or_default()
        {
            FxNode::Effect(index) if index >= clip.effects.len() => FxNode::MediaIn,
            FxNode::OpenFx(index) if index >= clip.openfx.len() => FxNode::OpenFxPanel,
            FxNode::Split | FxNode::Merge if clip.branch.is_none() => FxNode::Grade,
            node => node,
        }
    }

    fn select_fx_node(&self, ctx: &Context, clip: ClipId, node: FxNode) {
        ctx.data_mut(|d| d.insert_temp(node_selection_id(self.epoch, clip), node));
        // A selected effect always exposes its actual settings, not the previous node's tab.
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("spectra_animation_tab"), false));
    }

    pub(crate) fn show_compositing_nodes(&mut self, _ctx: &Context) {
        if self.page == crate::app::Page::Effects {
            return;
        }
        if let Some((id, start, contains)) = self.target_clip().and_then(|id| {
            self.project()
                .clip(id)
                .filter(|(track, _)| track.kind == TrackKind::Video)
                .map(|(_, c)| (id, c.start, c.contains(self.playhead)))
        }) {
            if !contains {
                self.go_to(start);
            }
            self.selection = Some(id);
        }
        self.go_to_page(crate::app::Page::Effects);
    }

    pub(crate) fn open_compositing_tool(&mut self, ctx: &Context) {
        self.show_compositing_nodes(ctx);
        self.playing = false;
        if let Some(clip) = self.fx_clip() {
            ctx.data_mut(|d| {
                d.insert_temp(
                    picker_id(self.epoch),
                    ToolPicker {
                        clip: clip.id,
                        query: String::new(),
                    },
                )
            });
        } else {
            self.info("Place or select a video clip to add a compositing tool");
        }
    }

    fn add_compositing_effect(&mut self, ctx: &Context, clip: ClipId, kind: EffectKind) {
        let Some(k) = self.fx_clip().filter(|k| k.id == clip) else {
            self.fail("choose a video clip in Spectra first");
            return;
        };
        let effects = &k.effects;
        if effects.len() >= picasso_core::MAX_EFFECTS {
            self.fail("a clip has at most 16 built-in effects");
            return;
        }
        let index = match self.selected_fx_node(ctx, &k) {
            FxNode::MediaIn | FxNode::Grade => 0,
            FxNode::Effect(index) => (index + 1).min(effects.len()),
            _ => effects.len(),
        };
        if self.run(Command::InsertEffect { clip, index, kind }).is_some() {
            self.select_fx_node(ctx, clip, FxNode::Effect(index));
            self.info(format!("Added {} to composition", kind.label()));
        }
    }

    fn move_compositing_effect(&mut self, ctx: &Context, clip: ClipId, index: usize, delta: isize) {
        let Some(effects) = self.project().clip(clip).map(|(_, c)| c.effects.clone()) else {
            return;
        };
        let next = index.saturating_add_signed(delta);
        if index >= effects.len() || next >= effects.len() || index == next {
            return;
        }
        if self.run(Command::SwapEffects {clip,first:index,second:next}).is_some() {
            self.select_fx_node(ctx, clip, FxNode::Effect(next));
        }
    }

    fn delete_compositing_effect(&mut self, ctx: &Context, clip: ClipId, index: usize) {
        if self.run(Command::RemoveEffect { clip, index }).is_some() {
            let len = self
                .project()
                .clip(clip)
                .map_or(0, |(_, c)| c.effects.len());
            self.select_fx_node(
                ctx,
                clip,
                if len == 0 {
                    FxNode::Grade
                } else {
                    FxNode::Effect(index.min(len - 1))
                },
            );
        }
    }

    fn compositing_tool_dialog(&mut self, ctx: &Context) {
        let id = picker_id(self.epoch);
        let Some(mut picker) = ctx.data(|d| d.get_temp::<ToolPicker>(id)) else {
            return;
        };
        if self.fx_clip().is_none_or(|clip| clip.id != picker.clip) {
            ctx.data_mut(|d| d.remove::<ToolPicker>(id));
            return;
        }
        let mut open = true;
        let mut chosen = None;
        let mut openfx = false;
        egui::Window::new("Add compositing tool")
            .id(id.with("window")) .open(&mut open).collapsible(false).resizable(true)
            .default_size(vec2(410.0, 360.0)).show(ctx, |ui| {
                ui.label(egui::RichText::new("Add to the active serial composition").strong());
                ui.weak("Tools are inserted after the selected built-in node. Media, Color and Transform use the existing shared project settings.");
                ui.add(egui::TextEdit::singleline(&mut picker.query).hint_text("Search video effects…").desired_width(f32::INFINITY));
                let query = picker.query.to_lowercase();
                egui::ScrollArea::vertical().id_salt("spectra_tool_results").max_height(280.0).show(ui, |ui| {
                    for kind in EffectKind::ALL.iter().copied().filter(|kind| kind.label().to_lowercase().contains(&query)) {
                        if ui.selectable_label(false, kind.label()).clicked() { chosen = Some(kind); }
                    }
                });
                ui.separator();
                if ui.add_enabled(cfg!(not(target_arch = "wasm32")), egui::Button::new("Native OpenFX filters…")).on_hover_text("Native desktop only").clicked() { openfx = true; }
            });
        if let Some(kind) = chosen {
            self.add_compositing_effect(ctx, picker.clip, kind);
        }
        if openfx {
            self.select_fx_node(ctx, picker.clip, FxNode::OpenFxPanel);
        }
        if chosen.is_some() || openfx || !open {
            ctx.data_mut(|d| d.remove::<ToolPicker>(id));
        } else {
            ctx.data_mut(|d| d.insert_temp(id, picker));
        }
    }

    /// Draw the active clip's source, rather than a blank MediaIn half-viewer. The normal raw
    /// source renderer is reused and its native OFX bypass prevents a UI-thread native worker.
    fn fx_source_texture(&self, ctx: &Context, clip: &FxClip) -> Option<egui::TextureId> {
        let id = egui::Id::new("spectra_source_picture");
        let key = (
            self.epoch,
            self.session.revision(),
            self.media_generation,
            clip.media,
            clip.source_frame,
            self.cache.source_generation(),
        );
        let mut previous = ctx.data(|d| d.get_temp::<FxSourcePicture>(id));
        if let Some(picture) = &previous {
            if picture.key == key {
                return Some(picture.texture.id());
            }
        }
        let item = self.project().media(clip.media)?;
        let (w, h) = (self.project().width.max(1), self.project().height.max(1));
        let scale = 640.0 / w.max(h) as f32;
        let frame = picasso_render::render_media_frame(
            self.project(),
            item,
            &self.cache.for_source_viewer(),
            clip.source_frame,
            ((w as f32 * scale) as u32).max(16),
            ((h as f32 * scale) as u32).max(16),
        )
        .ok()?;
        let image = crate::viewer::color_image(&frame);
        let texture = if let Some(mut old) = previous.take() {
            old.texture.set(image, egui::TextureOptions::LINEAR);
            old.texture
        } else {
            ctx.load_texture(
                "spectra_source_picture",
                image,
                egui::TextureOptions::LINEAR,
            )
        };
        let result = texture.id();
        ctx.data_mut(|d| d.insert_temp(id, FxSourcePicture { key, texture }));
        Some(result)
    }

    /// The first toolbar of the Effects page.
    pub(crate) fn effects_toolbar1(&mut self, ui: &mut Ui, ctx: &Context, s: &Screen, y: f32) {
        // (x in reference pixels, icon, hint, size, colour)
        let dim = Color32::from_rgb(62, 62, 66);
        let tools: [(f32, Icon, &str, f32, Color32); 10] = [
            (42.0, Icon::ChevronBox, "Toolbar", 0.85, dim),
            (129.0, Icon::PhotoMusic, "Import media", 1.05, theme::ICON),
            (211.0, Icon::Wand, "Effects library", 0.95, theme::ICON),
            (290.0, Icon::ClipFrame, "Clips", 0.95, theme::ICON),
            (
                369.0,
                Icon::NodeTree,
                "Nodes",
                1.0,
                Color32::from_rgb(210, 210, 214),
            ),
            (1643.0, Icon::Spline, "Spline", 0.95, theme::ICON),
            (1726.0, Icon::Diamonds3, "Keyframes", 1.0, theme::ICON),
            (1803.0, Icon::LabelTag, "Metadata", 0.95, theme::ICON),
            (1883.0, Icon::Tools, "Inspector", 0.82, theme::WHITE),
            (1962.0, Icon::MonitorUp, "Viewer", 0.95, theme::ICON),
        ];
        for (x, icon, hint, size, color) in tools {
            let tool = Tool::new(hint).size(size).color(color);
            if self.tool(ui, s.p(x * K, y), icon, tool).clicked() {
                match icon {
                    Icon::PhotoMusic => self.import_dialog(ctx),
                    Icon::Wand => self.open_compositing_tool(ctx),
                    Icon::NodeTree => self.show_compositing_nodes(ctx),
                    Icon::Tools => self.show_compositing_nodes(ctx),
                    Icon::Spline | Icon::Diamonds3 => {
                        self.show_compositing_nodes(ctx);
                        ctx.data_mut(|d| {
                            d.insert_temp(egui::Id::new("spectra_animation_tab"), true)
                        });
                    }
                    Icon::LabelTag => {
                        if let Some(k) = self.fx_clip() {
                            self.select_fx_node(ctx, k.id, FxNode::MediaIn);
                        }
                    }
                    Icon::ClipFrame => self.go_to_page(crate::app::Page::Edit),
                    Icon::MonitorUp => { self.workspace_toolbar_action("Source viewer"); },
                    _ => { self.workspace_toolbar_action(hint); },
                }
            }
        }
    }

    pub(crate) fn effects_page(&mut self, ui: &mut Ui, ctx: &Context, s: &Screen) {
        let painter = ui.painter().clone();
        // The dividers: between the two viewers, between the viewers and the node area (the
        // ruler, transport and tool rows move with it), and before the inspector.
        let splits = {
            let c = Fx::new(&painter, s);
            let (left, right) = (c.at(3.0, VIEW_TOP).x, c.at(2000.0, VIEW_TOP).x);
            let inspector = c.at(1347.0, VIEW_TOP).x;
            [
                Split::column(
                    "fx viewers",
                    s,
                    c.at(675.0, 107.0),
                    c.at(675.0, VIEW_BOTTOM),
                    left,
                    inspector,
                ),
                Split::row(
                    "fx nodes",
                    s,
                    c.at(3.0, VIEW_BOTTOM),
                    c.at(1347.0, VIEW_BOTTOM),
                    c.at(3.0, VIEW_TOP).y,
                    c.at(3.0, NODES_BOTTOM).y,
                )
                .keeping(c.at(3.0, NODES_TOP).y - c.at(3.0, VIEW_BOTTOM).y),
                Split::column(
                    "fx inspector",
                    s,
                    c.at(1347.0, 107.0),
                    c.at(1347.0, NODES_BOTTOM),
                    left,
                    right,
                ),
            ]
        };
        let warped = self.warped(s, &splits);
        let s = &warped;
        let c = Fx::new(&painter, s);
        let inspector = 1350.0;
        let clip = self.fx_clip();

        // ---- the viewer headers (107 to 143) and the viewers
        c.band(3.0, 107.0, 2000.0, 146.0, BAR);
        c.band(3.0, 143.0, 2000.0, 146.0, LINE);
        self.viewer_header(&c, 0.0);
        if clip.is_some() {
            self.output_header(&c);
        } else {
            self.viewer_header(&c, 677.0);
        }
        c.band(3.0, VIEW_TOP, inspector, VIEW_BOTTOM, VIEWER);
        if let Some(k) = clip.as_ref() {
            let area = c.rect(5.0, VIEW_TOP, 672.0, VIEW_BOTTOM).shrink(8.0);
            let aspect = self.project().width as f32 / self.project().height.max(1) as f32;
            if let Some(texture) = self.fx_source_texture(ctx, k) {
                let size = if area.width() / area.height().max(1.0) > aspect {
                    vec2(area.height() * aspect, area.height())
                } else {
                    vec2(area.width(), area.width() / aspect)
                };
                c.p.image(
                    texture,
                    Rect::from_center_size(area.center(), size),
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            c.p.text(
                area.left_top() + vec2(4.0, 4.0),
                Align2::LEFT_TOP,
                "MediaIn · raw source",
                theme::regular(11.0),
                theme::WHITE,
            );
            // The right viewer shows the actual full timeline composition at the playhead.
            let area = c.rect(677.0, VIEW_TOP, inspector - 2.0, VIEW_BOTTOM);
            let aspect = self.project().width as f32 / self.project().height.max(1) as f32;
            let shown = self
                .viewer
                .paint(ui, area, aspect, VIEWER, true, self.overlays);
            let clipped = c.p.with_clip_rect(area);
            crate::i18n::paint_text(
                &clipped,
                pos2(shown.center().x, shown.top() - 12.0),
                Align2::CENTER_CENTER,
                format!(
                    "Timeline output: {} × {} · RGBA8",
                    self.project().width,
                    self.project().height
                ),
                theme::regular(16.0 * SZ),
                Color32::from_rgb(170, 170, 176),
            );
        }
        c.band(672.0, 107.0, 675.0, VIEW_BOTTOM, LINE);

        // ---- the frame ruler (548 to 599) and the range bar (600 to 626)
        c.band(3.0, 548.0, inspector, 599.0, Color32::from_rgb(28, 28, 31));
        c.band(3.0, 548.0, inspector, 551.0, LINE);
        c.band(3.0, 590.0, inspector, 599.0, BAR);
        let frames = clip.as_ref().map_or(1000, |k| k.duration);
        let (x0, x1) = (5.0, 1343.0);
        let per_frame = (x1 - x0) / frames as f32;
        let step = [
            10u64, 25, 50, 100, 200, 500, 1000, 2000, 5000, 10_000, 50_000,
        ]
        .into_iter()
        .find(|s| *s as f32 * per_frame >= 48.0)
        .unwrap_or(100_000);
        let mut f = 0;
        while f < frames {
            let x = x0 + f as f32 * per_frame;
            if f > 0 {
                c.line((x, 557.0), (x, 591.0), 1.0, Color32::from_rgb(74, 74, 80));
            }
            c.label(
                x + 5.0,
                573.0,
                Align2::LEFT_CENTER,
                &f.to_string(),
                14.5,
                Color32::from_rgb(140, 140, 146),
                false,
            );
            f += step;
        }
        c.band(3.0, 553.0, 6.5, 597.0, Color32::from_rgb(200, 72, 36));
        c.band(
            1341.5,
            553.0,
            1345.0,
            597.0,
            Color32::from_rgb(176, 146, 64),
        );
        if let Some(k) = &clip {
            // The playhead in the clip, and a click or drag on the ruler moves it.
            let at = self.playhead.saturating_sub(k.start).min(k.duration - 1);
            let x = x0 + at as f32 * per_frame;
            c.line((x, 551.0), (x, 598.0), 2.0, Color32::from_rgb(222, 64, 52));
            let r = ui.interact(
                c.rect(x0, 551.0, x1, 598.0),
                ui.id().with("fx_ruler"),
                Sense::click_and_drag(),
            );
            if r.clicked() || r.dragged() {
                if let Some(p) = r.interact_pointer_pos() {
                    let left = c.at(x0, 0.0).x;
                    let right = c.at(x1, 0.0).x;
                    let f = ((p.x - left) / (right - left)).clamp(0.0, 1.0);
                    self.playing = false;
                    self.go_to(k.start + (f * (k.duration - 1) as f32) as u64);
                }
            }
        }
        c.band(3.0, 599.0, inspector, 627.0, BAR);
        c.band(3.0, 598.0, inspector, 600.0, LINE);
        c.p.rect_filled(
            c.rect(3.0, 612.0, 1342.0, 623.0),
            5.0,
            Color32::from_rgb(91, 95, 100),
        );

        // ---- the transport row (627 to 680)
        c.band(3.0, 627.0, inspector, 680.0, BAR);
        self.effects_transport(ui, ctx, &c, clip.as_ref());
        c.band(3.0, 680.0, inspector, 682.0, LINE);

        // ---- the tool row (682 to 760)
        c.band(3.0, 682.0, inspector, 760.0, BAR);
        self.effects_tools(ui, &c);
        c.band(3.0, 760.0, inspector, 762.0, LINE);

        // ---- the node area (762 to 1049)
        c.band(3.0, 762.0, inspector, 799.0, BAR);
        c.text(
            12.0,
            779.0,
            Align2::LEFT_CENTER,
            "Nodes",
            54.0,
            theme::WHITE,
            true,
        );
        c.p.rect_filled(c.rrect(1459.0, 686.0, 1460.0, 713.0), 0.0, LINE);
        for dx in [-8.0, 0.0, 8.0] {
            c.p.circle_filled(c.rv(1479.0 + dx, 700.0), 1.6 * R, GREY);
        }
        c.band(3.0, 798.0, inspector, NODES_TOP, LINE);
        c.band(3.0, NODES_TOP, inspector, NODES_BOTTOM, PANEL);
        let grid = Color32::from_rgb(37, 36, 43);
        for n in 0..19 {
            let x = 42.0 + 82.8 * n as f32;
            c.p.line_segment([c.rv(x, 715.0), c.rv(x, 980.0)], Stroke::new(1.0, grid));
        }
        for n in 0..6 {
            let y = 731.5 + 54.0 * n as f32;
            c.p.line_segment([c.rv(0.0, y), c.rv(1497.0, y)], Stroke::new(1.0, grid));
        }
        if let Some(k) = &clip {
            self.fx_nodes(ui, &c, k);
        } else {
            c.p.text(
                c.rect(3.0, NODES_TOP, inspector, NODES_BOTTOM).center(),
                Align2::CENTER_CENTER,
                "Select a video clip to build a composition",
                theme::regular(14.0),
                GREY,
            );
        }

        // ---- the inspector (1350 to the right edge, 107 to 1049)
        self.effects_inspector(ui, &c.inspector(), inspector, clip.as_ref());
        c.band(1347.0, 107.0, 1350.0, NODES_BOTTOM, LINE);

        // ---- the status line over the page bar (1049 to 1087)
        c.band(3.0, NODES_BOTTOM, 2000.0, PAGE_BAR, BAR);
        c.band(3.0, NODES_BOTTOM, 2000.0, 1051.0, LINE);
        if clip.is_some() {
            c.label(
                1180.0,
                1068.0,
                Align2::CENTER_CENTER,
                &format!("Timeline: {:.3} fps", self.project().fps.as_f64()),
                16.0,
                GREY,
                false,
            );
        }
        c.text(
            1990.0,
            1068.0,
            Align2::RIGHT_CENTER,
            &format!(
                "Cache: {:.1} MiB{}",
                self.render_cache.memory_bytes() as f64 / (1024.0 * 1024.0),
                if self.render_cache.memory_enabled() {
                    ""
                } else {
                    " · OFF"
                }
            ),
            116.0,
            GREY,
            false,
        );
        self.dividers(ui, s, &splits);
        self.compositing_tool_dialog(ctx);
    }

    /// Controls for exactly the selected graph stage. Intrinsic effects and transformation
    /// widgets are the same controls used on Edit. Color uses its full native node editor.
    fn fx_node_settings(&mut self, ui: &mut Ui, ctx: &Context, clip: &FxClip, modifiers: bool) {
        let node = self.selected_fx_node(ctx, clip);
        match node {
            FxNode::MediaIn => {
                ui.heading("MediaIn");
                ui.label(&clip.name);
                ui.weak(format!(
                    "{} frames · source frame {}",
                    clip.duration, clip.source_frame
                ));
                if modifiers {
                    ui.weak("The input is source media, not an animated tool.");
                    return;
                }
                let mut enabled = clip.enabled;
                if ui.checkbox(&mut enabled, "Enable clip").changed() {
                    self.run(Command::SetClipEnabled {
                        clip: clip.id,
                        enabled,
                    });
                }
                if ui.button("Match source frame in Edit").clicked() {
                    self.match_frame_to_source();
                    self.go_to_page(crate::app::Page::Edit);
                }
            }
            FxNode::Grade => {
                ui.heading("Color grade");
                ui.label(format!("{} grading node(s)", clip.grade_count));
                ui.weak("The same color graph runs here before the video effects.");
                if ui.button("Open Color workspace").clicked() {
                    self.go_to_page(crate::app::Page::Color);
                }
            }
            FxNode::Split | FxNode::Merge => self.spectra_branch_settings(ui,ctx,clip),
            FxNode::Effect(index) => {
                let Some(mut effect)=self.project().clip(clip.id).and_then(|(_,c)|c.effect_at(index,self.playhead))else{return;};
                ui.heading(effect.kind.label());
                let before=effect;
                if modifiers {
                    self.native_effect_animation_controls(ui,clip.id,index,&mut effect);
                    if effect!=before{self.commit_animated_effect(ctx,clip.id,index,before,effect);}
                    return;
                }
                ui.checkbox(&mut effect.enabled,"Enable node");
                self.built_in_effect_parameters(ui,clip.id,index,&mut effect);
                if effect!=before{self.commit_animated_effect(ctx,clip.id,index,before,effect);}
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(index > 0, egui::Button::new("← Earlier"))
                        .clicked()
                    {
                        self.move_compositing_effect(ctx, clip.id, index, -1);
                    }
                    if ui
                        .add_enabled(index + 1 < clip.effects.len(), egui::Button::new("Later →"))
                        .clicked()
                    {
                        self.move_compositing_effect(ctx, clip.id, index, 1);
                    }
                });
                if ui.button("Remove node").clicked() {
                    self.delete_compositing_effect(ctx, clip.id, index);
                }
            }
            FxNode::OpenFx(_) | FxNode::OpenFxPanel => {
                ui.heading("Native OpenFX");
                self.openfx_controls(ui, ctx, clip.id);
            }
            FxNode::Transform => {
                ui.weak("Picture placement after the grade and effects. The diamonds create timeline keyframes.");
                if let Some(mut transform) = self
                    .project()
                    .clip(clip.id)
                    .map(|(_, c)| c.transform_at(self.playhead))
                {
                    self.transform_controls(ui, ctx, clip.id, &mut transform);
                }
            }
            FxNode::MediaOut => {
                ui.heading("MediaOut");
                ui.label(format!(
                    "{} × {} · {:.3} fps",
                    self.project().width,
                    self.project().height,
                    self.project().fps.as_f64()
                ));
                ui.weak("The whole timeline composition, including the other video tracks, is shown in the right viewer and sent to Deliver.");
                if ui.button("Open Deliver workspace").clicked() {
                    self.go_to_page(crate::app::Page::Deliver);
                }
            }
        }
    }

    /// The right viewer's bar while it shows the output: fit, channels, the output node, the
    /// look-up table and the region.
    fn output_header(&self, c: &Fx) {
        let sep = |x: f32| c.vline(x, 107.0, 143.0, LINE);
        c.label(704.0, 125.0, Align2::LEFT_CENTER, "Fit", 17.5, TEXT, false);
        c.chevron(754.0, 125.0, GREY);
        sep(775.0);
        c.icon(805.0, 125.0, Icon::ViewerA, ICON, 1.15);
        c.chevron(842.0, 125.0, GREY);
        c.icon(879.0, 125.0, Icon::ViewerInset, ICON, 1.15);
        c.chevron(915.0, 125.0, GREY);
        sep(937.0);
        c.label(
            996.0,
            125.0,
            Align2::CENTER_CENTER,
            "MediaOut1",
            18.5,
            theme::WHITE,
            true,
        );
        sep(1057.0);
        c.icon(1086.0, 125.0, Icon::ViewerFrame, ICON, 0.95);
        c.chevron(1122.0, 125.0, GREY);
        c.label(
            1207.0,
            125.0,
            Align2::CENTER_CENTER,
            "Default",
            17.5,
            GREY,
            false,
        );
        c.chevron(1277.0, 125.0, GREY);
        c.p.circle_filled(
            c.at(1316.0, 125.0),
            9.0 * SZ,
            Color32::from_rgb(110, 110, 116),
        );
        c.line((1344.0, 120.0), (1348.0, 125.0), 1.2, GREY);
        c.line((1344.0, 130.0), (1348.0, 125.0), 1.2, GREY);
    }

    fn create_spectra_branch(&mut self,ctx:&Context,k:&FxClip) {
        let len=k.effects.len();
        let branch=(0..len).find_map(|start| {
            for end in [(start+2).min(len),start+1] {
                let b=SpectraBranch{start,split:start+1,end,mode:SpectraMergeMode::Crossfade,mix:50.0};
                if b.is_valid(&k.effects){return Some(b);}
            }
            None
        });
        let Some(branch)=branch else { self.fail("No eligible spatial built-in effect to branch. Temporal effects stay serial.");return;};
        if self.run(Command::SetSpectraBranch{clip:k.id,branch:Some(branch)}).is_some(){self.select_fx_node(ctx,k.id,FxNode::Merge);}
    }

    fn spectra_branch_settings(&mut self,ui:&mut Ui,ctx:&Context,k:&FxClip) {
        let Some(mut branch)=k.branch.clone() else { return; };
        let before=branch.clone();
        ui.heading("Split / Merge");
        ui.label("Both branches receive the same input picture; their outputs are merged before the serial suffix.");
        ui.weak("One empty branch passes the input through. Temporal effects and native OpenFX remain serial.");
        let len=k.effects.len();
        // User-facing choices use named effects, not internal zero-based boundary indices.
        let title=|i:usize| format!("{} · {}",i+1,k.effects[i].kind.label());
        ui.label("First included effect");
        egui::ComboBox::from_id_salt("spectra_branch_first").selected_text(title(branch.start)).show_ui(ui,|ui| {
            for i in 0..=branch.split.min(branch.end-1) {let mut candidate=branch;candidate.start=i;if candidate.is_valid(&k.effects){ui.selectable_value(&mut branch.start,i,title(i));}}
        });
        ui.label("Branch B starts at");
        let split_name=if branch.split==branch.end {"Pass-through B".into()} else if branch.split==branch.start {format!("{} (A passes through)",title(branch.split))} else {title(branch.split)};
        egui::ComboBox::from_id_salt("spectra_branch_split").selected_text(split_name).show_ui(ui,|ui| {
            for i in branch.start..=branch.end {let name=if i==branch.end{"Pass-through B".into()}else if i==branch.start{format!("{} (A passes through)",title(i))}else{title(i)};ui.selectable_value(&mut branch.split,i,name);}
        });
        ui.label("Last included effect");
        egui::ComboBox::from_id_salt("spectra_branch_last").selected_text(title(branch.end-1)).show_ui(ui,|ui| {
            for end in (branch.start+1).max(branch.split)..=len {let mut candidate=branch;candidate.end=end;if candidate.is_valid(&k.effects){ui.selectable_value(&mut branch.end,end,title(end-1));}}
        });
        for (name,range,color) in [("Branch A",branch.start..branch.split,Color32::from_rgb(112,177,200)),("Branch B",branch.split..branch.end,Color32::from_rgb(200,143,109))] {
            ui.colored_label(color,name);
            let chain=range.map(|i|k.effects[i].kind.label()).collect::<Vec<_>>().join(" → ");
            ui.weak(if chain.is_empty(){"Input pass-through".to_owned()}else{chain});
        }
        ui.separator();
        egui::ComboBox::from_id_salt("spectra_merge_mode").selected_text(branch.mode.label()).show_ui(ui,|ui| {for mode in SpectraMergeMode::ALL{ui.selectable_value(&mut branch.mode,mode,mode.label());}});
        ui.add(egui::Slider::new(&mut branch.mix,0.0..=100.0).suffix("%").text("Branch B mix"));
        if branch != before {
            if branch.is_valid(&k.effects) { self.run_gesture(ctx,Command::SetSpectraBranch{clip:k.id,branch:Some(branch)}); }
            else {ui.colored_label(Color32::from_rgb(230,151,92),"This range includes an unsupported stage.");}
        }
        if ui.button("Return to serial composition").clicked(){self.run(Command::SetSpectraBranch{clip:k.id,branch:None});self.select_fx_node(ctx,k.id,FxNode::Grade);}
    }

    /// Draw the exact clip-processing order as a horizontally scrollable graph. Node order
    /// changes are edits to the real effect stack and are immediately reflected in the viewer.
    fn fx_nodes(&mut self, ui: &mut Ui, c: &Fx, k: &FxClip) {
        let ctx = ui.ctx().clone();
        let selected = self.selected_fx_node(&ctx, k);
        let mut nodes = vec![
            (
                FxNode::MediaIn,
                "MediaIn".to_string(),
                k.name.clone(),
                k.enabled,
            ),
            (
                FxNode::Grade,
                "Color".into(),
                format!("{} node(s)", k.grade_count),
                k.grade_active,
            ),
        ];
        for (i, e) in k.effects.iter().enumerate() {
            nodes.push((
                FxNode::Effect(i),
                e.kind.label().into(),
                format!("Effect {}", i + 1),
                e.enabled,
            ));
        }
        for (i, (identifier, enabled)) in k.openfx.iter().enumerate() {
            let name = identifier.rsplit('.').next().unwrap_or(identifier);
            nodes.push((FxNode::OpenFx(i), name.into(), "OpenFX".into(), *enabled));
        }
        nodes.push((
            FxNode::Transform,
            "Transform".into(),
            "Placement".into(),
            k.transform_active,
        ));
        nodes.push((
            FxNode::MediaOut,
            "MediaOut".into(),
            "Timeline composite".into(),
            true,
        ));
        if let Some(b)= &k.branch {
            nodes.push((FxNode::Split,"Split".into(),"Branch A / B".into(),true));
            nodes.push((FxNode::Merge,"Merge".into(),b.mode.label().into(),true));
        }
        let sequence:Vec<_>=nodes.iter().map(|n|n.0).collect();
        let (positions,edges,columns)=spectra_layout(&sequence,k.branch.as_ref());
        let area = c.rect(3.0, NODES_TOP, 1345.0, NODES_BOTTOM).shrink(7.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(area);
            ui.horizontal(|ui| {
                crate::dialog::compact(ui);
                ui.label(
                    egui::RichText::new(if k.branch.is_some(){crate::dialog::tr("BRANCHED COMPOSITION")} else {crate::dialog::tr("SERIAL COMPOSITION")})
                        .strong()
                        .size(11.0)
                        .color(GREY),
                );
                if ui.small_button(crate::dialog::tr("+ Add tool…")).clicked() { self.open_compositing_tool(&ctx); }
                if ui.add_enabled(!k.effects.is_empty(),egui::Button::new(if k.branch.is_some(){crate::dialog::tr("Edit merge…")}else{crate::dialog::tr("+ Split / Merge")}).small()).on_hover_text("Run two independent built-in effect branches on the same input").clicked() {
                    if k.branch.is_some() {self.select_fx_node(&ctx,k.id,FxNode::Merge);} else {self.create_spectra_branch(&ctx,k);}
                }
                if ui
                    .add_enabled(
                        cfg!(not(target_arch = "wasm32")),
                        egui::Button::new("OpenFX…").small(),
                    )
                    .on_hover_text("Native desktop only")
                    .clicked()
                {
                    self.select_fx_node(&ctx, k.id, FxNode::OpenFxPanel);
                }
                ui.weak(format!(
                    "{} effect(s) · select a node to edit",
                    k.effects.len() + k.openfx.len()
                ));
            });
            let height = ui.available_height().clamp(74.0, 130.0);
            egui::ScrollArea::horizontal()
                .id_salt(("spectra_graph_scroll", k.id.0))
                .max_height(height)
                .show(ui, |ui| {
                    let node_width = 132.0;
                    let gap = 31.0;
                    let (canvas, _) = ui.allocate_exact_size(
                        vec2(
                            columns as f32 * (node_width + gap) - gap + 16.0,
                            height - 14.0,
                        ),
                        Sense::hover(),
                    );
                    let painter = ui.painter_at(canvas);
                    let h = if k.branch.is_some() {((canvas.height()-12.0)/2.0).clamp(28.0,44.0)}else{(canvas.height()-12.0).clamp(42.0,58.0)};
                    let rect_for=|node:FxNode| {
                        let (col,row)=positions[&node];
                        let x=canvas.left()+8.0+col as f32*(node_width+gap);
                        let y=match row {0=>canvas.top()+3.0,2=>canvas.bottom()-h-3.0,_=>canvas.top()+(canvas.height()-h)*0.5};
                        Rect::from_min_size(pos2(x,y),vec2(node_width,h))
                    };
                    for (from,to,lane) in &edges {
                        let a=rect_for(*from);let b=rect_for(*to);
                        let start=pos2(a.right(),a.center().y);let end=pos2(b.left(),b.center().y);
                        let mid=(start.x+end.x)*0.5;
                        let accent=match *lane {0=>Color32::from_rgb(112,177,200),2=>Color32::from_rgb(200,143,109),_=>Color32::from_rgb(201,170,75)};
                        let points=if *from==FxNode::Split&&*to==FxNode::Merge {
                            let y=if *lane==0{canvas.top()+3.0}else{canvas.bottom()-3.0};
                            vec![start,pos2(start.x+8.0,start.y),pos2(start.x+8.0,y),pos2(end.x-8.0,y),pos2(end.x-8.0,end.y),end]
                        }else{vec![start,pos2(mid,start.y),pos2(mid,end.y),end]};
                        painter.add(egui::Shape::line(points,Stroke::new(1.5,accent)));
                        painter.add(egui::Shape::convex_polygon(vec![end,end-vec2(6.0,3.5),end-vec2(6.0,-3.5)],accent,Stroke::NONE));
                    }
                    for (node,title,subtitle,active) in &nodes {
                        let rect=rect_for(*node);
                        let response = ui
                            .interact(rect, ui.id().with(("spectra_node", *node)), Sense::click())
                            .on_hover_text(format!("{title} — {subtitle}"));
                        let accent = match node {
                            FxNode::MediaIn | FxNode::MediaOut => Color32::from_rgb(91, 150, 201),
                            FxNode::Grade => Color32::from_rgb(188, 119, 154),
                            FxNode::Split | FxNode::Merge => Color32::from_rgb(155,191,167),
                            FxNode::OpenFx(_) => Color32::from_rgb(103, 173, 149),
                            FxNode::Transform => Color32::from_rgb(157, 146, 209),
                            _ => Color32::from_rgb(211, 162, 94),
                        };
                        let fill = if selected == *node || response.hovered() {
                            Color32::from_rgb(60, 59, 65)
                        } else {
                            Color32::from_rgb(44, 43, 50)
                        };
                        painter.rect_filled(rect, 5.0, fill);
                        painter.rect_filled(
                            Rect::from_min_max(
                                rect.min + vec2(4.0, 4.0),
                                pos2(rect.right() - 4.0, rect.top() + 7.0),
                            ),
                            2.0,
                            if *active { accent } else { GREY },
                        );
                        painter.rect_stroke(
                            rect,
                            5.0,
                            Stroke::new(
                                if selected == *node { 2.0 } else { 1.0 },
                                if selected == *node {
                                    theme::WHITE
                                } else {
                                    Color32::from_rgb(79, 78, 87)
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        painter.text(
                            pos2(rect.center().x, if h<37.0 {rect.center().y+1.0}else{rect.top()+17.0}),
                            Align2::CENTER_CENTER,
                            shorten(title, 21),
                            theme::semibold(12.0),
                            if *active { TEXT } else { GREY },
                        );
                        if h>=37.0 { painter.text(
                            pos2(rect.center().x, rect.bottom() - 10.0),
                            Align2::CENTER_CENTER,
                            if !*active && matches!(node, FxNode::Effect(_) | FxNode::OpenFx(_)) {
                                "Bypassed".to_string()
                            } else {
                                shorten(subtitle, 22)
                            },
                            theme::regular(10.0),
                            GREY,
                        ); }
                        if response.clicked() || response.secondary_clicked() {
                            self.select_fx_node(&ctx, k.id, *node);
                        }
                        if response.double_clicked() && *node == FxNode::Grade {
                            self.go_to_page(crate::app::Page::Color);
                        }
                        response.context_menu(|ui| {
                            match *node {
                                FxNode::Effect(index) => {
                                    if ui.button(if *active { "Bypass node" } else { "Enable node" }).clicked() {
                                        if let Some(mut effect) = self.project().clip(k.id).and_then(|(_,clip)|clip.effects.get(index)).copied() {
                                            effect.enabled = !effect.enabled;
                                            self.run(Command::SetEffect{clip:k.id,index,effect});
                                        }
                                        ui.close();
                                    }
                                    if ui.add_enabled(index>0,egui::Button::new("Move earlier")).clicked() { self.move_compositing_effect(&ctx,k.id,index,-1);ui.close(); }
                                    if ui.add_enabled(index+1<k.effects.len(),egui::Button::new("Move later")).clicked() { self.move_compositing_effect(&ctx,k.id,index,1);ui.close(); }
                                    if ui.button("Insert tool after node…").clicked() {self.select_fx_node(&ctx,k.id,*node);self.open_compositing_tool(&ctx);ui.close();}
                                    ui.separator();
                                    if ui.button("Remove this effect").clicked() { self.delete_compositing_effect(&ctx,k.id,index);ui.close(); }
                                }
                                FxNode::Grade => { if ui.button("Open Color workspace").clicked() {self.go_to_page(crate::app::Page::Color);ui.close();} }
                                FxNode::MediaIn => { if ui.button("Match source frame in Edit").clicked() {self.match_frame_to_source();self.go_to_page(crate::app::Page::Edit);ui.close();} }
                                _ => { ui.label("Select the node for its Inspector controls"); }
                            }
                        });
                    }
                });
        });
    }

    /// The bar over one viewer: zoom, channel and overlay menus, the frame and the menu.
    fn viewer_header(&self, c: &Fx, x0: f32) {
        let off = x0 - if x0 > 0.0 { 2.0 } else { 0.0 };
        let sep = |x: f32| c.vline(off + x, 107.0, 143.0, LINE);
        c.text(
            off + 12.0,
            125.0,
            Align2::LEFT_CENTER,
            "100%",
            44.0,
            TEXT,
            false,
        );
        c.chevron(off + 75.0, 125.0, GREY);
        sep(97.0);
        c.icon(off + 126.0, 125.0, Icon::ViewerA, ICON, 1.15);
        c.chevron(off + 162.0, 125.0, GREY);
        c.icon(off + 200.0, 125.0, Icon::ViewerInset, ICON, 1.15);
        c.chevron(off + 237.0, 125.0, GREY);
        sep(259.0);
        sep(557.0);
        c.icon(off + 585.0, 125.0, Icon::ViewerFrame, GREY, 1.1);
        sep(615.0);
        c.dots(off + 644.0, 125.0, GREY);
    }

    fn effects_transport(&mut self, ui: &mut Ui, ctx: &Context, c: &Fx, clip: Option<&FxClip>) {
        let (last, here) = match clip {
            Some(k) => (
                k.duration - 1,
                self.playhead.saturating_sub(k.start).min(k.duration - 1),
            ),
            None => (1000, 0),
        };
        c.field(29.0, 640.0, 106.0, 669.0);
        c.label(67.0, 654.0, Align2::CENTER_CENTER, "0.0", 17.5, TEXT, false);
        c.field(122.0, 640.0, 201.0, 669.0);
        c.label(
            162.0,
            654.0,
            Align2::CENTER_CENTER,
            &format!("{last}.0"),
            17.5,
            TEXT,
            false,
        );
        c.icon(237.0, 654.0, Icon::Speaker, theme::WHITE, 0.85);
        let buttons: [(f32, Icon, Act, Color32); 6] = [
            (540.0, Icon::ToStart, Act::GoFirst, GREY),
            (592.0, Icon::PlayReverse, Act::PreviousFrame, GREY),
            (642.0, Icon::Stop, Act::Stop, GREY),
            (690.0, Icon::Play, Act::TogglePlay, GREY),
            (743.0, Icon::ToEnd, Act::GoLast, GREY),
            (
                803.0,
                Icon::Loop,
                Act::ToggleLoop,
                Color32::from_rgb(226, 60, 50),
            ),
        ];
        for (x, icon, act, color) in buttons {
            let color = if icon == Icon::Play && self.playing {
                theme::WHITE
            } else {
                color
            };
            c.icon(x, 654.0, icon, color, 0.95);
            let r = ui.interact(
                c.rect(x - 22.0, 630.0, x + 22.0, 678.0),
                ui.id().with(("fx_transport", x as i32)),
                Sense::click(),
            );
            if r.clicked() {
                self.do_act(ctx, act);
            }
        }
        c.field(1209.0, 634.0, 1316.0, 670.0);
        c.label(
            1262.0,
            652.0,
            Align2::CENTER_CENTER,
            &format!("{here}.0"),
            21.0,
            TEXT,
            false,
        );
    }

    fn effects_tools(&mut self, ui: &mut Ui, c: &Fx) {
        // (x in reference pixels, icon, name)
        let tools: [(f32, Icon, &str); 20] = [
            (37.0, Icon::FxBackground, "Background"),
            (100.0, Icon::FxNoise, "Fast Noise"),
            (162.5, Icon::FxText, "Text"),
            (225.5, Icon::FxPaint, "Paint"),
            (303.5, Icon::FxParticles, "Color Corrector"),
            (368.5, Icon::FxCurves, "Color Curves"),
            (432.0, Icon::FxBrightness, "Brightness"),
            (492.5, Icon::FxDrop, "Blur"),
            (573.0, Icon::FxMerge, "Merge"),
            (636.0, Icon::FxMergeSplit, "Multi-merge"),
            (696.5, Icon::FxDissolve, "Dissolve"),
            (760.0, Icon::FxMatte, "Matte Soften"),
            (825.5, Icon::FxTransform, "Transform"),
            (904.5, Icon::FxRectMask, "Rectangle mask"),
            (968.0, Icon::FxEllipseMask, "Ellipse mask"),
            (1031.0, Icon::FxPolyMask, "Polygon mask"),
            (1093.0, Icon::FxBSpline, "B-spline mask"),
            (1156.0, Icon::FxWave, "Wave mask"),
            (1237.5, Icon::FxEmitter, "Particle emitter"),
            (1298.5, Icon::FxRender, "Particle render"),
        ];
        for (x, icon, name) in tools {
            let supported = !matches!(
                name,
                "Merge"
                    | "Multi-merge"
                    | "Wave mask"
                    | "Particle render"
            );
            let r = ui
                .interact(
                    c.rect(x - 30.0, 690.0, x + 30.0, 752.0),
                    ui.id().with(("fx_tool", x as i32)),
                    if supported {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                )
                .on_hover_text(if supported {
                    name.into()
                } else {
                    format!("{name} — not available yet")
                });
            let color = if !supported {
                Color32::from_gray(69)
            } else if r.hovered() {
                theme::ICON_HOVER
            } else {
                ICON
            };
            c.icon(x, 721.0, icon, color, 1.12);
            if supported && r.clicked() {
                use crate::menu::Act;
                use picasso_core::EffectKind;
                let ctx = self.ctx.clone();
                match name {
                    "Background" => self.do_act(&ctx, Act::GenerateSolid),
                    "Fast Noise" => {
                        if let Some(k) = self.fx_clip() {
                            self.add_compositing_effect(&ctx, k.id, EffectKind::FastNoise);
                        }
                    }
                    "Text" => self.do_act(&ctx, Act::AddTextPlus),
                    "Blur" => {
                        if let Some(k) = self.fx_clip() {
                            self.add_compositing_effect(&ctx, k.id, EffectKind::GaussianBlur);
                        }
                    }
                    "Dissolve" => self.do_act(&ctx, Act::AddCrossDissolve),
                    "Transform" => {
                        if let Some(k) = self.fx_clip() {
                            self.select_fx_node(&ctx, k.id, FxNode::Transform);
                        }
                    }
                    "Color Corrector" | "Color Curves" => self.go_to_page(crate::app::Page::Color),
                    "Brightness" => {
                        if let Some(k) = self.fx_clip() {
                            self.add_compositing_effect(&ctx, k.id, EffectKind::Brightness);
                        }
                    }
                    "Matte Soften" => {
                        if let Some(k) = self.fx_clip() {
                            self.add_compositing_effect(&ctx, k.id, EffectKind::MatteSoften);
                        }
                    }
                    "Rectangle mask" | "Ellipse mask" => {
                        self.add_window_from_effects(if name == "Rectangle mask" {
                            picasso_color::WindowShape::Linear
                        } else {
                            picasso_color::WindowShape::Circle
                        })
                    }
                    "Particle emitter" => self.do_act(&ctx,Act::AddGenerator(picasso_core::GeneratorKind::Particles)),
                    "Paint" => self.add_window_from_effects(picasso_color::WindowShape::Brush),
                    "Polygon mask" => {
                        self.add_window_from_effects(picasso_color::WindowShape::Polygon)
                    }
                    "B-spline mask" => {
                        self.add_window_from_effects(picasso_color::WindowShape::BSpline)
                    }
                    _ => {},
                }
            }
        }
        for x in [265.0, 533.0, 866.0, 1196.0] {
            c.line((x, 699.0), (x, 743.0), 1.0, Color32::from_rgb(64, 64, 70));
        }
    }

    fn effects_inspector(&mut self, ui: &mut Ui, c: &Fx, x0: f32, clip: Option<&FxClip>) {
        c.band(x0, 107.0, 2000.0, 143.0, BAR);
        c.text(
            1364.0,
            126.0,
            Align2::LEFT_CENTER,
            "Inspector",
            83.0,
            theme::WHITE,
            true,
        );
        c.icon(1921.0, 125.0, Icon::PanelStack, GREY, 0.95);
        c.vline(1950.0, 107.0, 143.0, LINE);
        c.dots(1980.0, 125.0, GREY);
        c.band(x0, 143.0, 2000.0, 145.0, LINE);
        c.band(x0, 145.0, 2000.0, NODES_BOTTOM, PANEL);

        // The two tabs, Tools and Modifiers.
        let id = egui::Id::new("spectra_animation_tab");
        let mut modifiers = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let tabs = [
            (1366.0, 1678.0, "Tools", 45.0),
            (1679.0, 1992.0, "Modifiers", 79.0),
        ];
        let outer = c.rect(1365.0, 158.0, 1993.0, 194.0);
        c.p.rect_filled(outer, 3.0, Color32::from_rgb(35, 34, 39));
        for (i, (a, b, name, width)) in tabs.into_iter().enumerate() {
            let on = (i == 1) == modifiers;
            let r = c.rect(a, 159.0, b, 193.0);
            if on {
                c.p.rect_filled(r, 2.0, Color32::from_rgb(23, 25, 26));
            }
            c.text(
                (a + b) / 2.0,
                176.0,
                Align2::CENTER_CENTER,
                name,
                width,
                if on {
                    theme::WHITE
                } else {
                    Color32::from_rgb(140, 140, 146)
                },
                false,
            );
            if ui
                .interact(r, ui.id().with(("fx_tab", i)), Sense::click())
                .clicked()
            {
                modifiers = i == 1;
            }
        }
        c.p.rect_stroke(outer, 3.0, Stroke::new(1.5, LINE), egui::StrokeKind::Inside);
        c.vline(1678.5, 159.0, 193.0, LINE);
        ui.data_mut(|d| d.insert_temp(id, modifiers));
        if let Some(k) = clip {
            let area = c.rect(1360.0, 202.0, 1990.0, NODES_BOTTOM - 8.0);
            let ctx = ui.ctx().clone();
            ui.scope_builder(egui::UiBuilder::new().max_rect(area.shrink(5.0)), |ui| {
                ui.set_clip_rect(area);
                ui.set_max_width(area.width() - 10.0);
                egui::ScrollArea::vertical()
                    .id_salt(("spectra_inspector", k.id.0))
                    .max_height(area.height() - 10.0)
                    .show(ui, |ui| {
                        self.fx_node_settings(ui, &ctx, k, modifiers);
                    });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Page;
    use egui::{Event, RawInput, Shape};
    use picasso_core::{MediaSource, Outcome};
    use picasso_render::MediaCache;

    fn test_app(ctx: &Context) -> (StudioApp, ClipId) {
        let mut p = Project::new("Spectra tests");
        p.width = 64;
        p.height = 36;
        let track = p.tracks[0].id;
        let Outcome::Media(media) = (Command::AddMedia {
            name: "Color card".into(),
            source: MediaSource::Solid { rgb: [32, 64, 96] },
            length: None,
            default_duration: 20,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!("media")
        };
        let Outcome::Clip(clip) = (Command::AddClip {
            track,
            media,
            start: 0,
            duration: Some(20),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!("clip")
        };
        let mut app = StudioApp::new(ctx);
        app.replace_session(p, None);
        app.manager.open = false;
        app.page = Page::Edit;
        app.selection = Some(clip);
        (app, clip)
    }

    fn image(app: &StudioApp) -> Vec<u8> {
        picasso_render::render_frame(app.project(), &MediaCache::new(), 0, 4, 3)
            .unwrap()
            .rgba
    }

    fn shapes_text(shape: &Shape, clip: Rect, found: &mut Vec<(String, Pos2)>) {
        match shape {
            Shape::Text(t) => {
                let rect = t.visual_bounding_rect();
                if rect.is_positive() && clip.intersects(rect) {
                    found.push((t.galley.job.text.trim().to_owned(), rect.center()));
                }
            }
            Shape::Vec(shapes) => shapes.iter().for_each(|s| shapes_text(s, clip, found)),
            _ => {}
        }
    }
    fn frame(app: &mut StudioApp, ctx: &Context, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let input = RawInput {
            // As eframe does: the size in points follows the scale the app chose, or the layout
            // would move from one frame to the next.
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0) / ctx.pixels_per_point())),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.ui(ui));
        output.textures_delta.clear();
        let mut found = Vec::new();
        for item in &output.shapes {
            shapes_text(&item.shape, item.clip_rect, &mut found);
        }
        found
    }
    fn click(app: &mut StudioApp, ctx: &Context, pos: Pos2) -> Vec<(String, Pos2)> {
        frame(app, ctx, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
        frame(app, ctx, vec![])
    }

    #[test]
    fn spectra_expanded_luma_key_controls_change_matte_and_undo() {
        let _english = crate::i18n::CHANGING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::i18n::set(crate::i18n::Language::English);
        let ctx=Context::default();
        let (mut app,clip)=test_app(&ctx);
        app.do_act(&ctx,Act::ShowCompositingNodes);
        app.add_compositing_effect(&ctx,clip,EffectKind::LumaKey);
        let before=image(&app);
        let mut painted=Vec::new();
        for _ in 0..4 {painted=frame(&mut app,&ctx,vec![]);}
        let pos=painted.iter().find(|(t,_)| t=="Key bright areas instead").map(|(_,pos)|*pos).expect("actual advanced key checkbox");
        click(&mut app,&ctx,pos);
        let effect=app.project().clip(clip).unwrap().1.effects[0];
        assert_eq!(effect.params[1],1.0);
        assert_eq!(effect.params[8],1.0);
        assert_ne!(image(&app),before);
        let json=app.project().to_json().unwrap();
        let saved=Project::from_json(&json).unwrap();
        assert_eq!(saved.clip(clip).unwrap().1.effects[0],effect);
        app.undo();
        assert_eq!(image(&app),before);
    }

    #[test]
    fn spectra_split_merge_button_changes_picture_and_can_undo() {
        let _english=crate::i18n::CHANGING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::i18n::set(crate::i18n::Language::English);
        let ctx=Context::default();let(mut app,clip)=test_app(&ctx);
        app.do_act(&ctx,Act::ShowCompositingNodes);
        app.add_compositing_effect(&ctx,clip,EffectKind::Invert);
        app.add_compositing_effect(&ctx,clip,EffectKind::Brightness);
        let serial=image(&app);
        let mut painted=Vec::new();for _ in 0..4{painted=frame(&mut app,&ctx,vec![]);}
        let pos=painted.iter().find(|(t,_)|t=="+ Split / Merge").map(|(_,pos)|*pos).expect("actual split/merge button");
        let painted=click(&mut app,&ctx,pos);
        let branch=app.project().clip(clip).unwrap().1.spectra_branch.expect("stored branch");
        assert_eq!((branch.start,branch.split,branch.end),(0,1,2));
        assert_ne!(image(&app),serial);
        assert!(painted.iter().any(|(t,_)|t=="Split"));
        assert!(painted.iter().any(|(t,_)|t=="Merge"));
        let restored=Project::from_json(&app.project().to_json().unwrap()).unwrap();assert_eq!(restored.clip(clip).unwrap().1.spectra_branch,Some(branch));
        app.undo();assert!(app.project().clip(clip).unwrap().1.spectra_branch.is_none());assert_eq!(image(&app),serial);
    }

    #[test]
    fn spectra_layout_has_independent_paths_and_real_pass_through() {
        let sequence=[FxNode::MediaIn,FxNode::Grade,FxNode::Effect(0),FxNode::Effect(1),FxNode::Transform,FxNode::MediaOut,FxNode::Split,FxNode::Merge];
        let b=SpectraBranch::new(0,1,2);
        let(pos,edges,_)=spectra_layout(&sequence,Some(&b));
        assert_eq!(pos[&FxNode::Effect(0)].1,0);assert_eq!(pos[&FxNode::Effect(1)].1,2);
        assert!(edges.contains(&(FxNode::Split,FxNode::Effect(0),0)));assert!(edges.contains(&(FxNode::Split,FxNode::Effect(1),2)));
        assert!(!edges.iter().any(|(a,b,_)|*a==FxNode::Effect(0)&&*b==FxNode::Effect(1)));
        let b=SpectraBranch::new(0,2,2);let(_,edges,_)=spectra_layout(&sequence,Some(&b));assert!(edges.contains(&(FxNode::Split,FxNode::Merge,2)));
    }

    #[test]
    fn spectra_nodes_picker_and_inspector_change_the_actual_picture() {
        let _english = crate::i18n::CHANGING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::i18n::set(crate::i18n::Language::English);
        let ctx = Context::default();
        let (mut app, clip) = test_app(&ctx);
        let base = image(&app);
        app.do_act(&ctx, Act::ShowCompositingNodes);
        assert_eq!(app.page, Page::Effects);
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        app.do_act(&ctx, Act::AddCompositingTool);
        let mut picker = ctx
            .data(|d| d.get_temp::<ToolPicker>(picker_id(app.epoch)))
            .unwrap();
        assert_eq!(picker.clip, clip);
        picker.query = "invert".into();
        ctx.data_mut(|d| d.insert_temp(picker_id(app.epoch), picker));
        let mut painted = Vec::new();
        for _ in 0..3 {
            painted = frame(&mut app, &ctx, vec![]);
        }
        let pos = painted
            .iter()
            .find(|(t, _)| t == EffectKind::Invert.label())
            .map(|(_, pos)| *pos)
            .expect("picker shows actual invert result");
        click(&mut app, &ctx, pos);
        assert_eq!(
            app.project().clip(clip).unwrap().1.effects[0].kind,
            EffectKind::Invert
        );
        assert_ne!(image(&app), base);
        app.add_compositing_effect(&ctx, clip, EffectKind::Brightness);
        let before = image(&app);
        assert_eq!(
            app.project()
                .clip(clip)
                .unwrap()
                .1
                .effects
                .iter()
                .map(|e| e.kind)
                .collect::<Vec<_>>(),
            vec![EffectKind::Invert, EffectKind::Brightness]
        );
        let mut painted = frame(&mut app, &ctx, vec![]);
        assert!(painted.iter().any(|(t, _)| t == "MediaIn"));
        assert!(painted.iter().any(|(t, _)| t == "MediaOut"));
        // Clicking the actual Inspector ordering button changes the render order.
        let pos = painted
            .iter()
            .find(|(t, _)| t == "← Earlier")
            .map(|(_, pos)| *pos)
            .expect("inspector move button");
        painted = click(&mut app, &ctx, pos);
        assert_eq!(
            app.project().clip(clip).unwrap().1.effects[0].kind,
            EffectKind::Brightness
        );
        assert_ne!(
            image(&app),
            before,
            "order is real noncommutative pixel processing"
        );
        let pos = painted
            .iter()
            .find(|(t, _)| t == "Enable node")
            .map(|(_, pos)| *pos)
            .expect("live node bypass");
        painted = click(&mut app, &ctx, pos);
        assert!(!app.project().clip(clip).unwrap().1.effects[0].enabled);
        assert_ne!(image(&app), before);
        let pos = painted
            .iter()
            .find(|(t, _)| t == "Remove node")
            .map(|(_, pos)| *pos)
            .expect("live remove button");
        click(&mut app, &ctx, pos);
        assert_eq!(app.project().clip(clip).unwrap().1.effects.len(), 1);
        app.undo();
        assert_eq!(app.project().clip(clip).unwrap().1.effects.len(), 2);
    }
}
