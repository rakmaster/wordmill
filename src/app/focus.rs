//! Focus View keeps the current section front and center, with optional side columns.

use super::*;

/// How long the "how to leave" hint stays on screen after entering.
const HINT_SECONDS: f64 = 4.0;

pub(super) struct Focus {
    /// The window was already full screen, so leaving focus mode keeps it so.
    was_fullscreen: bool,
    since: f64,
    pub(super) outline: bool,
    pub(super) inspector: bool,
}

impl Focus {
    /// Focus mode in the window as it is, without the hint: screenshots are
    /// taken at a fixed window size.
    pub(super) fn for_screenshot() -> Self {
        Focus { was_fullscreen: true, since: f64::NEG_INFINITY, outline: false, inspector: false }
    }
}

impl App {
    /// Focus mode needs a section of text to show: the Text side of Edit
    /// with a section selected (not the front matter).
    pub(super) fn can_focus(&self) -> bool {
        self.tab == Tab::Edit
            && self.side == Side::Text
            && self.front.is_none()
            && self.selected.is_some_and(|id| self.book.find(id).is_some())
    }

    pub(super) fn toggle_focus(&mut self, ctx: &egui::Context) {
        match self.focus.take() {
            Some(f) => {
                if !f.was_fullscreen {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                }
            }
            None => {
                if !self.can_focus() {
                    self.message = "Select a section in the outline to write in focus mode.".into();
                    return;
                }
                let was_fullscreen = ctx.input(|i| i.viewport().fullscreen).unwrap_or(false);
                if !was_fullscreen {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                }
                self.focus = Some(Focus { was_fullscreen, since: ctx.input(|i| i.time), outline: false, inspector: false });
            }
        }
    }

    pub(super) fn focus_ui(&mut self, ui: &mut egui::Ui, fmt: Option<FormatCmd>) {
        let ctx = ui.ctx().clone();
        // Esc leaves, unless it's closing a menu, ending a rename or
        // dismissing the end-of-sprint celebration first. With vi keys on it
        // takes two, as one Esc too many is easy to type in vi.
        let esc = ctx.input(|i| i.key_pressed(Key::Escape))
            && self.sprint_done.is_none()
            && !egui::Popup::is_any_open(&ctx)
            && (!self.vi_on || self.esc_twice(&ctx));
        if esc || !self.can_focus() {
            self.toggle_focus(&ctx);
            return;
        }
        let chrome = Self::workspace_tone(ui, 0xFCF8EF, 0.04);
        let mut exit = false;
        egui::Panel::top("focus_chrome").exact_size(50.0)
            .frame(egui::Frame::NONE.fill(chrome).inner_margin(egui::Margin::symmetric(18, 0)))
            .show(ui, |ui| {
                let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 49.0), egui::Sense::hover());
                Self::workspace_title(ui, row, &self.book.title, "Focus View");
                let action = egui::Rect::from_center_size(
                    egui::pos2(row.right() - 59.0, row.center().y), egui::vec2(118.0, 28.0));
                exit = ui.put(action, egui::Button::new("Exit Focus View").corner_radius(14.0)).clicked();
            });
        if exit {
            self.toggle_focus(&ctx);
            return;
        }
        self.manuscript_outline(ui, true);
        let (command, on_inspector) = self.writing_inspector(ui, true);
        let surrender = self.keep_formatting_focus(ui, on_inspector);
        let fmt = self.fmt_focus.zip(command.or(fmt));
        let fill = ui.visuals().panel_fill;
        // The section's title and synopsis stay pinned at the top, a reminder
        // of what the section is for, while the text scrolls beneath them.
        let (title, synopsis) = self
            .selected
            .and_then(|id| self.book.find(id))
            .map(|n| (n.title.trim().to_string(), n.synopsis.trim().to_string()))
            .unwrap_or_default();
        // As wide as the text below it, including the terminal's 80 columns.
        let column = if self.terminal { editor::terminal_page_width(self.font_size) } else { 552.0 };
        let page = if self.terminal { crate::theme::terminal_page(ui.visuals()) } else { ui.visuals().extreme_bg_color };
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(fill)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(39.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(column);
                let side = editor::PAGE_MARGIN;
                egui::Frame::NONE.fill(page)
                    .corner_radius(egui::CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 })
                    .inner_margin(egui::Margin { left: side, right: side, top: 30, bottom: 12 })
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.vertical(|ui| {
                            let bold = FontFamily::Name(editor::SERIF_BOLD.into());
                            let name = if title.is_empty() { "Untitled" } else { title.as_str() };
                            ui.label(egui::RichText::new(name).font(FontId::new(22.0, bold)));
                            if !synopsis.is_empty() {
                                ui.add_space(5.0);
                                ui.label(egui::RichText::new(&synopsis).italics().color(ui.visuals().weak_text_color()));
                            }
                            ui.add_space(10.0);
                            ui.separator();
                        });
                    });
            });
            self.document_ui(ui, &[], fmt, true);
        });

        if let Some(surrender) = surrender {
            ctx.options_mut(|options| options.input_options.surrender_focus_on = surrender);
        }
        self.sprint_corner(ui);
        self.vi_corner(ui);
        let Some(f) = &self.focus else { return };
        let shown = ctx.input(|i| i.time) - f.since;
        if shown < HINT_SECONDS {
            let fade = (1.0 - (shown / HINT_SECONDS).powi(3)) as f32;
            let rect = ctx.content_rect();
            let color = ui.visuals().weak_text_color().gamma_multiply(fade);
            ui.painter().text(
                egui::pos2(rect.center().x, rect.top() + 65.0),
                Align2::CENTER_CENTER,
                if self.vi_on { "Esc twice or ⇧⌘F leaves focus mode" } else { "Esc or ⇧⌘F leaves focus mode" },
                FontId::proportional(13.0),
                color,
            );
            ctx.request_repaint();
        }
    }

    /// vi's mode and pending keys, faint in the bottom-left corner, as there
    /// is no status bar in focus mode, or the reminder after one Esc.
    fn vi_corner(&self, ui: &egui::Ui) {
        if !self.vi_on {
            return;
        }
        let status = if self.esc_pending(ui.ctx()) { "Esc again to leave".to_string() } else { self.vi.status() };
        if status.is_empty() {
            return;
        }
        let rect = ui.ctx().content_rect();
        ui.painter().text(
            rect.left_bottom() + egui::vec2(20.0, -14.0),
            egui::Align2::LEFT_BOTTOM,
            status,
            egui::FontId::monospace(12.0),
            ui.visuals().weak_text_color(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_columns_can_open_independently_and_reset_on_reentry() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        app.focus = Some(Focus::for_screenshot());
        let frame = |app: &mut App, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.focus_ui(ui, None));
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap().nodes.into_iter()
                .filter_map(|(_, node)| Some((node.label()?.to_owned(), node.bounds()?)))
                .collect::<Vec<_>>()
        };
        let _ = frame(&mut app, vec![]);
        let click = |app: &mut App, label| {
            let widgets = frame(app, vec![]);
            let (_, bounds) = widgets.iter().find(|(name, _)| name == label).unwrap();
            let point = egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32);
            let button = |pressed| egui::Event::PointerButton {
                pos: point, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            };
            let _ = frame(app, vec![egui::Event::PointerMoved(point), button(true)]);
            let _ = frame(app, vec![button(false)]);
        };
        click(&mut app, "Show outline");
        let focus = app.focus.as_ref().unwrap();
        assert!(focus.outline && !focus.inspector);
        click(&mut app, "Show formatting controls");
        let focus = app.focus.as_ref().unwrap();
        assert!(focus.outline && focus.inspector);
        app.toggle_focus(&ctx);
        app.toggle_focus(&ctx);
        let focus = app.focus.as_ref().unwrap();
        assert!(!focus.outline && !focus.inspector);
        assert!(app.edit_outline && app.edit_inspector);
    }
}
