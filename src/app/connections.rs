//! Connections on a character's or Background entry's page: what ties them
//! to the rest of the cast and the world, after the set-up of the game
//! *Fiasco*. Each connection shows on the pages at both of its ends.

use eframe::egui;

use super::bible::Names;
use super::{App, Side};
use crate::model::{Connection, ConnectionKind, NodeId};

/// A change the panel can't make in place.
pub(super) enum ConnAction {
    Add { other: NodeId },
    Remove(NodeId),
    /// Open the page of the entry at the other end.
    Open(NodeId),
}

/// The name of `id` for a connection row, and whether it's a character.
fn name_of(id: NodeId, people: &Names, places: &Names) -> (String, bool) {
    if let Some((_, n)) = people.iter().find(|(p, _)| *p == id) {
        (n.clone(), true)
    } else if let Some((_, n)) = places.iter().find(|(p, _)| *p == id) {
        (n.clone(), false)
    } else {
        ("(deleted)".into(), false)
    }
}

/// Indexes of `me`'s connections, grouped by kind in the order of
/// [`ConnectionKind::ALL`], each group in the order they were made.
fn order(conns: &[Connection], me: NodeId) -> Vec<usize> {
    let mut out: Vec<usize> = (0..conns.len()).filter(|&i| conns[i].other(me).is_some()).collect();
    out.sort_by_key(|&i| ConnectionKind::ALL.iter().position(|k| *k == conns[i].kind));
    out
}

/// The Connections list for `me`. Edits to kinds, labels and notes are made
/// in place, returning `true`; adding, removing and opening come back as an
/// action.
pub(super) fn connections_ui(
    ui: &mut egui::Ui,
    me: NodeId,
    conns: &mut [Connection],
    people: &Names,
    places: &Names,
) -> (bool, Option<ConnAction>) {
    let mut changed = false;
    let mut action = None;
    ui.heading("Connections");
    ui.weak(
        "What ties them to the others: a relationship, a need, an object or a place, as in a Fiasco set-up. \
         A connection shows on the pages at both ends.",
    );
    ui.add_space(4.0);
    let width = ui.available_width();
    for i in order(conns, me) {
        let c = &mut conns[i];
        let Some(other) = c.other(me) else { continue };
        let (name, _) = name_of(other, people, places);
        ui.push_id(c.id, |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("kind").selected_text(c.kind.title()).width(110.0).show_ui(ui, |ui| {
                    for k in ConnectionKind::ALL {
                        changed |= ui.selectable_value(&mut c.kind, k, k.title()).changed();
                    }
                });
                ui.label("with");
                if ui.link(&name).on_hover_text(format!("Open {name}")).clicked() {
                    action = Some(ConnAction::Open(other));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("\u{d7}").on_hover_text("Remove this connection").clicked() {
                        action = Some(ConnAction::Remove(c.id));
                    }
                });
            });
            changed |= ui
                .add(egui::TextEdit::singleline(&mut c.label).hint_text(c.kind.hint()).desired_width(width))
                .changed();
            changed |= ui
                .add(
                    egui::TextEdit::multiline(&mut c.notes)
                        .hint_text("Notes: how it started, what it could lead to")
                        .desired_rows(2)
                        .desired_width(width),
                )
                .changed();
            ui.add_space(8.0);
        });
    }
    ui.menu_button("+ Connection", |ui| {
        let mut any = false;
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (title, list) in [("Characters", people), ("Background", places)] {
                let others: Vec<&(NodeId, String)> = list.iter().filter(|(id, _)| *id != me).collect();
                if others.is_empty() {
                    continue;
                }
                any = true;
                ui.label(egui::RichText::new(title).small().weak());
                for (id, n) in others {
                    if ui.button(n).clicked() {
                        action = Some(ConnAction::Add { other: *id });
                        ui.close();
                    }
                }
                ui.add_space(4.0);
            }
        });
        if !any {
            ui.weak("Add another character or Background entry first.");
        }
    });
    (changed, action)
}

impl App {
    /// Carry out what the Connections list on `me`'s page asked for.
    pub(super) fn connection_action(&mut self, me: NodeId, a: ConnAction) {
        match a {
            ConnAction::Add { other } => {
                self.structural(|b| b.add_connection(me, other, ConnectionKind::Relationship).is_some())
            }
            ConnAction::Remove(id) => self.structural(|b| b.remove_connection(id)),
            ConnAction::Open(other) => {
                self.bible_map = false;
                if self.book.characters.iter().any(|c| c.id == other) {
                    self.side = Side::Characters;
                    self.selected_char = Some(other);
                } else {
                    self.side = Side::World;
                    self.selected_world = Some(other);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(id: NodeId, a: NodeId, b: NodeId, kind: ConnectionKind) -> Connection {
        Connection { id, a, b, kind, ..Connection::default() }
    }

    #[test]
    fn rows_group_by_kind_and_skip_others_connections() {
        let conns = [
            conn(10, 1, 2, ConnectionKind::Object),
            conn(11, 3, 4, ConnectionKind::Relationship),
            conn(12, 2, 1, ConnectionKind::Relationship),
            conn(13, 1, 5, ConnectionKind::Need),
            conn(14, 1, 6, ConnectionKind::Relationship),
        ];
        let ids: Vec<NodeId> = order(&conns, 1).into_iter().map(|i| conns[i].id).collect();
        assert_eq!(ids, [12, 14, 13, 10]);
    }

    #[test]
    fn the_other_end_is_named_from_either_list() {
        let people: Names = vec![(1, "Quixote".into())];
        let places: Names = vec![(2, "Montiel".into())];
        assert_eq!(name_of(1, &people, &places), ("Quixote".into(), true));
        assert_eq!(name_of(2, &people, &places), ("Montiel".into(), false));
        assert_eq!(name_of(9, &people, &places).0, "(deleted)");
    }
}
