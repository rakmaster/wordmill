//! Spelling and unsaved-changes dialogs.

use crate::model::NodeId;
use crate::search::Match;
use eframe::egui::{Align2, Color32, self, vec2};
use super::App;

impl App {
    pub(super) fn replace_spelling(&mut self, id: NodeId, range: std::ops::Range<usize>, replacement: &str) {
        let Some(node) = self.book.find_mut(id) else { return };
        crate::editor::history::record(&self.ctx, id, node.body.clone());
        node.body.replace_range(range.clone(), replacement);
        self.dirty = true;
        self.show_text();
        self.selected = Some(id);
        self.last_focus = Some(id);
        self.scroll_request = Some(id);
        self.goto = Some((id, range.start));
        self.ctx.memory_mut(|m| m.request_focus(crate::editor::body_id(id)));
    }

    pub(super) fn spelling_window(&mut self, ctx: &egui::Context) {
        let mut open = self.spell_open;
        let mut first: Option<(NodeId, std::ops::Range<usize>, String)> = None;
        for (id, _, _) in self.book.flatten() {
            if let Some(n) = self.book.find(id)
                && let Some(r) = self.spell.misspellings(&n.body).into_iter().next() {
                    first = Some((id, r.clone(), n.body[r].to_string()));
                    break;
                }
        }
        if self.spell_suggestions.as_ref().map(|s| &s.0) != first.as_ref().map(|f| &f.2) {
            self.spell_suggestions = first.as_ref().map(|f| (f.2.clone(), self.spell.suggest(&f.2)));
        }
        let mut replace_with: Option<String> = None;
        let mut ignore = false;
        let mut add = false;
        let mut show = false;
        egui::Window::new("Spelling").open(&mut open).collapsible(false).show(ctx, |ui| {
            match &first {
                None => {
                    ui.label("No spelling errors found.");
                }
                Some((id, range, word)) => {
                    let ctx_text = self
                        .book
                        .find(*id)
                        .map(|n| {
                            let a = n.body[..range.start].char_indices().rev().nth(30).map_or(0, |c| c.0);
                            let b = n.body[range.end..]
                                .char_indices()
                                .nth(30)
                                .map_or(n.body.len(), |c| range.end + c.0);
                            n.body[a..b].replace('\n', " ")
                        })
                        .unwrap_or_default();
                    ui.label(egui::RichText::new(word).strong().color(Color32::from_rgb(220, 50, 50)));
                    ui.weak(format!("…{ctx_text}…"));
                    ui.separator();
                    if let Some((_, sugg)) = &self.spell_suggestions {
                        if sugg.is_empty() {
                            ui.weak("No suggestions");
                        }
                        ui.horizontal_wrapped(|ui| {
                            for s in sugg {
                                if ui.button(s).clicked() {
                                    replace_with = Some(s.clone());
                                }
                            }
                        });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ignore = ui.button("Ignore (session)").clicked();
                        add = ui.button("Add to dictionary").clicked();
                        show = ui.button("Show in text").clicked();
                    });
                }
            }
        });
        self.spell_open = open;
        if let Some((id, range, word)) = first {
            if let Some(w) = replace_with {
                self.replace_spelling(id, range.clone(), &w);
            }
            if ignore {
                self.spell.add_word(&word);
            }
            if add {
                self.spell.add_word(&word);
                self.book.custom_words.push(word.clone());
                self.dirty = true;
            }
            if show {
                self.goto_match(&Match { node: id, range });
            }
        }
    }

    pub(super) fn confirm_window(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending.clone() else { return };
        let mut choice: Option<u8> = None;
        egui::Window::new("Unsaved changes")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label("Save changes to the current novel first?");
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        choice = Some(0);
                    }
                    if ui.button("Don't save").clicked() {
                        choice = Some(1);
                    }
                    if ui.button("Cancel").clicked() {
                        choice = Some(2);
                    }
                });
            });
        match choice {
            Some(0) => {
                if self.save(false) {
                    self.pending = None;
                    self.perform(ctx, action);
                }
            }
            Some(1) => {
                self.pending = None;
                self.perform(ctx, action);
            }
            Some(_) => self.pending = None,
            None => {}
        }
    }
}
