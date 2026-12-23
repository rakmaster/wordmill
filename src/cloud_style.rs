//! Visual hierarchy shared by the Cloud settings, recovery and enrollment flows.
use eframe::egui::{self, Color32, RichText, Ui, vec2};

pub fn accent(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(255, 176, 135)
    } else {
        Color32::from_rgb(148, 59, 28)
    }
}
pub fn title(text: &str) -> RichText {
    RichText::new(text).font(egui::FontId::new(
        26.,
        egui::FontFamily::Name(crate::editor::SERIF_BOLD.into()),
    ))
}
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(6.);
    ui.label(RichText::new(text).size(17.).strong());
}
pub fn card<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let dark = ui.visuals().dark_mode;
    let fill = if dark {
        ui.visuals().extreme_bg_color
    } else {
        Color32::from_rgb(255, 252, 246)
    };
    egui::Frame::new()
        .inner_margin(12.)
        .corner_radius(12.)
        .fill(fill)
        .stroke(egui::Stroke::new(
            1.,
            ui.visuals().widgets.noninteractive.bg_stroke.color,
        ))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(10., 6.);
            contents(ui)
        })
        .inner
}
pub fn pill(ui: &mut Ui, text: &str, primary: bool) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let bg = if primary {
        Color32::from_rgb(148, 59, 28)
    } else if dark {
        Color32::from_rgb(73, 53, 44)
    } else {
        Color32::from_rgb(241, 229, 211)
    };
    let color = if primary { Color32::WHITE } else { accent(ui) };
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(16., 7.);
        ui.add(
            egui::Button::new(RichText::new(text).size(14.).strong().color(color))
                .fill(bg)
                .stroke(egui::Stroke::NONE)
                .corner_radius(18.)
                .min_size(vec2(0., 34.)),
        )
    })
    .inner
}
pub fn status(ui: &mut Ui, on: bool, text: &str) {
    let color = if !on {
        ui.visuals().weak_text_color()
    } else if ui.visuals().dark_mode {
        Color32::from_rgb(121, 223, 178)
    } else {
        Color32::from_rgb(17, 107, 80)
    };
    ui.label(RichText::new(format!("●  {text}")).color(color).strong());
}
pub fn link(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).strong().color(accent(ui))).frame(false))
}
pub fn row(ui: &mut Ui, name: &str, on: bool, desc: &str, action: &str) -> bool {
    let mut clicked = false;
    let wide = ui.available_width() > 530.;
    ui.horizontal_wrapped(|ui| {
        let w = if wide {
            ui.available_width() - 240.
        } else {
            ui.available_width()
        };
        ui.allocate_ui_with_layout(
            vec2(w, 0.),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(name).size(16.).strong());
                    status(ui, on, if on { "On" } else { "Off" });
                });
                ui.label(desc);
            },
        );
        if wide {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clicked = pill(ui, action, !on).clicked()
            });
        } else {
            clicked = pill(ui, action, !on).clicked();
        }
    });
    clicked
}
pub fn date(text: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(text)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%b %-d, %Y · %-I:%M %p")
                .to_string()
        })
        .unwrap_or_else(|_| text.to_owned())
}

pub fn cell(ui: &mut Ui, width: f32, draw: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(width, 22.),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(width);
            draw(ui);
        },
    );
}
