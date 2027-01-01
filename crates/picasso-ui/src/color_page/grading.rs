//! Node-local log and tonal grading and an RGB channel mixer. All edits go through the
//! same undoable SetGrade command as primaries; no display-only correction or effect insert.
use super::*;

const CHANNELS: [&str; 3] = ["R", "G", "B"];
const CHANNEL_COLORS: [Color32; 3] = [
    Color32::from_rgb(220, 95, 95),
    Color32::from_rgb(95, 205, 124),
    Color32::from_rgb(107, 145, 232),
];

fn button(
    ui: &mut Ui,
    c: &Cv,
    id: &str,
    x: f32,
    y: f32,
    width: f32,
    title: &str,
    selected: bool,
) -> bool {
    let rect = c.rect(x, y, x + width, y + 22.0);
    let r = ui.interact(rect, ui.id().with(id), Sense::click());
    let color = if selected {
        Color32::from_rgb(73, 73, 81)
    } else if r.hovered() {
        Color32::from_rgb(57, 57, 63)
    } else {
        FIELD
    };
    c.p.rect_filled(rect, 3.0, color);
    c.p.rect_stroke(
        rect,
        3.0,
        Stroke::new(1.0, Color32::from_gray(68)),
        StrokeKind::Inside,
    );
    c.label(
        x + width / 2.0,
        y + 11.0,
        Align2::CENTER_CENTER,
        title,
        11.0,
        TEXT,
        selected,
    );
    r.clicked()
}

/// A labelled value field with direct numeric entry, bounded dragging and independent reset.
fn field(
    ui: &mut Ui,
    c: &Cv,
    id: (&str, usize),
    x: f32,
    y: f32,
    width: f32,
    label: &str,
    val: &mut f32,
    neutral: f32,
    lo: f32,
    hi: f32,
    speed: f32,
) {
    c.label(x, y, Align2::LEFT_CENTER, label, 11.0, LABEL, false);
    let box_x = x + width * 0.53;
    let r = ui
        .push_id(id, |ui| {
            ui.put(
                c.rect(box_x, y - 10.0, x + width - 18.0, y + 10.0),
                egui::DragValue::new(val)
                    .range(lo..=hi)
                    .speed(speed)
                    .fixed_decimals(2),
            )
        })
        .inner;
    r.on_hover_text("Drag or enter a value");
    c.icon(x + width - 7.0, y, Icon::Reset, GREY, 0.45);
    if ui
        .interact(
            c.rect(x + width - 17.0, y - 10.0, x + width + 3.0, y + 10.0),
            ui.id().with((id, "reset")),
            Sense::click(),
        )
        .on_hover_text("Reset value")
        .clicked()
    {
        *val = neutral;
    }
}

fn wheel(
    ui: &mut Ui,
    c: &Cv,
    group: &str,
    n: usize,
    cx: f32,
    title: &str,
    color: &mut [f32; 3],
    radius: f32,
) {
    c.label(cx, 782.0, Align2::CENTER_CENTER, title, 12.0, TEXT, true);
    color_wheel(
        ui,
        ui.id().with(("advanced_wheel", group, n)),
        c.at(cx, 852.0),
        radius * R,
        color,
        0.0,
        2.0,
        -50.0,
    );
    for i in 0..3 {
        let x = cx - 69.0 + i as f32 * 46.0;
        c.label(
            x + 21.0,
            925.0,
            Align2::CENTER_CENTER,
            CHANNELS[i],
            10.0,
            CHANNEL_COLORS[i],
            true,
        );
        if let Some(v) = value_box(
            ui,
            c,
            (group, n * 4 + i),
            (x, 936.0, x + 42.0, 956.0),
            color[i],
            &format!("{:+.2}", color[i]),
            0.008,
            0.0,
        ) {
            color[i] = v.clamp(-2.0, 2.0);
        }
    }
    if button(
        ui,
        c,
        &format!("{group}_reset_{n}"),
        cx - 31.0,
        968.0,
        62.0,
        "Reset",
        false,
    ) {
        *color = [0.0; 3];
    }
}

impl StudioApp {
    pub(super) fn color_advanced_grading(&mut self, ui: &mut Ui, ctx: &Context, c: &Cv) {
        let c = &c.fresh();
        let palette = self.color.palette;
        let full = matches!(palette, Palette::Tonal | Palette::Warp);
        let width = if full { 1440.0 } else { 720.0 };
        let title = match palette {
            Palette::Log => "Primaries - Log Wheels",
            Palette::Tonal => "Tonal Wheels - HDR-style SDR grading",
            Palette::Mixer => "RGB Mixer",
            Palette::Key => "Key - Node Output",
            Palette::Cst => "Color Space Transform",
            Palette::Warp => "Color Warper - Hue / Saturation",
            _ => return,
        };
        c.band(0.0, 693.0, width - 1.0, 717.0, BAR);
        c.label(
            11.0,
            705.0,
            Align2::LEFT_CENTER,
            title,
            12.0,
            theme::WHITE,
            true,
        );
        c.line((0.0, 717.5), (width, 717.5), 1.0, LINE);
        c.vline(width - 0.5, 693.0, 1004.0);
        if button(
            ui,
            c,
            "advanced_primaries",
            width - 192.0,
            694.0,
            98.0,
            "Primaries",
            false,
        ) {
            self.color.palette = Palette::Wheels;
        }
        let reset = button(
            ui,
            c,
            "advanced_grade_reset",
            width - 84.0,
            694.0,
            74.0,
            "Reset",
            false,
        );
        let Some(id) = self.current_clip() else {
            c.label(
                width / 2.0,
                841.0,
                Align2::CENTER_CENTER,
                "Select a clip to grade",
                14.0,
                LABEL,
                false,
            );
            return;
        };
        let node = self.node_for(id);
        let Some(mut grade) = self
            .project()
            .clip(id)
            .and_then(|(_, clip)| clip.node(node))
            .cloned()
        else {
            return;
        };
        let before = grade.clone();
        let neutral = ColorGrade::default();
        match palette {
            Palette::Log => {
                if reset {
                    grade.log = neutral.log;
                }
                let defaults = ColorGrade::default().log;
                field(
                    ui,
                    c,
                    ("log_range", 0),
                    18.0,
                    742.0,
                    217.0,
                    "Low range",
                    &mut grade.log.low_range,
                    defaults.low_range,
                    0.01,
                    0.95,
                    0.005,
                );
                field(
                    ui,
                    c,
                    ("log_range", 1),
                    252.0,
                    742.0,
                    217.0,
                    "High range",
                    &mut grade.log.high_range,
                    defaults.high_range,
                    0.05,
                    0.99,
                    0.005,
                );
                field(
                    ui,
                    c,
                    ("log_range", 2),
                    486.0,
                    742.0,
                    217.0,
                    "Softness",
                    &mut grade.log.softness,
                    defaults.softness,
                    0.001,
                    0.5,
                    0.005,
                );
                for (n, (name, rgb)) in [
                    ("Shadows", &mut grade.log.shadows),
                    ("Midtones", &mut grade.log.midtones),
                    ("Highlights", &mut grade.log.highlights),
                ]
                .into_iter()
                .enumerate()
                {
                    wheel(
                        ui,
                        c,
                        "log_rgb",
                        n,
                        120.0 + n as f32 * 240.0,
                        name,
                        rgb,
                        56.0,
                    );
                }
            }
            Palette::Tonal => {
                if reset {
                    grade.tonal = neutral.tonal;
                }
                field(
                    ui,
                    c,
                    ("tonal_global", 0),
                    18.0,
                    742.0,
                    270.0,
                    "Global exposure (EV)",
                    &mut grade.tonal.exposure,
                    0.0,
                    -4.0,
                    4.0,
                    0.02,
                );
                field(
                    ui,
                    c,
                    ("tonal_global", 1),
                    310.0,
                    742.0,
                    270.0,
                    "Global saturation",
                    &mut grade.tonal.saturation,
                    1.0,
                    0.0,
                    2.0,
                    0.01,
                );
                c.label(
                    610.0,
                    742.0,
                    Align2::LEFT_CENTER,
                    "Display-referred SDR • six luminance ranges",
                    11.0,
                    LABEL,
                    false,
                );
                for (n, (zone, title)) in grade
                    .tonal
                    .zones
                    .iter_mut()
                    .zip(["Black", "Dark", "Shadow", "Light", "Highlight", "Specular"])
                    .enumerate()
                {
                    let cx = 120.0 + n as f32 * 240.0;
                    if n > 0 {
                        c.vline(cx - 120.0, 767.0, 1001.0);
                    }
                    c.label(cx, 780.0, Align2::CENTER_CENTER, title, 12.0, TEXT, true);
                    color_wheel(
                        ui,
                        ui.id().with(("tonal_rgb", n)),
                        c.at(cx, 839.0),
                        48.0 * R,
                        &mut zone.color,
                        0.0,
                        2.0,
                        -50.0,
                    );
                    field(
                        ui,
                        c,
                        ("zone_ev", n),
                        cx - 95.0,
                        912.0,
                        190.0,
                        "Exposure",
                        &mut zone.exposure,
                        0.0,
                        -4.0,
                        4.0,
                        0.02,
                    );
                    field(
                        ui,
                        c,
                        ("zone_sat", n),
                        cx - 95.0,
                        940.0,
                        190.0,
                        "Saturation",
                        &mut zone.saturation,
                        1.0,
                        0.0,
                        2.0,
                        0.01,
                    );
                    if button(
                        ui,
                        c,
                        &format!("zone_reset_{n}"),
                        cx - 31.0,
                        968.0,
                        62.0,
                        "Reset",
                        false,
                    ) {
                        *zone = ColorGrade::default().tonal.zones[n];
                    }
                }
            }
            Palette::Mixer => {
                if reset {
                    grade.mixer = neutral.mixer;
                }
                if button(
                    ui,
                    c,
                    "mixer_preserve_luma",
                    18.0,
                    730.0,
                    158.0,
                    "Preserve luminance",
                    grade.mixer.preserve_luma,
                ) {
                    grade.mixer.preserve_luma = !grade.mixer.preserve_luma;
                }
                if button(
                    ui,
                    c,
                    "mixer_mono",
                    188.0,
                    730.0,
                    112.0,
                    "Monochrome",
                    grade.mixer.monochrome,
                ) {
                    grade.mixer.monochrome = !grade.mixer.monochrome;
                }
                c.label(
                    319.0,
                    741.0,
                    Align2::LEFT_CENTER,
                    "Input channel contribution",
                    11.0,
                    LABEL,
                    false,
                );
                for output in 0..3 {
                    let x = 14.0 + output as f32 * 236.0;
                    c.label(
                        x + 105.0,
                        784.0,
                        Align2::CENTER_CENTER,
                        ["Red output", "Green output", "Blue output"][output],
                        13.0,
                        CHANNEL_COLORS[output],
                        true,
                    );
                    for input in 0..3 {
                        let neutral = if input == output { 1.0 } else { 0.0 };
                        field(
                            ui,
                            c,
                            ("mix_channel", output * 3 + input),
                            x + 10.0,
                            821.0 + input as f32 * 42.0,
                            201.0,
                            CHANNELS[input],
                            &mut grade.mixer.matrix[output][input],
                            neutral,
                            -2.0,
                            2.0,
                            0.01,
                        );
                        underline_thin(
                            c,
                            x + 10.0,
                            x + 211.0,
                            833.0 + input as f32 * 42.0,
                            CHANNEL_COLORS[input].gamma_multiply(0.4),
                            CHANNEL_COLORS[input],
                        );
                    }
                    if button(
                        ui,
                        c,
                        &format!("mix_reset_{output}"),
                        x + 76.0,
                        968.0,
                        62.0,
                        "Reset",
                        false,
                    ) {
                        grade.mixer.matrix[output] = ColorGrade::default().mixer.matrix[output];
                    }
                }
            }
            Palette::Cst => {
                if reset {
                    grade.color_space = neutral.color_space;
                }
                self.color_space_panel(ui, c, &mut grade);
            }
            Palette::Key => {
                if reset {
                    grade.key_output = neutral.key_output;
                }
                self.color_key_output(ui, c, &mut grade);
            }
            Palette::Warp => {
                if reset {
                    grade.hue_warp = neutral.hue_warp;
                    self.color.warp_point = None;
                }
                self.color_warp_grid(ui, c, &mut grade);
            }
            _ => return,
        }
        let grade = grade.sanitized();
        if grade != before {
            self.run_gesture(
                ctx,
                Command::SetGrade {
                    clip: id,
                    grade,
                    node,
                },
            );
        }
    }
}

fn warp_position(center: Pos2, radius: f32, hs: [f32; 2]) -> Pos2 {
    let angle = hs[0].to_radians();
    center + vec2(angle.cos(), -angle.sin()) * radius * hs[1]
}
fn warp_sample(center: Pos2, radius: f32, point: Pos2) -> [f32; 2] {
    let d = point - center;
    [
        (-d.y).atan2(d.x).to_degrees().rem_euclid(360.0),
        (d.length() / radius.max(1.0)).clamp(0.0, 1.0),
    ]
}

impl StudioApp {
    fn color_warp_grid(&mut self, ui: &mut Ui, c: &Cv, grade: &mut ColorGrade) {
        use picasso_color::HueWarpGrade as W;
        let center = c.at(390.0, 859.0);
        let radius = 121.0 * R;
        let p = c.p.with_clip_rect(c.rect(10.0, 719.0, 760.0, 1003.0));
        // Hue and saturation colour field, with fixed neutral at centre. The overlaid mesh is
        // the real output of the node's control points, not a decorative bitmap.
        let mut mesh = egui::Mesh::default();
        let steps = 96;
        mesh.colored_vertex(center, Color32::from_gray(49));
        for i in 0..=steps {
            let h = i as f32 * 360.0 / steps as f32;
            let color: Color32 = egui::ecolor::Hsva::new(h / 360.0, 0.82, 0.74, 1.0).into();
            mesh.colored_vertex(warp_position(center, radius, [h, 1.0]), color);
            if i > 0 {
                mesh.add_triangle(0, i, i + 1);
            }
        }
        p.add(egui::Shape::mesh(mesh));
        for f in W::SATURATIONS {
            p.circle_stroke(
                center,
                radius * f,
                Stroke::new(1.0, Color32::from_white_alpha(34)),
            );
        }
        for h in W::HUES {
            p.line_segment(
                [center, warp_position(center, radius, [h, 1.0])],
                Stroke::new(1.0, Color32::from_white_alpha(28)),
            );
        }
        // Triangular mesh of the actual warped control points.
        let grid: [[Pos2; 6]; 3] = std::array::from_fn(|r| {
            std::array::from_fn(|s| {
                warp_position(
                    center,
                    radius,
                    grade.hue_warp.point(r, s).unwrap_or([0., 0.]),
                )
            })
        });
        for r in 0..3 {
            for s in 0..6 {
                let a = grid[r][s];
                let b = grid[r][(s + 1) % 6];
                p.line_segment([a, b], Stroke::new(1.4, Color32::from_white_alpha(170)));
                p.line_segment(
                    [a, if r == 0 { center } else { grid[r - 1][s] }],
                    Stroke::new(1.2, Color32::from_white_alpha(140)),
                );
            }
        }
        p.circle_filled(center, 4.0 * R, Color32::from_gray(230));
        for (r, row) in grid.iter().enumerate() {
            for (s, at) in row.iter().enumerate() {
                let selected = self.color.warp_point == Some((r, s));
                p.circle_filled(
                    *at,
                    if selected { 5.4 * R } else { 4.0 * R },
                    if selected {
                        Color32::WHITE
                    } else {
                        Color32::from_gray(38)
                    },
                );
                p.circle_stroke(*at, 5.4 * R, Stroke::new(1.2, Color32::WHITE));
                let response = ui
                    .interact(
                        Rect::from_center_size(*at, vec2(17.0, 17.0) * R),
                        ui.id().with(("warper_point", r, s)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(egui::CursorIcon::Grab)
                    .on_hover_text("Drag to remap this hue and saturation");
                if response.clicked() || response.drag_started() || response.dragged() {
                    self.color.warp_point = Some((r, s));
                }
                if response.dragged() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        grade
                            .hue_warp
                            .set_point(r, s, warp_sample(center, radius, pos));
                    }
                }
                if response.double_clicked() {
                    grade
                        .hue_warp
                        .set_point(r, s, [W::HUES[s], W::SATURATIONS[r]]);
                }
            }
        }
        c.vline(760.0, 719.0, 1004.0);
        c.label(
            791.0,
            744.0,
            Align2::LEFT_CENTER,
            "HUE / SATURATION MESH",
            13.0,
            TEXT,
            true,
        );
        c.label(
            791.0,
            769.0,
            Align2::LEFT_CENTER,
            "Move a point to change nearby colours; the centre stays neutral.",
            11.0,
            LABEL,
            false,
        );
        if button(
            ui,
            c,
            "warp_preserve_luma",
            791.0,
            791.0,
            166.0,
            "Preserve luminance",
            grade.hue_warp.preserve_luma,
        ) {
            grade.hue_warp.preserve_luma = !grade.hue_warp.preserve_luma;
        }
        if let Some((r, s)) = self.color.warp_point {
            if let Some([h, sat]) = grade.hue_warp.point(r, s) {
                c.label(
                    791.0,
                    837.0,
                    Align2::LEFT_CENTER,
                    &format!(
                        "Selected: {}° / {:.0}%",
                        W::HUES[s],
                        W::SATURATIONS[r] * 100.0
                    ),
                    12.0,
                    TEXT,
                    true,
                );
                let mut hue = h;
                let mut saturation = sat;
                field(
                    ui,
                    c,
                    ("warp_hue", 0),
                    791.0,
                    875.0,
                    280.0,
                    "Hue (degrees)",
                    &mut hue,
                    W::HUES[s],
                    0.0,
                    360.0,
                    0.5,
                );
                field(
                    ui,
                    c,
                    ("warp_sat", 0),
                    791.0,
                    903.0,
                    280.0,
                    "Saturation",
                    &mut saturation,
                    W::SATURATIONS[r],
                    0.0,
                    1.0,
                    0.005,
                );
                if [hue, saturation] != [h, sat] {
                    grade.hue_warp.set_point(r, s, [hue, saturation]);
                }
                if button(
                    ui,
                    c,
                    "warp_reset_point",
                    791.0,
                    937.0,
                    125.0,
                    "Reset selected",
                    false,
                ) {
                    grade
                        .hue_warp
                        .set_point(r, s, [W::HUES[s], W::SATURATIONS[r]]);
                }
            }
        } else {
            c.label(
                791.0,
                862.0,
                Align2::LEFT_CENTER,
                "Select a mesh point to edit its exact values.",
                12.0,
                LABEL,
                false,
            );
        }
        c.label(
            791.0,
            986.0,
            Align2::LEFT_CENTER,
            "Double-click any point to restore its original colour.",
            11.0,
            LABEL,
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advanced_palettes_click_drag_render_and_undo() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.manager.open = false;
        app.load_demo();
        app.page = crate::app::Page::Color;
        app.go_to(2);
        let id = app.current_clip().unwrap();
        let screen = Screen {
            o: Pos2::ZERO,
            h: 1080.,
            warp: Default::default(),
        };
        let pos = |x, y| screen.p(x * R, screen.h - (FRESH_HEIGHT - y) * R);
        let mut n = 0;
        let mut frame = |app: &mut StudioApp, events: Vec<egui::Event>| {
            n += 1;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1920., 1080.))),
                    time: Some(n as f64 / 60.),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let painter = ui.painter().clone();
                    let c = Cv::new(&painter, &screen);
                    app.color_palette_row(ui, &ctx, &c);
                    match app.color.palette {
                        Palette::Wheels => app.color_primaries(ui, &ctx, &c),
                        Palette::Log
                        | Palette::Tonal
                        | Palette::Mixer
                        | Palette::Warp
                        | Palette::Key
                        | Palette::Cst => app.color_advanced_grading(ui, &ctx, &c),
                        _ => (),
                    }
                },
            );
            out.textures_delta.clear();
            if !ctx.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                app.session.end_gesture();
            }
        };
        let event = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        macro_rules! click {
            ($x:expr,$y:expr) => {{
                let p = pos($x, $y);
                frame(&mut app, vec![]);
                frame(&mut app, vec![egui::Event::PointerMoved(p), event(p, true)]);
                frame(&mut app, vec![event(p, false)]);
                frame(&mut app, vec![]);
            }};
        }
        macro_rules! drag {
            ($a:expr,$b:expr) => {{
                let a = $a;
                let b = $b;
                frame(&mut app, vec![]);
                frame(&mut app, vec![egui::Event::PointerMoved(a), event(a, true)]);
                frame(&mut app, vec![egui::Event::PointerMoved(b)]);
                frame(&mut app, vec![event(b, false)]);
                frame(&mut app, vec![]);
            }};
        }
        let grade = |app: &StudioApp| app.project().clip(id).unwrap().1.grade.clone();
        let before = grade(&app);
        click!(268., 674.);
        assert_eq!(app.color.palette, Palette::Mixer);
        click!(230., 741.);
        let mixed = grade(&app);
        assert!(mixed.mixer.monochrome);
        let rgb = mixed.apply([0.75, 0.2, 0.05]);
        assert!((rgb[0] - rgb[1]).abs() < 1e-4 && (rgb[1] - rgb[2]).abs() < 1e-4);
        assert!(app.session.undo());
        assert_eq!(grade(&app), before);
        click!(150., 674.);
        click!(662., 705.);
        assert_eq!(app.color.palette, Palette::Log);
        drag!(pos(120., 852.), pos(145., 834.));
        assert_ne!(grade(&app).log, before.log);
        assert!(app.session.undo());
        assert_eq!(grade(&app), before);
        click!(211., 674.);
        assert_eq!(app.color.palette, Palette::Tonal);
        drag!(pos(600., 839.), pos(620., 820.));
        assert_ne!(grade(&app).tonal, before.tonal);
        assert!(app.session.undo());
        assert_eq!(grade(&app), before);
        click!(837., 674.);
        assert_eq!(app.color.palette, Palette::Warp);
        let center = pos(390., 859.);
        let start = warp_position(center, 121. * R, [0., 1.]);
        let end = warp_position(center, 121. * R, [25., 0.85]);
        drag!(start, end);
        assert_ne!(grade(&app).hue_warp, before.hue_warp);
        assert_ne!(
            grade(&app).apply([0.9, 0.15, 0.13]),
            before.apply([0.9, 0.15, 0.13])
        );
        assert!(app.session.undo());
        assert_eq!(grade(&app), before);
        click!(1200., 674.);
        assert_eq!(app.color.palette, Palette::Key);
        click!(75., 879.);
        assert!(grade(&app).key_output.invert);
        assert!(app.session.undo());
        assert_eq!(grade(&app), before);
        click!(31.5, 674.);
        assert_eq!(app.color.palette, Palette::Cst);
        click!(70., 772.);
        assert!(grade(&app).color_space.enabled);
        assert!(app.session.undo());
        assert_eq!(grade(&app), before);
    }

    #[test]
    fn warper_geometry_round_trip() {
        let center = pos2(91., 91.);
        for h in [0., 59., 180., 359.] {
            let hs = warp_sample(center, 100., warp_position(center, 100., [h, 0.8]));
            assert!((hs[0] - h).abs() < 0.001 && (hs[1] - 0.8).abs() < 0.001);
        }
    }
}

#[cfg(test)]
impl StudioApp {
    pub(crate) fn set_professional_color_shot(&mut self, n: usize) {
        self.color.palette = [
            Palette::Log,
            Palette::Tonal,
            Palette::Mixer,
            Palette::Warp,
            Palette::Key,
            Palette::Cst,
        ][n];
        self.color.kind = if n == 3 {
            ScopeKind::Vectorscope
        } else {
            ScopeKind::RgbWaveform
        };
        self.color.measured = None;
        self.color.warp_point = Some((2, 0));
        self.go_to(2);
        let Some(id) = self.current_clip() else {
            return;
        };
        let mut grade = self.project().clip(id).unwrap().1.grade.clone();
        // A modest demonstrative correction of built-in demo media, not a production grade.
        match n {
            0 => grade.log.midtones = [0.18, 0.02, -0.12],
            1 => {
                grade.tonal.zones[2].exposure = 0.3;
                grade.tonal.zones[3].color = [0.1, 0., -0.1];
            }
            2 => {
                grade.mixer.matrix[0][1] = 0.12;
                grade.mixer.matrix[0][0] = 0.88;
            }
            3 => {
                grade.hue_warp.set_point(2, 0, [18., 0.9]);
            }
            4 => {
                grade.key_output.gain = 75.;
                grade.key_output.offset = 10.;
                grade.gamma = [1.05, 1.05, 1.05];
            }
            5 => {
                grade.color_space.enabled = true;
                grade.color_space.output_transfer =
                    picasso_color::color_space::TransferCurve::Gamma24;
            }
            _ => return,
        }
        self.run(Command::SetGrade {
            clip: id,
            grade,
            node: 0,
        });
    }
}

impl StudioApp {
    fn color_key_output(&mut self, ui: &mut Ui, c: &Cv, grade: &mut ColorGrade) {
        c.label(
            20.,
            742.,
            Align2::LEFT_CENTER,
            "Output matte — applies to this node",
            12.,
            TEXT,
            true,
        );
        c.label(
            20.,
            767.,
            Align2::LEFT_CENTER,
            "Scales the qualifier and power-window mask before compositing the correction.",
            11.,
            LABEL,
            false,
        );
        field(
            ui,
            c,
            ("key_output", 0),
            25.,
            805.,
            238.,
            "Output gain (%)",
            &mut grade.key_output.gain,
            100.,
            0.,
            100.,
            0.4,
        );
        field(
            ui,
            c,
            ("key_output", 1),
            25.,
            835.,
            238.,
            "Output offset (%)",
            &mut grade.key_output.offset,
            0.,
            -100.,
            100.,
            0.4,
        );
        if button(
            ui,
            c,
            "key_invert",
            25.,
            868.,
            120.,
            "Invert matte",
            grade.key_output.invert,
        ) {
            grade.key_output.invert = !grade.key_output.invert;
        }
        if button(
            ui,
            c,
            "key_highlight",
            25.,
            898.,
            120.,
            "Highlight key",
            self.color.highlight,
        ) {
            self.color.highlight = !self.color.highlight;
        }
        c.label(
            25.,
            961.,
            Align2::LEFT_CENTER,
            "Highlight is viewer-only.",
            11.,
            LABEL,
            false,
        );
        let graph = c.rect(315., 791., 694., 965.);
        c.p.rect_filled(graph, 0., FIELD);
        for i in 0..=4 {
            let t = i as f32 / 4.;
            let x = graph.left() + graph.width() * t;
            let y = graph.bottom() - graph.height() * t;
            c.p.line_segment(
                [pos2(x, graph.top()), pos2(x, graph.bottom())],
                Stroke::new(1., Color32::from_gray(49)),
            );
            c.p.line_segment(
                [pos2(graph.left(), y), pos2(graph.right(), y)],
                Stroke::new(1., Color32::from_gray(49)),
            );
        }
        let points = (0..=100)
            .map(|i| {
                let x = i as f32 / 100.;
                let y = grade.key_output.apply(x);
                pos2(
                    graph.left() + x * graph.width(),
                    graph.bottom() - y * graph.height(),
                )
            })
            .collect();
        c.p.add(egui::Shape::line(
            points,
            Stroke::new(2., Color32::from_rgb(221, 183, 120)),
        ));
        c.label(
            500.,
            982.,
            Align2::CENTER_CENTER,
            "Input matte 0 → 100%",
            11.,
            LABEL,
            false,
        );
        c.label(
            505.,
            776.,
            Align2::CENTER_CENTER,
            "Output matte transfer",
            12.,
            TEXT,
            true,
        );
    }
}

impl StudioApp {
    fn color_space_panel(&mut self, ui: &mut Ui, c: &Cv, grade: &mut ColorGrade) {
        use picasso_color::color_space::{GamutMapping, RgbPrimaries, TransferCurve};
        let transform = &mut grade.color_space;
        c.label(
            20.,
            742.,
            Align2::LEFT_CENTER,
            "Node input transform • SDR full-range RGB",
            12.,
            TEXT,
            true,
        );
        if button(
            ui,
            c,
            "cst_enabled",
            20.,
            761.,
            115.,
            "Enabled",
            transform.enabled,
        ) {
            transform.enabled = !transform.enabled;
        }
        c.label(
            152.,
            772.,
            Align2::LEFT_CENTER,
            "Converts primaries and transfer functions before this node's correction.",
            11.,
            LABEL,
            false,
        );
        fn choice<T: Copy + PartialEq>(
            ui: &mut Ui,
            c: &Cv,
            id: &str,
            label: &str,
            x: f32,
            y: f32,
            current: &mut T,
            choices: &[T],
            name: impl Fn(T) -> &'static str,
        ) {
            c.label(x, y - 15., Align2::LEFT_CENTER, label, 11., LABEL, false);
            let rect = c.rect(x, y - 5., x + 295., y + 21.);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                egui::ComboBox::from_id_salt(id)
                    .width(rect.width())
                    .selected_text(crate::i18n::tr_ui(name(*current)))
                    .show_ui(ui, |ui| {
                        for v in choices {
                            ui.selectable_value(current, *v, crate::i18n::tr_ui(name(*v)));
                        }
                    });
            });
        }
        choice(
            ui,
            c,
            "cst_input_primaries",
            "Input color space",
            20.,
            827.,
            &mut transform.input_primaries,
            &RgbPrimaries::ALL,
            RgbPrimaries::label,
        );
        choice(
            ui,
            c,
            "cst_input_transfer",
            "Input gamma",
            20.,
            884.,
            &mut transform.input_transfer,
            &TransferCurve::ALL,
            TransferCurve::label,
        );
        choice(
            ui,
            c,
            "cst_output_primaries",
            "Output color space",
            375.,
            827.,
            &mut transform.output_primaries,
            &RgbPrimaries::ALL,
            RgbPrimaries::label,
        );
        choice(
            ui,
            c,
            "cst_output_transfer",
            "Output gamma",
            375.,
            884.,
            &mut transform.output_transfer,
            &TransferCurve::ALL,
            TransferCurve::label,
        );
        choice(
            ui,
            c,
            "cst_gamut_mapping",
            "Out-of-gamut mapping",
            20.,
            943.,
            &mut transform.gamut_mapping,
            &GamutMapping::ALL,
            GamutMapping::label,
        );
        c.label(
            375.,
            929.,
            Align2::LEFT_CENTER,
            "Apply in a dedicated serial node",
            12.,
            TEXT,
            true,
        );
        c.label(
            375.,
            950.,
            Align2::LEFT_CENTER,
            "Input / output transforms can use separate nodes.",
            10.5,
            LABEL,
            false,
        );
        c.label(
            20.,
            987.,
            Align2::LEFT_CENTER,
            "No native HDR master or raw-camera decoder is claimed.",
            11.,
            LABEL,
            false,
        );
    }
}
