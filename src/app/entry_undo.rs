use super::*;
use egui::{Event, Key, Modifiers};

#[derive(Clone, Copy, Debug)]
enum Pane {
    Timeline,
    Plot,
    Snowflake,
    Questionnaire,
}

impl Pane {
    fn select(self, app: &mut App, i: usize) -> egui::Id {
        let book = &app.book;
        match self {
            Self::Timeline => {
                let id = book.timeline[i].id;
                app.timeline_sel = Some(id);
                egui::Id::unique(("moment-when", id))
            }
            Self::Plot => {
                let section = &book.roots[0];
                let id = book.plotlines[i].id;
                app.plot_edit = Some((section.id, id, section.plot[&id].clone(), true));
                egui::Id::unique(("plot-note", section.id, id))
            }
            Self::Snowflake => {
                app.sf_step = 4;
                egui::Id::unique(("sf-synopsis", book.characters[i].id))
            }
            Self::Questionnaire => {
                let id = book.characters[i].id;
                app.selected_char = Some(id);
                egui::Id::unique(("question", id, "Backstory"))
            }
        }
    }

    fn value(self, book: &Book, i: usize) -> &str {
        match self {
            Self::Timeline => &book.timeline[i].when,
            Self::Plot => &book.roots[0].plot[&book.plotlines[i].id],
            Self::Snowflake => &book.characters[i].synopsis,
            Self::Questionnaire => &book.characters[i].questionnaire.backstory,
        }
    }

    fn check(self, initial: &str, reorder: bool) {
        let ctx = egui::Context::default();
        let mut app = App::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            None,
            false,
        );
        let mut book = Book::default();
        let mut after = None;
        for (i, value) in ["original", initial].into_iter().enumerate() {
            let name = format!("Entry {i}");
            after = Some(book.add_event(&name, after));
            book.timeline[i].when = value.into();
            let plot = book.add_plotline(&name);
            book.roots[0].plot.insert(plot, value.into());
            book.add_character(&name);
            book.characters[i].synopsis = value.into();
            book.characters[i].questionnaire.backstory = value.into();
        }
        app.load_book(book.clone(), None);
        let mut time = 0.0;
        let mut frame = |app: &mut App, events| {
            time += 2.0;
            let raw = egui::RawInput {
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                app.history_shortcuts(ui.ctx());
                match self {
                    Self::Timeline => app.timeline_ui(ui),
                    Self::Plot => app.plot_tab(ui),
                    Self::Snowflake => app.snowflake_ui(ui),
                    Self::Questionnaire => {
                        let c = app
                            .book
                            .characters
                            .iter_mut()
                            .find(|c| Some(c.id) == app.selected_char)
                            .unwrap();
                        ui.push_id(c.id, |ui| {
                            super::questionnaire::show(ui, c.id, &mut c.questionnaire, true)
                        });
                    }
                }
            });
            out.textures_delta.clear();
        };
        let shortcut = |modifiers| Event::Key {
            key: Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let undo = || vec![shortcut(Modifiers::COMMAND)];
        let redo = || vec![shortcut(Modifiers::COMMAND | Modifiers::SHIFT)];
        for second in [false, true] {
            // Moving B into the old row of A must not transfer widget state.
            if second && reorder {
                app.book.timeline.swap(0, 1);
                app.book.characters.swap(0, 1);
                app.book.plotlines.swap(0, 1);
            }
            let i = usize::from(second && !reorder);
            let id = self.select(&mut app, i);
            frame(&mut app, vec![]);
            ctx.memory_mut(|m| m.request_focus(id));
            frame(&mut app, vec![]);
            assert!(ctx.memory(|m| m.has_focus(id)));
            if second {
                frame(&mut app, undo());
                assert_eq!(self.current(&app, i), initial);
                frame(&mut app, redo());
                assert_eq!(self.current(&app, i), initial);
            }
            frame(&mut app, vec![Event::Text("!".into())]);
            frame(&mut app, vec![]);
            let edited = self.current(&app, i).to_owned();
            assert!(edited.contains('!'));
            frame(&mut app, undo());
            assert_eq!(
                self.current(&app, i),
                if second { initial } else { "original" }
            );
            frame(&mut app, redo());
            assert_eq!(self.current(&app, i), edited);
            ctx.memory_mut(|m| m.surrender_focus(id));
            frame(&mut app, vec![]);
            assert_eq!(self.value(&app.book, i), edited);
        }

        let path = std::env::temp_dir().join(format!(
            "wordmill-undo-{}-{self:?}.novel",
            std::process::id()
        ));
        crate::model::write_book_file(&path, &app.book).unwrap();
        let (saved, _) = crate::model::read_book_file(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let b = usize::from(!reorder);
        let expected = self.value(&app.book, b).to_owned();
        // Opening a different book with matching IDs must clear the same state as reopening.
        for (next, i, value) in [(saved, b, expected.as_str()), (book, 1, initial)] {
            app.load_book(next, None);
            let id = self.select(&mut app, i);
            frame(&mut app, vec![]);
            ctx.memory_mut(|m| m.request_focus(id));
            frame(&mut app, vec![]);
            assert!(ctx.memory(|m| m.has_focus(id)));
            for events in [undo(), redo()] {
                frame(&mut app, events);
                assert_eq!(self.current(&app, i), value);
            }
        }
    }

    fn current(self, app: &App, i: usize) -> &str {
        if let Self::Plot = self {
            &app.plot_edit.as_ref().unwrap().2
        } else {
            self.value(&app.book, i)
        }
    }
}

fn check_entries(pane: Pane) {
    for initial in ["", "existing"] {
        for reorder in [false, true] {
            pane.check(initial, reorder);
        }
    }
}

#[test]
fn timeline_undo_stays_with_entry() {
    check_entries(Pane::Timeline);
}

#[test]
fn plot_undo_stays_with_entry() {
    check_entries(Pane::Plot);
}

#[test]
fn snowflake_undo_stays_with_entry() {
    check_entries(Pane::Snowflake);
}

#[test]
fn questionnaire_undo_stays_with_entry() {
    check_entries(Pane::Questionnaire);
}
