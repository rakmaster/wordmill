//! Character and background panels, portraits, and tracked names.

use crate::{editor, format, search};
use crate::editor::FormatCmd;
use crate::model::{Book, NodeId};
use eframe::egui::{Align2, FontId, Sense, Stroke, self, vec2};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use super::{App, bible, connections, questionnaire, secrets};

impl App {
    /// (id, searchable names) for every character and world entry.
    fn tracked_terms(&self) -> Vec<(NodeId, Vec<String>)> {
        self.book
            .characters
            .iter()
            .map(|c| (c.id, c.terms()))
            .chain(self.book.world.iter().map(|e| (e.id, e.terms())))
            .collect()
    }

    pub(super) fn sync_spell_names(&mut self) {
        let mut terms = Vec::new();
        for (_, names) in self.tracked_terms() {
            for t in names {
                for r in crate::spell::words(&t) {
                    terms.push(t[r].to_string());
                }
            }
        }
        terms.sort();
        terms.dedup();
        if terms != self.spell_terms {
            self.spell.set_extra(terms.clone());
            self.grammar.set_names(terms.clone());
            self.spell_terms = terms;
        }
    }

    pub(super) fn refresh_mentions(&mut self) {
        let mut h = DefaultHasher::new();
        for (id, _, _) in self.book.flatten() {
            if let Some(n) = self.book.find(id) {
                n.body.hash(&mut h);
            }
        }
        let tracked = self.tracked_terms();
        tracked.hash(&mut h);
        let sig = h.finish();
        if self.mention_cache.as_ref().is_some_and(|(s, _)| *s == sig) {
            return;
        }
        let map = tracked
            .iter()
            .map(|(id, terms)| (*id, search::mentions(&self.book, terms)))
            .collect();
        self.mention_cache = Some((sig, map));
    }

    pub(super) fn clean_manuscript_spacing(&mut self) {
        let before = self.book.clone();
        let mut changed = 0;
        for (id, _, _) in self.book.flatten() {
            if let Some(n) = self.book.find_mut(id) {
                let cleaned = format::clean_manuscript(&n.body);
                if cleaned != n.body {
                    n.body = cleaned;
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            self.manuscript_undo(before);
            self.dirty = true;
            self.message = format!("Cleaned spacing in {changed} sections");
        } else {
            self.message = "Spacing already clean".into();
        }
    }

    fn set_portrait(&mut self, id: NodeId, bytes: &[u8]) {
        match crate::portrait::encode(bytes) {
            Ok(b64) => {
                self.snapshot();
                if let Some(c) = self.book.find_character_mut(id) {
                    c.image = Some(b64);
                    self.dirty = true;
                    self.message = "Portrait updated".into();
                }
            }
            Err(e) => self.message = e,
        }
    }

    fn portrait_texture(&mut self, ctx: &egui::Context, id: NodeId) -> Option<egui::TextureHandle> {
        let Some(b64) = self.book.characters.iter().find(|c| c.id == id).and_then(|c| c.image.as_ref()) else {
            self.portraits.remove(&id);
            return None;
        };
        let mut h = DefaultHasher::new();
        b64.hash(&mut h);
        let sig = h.finish();
        if let Some((s, tex)) = self.portraits.get(&id)
            && *s == sig {
                return Some(tex.clone());
            }
        let img = crate::portrait::decode(b64)?;
        let tex = ctx.load_texture(format!("portrait-{id}"), img, egui::TextureOptions::LINEAR);
        self.portraits.insert(id, (sig, tex.clone()));
        Some(tex)
    }

    pub(super) fn world_list_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Novel type:");
            let before = self.book.genre.clone();
            egui::ComboBox::from_id_salt("genre")
                .selected_text(self.book.genre.as_str())
                .show_ui(ui, |ui| {
                    for g in crate::templates::GENRES {
                        ui.selectable_value(&mut self.book.genre, g.name.to_string(), g.name);
                    }
                });
            if self.book.genre != before {
                self.dirty = true;
            }
        });
        if ui
            .button("Add starter categories")
            .on_hover_text("Adds an empty entry for each suggested category of this novel type")
            .clicked()
        {
            self.snapshot();
            let n = self.book.add_starter_entries();
            self.message = format!("Added {n} starter entries");
            self.dirty |= n > 0;
            if self.selected_world.is_none() {
                self.selected_world = self.book.world.first().map(|e| e.id);
            }
        }
        if ui.button("+ Entry").on_hover_text("Add an entry in the selected category").clicked() {
            let cat = self
                .selected_world
                .and_then(|id| self.book.world.iter().find(|e| e.id == id))
                .map(|e| e.category.clone())
                .unwrap_or_else(|| "General".into());
            self.snapshot();
            self.selected_world = Some(self.book.add_world_entry(&cat, "New entry"));
            self.bible_map = false;
            self.dirty = true;
        }
        ui.separator();
        if ui
            .selectable_label(self.bible_map, "\u{25a6}  Appearances map")
            .on_hover_text("Where each one appears across the book, section by section")
            .clicked()
        {
            self.bible_map = true;
        }
        if ui
            .button("Check story\u{2026}")
            .on_hover_text("Find names spelled differently and text that disagrees with your facts")
            .clicked()
        {
            self.checks_open = true;
        }
        let counts: HashMap<NodeId, usize> = self
            .mention_cache
            .as_ref()
            .map(|(_, m)| m.iter().map(|(k, v)| (*k, v.len())).collect())
            .unwrap_or_default();
        let mut cats: Vec<String> = Vec::new();
        for e in &self.book.world {
            if !cats.contains(&e.category) {
                cats.push(e.category.clone());
            }
        }
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for cat in &cats {
                let title = if cat.trim().is_empty() { "(no category)" } else { cat.as_str() };
                egui::CollapsingHeader::new(title).id_salt(("world-cat", cat)).default_open(true).show(ui, |ui| {
                    for e in self.book.world.iter().filter(|e| &e.category == cat) {
                        let n = counts.get(&e.id).copied().unwrap_or(0);
                        let name = if e.name.trim().is_empty() { "(unnamed)" } else { e.name.as_str() };
                        if ui
                            .selectable_label(!self.bible_map && self.selected_world == Some(e.id), format!("{name}   \u{b7}   {n}"))
                            .clicked()
                        {
                            clicked = Some(e.id);
                        }
                    }
                });
            }
        });
        if clicked.is_some() {
            self.selected_world = clicked;
            self.bible_map = false;
        }
    }

    pub(super) fn world_ui(&mut self, ui: &mut egui::Ui, mut fmt: Option<(egui::Id, FormatCmd)>) {
        if self.bible_map {
            self.appearances_map(ui, bible::MapOf::Background);
            return;
        }
        let valid = self.selected_world.filter(|id| self.book.world.iter().any(|e| e.id == *id));
        let Some(id) = valid.or_else(|| self.book.world.first().map(|e| e.id)) else {
            ui.centered_and_justified(|ui| {
                ui.weak(
                    "No background notes yet. Choose a novel type and add starter categories, \
                     add an entry, or use File \u{2192} Import\u{2026}",
                )
            });
            return;
        };
        self.selected_world = Some(id);

        let matches = self
            .mention_cache
            .as_ref()
            .and_then(|(_, m)| m.get(&id))
            .cloned()
            .unwrap_or_default();
        let apps = bible::appearances(&self.book, &matches, id);
        let section_labels = bible::section_labels(&self.book);

        let mut suggestions: Vec<String> = crate::templates::genre(&self.book.genre)
            .categories
            .iter()
            .map(|(c, _)| c.to_string())
            .collect();
        for e in &self.book.world {
            if !e.category.trim().is_empty() && !suggestions.contains(&e.category) {
                suggestions.push(e.category.clone());
            }
        }

        let mut jump: Option<bible::Jump> = None;
        let mut delete = false;
        let mut find_it: Option<String> = None;
        let (people, places) = bible::cast(&self.book);
        let sections = secrets::section_choices(&self.book);
        let mut conn_action = None;
        let mut secret_action = None;
        let App { book, dirty, fmt_focus, font_size, .. } = self;
        let Book { world, connections, secrets, .. } = book;
        let Some(e) = world.iter_mut().find(|e| e.id == id) else { return };

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(22, 0)).show(ui, |ui| ui.push_id(id, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.add_space(18.0);
                Self::story_heading(ui, if e.name.trim().is_empty() { "(untitled entry)" } else { &e.name });
                ui.add_space(10.0);
                Self::story_sheet(ui).show(ui, |ui| {
                    let mut changed = false;
                    ui.label(egui::RichText::new("Category").weak().small());
                    ui.horizontal(|ui| {
                        let r = ui.add(egui::TextEdit::singleline(&mut e.category).desired_width(ui.available_width() - 90.0));
                        if r.has_focus() {
                            *fmt_focus = None;
                        }
                        changed |= r.changed();
                        ui.menu_button("Pick\u{2026} \u{25be}", |ui| {
                            for s in &suggestions {
                                if ui.button(s).clicked() {
                                    e.category = s.clone();
                                    changed = true;
                                    ui.close();
                                }
                            }
                        });
                    });
                    for (label, text, hint) in [
                        ("Name", &mut e.name, ""),
                        ("Other names (comma-separated; also counted as mentions)", &mut e.aliases, "e.g. regional names, nicknames"),
                    ] {
                        ui.label(egui::RichText::new(label).weak().small());
                        let r = ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY));
                        if r.has_focus() {
                            *fmt_focus = None;
                        }
                        changed |= r.changed();
                    }
                    ui.add_space(4.0);
                    changed |= bible::facts_ui(ui, &mut e.facts);
                    let prompt = crate::templates::hint_for(&e.category).unwrap_or("");
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Description").weak().small());
                    let description_id = egui::Id::unique(("world-description", id));
                    if let Some((_, cmd)) = fmt.take_if(|(target, _)| *target == description_id) {
                        changed |= editor::apply_format(ui, description_id, &mut e.description, cmd);
                    }
                    let description = editor::styled_multiline(
                        ui,
                        description_id,
                        &mut e.description,
                        *font_size,
                        12,
                        prompt,
                    );
                    if description.has_focus() {
                        *fmt_focus = Some(description_id);
                    }
                    changed |= description.changed();

                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Notes").weak().small());
                    let notes = ui.add(
                        egui::TextEdit::multiline(&mut e.notes)
                            .lock_focus(true)
                            .desired_rows(5)
                            .desired_width(f32::INFINITY),
                    );
                    if notes.has_focus() {
                        *fmt_focus = None;
                    }
                    changed |= notes.changed();
                    *dirty |= changed;

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Find in text").clicked() {
                            find_it = Some(e.name.clone());
                        }
                        if ui.button("Delete entry").clicked() {
                            delete = true;
                        }
                    });
                    ui.separator();
                    let (c, a) = connections::connections_ui(ui, id, connections, &people, &places);
                    *dirty |= c;
                    conn_action = a;
                    ui.separator();
                    let (c, a) = secrets::secrets_ui(ui, id, secrets, &people, &places, &sections);
                    *dirty |= c;
                    secret_action = a;
                    ui.separator();
                    jump = bible::appearances_ui(
                        ui,
                        &apps,
                        &section_labels,
                        "Not in the manuscript yet. Add other names if the text uses them, or mark sections it's in from the row above the text.",
                    );
                });
            }));
        });

        if let Some(a) = conn_action {
            self.connection_action(id, a);
        }
        if let Some(a) = secret_action {
            self.secret_action(id, a);
        }
        if let Some(j) = jump {
            self.follow(j);
        }
        if let Some(name) = find_it {
            self.find.query.needle = name;
            self.find.query.case_sensitive = true;
            self.find.query.whole_word = true;
            self.find.current = 0;
            self.find.open = true;
            self.find.focus = true;
            self.show_text();
        }
        if delete {
            self.snapshot();
            self.book.remove_world_entry(id);
            self.selected_world = None;
            self.dirty = true;
        }
    }

    pub(super) fn character_list_ui(&mut self, ui: &mut egui::Ui) {
        if ui.button("+ Character").clicked() {
            self.snapshot();
            let id = self.book.add_character("New character");
            self.selected_char = Some(id);
            self.bible_map = false;
            self.dirty = true;
        }
        ui.separator();
        if ui
            .selectable_label(self.bible_map, "\u{25a6}  Appearances map")
            .on_hover_text("Where each one appears across the book, section by section")
            .clicked()
        {
            self.bible_map = true;
        }
        if ui
            .button("Check story\u{2026}")
            .on_hover_text("Find names spelled differently and text that disagrees with your facts")
            .clicked()
        {
            self.checks_open = true;
        }
        let counts: HashMap<NodeId, usize> = self
            .mention_cache
            .as_ref()
            .map(|(_, m)| m.iter().map(|(k, v)| (*k, v.len())).collect())
            .unwrap_or_default();
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for c in &self.book.characters {
                let n = counts.get(&c.id).copied().unwrap_or(0);
                let name = if c.name.trim().is_empty() { "(unnamed)" } else { c.name.as_str() };
                let label = format!("{name}   \u{b7}   {n}");
                if ui.selectable_label(!self.bible_map && self.selected_char == Some(c.id), label).clicked() {
                    clicked = Some(c.id);
                }
            }
        });
        if clicked.is_some() {
            self.selected_char = clicked;
            self.bible_map = false;
        }
    }

    pub(super) fn characters_ui(&mut self, ui: &mut egui::Ui) {
        if self.bible_map {
            self.appearances_map(ui, bible::MapOf::Characters);
            return;
        }
        let valid = self.selected_char.filter(|id| self.book.characters.iter().any(|c| c.id == *id));
        let Some(id) = valid.or_else(|| self.book.characters.first().map(|c| c.id)) else {
            ui.centered_and_justified(|ui| ui.weak("Add a character, or use File \u{2192} Import\u{2026}"));
            return;
        };
        self.selected_char = Some(id);

        let hovering_file = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.clone());
        if let Some(file) = dropped.first() {
            match file.bytes() {
                Ok(bytes) => self.set_portrait(id, &bytes),
                Err(e) => self.message = format!("Read failed: {e}"),
            }
        }
        let tex = self.portrait_texture(ui.ctx(), id);
        let mut choose_image = false;
        let mut remove_image = false;

        let matches = self
            .mention_cache
            .as_ref()
            .and_then(|(_, m)| m.get(&id))
            .cloned()
            .unwrap_or_default();
        let apps = bible::appearances(&self.book, &matches, id);
        let section_labels = bible::section_labels(&self.book);

        let mut jump: Option<bible::Jump> = None;
        let mut delete = false;
        let mut find_it: Option<String> = None;
        let (people, places) = bible::cast(&self.book);
        let sections = secrets::section_choices(&self.book);
        let mut conn_action = None;
        let mut secret_action = None;
        let App { book, dirty, .. } = self;
        let Book { characters, connections, secrets, .. } = book;
        let Some(c) = characters.iter_mut().find(|c| c.id == id) else { return };

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(22, 0)).show(ui, |ui| ui.push_id(id, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.add_space(18.0);
                Self::story_heading(ui, if c.name.trim().is_empty() { "(unnamed character)" } else { &c.name });
                let (questionnaire, appearances) = ui.horizontal(|ui| {
                    (crate::theme::glass_button(ui, "Questionnaire", false).clicked(),
                     crate::theme::glass_button(ui, "Appearances", false).clicked())
                }).inner;
                ui.add_space(10.0);
                Self::story_sheet(ui).show(ui, |ui| {
                    let mut changed = false;
                    let portrait = |ui: &mut egui::Ui| {
                        let size = vec2(128.0, 128.0);
                        match &tex {
                            Some(t) => {
                                ui.add(egui::Image::new(t).max_size(size).corner_radius(6.0));
                            }
                            None => {
                                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                                let color = if hovering_file {
                                    ui.visuals().selection.stroke.color
                                } else {
                                    ui.visuals().weak_text_color()
                                };
                                ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.5, color), egui::StrokeKind::Inside);
                                ui.painter().text(
                                    rect.center(),
                                    Align2::CENTER_CENTER,
                                    "Drop a JPG or PNG\nportrait here",
                                    FontId::proportional(13.0),
                                    color,
                                );
                            }
                        }
                        choose_image = ui.button("Choose image\u{2026}").clicked();
                        if tex.is_some() {
                            remove_image = ui.button("Remove image").clicked();
                        }
                    };
                    let identity = |ui: &mut egui::Ui| {
                        for (label, text) in [
                            ("Name", &mut c.name),
                            ("Aliases / nicknames", &mut c.aliases),
                            ("Role", &mut c.role),
                        ] {
                            let caption = ui.label(egui::RichText::new(label).weak().small());
                            let mut field = egui::TextEdit::singleline(text).desired_width(f32::INFINITY);
                            if label == "Aliases / nicknames" {
                                field = field.hint_text("Comma-separated");
                            }
                            let response = ui.add(field).labelled_by(caption.id);
                            changed |= response.changed();
                            if label == "Aliases / nicknames" {
                                response.on_hover_text("Aliases also count as mentions.");
                            }
                        }
                    };
                    if ui.available_width() >= 350.0 {
                        ui.horizontal_top(|ui| {
                            ui.vertical(portrait);
                            ui.add_space(12.0);
                            ui.vertical(identity);
                        });
                    } else {
                        ui.vertical(portrait);
                        ui.add_space(6.0);
                        ui.vertical(identity);
                    }
                    ui.add_space(4.0);
                    changed |= bible::facts_ui(ui, &mut c.facts);
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Voice direction (audio export, e.g. gravelly, low, slow)").weak().small());
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut c.voice_direction).desired_width(f32::INFINITY))
                        .changed();
                    ui.label(egui::RichText::new("ElevenLabs voice ID (full-cast audio export)").weak().small());
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut c.voice_id).desired_width(f32::INFINITY))
                        .changed();
                    for (label, text, rows) in [
                        ("Description", &mut c.description, 5),
                        ("Synopsis / arc", &mut c.synopsis, 5),
                        ("Notes", &mut c.notes, 4),
                    ] {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(label).weak().small());
                        changed |= ui
                            .add(
                                egui::TextEdit::multiline(text)
                                    .lock_focus(true)
                                    .desired_rows(rows)
                                    .desired_width(f32::INFINITY),
                            )
                            .changed();
                    }
                    if questionnaire {
                        ui.scroll_to_cursor(Some(egui::Align::TOP));
                    }
                    changed |= questionnaire::show(ui, &mut c.questionnaire, questionnaire);
                    *dirty |= changed;

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Find in text").clicked() {
                            find_it = Some(c.name.clone());
                        }
                        if ui.button("Delete character").clicked() {
                            delete = true;
                        }
                    });
                    ui.separator();
                    let (changed, a) = connections::connections_ui(ui, id, connections, &people, &places);
                    *dirty |= changed;
                    conn_action = a;
                    ui.separator();
                    let (changed, a) = secrets::secrets_ui(ui, id, secrets, &people, &places, &sections);
                    *dirty |= changed;
                    secret_action = a;
                    ui.separator();
                    if appearances {
                        ui.scroll_to_cursor(Some(egui::Align::TOP));
                    }
                    jump = bible::appearances_ui(
                        ui,
                        &apps,
                        &section_labels,
                        "Not mentioned yet. Add nicknames under Aliases if the text uses them, or mark sections they're in from the row above the text.",
                    );
                });
            }));
        });

        if choose_image
            && let Some(p) = rfd::FileDialog::new().add_filter("Image", &["jpg", "jpeg", "png"]).pick_file() {
                match std::fs::read(&p) {
                    Ok(bytes) => self.set_portrait(id, &bytes),
                    Err(e) => self.message = format!("Read failed: {e}"),
                }
            }
        if let Some(a) = conn_action {
            self.connection_action(id, a);
        }
        if let Some(a) = secret_action {
            self.secret_action(id, a);
        }
        if remove_image {
            self.snapshot();
            if let Some(c) = self.book.find_character_mut(id) {
                c.image = None;
            }
            self.dirty = true;
        }
        if let Some(j) = jump {
            self.follow(j);
        }
        if let Some(name) = find_it {
            self.find.query.needle = name;
            self.find.query.case_sensitive = true;
            self.find.query.whole_word = true;
            self.find.current = 0;
            self.find.open = true;
            self.find.focus = true;
            self.show_text();
        }
        if delete {
            self.snapshot();
            self.book.remove_character(id);
            self.selected_char = None;
            self.dirty = true;
        }
    }
}
