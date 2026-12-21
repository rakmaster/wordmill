//! Saved versions and comparisons.

use crate::{editor, versions};
use crate::model::{Book, NodeId};
use eframe::egui::{Align, Color32, FontFamily, FontId, Key, Sense, self};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use super::{App, HistoryConfirm, Pending, fmt_thousands};

impl App {
    pub(super) fn history_dir(&self) -> Option<PathBuf> {
        versions::dir_for(self.path.as_ref()?)
    }

    /// Re-read the version list when the book file changes.
    fn refresh_history(&mut self) {
        if self.history.for_path == self.path {
            return;
        }
        self.history.for_path = self.path.clone();
        self.history.list = self.history_dir().map(|d| versions::list(&d)).unwrap_or_default();
        if !self.history.selected.as_ref().is_some_and(|s| self.history.list.iter().any(|v| &v.file == s)) {
            self.history.selected = None;
        }
        self.history.compare = None;
    }

    fn reload_history(&mut self) {
        self.history.for_path = None;
        self.refresh_history();
    }

    fn selected_version(&self) -> Option<versions::VersionInfo> {
        let s = self.history.selected.as_ref()?;
        self.history.list.iter().find(|v| &v.file == s).cloned()
    }

    /// Save the book as it is now as a named version.
    fn save_version(&mut self, name: &str) -> Option<versions::VersionInfo> {
        let dir = self.history_dir()?;
        match versions::save_named(&dir, &self.book, name) {
            Ok(v) => {
                self.history.error.clear();
                self.reload_history();
                Some(v)
            }
            Err(e) => {
                self.history.error = e;
                None
            }
        }
    }

    /// The list of versions, with a box to save a new one.
    pub(super) fn history_list_ui(&mut self, ui: &mut egui::Ui) {
        self.refresh_history();
        ui.add_space(4.0);
        if self.history_dir().is_none() {
            ui.weak("Save the book to keep versions of it. They're kept in a folder next to the book file.");
            return;
        }
        let linked = self.cloud.backup_owner().is_some_and(|(account, workspace)| {
            self.backups.enrolled(account, workspace, self.path.as_deref(), &self.book)
        });
        ui.horizontal(|ui| {
            ui.strong("Save a version");
            if self.cloud.backup_owner().is_some() {
                super::help::tip(ui, self.contextual_help, "versions", if linked {
                    "Your named version stays beside the book. Check Settings → Wordmill Cloud for upload status. Automatic backups update a separate recovery copy."
                } else {
                    "To back up future versions, select the right workspace and enable automatic backups for this book in Settings → Wordmill Cloud. Earlier versions stay local."
                });
            }
        });
        ui.weak(if linked {
            "Saves locally and queues an encrypted Cloud copy. Cloud keeps the latest 10 versions."
        } else {
            "Saves locally beside this book."
        });
        let mut save = false;
        let resp = ui.add(
            egui::TextEdit::singleline(&mut self.history.new_name)
                .hint_text("Name, e.g. Before cutting Part Two")
                .desired_width(f32::INFINITY),
        );
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            save = true;
        }
        if ui.button("Save version").on_hover_text("Keep the book as it is now, including unsaved changes").clicked() {
            save = true;
        }
        if save {
            let name = std::mem::take(&mut self.history.new_name);
            if let Some(v) = self.save_version(&name) {
                self.message = format!("Saved version \u{201C}{}\u{201D}", v.label());
                match self.backups.save_version(self.cloud.backup_session(), self.path.as_deref(), &self.book, &self.recorder) {
                    Ok(true) => self.message.push_str(" · encrypted version queued for Cloud"),
                    Ok(false) => self.message.push_str(" · local only"),
                    Err(e) => self.history.error = format!("Saved locally. Cloud version was not queued. {e}"),
                }
                self.history.selected = Some(v.file);
            }
        }
        if !self.history.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.history.error);
        }
        ui.separator();
        if self.history.list.is_empty() {
            ui.weak(
                "No saved versions yet. Wordmill also keeps a local recovery copy from before \
                 the first save of each day.",
            );
            return;
        }
        let now_words = self.book.total_word_count();
        let mut pick: Option<String> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for v in &self.history.list {
                let on = self.history.selected.as_ref() == Some(&v.file);
                let fill = if on { ui.visuals().selection.bg_fill.gamma_multiply(0.5) } else { Color32::TRANSPARENT };
                let resp = egui::Frame::new()
                    .fill(fill)
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(v.label()).strong());
                            if v.automatic {
                                ui.label(egui::RichText::new("local recovery").small().weak());
                            }
                        });
                        let delta = now_words as i64 - v.words as i64;
                        let since = match delta {
                            0 => "same as now".to_string(),
                            d if d > 0 => format!("{} words added since", fmt_thousands(d as usize)),
                            d => format!("{} words cut since", fmt_thousands((-d) as usize)),
                        };
                        ui.weak(format!("{} \u{b7} {} words \u{b7} {since}", v.when(), fmt_thousands(v.words)));
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    pick = Some(v.file.clone());
                }
                ui.add_space(2.0);
            }
        });
        if let Some(p) = pick {
            if self.history.selected.as_ref() != Some(&p) {
                self.history.confirm = None;
                self.history.renaming = None;
            }
            self.history.selected = Some(p);
        }
    }

    /// Everything a comparison depends on in the current book.
    pub(super) fn book_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        for (id, depth, _) in self.book.flatten() {
            (id, depth).hash(&mut h);
            if let Some(n) = self.book.find(id) {
                (&n.title, &n.synopsis, &n.body).hash(&mut h);
            }
        }
        h.finish()
    }

    /// The selected version and its comparison with the book, recomputed
    /// only when either changes.
    fn history_compare(&mut self, v: &versions::VersionInfo) -> Result<(Arc<Book>, Arc<Vec<versions::SectionDiff>>), String> {
        let hash = self.book_hash();
        if let Some((file, h, old, diffs)) = &self.history.compare
            && *file == v.file
            && *h == hash
        {
            return Ok((old.clone(), diffs.clone()));
        }
        let old = match &self.history.compare {
            Some((file, _, old, _)) if *file == v.file => old.clone(),
            _ => {
                let dir = self.history_dir().ok_or("Save the book first.")?;
                Arc::new(versions::load(&dir, v)?)
            }
        };
        let diffs = Arc::new(versions::compare(&old, &self.book));
        self.history.compare = Some((v.file.clone(), hash, old.clone(), diffs.clone()));
        Ok((old, diffs))
    }

    /// Compare the selected version with the book as it is now.
    pub(super) fn history_ui(&mut self, ui: &mut egui::Ui) {
        self.refresh_history();
        let Some(v) = self.selected_version() else {
            ui.centered_and_justified(|ui| {
                ui.weak(if self.history_dir().is_none() {
                    "Save the book to keep versions of it."
                } else {
                    "Choose a version to compare it with the book as it is now."
                })
            });
            return;
        };
        let (old, diffs) = match self.history_compare(&v) {
            Ok(x) => x,
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("Couldn't open this version: {e}"));
                return;
            }
        };

        #[derive(Clone)]
        enum Act {
            RestoreBook,
            RestoreSection(NodeId, String),
            OpenCopy,
            Rename(String),
            Delete,
        }
        let mut act: Option<Act> = None;

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            Self::story_heading(ui, &v.label());
            if v.automatic {
                ui.weak("automatic");
            }
        });
        ui.weak(format!(
            "Saved {} \u{b7} {} words then, {} now",
            v.when(),
            fmt_thousands(v.words),
            fmt_thousands(self.book.total_word_count())
        ));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Restore this version\u{2026}")
                .on_hover_text("Replace the whole book with this version")
                .clicked()
            {
                self.history.confirm = Some(HistoryConfirm::RestoreBook);
            }
            if ui.button("Open as a copy").on_hover_text("Open this version as a new, unsaved book").clicked() {
                act = Some(Act::OpenCopy);
            }
            if ui.button("Rename\u{2026}").clicked() {
                self.history.renaming = Some((v.file.clone(), v.name.clone()));
            }
            if ui.button("Delete\u{2026}").clicked() {
                self.history.confirm = Some(HistoryConfirm::Delete);
            }
        });

        // Inline confirmations and renaming.
        let warn = ui.visuals().warn_fg_color;
        if let Some((file, name)) = &mut self.history.renaming
            && *file == v.file
        {
            let mut done = None;
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(name).desired_width(280.0));
                if (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) || ui.button("Rename").clicked() {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    done = Some(false);
                }
            });
            if let Some(ok) = done {
                if ok {
                    act = Some(Act::Rename(name.clone()));
                }
                self.history.renaming = None;
            }
        }
        if let Some(c) = self.history.confirm.clone() {
            egui::Frame::new().fill(warn.gamma_multiply(0.12)).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (text, yes) = match c {
                    HistoryConfirm::RestoreBook => (
                        "Replace the whole book with this version? The book as it is now is saved as a version \
                         first, and Undo also works.",
                        "Restore",
                    ),
                    HistoryConfirm::Delete => ("Delete this version? This can't be undone.", "Delete"),
                };
                ui.colored_label(warn, text);
                ui.horizontal(|ui| {
                    if ui.button(yes).clicked() {
                        act = Some(match c {
                            HistoryConfirm::RestoreBook => Act::RestoreBook,
                            HistoryConfirm::Delete => Act::Delete,
                        });
                        self.history.confirm = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.history.confirm = None;
                    }
                });
            });
        }
        ui.separator();

        // Summary.
        let s = versions::summarize(&diffs);
        let mut parts = Vec::new();
        for (n, one, many) in [
            (s.changed, "section changed", "sections changed"),
            (s.added, "added since", "added since"),
            (s.removed, "removed since", "removed since"),
            (s.moved, "moved", "moved"),
        ] {
            if n > 0 {
                parts.push(format!("{n} {}", if n == 1 { one } else { many }));
            }
        }
        let same = diffs.iter().filter(|d| !d.differs()).count();
        ui.horizontal_wrapped(|ui| {
            if parts.is_empty() {
                ui.label("The sections are the same as now.");
            } else {
                ui.label(parts.join(", "));
                ui.label(
                    egui::RichText::new(format!("+{}", fmt_thousands(s.words_added))).color(Color32::from_rgb(40, 150, 80)),
                );
                ui.label(
                    egui::RichText::new(format!("\u{2212}{}", fmt_thousands(s.words_removed)))
                        .color(ui.visuals().error_fg_color),
                );
                ui.weak("words since this version");
            }
            if same > 0 {
                ui.checkbox(&mut self.history.show_same, format!("Show unchanged ({same})"));
            }
        });
        ui.add_space(4.0);

        let size = 15.0;
        let text_color = ui.visuals().text_color();
        let weak = ui.visuals().weak_text_color();
        let added_bg = Color32::from_rgb(40, 160, 80).gamma_multiply(0.22);
        let removed_fg = ui.visuals().error_fg_color;
        let show_same = self.history.show_same;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(860.0));
            for d in diffs.iter().filter(|d| show_same || d.differs()) {
                Self::story_sheet(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(&d.title).strong().size(15.0));
                            let (badge, color) = match d.status {
                                versions::Status::Changed => ("changed", warn),
                                versions::Status::Added => ("added since", Color32::from_rgb(40, 150, 80)),
                                versions::Status::Removed => ("removed since", removed_fg),
                                versions::Status::Same => ("unchanged", weak),
                            };
                            ui.label(egui::RichText::new(badge).small().color(color));
                            if d.moved {
                                ui.label(egui::RichText::new("moved").small().color(warn));
                            }
                            if let Some(t) = &d.old_title {
                                ui.label(egui::RichText::new(format!("was \u{201C}{t}\u{201D}")).small().color(weak));
                            }
                            if d.synopsis_changed {
                                ui.label(egui::RichText::new("synopsis changed").small().color(weak));
                            }
                            if d.words_added + d.words_removed > 0 {
                                ui.label(
                                    egui::RichText::new(format!("+{} \u{2212}{}", d.words_added, d.words_removed))
                                        .small()
                                        .color(weak),
                                );
                            }
                            let can_restore =
                                matches!(d.status, versions::Status::Changed | versions::Status::Removed);
                            if can_restore {
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    let label = if d.status == versions::Status::Removed {
                                        "Put back"
                                    } else {
                                        "Restore this section"
                                    };
                                    if ui
                                        .small_button(label)
                                        .on_hover_text("Bring back this section as it was in the version")
                                        .clicked()
                                    {
                                        act = Some(Act::RestoreSection(d.id, d.title.clone()));
                                    }
                                });
                            }
                        });
                        if d.status == versions::Status::Same {
                            return;
                        }
                        let font = FontId::new(size, FontFamily::Name(editor::SERIF.into()));
                        let paras = versions::paragraphs(&d.text);
                        if paras.is_empty() {
                            ui.weak("No text.");
                        }
                        ui.columns(2, |columns| {
                            columns[0].strong("Saved version");
                            columns[1].strong("Current manuscript");
                        });
                        ui.separator();
                        // Changed paragraphs in full; runs of unchanged ones
                        // folded into a single line.
                        let mut folded = 0;
                        let fold = |ui: &mut egui::Ui, n: &mut usize| {
                            if *n > 0 {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "\u{22EF} {n} unchanged paragraph{}",
                                        if *n == 1 { "" } else { "s" }
                                    ))
                                    .small()
                                    .color(weak),
                                );
                                *n = 0;
                            }
                        };
                        let show_all = d.status != versions::Status::Changed;
                        for (changed, parts) in &paras {
                            if !changed && !show_all {
                                folded += 1;
                                continue;
                            }
                            fold(ui, &mut folded);
                            ui.columns(2, |columns| {
                                for (column, change) in columns.iter_mut().zip([
                                    similar::ChangeTag::Delete,
                                    similar::ChangeTag::Insert,
                                ]) {
                                    let mut job = egui::text::LayoutJob::default();
                                    job.wrap.max_width = column.available_width();
                                    for (tag, text) in parts {
                                        if *tag != similar::ChangeTag::Equal && *tag != change {
                                            continue;
                                        }
                                        let mut format = egui::TextFormat {
                                            font_id: font.clone(), color: text_color, ..Default::default()
                                        };
                                        if *tag == similar::ChangeTag::Insert {
                                            format.background = added_bg;
                                        } else if *tag == similar::ChangeTag::Delete {
                                            format.color = removed_fg;
                                        }
                                        job.append(text, 0.0, format);
                                    }
                                    column.label(job);
                                }
                            });
                            ui.add_space(4.0);
                        }
                        fold(ui, &mut folded);
                    });
                ui.add_space(6.0);
            }
        });

        match act {
            Some(Act::RestoreBook) => {
                let before = format!("Before restoring \u{201C}{}\u{201D}", v.label());
                if self.save_version(&before).is_none() {
                    self.message = "Couldn't save the current book as a version, so nothing was restored.".into();
                    return;
                }
                self.manuscript_undo(self.book.clone());
                crate::editor::forget_text_history(&self.ctx);
                let mut restored = (*old).clone();
                restored.recording_id.clone_from(&self.book.recording_id);
                restored.backup_series.clone_from(&self.book.backup_series);
                restored.keep_ids_after(&self.book);
                // The log records what happened, so restoring an older book
                // keeps today's log, and the restore itself isn't counted.
                self.update_log();
                restored.goals.log_on = self.book.goals.log_on;
                restored.goals.log = std::mem::take(&mut self.book.goals.log);
                let current = std::mem::replace(&mut self.book, restored);
                self.recorder.restored(&self.book);
                if self.log.is_some() {
                    self.log = Some(crate::writing_log::Tracker::starting_now(&self.book));
                }
                // Nor does a running sprint count the restore as writing.
                if let Some(s) = &mut self.sprint {
                    s.rebase(&current, &self.book);
                }
                if self.selected.is_some_and(|s| self.book.find(s).is_none()) {
                    self.selected = self.book.roots.first().map(|n| n.id);
                }
                self.format_cache = None;
                self.mention_cache = None;
                self.audio_cache = None;
                self.dirty = true;
                self.message = format!(
                    "Restored \u{201C}{}\u{201D}. The book as it was is in History as \u{201C}{before}\u{201D}.",
                    v.label()
                );
            }
            Some(Act::RestoreSection(id, title)) => {
                let before = self.book.clone();
                if versions::restore_section(&mut self.book, &old, id) {
                    self.recorder.restored(&self.book);
                    self.manuscript_undo(before);
                    crate::editor::history::clear(&self.ctx, id);
                    self.dirty = true;
                    self.format_cache = None;
                    self.message = format!("Restored \u{201C}{title}\u{201D} from \u{201C}{}\u{201D}. Undo puts it back.", v.label());
                }
            }
            Some(Act::OpenCopy) => {
                let ctx = ui.ctx().clone();
                self.request(&ctx, Pending::OpenVersion(Box::new((*old).clone()), v.label()));
            }
            Some(Act::Rename(name)) => {
                if let Some(dir) = self.history_dir() {
                    match versions::rename(&dir, &v, &name) {
                        Ok(()) => self.reload_history(),
                        Err(e) => self.history.error = e,
                    }
                }
            }
            Some(Act::Delete) => {
                if let Some(dir) = self.history_dir() {
                    match versions::delete(&dir, &v) {
                        Ok(()) => {
                            self.history.selected = None;
                            self.reload_history();
                            self.message = format!("Deleted version \u{201C}{}\u{201D}", v.label());
                        }
                        Err(e) => self.history.error = e,
                    }
                }
            }
            None => {}
        }
    }
}
