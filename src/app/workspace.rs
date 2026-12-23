//! Shared navigation and column controls for the Wordmill workspace.

use super::{App, Side, Tab, shade};
use crate::icons::{self, Icon};
use eframe::egui::{self, FontId, Sense, Stroke, vec2};

const RAIL_TOOLTIP_SECS: f64 = 3.0;

impl App {
    pub(super) fn workspace_navigation(&mut self, ui: &mut egui::Ui) {
        let chrome = Self::workspace_tone(ui, 0xFCF8EF, 0.04);
        egui::Panel::top("workspace_title").exact_size(50.0)
            .frame(egui::Frame::NONE.fill(chrome).inner_margin(egui::Margin::symmetric(18, 0)))
            .show(ui, |ui| {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 49.0), Sense::hover());
                let view = if self.side == Side::Text {
                    match self.tab { Tab::Edit => "Text · Edit", Tab::Format => "Text · Format", Tab::Audio => "Text · Audio" }
                } else { self.side.label() };
                Self::workspace_title(ui, row, &self.book.title, view);
                self.workspace_actions(ui, row);
            });
        let panel = Self::workspace_tone(ui, 0xF0E8D8, 0.025);
        egui::Panel::left("rail").resizable(false).exact_size(97.0)
            .frame(egui::Frame::NONE.fill(panel).inner_margin(egui::Margin::symmetric(0, 19)))
            .show(ui, |ui| self.rail_ui(ui));
        egui::Panel::top("tabs").exact_size(34.0)
            .frame(egui::Frame::NONE.fill(ui.visuals().panel_fill).inner_margin(egui::Margin::symmetric(15, 0)))
            .show(ui, |ui| self.tab_strip(ui));
    }

    pub(super) fn workspace_tone(ui: &egui::Ui, light: u32, dark_shade: f32) -> egui::Color32 {
        if ui.visuals().dark_mode {
            shade(ui.visuals(), dark_shade)
        } else {
            egui::Color32::from_rgb((light >> 16) as u8, (light >> 8) as u8, light as u8)
        }
    }

    pub(super) fn workspace_column(ui: &egui::Ui) -> egui::Frame {
        egui::Frame::NONE.fill(Self::workspace_tone(ui, 0xF0E8D8, 0.025))
            .inner_margin(egui::Margin::symmetric(15, 8))
    }

    pub(super) fn story_sidebar(&mut self, ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut Self, &mut egui::Ui)) {
        let view = self.side;
        let mut open = self.story_columns[view as usize];
        if open {
            egui::Panel::left(("story_sidebar", view)).default_size(212.0).min_size(200.0)
                .frame(Self::workspace_column(ui)).show(ui, |ui| {
                    open = !Self::format_panel_header(ui, title, "‹", &format!("Hide {title}"));
                    ui.separator();
                    content(self, ui);
                });
        } else {
            open = Self::collapsed_column(ui, egui::Panel::left(("story_sidebar_closed", view)), "›", &format!("Show {title}"));
        }
        self.story_columns[view as usize] = open;
    }

    pub(super) fn story_heading(ui: &mut egui::Ui, title: &str) {
        ui.label(egui::RichText::new(title).size(22.0).strong());
    }

    pub(super) fn story_sheet(ui: &egui::Ui) -> egui::Frame {
        egui::Frame::NONE.fill(ui.visuals().extreme_bg_color).corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(20, 16))
    }

    pub(super) fn workspace_title(ui: &egui::Ui, row: egui::Rect, title: &str, view: &str) {
        let (available, _) = row.split_left_right_at_fraction(0.33);
        let painter = ui.painter().with_clip_rect(available);
        painter.text(available.left_center(), egui::Align2::LEFT_CENTER, title, FontId::proportional(15.0), ui.visuals().strong_text_color());
        ui.painter().text(row.center(), egui::Align2::CENTER_CENTER, view, FontId::proportional(13.0), ui.visuals().weak_text_color());
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 33.0), Sense::hover());
        if self.cloud.offer() && (self.side != Side::Text || row.width() > 407.) {
            let rect = egui::Rect::from_min_size(egui::pos2(row.right()-204., row.top()+3.), vec2(204.,27.));
            if ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| crate::cloud::explore(ui)).inner.clicked() {
                self.open_settings(crate::settings::Topic::Cloud);
            }
        }
        if self.side != Side::Text {
            return;
        }
        let strip = egui::Rect::from_min_size(row.left_top() + vec2(0.0, 4.0), vec2(187.0, 25.0));
        let glass = Self::workspace_tone(ui, 0xFCF8EF, 0.06);
        let active = Self::workspace_tone(ui, 0xFFFFFF, 0.12);
        let line = ui.visuals().widgets.noninteractive.bg_stroke;
        ui.painter().rect(strip, 9.0, glass, line, egui::StrokeKind::Inside);
        let mut x = strip.left();
        for (tab, label, width) in [(Tab::Edit, "Edit", 58.0), (Tab::Format, "Format", 67.0), (Tab::Audio, "Audio", 62.0)] {
            let rect = egui::Rect::from_min_size(egui::pos2(x, strip.top()), vec2(width, strip.height()));
            let response = ui.interact(rect, ui.scope_id().with(("tab", label)), Sense::click());
            if response.clicked() {
                self.tab = tab;
            }
            let on = self.tab == tab;
            let accent = ui.visuals().selection.stroke.color;
            if on || response.hovered() {
                ui.painter().rect_filled(rect.shrink(2.0), 7.0, active);
            }
            if on {
                ui.painter().hline(rect.left() + 12.0..=rect.right() - 12.0, rect.bottom() - 3.0, Stroke::new(1.0, accent));
            }
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, FontId::proportional(12.0),
                if on { accent } else { ui.visuals().weak_text_color() });
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, label));
            x += width;
        }
    }

    fn workspace_actions(&mut self, ui: &mut egui::Ui, row: egui::Rect) {
        let right = row.right();
        if self.can_focus() {
            let rect = egui::Rect::from_min_max(egui::pos2(right - 84.0, row.center().y - 14.0), egui::pos2(right, row.center().y + 14.0));
            if ui.put(rect, egui::Button::new("Focus View").corner_radius(14.0))
                .on_hover_text("Enter Focus View (Cmd/Ctrl+Shift+F)").clicked()
            {
                self.toggle_focus(ui.ctx());
            }
        }
    }

    /// A collapsed column keeps its own chevron and an accessible action.
    pub(super) fn collapsed_column(ui: &mut egui::Ui, panel: egui::Panel, arrow: &str, action: &str) -> bool {
        let fill = Self::workspace_tone(ui, 0xF0E8D8, 0.035);
        panel.resizable(false)
            .exact_size(40.0)
            .frame(egui::Frame::NONE.fill(fill).inner_margin(4.0))
            .show(ui, |ui| {
                Self::column_button(ui, arrow, action).clicked()
            }).inner
    }

    pub(super) fn column_button(ui: &mut egui::Ui, arrow: &str, action: &str) -> egui::Response {
        let response = ui.add(egui::Button::new(arrow).corner_radius(14.0).min_size(vec2(30.0, 27.0)));
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, action));
        response.on_hover_text(action)
    }

    fn rail_ui(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        let mut hovered = None;
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 17.0;
            for side in Side::ALL {
                let (rect, resp) = ui.allocate_exact_size(vec2(46.0, 44.0), Sense::click());
                let v = ui.visuals();
                let on = self.side == side;
                let accent = v.selection.stroke.color;
                if on {
                    ui.painter().rect_filled(rect, 10.0, Self::workspace_tone(ui, 0xECD8C8, 0.1));
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 7.0, v.widgets.hovered.bg_fill);
                }
                let color = if on { accent } else { v.text_color() };
                let icon = match side {
                    Side::Text => Icon::Text,
                    Side::Characters => Icon::Characters,
                    Side::World => Icon::Background,
                    Side::Timeline => Icon::Timeline,
                    Side::Cards => Icon::Cards,
                    Side::Plot => Icon::Plotline,
                    Side::History => Icon::History,
                };
                icons::paint(ui.painter(), rect.shrink(14.0), icon, color);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, side.label()));
                if resp.clicked() {
                    self.side = side;
                }
                if resp.hovered() {
                    hovered = Some(side);
                    match self.rail_hover {
                        Some((s, since)) if s == side => {
                            let waited = now - since;
                            if waited >= RAIL_TOOLTIP_SECS {
                                resp.show_tooltip_text(side.label());
                            } else {
                                ui.ctx().request_repaint_after_secs((RAIL_TOOLTIP_SECS - waited) as f32);
                            }
                        }
                        _ => {
                            self.rail_hover = Some((side, now));
                            ui.ctx().request_repaint_after_secs(RAIL_TOOLTIP_SECS as f32);
                        }
                    }
                }
            }
        });
        if hovered.is_none() {
            self.rail_hover = None;
        }
    }

}
