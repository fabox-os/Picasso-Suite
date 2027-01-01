//! The look of the floating tool windows and of the control strips inside pages: small type,
//! low fields, thin sliders with round handles and a flat dark frame, like the pages' own palettes.

use egui::{vec2, Color32, Context, CornerRadius, Frame, Margin, RichText, Stroke, TextStyle, Ui};

use crate::theme::{self, regular, semibold};

const FIELD: Color32 = Color32::from_rgb(22, 22, 25);
const BUTTON: Color32 = Color32::from_rgb(45, 44, 50);
const EDGE: Color32 = Color32::from_rgb(14, 14, 17);
/// The menu bar and the top toolbar: a window never opens or is dragged over them.
const CHROME_TOP: f32 = 78.0;

/// Gives the widgets added to `ui` from here on the compact look.
pub(crate) fn compact(ui: &mut Ui) {
    let style = ui.style_mut();
    style.text_styles.insert(TextStyle::Small, regular(11.5));
    style.text_styles.insert(TextStyle::Body, regular(13.0));
    style.text_styles.insert(TextStyle::Button, regular(13.0));
    style.text_styles.insert(TextStyle::Heading, semibold(14.0));
    style.text_styles.insert(TextStyle::Monospace, egui::FontId::monospace(12.0));
    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 6.0);
    s.button_padding = vec2(10.0, 2.0);
    s.interact_size.y = 22.0;
    s.slider_width = 150.0;
    s.slider_rail_height = 3.0;
    s.icon_width = 14.0;
    s.icon_width_inner = 8.0;
    let v = &mut style.visuals;
    v.extreme_bg_color = FIELD;
    v.text_edit_bg_color = Some(FIELD);
    v.handle_shape = egui::style::HandleShape::Circle;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(4);
        w.bg_stroke = Stroke::new(1.0, EDGE);
        w.expansion = 0.0;
    }
    v.widgets.inactive.weak_bg_fill = BUTTON;
    v.widgets.inactive.bg_fill = Color32::from_rgb(74, 73, 81);
}

/// A floating tool window: flat dark frame, small centred title, opened below the toolbars.
pub(crate) fn window(ctx: &Context, title: &str) -> egui::Window<'static> {
    let screen = ctx.content_rect();
    let mut below = screen;
    below.min.y = (screen.min.y + CHROME_TOP).min(screen.max.y);
    egui::Window::new(RichText::new(title).font(semibold(13.0)).color(theme::TEXT))
        .frame(
            Frame::new()
                .fill(theme::PANEL)
                .stroke(Stroke::new(1.0, theme::WINDOW_BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(12))
                .shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(140) }),
        )
        // The title strip is slimmer than the window's margin would make it.
        .title_frame(
            Frame::new()
                .fill(theme::MENU_BG)
                .corner_radius(CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 })
                .inner_margin(Margin::symmetric(8, 1)),
        )
        .collapsible(false)
        .pivot(egui::Align2::CENTER_TOP)
        .default_pos(egui::pos2(screen.center().x, below.min.y + 16.0))
        .constrain_to(below)
}

/// A section's name inside a window.
pub(crate) fn section(ui: &mut Ui, text: &'static str) {
    ui.add_space(2.0);
    ui.label(RichText::new(tr(text)).font(semibold(13.0)));
}

/// A label of these windows and strips in the language in use, translated before layout so the
/// control is sized for the translation. Long Arabic text is left to the painting pass, which
/// orders its wrapped lines.
pub(crate) fn tr(text: &'static str) -> &'static str {
    if crate::i18n::current() == crate::i18n::Language::Arabic && text.len() > 40 {
        text
    } else {
        crate::i18n::tr_ui(text)
    }
}
