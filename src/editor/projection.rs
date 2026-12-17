//! The text edit sees manuscript characters. The book still stores its inline markup.

use crate::format::{self, InlineStyle, Style};
use eframe::egui::{self, TextBuffer, text::CharIndex};
use std::{any::TypeId, cell::RefCell, collections::VecDeque, ops::Range};

#[derive(Clone, Copy)]
struct Character {
    start: usize,
    end: usize,
    style: Style,
    value: char,
}

pub(super) struct Projection {
    pub visible: String,
    characters: Vec<Character>,
    pub hidden: Vec<Range<usize>>,
}

impl Projection {
    pub fn new(source: &str) -> Self {
        let spans = format::spans(source);
        let hidden = hidden_markers(source, &spans);
        let mut visible = String::with_capacity(source.len());
        let mut characters = Vec::new();
        let mut markers = hidden.iter().peekable();
        for (range, style) in spans {
            for (offset, value) in source[range.clone()].char_indices() {
                let start = range.start + offset;
                while markers.peek().is_some_and(|r| r.end <= start) {
                    markers.next();
                }
                if markers.peek().is_some_and(|r| r.contains(&start)) {
                    continue;
                }
                visible.push(value);
                characters.push(Character {
                    start,
                    end: start + value.len_utf8(),
                    style,
                    value,
                });
            }
        }
        Self {
            visible,
            characters,
            hidden,
        }
    }

    pub fn visible_index(&self, source_byte: usize) -> usize {
        self.characters.partition_point(|c| c.start < source_byte)
    }

    pub fn source_start(&self, index: usize, len: usize) -> usize {
        self.characters.get(index).map_or(len, |c| c.start)
    }

    pub fn source_end(&self, index: usize) -> usize {
        index
            .checked_sub(1)
            .and_then(|i| self.characters.get(i))
            .map_or(0, |c| c.end)
    }

    fn preceding(&self, index: usize) -> Option<Character> {
        index
            .checked_sub(1)
            .and_then(|i| self.characters.get(i).copied())
    }
}

pub(super) fn hidden_markers(source: &str, spans: &[(Range<usize>, Style)]) -> Vec<Range<usize>> {
    let mut hidden = Vec::new();
    let mut opened: [Option<Range<usize>>; 3] = [None, None, None];
    let mut line_start = 0;
    let mut line_end = source.find('\n').unwrap_or(source.len());
    let mut prefix_end = format::paragraph_prefix_len(source);
    for (range, style) in spans {
        while range.start > line_end && line_end < source.len() {
            line_start = line_end + 1;
            line_end = source[line_start..]
                .find('\n')
                .map_or(source.len(), |n| line_start + n);
            prefix_end = line_start + format::paragraph_prefix_len(&source[line_start..]);
            opened = [None, None, None];
        }
        if !style.marker || style.note || format::is_scene_break(&source[line_start..line_end]) {
            continue;
        }
        let mut start = range.start.max(prefix_end);
        while start < range.end {
            let marker = InlineStyle::ALL
                .into_iter()
                .find(|m| source[start..range.end].starts_with(m.marker()));
            let Some(marker) = marker else { break };
            let end = start + marker.marker().len();
            let token = start..end;
            if let Some(open) = opened[marker as usize].take() {
                hidden.push(open);
                hidden.push(token);
            } else {
                opened[marker as usize] = Some(token);
            }
            start = end;
        }
    }
    hidden.sort_unstable_by_key(|range| range.start);
    hidden
}

/// Wordmill keeps an additional bounded set of undo snapshots to restore the
/// formatting that is absent from egui's visible-text undo snapshots.
#[derive(Clone, Default)]
pub(super) struct UndoSnapshots(VecDeque<(String, String)>);

impl UndoSnapshots {
    pub fn first_source(mut self) -> Option<String> {
        self.0.pop_front().map(|(_, source)| source)
    }
}

pub(super) struct Buffer<'a> {
    pub projection: Projection,
    source: &'a RefCell<String>,
    pub undo: UndoSnapshots,
}

fn inline(style: Style) -> Style {
    if style.note {
        Style::default()
    } else {
        Style {
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
            ..Style::default()
        }
    }
}

fn combine(a: Style, b: Style) -> Style {
    Style {
        bold: a.bold || b.bold,
        italic: a.italic || b.italic,
        underline: a.underline || b.underline,
        ..Style::default()
    }
}

impl<'a> Buffer<'a> {
    pub fn new(source: &'a RefCell<String>, undo: UndoSnapshots) -> Self {
        let projection = Projection::new(&source.borrow());
        Self {
            projection,
            source,
            undo,
        }
    }

    fn remember(&mut self) {
        let source = self.source.borrow();
        if self
            .undo
            .0
            .back()
            .is_some_and(|(visible, raw)| visible == &self.projection.visible && raw == &*source)
        {
            return;
        }
        if self.undo.0.len() >= 32 {
            self.undo.0.pop_front();
        }
        self.undo
            .0
            .push_back((self.projection.visible.clone(), source.clone()));
    }

    fn splice(&mut self, range: Range<usize>, insertion: &str) -> usize {
        let len = self.projection.characters.len();
        let start = range.start.min(len);
        let end = range.end.min(len);
        if start == end && insertion.is_empty() {
            return 0;
        }
        self.remember();
        let mut raw = self.source.borrow_mut();
        let left = self.projection.preceding(start);
        let right = self.projection.characters.get(end).copied();
        let raw_start = left.map_or(0, |c| c.end);
        let raw_end = right.map_or(raw.len(), |c| c.start);
        let inserted = Projection::new(insertion);
        let original = &raw[raw_start..raw_end];
        let left_style = left
            .filter(|c| c.value != '\n')
            .map_or_else(Style::default, |c| inline(c.style));
        let right_style = right
            .filter(|c| c.value != '\n')
            .map_or_else(Style::default, |c| inline(c.style));
        let contains_hidden = self
            .projection
            .hidden
            .iter()
            .any(|r| r.start < raw_end && raw_start < r.end);
        let in_note = left.is_some_and(|c| c.style.note) && right.is_some_and(|c| c.style.note);
        if in_note
            || (!contains_hidden
                && inserted.hidden.is_empty()
                && (!original.contains('\n')
                    || left_style == Style::default() && right_style == Style::default())
                && (!insertion.contains('\n')
                    || left_style == Style::default() && right_style == Style::default()))
        {
            raw.replace_range(raw_start..raw_end, insertion);
        } else {
            let inherited = combine(left_style, right_style);
            let mut style = left_style;
            let mut replacement = String::new();
            for character in &inserted.characters {
                let next = if matches!(character.value, '\n' | '\r') || character.style.note {
                    Style::default()
                } else {
                    combine(inherited, inline(character.style))
                };
                format::write_inline_transition(&mut replacement, style, next);
                replacement.push(character.value);
                style = next;
            }
            format::write_inline_transition(&mut replacement, style, right_style);
            raw.replace_range(raw_start..raw_end, &replacement);
        }
        self.projection = Projection::new(&raw);
        inserted.visible.chars().count()
    }
}

impl TextBuffer for Buffer<'_> {
    fn is_mutable(&self) -> bool {
        true
    }
    fn as_str(&self) -> &str {
        &self.projection.visible
    }
    fn type_id(&self) -> TypeId {
        TypeId::of::<Buffer<'static>>()
    }

    fn insert_text(&mut self, text: &str, index: CharIndex) -> usize {
        self.splice(index.0..index.0, text)
    }

    fn delete_char_range(&mut self, range: Range<CharIndex>) {
        self.splice(range.start.0..range.end.0, "");
    }

    fn replace_with(&mut self, visible: &str) {
        let original = self
            .undo
            .0
            .iter()
            .rev()
            .find(|(text, _)| text == visible)
            .map(|(_, raw)| raw.clone());
        if let Some(original) = original {
            self.remember();
            self.projection = Projection::new(&original);
            *self.source.borrow_mut() = original;
        } else {
            let current = &self.projection.visible;
            let prefix = current
                .chars()
                .zip(visible.chars())
                .take_while(|(a, b)| a == b)
                .count();
            let old_len = current.chars().count();
            let new_len = visible.chars().count();
            let suffix = current
                .chars()
                .rev()
                .zip(visible.chars().rev())
                .take(old_len.min(new_len) - prefix)
                .take_while(|(a, b)| a == b)
                .count();
            let byte_at = |index| {
                visible
                    .char_indices()
                    .nth(index)
                    .map_or(visible.len(), |(byte, _)| byte)
            };
            self.splice(
                prefix..old_len - suffix,
                &visible[byte_at(prefix)..byte_at(new_len - suffix)],
            );
        }
    }
}

pub(super) fn load_history(ctx: &egui::Context, id: egui::Id) -> UndoSnapshots {
    ctx.data_mut(|data| data.remove_temp(id.with("markup-undo")))
        .unwrap_or_default()
}

pub(super) fn store_history(ctx: &egui::Context, id: egui::Id, undo: UndoSnapshots) {
    ctx.data_mut(|data| data.insert_temp(id.with("markup-undo"), undo));
}
