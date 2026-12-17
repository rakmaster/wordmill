//! What Wordmill has been doing: the status-bar messages as a history, the
//! work still running out of sight (grammar, autosave, audio, update
//! checks), and how often the window redraws. The status bar's message opens
//! it.
//!
//! Nothing here makes work of its own: it reads state the rest of the app
//! keeps, once a frame, and never asks for a redraw.

use std::collections::VecDeque;

use eframe::egui;

use super::App;

/// Entries kept in the history; older ones drop off.
const LOG_LIMIT: usize = 200;
/// How far back the redraw counts look, in seconds.
const FRAME_WINDOW: f64 = 2.0;
/// Redraws a second with no input that count as redrawing too often. A
/// blinking text cursor alone is about two.
const IDLE_LIMIT: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Info,
    Error,
}

pub(super) struct Entry {
    at: chrono::DateTime<chrono::Local>,
    pub text: String,
    pub kind: Kind,
}

#[derive(Default)]
pub(super) struct Activity {
    log: VecDeque<Entry>,
    /// The message the status bar shows.
    pub footer: String,
    /// Recent frames: (time, had no input).
    frames: VecDeque<(f64, bool)>,
    /// Paragraphs the grammar worker had answered when it last got busy,
    /// while it still is.
    grammar_from: Option<usize>,
}

/// Errors read as errors in the history. Messages are plain sentences, so
/// this goes by how they're worded.
fn kind_of(text: &str) -> Kind {
    let lower = text.to_lowercase();
    if ["failed", "couldn't", "couldn\u{2019}t", "could not", "cannot", "can't"].iter().any(|w| lower.contains(w)) {
        Kind::Error
    } else {
        Kind::Info
    }
}

impl Activity {
    /// Add `text` to the history, without changing the status bar.
    pub fn note(&mut self, text: impl Into<String>) {
        let mut text = text.into();
        let kind = kind_of(&text);
        // Keep details in the current status message only. File and service
        // errors can include local paths or excerpts from a manuscript.
        if let Some((operation, _)) = text.split_once(": ")
            && kind_of(operation) == Kind::Error
        {
            text.truncate(operation.len());
        }
        self.log.push_back(Entry { at: chrono::Local::now(), text, kind });
        while self.log.len() > LOG_LIMIT {
            self.log.pop_front();
        }
    }

    /// Newest first.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.log.iter().rev()
    }

    pub fn frame(&mut self, now: f64, idle: bool) {
        self.frames.push_back((now, idle));
        while self.frames.front().is_some_and(|(t, _)| now - t > FRAME_WINDOW) {
            self.frames.pop_front();
        }
    }

    /// Redraws a second over the last couple of seconds: (all, with no input).
    pub fn rates(&self) -> (f64, f64) {
        let idle = self.frames.iter().filter(|(_, i)| *i).count();
        (self.frames.len() as f64 / FRAME_WINDOW, idle as f64 / FRAME_WINDOW)
    }

    pub fn redrawing_idle(&self) -> bool {
        self.rates().1 > IDLE_LIMIT
    }

    /// Follow the grammar worker; one entry each time it finishes a batch.
    fn grammar(&mut self, pending: usize, answered: usize) {
        match (self.grammar_from, pending) {
            (None, 1..) => self.grammar_from = Some(answered),
            (Some(from), 0) => {
                self.grammar_from = None;
                let n = answered.saturating_sub(from);
                if n > 0 {
                    self.note(format!("Grammar checked {n} paragraph{}", if n == 1 { "" } else { "s" }));
                }
            }
            _ => {}
        }
    }
}

/// One piece of work still running.
struct Job {
    text: String,
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl App {
    /// Once a frame, before anything draws: move the latest message into the
    /// history and note what changed out of sight.
    pub(super) fn activity_frame(&mut self, ctx: &egui::Context) {
        let (now, idle) = ctx.input(|i| {
            let idle = i.events.is_empty() && !i.pointer.is_moving();
            (i.time, idle)
        });
        self.activity.frame(now, idle);
        if !self.message.is_empty() {
            let text = std::mem::take(&mut self.message);
            self.activity.note(text.clone());
            self.activity.footer = text;
        }
        if self.grammar_on {
            self.activity.grammar(self.grammar.pending(), self.grammar.answered());
        }
        if let Some(text) = self.update_check.poll() {
            self.activity.note(text);
        }
    }

    fn jobs(&self, now: f64) -> Vec<Job> {
        let mut out = Vec::new();
        if let Some(job) = &self.gen_active {
            let title = self.book.find(job.section).map_or("a section", |n| n.title.as_str());
            let queued = if self.gen_queue.is_empty() { String::new() } else { format!(" \u{b7} {} more queued", self.gen_queue.len()) };
            out.push(Job {
                text: format!("Generating audio for \u{201C}{title}\u{201D}: {} of {} requests{queued}", job.done, job.total),
                stop: Some(job.cancel.clone()),
            });
        }
        if matches!(self.connection, super::Connection::Checking) {
            out.push(Job { text: "Checking the ElevenLabs key and loading voices".into(), stop: None });
        }
        if self.update_check.running() {
            out.push(Job { text: "Checking for updates".into(), stop: None });
        }
        if self.grammar_on && self.grammar.pending() > 0 {
            let n = self.grammar.pending();
            out.push(Job { text: format!("Checking grammar: {n} paragraph{} waiting", if n == 1 { "" } else { "s" }), stop: None });
        }
        if self.dirty
            && self.path.is_some()
            && let Some(at) = self.autosave.due_at()
        {
            let wait = (at - now).max(0.0).ceil();
            out.push(Job { text: format!("Saving automatically in {wait:.0} s"), stop: None });
        }
        out
    }

    /// The status bar's message, which opens the activity list.
    pub(super) fn activity_status(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        // Autosave counts down quietly; only work worth watching spins.
        let busy = self.gen_active.is_some()
            || matches!(self.connection, super::Connection::Checking)
            || self.update_check.running()
            || (self.grammar_on && self.grammar.pending() > 0);
        let hot = self.activity.redrawing_idle();
        ui.separator();
        if busy {
            ui.spinner();
        }
        let text = if self.activity.footer.is_empty() { "Activity" } else { self.activity.footer.as_str() };
        let mut label = egui::RichText::new(text).color(ui.visuals().weak_text_color());
        if hot {
            label = egui::RichText::new(format!("\u{25CF} {text}")).color(ui.visuals().warn_fg_color);
        }
        let resp = ui
            .add(egui::Label::new(label).sense(egui::Sense::click()))
            .on_hover_text("What Wordmill has been doing, and what's still running. Click to see it.");
        egui::Popup::from_toggle_button_response(&resp)
            .align(egui::RectAlign::TOP_END)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.activity_ui(ui, now));
    }

    fn activity_ui(&mut self, ui: &mut egui::Ui, now: f64) {
        ui.set_width(380.0);
        ui.label(egui::RichText::new("Running").strong());
        let jobs = self.jobs(now);
        if jobs.is_empty() {
            ui.weak("Nothing is running.");
        }
        for job in jobs {
            ui.horizontal_wrapped(|ui| {
                ui.label(job.text);
                if let Some(stop) = job.stop
                    && ui.small_button("Stop").clicked()
                {
                    stop.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            });
        }

        ui.add_space(8.0);
        ui.label(egui::RichText::new("Recent").strong());
        if self.activity.log.is_empty() {
            ui.weak("Nothing yet.");
        }
        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
            for e in self.activity.entries() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(e.at.format("%H:%M:%S").to_string());
                    match e.kind {
                        Kind::Info => ui.label(&e.text),
                        Kind::Error => ui.colored_label(ui.visuals().error_fg_color, &e.text),
                    };
                });
            }
        });

        ui.add_space(8.0);
        ui.label(egui::RichText::new("Redraws").strong());
        let (all, idle) = self.activity.rates();
        ui.label(format!("{all:.0} a second \u{b7} {idle:.0} a second with no input"));
        if self.activity.redrawing_idle() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Wordmill is redrawing while nothing happens, which uses the processor. Please report it, \
                 with what you did just before.",
            );
        } else {
            ui.weak("Wordmill redraws when you type, move the pointer or something finishes, and rests otherwise.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_keeps_the_newest_entries() {
        let mut a = Activity::default();
        for i in 0..LOG_LIMIT + 5 {
            a.note(format!("Saved {i}"));
        }
        assert_eq!(a.log.len(), LOG_LIMIT);
        assert_eq!(a.entries().next().unwrap().text, format!("Saved {}", LOG_LIMIT + 4));
        assert_eq!(a.entries().last().unwrap().text, "Saved 5");
    }

    #[test]
    fn failures_read_as_errors() {
        assert_eq!(kind_of("Save failed: disk full"), Kind::Error);
        assert_eq!(kind_of("Couldn\u{2019}t save automatically: x"), Kind::Error);
        assert_eq!(kind_of("Saved automatically"), Kind::Info);
    }

    #[test]
    fn redraws_with_no_input_are_counted() {
        let mut a = Activity::default();
        // A blinking cursor: two quiet frames a second.
        for i in 0..8 {
            a.frame(i as f64 * 0.5, true);
        }
        assert!(!a.redrawing_idle());
        // A redraw loop: sixty a second.
        for i in 0..240 {
            a.frame(4.0 + i as f64 / 60.0, true);
        }
        assert!(a.redrawing_idle());
        // Typing is busy, not idle.
        for i in 0..240 {
            a.frame(8.0 + i as f64 / 60.0, false);
        }
        assert!(!a.redrawing_idle());
    }

    #[test]
    fn a_grammar_batch_is_one_entry() {
        let mut a = Activity::default();
        a.grammar(0, 10);
        a.grammar(3, 10);
        a.grammar(1, 12);
        assert!(a.log.is_empty());
        a.grammar(0, 13);
        assert_eq!(a.entries().next().unwrap().text, "Grammar checked 3 paragraphs");
        a.grammar(0, 13);
        assert_eq!(a.log.len(), 1);
    }

    #[test]
    fn messages_move_into_the_history_once_a_frame() {
        let ctx = egui::Context::default();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        let frame = |app: &mut App| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.activity_frame(ui.ctx()));
            out.textures_delta.clear();
        };
        app.message = "Saved automatically".into();
        frame(&mut app);
        app.message = "Saved automatically".into();
        frame(&mut app);
        frame(&mut app);
        assert!(app.message.is_empty());
        assert_eq!(app.activity.footer, "Saved automatically");
        assert_eq!(app.activity.entries().filter(|e| e.text == "Saved automatically").count(), 2);
    }

    #[test]
    fn switching_and_starting_books_clear_activity_before_the_next_frame() {
        use crate::app::{Book, Pending};
        let ctx = egui::Context::default();
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), None, false);
        for new in [false, true] {
            app.activity.note("Generating audio for Secret Chapter");
            app.activity.footer = "Saved version Private Draft".into();
            app.activity.grammar(3, 0);
            app.message = "Save failed: /private/secret.novel".into();
            if new {
                app.perform(&ctx, Pending::New);
            } else {
                app.load_book(Book::default(), Some("/synthetic/other.novel".into()));
            }
            assert!(app.activity.entries().next().is_none());
            assert!(app.activity.footer.is_empty());
            assert!(app.message.is_empty());
            assert!(app.activity.grammar_from.is_none());
            app.message = "Saved new draft".into();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.activity_frame(ui.ctx()));
            out.textures_delta.clear();
            assert_eq!(app.activity.footer, "Saved new draft");
            assert_eq!(app.activity.entries().next().unwrap().text, "Saved new draft");
        }
    }

    #[test]
    fn late_audio_cannot_affect_a_new_job_with_the_same_section_number() {
        use crate::app::{Book, GenJob};
        use crate::elevenlabs::Event;
        use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
        let ctx = egui::Context::default();
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx), None, false);
        let section = app.book.roots[0].id;
        let job = || GenJob {
            section, done: 0, total: 2, cancel: Arc::new(AtomicBool::new(false)),
            file: "chapter.mp3".into(), fingerprint: Default::default(),
        };
        let old = app.eleven.test_sender();
        let first = job();
        let cancel = first.cancel.clone();
        app.gen_active = Some(first);
        app.preview_wanted = Some("old voice".into());
        old.send(Event::Progress { section, done: 1, total: 2 }).unwrap();
        app.load_book(Book::default(), None);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(app.gen_active.is_none());
        assert!(app.preview_wanted.is_none());
        assert_eq!(app.book.roots[0].id, section);
        app.gen_active = Some(job());
        app.gen_queue.push_back(section);
        for event in [
            Event::Generated { section, result: Ok(()) },
            Event::Generated { section, result: Err("/private/secret.mp3".into()) },
            Event::Preview { voice_id: "old voice".into(), result: Err("private error".into()) },
        ] {
            let _ = old.send(event);
        }
        app.poll_elevenlabs();
        assert_eq!(app.gen_active.as_ref().unwrap().done, 0);
        assert_eq!(app.gen_queue.len(), 1);
        assert!(app.gen_errors.is_empty() && app.message.is_empty());
        assert!(app.book.roots[0].audio.is_none() && !app.dirty);
        app.gen_queue.clear();
        app.eleven.test_sender().send(Event::Generated { section, result: Ok(()) }).unwrap();
        app.poll_elevenlabs();
        assert!(app.book.roots[0].audio.is_some() && app.dirty);
        assert_eq!(app.message, "Audio generated");
    }

    #[test]
    fn history_keeps_the_operation_without_raw_error_details() {
        let mut a = Activity::default();
        a.note("Audio generation failed: Could not save /private/secret.mp3: permission denied");
        let entry = a.entries().next().unwrap();
        assert_eq!(entry.kind, Kind::Error);
        assert_eq!(entry.text, "Audio generation failed");
    }
}
