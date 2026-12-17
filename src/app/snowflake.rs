//! The Snowflake worksheet in the Plot tab: Randy Ingermanson's Snowflake
//! Method as ten steps, each growing out of the one before. The book-wide
//! summaries are stored with the book; the character steps write to each
//! Characters entry (its facts and synopsis) and the scene steps to the
//! outline's sections, so nothing is typed twice.

use super::*;
use crate::model::{Book, Node, NodeKind};

const CREDIT_URL: &str = "https://www.advancedfictionwriting.com/articles/snowflake-method/";

/// The facts step 3 asks for on each character, as (fact key, label, hint).
const CHARACTER_FACTS: [(&str, &str, &str); 5] = [
    ("storyline", "Storyline", "their story in one sentence"),
    ("motivation", "Motivation", "what they want in the abstract"),
    ("goal", "Goal", "what they want, concretely"),
    ("conflict", "Conflict", "what stands in their way"),
    ("epiphany", "Epiphany", "what they learn, how they change"),
];

/// The ten steps, as (title, guidance).
const STEPS: [(&str, &str); 10] = [
    (
        "One sentence",
        "Sum up the whole novel in one sentence, about fifteen words. Leave out character names: \u{201c}a gentleman\u{201d} rather than \u{201c}Alonso Quixano\u{201d}. This is the hook you'll come back to.",
    ),
    (
        "One paragraph",
        "Grow the sentence into a paragraph of about five sentences: the setup, three disasters, and the ending. Each disaster pushes the story somewhere it can't come back from.",
    ),
    (
        "Characters",
        "For each major character, a line on each of these. They're saved as facts on the character, so you'll find them on the Characters page too.",
    ),
    (
        "One page",
        "Turn each sentence of your paragraph into a paragraph of its own. Each one but the last ends in a disaster; the last one tells how the book ends.",
    ),
    (
        "Character synopses",
        "Tell the story from each major character's point of view, a page or so each. This is each character's synopsis on the Characters page.",
    ),
    (
        "Four pages",
        "Turn each paragraph of the one-page summary into a page. This is where the story's logic gets worked out, before the scenes.",
    ),
    (
        "Character charts",
        "Everything you know about each character: background, appearance, habits, what they want and fear. Each character's page in Characters holds it, with facts, notes and a portrait.",
    ),
    (
        "Scene list",
        "List every scene the book needs, in order. Each one is a section in your outline, so the list is your outline; rename them here or add more.",
    ),
    (
        "Scene descriptions",
        "For each scene, a few lines on what happens and why it matters. This is each section's synopsis, shown in the outline, on cards and above the text.",
    ),
    (
        "Write",
        "With the plan in place, write the first draft. You can come back to any step whenever the story changes.",
    ),
];

/// Which of the book's text fields a worksheet edit is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum BookText {
    Sentence,
    Paragraph,
    Page,
    Long,
}

/// What the writer did in the worksheet this frame.
enum SfAct {
    Step(usize),
    Text(BookText, String),
    CharName(NodeId, String),
    CharFact(NodeId, &'static str, String),
    CharSynopsis(NodeId, String),
    SecTitle(NodeId, String),
    SecSynopsis(NodeId, String),
    AddCharacter,
    AddSection,
    OpenCharacter(NodeId),
    OpenSection(NodeId),
}

/// Where typing is happening, so a burst of typing in one field is one undo step.
pub(super) type SfField = (u8, NodeId, u8);

/// The sections the scene steps list, with parts as headings: (id, name, title, synopsis, is a part).
fn scenes(book: &Book) -> Vec<(NodeId, String, String, String, bool)> {
    fn walk(nodes: &[Node], nums: &HashMap<NodeId, String>, out: &mut Vec<(NodeId, String, String, String, bool)>) {
        for n in nodes {
            let num = nums.get(&n.id).cloned().unwrap_or_default();
            out.push((n.id, num, n.title.clone(), n.synopsis.clone(), n.kind() == NodeKind::Part));
            walk(&n.children, nums, out);
        }
    }
    let mut out = Vec::new();
    walk(&book.roots, &book.chapter_numbers(), &mut out);
    out
}

/// Whether a step has anything in it yet, for the tick in the step list.
fn started(book: &Book, step: usize) -> bool {
    fn any_section(nodes: &[Node], predicate: impl Fn(&Node) -> bool + Copy) -> bool {
        nodes.iter().any(|node| predicate(node) || any_section(&node.children, predicate))
    }
    let sf = &book.snowflake;
    let some = |s: &str| !s.trim().is_empty();
    match step {
        0 => some(&sf.sentence),
        1 => some(&sf.paragraph),
        2 => book.characters.iter().any(|c| CHARACTER_FACTS.iter().any(|(k, _, _)| some(c.fact(k)))),
        3 => some(&sf.page),
        4 => book.characters.iter().any(|c| some(&c.synopsis)),
        5 => some(&sf.long),
        6 => book.characters.iter().any(|c| some(&c.description) || some(&c.notes)),
        7 => any_section(&book.roots, |n| n.kind() != NodeKind::Part),
        8 => any_section(&book.roots, |n| n.kind() != NodeKind::Part && some(&n.synopsis)),
        _ => any_section(&book.roots, |n| some(&n.body)),
    }
}

impl App {
    pub(super) fn snowflake_ui(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        let step = self.sf_step.min(STEPS.len() - 1);
        egui::Panel::left("snowflake_steps").resizable(false).exact_size(230.0).show(ui, |ui| {
            ui.add_space(8.0);
            for (i, (title, _)) in STEPS.iter().enumerate() {
                let done = started(&self.book, i);
                let mark = if done { "\u{25cf}" } else { "\u{25cb}" };
                let label = format!("{mark}  {}. {title}", i + 1);
                if ui
                    .selectable_label(i == step, label)
                    .on_hover_text(if done { "Started" } else { "Not started yet" })
                    .clicked()
                {
                    acts.push(SfAct::Step(i));
                }
            }
            ui.add_space(12.0);
            ui.separator();
            ui.add(egui::Label::new(egui::RichText::new("Based on the Snowflake Method by Randy Ingermanson.").small().weak()).wrap());
            ui.hyperlink_to(egui::RichText::new("About the method").small(), CREDIT_URL);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.set_max_width(720.0);
                    ui.with_layout(egui::Layout::top_down(Align::Min), |ui| self.sf_step_ui(ui, step, &mut acts));
                });
            });
        });
        for a in acts {
            self.sf_apply(a);
        }
    }

    fn sf_step_ui(&mut self, ui: &mut egui::Ui, step: usize, acts: &mut Vec<SfAct>) {
        let (title, guide) = STEPS[step];
        ui.add_space(14.0);
        ui.label(egui::RichText::new(format!("{}. {title}", step + 1)).size(20.0).strong());
        ui.add_space(2.0);
        ui.add(egui::Label::new(egui::RichText::new(guide).color(ui.visuals().weak_text_color())).wrap());
        ui.add_space(10.0);
        let sf = &self.book.snowflake;
        match step {
            0 => sf_text(ui, acts, BookText::Sentence, &sf.sentence, 2, "One sentence that sums up the book"),
            1 => {
                reference(ui, "Your sentence", &sf.sentence);
                sf_text(ui, acts, BookText::Paragraph, &sf.paragraph, 6, "Setup, three disasters, ending");
            }
            2 => self.sf_characters(ui, acts),
            3 => {
                reference(ui, "Your paragraph", &sf.paragraph);
                sf_text(ui, acts, BookText::Page, &sf.page, 14, "A paragraph for each sentence");
            }
            4 => self.sf_synopses(ui, acts),
            5 => {
                reference(ui, "Your one-page summary", &sf.page);
                sf_text(ui, acts, BookText::Long, &sf.long, 30, "A page for each paragraph");
            }
            6 => self.sf_charts(ui, acts),
            7 => self.sf_scene_list(ui, acts),
            8 => self.sf_scene_descriptions(ui, acts),
            _ => {
                if let Some((first, ..)) = scenes(&self.book).into_iter().find(|s| !s.4)
                    && ui.button("Start writing").clicked()
                {
                    acts.push(SfAct::OpenSection(first));
                }
            }
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if step > 0 && ui.button(format!("\u{2190} {}", STEPS[step - 1].0)).clicked() {
                acts.push(SfAct::Step(step - 1));
            }
            if step + 1 < STEPS.len() && ui.button(format!("{} \u{2192}", STEPS[step + 1].0)).clicked() {
                acts.push(SfAct::Step(step + 1));
            }
        });
        ui.add_space(20.0);
    }

    fn sf_characters(&mut self, ui: &mut egui::Ui, acts: &mut Vec<SfAct>) {
        for c in &self.book.characters {
            card(ui, |ui| {
                let mut name = c.name.clone();
                if ui
                    .add(egui::TextEdit::singleline(&mut name)
                        .id(egui::Id::unique(("sf-name", c.id)))
                        .hint_text("Name").font(FontId::proportional(15.0)).desired_width(f32::INFINITY))
                    .changed()
                {
                    acts.push(SfAct::CharName(c.id, name));
                }
                egui::Grid::new(("sf_facts", c.id)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    for (key, label, hint) in CHARACTER_FACTS {
                        ui.label(label);
                        let mut v = c.fact(key).to_string();
                        if ui.add(egui::TextEdit::singleline(&mut v)
                            .id(egui::Id::unique(("sf-fact", c.id, key)))
                            .hint_text(hint).desired_width(560.0)).changed() {
                            acts.push(SfAct::CharFact(c.id, key, v));
                        }
                        ui.end_row();
                    }
                });
            });
        }
        if ui.button("+ Character").clicked() {
            acts.push(SfAct::AddCharacter);
        }
    }

    fn sf_synopses(&mut self, ui: &mut egui::Ui, acts: &mut Vec<SfAct>) {
        if self.book.characters.is_empty() {
            ui.weak("Add your characters in step 3 first.");
        }
        for c in &self.book.characters {
            card(ui, |ui| {
                ui.label(egui::RichText::new(display(&c.name, "(unnamed)")).strong());
                let line = c.fact("storyline");
                if !line.trim().is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(line).italics().color(ui.visuals().weak_text_color())).wrap());
                }
                let mut v = c.synopsis.clone();
                if ui
                    .add(egui::TextEdit::multiline(&mut v)
                        .id(egui::Id::unique(("sf-synopsis", c.id)))
                        .hint_text("The story as they see it").desired_rows(6).desired_width(f32::INFINITY))
                    .changed()
                {
                    acts.push(SfAct::CharSynopsis(c.id, v));
                }
            });
        }
    }

    fn sf_charts(&self, ui: &mut egui::Ui, acts: &mut Vec<SfAct>) {
        if self.book.characters.is_empty() {
            ui.weak("Add your characters in step 3 first.");
        }
        for c in &self.book.characters {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(display(&c.name, "(unnamed)")).strong());
                    if !c.role.trim().is_empty() {
                        ui.weak(c.role.trim());
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Open in Characters").clicked() {
                            acts.push(SfAct::OpenCharacter(c.id));
                        }
                    });
                });
                let facts = c.facts.iter().filter(|f| !f.value.trim().is_empty()).count();
                let mut parts = vec![format!("{facts} fact{}", if facts == 1 { "" } else { "s" })];
                if !c.description.trim().is_empty() {
                    parts.push("description".into());
                }
                if !c.notes.trim().is_empty() {
                    parts.push("notes".into());
                }
                if c.image.is_some() {
                    parts.push("portrait".into());
                }
                ui.small(parts.join(" \u{b7} "));
            });
        }
    }

    fn sf_scene_list(&self, ui: &mut egui::Ui, acts: &mut Vec<SfAct>) {
        for (id, num, title, _, part) in scenes(&self.book) {
            ui.horizontal(|ui| {
                if part {
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(display(&title, "(untitled part)")).strong());
                    return;
                }
                ui.add_sized([40.0, 20.0], egui::Label::new(egui::RichText::new(num).weak()));
                let mut t = title;
                if ui.add(egui::TextEdit::singleline(&mut t)
                    .id(egui::Id::unique(("sf-title", id)))
                    .hint_text("Scene").desired_width(520.0)).changed() {
                    acts.push(SfAct::SecTitle(id, t));
                }
                if ui.small_button("Open").clicked() {
                    acts.push(SfAct::OpenSection(id));
                }
            });
        }
        ui.add_space(6.0);
        if ui.button("+ Section").on_hover_text("Add a section at the end of the outline").clicked() {
            acts.push(SfAct::AddSection);
        }
    }

    fn sf_scene_descriptions(&self, ui: &mut egui::Ui, acts: &mut Vec<SfAct>) {
        for (id, num, title, synopsis, part) in scenes(&self.book) {
            if part {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(display(&title, "(untitled part)")).strong());
                continue;
            }
            card(ui, |ui| {
                let name = display(&title, "(untitled)");
                let name = if num.is_empty() { name.to_string() } else { format!("{num} \u{b7} {name}") };
                ui.label(egui::RichText::new(name).strong());
                let mut v = synopsis;
                if ui
                    .add(egui::TextEdit::multiline(&mut v)
                        .id(egui::Id::unique(("sf-scene", id)))
                        .hint_text("What happens, and why it matters").desired_rows(2).desired_width(f32::INFINITY))
                    .changed()
                {
                    acts.push(SfAct::SecSynopsis(id, v));
                }
            });
        }
    }

    /// The first change in a field since typing moved there is an undo step.
    fn sf_typing(&mut self, field: SfField) {
        if self.sf_typing != Some(field) {
            if field.0 == 2 {
                self.manuscript_undo(self.book.clone());
            } else {
                self.snapshot();
            }
            self.sf_typing = Some(field);
        }
        self.dirty = true;
    }

    fn sf_apply(&mut self, a: SfAct) {
        match a {
            SfAct::Step(i) => {
                self.sf_step = i;
                self.sf_typing = None;
            }
            SfAct::Text(which, text) => {
                self.sf_typing((0, 0, which as u8));
                let sf = &mut self.book.snowflake;
                *match which {
                    BookText::Sentence => &mut sf.sentence,
                    BookText::Paragraph => &mut sf.paragraph,
                    BookText::Page => &mut sf.page,
                    BookText::Long => &mut sf.long,
                } = text;
            }
            SfAct::CharName(id, name) => {
                self.sf_typing((1, id, 0));
                if let Some(c) = self.book.characters.iter_mut().find(|c| c.id == id) {
                    c.name = name;
                }
            }
            SfAct::CharFact(id, key, v) => {
                let at = CHARACTER_FACTS.iter().position(|f| f.0 == key).unwrap_or(0) as u8;
                self.sf_typing((1, id, 1 + at));
                if let Some(c) = self.book.characters.iter_mut().find(|c| c.id == id) {
                    c.set_fact(key, &v);
                }
            }
            SfAct::CharSynopsis(id, v) => {
                self.sf_typing((1, id, 10));
                if let Some(c) = self.book.characters.iter_mut().find(|c| c.id == id) {
                    c.synopsis = v;
                }
            }
            SfAct::SecTitle(id, t) => {
                self.sf_typing((2, id, 0));
                if let Some(n) = self.book.find_mut(id) {
                    n.title = t;
                }
            }
            SfAct::SecSynopsis(id, v) => {
                self.sf_typing((2, id, 1));
                if let Some(n) = self.book.find_mut(id) {
                    n.synopsis = v;
                }
            }
            SfAct::AddCharacter => {
                self.snapshot();
                self.book.add_character("New character");
                self.sf_typing = None;
                self.dirty = true;
            }
            SfAct::AddSection => {
                self.apply(OutlineAction::AddRoot);
                self.sf_typing = None;
            }
            SfAct::OpenCharacter(id) => {
                self.tab = Tab::Edit;
                self.side = Side::Characters;
                self.selected_char = Some(id);
                self.bible_map = false;
            }
            SfAct::OpenSection(id) => self.apply(OutlineAction::Open(id)),
        }
    }
}

fn display<'a>(s: &'a str, empty: &'a str) -> &'a str {
    if s.trim().is_empty() { empty } else { s.trim() }
}

/// A book-wide summary field.
fn sf_text(ui: &mut egui::Ui, acts: &mut Vec<SfAct>, which: BookText, text: &str, rows: usize, hint: &str) {
    let mut v = text.to_string();
    let edit = egui::TextEdit::multiline(&mut v)
        .id(egui::Id::unique(("sf-book", which)))
        .hint_text(hint)
        .font(FontId::new(16.0, FontFamily::Name(editor::SERIF.into())))
        .desired_rows(rows)
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::same(10));
    if ui.add(edit).changed() {
        acts.push(SfAct::Text(which, v));
    }
}

/// The previous step's text, to grow this one from.
fn reference(ui: &mut egui::Ui, label: &str, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let v = ui.visuals().clone();
    egui::Frame::new()
        .fill(v.faint_bg_color)
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.small(label);
            ui.add(egui::Label::new(egui::RichText::new(text.trim()).italics()).wrap());
        });
    ui.add_space(8.0);
}

fn card(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    let v = ui.visuals().clone();
    egui::Frame::new()
        .fill(v.extreme_bg_color)
        .stroke(v.widgets.noninteractive.bg_stroke)
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
    ui.add_space(8.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_count_as_started_from_the_book_characters_and_outline() {
        let mut b = Book::default();
        assert!(!started(&b, 0));
        b.snowflake.sentence = "A gentleman rides out.".into();
        assert!(started(&b, 0));
        let id = b.add_character("Sancho");
        assert!(!started(&b, 2));
        b.characters.iter_mut().find(|c| c.id == id).unwrap().set_fact("goal", "an island");
        assert!(started(&b, 2));
        // The scene list is the outline.
        assert!(started(&b, 7));
        let first = b.roots[0].id;
        assert!(!started(&b, 8));
        b.find_mut(first).unwrap().synopsis = "He sets out.".into();
        assert!(started(&b, 8));
        assert!(scenes(&b).iter().any(|s| s.0 == first && !s.4));
    }
}
