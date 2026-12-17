//! Outline edits, selection and undo.

use crate::{editor, icons};
use crate::icons::Icon;
use crate::model::{Book, DropPos, Node, NodeId, NodeKind};
use eframe::egui::{Align2, FontId, Sense, Stroke, self, vec2};
use std::collections::HashMap;
use super::{App, Filter, Front, MAX_UNDO, OutlineAction, Row, Side, Tab, labels, outline_rename_id, plot, status};

// Tree edits store only the inverse operation. Moving a section back moves
// its current contents, including any edits made after the move.
pub(super) enum Undo {
    Added(Box<Node>),
    Deleted(Box<Node>, Location),
    Moved(NodeId, NodeId, DropPos),
    Metadata(Box<Book>, Vec<Node>),
    Manuscript(Box<Book>),
}

#[derive(Clone, Copy)]
pub(super) struct Location {
    parent: Option<NodeId>,
    after: Option<NodeId>,
    next: Option<NodeId>,
}

impl Location {
    fn find(nodes: &[Node], parent: Option<NodeId>, id: NodeId) -> Option<Self> {
        let mut after = None;
        for (i, node) in nodes.iter().enumerate() {
            if node.id == id {
                return Some(Self { parent, after, next: nodes.get(i + 1).map(|n| n.id) });
            }
            if let Some(found) = Self::find(&node.children, Some(node.id), id) {
                return Some(found);
            }
            after = Some(node.id);
        }
        None
    }

    // Prefer a sibling. A sole child can go back inside its parent.
    // A sole root has nowhere outside its subtree to move to.
    fn anchor(self) -> Option<(NodeId, DropPos)> {
        self.after.map(|id| (id, DropPos::After))
            .or_else(|| self.next.map(|id| (id, DropPos::Before)))
            .or_else(|| self.parent.map(|id| (id, DropPos::Inside)))
    }
}

// Folding a row is a view change, not an edit to its contents.
fn same_section(original: &mut Node, current: &Node) -> bool {
    fn match_folds(a: &mut Node, b: &Node) {
        a.collapsed = b.collapsed;
        for (left, right) in a.children.iter_mut().zip(&b.children) {
            match_folds(left, right);
        }
    }
    match_folds(original, current);
    original == current
}

// Non-text commands (e.g. changing a status) share the outline stack.
// Carry live text across their snapshots, matching by ID, never by row.
fn keep_text(before: &mut Book, current: &mut Book) {
    fn collect(nodes: &mut [Node], text: &mut HashMap<NodeId, (String, String, String)>) {
        for n in nodes {
            let fields = (std::mem::take(&mut n.title), std::mem::take(&mut n.synopsis), std::mem::take(&mut n.body));
            text.insert(n.id, fields);
            collect(&mut n.children, text);
        }
    }
    fn restore(nodes: &mut [Node], text: &mut HashMap<NodeId, (String, String, String)>) {
        for n in nodes {
            if let Some(fields) = text.remove(&n.id) {
                (n.title, n.synopsis, n.body) = fields;
            }
            restore(&mut n.children, text);
        }
    }
    let mut text = HashMap::new();
    collect(&mut current.roots, &mut text);
    restore(&mut before.roots, &mut text);
}

impl App {
    pub(super) fn snapshot(&mut self) {
        self.record_undo(self.book.clone());
    }

    pub(super) fn record_undo(&mut self, before: Book) {
        self.push_undo(Undo::Metadata(Box::new(before), Vec::new()));
    }

    // Plain-text outline imports append new roots (and can replace the
    // untouched starter chapter). Keep only the new subtrees for comparison.
    pub(super) fn record_import(&mut self, before: Book) {
        let existing: std::collections::HashSet<_> = before.roots.iter().map(|n| n.id).collect();
        let added = self.book.roots.iter().filter(|n| !existing.contains(&n.id)).cloned().collect();
        self.push_undo(Undo::Metadata(Box::new(before), added));
    }

    pub(super) fn manuscript_undo(&mut self, before: Book) {
        self.push_undo(Undo::Manuscript(Box::new(before)));
    }

    fn push_undo(&mut self, entry: Undo) {
        self.undo.push(entry);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    pub(super) fn undo_outline(&mut self) {
        let Some(entry) = self.undo.pop() else { return };
        match entry {
            Undo::Added(mut original) => {
                let Some(current) = self.book.find(original.id) else { return };
                if !same_section(&mut original, current) {
                    self.undo.push(Undo::Added(original));
                    self.message = "Undo stopped to keep edits in the added section.".into();
                    return;
                }
                self.book.remove(original.id);
            }
            Undo::Deleted(node, at) => {
                self.book.insert_node(at.parent, at.after, *node);
            }
            Undo::Moved(id, target, pos) => {
                self.book.move_to(id, target, pos);
            }
            Undo::Metadata(mut before, mut added) => {
                let roots = &self.book.roots;
                let start = roots.len().saturating_sub(added.len());
                if roots.len() < added.len()
                    || !added.iter_mut().zip(&roots[start..]).all(|(a, b)| same_section(a, b))
                {
                    self.undo.push(Undo::Metadata(before, added));
                    self.message = "Undo stopped to keep edits in the imported sections.".into();
                    return;
                }
                keep_text(&mut before, &mut self.book);
                before.keep_ids_after(&self.book);
                self.book = *before;
            }
            Undo::Manuscript(mut before) => {
                crate::editor::forget_text_history(&self.ctx);
                before.keep_ids_after(&self.book);
                self.book = *before;
            }
        }
        self.format_selection = None;
        if self.selected.is_some_and(|s| self.book.find(s).is_none()) {
            self.selected = self.book.roots.first().map(|n| n.id);
        }
        self.scroll_request = self.selected;
        self.dirty = true;
    }

    fn move_section(&mut self, id: NodeId, f: impl FnOnce(&mut Book) -> bool) {
        if let Some((target, pos)) = Location::find(&self.book.roots, None, id).and_then(Location::anchor)
            && f(&mut self.book)
        {
            self.push_undo(Undo::Moved(id, target, pos));
            self.dirty = true;
            self.scroll_request = self.selected;
        }
    }

    pub(super) fn apply(&mut self, a: OutlineAction) {
        match a {
            OutlineAction::Front(f) => self.front = Some(f),
            OutlineAction::Select(id) => {
                self.front = None;
                self.selected = Some(id);
                self.scroll_request = Some(id);
            }
            OutlineAction::Toggle(id) => {
                if let Some(n) = self.book.find_mut(id) {
                    n.collapsed = !n.collapsed;
                }
            }
            OutlineAction::AddRoot => {
                let n = self.book.flatten().len() + 1;
                let new = self.book.add_child(None, &format!("Section {n}"));
                self.select_new(new);
            }
            OutlineAction::AddChild(id) => {
                let new = self.book.add_child(Some(id), "New section");
                self.select_new(new);
            }
            OutlineAction::AddAfter(id) => {
                let new = self.book.add_sibling_after(id, "New section");
                self.select_new(new);
            }
            OutlineAction::Up(id) => self.move_section(id, |b| b.move_up(id)),
            OutlineAction::Down(id) => self.move_section(id, |b| b.move_down(id)),
            OutlineAction::Indent(id) => self.move_section(id, |b| b.indent(id)),
            OutlineAction::Outdent(id) => self.move_section(id, |b| b.outdent(id)),
            OutlineAction::SetKind(id, kind) => self.structural(|b| b.set_kind(id, kind)),
            OutlineAction::SetStatus(id, s) => self.structural(|b| b.set_status(id, s)),
            OutlineAction::Filter(f) => self.outline_filter = f,
            OutlineAction::Open(id) => {
                self.front = None;
                self.selected = Some(id);
                self.scroll_request = Some(id);
                self.side = Side::Text;
                self.tab = Tab::Edit;
            }
            OutlineAction::SetPov(id, p) => self.structural(|b| b.set_pov(id, p)),
            OutlineAction::Appearing(id, who, on) => self.structural(|b| b.set_appearing(id, who, on)),
            OutlineAction::Plot(id, plotline, on) => self.structural(|b| b.set_in_plotline(id, plotline, on)),
            OutlineAction::Label(id, change) => self.structural(|b| match change {
                labels::LabelChange::Add(l) => b.add_label(id, &l),
                labels::LabelChange::Remove(l) => b.remove_label(id, &l),
            }),
            OutlineAction::Rename(id, title) => {
                if let Some(n) = self.book.find_mut(id).filter(|n| n.title != title) {
                    n.title = title;
                    self.dirty = true;
                }
            }
            OutlineAction::Delete(id) => {
                let order = self.book.flatten();
                let idx = order.iter().position(|(i, _, _)| *i == id);
                let Some(at) = Location::find(&self.book.roots, None, id) else { return };
                let Some(node) = self.book.remove(id) else { return };
                self.push_undo(Undo::Deleted(Box::new(node), at));
                self.dirty = true;
                if self.selected.is_some_and(|s| self.book.find(s).is_none()) {
                    let order = self.book.flatten();
                    self.selected = idx
                        .and_then(|i| order.get(i.min(order.len().saturating_sub(1))))
                        .map(|(i, _, _)| *i);
                }
            }
            OutlineAction::Drop(id, target, pos) => self.move_section(id, |b| b.move_to(id, target, pos)),
        }
    }

    fn select_new(&mut self, id: Option<NodeId>) {
        if let Some(id) = id {
            let original = self.book.find(id).expect("just added").clone();
            self.push_undo(Undo::Added(Box::new(original)));
            self.selected = Some(id);
            self.scroll_request = Some(id);
            self.dirty = true;
        }
    }

    pub(super) fn structural(&mut self, f: impl FnOnce(&mut Book) -> bool) {
        let before = self.book.clone();
        if f(&mut self.book) {
            self.record_undo(before);
            self.dirty = true;
            self.scroll_request = self.selected;
        }
    }

    /// The outline rows to show. With a filter, sections that don't match
    /// are still listed, dimmed, so the whole book stays in view and can
    /// still be rearranged.
    fn visible_rows(&self) -> Vec<Row> {
        let order: Vec<NodeId> = self.book.plotlines.iter().map(|p| p.id).collect();
        let walk_ctx = (&order, &self.outline_filter);
        fn walk(
            nodes: &[crate::model::Node],
            depth: usize,
            nums: &HashMap<NodeId, String>,
            ctx: (&Vec<NodeId>, &Filter),
            out: &mut Vec<Row>,
        ) {
            let (order, filter) = ctx;
            for n in nodes {
                out.push(Row {
                    id: n.id,
                    depth,
                    title: n.title.clone(),
                    synopsis: n.synopsis.clone(),
                    has_children: !n.children.is_empty(),
                    collapsed: n.collapsed,
                    kind: n.kind(),
                    label: nums.get(&n.id).cloned().unwrap_or_default(),
                    status: n.status,
                    pov: n.pov,
                    labels: n.labels.clone(),
                    plot: order.iter().copied().filter(|p| n.plot.contains_key(p)).collect(),
                    dim: !filter.matches(n),
                });
                if !n.collapsed {
                    walk(&n.children, depth + 1, nums, ctx, out);
                }
            }
        }
        let nums = self.book.chapter_numbers();
        let mut out = Vec::new();
        walk(&self.book.roots, 0, &nums, walk_ctx, &mut out);
        out
    }

    /// The section tree. With `pinned`, the permanent front-matter pages sit
    /// above it; they can be chosen but not moved, dropped onto or deleted.
    pub(super) fn outline_ui(&self, ui: &mut egui::Ui, pinned: bool) -> Vec<OutlineAction> {
        let mut acts = Vec::new();
        let front = if pinned { self.front } else { None };
        let sel = if front.is_some() { None } else { self.selected };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui.button("+ Section").on_hover_text("Add top-level section").clicked() {
                acts.push(OutlineAction::AddRoot);
            }
            if ui.add_enabled(sel.is_some(), egui::Button::new("+ Sub"))
                .on_hover_text("Add sub-section").clicked()
                && let Some(id) = sel
            {
                acts.push(OutlineAction::AddChild(id));
            }
            if let Some(f) = self.outline_filter_ui(ui) {
                acts.push(OutlineAction::Filter(f));
            }
            if ui.add_enabled(sel.is_some(), egui::Button::new("🗑"))
                .on_hover_text("Delete section").clicked()
                && let Some(id) = sel
            {
                acts.push(OutlineAction::Delete(id));
            }
        });
        self.match_note(ui);
        ui.separator();

        let dragged: Option<NodeId> = egui::DragAndDrop::payload::<NodeId>(ui.ctx()).map(|p| *p);
        let released = ui.input(|i| i.pointer.any_released());
        let rows = self.visible_rows();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if pinned {
                for f in Front::ALL {
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                    let v = ui.visuals();
                    let on = front == Some(f);
                    if on {
                        ui.painter().rect_filled(rect, 3.0, v.selection.bg_fill);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, 3.0, v.widgets.hovered.bg_fill);
                    }
                    let color = if on { v.selection.stroke.color } else { v.text_color() };
                    let icon = match f {
                        Front::Cover => Icon::Cover,
                        Front::TitlePage => Icon::TitlePage,
                        Front::Copyright => Icon::Copyright,
                    };
                    let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + 13.0, rect.center().y), vec2(15.0, 15.0));
                    icons::paint(ui.painter(), icon_rect, icon, if on { color } else { v.weak_text_color() });
                    ui.painter().text(
                        egui::pos2(rect.left() + 26.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        f.label(),
                        FontId::proportional(14.5),
                        color,
                    );
                    if resp.clicked() {
                        acts.push(OutlineAction::Front(f));
                    }
                    resp.on_hover_text("Part of every book. It can't be moved or deleted, and its words aren't counted.");
                }
                ui.add_space(2.0);
                ui.separator();
            }
            for row in &rows {
                let (rect, resp) = ui.allocate_exact_size(
                    vec2(ui.available_width(), 26.0),
                    Sense::click_and_drag(),
                );
                let is_sel = sel == Some(row.id);
                let visuals = ui.visuals();
                // The row being dragged stays in place, faded, so you can see
                // where it came from.
                let moving = dragged == Some(row.id);
                if moving {
                    ui.painter().rect_stroke(
                        rect.shrink(1.0),
                        3.0,
                        Stroke::new(1.0, visuals.weak_text_color().gamma_multiply(0.6)),
                        egui::StrokeKind::Inside,
                    );
                } else if is_sel {
                    ui.painter().rect_filled(rect, 3.0, visuals.selection.bg_fill);
                } else if resp.hovered() && dragged.is_none() {
                    ui.painter().rect_filled(rect, 3.0, visuals.widgets.hovered.bg_fill);
                }
                // Grip on the right edge of the hovered row: the usual sign
                // that a row can be picked up and moved.
                if resp.hovered() && dragged.is_none() {
                    let grip = egui::Rect::from_center_size(egui::pos2(rect.right() - 12.0, rect.center().y), vec2(14.0, 20.0));
                    let over = ui.ctx().pointer_hover_pos().is_some_and(|p| grip.contains(p));
                    let c = if over { visuals.text_color() } else { visuals.weak_text_color() };
                    for dx in [-2.5, 2.5] {
                        for dy in [-5.0, 0.0, 5.0] {
                            ui.painter().circle_filled(grip.center() + vec2(dx, dy), 1.4, c);
                        }
                    }
                    ui.ctx().set_cursor_icon(if over { egui::CursorIcon::Grab } else { egui::CursorIcon::Default });
                }
                let text_color = if moving || row.dim {
                    visuals.weak_text_color()
                } else if is_sel {
                    visuals.selection.stroke.color
                } else {
                    visuals.text_color()
                };
                let weak = visuals.weak_text_color();
                let x0 = rect.left() + 4.0 + row.depth as f32 * 16.0;
                let arrow = egui::Rect::from_min_size(egui::pos2(x0, rect.top()), vec2(16.0, rect.height()));
                let p = ui.painter().with_clip_rect(rect);
                if row.has_children {
                    p.text(
                        arrow.center(),
                        Align2::CENTER_CENTER,
                        if row.collapsed { "▶" } else { "▼" },
                        FontId::proportional(10.0),
                        weak,
                    );
                }
                let title = if row.title.trim().is_empty() { "(untitled)" } else { row.title.as_str() };
                let num_w = if row.label.is_empty() {
                    0.0
                } else {
                    p.text(
                        egui::pos2(x0 + 18.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        format!("{}.", row.label),
                        FontId::proportional(12.0),
                        weak,
                    )
                    .width()
                };
                // One sans-serif font throughout; parts stand out by colour
                // and a little extra size rather than a different typeface.
                let (title_font, title_color) = if row.kind == NodeKind::Part {
                    (FontId::proportional(15.0), if is_sel || row.dim { text_color } else { visuals.strong_text_color() })
                } else {
                    (FontId::proportional(14.5), text_color)
                };
                let rename = outline_rename_id(row.id);
                if editor::is_renaming(ui.ctx(), rename) {
                    let field = egui::Rect::from_min_max(
                        egui::pos2(x0 + 18.0 + num_w, rect.top() + 1.0),
                        egui::pos2(rect.right() - 4.0, rect.bottom() - 1.0),
                    );
                    let done = ui
                        .scope_builder(egui::UiBuilder::new().max_rect(field), |ui| {
                            editor::rename_field(ui, rename, title_font.clone())
                        })
                        .inner;
                    if let editor::Renamed::Done(t) = done {
                        acts.push(OutlineAction::Rename(row.id, t));
                    }
                } else {
                    p.text(
                        egui::pos2(x0 + 22.0 + num_w, rect.center().y),
                        Align2::LEFT_CENTER,
                        title,
                        title_font,
                        title_color,
                    );
                }
                // Plotline bars sit left of the status dot, one per plotline.
                let right = rect.right() - if resp.hovered() { 28.0 } else { 12.0 } - if row.status.is_some() { 12.0 } else { 0.0 };
                for (i, pl) in row.plot.iter().take(5).enumerate() {
                    if let Some(c) = plot::plotline_color(&self.book, *pl) {
                        let x = right - i as f32 * 6.0;
                        let bar = egui::Rect::from_center_size(egui::pos2(x, rect.center().y), vec2(3.0, 11.0));
                        ui.painter().rect_filled(bar, 1.5, if row.dim { c.gamma_multiply(0.35) } else { c });
                    }
                }
                // The status dot sits at the right, clear of the drag grip.
                if let Some(s) = row.status {
                    let x = rect.right() - if resp.hovered() { 28.0 } else { 12.0 };
                    let c = egui::pos2(x, rect.center().y);
                    if row.dim {
                        ui.painter().circle_filled(c, 4.0, status::color(s).gamma_multiply(0.35));
                    } else {
                        status::paint_dot(ui.painter(), c, s);
                    }
                }
                if resp.double_clicked() && !resp.interact_pointer_pos().is_some_and(|pos| arrow.contains(pos)) {
                    editor::start_rename(ui.ctx(), rename, &row.title);
                }

                if resp.clicked() {
                    let on_arrow = resp
                        .interact_pointer_pos()
                        .is_some_and(|pos| arrow.contains(pos));
                    if on_arrow && row.has_children {
                        acts.push(OutlineAction::Toggle(row.id));
                    } else {
                        acts.push(OutlineAction::Select(row.id));
                    }
                }
                if resp.drag_started() {
                    egui::DragAndDrop::set_payload(ui.ctx(), row.id);
                    acts.push(OutlineAction::Select(row.id));
                }
                if let Some(src) = dragged {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    if let Some(pos) = ui.ctx().pointer_interact_pos().filter(|p| rect.contains(*p)) {
                        let t = (pos.y - rect.top()) / rect.height();
                        let drop = if t < 0.28 {
                            DropPos::Before
                        } else if t > 0.72 {
                            DropPos::After
                        } else {
                            DropPos::Inside
                        };
                        let accent = ui.visuals().selection.stroke.color;
                        let stroke = Stroke::new(2.0, accent);
                        // The insertion line starts at this row's indent, so
                        // it shows the level the section will land at.
                        let x0 = rect.left() + 4.0 + row.depth as f32 * 16.0;
                        let line = |y: f32| {
                            ui.painter().circle_stroke(egui::pos2(x0 + 3.0, y), 3.0, stroke);
                            ui.painter().hline(x0 + 6.0..=rect.right(), y, stroke);
                        };
                        match drop {
                            _ if src == row.id => {}
                            DropPos::Before => line(rect.top()),
                            DropPos::After => line(rect.bottom()),
                            DropPos::Inside => {
                                ui.painter().rect_filled(rect, 3.0, accent.gamma_multiply(0.12));
                                ui.painter().rect_stroke(rect, 3.0, stroke, egui::StrokeKind::Inside);
                            }
                        }
                        if released && src != row.id {
                            acts.push(OutlineAction::Drop(src, row.id, drop));
                        }
                    }
                }
                let mut hover = String::new();
                if let Some(s) = row.status {
                    hover += &format!("Status: {}\n", s.label());
                }
                if let Some(name) = self.book.pov_name(row.pov) {
                    hover += &format!("POV: {name}\n");
                }
                if !row.labels.is_empty() {
                    hover += &format!("Labels: {}\n", row.labels.join(", "));
                }
                if !row.plot.is_empty() {
                    let names: Vec<&str> = row
                        .plot
                        .iter()
                        .filter_map(|id| self.book.plotlines.iter().find(|p| p.id == *id).map(|p| p.name.as_str()))
                        .collect();
                    hover += &format!("Plotlines: {}\n", names.join(", "));
                }
                if !hover.is_empty() {
                    hover.push('\n');
                }
                if !row.synopsis.trim().is_empty() {
                    hover += &format!("{}\n\n", row.synopsis.trim());
                }
                hover += "Double-click to rename";
                resp.clone().on_hover_text(hover);
                resp.context_menu(|ui| {
                    if ui.button("Rename").clicked() {
                        acts.push(OutlineAction::Select(row.id));
                        editor::start_rename(ui.ctx(), outline_rename_id(row.id), &row.title);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Add sub-section").clicked() {
                        acts.push(OutlineAction::AddChild(row.id));
                        ui.close();
                    }
                    if ui.button("Add section after").clicked() {
                        acts.push(OutlineAction::AddAfter(row.id));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Move up").clicked() {
                        acts.push(OutlineAction::Up(row.id));
                        ui.close();
                    }
                    if ui.button("Move down").clicked() {
                        acts.push(OutlineAction::Down(row.id));
                        ui.close();
                    }
                    if ui.button("Indent").clicked() {
                        acts.push(OutlineAction::Indent(row.id));
                        ui.close();
                    }
                    if ui.button("Outdent").clicked() {
                        acts.push(OutlineAction::Outdent(row.id));
                        ui.close();
                    }
                    ui.separator();
                    self.section_menus(ui, row.id, &mut acts);
                    ui.menu_button("Section type", |ui| {
                        for (kind, label) in NodeKind::CHOICES {
                            if ui.radio(row.kind == kind, label).clicked() {
                                acts.push(OutlineAction::SetKind(row.id, kind));
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    if ui.button("Delete").clicked() {
                        acts.push(OutlineAction::Delete(row.id));
                        ui.close();
                    }
                });
            }
        });
        // A copy of the dragged row follows the pointer.
        if let (Some(src), Some(pos)) = (dragged, ui.ctx().pointer_hover_pos())
            && let Some(row) = rows.iter().find(|r| r.id == src) {
                let title = if row.title.trim().is_empty() { "(untitled)" } else { row.title.as_str() };
                egui::Area::new(ui.scope_id().with("outline_drag_ghost"))
                    .order(egui::Order::Tooltip)
                    .fixed_pos(pos + vec2(12.0, 6.0))
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                            ui.label(egui::RichText::new(title).size(14.0));
                        });
                    });
            }
        if released && dragged.is_some() {
            egui::DragAndDrop::clear_payload(ui.ctx());
        }
        acts
    }
}

#[cfg(test)]
mod undo_tests {
    use super::*;
    use crate::model::{Status, read_book_file, write_book_file};

    fn app() -> App {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        App::new(&context, None, false)
    }

    #[test]
    fn undo_add_keeps_later_edits_in_existing_section() {
        let mut app = app();
        let existing = app.book.roots[0].id;
        let count = app.book.roots.len();
        app.apply(OutlineAction::AddRoot);
        assert_eq!(app.book.roots.len(), count + 1);
        let added = app.selected.unwrap();
        app.book.find_mut(existing).unwrap().body = "Later draft".into();
        app.undo_outline();
        assert_eq!(app.book.roots.len(), count);
        assert_eq!(app.book.find(existing).unwrap().body, "Later draft");
        app.apply(OutlineAction::AddAfter(existing));
        assert_ne!(app.selected, Some(added));
    }

    #[test]
    fn edited_add_is_protected_and_explicit_delete_is_reversible() {
        let mut app = app();
        let parent = app.book.roots[0].id;
        app.apply(OutlineAction::AddChild(parent));
        let child = app.selected.unwrap();
        app.book.find_mut(child).unwrap().synopsis = "New idea".into();
        app.dirty = false;
        app.undo_outline();
        assert!(!app.dirty);
        assert_eq!(app.undo.len(), 1);
        assert!(app.message.contains("Undo stopped"));
        assert_eq!(app.book.find(child).unwrap().synopsis, "New idea");
        app.apply(OutlineAction::Delete(child));
        app.book.find_mut(parent).unwrap().body = "After deletion".into();
        app.undo_outline();
        assert_eq!(app.book.find(parent).unwrap().body, "After deletion");
        assert_eq!(app.book.find(child).unwrap().synopsis, "New idea");
    }

    #[test]
    fn undo_nested_moves_and_delete_survives_save_and_reopen() {
        let mut app = app();
        let a = app.book.roots[0].id;
        let b = app.book.add_child(None, "Second").unwrap();
        let child = app.book.add_child(Some(a), "Child").unwrap();
        let sub = app.book.add_child(Some(child), "Scene").unwrap();
        app.apply(OutlineAction::Drop(child, b, DropPos::Inside));
        app.apply(OutlineAction::Down(a));
        app.apply(OutlineAction::Delete(a));
        let scene = app.book.find_mut(sub).unwrap();
        scene.title = "Changed".into();
        scene.synopsis = "New summary".into();
        scene.body = "**Café** [[note]]".into();
        app.book.author = "Later author".into();
        for _ in 0..3 {
            app.undo_outline();
        }
        let dir = std::env::temp_dir().join(format!("wordmill-outline-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("draft.novel");
        write_book_file(&path, &app.book).unwrap();
        let (saved, _) = read_book_file(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
        assert_eq!(saved.author, "Later author");
        assert_eq!(saved.roots[0].id, a);
        assert_eq!(saved.roots[1].id, b);
        assert_eq!(saved.roots[0].children[0].id, child);
        let scene = &saved.roots[0].children[0].children[0];
        assert_eq!(scene.id, sub);
        assert_eq!(scene.title, "Changed");
        assert_eq!(scene.synopsis, "New summary");
        assert_eq!(scene.body, "**Café** [[note]]");
    }

    #[test]
    fn undo_import_protects_new_drafts_and_keeps_existing_edits() {
        let mut app = app();
        app.book.roots[0].body = "Existing".into();
        let before = app.book.clone();
        assert_eq!(app.book.import_outline("Part I: Arrival\nChapter 1: Train"), 2);
        app.record_import(before);
        app.book.roots[0].body.push_str(" draft");
        app.book.roots[1].children[0].body = "New scene".into();
        app.undo_outline();
        assert_eq!(app.book.roots[1].children[0].body, "New scene");
        app.book.roots[1].children[0].body.clear();
        app.book.roots[1].collapsed = true;
        app.undo_outline();
        assert_eq!(app.book.roots.len(), 1);
        assert_eq!(app.book.roots[0].body, "Existing draft");
    }

    #[test]
    fn undo_status_after_indent_keeps_new_text() {
        let mut app = app();
        let id = app.book.add_child(None, "Next").unwrap();
        app.apply(OutlineAction::Indent(id));
        app.apply(OutlineAction::SetStatus(id, Some(Status::Done)));
        app.book.find_mut(id).unwrap().body = "Still here".into();
        app.undo_outline();
        assert_eq!(app.book.find(id).unwrap().status, None);
        app.undo_outline();
        assert_eq!(app.book.roots[1].body, "Still here");
        app.apply(OutlineAction::Up(id));
        app.undo_outline();
        assert_eq!(app.book.roots[1].id, id);
    }
}
