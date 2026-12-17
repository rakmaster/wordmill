//! Selection and manuscript commands for the paginated Format view.

use super::App;
use crate::{
    editor::{self, FormatCmd, FormattingState},
    model::NodeId,
    pages,
};
use eframe::egui::{self, Pos2, Rect, pos2};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) struct Selection {
    pub(super) section: NodeId,
    anchor: usize,
    head: usize,
}

impl Selection {
    fn bytes(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    fn chars(self, text: &str) -> Option<Range<usize>> {
        let range = self.bytes();
        Some(text.get(..range.start)?.chars().count()..text.get(..range.end)?.chars().count())
    }

    pub(super) fn paint(
        self,
        painter: &egui::Painter,
        rect: Rect,
        layout: &pages::Layout,
        page: &pages::Page,
        color: egui::Color32,
    ) {
        let selected = self.bytes();
        if selected.is_empty() {
            return;
        }
        for fragment in &page.frags {
            let Some(source) = fragment
                .source
                .as_ref()
                .filter(|source| source.section == self.section)
            else {
                continue;
            };
            let start = source
                .characters
                .partition_point(|byte| byte.end <= selected.start);
            let end = source
                .characters
                .partition_point(|byte| byte.start < selected.end);
            if start >= end {
                continue;
            }
            let origin = fragment.origin(rect, layout);
            let mut index = 0;
            for row in &fragment.galley.rows {
                let row_end = index + row.glyphs.len();
                if fragment.contains_row(row.pos.y) && start < row_end && index < end {
                    let x = |character: usize| {
                        origin.x
                            + row.pos.x
                            + row.x_offset(egui::text::CharIndex(character - index))
                    };
                    let top = origin.y + row.pos.y;
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(x(start.max(index)), top),
                            pos2(x(end.min(row_end)), top + row.size.y),
                        ),
                        0.0,
                        color,
                    );
                }
                index = row_end;
            }
        }
    }
}

pub(super) fn hit(
    rect: Rect,
    layout: &pages::Layout,
    page: &pages::Page,
    point: Pos2,
) -> Option<(NodeId, usize)> {
    for fragment in &page.frags {
        let Some(source) = &fragment.source else {
            continue;
        };
        let origin = fragment.origin(rect, layout);
        let relative = point - origin;
        if !fragment.contains_row(relative.y) {
            continue;
        }
        let cursor = fragment.galley.cursor_from_pos(relative).index.0;
        let byte = source
            .characters
            .get(cursor)
            .map(|range| range.start)
            .or_else(|| source.characters.last().map(|range| range.end));
        if let Some(byte) = byte {
            return Some((source.section, byte));
        }
    }
    None
}

pub(super) fn page_for_selection(layout: &pages::Layout, selection: Selection) -> Option<usize> {
    let byte = selection.bytes().start;
    layout.pages.iter().position(|page| {
        page.frags.iter().any(|fragment| {
            let Some(source) = fragment
                .source
                .as_ref()
                .filter(|source| source.section == selection.section)
            else {
                return false;
            };
            let mut index = 0;
            for row in &fragment.galley.rows {
                let end = index + row.glyphs.len();
                if fragment.contains_row(row.pos.y)
                    && index < end
                    && source
                        .characters
                        .get(index)
                        .zip(source.characters.get(end - 1))
                        .is_some_and(|(first, last)| first.start <= byte && byte < last.end)
                {
                    return true;
                }
                index = end;
            }
            false
        })
    })
}

impl App {
    pub(super) fn begin_page_selection(&mut self, hit: Option<(NodeId, usize)>) {
        self.format_selection = hit.map(|(section, byte)| Selection {
            section,
            anchor: byte,
            head: byte,
        });
    }

    pub(super) fn extend_page_selection(&mut self, (section, byte): (NodeId, usize)) {
        if let Some(selection) = self
            .format_selection
            .as_mut()
            .filter(|selection| selection.section == section)
        {
            selection.head = byte;
        }
    }

    pub(super) fn page_formatting_state(&self) -> Option<FormattingState> {
        let selection = self.format_selection?;
        let body = &self.book.find(selection.section)?.body;
        let range = selection.chars(body)?;
        (!range.is_empty()).then(|| editor::selection_formatting(body, range, None))
    }

    pub(super) fn format_page_selection(&mut self, command: FormatCmd) {
        let Some(selection) = self.format_selection else {
            return;
        };
        let Some(node) = self.book.find(selection.section) else {
            return;
        };
        let Some(range) = selection
            .chars(&node.body)
            .filter(|range| !range.is_empty())
        else {
            return;
        };
        if command == FormatCmd::Note {
            return;
        }
        let mut body = node.body.clone();
        let updated = editor::format_range(&mut body, range, command);
        if body == node.body {
            return;
        }

        let byte = |index| {
            body.char_indices()
                .nth(index)
                .map_or(body.len(), |(byte, _)| byte)
        };
        self.format_selection = Some(Selection {
            section: selection.section,
            anchor: byte(updated.start),
            head: byte(updated.end),
        });
        editor::history::record(&self.ctx, selection.section, node.body.clone());
        self.format_history = Some(selection.section);
        self.book.find_mut(selection.section).unwrap().body = body;
        self.dirty = true;
        self.format_reveal_selection = true;
    }
}
