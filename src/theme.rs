//! The app chrome follows Apple's Human Interface Guidelines for size and
//! spacing (13 pt text, 24 pt controls, 6 pt corner radius, an 8 pt grid) but
//! uses Wordmill's own colours, the ones on wordmill.app: warm paper panels,
//! ink text and a rust accent in light mode, and warm charcoal in dark mode.
//! The page you write on is white in light mode. The manuscript text keeps its
//! own serif fonts. Controls use warm translucent faces and soft edges.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, Vec2,
    epaint::Shadow,
    style::{Selection, WidgetVisuals, Widgets},
};
use std::path::Path;

const RADIUS: u8 = 6;

struct Palette {
    /// Window and panel background.
    window: Color32,
    /// Text fields and content surfaces.
    content: Color32,
    /// Control face at rest, hover, pressed.
    control: Color32,
    control_hover: Color32,
    control_active: Color32,
    separator: Color32,
    control_border: Color32,
    /// Button face at rest, hover and pressed.
    button: Color32,
    button_hover: Color32,
    button_active: Color32,
    label: Color32,
    secondary_label: Color32,
    accent: Color32,
    destructive: Color32,
    warning: Color32,
    dark: bool,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Paper, ink and rust, as on wordmill.app.
const LIGHT: Palette = Palette {
    window: rgb(0xF4EEE2),
    content: rgb(0xFFFFFF),
    control: rgb(0xFFFDF8),
    control_hover: rgb(0xF0E8D8),
    control_active: rgb(0xE9DFCB),
    separator: rgb(0xDDD2BE),
    button: rgb(0xFFFDF7),
    button_hover: rgb(0xFFFCF5),
    button_active: rgb(0xECD8C8),
    control_border: rgb(0xD9CDBB),
    label: rgb(0x2B2622),
    secondary_label: rgb(0x6E645A),
    accent: rgb(0xA3462A),
    destructive: rgb(0xC62F22),
    warning: rgb(0xC07A10),
    dark: false,
};

/// Warm charcoal, with the rust accent brightened to read on it.
const DARK: Palette = Palette {
    window: rgb(0x221E1B),
    content: rgb(0x2D2824),
    control: rgb(0x3A342F),
    control_hover: rgb(0x463F39),
    control_active: rgb(0x564D46),
    separator: rgb(0x3D3631),
    button: rgb(0x534941),
    button_hover: rgb(0x5E5147),
    button_active: rgb(0x614537),
    control_border: rgb(0x65564B),
    label: rgb(0xF4EEE2),
    secondary_label: rgb(0xA89D90),
    accent: rgb(0xD9714F),
    destructive: rgb(0xFF6B5A),
    warning: rgb(0xF0A030),
    dark: true,
};

/// `fill` is for checkboxes, sliders and scroll bars; `button` is the face
/// of buttons, menus and pop-up lists.
fn widget(fill: Color32, button: Color32, border: Color32, fg: Color32) -> WidgetVisuals {
    WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: button,
        bg_stroke: Stroke::new(1.0, border),
        corner_radius: CornerRadius::same(12),
        fg_stroke: Stroke::new(1.0, fg),
        expansion: 0.0,
    }
}

/// `opacity` below 1 lets the desktop show through the panels and the page;
/// floating windows and controls stay solid so they read clearly.
fn visuals(p: &Palette, opacity: f32) -> egui::Visuals {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.window.gamma_multiply(opacity);
    v.window_fill = p.window;
    v.extreme_bg_color = p.content.gamma_multiply(opacity);
    v.faint_bg_color = p.separator.gamma_multiply(0.35);
    v.code_bg_color = p.separator.gamma_multiply(0.5);
    v.window_stroke = Stroke::new(1.0, p.separator);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 110 } else { 45 }),
    };
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 130 } else { 55 }),
    };
    v.hyperlink_color = p.accent;
    v.error_fg_color = p.destructive;
    v.warn_fg_color = p.warning;
    v.override_text_color = None;
    v.weak_text_color = Some(p.secondary_label);
    v.selection = Selection {
        // Lighter on paper, so a selected row is a soft terracotta.
        bg_fill: p.accent.gamma_multiply(if p.dark { 0.40 } else { 0.22 }),
        stroke: Stroke::new(1.0, p.accent),
    };
    v.widgets = Widgets {
        noninteractive: WidgetVisuals {
            weak_bg_fill: p.window,
            bg_fill: p.window,
            bg_stroke: Stroke::new(1.0, p.separator),
            corner_radius: CornerRadius::same(RADIUS),
            fg_stroke: Stroke::new(1.0, p.label),
            expansion: 0.0,
        },
        inactive: widget(p.control, p.button.gamma_multiply(0.88), p.control_border, p.label),
        hovered: widget(p.control_hover, p.button_hover, p.control_border, p.label),
        active: widget(p.control_active, p.button_active, p.accent, p.label),
        // Also the title bar of windows, which stays neutral.
        open: widget(p.control_active, p.control_active, p.control_border, p.label),
    };
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.6));
    v
}

fn style(s: &mut egui::Style, terminal: bool) {
    // A console answers at once: nothing slides or fades.
    s.animation_time = if terminal { 0.0 } else { egui::Style::default().animation_time };
    s.spacing.item_spacing = Vec2::new(8.0, 6.0);
    s.spacing.button_padding = Vec2::new(10.0, 4.0);
    s.spacing.interact_size = Vec2::new(40.0, 24.0);
    s.spacing.window_margin = Margin::same(16);
    s.spacing.menu_margin = Margin::same(6);
    s.spacing.indent = 16.0;
    s.text_styles = [
        (TextStyle::Heading, FontId::new(17.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
    ]
    .into();
}

/// Frosted controls with a selected face for switching between related views.
pub fn glass_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let background = ui.painter().add(egui::Shape::Noop);
    let font = TextStyle::Button.resolve(ui.style());
    let text_width = ui.painter().layout_no_wrap(label.to_owned(), font, ui.visuals().text_color()).size().x;
    let response = ui.add(egui::Button::new(label).selected(selected).frame(false)
        .min_size(Vec2::new(text_width + 24.0, 28.0)));
    let visuals = ui.visuals();
    let state = ui.style().interact(&response);
    let accent = visuals.selection.stroke.color;
    let fill = if selected && !response.is_pointer_button_down_on() {
        if visuals.dark_mode { rgb(0x614537) } else { rgb(0xECD8C8) }
    } else {
        state.weak_bg_fill
    };
    let edge = if response.has_focus() { accent } else { state.bg_stroke.color };
    ui.painter().set(background, glass_face(response.rect, fill, edge, visuals.dark_mode));
    response
}

pub fn glass_face(rect: egui::Rect, fill: Color32, edge: Color32, dark: bool) -> egui::Shape {
    let radius = CornerRadius::same(12);
    let highlight = Color32::from_white_alpha(if dark { 35 } else { 200 });
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(rect.translate(Vec2::new(0.0, 1.0)), radius, Color32::from_black_alpha(18)),
        egui::Shape::rect_filled(rect, radius, fill),
        egui::Shape::rect_stroke(rect, radius, Stroke::new(1.0, edge), egui::StrokeKind::Inside),
        egui::Shape::line_segment(
            [egui::pos2(rect.left() + 10.0, rect.top() + 2.0), egui::pos2(rect.right() - 10.0, rect.top() + 2.0)],
            Stroke::new(1.0, highlight),
        ),
    ])
}

/// Install the Apple-style visuals for both appearances, with the window
/// background at `opacity` and, for `terminal`, no animations.
pub fn apply(ctx: &egui::Context, opacity: f32, terminal: bool) {
    for (theme, palette) in [(Theme::Light, &LIGHT), (Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |s| style(s, terminal));
        ctx.set_visuals_of(theme, visuals(palette, opacity));
    }
}

/// The page behind the text in the terminal editor: near-black in dark mode,
/// white in light mode, at the window's opacity.
pub fn terminal_page(v: &egui::Visuals) -> Color32 {
    let opacity = v.extreme_bg_color.a() as f32 / 255.0;
    if v.dark_mode { rgb(0x141210).gamma_multiply(opacity) } else { v.extreme_bg_color }
}

/// Put the macOS system UI font (SF) first in the proportional family when it
/// exists on this machine; otherwise egui's bundled font is used.
pub fn add_system_ui_font(fonts: &mut egui::FontDefinitions) {
    const SF: &str = "/System/Library/Fonts/SFNS.ttf";
    if !Path::new(SF).exists() {
        return;
    }
    let Ok(bytes) = std::fs::read(SF) else { return };
    fonts
        .font_data
        .insert("system-ui".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
    if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
        list.insert(0, "system-ui".into());
    }
}
