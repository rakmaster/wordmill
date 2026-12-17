//! vi keys: taking them from egui before the editor runs, and carrying out
//! what vi asks the app to do.

use eframe::egui::{self, Key};
use crate::editor;
use super::{App, Tab};

/// Two presses of Esc within this many seconds leave focus mode.
pub(super) const ESC_TWICE_SECS: f64 = 0.6;

impl App {
    /// With vi keys on and the text focused, take the keys vi handles before
    /// egui sees them. In Insert mode that's typing, Enter, Backspace and
    /// Esc; elsewhere it's every key but shortcuts, so letters are commands,
    /// Ctrl-f, b, d and u page instead of finding or formatting, and Ctrl-e
    /// and y scroll instead of reaching the app's shortcuts. Ctrl-f
    /// never opens Find while vi has the text: vi searches with `/`.
    pub(super) fn vi_capture(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        use crate::vi::ViKey;
        use egui::Event;
        // Keys the editor didn't take last frame are stale now.
        self.vi_keys.clear();
        if !self.vi_on || self.shots.is_some() || self.tab != Tab::Edit {
            return;
        }
        let Some(id) = self.selected else { return };
        if ctx.memory(|m| m.focused()) != Some(editor::body_id(id)) {
            return;
        }
        let insert = self.vi.is_insert();
        let mut keys = Vec::new();
        raw.events.retain(|e| match e {
            Event::Text(t) => {
                keys.extend(t.chars().map(ViKey::Char));
                false
            }
            Event::Key { key, pressed, modifiers, .. } => {
                let plain = modifiers.is_none() || *modifiers == egui::Modifiers::SHIFT;
                let ctrl = modifiers.ctrl && !modifiers.alt && !modifiers.shift;
                let k = match key {
                    Key::Escape => Some(ViKey::Esc),
                    Key::OpenBracket if ctrl => Some(ViKey::Esc),
                    Key::Enter if plain => Some(ViKey::Enter),
                    Key::Backspace if modifiers.is_none() => Some(ViKey::Backspace),
                    Key::R if ctrl && !insert => Some(ViKey::Ctrl('r')),
                    Key::F if ctrl && insert => return false,
                    Key::F if ctrl => Some(ViKey::Ctrl('f')),
                    Key::B if ctrl && !insert => Some(ViKey::Ctrl('b')),
                    Key::D if ctrl && !insert => Some(ViKey::Ctrl('d')),
                    Key::U if ctrl && !insert => Some(ViKey::Ctrl('u')),
                    Key::E if ctrl && !insert => Some(ViKey::Ctrl('e')),
                    Key::Y if ctrl && !insert => Some(ViKey::Ctrl('y')),
                    Key::ArrowLeft if !insert && plain => Some(ViKey::Left),
                    Key::ArrowRight if !insert && plain => Some(ViKey::Right),
                    Key::ArrowUp if !insert && plain => Some(ViKey::Up),
                    Key::ArrowDown if !insert && plain => Some(ViKey::Down),
                    _ => None,
                };
                if let Some(k) = k {
                    if *pressed {
                        keys.push(k);
                    }
                    return false;
                }
                insert || modifiers.command || modifiers.ctrl || modifiers.mac_cmd
            }
            Event::Ime(_) => insert,
            _ => true,
        });
        self.vi_keys.extend(keys);
    }

    /// Do what vi asked for last frame.
    pub(super) fn vi_effects(&mut self, ctx: &egui::Context) {
        for e in std::mem::take(&mut self.vi_effects) {
            match e {
                crate::vi::Effect::Save => {
                    self.save(false);
                }
                crate::vi::Effect::Leave => {
                    if self.focus.is_some() {
                        self.toggle_focus(ctx);
                    }
                }
                crate::vi::Effect::Escape => {
                    if self.focus.is_some() && self.esc_twice(ctx) {
                        self.toggle_focus(ctx);
                    }
                }
                crate::vi::Effect::Copy(text) => ctx.copy_text(text),
                crate::vi::Effect::Message(m) => self.message = m,
                // The editor scrolls as soon as vi asks.
                crate::vi::Effect::View(_) => {}
            }
        }
    }

    /// Note an Esc, and whether it's the second of two in quick succession.
    pub(super) fn esc_twice(&mut self, ctx: &egui::Context) -> bool {
        let now = ctx.input(|i| i.time);
        let twice = now - self.vi_esc_at < ESC_TWICE_SECS;
        self.vi_esc_at = if twice { f64::NEG_INFINITY } else { now };
        // Repaint when the window closes, to clear "Esc again" in the corner.
        ctx.request_repaint_after_secs(ESC_TWICE_SECS as f32);
        twice
    }

    /// Whether an Esc is waiting for a second one.
    pub(super) fn esc_pending(&self, ctx: &egui::Context) -> bool {
        ctx.input(|i| i.time) - self.vi_esc_at < ESC_TWICE_SECS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::text_edit::TextEditState;

    /// Real key events through the input hook and the editor, as a keyboard
    /// sends them, with the clock at `time`.
    fn frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>, time: f64) -> Vec<egui::Event> {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
            events,
            time: Some(time),
            ..Default::default()
        };
        app.vi_capture(ctx, &mut raw);
        let passed = raw.events.clone();
        let mut out = ctx.run_ui(raw, |ui| {
            app.vi_effects(ui.ctx());
            app.history_shortcuts(ui.ctx());
            app.edit_tab(ui, None);
        });
        out.textures_delta.clear();
        passed
    }

    fn key(key: Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    /// An app with vi keys on and the text focused, in Normal mode.
    fn focused(text: &str) -> (egui::Context, App) {
        let ctx = egui::Context::default();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        app.launcher = false;
        app.vi_on = true;
        app.book.roots[0].body = text.into();
        let id = app.book.roots[0].id;
        app.selected = Some(id);
        frame(&ctx, &mut app, vec![], 0.0);
        ctx.memory_mut(|m| m.request_focus(editor::body_id(id)));
        frame(&ctx, &mut app, vec![], 0.0);
        // Focus puts the cursor at the end; start from the top.
        frame(&ctx, &mut app, vec![egui::Event::Text("gg".into())], 0.0);
        assert_eq!(cursor(&ctx, &app), 0);
        (ctx, app)
    }

    fn cursor(ctx: &egui::Context, app: &App) -> usize {
        let id = editor::body_id(app.book.roots[0].id);
        TextEditState::load(ctx, id).unwrap().cursor.char_range().unwrap().primary.index.0
    }

    #[test]
    fn braces_typed_on_the_keyboard_jump_paragraphs() {
        // Paragraphs with blank lines between them: each press reaches the
        // next paragraph's text, not the blank line before it.
        let text = "One para.\n\nTwo para.\n\nThree.";
        let (ctx, mut app) = focused(text);
        let brace = |c: &str, k| vec![key(k, egui::Modifiers::SHIFT), egui::Event::Text(c.into())];
        frame(&ctx, &mut app, brace("}", Key::CloseBracket), 0.1);
        assert_eq!(cursor(&ctx, &app), 11);
        frame(&ctx, &mut app, brace("}", Key::CloseBracket), 0.2);
        assert_eq!(cursor(&ctx, &app), 22);
        frame(&ctx, &mut app, brace("{", Key::OpenBracket), 0.3);
        assert_eq!(cursor(&ctx, &app), 11);
        assert_eq!(app.book.roots[0].body, text, "nothing typed");
    }

    #[test]
    fn braces_jump_whole_hard_wrapped_paragraphs() {
        // Enter at the end of every line, blank lines between paragraphs.
        let text = "One a\nOne b\nOne c\n\nTwo a\nTwo b\n\nThree.";
        let (ctx, mut app) = focused(text);
        let brace = |c: &str, k| vec![key(k, egui::Modifiers::SHIFT), egui::Event::Text(c.into())];
        frame(&ctx, &mut app, brace("}", Key::CloseBracket), 0.1);
        assert_eq!(cursor(&ctx, &app), 19, "past all of the first paragraph");
        frame(&ctx, &mut app, brace("}", Key::CloseBracket), 0.2);
        assert_eq!(cursor(&ctx, &app), 32);
        frame(&ctx, &mut app, brace("{", Key::OpenBracket), 0.3);
        assert_eq!(cursor(&ctx, &app), 19);
    }

    #[test]
    fn the_manuscript_stays_editable_after_a_vi_limit() {
        let (ctx, mut app) = focused("one");
        let typed = |app: &mut App, t: &str, time| frame(&ctx, app, vec![egui::Event::Text(t.into())], time);
        // A macro that doubles itself until the replay limit stops it.
        typed(&mut app, "qaq", 0.1);
        typed(&mut app, "qaix", 0.2);
        frame(&ctx, &mut app, vec![key(Key::Escape, egui::Modifiers::NONE)], 0.3);
        typed(&mut app, "@a@aq", 0.4);
        typed(&mut app, "@a", 0.5);
        frame(&ctx, &mut app, vec![], 0.6);
        assert!(app.message.starts_with("Stopped"), "{}", app.message);
        let after = app.book.roots[0].body.clone();
        assert!(after.len() > "xone".len(), "the macro ran up to the limit");
        // A paste over the size limit changes nothing.
        typed(&mut app, "yy100000p", 0.7);
        frame(&ctx, &mut app, vec![], 0.8);
        assert!(app.message.starts_with("Not pasted"), "{}", app.message);
        assert_eq!(app.book.roots[0].body, after);
        // Typing still reaches the text.
        typed(&mut app, "ggIok ", 0.9);
        frame(&ctx, &mut app, vec![key(Key::Escape, egui::Modifiers::NONE)], 1.0);
        assert!(app.book.roots[0].body.starts_with("ok "), "{}", app.book.roots[0].body);
        assert!(app.dirty);
    }

    #[test]
    fn ctrl_f_pages_down_and_never_reaches_find() {
        let ctrl = egui::Modifiers { ctrl: true, command: !cfg!(target_os = "macos"), ..Default::default() };
        let (ctx, mut app) = focused("one\ntwo\nthree");
        let passed = frame(&ctx, &mut app, vec![key(Key::F, ctrl)], 0.1);
        assert!(passed.is_empty(), "Find's shortcut never sees Ctrl-f");
        assert_eq!(cursor(&ctx, &app), 8, "a page is more than this text: the last line");
        frame(&ctx, &mut app, vec![key(Key::B, ctrl)], 0.2);
        assert_eq!(cursor(&ctx, &app), 0);
        assert!(!app.find.open);
        // In Insert mode Ctrl-f does nothing at all.
        frame(&ctx, &mut app, vec![egui::Event::Text("i".into())], 0.3);
        let passed = frame(&ctx, &mut app, vec![key(Key::F, ctrl)], 0.4);
        assert!(passed.is_empty());
        assert_eq!(app.book.roots[0].body, "one\ntwo\nthree");
    }

    /// Undo in a newly opened book never brings back text from the book
    /// before it, though section ids start at 1 in every book.
    #[test]
    fn undo_never_reaches_into_the_previous_book() {
        let cmd = egui::Modifiers::COMMAND;
        let typed = |s: &str| vec![egui::Event::Text(s.into())];
        for (vi, undo) in [(true, "u"), (true, "ctrl-z"), (false, "ctrl-z")] {
            let (ctx, mut app) = focused("alpha one");
            frame(&ctx, &mut app, typed("dw"), 0.1);
            frame(&ctx, &mut app, vec![], 1.5);
            assert_eq!(app.book.roots[0].body, "one");
            let mut other = crate::model::Book::default();
            other.add_child(None, "Opening");
            other.roots[0].body = "beta two".into();
            assert_eq!(other.roots[0].id, app.book.roots[0].id, "the clash this guards against");
            app.load_book(other, None);
            app.vi_on = vi;
            let id = app.book.roots[0].id;
            frame(&ctx, &mut app, vec![], 2.0);
            ctx.memory_mut(|m| m.request_focus(editor::body_id(id)));
            frame(&ctx, &mut app, vec![], 2.1);
            let keys = if undo == "u" { typed("u") } else { vec![key(Key::Z, cmd)] };
            frame(&ctx, &mut app, keys, 2.2);
            frame(&ctx, &mut app, vec![], 2.3);
            assert_eq!(app.book.roots[0].body, "beta two", "vi {vi}, {undo}");
        }
    }

    /// A section added after undoing an add gets a new id, so it doesn't
    /// inherit the undone section's text history.
    #[test]
    fn a_new_section_after_undoing_an_add_starts_with_no_history() {
        let cmd = egui::Modifiers::COMMAND;
        let (ctx, mut app) = focused("first");
        app.vi_on = false;
        app.apply(crate::app::OutlineAction::AddRoot);
        let undone = app.selected.unwrap();
        frame(&ctx, &mut app, vec![], 1.0);
        ctx.memory_mut(|m| m.request_focus(editor::body_id(undone)));
        frame(&ctx, &mut app, vec![], 1.1);
        frame(&ctx, &mut app, vec![egui::Event::Text("secret draft".into())], 1.2);
        frame(&ctx, &mut app, vec![], 3.0);
        assert_eq!(app.book.find(undone).unwrap().body, "secret draft");
        app.undo_outline();
        assert_eq!(app.book.find(undone).unwrap().body, "secret draft");
        app.book.find_mut(undone).unwrap().body.clear();
        app.undo_outline();
        assert!(app.book.find(undone).is_none());
        let added = app.book.add_child(None, "New").unwrap();
        assert_ne!(added, undone, "ids aren't reused");
        app.selected = Some(added);
        frame(&ctx, &mut app, vec![], 4.0);
        ctx.memory_mut(|m| m.request_focus(editor::body_id(added)));
        frame(&ctx, &mut app, vec![], 4.1);
        frame(&ctx, &mut app, vec![key(Key::Z, cmd)], 4.2);
        frame(&ctx, &mut app, vec![], 4.3);
        assert_eq!(app.book.find(added).unwrap().body, "");
    }

    #[test]
    fn z_places_the_cursor_row_and_ctrl_e_keeps_the_cursor_on_screen() {
        let ctrl = egui::Modifiers { ctrl: true, command: !cfg!(target_os = "macos"), ..Default::default() };
        let text = (1..=200).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let start_of = |n: usize| text.match_indices('\n').nth(n - 2).unwrap().0 + 1;
        let (ctx, mut app) = focused(&text);
        let mut t = 0.0;
        let mut keys = |app: &mut App, events: Vec<egui::Event>| {
            t += 0.1;
            let passed = frame(&ctx, app, events, t);
            // The cursor is brought on screen in the frame after a scroll.
            frame(&ctx, app, vec![], t + 0.05);
            passed
        };
        let typed = |s: &str| vec![egui::Event::Text(s.into())];
        // `zt` puts paragraph 100 at the top, so scrolling a row pushes the
        // cursor down to the next one.
        keys(&mut app, typed("100zt"));
        assert_eq!(cursor(&ctx, &app), start_of(100));
        let passed = keys(&mut app, vec![key(Key::E, ctrl)]);
        assert!(passed.is_empty(), "Ctrl-e never reaches the app");
        assert_eq!(cursor(&ctx, &app), start_of(101));
        // Centred, a row either way leaves it where it is.
        keys(&mut app, typed("zz"));
        keys(&mut app, vec![key(Key::E, ctrl)]);
        keys(&mut app, vec![key(Key::Y, ctrl)]);
        assert_eq!(cursor(&ctx, &app), start_of(101));
        // `zb` puts it at the bottom, so Ctrl-y pulls it up a row.
        keys(&mut app, typed("zb"));
        keys(&mut app, vec![key(Key::Y, ctrl)]);
        assert_eq!(cursor(&ctx, &app), start_of(100));
        // The page runs on past the end, so `zt` lifts the last paragraph
        // to the top, nearly a screen further down than `zb` leaves it.
        let offset = |app: &mut App| {
            frame(&ctx, app, vec![], 9.0);
            ctx.data(|d| d.get_temp::<f32>(editor::vi_scroll_id().with("offset"))).unwrap()
        };
        keys(&mut app, typed("Gzb"));
        let bottom = offset(&mut app);
        keys(&mut app, typed("zt"));
        let top = offset(&mut app);
        assert!(top - bottom > 500.0, "zt at the end scrolls on: {bottom} then {top}");
        // Scrolling up a few rows leaves the cursor on it.
        keys(&mut app, typed("5"));
        keys(&mut app, vec![key(Key::Y, ctrl)]);
        assert_eq!(cursor(&ctx, &app), start_of(200));
        // `z.` centres it, halfway between.
        keys(&mut app, typed("z."));
        let middle = offset(&mut app);
        assert!((middle - (top + bottom) / 2.0).abs() < 50.0, "{bottom} {middle} {top}");
        assert_eq!(app.book.roots[0].body, text, "nothing typed");
    }

    #[test]
    fn esc_leaves_focus_mode_only_when_pressed_twice_quickly() {
        let (ctx, mut app) = focused("one");
        app.focus = Some(crate::app::focus::Focus::for_screenshot());
        let esc = || vec![key(Key::Escape, egui::Modifiers::NONE)];
        // vi reports each Esc in one frame and the app acts on it in the next.
        frame(&ctx, &mut app, esc(), 1.0);
        frame(&ctx, &mut app, vec![], 1.05);
        assert!(app.focus.is_some(), "one Esc stays");
        assert!(app.esc_pending(&ctx));
        frame(&ctx, &mut app, esc(), 3.0);
        frame(&ctx, &mut app, vec![], 3.05);
        assert!(app.focus.is_some(), "two slow ones stay");
        frame(&ctx, &mut app, esc(), 3.3);
        frame(&ctx, &mut app, vec![], 3.35);
        assert!(app.focus.is_none(), "two quick ones leave");
    }

    #[test]
    fn vi_shortcuts_and_menu_share_formatted_text_history() {
        let (ctx, mut app) = focused("**café** noir");
        let cmd = egui::Modifiers::COMMAND;
        let text = |s: &str| vec![egui::Event::Text(s.into())];
        let mut ctrl = egui::Modifiers::CTRL;
        ctrl.command = !cfg!(target_os = "macos");
        frame(&ctx, &mut app, text("x"), 0.1);
        assert_eq!(app.book.roots[0].body, "**afé** noir");
        frame(&ctx, &mut app, vec![key(Key::Z, cmd)], 0.2);
        assert_eq!(app.book.roots[0].body, "**café** noir");
        frame(&ctx, &mut app, vec![key(Key::R, ctrl)], 0.3);
        assert_eq!(app.book.roots[0].body, "**afé** noir");
        app.menu_history(&ctx, true);
        assert_eq!(app.book.roots[0].body, "**café** noir");
        frame(&ctx, &mut app, vec![key(Key::Z, cmd | egui::Modifiers::SHIFT)], 0.4);
        assert_eq!(app.book.roots[0].body, "**afé** noir");
        frame(&ctx, &mut app, text("u"), 0.5);
        assert_eq!(app.book.roots[0].body, "**café** noir");
        app.vi_on = false;
        frame(&ctx, &mut app, text("A"), 0.6);
        let branched = app.book.roots[0].body.clone();
        assert_ne!(branched, "**café** noir");
        app.menu_history(&ctx, false);
        assert_eq!(app.book.roots[0].body, branched);
        app.vi_on = true;
        frame(&ctx, &mut app, text("u"), 0.7);
        assert_eq!(app.book.roots[0].body, "**café** noir");
    }

    #[test]
    fn history_survives_section_switches_and_leaves_outline_alone() {
        let (ctx, mut app) = focused("first");
        let first = app.selected.unwrap();
        let typed = |s: &str| vec![egui::Event::Text(s.into())];
        frame(&ctx, &mut app, typed("x"), 0.1);
        app.apply(crate::app::OutlineAction::AddRoot);
        let second = app.selected.unwrap();
        let switch = |app: &mut App, id, t| {
            app.selected = Some(id);
            frame(&ctx, app, vec![], t);
            ctx.memory_mut(|m| m.request_focus(editor::body_id(id)));
            frame(&ctx, app, vec![], t + 0.01);
        };
        switch(&mut app, second, 0.2);
        app.vi_on = false;
        frame(&ctx, &mut app, typed("sec"), 0.3);
        frame(&ctx, &mut app, typed("ond"), 0.4);
        assert_eq!(app.book.find(second).unwrap().body, "second");
        switch(&mut app, first, 0.5);
        frame(&ctx, &mut app, vec![key(Key::Z, egui::Modifiers::COMMAND)], 0.6);
        assert_eq!(app.book.find(first).unwrap().body, "first");
        assert_eq!(app.book.find(second).unwrap().body, "second");
        switch(&mut app, second, 0.7);
        app.vi_on = true;
        frame(&ctx, &mut app, typed("u"), 0.8);
        assert_eq!(app.book.find(second).unwrap().body, "");
        app.menu_history(&ctx, true);
        assert_eq!(app.book.roots.len(), 2);
        assert_eq!(app.undo.len(), 1);
        app.menu_history(&ctx, false);
        assert_eq!(app.book.find(second).unwrap().body, "second");
    }

    #[test]
    fn vi_insert_groups_keys_and_new_edits_discard_redo() {
        let (ctx, mut app) = focused("draft");
        let text = |s: &str| vec![egui::Event::Text(s.into())];
        frame(&ctx, &mut app, text("iNew "), 0.1);
        frame(&ctx, &mut app, vec![key(Key::Escape, egui::Modifiers::NONE)], 0.2);
        assert_eq!(app.book.roots[0].body, "New draft");
        app.menu_history(&ctx, true);
        assert_eq!(app.book.roots[0].body, "draft");
        frame(&ctx, &mut app, text("i"), 0.21);
        frame(&ctx, &mut app, vec![key(Key::Escape, egui::Modifiers::NONE)], 0.22);
        app.menu_history(&ctx, false);
        assert_eq!(app.book.roots[0].body, "New draft");
        app.menu_history(&ctx, true);
        frame(&ctx, &mut app, text("x"), 0.3);
        app.menu_history(&ctx, false);
        assert_eq!(app.book.roots[0].body, "raft");
    }

    #[test]
    fn spelling_replacement_can_be_undone_from_vi_and_redone_from_menu() {
        let (ctx, mut app) = focused("**teh** train");
        let id = app.selected.unwrap();
        app.replace_spelling(id, 2..5, "the");
        assert_eq!(app.book.roots[0].body, "**the** train");
        app.dirty = false;
        frame(&ctx, &mut app, vec![egui::Event::Text("u".into())], 0.1);
        assert_eq!(app.book.roots[0].body, "**teh** train");
        assert!(app.dirty);
        app.menu_history(&ctx, false);
        assert_eq!(app.book.roots[0].body, "**the** train");
    }
}
