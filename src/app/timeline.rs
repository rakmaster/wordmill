//! The Timeline view on the left rail: the story in the order things happen,
//! apart from the order they're told. A moment is either one of the book's
//! sections or an event that isn't written as a section (backstory, something
//! offstage), and each can carry a "when" in the writer's own words. The list
//! beside it ticks sections on and off the timeline; the timeline itself is
//! dragged into order.

use super::*;
use crate::model::{Book, MomentKind, Node, NodeKind};
use eframe::egui::{Rect, StrokeKind};
use std::collections::HashSet;

/// What's being dragged in the timeline: a moment's id. Its own type, so it
/// never mixes with the outline's and cards' drags.
#[derive(Clone, Copy)]
struct Dragging(NodeId);

/// A moment as the timeline shows it.
struct Entry {
    id: NodeId,
    when: String,
    /// The section it places, for a section moment.
    section: Option<NodeId>,
    title: String,
    /// The section's synopsis, or the event's note.
    text: String,
    /// For an event: the section it's told in, and that section's name.
    told_in: Option<(NodeId, String)>,
    plot: Vec<Color32>,
}

/// A section's name as the timeline and its menus show it: "2 · The Mills".
fn section_name(nums: &HashMap<NodeId, String>, n: &Node) -> String {
    let title = if n.title.trim().is_empty() { "(untitled)" } else { n.title.trim() };
    match nums.get(&n.id) {
        Some(num) if !num.is_empty() => format!("{num} \u{b7} {title}"),
        _ => title.to_string(),
    }
}

/// The timeline's moments, earliest first. A section that's removed or
/// is inferred to be a part from its title is hidden.
fn entries(book: &Book) -> Vec<Entry> {
    let nums = book.chapter_numbers();
    book.timeline
        .iter()
        .filter_map(|m| {
            let (section, title, text, told_in, plot) = match &m.what {
                MomentKind::Section { section } => {
                    let n = book.find(*section).filter(|n| n.kind() != NodeKind::Part)?;
                    let plot = n.plot.keys().filter_map(|p| plot::plotline_color(book, *p)).collect();
                    (Some(n.id), section_name(&nums, n), n.synopsis.trim().to_string(), None, plot)
                }
                MomentKind::Event { title, note, section } => {
                    let told_in = section.and_then(|s| book.find(s)).map(|n| (n.id, section_name(&nums, n)));
                    (None, title.clone(), note.clone(), told_in, Vec::new())
                }
            };
            Some(Entry { id: m.id, when: m.when.clone(), section, title, text, told_in, plot })
        })
        .collect()
}

/// The sections the list offers, with parts as headings: (id, name, is a part, on the timeline).
fn section_rows(book: &Book) -> Vec<(NodeId, String, bool, bool)> {
    fn walk(placed: &HashSet<NodeId>, nodes: &[Node], nums: &HashMap<NodeId, String>, out: &mut Vec<(NodeId, String, bool, bool)>) {
        for n in nodes {
            let part = n.kind() == NodeKind::Part;
            out.push((n.id, section_name(nums, n), part, !part && placed.contains(&n.id)));
            walk(placed, &n.children, nums, out);
        }
    }
    let placed = book.timeline.iter().filter_map(|moment| match moment.what {
        MomentKind::Section { section } => Some(section),
        MomentKind::Event { .. } => None,
    }).collect();
    let mut out = Vec::new();
    walk(&placed, &book.roots, &book.chapter_numbers(), &mut out);
    out
}

/// What the writer did in the timeline this frame.
enum TlAct {
    AddEvent,
    Place(NodeId, bool),
    Select(Option<NodeId>),
    Move(NodeId, Option<NodeId>),
    Remove(NodeId),
    Open(NodeId),
    When(NodeId, String),
    Title(NodeId, String),
    Note(NodeId, String),
    TellIn(NodeId, Option<NodeId>),
}

/// Typing in one of these fields is one undo step.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TlField {
    When,
    Title,
    Note,
}

const WHEN_W: f32 = 150.0;
const SPINE_W: f32 = 28.0;
const CARD_W: f32 = 520.0;

impl App {
    /// The list beside the timeline: + Event, and every section with a tick
    /// for whether it's on the timeline.
    pub(super) fn timeline_list_ui(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        if ui
            .button("+ Add moment")
            .on_hover_text("Add something that happens in the story but isn't a section, such as backstory or events offstage")
            .clicked()
        {
            acts.push(TlAct::AddEvent);
        }
        ui.separator();
        let moments = entries(&self.book);
        let rows = section_rows(&self.book);
        let total = rows.iter().filter(|r| !r.2).count();
        let placed = rows.iter().filter(|r| r.3).count();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for moment in &moments {
                let label = if moment.title.trim().is_empty() { "(untitled moment)" } else { &moment.title };
                if ui.selectable_label(self.timeline_sel == Some(moment.id), label).clicked() {
                    acts.push(TlAct::Select(Some(moment.id)));
                }
            }
            if !moments.is_empty() {
                ui.separator();
            }
            egui::CollapsingHeader::new(format!("Place sections ({placed} of {total})"))
                .id_salt("timeline_placement").default_open(moments.is_empty()).show(ui, |ui| {
                    for (id, name, part, on) in rows {
                        if part {
                            ui.label(egui::RichText::new(name).strong());
                        } else {
                            let mut ticked = on;
                            if ui.checkbox(&mut ticked, name).changed() {
                                acts.push(TlAct::Place(id, ticked));
                            }
                        }
                    }
                });
        });
        for a in acts {
            self.timeline_apply(a);
        }
    }

    /// The timeline itself, earliest first.
    pub(super) fn timeline_ui(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        let list = entries(&self.book);
        if self.timeline_sel.is_some_and(|s| !list.iter().any(|e| e.id == s)) {
            self.timeline_sel = None;
        }
        if list.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.weak(
                    "Nothing on the timeline yet.\n\nTick sections in the list to place them in the order they happen,\nor add backstory and offstage events with Add moment.",
                )
            });
            return;
        }
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            Self::story_heading(ui, "Timeline");
            ui.weak("Earliest first, in the order things happen. Drag to rearrange.");
        });
        ui.separator();
        if self.timeline_sel.is_some() && ui.input(|i| i.key_pressed(Key::Escape)) {
            acts.push(TlAct::Select(None));
        }
        let choices = self.told_in_choices();
        let dragged = egui::DragAndDrop::payload::<Dragging>(ui.ctx()).map(|d| d.0);
        let released = ui.input(|i| i.pointer.any_released());
        let pointer = ui.ctx().pointer_interact_pos();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add_space(10.0);
            let mut rects = Vec::with_capacity(list.len());
            for (i, e) in list.iter().enumerate() {
                let r = self.moment_row(ui, e, (&list, i), dragged, &choices, &mut acts);
                rects.push(r);
                ui.add_space(10.0);
            }
            ui.add_space(30.0);
            // Where a dragged moment would land: before the first row whose middle is below the pointer.
            if let (Some(src), Some(p)) = (dragged, pointer.filter(|p| ui.clip_rect().contains(*p))) {
                let gap = rects.iter().position(|r| p.y < r.center().y).unwrap_or(rects.len());
                let y = match gap {
                    0 => rects[0].top() - 5.0,
                    g => rects[g - 1].bottom() + 5.0,
                };
                let x0 = rects[0].left() + WHEN_W;
                ui.painter().hline(x0..=x0 + SPINE_W + CARD_W, y, Stroke::new(2.0, ui.visuals().selection.stroke.color));
                if released {
                    acts.push(TlAct::Move(src, list.get(gap).map(|e| e.id)));
                }
            }
        });
        for a in acts {
            self.timeline_apply(a);
        }
    }

    /// Sections an event can be told in, for its "Told in" menu.
    fn told_in_choices(&self) -> Vec<(NodeId, String)> {
        section_rows(&self.book).into_iter().filter(|r| !r.2).map(|r| (r.0, r.1)).collect()
    }

    /// One moment: its "when" on the left, a dot on the line, and a card.
    fn moment_row(
        &mut self,
        ui: &mut egui::Ui,
        e: &Entry,
        position: (&[Entry], usize),
        dragged: Option<NodeId>,
        choices: &[(NodeId, String)],
        acts: &mut Vec<TlAct>,
    ) -> Rect {
        let v = ui.visuals().clone();
        let accent = v.selection.stroke.color;
        let selected = self.timeline_sel == Some(e.id);
        let row = ui.horizontal_top(|ui| {
            // The when, right-aligned against the line.
            ui.allocate_ui_with_layout(vec2(WHEN_W, 20.0), egui::Layout::right_to_left(Align::TOP), |ui| {
                ui.add_space(4.0);
                if e.when.is_empty() {
                    if selected {
                        ui.weak("when?");
                    }
                } else {
                    ui.add(egui::Label::new(egui::RichText::new(&e.when).italics().color(v.text_color())).wrap());
                }
            });
            let spine_x = ui.cursor().left() + SPINE_W / 2.0;
            ui.add_space(SPINE_W);
            let card = self.moment_card(ui, e, selected, choices, acts);
            (spine_x, card)
        });
        let (spine_x, card) = row.inner;
        let rect = row.response.rect;
        let p = ui.painter();
        // The line runs on to the next moment; sections are solid dots, events rings.
        let line = Stroke::new(2.0, v.widgets.noninteractive.bg_stroke.color);
        let dot_y = card.top() + 14.0;
        if position.1 + 1 < position.0.len() {
            p.vline(spine_x, dot_y..=rect.bottom() + 10.0 + 14.0, line);
        }
        let dot = if selected { accent } else { v.text_color() };
        if e.section.is_some() {
            p.circle_filled(egui::pos2(spine_x, dot_y), 5.0, dot);
        } else {
            p.circle_filled(egui::pos2(spine_x, dot_y), 5.0, v.panel_fill);
            p.circle_stroke(egui::pos2(spine_x, dot_y), 5.0, Stroke::new(2.0, dot));
        }

        // The card can be clicked, dragged, opened and right-clicked; while
        // selected its fields take the clicks instead.
        if !selected {
            let resp = ui.interact(card, egui::Id::unique(("timeline_moment", e.id)), Sense::click_and_drag());
            if dragged == Some(e.id) {
                ui.painter().rect_filled(card, 6.0, v.panel_fill.gamma_multiply(0.6));
            } else if resp.hovered() && dragged.is_none() {
                ui.painter().rect_stroke(card, 6.0, Stroke::new(1.0, accent.gamma_multiply(0.6)), StrokeKind::Inside);
            }
            if resp.drag_started() {
                egui::DragAndDrop::set_payload(ui.ctx(), Dragging(e.id));
            }
            if resp.clicked() {
                acts.push(TlAct::Select(Some(e.id)));
            }
            if resp.double_clicked() && let Some(s) = e.section {
                acts.push(TlAct::Open(s));
            }
            let hover = if e.section.is_some() {
                "Click to edit when it happens, double-click to open, drag to move"
            } else {
                "Click to edit, drag to move"
            };
            let resp = if dragged.is_none() { resp.on_hover_text(hover) } else { resp };
            resp.context_menu(|ui| Self::moment_menu(ui, position.0, position.1, acts));
        }
        if selected && std::mem::take(&mut self.timeline_scroll) {
            ui.scroll_to_rect(rect, Some(Align::Center));
        }
        rect
    }

    fn moment_card(
        &mut self,
        ui: &mut egui::Ui,
        e: &Entry,
        selected: bool,
        choices: &[(NodeId, String)],
        acts: &mut Vec<TlAct>,
    ) -> Rect {
        let v = ui.visuals().clone();
        let accent = v.selection.stroke.color;
        let fill = v.extreme_bg_color;
        let stroke = if selected { Stroke::new(1.5, accent) } else { v.widgets.noninteractive.bg_stroke };
        egui::Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 9))
            .show(ui, |ui| ui.vertical(|ui| {
                ui.set_width(CARD_W - 24.0);
                if selected {
                    self.moment_editor(ui, e, choices, acts);
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&e.title).strong());
                    // Plotline colours, as in the outline.
                    for c in e.plot.iter().take(5) {
                        let (r, _) = ui.allocate_exact_size(vec2(3.0, 11.0), Sense::hover());
                        ui.painter().rect_filled(r, 1.0, *c);
                    }
                });
                if !e.text.is_empty() {
                    let text = egui::RichText::new(&e.text).italics().color(v.weak_text_color());
                    ui.add(egui::Label::new(text).wrap());
                }
                if let Some((_, name)) = &e.told_in {
                    ui.small(format!("Told in {name}"));
                } else if e.section.is_none() {
                    ui.small(egui::RichText::new("Event").color(v.weak_text_color()));
                }
            }))
            .response
            .rect
    }

    /// The selected moment, with its fields open for typing.
    fn moment_editor(&mut self, ui: &mut egui::Ui, e: &Entry, choices: &[(NodeId, String)], acts: &mut Vec<TlAct>) {
        let mut when = e.when.clone();
        ui.horizontal(|ui| {
            ui.label("When");
            let r = ui.add(
                egui::TextEdit::singleline(&mut when)
                    .id(egui::Id::unique(("moment-when", e.id)))
                    .hint_text("in your own words, such as \u{201c}Day 3, dawn\u{201d}")
                    .desired_width(f32::INFINITY),
            );
            if e.section.is_some() && std::mem::take(&mut self.timeline_focus) {
                r.request_focus();
            }
            if r.changed() {
                acts.push(TlAct::When(e.id, when.clone()));
            }
        });
        ui.add_space(4.0);
        match e.section {
            Some(section) => {
                ui.label(egui::RichText::new(&e.title).strong());
                if !e.text.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(&e.text).italics().color(ui.visuals().weak_text_color())).wrap());
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("Open section").clicked() {
                        acts.push(TlAct::Open(section));
                    }
                    if ui.button("Take off the timeline").on_hover_text("The section stays in the book").clicked() {
                        acts.push(TlAct::Remove(e.id));
                    }
                });
            }
            None => {
                let mut title = e.title.clone();
                let r = ui.add(
                    egui::TextEdit::singleline(&mut title)
                        .id(egui::Id::unique(("moment-title", e.id)))
                        .hint_text("What happens")
                        .font(FontId::proportional(15.0))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.timeline_focus) {
                    r.request_focus();
                    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                        let all = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(title.chars().count()),
                        );
                        state.cursor.set_char_range(Some(all));
                        state.store(ui.ctx(), r.id);
                    }
                }
                if r.changed() {
                    acts.push(TlAct::Title(e.id, title));
                }
                let mut note = e.text.clone();
                if ui
                    .add(egui::TextEdit::multiline(&mut note)
                        .id(egui::Id::unique(("moment-note", e.id)))
                        .hint_text("Notes").desired_rows(2).desired_width(f32::INFINITY))
                    .changed()
                {
                    acts.push(TlAct::Note(e.id, note));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let told = e.told_in.as_ref().map_or("Not told in a section".to_string(), |(_, n)| format!("Told in {n}"));
                    ui.menu_button(told, |ui| {
                        if ui.selectable_label(e.told_in.is_none(), "Not told in a section").clicked() {
                            acts.push(TlAct::TellIn(e.id, None));
                            ui.close();
                        }
                        ui.separator();
                        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                            for (id, name) in choices {
                                let on = e.told_in.as_ref().is_some_and(|(t, _)| t == id);
                                if ui.selectable_label(on, name).clicked() {
                                    acts.push(TlAct::TellIn(e.id, Some(*id)));
                                    ui.close();
                                }
                            }
                        });
                    })
                    .response
                    .on_hover_text("The section where this is told or remembered, if any");
                    if let Some((s, _)) = e.told_in
                        && ui.button("Open section").clicked()
                    {
                        acts.push(TlAct::Open(s));
                    }
                    if ui.button("Delete event").clicked() {
                        acts.push(TlAct::Remove(e.id));
                    }
                });
            }
        }
    }

    fn moment_menu(ui: &mut egui::Ui, entries: &[Entry], pos: usize, acts: &mut Vec<TlAct>) {
        let e = &entries[pos];
        if ui.add_enabled(pos > 0, egui::Button::new("Move earlier")).clicked() {
            acts.push(TlAct::Move(e.id, Some(entries[pos - 1].id)));
        }
        if ui.add_enabled(pos + 1 < entries.len(), egui::Button::new("Move later")).clicked() {
            acts.push(TlAct::Move(e.id, entries.get(pos + 2).map(|entry| entry.id)));
        }
        ui.separator();
        if let Some(s) = e.section.or(e.told_in.as_ref().map(|t| t.0)) && ui.button("Open section").clicked() {
            acts.push(TlAct::Open(s));
        }
        let remove = if e.section.is_some() { "Take off the timeline" } else { "Delete event" };
        if ui.button(remove).clicked() {
            acts.push(TlAct::Remove(e.id));
        }
    }

    /// Typing in a field: the first change since the field was picked up is an undo step.
    fn timeline_typing(&mut self, id: NodeId, field: TlField) {
        if self.timeline_typing != Some((id, field)) {
            self.snapshot();
            self.timeline_typing = Some((id, field));
        }
        self.dirty = true;
    }

    fn timeline_apply(&mut self, a: TlAct) {
        fn edit_moment(book: &mut Book, id: NodeId, edit: impl FnOnce(&mut crate::model::Moment)) {
            if let Some(moment) = book.timeline.iter_mut().find(|moment| moment.id == id) {
                edit(moment);
            }
        }
        match a {
            TlAct::AddEvent => {
                self.snapshot();
                let id = self.book.add_event("New event", self.timeline_sel);
                self.timeline_select(Some(id));
                self.timeline_focus = true;
                self.dirty = true;
            }
            TlAct::Place(section, true) => {
                let before = self.book.clone();
                if let Some(id) = self.book.add_section_moment(section, self.timeline_sel) {
                    self.record_undo(before);
                    self.timeline_select(Some(id));
                    self.dirty = true;
                }
            }
            TlAct::Place(section, false) => {
                if let Some(id) = self.book.moment_of(section) {
                    self.structural(|b| b.remove_moment(id));
                }
            }
            TlAct::Select(id) => self.timeline_select(id),
            TlAct::Move(id, before) => self.structural(|b| b.move_moment(id, before)),
            TlAct::Remove(id) => self.structural(|b| b.remove_moment(id)),
            TlAct::Open(section) => self.apply(OutlineAction::Open(section)),
            TlAct::When(id, text) => {
                self.timeline_typing(id, TlField::When);
                edit_moment(&mut self.book, id, |m| m.when = text);
            }
            TlAct::Title(id, text) => {
                self.timeline_typing(id, TlField::Title);
                edit_moment(&mut self.book, id, |m| {
                    if let MomentKind::Event { title, .. } = &mut m.what {
                        *title = text;
                    }
                });
            }
            TlAct::Note(id, text) => {
                self.timeline_typing(id, TlField::Note);
                edit_moment(&mut self.book, id, |m| {
                    if let MomentKind::Event { note, .. } = &mut m.what {
                        *note = text;
                    }
                });
            }
            TlAct::TellIn(id, to) => {
                self.snapshot();
                edit_moment(&mut self.book, id, |m| {
                    if let MomentKind::Event { section, .. } = &mut m.what {
                        *section = to;
                    }
                });
                self.dirty = true;
            }
        }
    }

    fn timeline_select(&mut self, id: Option<NodeId>) {
        self.timeline_sel = id;
        self.timeline_typing = None;
        self.timeline_scroll = id.is_some();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_shows_story_order_and_skips_sections_in_the_trash() {
        let mut b = Book::default();
        let one = b.roots[0].id;
        let two = b.add_child(None, "The Mills").unwrap();
        b.add_section_moment(two, None).unwrap();
        let ev = b.add_event("He reads too many books", None);
        b.move_moment(ev, b.timeline.first().map(|m| m.id));
        if let MomentKind::Event { section, .. } = &mut b.timeline[0].what {
            *section = Some(two);
        }
        let list = entries(&b);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].title, "He reads too many books");
        assert!(list[0].section.is_none());
        assert_eq!(list[0].told_in.as_ref().map(|t| t.0), Some(two));
        assert_eq!(list[1].section, Some(two));
        // A section moment whose section is gone is left out, not lost.
        b.add_section_moment(one, None).unwrap();
        b.remove(one);
        assert_eq!(entries(&b).len(), 2);
        assert_eq!(b.timeline.len(), 3);
        // The list ticks what's placed.
        let rows = section_rows(&b);
        assert!(rows.iter().any(|r| r.0 == two && r.3));
    }

    #[test]
    fn a_section_with_a_part_title_keeps_its_timeline_position() {
        let mut book = Book::default();
        let section = book.roots[0].id;
        let moment = book.add_section_moment(section, None).unwrap();
        let event = book.add_event("Backstory", None);
        book.find_mut(section).unwrap().title = "Part One".into();
        assert_eq!(book.find(section).unwrap().kind(), NodeKind::Part);
        assert_eq!(entries(&book).iter().map(|e| e.id).collect::<Vec<_>>(), [event]);
        book.find_mut(section).unwrap().title = "Chapter 1".into();
        assert_eq!(entries(&book).iter().map(|e| e.id).collect::<Vec<_>>(), [moment, event]);
    }
}
