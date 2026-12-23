//! Opening, saving and autosaving books.

use crate::versions;
use crate::model::Book;
use crate::spell::SpellChecker;
use eframe::egui;
use std::path::PathBuf;
use super::{App, Filter, History, Pending};

impl App {
    pub(super) fn load_book(&mut self, book: Book, path: Option<PathBuf>) {
        self.cloud_ui=Default::default();
        self.vault.clear();
        self.backups.hide();
        self.recorder = Default::default();
        self.activity = Default::default();
        self.message.clear();
        // Drop the old receivers too. Cancel alone cannot recall a result already
        // in flight, and the next book may reuse the same section numbers.
        self.grammar = crate::grammar::GrammarChecker::new(Some(self.ctx.clone()));
        self.grammar.set_off_rules(&self.grammar_off);
        self.cancel_generation();
        self.gen_active = None;
        self.eleven = crate::elevenlabs::Client::new(self.ctx.clone());
        self.preview_wanted = None;
        self.player.stop();
        self.playing = None;
        self.last_audio_export = None;
        self.audio_cache = None;
        self.audio_edit = None;
        self.gen_errors.clear();
        self.gen_confirm = None;
        self.spell = SpellChecker::new(&book.custom_words);
        self.spell_terms.clear();
        self.mention_cache = None;
        self.word_total.0 = f64::NEG_INFINITY;
        self.card_words.0 = f64::NEG_INFINITY;
        self.selected_char = book.characters.first().map(|c| c.id);
        self.selected_world = book.world.first().map(|e| e.id);
        self.selected = book.roots.first().map(|n| n.id);
        self.plot_edit = None;
        self.plot_rename = None;
        self.plot_scroll_x = 0.0;
        if matches!(self.outline_filter, Filter::Plotline(_)) {
            self.outline_filter = Filter::All;
        }
        self.timeline_sel = None;
        self.timeline_typing = None;
        self.timeline_focus = false;
        self.timeline_scroll = false;
        self.sf_typing = None;
        self.log = book
            .goals
            .log_on
            .then(|| crate::writing_log::Tracker::starting_now(&book));
        // A sprint belongs to the book it started in.
        self.sprint = None;
        self.sprint_done = None;
        self.book = book;
        self.path = path;
        self.dirty = false;
        self.autosave.reset();
        self.undo.clear();
        self.format_history = None;
        // Ids start at 1 in every book: nothing remembered for this book's
        // section 1 may come from the last book's.
        crate::editor::forget_text_history(&self.ctx);
        self.vi.reset();
        self.vi_node = None;
        self.vi_layout = None;
        self.vi_shown = None;
        self.vi_keys.clear();
        self.vi_effects.clear();
        self.last_focus = None;
        self.fmt_focus = None;
        self.launcher = false;
        self.launcher_error.clear();
        self.front = None;
        self.format_cache = None;
        self.format_selection = None;
        self.format_dragging = false;
        self.format_reveal_selection = false;
        self.format_page = 0;
        self.cover_tex = None;
        self.history = History::default();
    }

    pub(super) fn save(&mut self, force_dialog: bool) -> bool {
        // Only here, not on autosave: a paragraph being edited would lose its
        // hand-set speaker if pruned mid-edit...
        for (id, _, _) in self.book.flatten() {
            if let Some(n) = self.book.find_mut(id) {
                n.prune_audio_speakers();
            }
        }
        let path = match (&self.path, force_dialog) {
            (Some(p), false) => p.clone(),
            _ => match rfd::FileDialog::new()
                .add_filter("Novel", &["novel"])
                .set_file_name(format!("{}.novel", self.book.title))
                .save_file()
            {
                Some(p) => p,
                None => return false,
            },
        };
        let saved = self.write_book(path.clone(), false);
        if saved {
            crate::recents::push(&mut self.recents, path);
        }
        saved
    }

    /// Save a book that already has a file, without asking anything. Untitled
    /// books, and books from a newer Wordmill (opened without a path), still
    /// wait for Save.
    pub(super) fn save_automatically(&mut self) -> bool {
        match self.path.clone() {
            Some(path) if self.shots.is_none() => self.write_book(path, true),
            _ => false,
        }
    }

    /// Save a few seconds after the book changes, and whenever the window
    /// loses focus.
    pub(super) fn autosave(&mut self, ctx: &egui::Context) {
        let (now, focused) = ctx.input(|i| (i.time, i.viewport().focused.unwrap_or(true)));
        let lost_focus = self.was_focused && !focused;
        self.was_focused = focused;
        let can_save = self.path.is_some() && self.shots.is_none();
        match self.autosave.tick(self.dirty && can_save, now, lost_focus) {
            Ok(true) => {
                if !self.save_automatically() {
                    self.autosave.failed(now);
                }
            }
            Ok(false) => {}
            Err(wait) => ctx.request_repaint_after_secs(wait as f32),
        }
    }

    /// Bring today's writing-log entry up to date, if the book keeps a log.
    pub(super) fn update_log(&mut self) {
        if !self.book.goals.log_on {
            // Undo can bring back the book from before the log was turned on.
            self.log = None;
        }
        if let Some(t) = &mut self.log {
            t.update(&mut self.book, crate::writing_log::today());
        }
    }

    pub(super) fn write_book(&mut self, path: PathBuf, automatic: bool) -> bool {
        // Before the first save of the day, keep the file as it was.
        let auto_note = if self.path.as_ref() == Some(&path) {
            match versions::auto_before_save(&path, versions::now()) {
                Ok(Some(_)) => {
                    self.history.for_path = None;
                    " \u{b7} the earlier book is kept in History"
                }
                Ok(None) => "",
                Err(e) => {
                    crate::diagnostics::report(crate::diagnostics::Event::History);
                    self.history.error = e;
                    " \u{b7} couldn\u{2019}t keep a version (see History)"
                }
            }
        } else {
            ""
        };
        self.update_log();
        self.book.format_version = crate::model::FORMAT_VERSION;
        match crate::model::write_book_file(&path, &self.book) {
            Ok(()) => {
                self.backups.saved();
                if self.path.as_ref() == Some(&path) {
                    self.recorder.tick(self.cloud.recording_scope(), Some(&path), &self.book);
                    self.recorder.witness_coverage(self.cloud.witness_access().is_some());
                    self.recorder.saved(&self.book);
                } else {
                    self.recorder = Default::default();
                }
                self.path = Some(path);
                self.remember_manuscript();
                self.dirty = false;
                // Saving is when spelling and grammar are checked again.
                self.check_memo = None;
                let saved = if automatic { "Saved automatically" } else { "Saved" };
                self.message = format!("{saved}{auto_note}");
                true
            }
            Err(e) if automatic => {
                crate::diagnostics::report(crate::diagnostics::Event::Autosave);
                self.message = format!(
                    "Couldn\u{2019}t save automatically: {e}. Your changes are still here; use Save to try again."
                );
                false
            }
            Err(e) => {
                crate::diagnostics::report(crate::diagnostics::Event::Save);
                self.message = format!("Save failed: {e}");
                false
            }
        }
    }

    /// Read a book file. A file from a newer Wordmill opens without a path,
    /// so saving asks for a new file instead of overwriting it and dropping
    /// whatever this version doesn't understand.
    pub(super) fn read_book(&mut self, path: &std::path::Path) -> Result<(), String> {
        let (book, newer) = crate::model::read_book_file(path).inspect_err(|_| crate::diagnostics::report(crate::diagnostics::Event::Open))?;
        self.load_book(book, Some(path.to_path_buf()));
        if newer {
            self.path = None;
            self.message = "This book was saved by a newer version of Wordmill. Some of it may not show here, \
                            and saving will ask for a new file so the original stays intact."
                .into();
        } else {
            self.message = "Opened".into();
        }
        Ok(())
    }

    pub(super) fn open_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Novel", &["novel"]).pick_file() else {
            return;
        };
        match self.read_book(&path) {
            Ok(()) => crate::recents::push(&mut self.recents, path),
            Err(e) => self.message = format!("Open failed: {e}"),
        }
    }

    pub(super) fn open_recent(&mut self, path: PathBuf) {
        match self.read_book(&path) {
            Ok(()) => crate::recents::push(&mut self.recents, path),
            Err(e) => {
                self.launcher_error = format!("Could not open {}: {}", path.display(), e);
                crate::recents::remove(&mut self.recents, &path);
            }
        }
    }

    pub(super) fn request(&mut self, ctx: &egui::Context, action: Pending) {
        if self.dirty {
            self.save_automatically();
        }
        if self.dirty {
            self.pending = Some(action);
        } else {
            self.perform(ctx, action);
        }
    }

    pub(super) fn perform(&mut self, ctx: &egui::Context, action: Pending) {
        match action {
            Pending::New => {
                self.load_book(Book::default(), None);
                self.cloud_ui.prompt(&self.cloud);
            }
            Pending::Manage(path) => {
                if let Err(e)=self.read_book(&path) {
                    self.message=format!("Open failed: {e}");
                } else {
                    crate::recents::push(&mut self.recents,path);
                    self.open_settings(crate::settings::Topic::Cloud);
                    self.cloud_ui.manage();
                }
            }
            Pending::Open => self.open_dialog(),
            Pending::ImportDocument => self.import_document(),
            Pending::OpenVersion(book, label) => {
                self.load_book(*book, None);
                self.message = format!("Opened a copy of \u{201C}{label}\u{201D}. Save asks where to put it.");
            }
            Pending::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}
