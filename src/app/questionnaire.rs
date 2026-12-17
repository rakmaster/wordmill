use crate::model::CharacterQuestionnaire;
use eframe::egui;

pub(super) fn show(ui: &mut egui::Ui, id: crate::model::NodeId, answers: &mut CharacterQuestionnaire, open: bool) -> bool {
    let mut changed = false;
    ui.add_space(8.0);
    egui::CollapsingHeader::new("Questionnaire").open(open.then_some(true)).show(ui, |ui| {
        for (label, prompt, answer) in [
            (
                "Backstory",
                "What happened before the story that still shapes them?",
                &mut answers.backstory,
            ),
            (
                "Wants",
                "What do they want, and why does it matter to them?",
                &mut answers.wants,
            ),
            (
                "Fears",
                "What are they afraid of losing or facing?",
                &mut answers.fears,
            ),
            (
                "Voice",
                "How do they speak? What words or rhythms are theirs?",
                &mut answers.voice,
            ),
        ] {
            ui.label(egui::RichText::new(label).weak().small());
            ui.label(prompt);
            changed |= ui
                .add(
                    egui::TextEdit::multiline(answer)
                        .id(egui::Id::unique(("question", id, label)))
                        .lock_focus(true)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                )
                .changed();
            ui.add_space(4.0);
        }
    });
    changed
}
