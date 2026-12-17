//! Session-only history for section bodies. Store the source (including
//! markup), with the cursor expressed in visible characters.
use super::{PendingInline, Projection, body_id};
use crate::model::{Node, NodeId};
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use std::collections::VecDeque;

#[derive(Default, Clone)]
pub(crate) struct History {
    undo: VecDeque<(String, usize)>,
    redo: Vec<(String, usize)>,
    typing: Option<(f64, usize)>,
}

impl History {
    pub fn save(&mut self, text: String, at: usize) {
        self.typing = None;
        self.redo.clear();
        if self.undo.back().is_some_and(|(s, _)| *s == text) {
            return;
        }
        self.undo.push_back((text, at));
        if self.undo.len() > 100 {
            self.undo.pop_front();
        }
    }

    pub fn step(&mut self, text: &mut String, at: usize, back: bool) -> Option<usize> {
        self.typing = None;
        let (previous, pos) = if back { self.undo.pop_back()? } else { self.redo.pop()? };
        let current = (std::mem::replace(text, previous), at);
        if back {
            self.redo.push(current);
        } else {
            self.undo.push_back(current);
        }
        Some(pos)
    }
}

pub fn clear(ctx: &egui::Context, section: NodeId) {
    let id = body_id(section);
    ctx.data_mut(|d| {
        d.remove::<History>(id);
        d.remove::<TextEditState>(id);
        d.remove::<PendingInline>(id.with("pending_inline"));
    });
}

pub(super) fn take(ctx: &egui::Context, id: egui::Id) -> History {
    ctx.data_mut(|d| d.remove_temp(id)).unwrap_or_default()
}

pub(super) fn put(ctx: &egui::Context, id: egui::Id, history: History) {
    ctx.data_mut(|d| d.insert_temp(id, history));
}

pub(super) fn cursor(ctx: &egui::Context, id: egui::Id) -> usize {
    TextEditState::load(ctx, id)
        .and_then(|s| s.cursor.char_range())
        .map_or(0, |r| r.primary.index.0)
}

pub fn record(ctx: &egui::Context, section: NodeId, before: String) {
    let id = body_id(section);
    record_edit(ctx, id, before, cursor(ctx, id), false);
}

pub(super) fn record_edit(ctx: &egui::Context, id: egui::Id, before: String, at: usize, typing: bool) {
    let mut h = take(ctx, id);
    let now = ctx.input(|i| i.time);
    if !typing || !h.typing.is_some_and(|(time, end)| now - time < 0.75 && end == at) {
        h.save(before, at);
    }
    h.typing = typing.then(|| (now, cursor(ctx, id)));
    put(ctx, id, h);
}

pub fn step(ctx: &egui::Context, node: &mut Node, back: bool) -> bool {
    let id = body_id(node.id);
    let mut h = take(ctx, id);
    let pos = h.step(&mut node.body, cursor(ctx, id), back);
    put(ctx, id, h);
    let Some(pos) = pos else { return false };
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    state.clear_undoer();
    let pos = pos.min(Projection::new(&node.body).visible.chars().count());
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(pos))));
    state.store(ctx, id);
    ctx.data_mut(|d| d.remove::<PendingInline>(id.with("pending_inline")));
    true
}
