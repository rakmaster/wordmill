//! Secrets: what only some of the cast know. Each secret says who knows it
//! from the start, who learns it in which section, and where the reader
//! finds out. They're edited on the pages of the characters and entries
//! they involve, and a section lists what's learned in it.

use eframe::egui;

use super::App;
use super::bible::Names;
use crate::model::{Book, NodeId, NodeKind, Secret};

pub(super) enum SecretAction {
    Add,
    Remove(NodeId),
}

/// Sections a secret can be learned in, in book order, with their numbers.
/// Parts are headings, so they're left out.
pub(super) fn section_choices(book: &Book) -> Names {
    let labels = super::bible::section_labels(book);
    book.flatten()
        .into_iter()
        .filter(|(id, _, _)| book.find(*id).is_some_and(|n| n.kind() != NodeKind::Part))
        .map(|(id, _, _)| (id, labels.get(&id).cloned().unwrap_or_default()))
        .collect()
}

fn name(id: NodeId, lists: [&Names; 2]) -> String {
    lists.iter().flat_map(|l| l.iter()).find(|(i, _)| *i == id).map(|(_, n)| n.clone()).unwrap_or_else(|| "(deleted)".into())
}

/// A secret's text cut to fit a line.
fn short(text: &str) -> String {
    let t = text.trim();
    let t = if t.is_empty() { "(a secret with no text yet)" } else { t };
    if t.chars().count() > 70 { format!("{}\u{2026}", t.chars().take(69).collect::<String>()) } else { t.to_string() }
}

/// A section picker: `none` when unset, else one of `sections`. A section
/// in the trash shows as `none` until it comes back.
fn section_combo(ui: &mut egui::Ui, salt: &str, at: &mut Option<NodeId>, none: &str, sections: &Names) -> bool {
    let shown = at.and_then(|s| sections.iter().find(|(i, _)| *i == s)).map(|(_, l)| l.as_str()).unwrap_or(none);
    let mut changed = false;
    egui::ComboBox::from_id_salt(salt).selected_text(shown).width(200.0).show_ui(ui, |ui| {
        changed |= ui.selectable_value(at, None, none).changed();
        for (id, label) in sections {
            changed |= ui.selectable_value(at, Some(*id), label).changed();
        }
    });
    changed
}

/// A menu of the cast and Background entries to add, leaving out `skip`.
fn pick(ui: &mut egui::Ui, text: &str, people: &Names, places: &Names, skip: &[NodeId]) -> Option<NodeId> {
    let mut out = None;
    ui.menu_button(text, |ui| {
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (title, list) in [("Characters", people), ("Background", places)] {
                let rest: Vec<_> = list.iter().filter(|(i, _)| !skip.contains(i)).collect();
                if rest.is_empty() {
                    continue;
                }
                ui.label(egui::RichText::new(title).small().weak());
                for (id, n) in rest {
                    if ui.button(n).clicked() {
                        out = Some(*id);
                        ui.close();
                    }
                }
            }
        });
    });
    out
}

/// The Secrets list on `me`'s page: those `me` knows or that are about
/// `me`. Edits are made in place, returning `true`.
pub(super) fn secrets_ui(
    ui: &mut egui::Ui,
    me: NodeId,
    secrets: &mut [Secret],
    people: &Names,
    places: &Names,
    sections: &Names,
) -> (bool, Option<SecretAction>) {
    let mut changed = false;
    let mut action = None;
    ui.heading("Secrets");
    ui.weak("What only some of them know: who knows it from the start, who learns it where, and where the reader finds out.");
    ui.add_space(4.0);
    let width = ui.available_width();
    for s in secrets.iter_mut().filter(|s| s.involves(me)) {
        ui.push_id(("secret", s.id), |ui| {
            ui.horizontal(|ui| {
                changed |= ui
                    .add(
                        egui::TextEdit::multiline(&mut s.text)
                            .hint_text("The inn is mortgaged to the duke")
                            .desired_rows(1)
                            .desired_width(width - 40.0),
                    )
                    .changed();
                if ui.small_button("\u{d7}").on_hover_text("Delete this secret").clicked() {
                    action = Some(SecretAction::Remove(s.id));
                }
            });
            let mut drop_knower = None;
            for (i, k) in s.knowers.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{} knows", name(k.who, [people, places])));
                    changed |= section_combo(ui, &format!("learns{i}"), &mut k.learns_in, "from the start", sections);
                    if ui.small_button("\u{d7}").on_hover_text("Doesn't know").clicked() {
                        drop_knower = Some(k.who);
                    }
                });
            }
            if let Some(who) = drop_knower {
                changed |= s.set_knows(who, false);
            }
            ui.horizontal_wrapped(|ui| {
                let knowers: Vec<NodeId> = s.knowers.iter().map(|k| k.who).collect();
                if let Some(who) = pick(ui, "+ Who knows", people, places, &knowers) {
                    changed |= s.set_knows(who, true);
                }
                ui.label("About:");
                let mut drop_about = None;
                for &a in &s.about {
                    if ui.small_button(format!("{} \u{d7}", name(a, [people, places]))).on_hover_text("Not about them").clicked() {
                        drop_about = Some(a);
                    }
                }
                if let Some(a) = drop_about {
                    changed |= s.set_about(a, false);
                }
                let about = s.about.clone();
                if let Some(a) = pick(ui, "+", people, places, &about) {
                    changed |= s.set_about(a, true);
                }
            });
            ui.horizontal(|ui| {
                ui.label("The reader finds out in");
                changed |= section_combo(ui, "revealed", &mut s.revealed_in, "not yet", sections);
            });
            ui.add_space(8.0);
        });
    }
    if ui.button("+ Secret").clicked() {
        action = Some(SecretAction::Add);
    }
    (changed, action)
}

/// What's learned in `section`, for the line under its header: who learns
/// which secret, and which the reader finds out.
pub(super) fn learned_in(book: &Book, section: NodeId) -> Vec<String> {
    let (people, places) = super::bible::cast(book);
    let mut out = Vec::new();
    for s in &book.secrets {
        for k in s.knowers.iter().filter(|k| k.learns_in == Some(section)) {
            out.push(format!("{} learns: {}", name(k.who, [&people, &places]), short(&s.text)));
        }
        if s.revealed_in == Some(section) {
            out.push(format!("The reader finds out: {}", short(&s.text)));
        }
    }
    out
}

impl App {
    /// Carry out what the Secrets list on `me`'s page asked for. A new
    /// secret is known by `me` if `me` is a character, else it's about `me`.
    pub(super) fn secret_action(&mut self, me: NodeId, a: SecretAction) {
        match a {
            SecretAction::Add => {
                let person = self.book.characters.iter().any(|c| c.id == me);
                self.structural(|b| {
                    b.add_secret(person.then_some(me), (!person).then_some(me));
                    true
                });
            }
            SecretAction::Remove(id) => self.structural(|b| b.remove_secret(id)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_lists_who_learns_what_and_what_the_reader_finds_out() {
        let mut b = Book::default();
        let one = b.roots[0].id;
        let two = b.add_child(None, "Two").unwrap();
        let mara = b.add_character("Mara");
        let tobin = b.add_character("Tobin");
        let s = b.add_secret(Some(mara), None);
        let sec = b.secrets.iter_mut().find(|x| x.id == s).unwrap();
        sec.text = "The inn is mortgaged".into();
        sec.set_knows(tobin, true);
        sec.knowers[1].learns_in = Some(two);
        sec.revealed_in = Some(two);
        assert!(learned_in(&b, one).is_empty());
        assert_eq!(learned_in(&b, two), ["Tobin learns: The inn is mortgaged", "The reader finds out: The inn is mortgaged"]);
    }

    #[test]
    fn sections_to_learn_in_leave_out_parts_and_long_texts_are_cut() {
        let mut b = Book::default();
        let part = b.add_child(None, "Part One").unwrap();
        b.set_kind(part, NodeKind::Part);
        let ids: Vec<NodeId> = section_choices(&b).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, [b.roots[0].id]);
        assert_eq!(short(&"x".repeat(100)).chars().count(), 70);
        assert_eq!(short("  "), "(a secret with no text yet)");
    }
}
