//! Route platform undo shortcuts to the active manuscript. Other text
//! fields retain egui's own handling. Outline undo is always explicit.
use super::{App, Side, Tab};
use crate::{editor, model::NodeId};
use eframe::egui::{self, Event, Key, Modifiers};

fn direction(event: &Event) -> Option<bool> {
    let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if modifiers.matches_logically(Modifiers::COMMAND | Modifiers::SHIFT) && *key == Key::Z
        || modifiers.matches_logically(Modifiers::COMMAND) && *key == Key::Y
    {
        Some(false)
    } else if modifiers.matches_logically(Modifiers::COMMAND) && *key == Key::Z {
        Some(true)
    } else {
        None
    }
}

impl App {
    fn history_target(&self, ctx: &egui::Context) -> Option<NodeId> {
        if self.launcher || (self.side != Side::Text && self.focus.is_none()) {
            return None;
        }
        let focus = ctx.memory(|m| m.focused());
        if self.tab == Tab::Format && focus.is_none() {
            return self.format_selection.map(|s| s.section).or(self.format_history);
        }
        let id = self.selected?;
        (self.tab == Tab::Edit
            && self.front.is_none()
            && (focus == Some(editor::body_id(id)) || (focus.is_none() && self.last_focus == Some(id))))
        .then_some(id)
    }

    pub(super) fn history_shortcuts(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.events.iter().any(|e| direction(e).is_some())) {
            return;
        }
        let Some(id) = self.history_target(ctx) else { return };
        let mut steps = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                if let Some(back) = direction(e) {
                    steps.push(back);
                    false
                } else {
                    true
                }
            })
        });
        for back in steps {
            self.step_text(id, back);
        }
    }

    pub(super) fn menu_history(&mut self, ctx: &egui::Context, back: bool) {
        // Some platforms deliver both a native menu action and its keystroke.
        ctx.input_mut(|i| i.events.retain(|e| direction(e) != Some(back)));
        if let Some(id) = self.history_target(ctx) {
            self.step_text(id, back);
        } else if ctx.memory(|m| m.focused().is_some()) {
            ctx.input_mut(|i| {
                i.events.push(Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: if back {
                        Modifiers::COMMAND
                    } else {
                        Modifiers::COMMAND | Modifiers::SHIFT
                    },
                })
            });
        }
    }

    pub(super) fn step_text(&mut self, id: NodeId, back: bool) {
        let Some(node) = self.book.find_mut(id) else { return };
        if editor::history::step(&self.ctx, node, back) {
            self.dirty = true;
            self.vi_shown = None;
            self.vi_layout = None;
            if self.vi_on {
                self.vi.cancel_command();
            }
            self.format_selection = None;
            if self.tab == Tab::Format {
                self.format_history = Some(id);
            }
            self.check_memo = None;
            self.ctx.request_repaint();
        }
    }
}
