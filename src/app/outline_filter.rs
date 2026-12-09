//! Filter sections by status, point-of-view character, label or plotline.

use super::*;
use crate::icons::Icon;
use crate::model::{Node, Status};
use status::dot_label;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Status(Option<Status>),
    Pov(Option<NodeId>),
    Label(String),
    Plotline(NodeId),
}

impl Filter {
    pub(super) fn is_all(&self) -> bool {
        *self == Filter::All
    }

    pub(super) fn matches(&self, n: &Node) -> bool {
        match self {
            Filter::All => true,
            Filter::Status(s) => n.status == *s,
            Filter::Pov(p) => n.pov == *p,
            Filter::Label(l) => n.has_label(l),
            Filter::Plotline(p) => n.plot.contains_key(p),
        }
    }
}

impl App {
    /// How many sections match the filter, out of how many.
    pub(super) fn match_count(&self) -> (usize, usize) {
        fn walk(nodes: &[Node], f: &Filter, out: &mut (usize, usize)) {
            for n in nodes {
                out.1 += 1;
                if f.matches(n) {
                    out.0 += 1;
                }
                walk(&n.children, f, out);
            }
        }
        let mut out = (0, 0);
        walk(&self.book.roots, &self.outline_filter, &mut out);
        out
    }

    /// Show the active filter and its count below the outline toolbar.
    pub(super) fn match_note(&self, ui: &mut egui::Ui) {
        let filter = &self.outline_filter;
        if filter.is_all() {
            return;
        }
        let (n, total) = self.match_count();
        let name = self.filter_name(filter);
        let summary = format!("Showing {name} — {n} of {total} sections match");
        ui.add(egui::Label::new(egui::RichText::new(&summary).small().weak()).truncate())
            .on_hover_text(summary);
    }

    fn filter_name(&self, f: &Filter) -> String {
        match f {
            Filter::All => "All".into(),
            Filter::Status(Some(s)) => s.label().into(),
            Filter::Label(label) => label.clone(),
            Filter::Status(None) => "No status".into(),
            Filter::Pov(None) => "No POV".into(),
            Filter::Plotline(id) => self.book.plotlines.iter().find(|p| p.id == *id)
                .map_or("Plotline", |p| p.name.as_str()).to_owned(),
            Filter::Pov(id) => self.book.pov_name(*id).unwrap_or("POV").to_owned(),
        }
    }

    /// The filter button at the top of the outline. Returns a new filter
    /// when one is picked.
    pub(super) fn outline_filter_ui(&self, ui: &mut egui::Ui) -> Option<Filter> {
        let f = &self.outline_filter;
        let active = (!f.is_all()).then(|| ui.visuals().selection.stroke.color);
        let mut chosen = None;
        header::icon_menu(ui, Icon::Filter, active, "Filter sections", |ui| {
            let statuses = self.book.status_counts();
            let povs = self.book.pov_counts();
            let mut pick = |ui: &mut egui::Ui, choice: Filter, dot: Option<Status>, n: Option<usize>| {
                let name = self.filter_name(&choice);
                let label = n.map_or(name.clone(), |n| format!("{name} ({n})"));
                if dot_label(ui, *f == choice, dot, &label).clicked() {
                    chosen = Some(choice);
                    ui.close();
                }
            };
            pick(ui, Filter::All, None, None);
            ui.separator();
            ui.weak("Status");
            for s in Status::ALL {
                pick(ui, Filter::Status(Some(s)), Some(s), Some(statuses.get(&Some(s)).copied().unwrap_or(0)));
            }
            pick(ui, Filter::Status(None), None, Some(statuses.get(&None).copied().unwrap_or(0)));
            if !self.book.characters.is_empty() {
                ui.separator();
                ui.weak("Point of view");
                for c in &self.book.characters {
                    let n = povs.get(&Some(c.id)).copied().unwrap_or(0);
                    pick(ui, Filter::Pov(Some(c.id)), None, Some(n));
                }
                pick(ui, Filter::Pov(None), None, Some(povs.get(&None).copied().unwrap_or(0)));
            }
            let labels = self.book.labels();
            if !labels.is_empty() {
                ui.separator();
                ui.weak("Labels");
                for (l, n) in labels {
                    pick(ui, Filter::Label(l), None, Some(n));
                }
            }
            if !self.book.plotlines.is_empty() {
                let counts = self.book.plotline_counts();
                ui.separator();
                ui.weak("Plotlines");
                for p in &self.book.plotlines {
                    pick(ui, Filter::Plotline(p.id), None, Some(counts.get(&p.id).copied().unwrap_or(0)));
                }
            }
        });
        chosen
    }
}

/// The characters a section's point of view can be: id and display name.
pub(super) fn pov_choices(book: &crate::model::Book) -> Vec<(NodeId, String)> {
    book.characters
        .iter()
        .map(|c| (c.id, if c.name.trim().is_empty() { "(unnamed)".to_string() } else { c.name.clone() }))
        .collect()
}

/// Choices for a section's point of view. Returns the one picked, if any.
pub(super) fn pov_menu(ui: &mut egui::Ui, choices: &[(NodeId, String)], current: Option<NodeId>) -> Option<Option<NodeId>> {
    if choices.is_empty() {
        ui.weak("Add characters in the Characters view, then choose whose point of view this section is told from.");
        return None;
    }
    let mut picked = None;
    for (id, name) in choices {
        if ui.add(egui::Button::selectable(current == Some(*id), name)).clicked() {
            picked = Some(Some(*id));
        }
    }
    ui.separator();
    if ui.add(egui::Button::selectable(current.is_none(), "No POV")).clicked() {
        picked = Some(None);
    }
    if picked.is_some() {
        ui.close();
    }
    picked
}
