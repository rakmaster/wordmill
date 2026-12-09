//! vi keys: taking them from egui before the editor runs, and carrying out
//! what vi asks the app to do.

use eframe::egui::{self, Key};
use crate::editor;
use super::{App, Tab};

impl App {
    /// With vi keys on and the text focused, take the keys vi handles before
    /// egui sees them. In Insert mode that's typing, Enter, Backspace and
    /// Esc; elsewhere it's every key but shortcuts, so letters are commands.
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
                crate::vi::Effect::Copy(text) => ctx.copy_text(text),
                crate::vi::Effect::Message(m) => self.message = m,
            }
        }
    }
}
