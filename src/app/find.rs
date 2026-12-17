//! Find and replace controls and match navigation.

use crate::search;
use crate::search::Match;
use eframe::egui::{Key, self};
use super::{App, AudioPage, Side, Tab};

impl App {
    /// Show the text editor in the Edit tab.
    pub(super) fn show_text(&mut self) {
        self.tab = Tab::Edit;
        self.side = Side::Text;
        self.front = None;
    }

    pub(super) fn go_audio(&mut self, page: AudioPage) {
        self.tab = Tab::Audio;
        self.side = Side::Text;
        self.audio_page = page;
    }

    pub(super) fn goto_match(&mut self, m: &Match) {
        self.show_text();
        self.selected = Some(m.node);
        self.scroll_request = Some(m.node);
        self.goto = Some((m.node, m.range.start));
    }

    fn step_match(&mut self, matches: &[Match], forward: bool) {
        if matches.is_empty() {
            return;
        }
        let n = matches.len();
        self.find.current = if forward {
            (self.find.current + 1) % n
        } else {
            (self.find.current + n - 1) % n
        };
        let m = matches[self.find.current].clone();
        self.goto_match(&m);
    }

    /// The find bar. Returns true when the query or the book changed, so the
    /// caller's matches are out of date.
    pub(super) fn find_bar(&mut self, ui: &mut egui::Ui, matches: &[Match]) -> bool {
        let query = self.find.query.clone();
        let mut next = false;
        let mut prev = false;
        let mut replace_one = false;
        let mut replace_all = false;
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Find:");
            let r = ui.add(egui::TextEdit::singleline(&mut self.find.query.needle).desired_width(220.0));
            if self.find.focus {
                r.request_focus();
                self.find.focus = false;
            }
            if r.changed() {
                self.find.current = 0;
                self.find.status.clear();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                if ui.input(|i| i.modifiers.shift) {
                    prev = true;
                } else {
                    next = true;
                }
                r.request_focus();
            }
            prev |= ui.button("◀").on_hover_text("Previous (Shift+Enter)").clicked();
            next |= ui.button("▶").on_hover_text("Next (Enter)").clicked();
            ui.checkbox(&mut self.find.query.case_sensitive, "Match case");
            ui.checkbox(&mut self.find.query.whole_word, "Whole word");
            ui.toggle_value(&mut self.find.replace, "Replace");
            let label = if self.find.query.needle.is_empty() {
                String::new()
            } else if matches.is_empty() {
                "No matches".into()
            } else {
                format!("{} of {}", self.find.current.min(matches.len() - 1) + 1, matches.len())
            };
            ui.weak(label);
            if ui.button("✕").clicked() {
                close = true;
            }
        });
        if self.find.replace {
            ui.horizontal_wrapped(|ui| {
                ui.label("With:");
                ui.add(egui::TextEdit::singleline(&mut self.find.with).desired_width(220.0));
                replace_one = ui.button("Replace").clicked();
                replace_all = ui.button("Replace all").clicked();
                ui.weak(&self.find.status);
            });
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }

        if close {
            self.find.open = false;
        }
        if next {
            self.step_match(matches, true);
        }
        if prev {
            self.step_match(matches, false);
        }
        if replace_one && !matches.is_empty() {
            let i = self.find.current.min(matches.len() - 1);
            let id = matches[i].node;
            if let Some(node) = self.book.find(id)
                && node.body.get(matches[i].range.clone()) != Some(self.find.with.as_str())
            {
                crate::editor::history::record(&self.ctx, id, node.body.clone());
            }
            search::replace_one(&mut self.book, &matches[i], &self.find.with);
            self.dirty = true;
            self.find.status = "Replaced 1".into();
            // Matches shift after replacement; stay on the same index.
            let new = search::find_all(&self.book, &self.find.query);
            if !new.is_empty() {
                self.find.current = i.min(new.len() - 1);
                let m = new[self.find.current].clone();
                self.goto_match(&m);
            }
        }
        if replace_all && !matches.is_empty() {
            let n = search::replace_all(&mut self.book, &self.find.query, &self.find.with, |id, text| {
                crate::editor::history::record(&self.ctx, id, text);
            });
            self.dirty = true;
            self.find.status = format!("Replaced {n}");
            self.find.current = 0;
        }
        replace_one || replace_all || self.find.query != query
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_all_is_reachable_with_both_edit_columns_open() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        app.book.roots[0].body = "The harbour opened into another harbour.".into();
        app.find.open = true;
        app.find.focus = true;
        app.find.replace = true;
        app.find.query.needle = "harbour".into();
        app.find.with = "harbor".into();

        let frame = |app: &mut App, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 760.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                app.workspace_navigation(ui);
                app.edit_tab(ui, None);
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap()
        };
        let _ = frame(&mut app, vec![]);
        let update = frame(&mut app, vec![]);
        let bounds = update.nodes.iter().find_map(|(_, node)| {
            (node.label() == Some("Replace all")).then(|| node.bounds()).flatten()
        }).expect("Replace all fits in the editor with both columns open");
        let pos = egui::pos2(((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(&mut app, vec![egui::Event::PointerMoved(pos), click(true)]);
        let _ = frame(&mut app, vec![click(false)]);
        assert_eq!(app.book.roots[0].body, "The harbor opened into another harbor.");
        assert_eq!(app.find.status, "Replaced 2");
    }
}
