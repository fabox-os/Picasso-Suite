//! The Edit page (the timeline tab), laid out like the reference screen: the bins and the media
//! pool on the left, the source viewer and the timeline viewer side by side, their transport
//! rows, the timeline's tool row, and the timeline with its column of track headers. When the
//! inspector is open it takes the whole right column and the timeline viewer moves to the center
//! one, where the source viewer was; the source viewer is not drawn while it is hidden.
//!
//! Positions are written in pixels of the 2000-pixel-wide reference and scaled to the
//! 1872-point window (`K`). The bars keep their reference heights; the viewers and the tracks
//! share what is left, in the reference's proportions. The dividers between the columns and the
//! one between the viewers and the timeline can be dragged (`crate::panels`).

#![allow(clippy::too_many_arguments)]

use egui::{
    pos2, vec2, Align2, Color32, Context, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui,
    UiBuilder,
};
use picasso_core::{
    BlendMode, ColorGrade, Command, Effect, MediaSource, StabilizationCropMode,
    StabilizationMethod, Transform, MAX_SPEED, MIN_SPEED,
};

use crate::app::StudioApp;
use crate::capture::fit;
use crate::chrome::{Screen, Tool};
use crate::effects_library::has_category_pane;
use crate::icons::Icon;
use crate::menu::Act;
use crate::panels::{divider, Divider, Panels};
use crate::theme;
use crate::timeline::Mode;
use crate::widgets::heading;

/// Points per reference pixel (the older reference's, which the page is written in).
const K: f32 = 0.936;
/// Points per pixel of the older reference for the rows that keep their height; Resolve at
/// 1080p draws them about two thirds the size.
const KY: f32 = 0.61;
/// How much smaller than the older reference text and icons are drawn.
const SZ: f32 = 0.66;
/// Where the columns of the older reference (x) land on Resolve's at 1080p (x, in its pixels):
/// the bins, the media pool, the source viewer and the timeline viewer. The three in the middle
/// move with the dividers.
const COLUMNS: [(f32, f32); 5] = [
    (3.0, 0.0),
    (233.0, 147.0),
    (688.0, 457.0),
    (1348.0, 1186.0),
    (2000.0, 1915.0),
];

/// An x of the older reference as points from the left of the window, with the columns where
/// `columns` puts them.
fn map_x(x: f32, columns: &[(f32, f32); 5]) -> f32 {
    let r = crate::chrome::R;
    if x <= columns[0].0 {
        return (columns[0].1 + (x - columns[0].0) * 0.64) * r;
    }
    for pair in columns.windows(2) {
        let ((a0, b0), (a1, b1)) = (pair[0], pair[1]);
        if x <= a1 {
            return (b0 + (x - a0) / (a1 - a0) * (b1 - b0)) * r;
        }
    }
    let (a, b) = columns[columns.len() - 1];
    (b + (x - a) * 1.12) * r
}

const BG: Color32 = Color32::from_rgb(40, 40, 45);
const TOOLBAR2: Color32 = Color32::from_rgb(30, 30, 34);
const LINE: Color32 = Color32::from_rgb(18, 18, 21);
const TEXT: Color32 = Color32::from_rgb(214, 214, 218);
const GREY: Color32 = Color32::from_rgb(150, 150, 154);
const ICON: Color32 = Color32::from_rgb(118, 118, 122);
const DIM: Color32 = Color32::from_rgb(70, 70, 76);
const RED: Color32 = Color32::from_rgb(222, 64, 52);

/// Reference rows: the end of the second toolbar, the parts that stretch, the page bar.
const TOOLBAR2_END: f32 = 140.0;
const VIEW_TOP: f32 = 186.0;
const VIEW_BOTTOM: f32 = 497.0;
const TRACKS_TOP: f32 = 735.0;
const PAGE_BAR: f32 = 1080.0;

/// The viewers' columns in reference pixels: the center one (the source viewer, or the timeline
/// viewer while the inspector is open) and the right one (the timeline viewer, or the inspector).
const VIEWER_CENTER: (f32, f32) = (690.0, 1348.0);
const VIEWER_RIGHT: (f32, f32) = (1350.0, 2000.0);

/// An x of the timeline viewer's usual column ([`VIEWER_RIGHT`]) as an x of `column`: the viewer
/// draws the same way in the center column when the inspector takes the right one.
fn slot_x(x: f32, column: (f32, f32)) -> f32 {
    let (x0, x1) = column;
    let (u0, u1) = VIEWER_RIGHT;
    x0 + (x - u0) * (x1 - x0) / (u1 - u0)
}

/// A drawing surface that takes reference pixels.
struct Ed<'a> {
    p: &'a Painter,
    s: &'a Screen,
    /// Heights in points of the viewers and of the tracks.
    viewers: f32,
    tracks: f32,
    /// `COLUMNS` with the dividers where the user dragged them.
    columns: [(f32, f32); 5],
}

impl<'a> Ed<'a> {
    fn new(p: &'a Painter, s: &'a Screen, panels: &Panels) -> Self {
        let top = 92.0 + (TOOLBAR2_END - 100.0) * KY;
        let fixed = ((VIEW_TOP - TOOLBAR2_END) + (TRACKS_TOP - VIEW_BOTTOM)) * KY;
        let flex = (s.h - 46.8 - top - fixed).max(160.0);
        let viewers = flex * f32::from(panels.edit_viewers) / 1000.0;
        let mut columns = COLUMNS;
        for (column, x) in columns[1..4].iter_mut().zip(panels.edit_columns) {
            column.1 = f32::from(x);
        }
        Ed {
            p,
            s,
            viewers,
            tracks: flex - viewers,
            columns,
        }
    }
    fn y(&self, r: f32) -> f32 {
        let top = 92.0 + (TOOLBAR2_END - 100.0) * KY;
        let view_top = top + (VIEW_TOP - TOOLBAR2_END) * KY;
        let tracks_top = view_top + self.viewers + (TRACKS_TOP - VIEW_BOTTOM) * KY;
        if r <= TOOLBAR2_END {
            92.0 + (r - 100.0) * KY
        } else if r <= VIEW_TOP {
            top + (r - TOOLBAR2_END) * KY
        } else if r <= VIEW_BOTTOM {
            view_top + (r - VIEW_TOP) / (VIEW_BOTTOM - VIEW_TOP) * self.viewers
        } else if r <= TRACKS_TOP {
            view_top + self.viewers + (r - VIEW_BOTTOM) * KY
        } else {
            tracks_top + (r - TRACKS_TOP) / (PAGE_BAR - TRACKS_TOP) * self.tracks
        }
    }
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.s.p(map_x(x, &self.columns), self.y(y))
    }
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.at(x0, y0), self.at(x1, y1))
    }
    fn band(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color32) {
        self.p.rect_filled(self.rect(x0, y0, x1, y1), 0.0, c);
    }
    /// Text at a fixed size in points.
    fn label(&self, x: f32, y: f32, align: Align2, text: &str, size: f32, c: Color32, bold: bool) {
        let size = size * SZ;
        let font = if bold {
            theme::semibold(size)
        } else {
            theme::regular(size)
        };
        crate::i18n::paint_text(self.p, self.at(x, y), align, text, font, c);
    }
    /// Text sized to fill `width` reference pixels.
    /// Text `width` reference pixels wide, smaller when a divider made its column narrower than
    /// usual, so it stays in its panel.
    fn fitted(&self, x: f32, y: f32, text: &str, width: f32, c: Color32) {
        let (x0, x1) = (x - width / 2.0, x + width / 2.0);
        let now = map_x(x1, &self.columns) - map_x(x0, &self.columns);
        let usual = map_x(x1, &COLUMNS) - map_x(x0, &COLUMNS);
        let shrink = (now / usual.max(1.0)).min(1.0);
        crate::i18n::paint_text(
            self.p,
            self.at(x, y),
            Align2::CENTER_CENTER,
            text,
            fit(self.p, text, width * KY * shrink, false),
            c,
        );
    }
    fn line(&self, a: (f32, f32), b: (f32, f32), w: f32, c: Color32) {
        self.p
            .line_segment([self.at(a.0, a.1), self.at(b.0, b.1)], Stroke::new(w, c));
    }
    fn vline(&self, x: f32, y0: f32, y1: f32) {
        self.line((x, y0), (x, y1), 1.0, LINE);
    }
    fn icon(&self, x: f32, y: f32, icon: Icon, c: Color32, size: f32) {
        crate::icons::paint_scaled(self.p, self.at(x, y), icon, c, size * SZ);
    }
    fn chevron(&self, x: f32, y: f32, c: Color32) {
        let c0 = self.at(x, y);
        let u = SZ;
        self.p.add(Shape::line(
            vec![
                c0 + vec2(-6.0 * u, -3.5 * u),
                c0 + vec2(0.0, 3.0 * u),
                c0 + vec2(6.0 * u, -3.5 * u),
            ],
            Stroke::new(1.3, c),
        ));
    }
    fn dots(&self, x: f32, y: f32, c: Color32) {
        let c0 = self.at(x, y);
        for dx in [-10.0, 0.0, 10.0] {
            self.p.circle_filled(c0 + vec2(dx * SZ, 0.0), 2.8 * SZ, c);
        }
    }
    /// A red playhead flag over a scrub line.
    fn flag(&self, x: f32, y: f32) {
        let c = self.at(x, y);
        self.p.add(Shape::convex_polygon(
            vec![
                c + vec2(-5.0, -6.0),
                c + vec2(5.0, -6.0),
                c + vec2(5.0, 2.0),
                c + vec2(0.0, 7.0),
                c + vec2(-5.0, 2.0),
            ],
            RED,
            Stroke::NONE,
        ));
        self.p.line_segment(
            [c + vec2(0.0, 6.0), c + vec2(0.0, 14.0)],
            Stroke::new(1.5, RED),
        );
    }
}

/// A click area over an icon; returns whether it was clicked.
fn hit(ui: &mut Ui, e: &Ed, id: &str, x: f32, y: f32, half: f32, hint: &str) -> bool {
    let response = ui.interact(
        e.rect(x - half * 1.5, y - 18.0, x + half * 1.5, y + 18.0),
        ui.id().with((id, x as i32, y as i32)),
        Sense::click(),
    );
    // An empty hint would show an empty tooltip box, so only ask for one when there is text.
    let response = if hint.is_empty() {
        response
    } else {
        response.on_hover_text(hint)
    };
    response.clicked()
}

impl StudioApp {
    /// The first toolbar of the Edit page.
    pub(crate) fn edit_toolbar1(&mut self, ui: &mut Ui, s: &Screen, y: f32) {
        // (x in reference pixels, icon, hint, size)
        let tools: [(f32, Icon, &str, f32); 11] = [
            (45.0, Icon::MonitorUp, "Source viewer", 0.9),
            (130.0, Icon::PhotoMusic, "Media Pool", 1.0),
            (211.0, Icon::Wand, "Effects", 0.95),
            (289.0, Icon::ListBullets, "Edit Index", 0.9),
            (370.0, Icon::MusicLines, "Sound Library", 0.95),
            (449.0, Icon::Diamonds, "Keyframes", 0.95),
            (1641.0, Icon::Export, "Quick Export", 0.9),
            (1721.0, Icon::Mixer, "Mixer", 0.95),
            (1801.0, Icon::LabelTag, "Metadata", 0.95),
            (1880.0, Icon::Tools, "Inspector", 0.82),
            (1960.0, Icon::ChevronBox, "Toolbar", 0.85),
        ];
        for (x, icon, hint, size) in tools {
            let color = match icon {
                Icon::Tools if self.inspector_open => theme::WHITE,
                Icon::PhotoMusic if !self.effects_library_open => Color32::from_rgb(200, 200, 204),
                Icon::Wand if self.effects_library_open => theme::WHITE,
                Icon::Diamonds | Icon::ChevronBox => Color32::from_rgb(70, 70, 74),
                _ => theme::ICON,
            };
            let tool = Tool::new(hint).size(size).color(color);
            if self.tool(ui, s.p(x * K, y), icon, tool).clicked() {
                match icon {
                    Icon::PhotoMusic => self.effects_library_open = false,
                    Icon::Wand => self.effects_library_open = !self.effects_library_open,
                    Icon::Export => self.page = crate::app::Page::Deliver,
                    Icon::Mixer => self.page = crate::app::Page::Audio,
                    Icon::Tools => self.inspector_open = !self.inspector_open,
                    Icon::Diamonds => self.inspector_open = true,
                    _ => { self.workspace_toolbar_action(hint); },
                }
            }
        }
    }

    pub(crate) fn edit_page(&mut self, ui: &mut Ui, ctx: &Context, s: &Screen) {
        let painter = ui.painter().clone();
        let e = Ed::new(&painter, s, &self.extra.prefs.panels);
        e.band(3.0, 100.0, 2000.0, PAGE_BAR, BG);

        self.edit_toolbar2(ui, &e);
        if self.effects_library_open {
            let body = e.rect(3.0, TOOLBAR2_END + 1.0, 688.0, PAGE_BAR);
            let split_x = e.at(233.0, TOOLBAR2_END).x;
            self.edit_effects_library(ui, ctx, body, split_x);
        } else {
            self.edit_bins(ui, &e);
            self.edit_pool(ui, ctx, &e);
        }
        if self.inspector_open {
            // The inspector takes the right column: the timeline viewer moves to the center one
            // and the source viewer is not drawn, nor decodes, while it is hidden.
            self.edit_timeline_viewer(ui, ctx, &e, VIEWER_CENTER);
            e.band(1349.0, TOOLBAR2_END + 1.0, 2000.0, 590.0, BG);
            ui.scope_builder(
                UiBuilder::new().max_rect(e.rect(1362.0, 150.0, 1990.0, 586.0)),
                |ui| {
                    // Its own id: the media pool's list is drawn from a sibling scope of this page and
                    // got the same one, so dragging this scroll bar moved the pool's list (and the wheel
                    // did not reach this one).
                    egui::ScrollArea::vertical()
                        .id_salt("edit_inspector_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.inspector(ui, ctx));
                },
            );
        } else {
            self.edit_source_viewer(ui, ctx, &e);
            self.edit_timeline_viewer(ui, ctx, &e, VIEWER_RIGHT);
        }
        e.vline(1348.0, TOOLBAR2_END, 590.0);
        e.vline(1349.0, TOOLBAR2_END, 590.0);
        self.edit_tool_row(ui, ctx, &e);

        // The timeline: the ruler, the tracks and the scroll bar.
        e.line((689.0, 672.0), (2000.0, 672.0), 1.0, LINE);
        ui.scope_builder(
            UiBuilder::new().max_rect(e.rect(690.0, 672.0, 2000.0, PAGE_BAR)),
            |ui| self.timeline_ui(ui, ctx, Mode::Edit),
        );
        e.vline(688.0, TOOLBAR2_END, PAGE_BAR);
        e.vline(689.0, TOOLBAR2_END, PAGE_BAR);
        self.edit_dividers(ui, &e);
    }

    /// The dividers between the bins, the media pool, the source viewer and the timeline viewer,
    /// and the one between the viewers and the timeline. They move on the next frame.
    fn edit_dividers(&mut self, ui: &mut Ui, e: &Ed) {
        let panels = &mut self.extra.prefs.panels;
        let mut save = false;
        let columns = [
            ("edit bins", e.rect(233.0, TOOLBAR2_END, 234.0, PAGE_BAR)),
            ("edit pool", e.rect(688.0, TOOLBAR2_END, 690.0, PAGE_BAR)),
            ("edit viewers", e.rect(1348.0, TOOLBAR2_END, 1350.0, 590.0)),
        ];
        for (i, (id, line)) in columns.into_iter().enumerate() {
            if i == 0
                && self.effects_library_open
                && !has_category_pane(line.left() - e.at(3.0, TOOLBAR2_END).x)
            {
                continue;
            }
            match divider(ui, id, line, false) {
                Divider::Moved(at) => {
                    panels.set_edit_column(i, (at.x - e.s.o.x) / crate::chrome::R)
                }
                Divider::Reset => {
                    panels.set_edit_column(i, f32::from(Panels::default().edit_columns[i]));
                    save = true;
                }
                Divider::Released => save = true,
                Divider::Still => {}
            }
        }
        match divider(
            ui,
            "edit timeline",
            e.rect(689.0, 589.0, 2000.0, 591.0),
            true,
        ) {
            Divider::Moved(at) => {
                // The divider sits a fixed height below the viewers.
                let viewers = at.y - (e.y(590.0) - e.viewers);
                panels.edit_viewers = Panels::share(viewers / (e.viewers + e.tracks));
            }
            Divider::Reset => {
                panels.edit_viewers = Panels::default().edit_viewers;
                save = true;
            }
            Divider::Released => save = true,
            Divider::Still => {}
        }
        if save {
            self.extra.prefs.save();
        }
    }

    fn edit_toolbar2(&mut self, ui: &mut Ui, e: &Ed) {
        e.band(3.0, 100.0, 2000.0, TOOLBAR2_END, TOOLBAR2);
        e.line((3.0, TOOLBAR2_END), (2000.0, TOOLBAR2_END), 1.5, LINE);
        let y = 120.0;
        if self.effects_library_open {
            // The Effects Library takes the media pool's place in the left columns.
            self.effects_library
                .header(ui, e.rect(3.0, 100.0, 688.0, TOOLBAR2_END));
        } else {
            self.edit_pool_toolbar(ui, e, y);
        }
        // The viewers' headers. The inspector takes the right column, so the timeline viewer's
        // header moves to the center one and the source viewer's is not drawn at all.
        e.vline(1348.0, 100.0, TOOLBAR2_END);
        if self.inspector_open {
            self.timeline_viewer_header(ui, e, VIEWER_CENTER);
        } else {
            self.source_viewer_header(ui, e);
            self.timeline_viewer_header(ui, e, VIEWER_RIGHT);
        }
    }

    /// The media pool's controls: the bins, the pool's views and its options.
    fn edit_pool_toolbar(&mut self, ui: &mut Ui, e: &Ed, y: f32) {
        e.icon(26.0, y, Icon::Sidebar, ICON, 0.9);
        e.chevron(62.0, y, GREY);
        e.chevron(106.0, y, DIM);
        e.chevron(140.0, y, DIM);
        e.icon(191.0, y, Icon::Unlink, ICON, 0.85);
        e.icon(248.0, y, Icon::ImportImage, ICON, 0.85);
        e.chevron(285.0, y, GREY);
        e.icon(336.0, y, Icon::Cloud, DIM, 0.9);
        e.label(397.0, y, Align2::CENTER_CENTER, "M...", 17.5, TEXT, true);
        e.icon(461.0, y, Icon::ThumbGrid, theme::WHITE, 0.95);
        e.chevron(492.0, y, GREY);
        e.icon(543.0, y, Icon::Search, GREY, 0.85);
        e.icon(601.0, y, Icon::Sort, GREY, 0.9);
        e.dots(659.0, y, GREY);
        for x in [85.0, 165.0, 215.0, 305.0, 360.0, 430.0, 515.0, 570.0, 628.0] {
            e.vline(x, 100.0, TOOLBAR2_END);
        }
        if hit(ui, e, "edit_tb2", 248.0, y, 20.0, "Import media") {
            self.import_dialog(&self.ctx.clone());
        }
        let planned: [(f32, &str); 10] = [
            (26.0, "Bins sidebar"),
            (106.0, "Previous bin"),
            (140.0, "Next bin"),
            (191.0, "Unlinked media"),
            (336.0, "Cloud media"),
            (397.0, "Media pool view"),
            (461.0, "Thumbnail view"),
            (543.0, "Search media"),
            (601.0, "Sort media"),
            (659.0, "Media pool options"),
        ];
        for (x, name) in planned {
            if name == "Cloud media" { continue; }
            if hit(ui, e, "edit_tb2", x, y, 20.0, name) {
                match name {
                    "Media pool view" | "Search media" | "Sort media" | "Thumbnail view" => { self.pool_tool(name); }
                    "Bins sidebar" => { self.workspace_toolbar_action("Media pool options"); }
                    "Previous bin" => self.previous_media_bin(),
                    "Next bin" => self.next_bin(),
                    "Unlinked media" => self.do_act(&self.ctx.clone(), Act::LinkClips),
                    "Media pool options" => { self.workspace_toolbar_action(name); }
                    _ => {},
                }
            }
        }
    }

    /// The source viewer's header: its view modes, its zoom and its options.
    fn source_viewer_header(&mut self, ui: &mut Ui, e: &Ed) {
        let y = 120.0;
        e.icon(717.0, y, Icon::Photo, ICON, 0.85);
        e.icon(761.0, y, Icon::FilmView, ICON, 0.85);
        e.icon(806.0, y, Icon::StripView, ICON, 0.85);
        e.vline(832.0, 100.0, TOOLBAR2_END);
        e.label(
            878.0,
            y,
            Align2::CENTER_CENTER,
            self.source_zoom_label(),
            17.5,
            TEXT,
            true,
        );
        e.chevron(921.0, y, GREY);
        e.vline(945.0, 100.0, TOOLBAR2_END);
        e.p.circle_stroke(e.at(961.0, y - 2.0), 2.5, Stroke::new(1.0, DIM));
        e.dots(1320.0, y, GREY);
        e.vline(1294.0, 100.0, TOOLBAR2_END);
        let zoom = ui.interact(e.rect(865.0, y - 18.0, 940.0, y + 18.0), ui.id().with("source_zoom_popup"), Sense::click()).on_hover_text("Source zoom");
        egui::Popup::menu(&zoom).show(|ui| self.source_zoom_menu(ui));
        let options = ui.interact(e.rect(1295.0, y - 18.0, 1345.0, y + 18.0), ui.id().with("source_options_popup"), Sense::click()).on_hover_text("Source viewer options");
        egui::Popup::menu(&options).show(|ui| self.source_options_menu(ui));

    }

    /// The timeline viewer's header: its zoom, framing, playback quality and overlay options,
    /// drawn in `column` (the right one, or the center one when the inspector is open).
    fn timeline_viewer_header(&mut self, ui: &mut Ui, e: &Ed, column: (f32, f32)) {
        let y = 120.0;
        let sx = |x: f32| slot_x(x, column);
        let area = e.rect(sx(1350.0), VIEW_TOP, sx(2000.0), VIEW_BOTTOM);
        e.label(
            sx(1388.0),
            y,
            Align2::CENTER_CENTER,
            &format!("{}%", self.edit_zoom(area)),
            17.5,
            TEXT,
            true,
        );
        e.chevron(sx(1432.0), y, GREY);
        e.vline(sx(1455.0), 100.0, TOOLBAR2_END);
        e.p.circle_stroke(e.at(sx(1472.0), y - 2.0), 2.5, Stroke::new(1.0, DIM));
        e.icon(sx(1635.0), y, Icon::ViewerFrame, ICON, 0.85);
        e.chevron(sx(1670.0), y, GREY);
        e.icon(sx(1715.0), y, Icon::Hq, ICON, 0.85);
        e.chevron(sx(1749.0), y, GREY);
        e.icon(sx(1795.0), y, Icon::SparkleFrame, ICON, 0.85);
        e.chevron(sx(1828.0), y, GREY);
        e.icon(sx(1878.0), y, Icon::ColorWipe, theme::WHITE, 0.9);
        e.icon(sx(1930.0), y, Icon::ViewerFrame, theme::WHITE, 0.85);
        e.dots(sx(1980.0), y, GREY);
        for x in [1685.0, 1770.0, 1850.0, 1905.0, 1955.0] {
            e.vline(sx(x), 100.0, TOOLBAR2_END);
        }
        let ctx = self.ctx.clone();
        for (x, name) in [
            (1635.0, "Safe area"),
            (1715.0, "Playback quality"),
            (1795.0, "Transform overlay"),
            (1878.0, "Split screen wipe"),
            (1980.0, "Viewer options"),
        ] {
            if hit(ui, e, "edit_tb2", sx(x), y, 20.0, name) {
                match name {
                    "Safe area" => self.do_act(&ctx, Act::OverlaySafeArea),
                    "Playback quality" => self.set_proxy(if self.proxy > 1 { 1 } else { 2 }),
                    "Viewer options" => self.do_act(&ctx, Act::OverlayAll),
                    "Transform overlay" => self.do_act(&ctx, Act::ViewerTransformOverlay),
                    "Split screen wipe" => { self.workspace_toolbar_action(name); },
                    _ => {},
                }
            }
        }
    }

    /// The zoom a viewer shows the picture at, in percent of its full size.
    fn edit_zoom(&self, area: Rect) -> u32 {
        let (w, h) = (self.project().width as f32, self.project().height as f32);
        if w < 1.0 || h < 1.0 {
            return 100;
        }
        let scale = (area.width() / w).min(area.height() / h);
        (scale * 100.0).round().clamp(1.0, 999.0) as u32
    }

    /// The bins on the left: Master, then the smart bins.
    fn edit_bins(&mut self, ui: &mut Ui, e: &Ed) {
        e.band(3.0, TOOLBAR2_END + 1.0, 233.0, PAGE_BAR, BG);
        e.icon(26.0, 163.0, Icon::BinFolder, GREY, 0.85);
        e.label(50.0, 163.0, Align2::LEFT_CENTER, "Bins", 18.5, TEXT, false);
        e.label(211.0, 163.0, Align2::CENTER_CENTER, "+", 22.0, GREY, false);
        use crate::pool::BinView;
        let chosen = Color32::from_rgb(33, 33, 37);
        if self.pool.bin == BinView::Master {
            e.band(3.0, 186.0, 233.0, 222.0, chosen);
        }
        e.label(
            41.0,
            204.0,
            Align2::LEFT_CENTER,
            "Master",
            18.5,
            TEXT,
            false,
        );
        if hit(
            ui,
            e,
            "edit_bin_master",
            118.0,
            204.0,
            112.0,
            "The Master bin: all media",
        ) {
            self.pool.bin = BinView::Master;
        }
        // The bins, under Master.
        let bins: Vec<(u64, String)> = self
            .project()
            .bins
            .iter()
            .map(|b| (b.id, b.name.clone()))
            .collect();
        for (n, (id, name)) in bins.iter().enumerate().take(17) {
            let y = 240.0 + n as f32 * 36.0;
            if self.pool.bin == BinView::Bin(*id) {
                e.band(3.0, y - 18.0, 233.0, y + 18.0, chosen);
            }
            e.icon(54.0, y, Icon::BinFolder, GREY, 0.7);
            e.label(74.0, y, Align2::LEFT_CENTER, name, 17.0, TEXT, false);
            let r = ui.interact(
                e.rect(3.0, y - 18.0, 233.0, y + 18.0),
                ui.id().with(("edit_bin", *id)),
                Sense::click(),
            );
            if r.clicked() {
                self.pool.bin = BinView::Bin(*id);
            }
            r.context_menu(|ui| {
                if ui.button("Rename Bin").clicked() {
                    self.extra.rename_bin = Some((*id, name.clone()));
                    ui.close();
                }
                if ui.button("Delete Bin").clicked() {
                    if self.run(Command::DeleteBin { id: *id }).is_some() {
                        self.pool.bin = BinView::Master;
                    }
                    ui.close();
                }
            });
        }
        e.line((3.0, 883.0), (233.0, 883.0), 1.0, LINE);
        e.icon(26.0, 907.0, Icon::SmartBin, GREY, 0.85);
        e.label(
            50.0,
            907.0,
            Align2::LEFT_CENTER,
            "Smart Bins",
            18.5,
            TEXT,
            false,
        );
        e.label(211.0, 907.0, Align2::CENTER_CENTER, "+", 22.0, GREY, false);
        // The smart bins (Keywords and Collections stand in until there is one).
        let smart: Vec<(u64, String)> = self
            .project()
            .smart_bins
            .iter()
            .map(|b| (b.id, b.name.clone()))
            .collect();
        if smart.is_empty() {
            e.label(
                49.0,
                948.0,
                Align2::LEFT_CENTER,
                "Keywords",
                18.5,
                Color32::from_rgb(150, 150, 156),
                false,
            );
            e.label(
                20.0,
                982.0,
                Align2::CENTER_CENTER,
                ">",
                16.0,
                Color32::from_rgb(150, 150, 156),
                false,
            );
            e.label(
                49.0,
                982.0,
                Align2::LEFT_CENTER,
                "Collections",
                18.5,
                Color32::from_rgb(150, 150, 156),
                false,
            );
        }
        for (n, (id, name)) in smart.iter().enumerate().take(3) {
            let y = 948.0 + n as f32 * 34.0;
            if self.pool.bin == BinView::Smart(*id) {
                e.band(3.0, y - 17.0, 233.0, y + 17.0, chosen);
            }
            e.label(49.0, y, Align2::LEFT_CENTER, name, 17.0, TEXT, false);
            let r = ui.interact(
                e.rect(3.0, y - 17.0, 233.0, y + 17.0),
                ui.id().with(("edit_smart", *id)),
                Sense::click(),
            );
            if r.clicked() {
                self.pool.bin = BinView::Smart(*id);
            }
            r.context_menu(|ui| {
                if ui.button("Delete Smart Bin").clicked() {
                    if self.run(Command::DeleteSmartBin { id: *id }).is_some() {
                        self.pool.bin = BinView::Master;
                    }
                    ui.close();
                }
            });
        }
        e.vline(233.0, TOOLBAR2_END, PAGE_BAR);
        e.vline(234.0, TOOLBAR2_END, PAGE_BAR);
        if hit(ui, e, "edit_bins", 211.0, 163.0, 16.0, "New bin") {
            self.new_bin();
        }
        if hit(ui, e, "edit_bins", 211.0, 907.0, 16.0, "New smart bin") {
            self.extra.smart_bin = Some((String::new(), String::new(), 0));
        }
        if smart.is_empty() {
            for y in [948.0, 982.0] {
                if hit(ui, e, "edit_bins", 100.0, y, 90.0, "Smart bins") {
                    self.extra.smart_bin = Some((String::new(), String::new(), 0));
                }
            }
        }
    }

    /// The media pool: the clips of the Master bin, or a note when there are none.
    fn edit_pool(&mut self, ui: &mut Ui, ctx: &Context, e: &Ed) {
        e.band(235.0, TOOLBAR2_END + 1.0, 688.0, PAGE_BAR, BG);
        e.label(
            247.0,
            163.0,
            Align2::LEFT_CENTER,
            &self.pool_bin_title(),
            16.0,
            TEXT,
            false,
        );
        e.line((235.0, 186.0), (688.0, 186.0), 1.0, LINE);
        if self.project().media.is_empty() {
            e.fitted(
                452.0,
                612.0,
                "No clips in media pool",
                418.0,
                Color32::from_rgb(80, 80, 86),
            );
            e.fitted(
                460.0,
                690.0,
                "Add clips from Media Storage to get started",
                348.0,
                Color32::from_rgb(64, 64, 70),
            );
        } else {
            ui.scope_builder(
                UiBuilder::new().max_rect(e.rect(243.0, 196.0, 682.0, PAGE_BAR - 6.0)),
                |ui| self.pool_grid(ui, ctx),
            );
        }
    }

    /// The source viewer: the media chosen in the pool, its scrub line and its transport.
    fn edit_source_viewer(&mut self, ui: &mut Ui, ctx: &Context, e: &Ed) {
        self.tick_source(ctx);
        let fps = self.project().fps;
        let (length, at) = if self.source.media.is_some() {
            (self.source_length(), self.source.frame)
        } else {
            (0, 0)
        };
        let length_tc = fps.timecode(length);
        e.label(
            701.0,
            162.0,
            Align2::LEFT_CENTER,
            &length_tc,
            18.5,
            TEXT,
            true,
        );
        e.chevron(1047.0, 162.0, GREY);
        if let Some(name) = self
            .source
            .media
            .and_then(|m| self.project().media(m))
            .map(|m| m.name.clone())
        {
            // The name ends at its usual place and is cut, with "…", where it would reach the
            // length on its left.
            let tc_end = e.at(701.0, 162.0).x
                + e.p
                    .layout_no_wrap(length_tc, theme::semibold(18.5 * SZ), TEXT)
                    .size()
                    .x;
            let room = e.at(1000.0, 162.0).x - tc_end - 14.0 * SZ;
            let shown = crate::media::elided(e.p, &name, theme::regular(16.0 * SZ), room);
            e.label(
                1000.0,
                162.0,
                Align2::RIGHT_CENTER,
                &shown,
                16.0,
                GREY,
                false,
            );
        }
        e.label(
            1328.0,
            162.0,
            Align2::RIGHT_CENTER,
            &fps.timecode(at),
            18.5,
            TEXT,
            true,
        );
        // The picture: the selected media's thumbnail in a black frame.
        let area = e.rect(690.0, VIEW_TOP, 1348.0, VIEW_BOTTOM);
        let aspect = self.project().width as f32 / self.project().height.max(1) as f32;
        let frame = self.source_picture_rect(area, aspect);
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, Color32::BLACK);
        let picture = self
            .source_texture(ctx)
            .or_else(|| self.selected_media.and_then(|id| self.media_thumb(ctx, id)));
        if let Some(texture) = picture {
            painter.image(
                texture,
                frame,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        // The scrub line and the transport.
        e.band(690.0, VIEW_BOTTOM, 1348.0, 590.0, BG);
        e.line(
            (720.0, 517.0),
            (1315.0, 517.0),
            3.0,
            Color32::from_rgb(22, 22, 25),
        );
        // The scrub line: the flag at the source frame; a click or drag moves it.
        let along = if length > 1 {
            at as f32 / (length - 1) as f32
        } else {
            0.0
        };
        e.flag(720.0 + along * 595.0, 508.0);
        let scrub = ui.interact(
            e.rect(712.0, 500.0, 1323.0, 530.0),
            ui.id().with("source_scrub"),
            Sense::click_and_drag(),
        );
        if scrub.clicked() || scrub.dragged() {
            if let Some(p) = scrub.interact_pointer_pos() {
                let line = e.rect(720.0, 510.0, 1315.0, 520.0);
                let f = ((p.x - line.left()) / line.width().max(1.0)).clamp(0.0, 1.0);
                self.source_go_to((f * length.saturating_sub(1) as f32).round() as u64);
            }
        }
        let y = 566.0;
        e.icon(734.0, y, Icon::FilmView, ICON, 0.85);
        e.chevron(771.0, y, GREY);
        e.icon(818.0, y, Icon::InsertClip, ICON, 0.85);
        e.chevron(856.0, y, GREY);
        for (x, icon) in [
            (893.0, Icon::ToStart),
            (945.0, Icon::PlayReverse),
            (994.0, Icon::Stop),
            (1042.0, Icon::Play),
            (1095.0, Icon::ToEnd),
            (1155.0, Icon::Loop),
        ] {
            let lit = (icon == Icon::Play && self.source.playing && !self.source.reverse)
                || (icon == Icon::PlayReverse && self.source.playing && self.source.reverse)
                || (icon == Icon::Loop && self.source.looping);
            e.icon(x, y, icon, if lit { theme::WHITE } else { GREY }, 0.9);
            if hit(
                ui,
                e,
                "edit_source_transport",
                x,
                y,
                22.0,
                "Source playback",
            ) {
                match icon {
                    Icon::ToStart => self.source_go_to(0),
                    Icon::PlayReverse => self.source_play_direction(true),
                    Icon::Stop => self.source.playing = false,
                    Icon::Play => self.source_toggle_play(),
                    Icon::ToEnd => self.source_go_to(u64::MAX),
                    _ => self.source.looping = !self.source.looping,
                }
            }
        }
        e.icon(1290.0, y, Icon::FilmPlay, ICON, 0.85);
        if hit(
            ui,
            e,
            "edit_source",
            818.0,
            y,
            24.0,
            "Insert the selected media at the playhead",
        ) {
            self.insert_edit();
        }
        if hit(
            ui,
            e,
            "edit_source",
            1290.0,
            y,
            24.0,
            "Match frame: find this frame on the timeline",
        ) {
            self.match_frame_to_timeline();
        }
        if hit(ui, e, "edit_source", 734.0, y, 24.0, "Source clip view") {
            self.page = crate::app::Page::Media;
        }
    }

    /// The timeline viewer: the picture at the playhead, a scrub line over the whole timeline
    /// and the transport, drawn in `column` (the right one, or the center one when the inspector
    /// is open).
    fn edit_timeline_viewer(&mut self, ui: &mut Ui, ctx: &Context, e: &Ed, column: (f32, f32)) {
        let sx = |x: f32| slot_x(x, column);
        let fps = self.project().fps;
        let duration = self.project().duration();
        e.label(
            sx(1362.0),
            162.0,
            Align2::LEFT_CENTER,
            &fps.timecode(duration),
            18.5,
            TEXT,
            true,
        );
        let several = !self.project().timelines.is_empty();
        if duration > 0 || several {
            // The timeline being edited, in red, as in the reference.
            let name = self.project().timeline_name.clone();
            e.label(
                sx(1672.0),
                162.0,
                Align2::CENTER_CENTER,
                &name,
                18.5,
                Color32::from_rgb(232, 76, 62),
                false,
            );
            e.chevron(sx(1740.0), 162.0, GREY);
        } else {
            e.chevron(sx(1708.0), 162.0, GREY);
        }
        // A click on the name lists the project's timelines.
        let picker = ui
            .interact(
                e.rect(sx(1560.0), 140.0, sx(1760.0), 184.0),
                ui.id().with("edit_timeline_picker"),
                Sense::click(),
            )
            .on_hover_text("Timelines of the project");
        let mut chosen: Option<Option<u64>> = None;
        egui::Popup::menu(&picker).show(|ui| {
            let current = self.project().timeline_id;
            for (id, name) in self.project().timeline_list() {
                if ui.selectable_label(id == current, name).clicked() {
                    chosen = Some(Some(id));
                }
            }
            ui.separator();
            if ui.button("New Timeline...").clicked() {
                chosen = Some(None);
            }
        });
        match chosen {
            Some(Some(id)) => self.switch_timeline(id),
            Some(None) => self.new_timeline(),
            None => {}
        }
        e.label(
            sx(1988.0),
            162.0,
            Align2::RIGHT_CENTER,
            &self.tc(self.playhead as i64),
            18.5,
            TEXT,
            true,
        );
        let area = e.rect(sx(1350.0), VIEW_TOP, sx(2000.0), VIEW_BOTTOM);
        let aspect = self.project().width as f32 / self.project().height.max(1) as f32;
        let picture = self.viewer.paint(ui, area, aspect, BG, duration > 0, self.overlays);
        if !self.paint_warp_overlay(ui, ctx, picture) { self.paint_transform_overlay(ui, ctx, picture); }

        e.band(sx(1350.0), VIEW_BOTTOM, sx(2000.0), 590.0, BG);
        let bar = e.rect(sx(1381.0), 515.0, sx(1975.0), 519.0);
        e.p.rect_filled(bar, 1.0, Color32::from_rgb(22, 22, 25));
        let frac = (self.playhead as f32 / duration.max(1) as f32).clamp(0.0, 1.0);
        let x = sx(1381.0 + (1975.0 - 1381.0) * frac);
        e.flag(x, 508.0);
        for hx in [1381.0, 1975.0] {
            e.p.rect_filled(
                Rect::from_center_size(e.at(sx(hx), 532.0), vec2(6.0, 8.0)),
                1.0,
                Color32::from_rgb(150, 150, 154),
            );
        }
        let scrub = ui.interact(
            bar.expand2(vec2(6.0, 10.0)),
            ui.id().with("edit_scrub"),
            Sense::click_and_drag(),
        );
        if scrub.clicked() || scrub.dragged() {
            if let Some(p) = scrub.interact_pointer_pos() {
                let f = ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                self.playing = false;
                self.go_to((f * duration as f32) as u64);
            }
        }
        let y = 566.0;
        e.icon(sx(1395.0), y, Icon::ViewerFrame, ICON, 0.85);
        e.chevron(sx(1435.0), y, GREY);
        e.icon(sx(1488.0), y, Icon::Grid2, ICON, 0.85);
        let buttons: [(f32, Icon, Act, &str); 6] = [
            (1540.0, Icon::ToStart, Act::GoFirst, "Go to the first frame"),
            (
                1592.0,
                Icon::PlayReverse,
                Act::PreviousFrame,
                "Previous frame",
            ),
            (1641.0, Icon::Stop, Act::Stop, "Stop"),
            (1689.0, Icon::Play, Act::TogglePlay, "Play"),
            (1742.0, Icon::ToEnd, Act::GoLast, "Go to the last frame"),
            (1802.0, Icon::Loop, Act::ToggleLoop, "Loop playback"),
        ];
        for (x, icon, act, tip) in buttons {
            let lit = (icon == Icon::Play && self.playing) || (icon == Icon::Loop && self.looping);
            e.icon(sx(x), y, icon, if lit { theme::WHITE } else { GREY }, 0.9);
            if hit(ui, e, "edit_transport", sx(x), y, 22.0, tip) {
                self.do_act(ctx, act);
            }
        }
        e.icon(sx(1950.0), y, Icon::FilmPlay, ICON, 0.85);
        if hit(
            ui,
            e,
            "edit_tv",
            sx(1950.0),
            y,
            24.0,
            "Match frame: show this frame's source (F)",
        ) {
            self.match_frame_to_source();
        }
        for (x, name) in [(1395.0, "Viewer framing"), (1488.0, "Multicam")] {
            if hit(ui, e, "edit_tv", sx(x), y, 24.0, name) {
                if name == "Viewer framing" {
                    self.do_act(ctx, Act::OverlaySafeArea);
                } else {
                    self.do_act(ctx, Act::MulticamViewer);
                }
            }
        }
    }

    /// The timeline's tool row: edit modes, the three ways to put media on the timeline,
    /// snapping, flags and markers, and the zoom.
    fn edit_tool_row(&mut self, ui: &mut Ui, ctx: &Context, e: &Ed) {
        e.band(690.0, 590.0, 2000.0, 672.0, Color32::from_rgb(43, 43, 48));
        e.line((689.0, 590.0), (2000.0, 590.0), 1.5, LINE);
        let y = 631.0;
        let snap = self.timeline.snap();
        let icons: [(f32, Icon, Color32, f32); 16] = [
            (735.0, Icon::RailChecks, GREY, 0.85),
            (798.0, Icon::Diamonds, GREY, 0.9),
            (857.0, Icon::Mic, GREY, 0.85),
            (
                962.0,
                Icon::Pointer,
                if self.extra.trim_mode || self.extra.blade_mode {
                    GREY
                } else {
                    theme::TOOL_RED
                },
                0.85,
            ),
            (1025.0, Icon::Scissors, if self.extra.blade_mode {theme::TOOL_RED}else{GREY}, 0.78),
            (1067.0, Icon::TrimTool, if self.extra.trim_mode {theme::TOOL_RED}else{GREY}, 0.85),
            (1146.0, Icon::InsertClip, GREY, 0.85),
            (1208.0, Icon::Overwrite, GREY, 0.85),
            (1270.0, Icon::Replace, GREY, 0.85),
            (
                1352.0,
                Icon::SnapHook,
                if snap { theme::WHITE } else { DIM },
                0.85,
            ),
            (1413.0, Icon::LinkChain, GREY, 0.85),
            (1476.0, Icon::PositionLock, GREY, 0.85),
            (1546.0, Icon::Bookmark, theme::ACCENT, 0.75),
            (1612.0, Icon::Marker, theme::ACCENT, 0.7),
            (1712.0, Icon::ZoomRuler, GREY, 0.85),
            (1975.0, Icon::Sidebar, DIM, 0.85),
        ];
        for (x, icon, color, size) in icons {
            e.icon(x, y, icon, color, size);
        }
        for x in [1001.0, 1575.0, 1642.0, 1746.0] {
            e.chevron(x, y, GREY);
        }
        for x in [898.0, 1027.0, 1105.0, 1312.0, 1513.0, 1668.0] {
            e.line((x, 605.0), (x, 657.0), 1.0, Color32::from_rgb(58, 58, 64));
        }
        // The zoom: minus, a slider and plus.
        e.line((1776.0, y), (1790.0, y), 1.5, GREY);
        e.line((1903.0, y), (1917.0, y), 1.5, GREY);
        e.line((1910.0, y - 7.0), (1910.0, y + 7.0), 1.5, GREY);
        e.line((1810.0, y), (1890.0, y), 1.5, DIM);
        let level = self.timeline.zoom_level();
        let knob = 1810.0 + 80.0 * level;
        e.p.circle_filled(e.at(knob, y), 6.0, Color32::from_rgb(200, 200, 204));
        let slider = ui
            .interact(
                e.rect(1802.0, y - 14.0, 1898.0, y + 14.0),
                ui.id().with("edit_zoom_slider"),
                Sense::click_and_drag(),
            )
            .on_hover_text("Zoom");
        if slider.clicked() || slider.dragged() {
            if let Some(p) = slider.interact_pointer_pos() {
                let x0 = e.at(1810.0, y).x;
                let x1 = e.at(1890.0, y).x;
                self.timeline.set_zoom_level((p.x - x0) / (x1 - x0));
            }
        }
        if hit(ui, e, "edit_zoom", 1783.0, y, 12.0, "Zoom out") {
            self.timeline.set_zoom_level(level - 0.06);
        }
        if hit(ui, e, "edit_zoom", 1910.0, y, 12.0, "Zoom in") {
            self.timeline.set_zoom_level(level + 0.06);
        }
        if hit(ui, e, "edit_zoom", 1712.0, y, 22.0, "Fit the timeline") {
            let width = e.at(2000.0, 0.0).x - e.at(1097.0, 0.0).x;
            let duration = self.project().duration();
            let fps = self.project().fps.nominal() as f32;
            self.timeline.fit(duration, width, fps);
        }

        if hit(ui, e, "edit_tools", 1146.0, y, 26.0, "Insert clip (F9)") {
            self.insert_edit();
        }
        if hit(ui, e, "edit_tools", 1208.0, y, 26.0, "Overwrite clip (F10)") {
            self.overwrite_edit();
        }
        if hit(ui, e, "edit_tools", 1270.0, y, 26.0, "Replace clip (F11)") {
            self.replace_edit();
        }
        if hit(ui, e, "edit_tools", 1352.0, y, 26.0, "Snapping (N)") {
            self.do_act(ctx, Act::ToggleSnap);
        }
        if hit(ui, e, "edit_tools", 1612.0, y, 26.0, "Add a marker (M)") {
            self.do_act(ctx, Act::AddMarker);
        }
        if hit(ui,e,"edit_blade",1025.0,y,17.0,"Blade edit mode (B)") {
            self.do_act(ctx,Act::BladeMode);
        }
        let planned: [(f32, &str); 9] = [
            (735.0, "Timeline view options"),
            (798.0, "Keyframes"),
            (857.0, "Voice over"),
            (962.0, "Selection mode"),
            (1067.0, "Trim mode"),
            (1413.0, "Linked selection"),
            (1476.0, "Position lock"),
            (1546.0, "Flags"),
            (1975.0, "Timeline panel"),
        ];
        for (x, name) in planned {
            if hit(ui, e, "edit_tools", x, y, 24.0, name) {
                match name {
                    "Linked selection" => self.do_act(ctx, Act::ToggleLinkedSelection),
                    "Position lock" => self.do_act(ctx, Act::PositionLock),
                    "Selection mode" => self.do_act(ctx, Act::SelectionMode),
                    "Keyframes" => self.do_act(ctx, Act::ShowInspector),
                    "Voice over" => self.voice_over(),
                    "Trim mode" => self.do_act(ctx, Act::TrimMode),
                    "Flags" | "Timeline view options" | "Timeline panel" => {
                        self.do_act(ctx, Act::ShowEditIndex)
                    }
                    _ => {},
                }
            }
        }
    }

    fn inspector(&mut self, ui: &mut Ui, ctx: &Context) {
        heading(ui, "Inspector");
        let Some(id) = self.selection else {
            ui.label(RichText::new("Select a clip on the timeline.").color(theme::TEXT_DIM));
            return;
        };
        let Some((track, clip)) = self.project().clip(id) else {
            return;
        };
        let fps = self.project().fps;
        let media = self
            .project()
            .media(clip.media)
            .map(|m| m.name.clone())
            .unwrap_or_default();
        let (name, track_name, start, duration, graded) = (
            clip.name.clone(),
            track.name.clone(),
            clip.start,
            clip.duration,
            clip.is_graded(),
        );
        let (mut blend, speed) = (clip.blend, clip.speed);
        let transition = clip.transition;
        let (mut opacity, mut transform) = self.shown_transform(id);

        let (start_tc, end_tc) = (self.tc(start as i64), self.tc((start + duration) as i64));
        ui.label(RichText::new(name).strong().size(15.0));
        ui.label(RichText::new(format!("{track_name}  -  {media}")).color(theme::TEXT_DIM));
        ui.add_space(6.0);
        egui::Grid::new("clip_info").num_columns(2).show(ui, |ui| {
            ui.label("Start");
            ui.monospace(start_tc);
            ui.end_row();
            ui.label("Duration");
            ui.monospace(fps.timecode(duration));
            ui.end_row();
            ui.label("End");
            ui.monospace(end_tc);
            ui.end_row();
        });
        heading(ui, "Composite");
        let changed = ui
            .horizontal(|ui| {
                let r = ui.add(egui::Slider::new(&mut opacity, 0.0..=1.0).text("Opacity"));
                self.key_buttons(ui, id, picasso_core::KeyParam::Opacity);
                r.changed()
            })
            .inner;
        if changed && !self.set_animated(ctx, id, picasso_core::KeyParam::Opacity, opacity) {
            self.run_gesture(ctx, Command::SetOpacity { clip: id, opacity });
        }
        egui::ComboBox::from_label("Blend")
            .selected_text(blend.label())
            .show_ui(ui, |ui| {
                for mode in BlendMode::ALL {
                    ui.selectable_value(&mut blend, mode, mode.label());
                }
            });
        if blend != self.project().clip(id).map_or(blend, |(_, c)| c.blend) {
            self.run(Command::SetBlend { clip: id, blend });
        }
        if let Some(mut t) = transition {
            heading(ui, "Transition");
            let before = t;
            egui::ComboBox::from_label("Type").selected_text(t.kind.label()).show_ui(ui, |ui| {
                for kind in picasso_core::TransitionKind::ALL {
                    ui.selectable_value(&mut t.kind, kind, kind.label());
                }
            });
            ui.add(egui::DragValue::new(&mut t.frames).range(2..=picasso_core::MAX_TRANSITION).suffix(" frames"));
            ui.checkbox(&mut t.settings.reverse, "Reverse");
            ui.add(egui::Slider::new(&mut t.settings.motion_blur, 0..=100).text("Motion blur").suffix(" %"));
            if t.kind.supports_direction(){
                egui::ComboBox::from_label("Direction").selected_text(t.settings.direction.map_or("Preset",|d|d.label())).show_ui(ui,|ui|{
                    ui.selectable_value(&mut t.settings.direction,None,"Preset");
                    if t.kind.direction_is_axis() {
                        ui.selectable_value(&mut t.settings.direction,Some(picasso_core::TransitionDirection::Right),"Horizontal");
                        ui.selectable_value(&mut t.settings.direction,Some(picasso_core::TransitionDirection::Down),"Vertical");
                    } else {
                        for d in picasso_core::TransitionDirection::ALL {ui.selectable_value(&mut t.settings.direction,Some(d),d.label());}
                    }
                });
            }
            if t.kind.supports_zoom(){
                let mut value=t.settings.zoom.unwrap_or(100);
                if ui.add(egui::Slider::new(&mut value,0..=200).text("Zoom amount").suffix(" %")).changed(){t.settings.zoom=Some(value);}
            }
            if t.kind.supports_strength(){
                let mut value=t.settings.strength.unwrap_or(100);
                if ui.add(egui::Slider::new(&mut value,0..=100).text("Effect mix").suffix(" %")).changed(){t.settings.strength=Some(value);}
            }
            if let Some(default)=t.kind.default_elements(){
                let mut value=t.settings.elements.unwrap_or(default);
                if ui.add(egui::Slider::new(&mut value,2..=64).text("Bands / cells")).changed(){t.settings.elements=Some(value);}
            }
            if t.kind.supports_angle(){
                use picasso_core::TransitionKind as K;
                let mut value=t.settings.angle.unwrap_or(match t.kind {K::Rotate=>180,K::Rotate90|K::RoundAndDown=>90,_=>0});
                if ui.add(egui::Slider::new(&mut value,-360..=360).text("Angle").suffix("°")).changed(){t.settings.angle=Some(value);}
            }
            if let Some(default)=t.kind.default_effect_color(){
                let mut color=t.settings.effect_color.unwrap_or(default);
                ui.horizontal(|ui|{
                    ui.label("Effect color");
                    if ui.color_edit_button_srgb(&mut color).changed(){t.settings.effect_color=Some(color);}
                });
            }
            if ui.button("Reset transition parameters").clicked(){t.settings=Default::default();}
            if t.kind==picasso_core::TransitionKind::DipToBlack {
                let mut color=t.settings.dip_color.unwrap_or([0;3]);
                ui.horizontal(|ui|{
                    ui.label("Dip color");
                    if ui.color_edit_button_srgb(&mut color).changed(){t.settings.dip_color=Some(color);}
                });
            }
            if t.kind.supports_edge() {
            ui.add(egui::Slider::new(&mut t.settings.border, 0..=20).text("Edge border").suffix(" %"));
            if t.kind!=picasso_core::TransitionKind::ForegroundWipe {
                ui.horizontal(|ui| { ui.label("Border color"); ui.color_edit_button_srgb(&mut t.settings.border_color); });
            }
            ui.add(egui::Slider::new(&mut t.settings.feather, 0..=25).text("Edge feather").suffix(" %"));
            }
            if ui.button("Remove transition").clicked() {
                self.run(Command::SetTransition { clip: id, transition: None });
            } else if before != t {
                self.run_gesture(ctx, Command::SetTransition { clip: id, transition: Some(t) });
            }
        }
        if let Some((media, picasso_core::MediaSource::Generator {pattern, colors, settings}, clip))=
            self.project().clip(id).and_then(|(_,c)|self.project().media(c.media).map(|m|(m.id,m.source.clone(),c.clone())))
        {
            use picasso_core::{GeneratorParam as G,KeyParam};
            heading(ui,pattern.label());
            let (mut base_colors,mut base_settings)=(colors,settings);
            let (mut shown_colors,mut shown_settings)=clip.generator_at(self.playhead,colors,settings);
            let previous=(shown_colors,shown_settings);
            for (i,color) in shown_colors.iter_mut().take(pattern.color_count()).enumerate(){
                ui.horizontal(|ui|{ui.label(format!("Color {}",i+1));ui.color_edit_button_srgb(color);});
            }
            for param in G::ALL.into_iter().filter(|p|p.channel().is_none()&&pattern.supports_param(*p)){
                let (lo,hi)=param.range();
                let mut value=param.get(&shown_colors,shown_settings);
                ui.horizontal(|ui|{
                    ui.add(egui::Slider::new(&mut value,lo..=hi).text(pattern.param_label(param)).step_by(1.0));
                    self.key_buttons(ui,id,KeyParam::Generator(param));
                });
                param.put(&mut shown_colors,&mut shown_settings,value);
            }
            if pattern.color_count()>0 {
                egui::CollapsingHeader::new("Animate color channels").show(ui,|ui|{
                    for param in G::ALL.into_iter().filter(|p|p.channel().is_some()&&pattern.supports_param(*p)){
                        let mut value=param.get(&shown_colors,shown_settings);
                        ui.horizontal(|ui|{
                            ui.add(egui::Slider::new(&mut value,0.0..=255.0).text(param.label()).step_by(1.0));
                            self.key_buttons(ui,id,KeyParam::Generator(param));
                        });
                        param.put(&mut shown_colors,&mut shown_settings,value);
                    }
                });
            }
            let mut changes=Vec::new();
            for param in G::ALL.into_iter().filter(|p|pattern.supports_param(*p)){
                let prev=param.get(&previous.0,previous.1);
                let next=param.get(&shown_colors,shown_settings);
                if prev!=next {
                    if self.project().clip(id).is_some_and(|(_,c)|c.keys(KeyParam::Generator(param)).is_some()){
                        if let Some(at)=self.clip_frame(id){
                            changes.push(Command::SetKeyframe{clip:id,param:KeyParam::Generator(param),at,value:Some(next),ease:false});
                        }else{self.fail("put the playhead inside the clip to change an animated generator");}
                    } else {param.put(&mut base_colors,&mut base_settings,next);}
                }
            }
            if (base_colors,base_settings)!=(colors,settings){changes.push(Command::SetGenerator{media,colors:base_colors,settings:base_settings});}
            if ui.button("Reset generator and keys").clicked(){
                changes=clip.keyframes.iter().filter(|t|matches!(t.param,KeyParam::Generator(_))).map(|t|Command::ClearKeyframes{clip:id,param:t.param}).collect();
                changes.push(Command::SetGenerator{media,colors:pattern.default_colors(),settings:Default::default()});
            }
            if changes.len()==1 {if let Some(c)=changes.pop(){self.run_gesture(ctx,c);}}else if !changes.is_empty(){self.run_all(changes);}
        }
        self.title_controls(ui, ctx, id);
        self.speed_controls(ui, id, speed);
        self.sound_controls(ui, ctx, id);
        self.transform_controls(ui, ctx, id, &mut transform);
        ui.push_id(("stabilization_controls", id.0), |ui| {
            self.stabilization_controls(ui, ctx, id);
        });
        ui.push_id(("match_move_controls", id.0), |ui| {
            self.match_move_controls(ui, ctx, id);
        });
        self.effect_controls(ui, ctx, id);
        heading(ui, "Color");
        ui.horizontal(|ui| {
            ui.label(if graded { "Graded" } else { "Not graded" });
            if ui
                .add_enabled(graded, egui::Button::new("Reset grade"))
                .clicked()
            {
                self.run(Command::SetGrade {
                    clip: id,
                    grade: ColorGrade::default(),
                    node: 0,
                });
            }
        });
        if ui.button("Open in Color page").clicked() {
            self.page = crate::app::Page::Color;
        }
    }

    /// A title's words and look: what the text says, its size, colour, place and weight.
    fn title_controls(&mut self, ui: &mut Ui, ctx: &Context, id: picasso_core::ClipId) {
        use picasso_core::{MediaSource,TitleParam,KeyParam};
        let Some((media, mut title)) = self
            .project()
            .clip(id)
            .and_then(|(_, c)| {
                self.project()
                    .media(c.media)
                    .map(|m| (m.id, m.source.clone()))
            })
            .and_then(|(m, source)| match source {
                MediaSource::Title(t) => Some((m, t)),
                _ => None,
            })
        else {
            return;
        };
        heading(ui, "Title");
        let mut text = match &self.title_draft {
            Some((m, draft)) if *m == media => draft.clone(),
            _ => title.text.clone(),
        };
        let field = ui.add(
            egui::TextEdit::multiline(&mut text)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        if field.changed() {
            self.title_draft = Some((media, text.clone()));
        }
        // The words are kept when the field is left, as one undo step.
        if field.lost_focus() {
            if let Some((m, draft)) = self.title_draft.take() {
                if m == media && draft != title.text {
                    title.text = draft;
                    self.run(Command::SetTitle {
                        media,
                        title: title.clone(),
                    });
                }
            }
        }
        let base = title.clone();
        let Some((_,clip))=self.project().clip(id) else {return;};
        let clip=clip.clone();
        title=clip.title_at(self.playhead,&base);
        let before = title.clone();
        egui::ComboBox::from_label("Title look").selected_text(title.style.look.label()).show_ui(ui,|ui|{
            for look in picasso_core::TitleLook::ALL {
                if ui.selectable_label(title.style.look==look,look.label()).clicked() {
                    title.style.look=look;
                    if look==picasso_core::TitleLook::LowerThird {
                       title.x=220; title.y=820; title.size=50; title.style.background=true;
                       title.style.background_opacity=85; title.style.padding=25; title.style.align=picasso_core::TextAlign::Left;
                    } else if look==picasso_core::TitleLook::Scroll {
                       title.x=500;title.size=50;title.style.background=false;title.style.align=picasso_core::TextAlign::Center;
                    }
                }
            }
        });
        if matches!(title.style.look,picasso_core::TitleLook::Neon|picasso_core::TitleLook::Karaoke|picasso_core::TitleLook::LowerThird) {
            ui.horizontal(|ui|{ui.label("Accent");ui.color_edit_button_srgb(&mut title.style.accent);});
        }
        if title.style.look==picasso_core::TitleLook::Karaoke {ui.small("Words highlight in order over the clip duration; not automatic speech alignment.");}
        if title.style.look==picasso_core::TitleLook::Scroll {ui.small("Credits travel from bottom to top over the full clip duration.");}
        ui.horizontal(|ui|{ui.add(egui::Slider::new(&mut title.size, 10..=500).text("Size"));self.key_buttons(ui,id,KeyParam::Title(TitleParam::Size));});
        ui.horizontal(|ui| {
            ui.label("Color");
            ui.color_edit_button_srgb(&mut title.color);
            ui.checkbox(&mut title.bold, "Bold");
        });
        ui.horizontal(|ui|{ui.add(egui::Slider::new(&mut title.x, 0..=1000).text("Position X"));self.key_buttons(ui,id,KeyParam::Title(TitleParam::X));});
        ui.horizontal(|ui|{ui.add(egui::Slider::new(&mut title.y, 0..=1000).text("Position Y"));self.key_buttons(ui,id,KeyParam::Title(TitleParam::Y));});
        text_plus_controls(ui, &mut title.style);
        egui::CollapsingHeader::new("Animate typography").show(ui,|ui|{
            ui.weak("Title keyframes apply only to this clip.");
            for param in TitleParam::ALL.into_iter().skip(3){
                let (lo,hi)=param.range();
                let mut value=param.get(&title);
                ui.horizontal(|ui|{
                    ui.add(egui::Slider::new(&mut value,lo..=hi).text(param.label()).step_by(1.0));
                    self.key_buttons(ui,id,KeyParam::Title(param));
                });
                param.put(&mut title,value);
            }
        });
        let mut changes=Vec::new();
        for param in TitleParam::ALL {
            if self.project().clip(id).is_some_and(|(_,c)|c.keys(KeyParam::Title(param)).is_some()){
                let next=param.get(&title);
                if next!=param.get(&before){
                    if let Some(at)=self.clip_frame(id){changes.push(Command::SetKeyframe{clip:id,param:KeyParam::Title(param),at,value:Some(next),ease:false});}
                    else{self.fail("Put the playhead inside the title to change its animated property");}
                }
                param.put(&mut title,param.get(&base));
            }
        }
        if title!=base{changes.push(Command::SetTitle{media,title});}
        if changes.len()==1{if let Some(command)=changes.pop(){self.run_gesture(ctx,command);}}else if !changes.is_empty(){self.run_all(changes);}
    }

    /// The clip's effects: each one on or off, its strength, its place in the order; and a
    /// list to add more.
    fn effect_controls(&mut self, ui: &mut Ui, ctx: &Context, id: picasso_core::ClipId) {
        use picasso_core::EffectKind;
        let Some(effects) = self.project().clip(id).map(|(_, c)| (0..c.effects.len()).filter_map(|i|c.effect_at(i,self.playhead)).collect::<Vec<_>>()) else {
            return;
        };
        heading(ui, "Effects");
        let mut command = None;
        for (index, mut e) in effects.iter().copied().enumerate() {
            let before = e;
            ui.horizontal(|ui| {
                ui.checkbox(&mut e.enabled, e.kind.label());
                if ui
                    .add_enabled(index > 0, egui::Button::new("^").small())
                    .on_hover_text("Earlier")
                    .clicked()
                {
                    command = Some(vec![Command::SwapEffects{clip:id,first:index-1,second:index}]);
                }
                if ui.small_button("x").on_hover_text("Remove").clicked() {
                    command = Some(vec![Command::RemoveEffect { clip: id, index }]);
                }
            });
            self.built_in_effect_parameters(ui, id, index, &mut e);
            if e != before && command.is_none() {
                self.commit_animated_effect(ctx,id,index,before,e);
            }
        }
        if let Some(commands) = command {
            if let Err(e) = self.session.dispatch_all(commands) {
                self.fail(e);
            }
        }
        let mut add = None;
        egui::ComboBox::from_id_salt(("add_effect", id.0))
            .selected_text("Add Effect...")
            .show_ui(ui, |ui| {
                for kind in EffectKind::ALL {
                    if ui.selectable_label(false, kind.label()).clicked() {
                        add = Some(kind);
                    }
                }
            });
        if let Some(kind) = add {
            self.run(Command::AddEffect { clip: id, kind });
        }
        self.openfx_controls(ui, ctx, id);
        // Effects presets.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let effects = self.project().clip(id).map(|(_, c)| c.effects.clone());
            ui.separator();
            ui.label(egui::RichText::new("Presets").size(14.0));
            if ui.button("Save Current...").clicked() {
                self.show_effect_preset_name_dialog = true;
            }
            let now = ctx.input(|i| i.time);
            if now - self.preset_list.0 > 2.0 {
                self.preset_list = (now, crate::effect_presets::list_presets());
            }
            let mut chosen = None;
            egui::ScrollArea::vertical()
                .id_salt("effect_presets_list")
                .max_height(160.0)
                .show(ui, |ui| {
                    for name in &self.preset_list.1 {
                        if ui.button(name).on_hover_text("Replace the effect stack. Existing native effect animation is cleared unless the new stack is an unchanged append.").clicked() {
                            chosen = Some(name.clone());
                        }
                    }
                });
            if let Some(name) = chosen {
                if let Some(preset) = crate::effect_presets::load_preset(&name) {
                    let before=self.project().clip(id).map_or(0,|(_,c)|c.keyframes.iter().filter(|t|matches!(t.param,picasso_core::KeyParam::Effect{..})).count());
                    self.run_gesture(
                        ctx,
                        Command::SetEffects {
                            clip: id,
                            effects: preset.effects,
                        },
                    );
                    let after=self.project().clip(id).map_or(0,|(_,c)|c.keyframes.iter().filter(|t|matches!(t.param,picasso_core::KeyParam::Effect{..})).count());
                    self.info(if after<before {format!("Applied preset: {name} (previous native effect keys cleared)")} else {format!("Applied preset: {name}")});
                }
            }

            // Save dialog popup.
            if self.show_effect_preset_name_dialog {
                egui::Window::new("Save Effects Preset")
                    .id(egui::Id::new("save_preset_dialog"))
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        ui.label("Enter a name for this preset:");
                        ui.add(egui::TextEdit::singleline(&mut self.preset_name));
                        ui.horizontal(|ui| {
                            if ui.button("Save").clicked() {
                                self.save_effect_preset(effects.as_deref());
                            }
                            if ui.button("Cancel").clicked() {
                                self.show_effect_preset_name_dialog = false;
                                self.preset_name.clear();
                            }
                        });
                    });
            }
        }
        #[cfg(target_arch = "wasm32")]
        ui.weak("Saving and loading effects presets needs the desktop app.");
    }

    /// Common controls for one built-in effect, shared by Edit and the Spectra node Inspector.
    pub(crate) fn commit_animated_effect(&mut self,ctx:&Context,id:picasso_core::ClipId,index:usize,before:Effect,edited:Effect){
        use picasso_core::{EffectProperty as P,KeyParam};
        let Some((_,clip))=self.project().clip(id)else{return;};
        let Some(mut base)=clip.effects.get(index).copied()else{return;};
        let parameter=|property|KeyParam::Effect{index:index as u8,property};
        if !P::ALL.iter().any(|p|clip.keys(parameter(*p)).is_some()){
            self.run_gesture(ctx,Command::SetEffect{clip:id,index,effect:edited});return;
        }
        let original=base;
        let mut changes=Vec::new();
        let mut outside=false;
        base.enabled=edited.enabled;
        base.warp_points=edited.warp_points;
        for property in P::ALL.into_iter().filter(|p|p.descriptor(edited.kind).is_some()){
            let (last,next)=(property.get(before),property.get(edited));
            if last==next{continue;}
            let key=parameter(property);
            if clip.keys(key).is_some(){
                if let Some(at)=self.clip_frame(id){
                    changes.push(Command::SetKeyframe{clip:id,param:key,at,value:Some(next),ease:false});
                }else{outside=true;}
            }else{property.set(&mut base,next);}
        }
        if outside {self.fail("put the playhead inside the clip to edit an animated effect");}
        if base!=original{changes.push(Command::SetEffect{clip:id,index,effect:base});}
        if changes.len()==1{if let Some(c)=changes.pop(){self.run_gesture(ctx,c);}}else if !changes.is_empty(){self.run_all(changes);}
    }
    pub(crate) fn native_effect_animation_controls(&mut self,ui:&mut Ui,id:picasso_core::ClipId,index:usize,e:&mut Effect){
        use picasso_core::{EffectProperty as P,KeyParam};
        ui.push_id(("native_effect_animation",id.0,index),|ui|{
            egui::CollapsingHeader::new("Animate effect parameters").show(ui,|ui|{
                for p in P::ALL{
                    let Some((label,lo,hi))=p.descriptor(e.kind)else{continue;};
                    let mut value=p.get(*e);
                    ui.horizontal(|ui|{
                        if ui.add(egui::Slider::new(&mut value,lo..=hi).text(label)).changed(){p.set(e,value);}
                        self.key_buttons(ui,id,KeyParam::Effect{index:index as u8,property:p});
                    });
                }
                let keys=self.project().clip(id).map(|(_,c)|c.keyframes.iter().filter(|t|matches!(t.param,KeyParam::Effect{index:i,..} if usize::from(i)==index)).map(|t|Command::ClearKeyframes{clip:id,param:t.param}).collect::<Vec<_>>()).unwrap_or_default();
                if ui.add_enabled(!keys.is_empty(),egui::Button::new("Clear effect keyframes")).clicked(){self.run_all(keys);}
            });
        });
    }

    pub(crate) fn built_in_effect_parameters(
        &mut self, ui: &mut Ui, id: picasso_core::ClipId, index: usize, e: &mut Effect,
    ) {
        use picasso_core::EffectKind;
        if let Some(mut p) = e.collage_params() {
            let old=p;
            ui.push_id(("collage",index), |ui| {
                ui.horizontal(|ui| {
                    ui.label("Columns");
                    ui.add(egui::DragValue::new(&mut p[0]).range(1.0..=8.0).speed(1.0).fixed_decimals(0));
                    ui.label("Rows");
                    ui.add(egui::DragValue::new(&mut p[1]).range(1.0..=8.0).speed(1.0).fixed_decimals(0));
                });
                ui.add(egui::Slider::new(&mut p[2],0.0..=160.0).text("Spacing").suffix(" px"));
                ui.add(egui::Slider::new(&mut p[3],0.0..=160.0).text("Corner radius").suffix(" px"));
                ui.horizontal(|ui| {
                    ui.label("Fit");
                    for (n,label) in ["Stretch","Contain","Cover"].into_iter().enumerate() {
                        ui.selectable_value(&mut p[4],n as f32,label);
                    }
                });
                if ui.button("Reset layout").clicked() {
                    let mut reset=Effect::new(e.kind);reset.enabled=e.enabled;*e=reset;
                    p=reset.collage_params().unwrap_or(old);
                } else if old!=p {
                    p[8]=1.0;e.params=p;e.amount=100.0;
                }
            });
            self.native_effect_animation_controls(ui,id,index,e);
            return;
        }
        ui.horizontal(|ui| {
            ui.add(egui::Slider::new(&mut e.amount, 0.0..=100.0).text(
                if matches!(
                    e.kind,
                    EffectKind::CustomKeyColor
                        | EffectKind::CustomHslKey
                        | EffectKind::Custom3dKey
                        | EffectKind::GreenScreen | EffectKind::BlueScreen
                        | EffectKind::RedScreen | EffectKind::MagentaScreen | EffectKind::CyanScreen | EffectKind::YellowScreen
                        | EffectKind::HslKeyRed | EffectKind::HslKeyYellow | EffectKind::HslKeyGreen
                        | EffectKind::HslKeyCyan | EffectKind::HslKeyBlue | EffectKind::HslKeyMagenta
                        | EffectKind::Keyer3dGreen | EffectKind::Keyer3dBlue | EffectKind::Keyer3dRed | EffectKind::Keyer3dGreenAndBlue
                ) {
                    "Tolerance"
                } else if e.kind == EffectKind::MotionSmoothing {
                    "Interpolation"
                } else if e.kind == EffectKind::LumaKey {
                    "Threshold"
                } else {
                    "Amount"
                },
            ));
            if ui
                .button("Reset")
                .on_hover_text("Reset to defaults")
                .clicked()
            {
                let mut reset = picasso_core::Effect::new(e.kind);
                reset.enabled = e.enabled;
                *e = reset;
            }
        });

        // A backward-compatible parameter view: reading the controls does not modify the old
        // project, only an actual edit opts into the expanded values.
        if let Some(mut params)=e.expanded_params() {
            let mut changed=false;
            let controls=e.kind.parameter_specs();
            let colors:&[(usize,&str)] = match e.kind {
                EffectKind::Duotone => &[(0,"Shadows"),(3,"Highlights")],
                EffectKind::Halftone => &[(3,"Ink color")],
                EffectKind::ColoredBorder | EffectKind::ColoredBorderRounded => &[(2,"Border color")],
                EffectKind::Stroke | EffectKind::StrokeInside => &[(1,"Stroke color")],
                EffectKind::Halation => &[(3,"Halo tint")],
                EffectKind::LightRays | EffectKind::LensFlare => &[(5,"Tint")],
                EffectKind::LensReflections => &[(4,"Tint")],
                _=>&[],
            };
            for &(start,label) in colors {
                let mut color=[params[start],params[start+1],params[start+2]];
                ui.horizontal(|ui|{
                    ui.label(label);
                    if ui.color_edit_button_rgb(&mut color).changed(){params[start..start+3].copy_from_slice(&color);changed=true;}
                });
            }
            for (i,(name,min,max,_)) in controls.iter().enumerate() {
                if colors.iter().any(|&(start,_)|(start..start+3).contains(&i)) || (e.kind==EffectKind::LumaKey&&i==1){continue;}
                changed |= ui.add(egui::Slider::new(&mut params[i],*min..=*max).text(*name)).changed();
            }
            if e.kind==EffectKind::LumaKey {
                let mut invert=params[1]>=0.5;
                if ui.checkbox(&mut invert,"Key bright areas instead").changed() {params[1]=if invert{1.0}else{0.0};changed=true;}
            }
            if changed { params[8]=1.0; e.params=params; }
        }

        // Show param sliders for effects that need extra parameters.
        match e.kind {
            EffectKind::DropShadow=>{
               for (i,label) in ["Offset X","Offset Y","Softness"].into_iter().enumerate(){
                   ui.add(egui::Slider::new(&mut e.params[i],if i==2{0.0..=100.0}else{-100.0..=100.0}).text(label));
               }
               let mut color=[e.params[3],e.params[4],e.params[5]];
               ui.horizontal(|ui|{ui.label("Shadow color");if ui.color_edit_button_rgb(&mut color).changed(){e.params[3..6].copy_from_slice(&color);}});
               ui.small("Casts the shadow from the clip’s existing alpha silhouette");
            }
            EffectKind::AudioSpectrumBars | EffectKind::AudioWaveformLine => {
                ui.weak("Uses a real 42.7 ms stereo window of the top-level timeline mix at the playhead, after clip gain and pan but before track effects. Desktop audio media only; no synthetic readings.");
                ui.small("Amount adjusts overlay opacity. Place on a video, title or adjustment clip.");
            }
            EffectKind::MotionSmoothing => {
                ui.weak("Resamples fractional source frames before the grade and effects. Set a non-integer clip speed to create intermediate pictures. Supports video, compounds and animated generators; no effect at whole source frames or on stills/freeze frames.");
                ui.small("Local motion estimation; occlusions and large movements can produce artifacts.");
            }
            EffectKind::StopMotion=>{ui.small(format!("Hold {} source frames",(1+(e.amount*0.23).round() as u32)));}
            EffectKind::RgbMixer => {
                // The 3x3 matrix: 9 values, each 0..2 where 1.0 = passthrough.
                // Layout: row-major [R→R, R→G, R→B, G→R, G→G, G→B, B→R, B→G, B→B].
                ui.label(egui::RichText::new("RGB Mixer Matrix").size(14.0));
                ui.label(egui::RichText::new(
                    "Each cell is how much of that input channel goes into\nthat output channel. 1.00 = normal, 0.00 = none.",
                ).size(11.0));
                ui.horizontal(|ui| {
                    for (i, label) in [
                        "Red→Red",
                        "Red→Green",
                        "Red→Blue",
                        "Green→Red",
                        "Green→Green",
                        "Green→Blue",
                        "Blue→Red",
                        "Blue→Green",
                        "Blue→Blue",
                    ]
                    .iter()
                    .enumerate()
                    {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(*label).size(13.0));
                            ui.add(
                                egui::Slider::new(&mut e.params[i], 0.0..=2.0)
                                    .show_value(true)
                                    .max_decimals(2),
                            );
                        });
                    }
                    if ui
                        .button("Identity")
                        .on_hover_text("Reset to identity matrix")
                        .clicked()
                    {
                        e.params = picasso_core::Effect::default_params(e.kind);
                    }
                });
            }
            EffectKind::ColorTemperature => {
                ui.label(egui::RichText::new("Temperature").size(14.0));
                ui.label(egui::RichText::new(
                    "-100 = cooler (~10000 K, bluer), 0 = neutral (~6600 K),\n+100 = warmer (~3200 K, oranger).",
                ).size(11.0));
                ui.horizontal(|ui| {
                    ui.add(egui::Slider::new(&mut e.params[0], -100.0..=100.0).text("Shift"));
                    if ui
                        .button("Neutral")
                        .on_hover_text("Reset to 0 (neutral)")
                        .clicked()
                    {
                        e.params[0] = 0.0;
                    }
                });
            }
            EffectKind::DirectionalBlur => {
                ui.label(egui::RichText::new("Direction").size(14.0));
                ui.label(egui::RichText::new(
                    "Blur direction in degrees, 0 = to the right, 90 = down.\nAmount stretches it.",
                ).size(11.0));
                ui.add(egui::Slider::new(&mut e.params[0], 0.0..=359.0).text("Angle"));
            }
            EffectKind::FreeCornerPin | EffectKind::MeshWarper => {
                self.warp_effect_controls(ui, id, index, e);
            }
            EffectKind::ColorPalette
            | EffectKind::DustBuster
            | EffectKind::PatchReplacer
            | EffectKind::CustomKeyColor
            | EffectKind::CustomHslKey
            | EffectKind::Custom3dKey => {
                ui.push_id(("advanced_effect", id.0, index), |ui| {
                    self.advanced_effect_controls(ui, e)
                });
            }
            EffectKind::Diffusion => {
                ui.label(egui::RichText::new("Diffusion").size(14.0));
                ui.label(
                    egui::RichText::new(
                        "Blurred duplicate, screen-blended back\nfor a soft glow look.",
                    )
                    .size(11.0),
                );
            }
            _ => {}
        }
        self.native_effect_animation_controls(ui,id,index,e);
    }

    /// Saves the effects shown in the Inspector as a preset under the name in the save dialog,
    /// then closes the dialog. An empty name does nothing and leaves the dialog open, and a clip
    /// with no effects to read closes the dialog without writing a preset.
    #[cfg(not(target_arch = "wasm32"))]
    fn save_effect_preset(&mut self, effects: Option<&[Effect]>) {
        let name = self.preset_name.trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Some(effects) = effects {
            if crate::effect_presets::save_preset(&name, effects) {
                self.preset_list.0 = f64::NEG_INFINITY; // read the folder again
                self.info(format!("Saved preset: {}", name));
            }
        }
        self.show_effect_preset_name_dialog = false;
        self.preset_name.clear();
    }

    /// Controls shared by the region repair and selectable-colour key effects. Their parameters
    /// go through the same SetEffect gesture as other effects, so draft changes are undoable and
    /// saved with the clip. The sample comes from the actual displayed timeline picture.
    fn advanced_effect_controls(&self, ui: &mut Ui, e: &mut Effect) {
        use picasso_core::EffectKind;
        let fraction = |ui: &mut Ui, v: &mut f32, range: std::ops::RangeInclusive<f32>, name| {
            ui.add(egui::Slider::new(v, range).text(name).fixed_decimals(3));
        };
        match e.kind {
            EffectKind::ColorPalette => {
                ui.label(egui::RichText::new("Dominant colors").strong());
                ui.add(
                    egui::Slider::new(&mut e.params[0], 2.0..=8.0)
                        .step_by(1.0)
                        .text("Swatches"),
                );
                fraction(ui, &mut e.params[1], 0.03..=0.4, "Strip height");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut e.params[2], 0.0, "Bottom");
                    ui.selectable_value(&mut e.params[2], 1.0, "Top");
                });
                ui.weak("Shows the most frequent colors in each frame.");
            }
            EffectKind::DustBuster | EffectKind::PatchReplacer => {
                let patch = e.kind == EffectKind::PatchReplacer;
                ui.label(egui::RichText::new("Repair region").strong());
                fraction(ui, &mut e.params[0], 0.0..=1.0, "Center X");
                fraction(ui, &mut e.params[1], 0.0..=1.0, "Center Y");
                fraction(ui, &mut e.params[2], 0.005..=0.45, "Radius X");
                fraction(ui, &mut e.params[3], 0.005..=0.45, "Radius Y");
                fraction(ui, &mut e.params[4], 0.0..=1.0, "Feather");
                if patch {
                    ui.label(egui::RichText::new("Replacement source").strong());
                    fraction(ui, &mut e.params[5], 0.0..=1.0, "Source X");
                    fraction(ui, &mut e.params[6], 0.0..=1.0, "Source Y");
                }
                ui.collapsing("Place region on preview", |ui| {
                    ui.weak(if patch { "Click to place the repair. Right-click to place its source." } else { "Click the center of the blemish. Choose a radius that covers it completely." });
                    ui.weak("The picture is the timeline output; adjust coordinates manually for transformed clips.");
                    if let Some((rect, response)) = self.effect_sample_preview(ui) {
                        if let Some(pos) = response.interact_pointer_pos().filter(|p| rect.contains(*p)) {
                            let x = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                            let y = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                            let offset = if patch && response.secondary_clicked() { Some(5) } else if response.clicked() || response.dragged() { Some(0) } else { None };
                            if let Some(offset) = offset {
                                e.params[offset] = x;
                                e.params[offset + 1] = y;
                            }
                        }
                        let painter = ui.painter_at(rect);
                        let draw = |x: f32, y: f32, color| {
                            let center = pos2(rect.left() + x * rect.width(), rect.top() + y * rect.height());
                            let radius = vec2(e.params[2] * rect.width(), e.params[3] * rect.height());
                            let points = (0..=48).map(|i| {
                                let theta = i as f32 * std::f32::consts::TAU / 48.0;
                                center + vec2(theta.cos() * radius.x, theta.sin() * radius.y)
                            }).collect();
                            painter.add(Shape::line(points, Stroke::new(1.25, color)));
                            painter.line_segment([center - vec2(3.0, 0.0), center + vec2(3.0, 0.0)], Stroke::new(1.25, color));
                            painter.line_segment([center - vec2(0.0, 3.0), center + vec2(0.0, 3.0)], Stroke::new(1.25, color));
                        };
                        draw(e.params[0], e.params[1], Color32::from_rgb(240, 98, 76));
                        if patch {
                            draw(e.params[5], e.params[6], Color32::from_rgb(60, 190, 245));
                        }
                    }
                });
            }
            EffectKind::CustomKeyColor | EffectKind::CustomHslKey | EffectKind::Custom3dKey => {
                ui.horizontal(|ui| {
                    ui.label("Key color");
                    let mut rgb = [e.params[0], e.params[1], e.params[2]];
                    if ui.color_edit_button_rgb(&mut rgb).changed() {
                        e.params[..3].copy_from_slice(&rgb);
                    }
                });
                fraction(ui, &mut e.params[3], 0.0..=1.0, "Softness");
                fraction(ui, &mut e.params[4], 0.0..=1.0, "Spill removal");
                if e.kind == EffectKind::CustomHslKey {
                    fraction(ui, &mut e.params[6], 0.0..=1.0, "Min. saturation");
                }
                ui.horizontal(|ui| {
                    ui.label("Output");
                    ui.selectable_value(&mut e.params[5], 0.0, "Picture");
                    ui.selectable_value(&mut e.params[5], 1.0, "Matte");
                    ui.selectable_value(&mut e.params[5], 2.0, "Status");
                });
                if e.params[5] != 0.0 {
                    ui.weak("Diagnostic output is rendered; switch to Picture before export.");
                }
                ui.collapsing("Pick color from preview", |ui| {
                    ui.weak("Pause at the desired frame, disable this key if necessary, then click the screen color in the preview.");
                    if let Some((rect, response)) = self.effect_sample_preview(ui) {
                        if response.clicked() {
                            if let (Some(pos), Some(frame)) = (response.interact_pointer_pos().filter(|p| rect.contains(*p)), self.viewer.frame.as_ref()) {
                                let (w, h) = (frame.width as usize, frame.height as usize);
                                let x = (((pos.x - rect.left()) / rect.width() * w as f32) as usize).min(w.saturating_sub(1));
                                let y = (((pos.y - rect.top()) / rect.height() * h as f32) as usize).min(h.saturating_sub(1));
                                if let Some(p) = frame.rgba.get((y * w + x) * 4..(y * w + x) * 4 + 3) {
                                    for i in 0..3 {
                                        e.params[i] = f32::from(p[i]) / 255.0;
                                    }
                                }
                            }
                        }
                    }
                });
            }
            _ => {}
        }
    }

    fn effect_sample_preview(&self, ui: &mut Ui) -> Option<(Rect, egui::Response)> {
        let Some(frame) = self.viewer.frame.as_ref() else {
            ui.weak("Show a timeline frame to sample it.");
            return None;
        };
        if frame.width == 0 || frame.height == 0 {
            return None;
        }
        let width = ui.available_width().clamp(1.0, 320.0);
        let aspect = frame.width as f32 / frame.height as f32;
        let height = (width / aspect).clamp(40.0, 180.0);
        let (area, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        let rect = self.viewer.paint(
            ui,
            area,
            aspect,
            Color32::from_gray(22),
            true,
            crate::actions::Overlays::default(),
        );
        Some((rect, response.on_hover_cursor(egui::CursorIcon::Crosshair)))
    }

    /// The clip's gain and fades.
    fn sound_controls(&mut self, ui: &mut Ui, ctx: &Context, id: picasso_core::ClipId) {
        use picasso_core::{ClipAudio, MAX_GAIN_DB, MIN_GAIN_DB};
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        let (mut audio, duration) = (clip.audio, clip.duration);
        let mut source_sound=clip.sound;
        let can_have_sound=self.project().media(clip.media).is_some_and(|m|matches!(m.source,picasso_core::MediaSource::Video{..}|picasso_core::MediaSource::Audio{..}|picasso_core::MediaSource::Compound{..}));
        let compound=self.project().media(clip.media).is_some_and(|m| matches!(m.source,picasso_core::MediaSource::Compound{..}));
        heading(ui, "Sound");
        if can_have_sound && ui.checkbox(&mut source_sound,"Source audio on this clip").on_hover_text("Enable or disable only this clip’s own audio. Linked picture/audio pairs cannot both reproduce the same source; disable the other clip first.").changed(){self.run(Command::SetClipSound{clip:id,sound:source_sound});}
        ui.horizontal(|ui| {
            if ui.button("Track EQ...").clicked() {
                self.open_track_fx(crate::track_fx::FxTab::Eq);
            }
            if ui.button("Track Dynamics...").clicked() {
                self.open_track_fx(crate::track_fx::FxTab::Dynamics);
            }
        });
        let mut changed = false;
        if compound {
            changed |= ui.checkbox(&mut audio.compound_pitch_lock,"Preserve pitch when retimed")
                .on_hover_text("Preserves each source file's pitch rather than tape speed. Compound track and bus inserts run in playback time; their automation follows the source timeline, including reverse. Legacy compounds use tape speed until enabled.").changed();
        }
        let gain = ui.add(
            egui::Slider::new(&mut audio.gain_db, MIN_GAIN_DB..=MAX_GAIN_DB)
                .suffix(" dB")
                .step_by(0.1)
                .text("Gain"),
        );
        if gain.double_clicked() {
            audio.gain_db = 0.0;
            changed = true;
        }
        changed |= gain.changed();
        ui.horizontal(|ui| {
            ui.label("Fade in");
            changed |= ui
                .add(egui::DragValue::new(&mut audio.fade_in).range(0..=duration))
                .changed();
            ui.label("out");
            changed |= ui
                .add(egui::DragValue::new(&mut audio.fade_out).range(0..=duration))
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label("Fade curve");
            egui::ComboBox::from_id_salt(("fade_curve", id))
                .selected_text(audio.fade_curve.label())
                .show_ui(ui, |ui| {
                    for shape in picasso_core::FadeCurve::ALL {
                        changed |= ui
                            .selectable_value(&mut audio.fade_curve, shape, shape.label())
                            .changed();
                    }
                });
        });
        if changed {
            self.run_gesture(ctx, Command::SetClipAudio { clip: id, audio });
        }
        if ui
            .add_enabled(
                audio != ClipAudio::default(),
                egui::Button::new("Reset sound"),
            )
            .clicked()
        {
            self.run(Command::SetClipAudio {
                clip: id,
                audio: ClipAudio::default(),
            });
        }
    }

    /// The speed of the clip, as a percentage; the clip gets shorter or longer to keep its range.
    fn speed_controls(&mut self, ui: &mut Ui, id: picasso_core::ClipId, speed: f32) {
        heading(ui, "Speed");
        let mut percent = speed * 100.0;
        let response = ui.add(
            egui::DragValue::new(&mut percent)
                .range(MIN_SPEED * 100.0..=MAX_SPEED * 100.0)
                .speed(1.0)
                .suffix(" %"),
        );
        // Applied when the value is let go or typed in, since it changes the clip's length.
        if response.drag_stopped() || (response.lost_focus() && response.changed()) {
            self.run(Command::SetClipSpeed {
                clip: id,
                speed: percent / 100.0,
            });
        }
        ui.horizontal(|ui| {
            for (label, value) in [("50%", 0.5), ("100%", 1.0), ("200%", 2.0)] {
                if ui
                    .add_enabled((speed - value).abs() > 1e-4, egui::Button::new(label))
                    .clicked()
                {
                    self.run(Command::SetClipSpeed {
                        clip: id,
                        speed: value,
                    });
                }
            }
        });
    }

    /// Position, scale, rotation and crop of the clip's picture.
    fn stabilization_controls(&mut self, ui: &mut Ui, ctx: &Context, id: picasso_core::ClipId) {
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let path = self
            .project()
            .media(clip.media)
            .and_then(|m| match &m.source {
                MediaSource::Video { path } | MediaSource::Image { path } => Some(path.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let mut s = clip.stabilization.clone();
        let original = s.clone();

        heading(ui, "Stabilization");
        ui.checkbox(&mut s.enabled, "Stabilize");
        if s.enabled {
            egui::ComboBox::from_label("Method")
                .selected_text(s.method.label())
                .show_ui(ui, |ui| {
                    for m in StabilizationMethod::ALL {
                        ui.selectable_value(&mut s.method, m, m.label());
                    }
                });
            ui.add(egui::Slider::new(&mut s.smoothness, 0.0..=20.0).text("Smoothness"));
            egui::ComboBox::from_label("Crop mode")
                .selected_text(s.crop_mode.label())
                .show_ui(ui, |ui| {
                    for m in StabilizationCropMode::ALL {
                        ui.selectable_value(&mut s.crop_mode, m, m.label());
                    }
                });
            if s.crop_mode == StabilizationCropMode::AutoZoom {
                ui.add(egui::Slider::new(&mut s.crop_percent, 0.0..=50.0).text("Auto-zoom crop %"));
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let analysing = self.stab_rx.is_some();
                if ui
                    .add_enabled(!analysing, egui::Button::new("Analyze"))
                    .clicked()
                {
                    self.start_stabilization_analysis(ctx, id, path, s.method);
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = ctx;
                ui.add_enabled(false, egui::Button::new("Analyze"))
                    .on_disabled_hover_text("Video analysis needs the desktop app");
            }
        }
        if s != original {
            self.run(Command::SetStabilization {
                clip: id,
                stabilization: s,
            });
        }
    }

    pub(crate) fn transform_controls(
        &mut self,
        ui: &mut Ui,
        ctx: &Context,
        id: picasso_core::ClipId,
        t: &mut Transform,
    ) {
        use picasso_core::KeyParam;
        heading(ui, "Transform");
        let before = *t;
        ui.horizontal(|ui| {
            ui.add(egui::Slider::new(&mut t.x, -1.0..=1.0).text("Position X"));
            self.key_buttons(ui, id, KeyParam::PositionX);
        });
        ui.horizontal(|ui| {
            ui.add(egui::Slider::new(&mut t.y, -1.0..=1.0).text("Position Y"));
            self.key_buttons(ui, id, KeyParam::PositionY);
        });
        // One slider for both, so the picture keeps its shape; the numbers below set them apart.
        let mut scale = (t.scale_x + t.scale_y) * 0.5;
        let zoom = ui
            .horizontal(|ui| {
                let r = ui.add(
                    egui::Slider::new(&mut scale, 0.1..=4.0)
                        .logarithmic(true)
                        .text("Zoom"),
                );
                self.key_buttons(ui, id, KeyParam::Zoom);
                r.changed()
            })
            .inner;
        if zoom {
            t.scale_x = scale;
            t.scale_y = scale;
        }
        ui.horizontal(|ui| {
            ui.label("W");
            ui.add(
                egui::DragValue::new(&mut t.scale_x)
                    .range(0.01..=16.0)
                    .speed(0.01),
            );
            ui.label("H");
            ui.add(
                egui::DragValue::new(&mut t.scale_y)
                    .range(0.01..=16.0)
                    .speed(0.01),
            );
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::Slider::new(&mut t.rotation, -180.0..=180.0)
                    .text("Rotation")
                    .suffix(" deg"),
            );
            self.key_buttons(ui, id, KeyParam::Rotation);
        });
        ui.label(RichText::new("Crop").color(theme::TEXT_DIM));
        ui.add(egui::Slider::new(&mut t.crop_left, 0.0..=0.9).text("Left"));
        ui.add(egui::Slider::new(&mut t.crop_right, 0.0..=0.9).text("Right"));
        ui.add(egui::Slider::new(&mut t.crop_top, 0.0..=0.9).text("Top"));
        ui.add(egui::Slider::new(&mut t.crop_bottom, 0.0..=0.9).text("Bottom"));
        if *t != before {
            // Animated values become keyframes; the rest are the clip's own.
            let Some(mut base) = self.project().clip(id).map(|(_, c)| c.transform) else {
                return;
            };
            let zoom_now = (t.scale_x + t.scale_y) * 0.5;
            if t.x != before.x && !self.set_animated(ctx, id, KeyParam::PositionX, t.x) {
                base.x = t.x;
            }
            if t.y != before.y && !self.set_animated(ctx, id, KeyParam::PositionY, t.y) {
                base.y = t.y;
            }
            if t.rotation != before.rotation
                && !self.set_animated(ctx, id, KeyParam::Rotation, t.rotation)
            {
                base.rotation = t.rotation;
            }
            if (t.scale_x != before.scale_x || t.scale_y != before.scale_y)
                && !(zoom && self.set_animated(ctx, id, KeyParam::Zoom, zoom_now))
            {
                base.scale_x = t.scale_x;
                base.scale_y = t.scale_y;
            }
            base.crop_left = t.crop_left;
            base.crop_right = t.crop_right;
            base.crop_top = t.crop_top;
            base.crop_bottom = t.crop_bottom;
            if Some(base) != self.project().clip(id).map(|(_, c)| c.transform) {
                self.run_gesture(
                    ctx,
                    Command::SetClipTransform {
                        clip: id,
                        transform: base,
                    },
                );
            }
        }
        let animated = self
            .project()
            .clip(id)
            .is_some_and(|(_, c)| !c.keyframes.is_empty());
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!t.is_identity(), egui::Button::new("Reset transform"))
                .clicked()
            {
                self.run(Command::SetClipTransform {
                    clip: id,
                    transform: Transform::default(),
                });
            }
            if ui
                .add_enabled(animated, egui::Button::new("Clear keyframes"))
                .on_hover_text("Take away every keyframe of this clip")
                .clicked()
            {
                let commands = self.project().clip(id).map(|(_,c)|c.keyframes.iter().map(|t|Command::ClearKeyframes{clip:id,param:t.param}).collect()).unwrap_or_default();
                if let Err(e) = self.session.dispatch_all(commands) {
                    self.fail(e);
                }
            }
        });
    }
}

/// The Text+ look of a title: alignment, spacing, opacity, outline, shadow and background.
fn text_plus_controls(ui: &mut Ui, st: &mut picasso_core::TextStyle) {
    use picasso_core::TextAlign;
    egui::CollapsingHeader::new("Text+")
        .default_open(!st.is_plain())
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Alignment");
                for (align, name) in [
                    (TextAlign::Left, "Left"),
                    (TextAlign::Center, "Center"),
                    (TextAlign::Right, "Right"),
                ] {
                    ui.selectable_value(&mut st.align, align, name);
                }
            });
            ui.add(egui::Slider::new(&mut st.tracking, -300..=1000).text("Tracking"));
            ui.add(
                egui::Slider::new(&mut st.line_spacing, 50..=400)
                    .text("Line Spacing")
                    .suffix(" %"),
            );
            ui.add(
                egui::Slider::new(&mut st.opacity, 0..=100)
                    .text("Opacity")
                    .suffix(" %"),
            );
            ui.separator();
            egui::ComboBox::from_label("Animation In")
                .selected_text(st.animation.label())
                .show_ui(ui, |ui| {
                    for kind in picasso_core::TitleAnimation::ALL {
                        ui.selectable_value(&mut st.animation, kind, kind.label());
                    }
                });
            ui.add_enabled(
                st.animation != picasso_core::TitleAnimation::None,
                egui::Slider::new(
                    &mut st.animation_ms,
                    picasso_core::title_animation::ANIMATION_MS,
                )
                .text("Duration")
                .suffix(" ms"),
            );
            egui::ComboBox::from_label("Animation Out")
                .selected_text(st.animation_out.label())
                .show_ui(ui, |ui| {
                    for kind in picasso_core::TitleAnimation::ALL {
                        ui.selectable_value(&mut st.animation_out, kind, kind.label());
                    }
                });
            ui.add_enabled(
                st.animation_out != picasso_core::TitleAnimation::None,
                egui::Slider::new(&mut st.animation_out_ms, picasso_core::title_animation::ANIMATION_MS)
                    .text("Out Duration").suffix(" ms"),
            );
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Outline");
                ui.color_edit_button_srgb(&mut st.outline_color);
            });
            ui.add(egui::Slider::new(&mut st.outline, 0..=100).text("Thickness"));
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Drop Shadow");
                ui.color_edit_button_srgb(&mut st.shadow_color);
            });
            ui.add(egui::Slider::new(&mut st.shadow, 0..=200).text("Offset"));
            ui.add(egui::Slider::new(&mut st.shadow_blur, 0..=100).text("Softness"));
            ui.add(
                egui::Slider::new(&mut st.shadow_opacity, 0..=100)
                    .text("Shadow Opacity")
                    .suffix(" %"),
            );
            ui.separator();
            ui.horizontal(|ui| {
                ui.checkbox(&mut st.background, "Background");
                ui.color_edit_button_srgb(&mut st.background_color);
            });
            ui.add_enabled_ui(st.background, |ui| {
                ui.add(
                    egui::Slider::new(&mut st.background_opacity, 0..=100)
                        .text("Box Opacity")
                        .suffix(" %"),
                );
                ui.add(egui::Slider::new(&mut st.padding, 0..=300).text("Padding"));
            });
            if ui
                .add_enabled(!st.is_plain(), egui::Button::new("Reset Text+"))
                .clicked()
            {
                *st = picasso_core::TextStyle::default();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Page;
    use egui::{Context, Event, LayerId, Pos2, RawInput, Shape};

    /// Every text the frame painted, with where its top left corner is.
    fn texts_at(shape: &Shape, out: &mut Vec<(String, Pos2)>) {
        match shape {
            Shape::Text(t) => {
                let text = t.galley.job.text.trim();
                if !text.is_empty() {
                    out.push((text.to_string(), t.pos));
                }
            }
            Shape::Vec(shapes) => shapes.iter().for_each(|s| texts_at(s, out)),
            _ => {}
        }
    }

    /// Where `text` is painted, if it is.
    fn at(texts: &[(String, Pos2)], text: &str) -> Option<Pos2> {
        texts.iter().find(|(t, _)| t == text).map(|(_, p)| *p)
    }

    /// The tests compare English labels; no other test changes the language while this guard is
    /// held.
    fn english() -> std::sync::MutexGuard<'static, ()> {
        let guard = crate::i18n::CHANGING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::i18n::set(crate::i18n::Language::English);
        guard
    }

    struct Frames {
        time: f64,
    }

    impl Frames {
        fn run(
            &mut self,
            app: &mut StudioApp,
            ctx: &Context,
            events: Vec<Event>,
        ) -> Vec<(String, Pos2)> {
            self.time += 0.016;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0))),
                events,
                time: Some(self.time),
                ..RawInput::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.ui(ui));
            out.textures_delta.clear();
            let mut found = Vec::new();
            for clipped in &out.shapes {
                texts_at(&clipped.shape, &mut found);
            }
            found
        }

        /// The texts of a frame once the layout has settled (the window is scaled to its
        /// reference width over the first frames).
        fn settle(&mut self, app: &mut StudioApp, ctx: &Context) -> Vec<(String, Pos2)> {
            let mut texts = Vec::new();
            for _ in 0..4 {
                texts = self.run(app, ctx, vec![]);
            }
            texts
        }
    }

    /// An Edit page showing the demo (or an empty project) with a clip selected.
    fn edit_app(ctx: &Context, demo: bool) -> StudioApp {
        let mut app = StudioApp::new(ctx);
        app.manager.open = false;
        if demo {
            app.load_demo();
        }
        app.page = Page::Edit;
        let first = app
            .project()
            .tracks
            .iter()
            .flat_map(|t| t.clips.first())
            .next()
            .map(|c| c.id);
        app.selection = first;
        if demo {
            let media = app.project().media.first().map(|m| m.id);
            app.selected_media = media;
            app.source.media = media;
            app.source.frame = 42;
            app.playhead = 100;
        }
        app
    }

    /// The Edit page's divider between its two viewer columns, in window points.
    fn divider_x(app: &StudioApp) -> f32 {
        let mut columns = COLUMNS;
        for (column, x) in columns[1..4]
            .iter_mut()
            .zip(app.extra.prefs.panels.edit_columns)
        {
            column.1 = f32::from(x);
        }
        map_x(1348.0, &columns) * crate::chrome::R
    }

    /// The Edit page's geometry, to find where a reference point lands on screen.
    fn edit_point(app: &StudioApp, ctx: &Context, x: f32, y: f32) -> Pos2 {
        let shift = 92.0 - (40.0 + 40.0 * crate::chrome::R);
        let height = ctx.input(|i| i.viewport_rect().height());
        let s = crate::chrome::Screen {
            o: Pos2::new(0.0, -shift),
            h: height + shift,
            warp: Default::default(),
        };
        let painter = Painter::new(ctx.clone(), LayerId::background(), Rect::EVERYTHING);
        let e = Ed::new(&painter, &s, &app.extra.prefs.panels);
        e.at(x, y)
    }

    #[test]
    fn the_edit_page_shows_both_viewers_until_the_inspector_opens() {
        let _only = english();
        let ctx = Context::default();
        let mut frames = Frames { time: 0.0 };
        let mut app = edit_app(&ctx, true);
        app.inspector_open = false;
        let texts = frames.settle(&mut app, &ctx);
        let divider = divider_x(&app);

        assert!(
            at(&texts, "INSPECTOR").is_none(),
            "the inspector is not drawn while it is closed"
        );
        assert_eq!(app.source.frame, 42, "the source viewer keeps its frame");
        let source_tc = app.project().fps.timecode(app.source.frame);
        let source_at = at(&texts, &source_tc);
        assert!(
            source_at.is_some_and(|p| p.x < divider),
            "the source viewer draws its frame in the center column: {source_at:?}"
        );
        let playhead_tc = app.tc(app.playhead as i64);
        let timeline_at = at(&texts, &playhead_tc);
        assert!(
            timeline_at.is_some_and(|p| p.x > divider),
            "the timeline viewer draws its playhead in the right column: {timeline_at:?}"
        );
        let length_tc = app.project().fps.timecode(app.project().duration());
        assert!(
            at(&texts, &length_tc).is_some(),
            "the timeline viewer draws the timeline's length"
        );
    }

    #[test]
    fn the_inspector_takes_the_right_column_and_the_timeline_viewer_the_center() {
        let _only = english();
        let ctx = Context::default();
        let mut frames = Frames { time: 0.0 };
        let mut app = edit_app(&ctx, true);
        app.inspector_open = true;
        let texts = frames.settle(&mut app, &ctx);
        let divider = divider_x(&app);

        let inspector = at(&texts, "INSPECTOR");
        assert!(
            inspector.is_some_and(|p| p.x > divider),
            "the inspector is drawn in the right column: {inspector:?}"
        );
        assert!(
            inspector.is_some_and(|p| p.y < 200.0),
            "the inspector starts at the top of its column: {inspector:?}"
        );

        let playhead_tc = app.tc(app.playhead as i64);
        let timeline_at = at(&texts, &playhead_tc);
        assert!(
            timeline_at.is_some_and(|p| p.x < divider),
            "the timeline viewer moved to the center column: {timeline_at:?}"
        );
        let length_tc = app.project().fps.timecode(app.project().duration());
        let length_at = at(&texts, &length_tc);
        assert!(
            length_at.is_some_and(|p| p.x < divider),
            "the timeline viewer's length moved to the center column: {length_at:?}"
        );

        let source_tc = app.project().fps.timecode(42);
        assert!(
            at(&texts, &source_tc).is_none(),
            "the source viewer is not drawn while the inspector is open"
        );

        let zoom_right: Vec<&(String, Pos2)> = texts
            .iter()
            .filter(|(t, p)| t.ends_with('%') && p.y < 110.0 && p.x > divider)
            .collect();
        assert!(
            zoom_right.is_empty(),
            "no viewer zoom toolbar is left above the inspector: {zoom_right:?}"
        );
        assert!(
            texts
                .iter()
                .any(|(t, p)| t.ends_with('%') && p.y < 110.0 && p.x < divider),
            "the timeline viewer's zoom is drawn in the center column"
        );

        let lowest = texts
            .iter()
            .filter(|(_, p)| p.x > divider)
            .map(|(_, p)| p.y)
            .fold(0.0f32, f32::max);
        assert!(
            lowest > 400.0,
            "the inspector fills the right column down past the picture: lowest text at {lowest}"
        );
    }

    #[test]
    fn the_edit_page_uses_no_widget_id_twice_in_either_viewer_state() {
        let _only = english();
        for demo in [false, true] {
            for inspector in [false, true] {
                let ctx = Context::default();
                let mut frames = Frames { time: 0.0 };
                let mut app = edit_app(&ctx, demo);
                app.inspector_open = inspector;
                for _ in 0..4 {
                    let texts = frames.run(&mut app, &ctx, vec![]);
                    let bad: Vec<&String> = texts
                        .iter()
                        .filter(|(t, _)| t.contains("use of") && t.contains("ID"))
                        .map(|(t, _)| t)
                        .collect();
                    assert!(
                        bad.is_empty(),
                        "demo={demo} inspector={inspector}: ids used twice: {bad:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn title_look_selector_changes_real_saved_title_and_undo_restores_it() {
        let _only=english();
        let ctx=Context::default();
        let mut frames=Frames{time:0.0};
        let mut app=edit_app(&ctx,false);
        app.add_title();
        app.inspector_open=true;
        let id=app.selection.unwrap();
        let media=app.project().clip(id).unwrap().1.media;
        let read=|app:&StudioApp| match &app.project().media(media).unwrap().source {
            picasso_core::MediaSource::Title(t)=>t.style.look,
            _=>panic!(),
        };
        let click=|app:&mut StudioApp,frames:&mut Frames,point:Pos2| {
            let at=point+vec2(5.0,5.0);
            let button=|pressed|Event::PointerButton{pos:at,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()};
            frames.run(app,&ctx,vec![Event::PointerMoved(at),button(true)]);
            frames.run(app,&ctx,vec![button(false)])
        };
        let texts=frames.settle(&mut app,&ctx);
        let plain=at(&texts,"Plain").expect("visible title look selector");
        let popup=click(&mut app,&mut frames,plain);
        let neon=at(&popup,"Neon").or_else(||at(&frames.run(&mut app,&ctx,vec![]),"Neon")).expect("Neon in look menu");
        click(&mut app,&mut frames,neon);
        assert_eq!(read(&app),picasso_core::TitleLook::Neon);
        assert!(app.session.undo());
        assert_eq!(read(&app),picasso_core::TitleLook::Plain);
    }

    #[test]
    fn closing_the_inspector_brings_the_source_viewer_back_unchanged() {
        let _only = english();
        let ctx = Context::default();
        let mut frames = Frames { time: 0.0 };
        let mut app = edit_app(&ctx, true);
        let divider = divider_x(&app);

        app.inspector_open = false;
        let texts = frames.settle(&mut app, &ctx);
        let source_tc = app.project().fps.timecode(app.source.frame);
        assert!(
            at(&texts, &source_tc).is_some_and(|p| p.x < divider),
            "the source viewer is drawn first"
        );

        let media = app.source.media;
        app.inspector_open = true;
        let texts = frames.settle(&mut app, &ctx);
        assert!(
            at(&texts, &source_tc).is_none(),
            "the source viewer is hidden while the inspector is open"
        );
        assert_eq!(
            app.source.media, media,
            "the source viewer keeps its media while hidden"
        );
        assert_eq!(
            app.source.frame, 42,
            "the source viewer keeps its frame while hidden"
        );

        app.inspector_open = false;
        let texts = frames.settle(&mut app, &ctx);
        assert!(
            at(&texts, &source_tc).is_some_and(|p| p.x < divider),
            "the source viewer is back where it was"
        );
        assert_eq!(
            app.source.media, media,
            "the source viewer still shows its media"
        );
    }

    #[test]
    fn the_center_viewers_scrub_moves_the_timeline_not_the_hidden_source() {
        let _only = english();
        let ctx = Context::default();
        let mut frames = Frames { time: 0.0 };
        let mut app = edit_app(&ctx, true);
        app.inspector_open = true;
        frames.settle(&mut app, &ctx);
        let before = app.source.frame;

        let p = edit_point(&app, &ctx, slot_x(1678.0, VIEWER_CENTER), 517.0);
        let button = |pressed: bool| Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frames.run(&mut app, &ctx, vec![button(true)]);
        frames.run(&mut app, &ctx, vec![button(false)]);
        frames.run(&mut app, &ctx, vec![]);

        assert!(
            app.playhead > 0,
            "a click on the center viewer's scrub bar moved the timeline: {}",
            app.playhead
        );
        assert_eq!(
            app.source.frame, before,
            "the hidden source viewer did not scrub"
        );
    }

    #[test]
    fn the_timeline_viewer_transport_shows_named_tooltips() {
        let _only = english();
        let buttons = [
            (1540.0, "Go to the first frame"),
            (1592.0, "Previous frame"),
            (1641.0, "Stop"),
            (1689.0, "Play"),
            (1742.0, "Go to the last frame"),
            (1802.0, "Loop playback"),
        ];
        for inspector in [false, true] {
            let ctx = Context::default();
            // Show tooltips at once instead of waiting half a second in the test.
            ctx.all_styles_mut(|style| {
                style.interaction.tooltip_delay = 0.0;
                style.interaction.show_tooltips_only_when_still = false;
            });
            let mut frames = Frames { time: 0.0 };
            let mut app = edit_app(&ctx, true);
            app.inspector_open = inspector;
            frames.settle(&mut app, &ctx);
            let column = if inspector {
                VIEWER_CENTER
            } else {
                VIEWER_RIGHT
            };

            for (x, tip) in buttons {
                let p = edit_point(&app, &ctx, slot_x(x, column), 566.0);
                frames.run(&mut app, &ctx, vec![Event::PointerMoved(p)]);
                // The first hovered frame opens the tooltip; the next one paints it.
                frames.run(&mut app, &ctx, vec![]);
                let texts = frames.run(&mut app, &ctx, vec![]);
                assert!(
                    at(&texts, tip).is_some(),
                    "inspector={inspector}: hovering the transport at {x} shows the {tip:?} tooltip"
                );
                frames.run(
                    &mut app,
                    &ctx,
                    vec![Event::PointerMoved(Pos2::new(5.0, 1075.0))],
                );
                frames.run(&mut app, &ctx, vec![]);
                frames.run(&mut app, &ctx, vec![]);
            }

            // The text comes from the tooltip, not a label: it goes away with the pointer.
            let away = Pos2::new(5.0, 1075.0);
            frames.run(&mut app, &ctx, vec![Event::PointerMoved(away)]);
            frames.run(&mut app, &ctx, vec![]);
            let texts = frames.run(&mut app, &ctx, vec![]);
            for (_, tip) in buttons {
                assert!(
                    at(&texts, tip).is_none(),
                    "inspector={inspector}: the {tip:?} tooltip closes when the pointer leaves"
                );
            }
        }
    }
}
