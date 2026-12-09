//! An optional introduction and links to the matching online guides.

use super::*;

pub(super) const HOW_TO: &str = "https://wordmill.app/how-to";

const STEPS: [(&str, &str, &str); 4] = [
    ("Outline", "Add parts, chapters, and scenes from Text → Edit. Drag sections in the outline to change their order.", "writing"),
    ("Editor", "Select a section to write. Use the formatting column to style the manuscript and the synopsis to describe what happens in the section.", "writing"),
    ("Format", "Choose Text → Format to preview the ebook and set book-wide typography. Double-click a page to return to its section.", "formatting"),
    ("Export", "Use File to export an ebook, PDF, standard manuscript, Markdown, or plain text.", "import-export"),
];

pub(super) fn tip(ui: &mut egui::Ui, enabled: bool, topic: &str, text: &str) {
    if enabled {
        ui.menu_button("?", |ui| {
            ui.set_max_width(280.0);
            ui.label(text);
            ui.hyperlink_to("Learn more", format!("{HOW_TO}/{topic}"));
        }).response.on_hover_text("How this works");
    }
}

impl App {
    #[cfg(not(target_os = "macos"))]
    pub(super) fn help_menu(&mut self, ui: &mut egui::Ui) {
        if ui.button("How-to Guides…").clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(HOW_TO));
            ui.close();
        }
        if ui.button("Getting Started…").clicked() {
            self.walkthrough_step = Some(0);
            ui.close();
        }
        if ui.button("Report a Problem…").clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(reporting::report_url()));
            ui.close();
        }
    }

    pub(super) fn walkthrough_ui(&mut self, ctx: &egui::Context) {
        let Some(step) = self.walkthrough_step else { return };
        let (heading, description, topic) = STEPS[step];
        let modal = egui::Modal::new(egui::Id::unique("wordmill_walkthrough")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(format!("Getting started · {}", heading));
            ui.weak(format!("{} of {}", step + 1, STEPS.len()));
            ui.label(description);
            ui.hyperlink_to("Read the guide", format!("{HOW_TO}/{topic}"));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Skip").clicked() {
                    self.finish_walkthrough();
                }
                if ui.add_enabled(step > 0, egui::Button::new("Back")).clicked() {
                    self.walkthrough_step = Some(step - 1);
                }
                let last = step + 1 == STEPS.len();
                if ui.button(if last { "Done" } else { "Next" }).clicked() {
                    if last {
                        self.finish_walkthrough();
                    } else {
                        self.walkthrough_step = Some(step + 1);
                    }
                }
            });
        });
        if modal.should_close() {
            self.finish_walkthrough();
        }
    }

    fn finish_walkthrough(&mut self) {
        self.walkthrough_step = None;
        self.walkthrough_seen = true;
    }
}
