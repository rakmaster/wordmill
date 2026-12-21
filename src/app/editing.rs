//! The Edit workspace and its document, controls and status bar.

use crate::{editor, pages, search};
use crate::editor::{Env, FormatCmd, SpellAction};
use crate::model::NodeKind;
use crate::search::Match;
use eframe::egui::{Align, Color32, FontFamily, FontId, Key, Sense, self, vec2};
use super::{App, OutlineAction, Side, Tab, WORD_COUNT_SECS, bible, cards, fmt_thousands, header, outline_filter, outline_rename_id, plot, secrets, title_rename_id};

impl App {
    /// The selected section: its type, title, synopsis and text. In focus mode
    /// only the text is shown.
    pub(super) fn document_ui(&mut self, ui: &mut egui::Ui, matches: &[Match], fmt: Option<(egui::Id, FormatCmd)>, focus: bool) {
        let App {
            book,
            spell,
            spell_on,
            grammar,
            grammar_on,
            grammar_off,
            check_on,
            check_memo,
            terminal,
            vi_on,
            vi,
            vi_keys,
            vi_effects,
            vi_layout,
            vi_shown,
            vi_node,
            find,
            selected,
            font_size,
            manuscript_format,
            scroll_request,
            goto,
            last_focus,
            fmt_focus,
            recorder,
            dirty,
            ..
        } = self;

        let Some(id) = selected.filter(|s| book.find(*s).is_some()) else {
            ui.centered_and_justified(|ui| ui.weak("Add a section in the outline to start writing."));
            return;
        };

        let current = if find.open {
            matches.get(find.current).map(|m| (m.node, m.range.clone()))
        } else {
            None
        };
        let query = (find.open && !find.query.needle.is_empty()).then_some(&find.query);
        let mut spell_actions = Vec::new();
        if *vi_node != Some(id) {
            vi.reset();
            *vi_node = Some(id);
            *vi_layout = None;
            *vi_shown = None;
        }
        let vi_env = vi_on.then(|| editor::ViEnv {
            vi,
            keys: std::mem::take(vi_keys),
            effects: vi_effects,
            layout: vi_layout,
            shown: vi_shown,
        });
        let mut env = Env {
            spell: spell_on.then_some(&*spell),
            grammar: grammar_on.then_some(&*grammar),
            spell_actions: &mut spell_actions,
            query,
            current,
            fmt,
            goto: goto.take(),
            font_size: *font_size,
            manuscript: *manuscript_format,
            terminal: *terminal,
            memo: (*check_on == crate::settings::CheckOn::Save).then_some(check_memo),
            vi: vi_env,
            last_focus,
        };
        let povs = outline_filter::pov_choices(book);
        let all_labels = book.labels();
        let (people, places) = bible::cast(book);
        let plotlines = plot::plot_choices(book);
        let learned = secrets::learned_in(book, id);
        let mut new_selected = None;
        let serif_bold = FontFamily::Name(editor::SERIF_BOLD.into());

        // vi's `z`, Ctrl-e and Ctrl-y, from last frame's offset.
        let scroll_by = editor::vi_scroll_id();
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if let Some(dy) = ui.data_mut(|d| d.remove_temp::<f32>(scroll_by)) {
            let was = ui.data(|d| d.get_temp::<f32>(scroll_by.with("offset"))).unwrap_or(0.0);
            area = area.vertical_scroll_offset((was + dy).max(0.0));
        }
        let scrolled = area.show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(if focus { 0.0 } else { 12.0 });
                // The terminal page widens to its 80 columns.
                let column = if env.terminal { editor::terminal_page_width(env.font_size) } else if focus { 552.0 } else { 542.0 };
                ui.set_max_width(ui.available_width().max(1.0).min(column));
                let pov_color = book.find(id).and_then(|n| n.pov).and_then(|p| cards::pov_color(book, p));
                let Some(node) = book.find_mut(id) else { return };
                let top = ui.cursor().top();
                let kind = node.kind();
                if !focus {
                    let choices =
                        header::Choices { povs: &povs, labels: &all_labels, people: &people, places: &places, pov_color, plotlines: &plotlines };
                    let font = FontId::new(22.0, serif_bold.clone());
                    let rename = title_rename_id(id);
                    if editor::is_renaming(ui.ctx(), rename) {
                        new_selected = Some(id);
                        *fmt_focus = None;
                        if let editor::Renamed::Done(t) = editor::rename_field(ui, rename, font) {
                            *dirty |= t != node.title;
                            node.title = t;
                        }
                    } else {
                        let (text, color) = if node.title.trim().is_empty() {
                            ("Untitled", ui.visuals().weak_text_color())
                        } else {
                            (node.title.as_str(), ui.visuals().text_color())
                        };
                        let t = ui
                            .horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(egui::RichText::new(text).font(font).color(color))
                                        .sense(egui::Sense::click()),
                                )
                            })
                            .inner
                            .on_hover_text("Double-click to rename");
                        if t.clicked() {
                            new_selected = Some(id);
                        }
                        if t.double_clicked() {
                            editor::start_rename(ui.ctx(), rename, &node.title);
                        }
                        t.context_menu(|ui| {
                            if ui.button("Rename").clicked() {
                                editor::start_rename(ui.ctx(), rename, &node.title);
                                ui.close();
                            }
                        });
                    }

                    ui.add_space(7.0);
                    *dirty |= header::header_row(ui, node, &choices);
                    for line in &learned {
                        ui.label(egui::RichText::new(format!("Secret \u{b7} {line}")).small().weak())
                            .on_hover_text("From Secrets on the Characters and Background pages");
                    }
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Synopsis").weak().small());
                    let s = ui.add(
                        egui::TextEdit::multiline(&mut node.synopsis)
                            .id(egui::Id::unique(("syn", id)))
                            .hint_text("What happens in this section?")
                            .lock_focus(true)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    if s.has_focus() {
                        new_selected = Some(id);
                        *fmt_focus = None;
                    }
                    *dirty |= s.changed();
                }
                if !focus {
                    ui.add_space(12.0);
                }
                if scroll_request.take_if(|r| *r == id).is_some() {
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(ui.max_rect().left(), top),
                        vec2(10.0, 20.0),
                    );
                    ui.scroll_to_rect(rect, Some(Align::TOP));
                }
                if kind == NodeKind::Part && node.body.trim().is_empty() {
                    ui.weak("A part only groups the chapters beneath it, so it has no text of its own.");
                } else {
                    if kind == NodeKind::Part {
                        ui.colored_label(
                            Color32::from_rgb(200, 140, 40),
                            "This part contains text. Move it into a chapter, or change the type.",
                        );
                    }
                    let rows = if focus { 40 } else { 24 };
                    let before = env.last_focus.is_some_and(|f| f == id);
                    let page = if env.terminal { crate::theme::terminal_page(ui.visuals()) } else { ui.visuals().extreme_bg_color };
                    egui::Frame::NONE.fill(page)
                        .corner_radius(3.0)
                        .inner_margin(egui::Margin::symmetric(editor::PAGE_MARGIN, if focus { 10 } else { 24 }))
                        .show(ui, |ui| {
                            let before = recorder.before_input(node, ui);
                            if editor::body_editor(ui, node, &mut env, rows, fmt_focus) {
                                *dirty = true;
                                recorder.observe(node, before, ui);
                            }
                            // In vi the page runs on for a screen past the
                            // end, so `zt`, `z.` and Ctrl-e can bring the
                            // last paragraphs up to the top or middle.
                            if env.vi.is_some() {
                                ui.add_space(ui.clip_rect().height());
                            }
                        });
                    if !before && env.last_focus.is_some_and(|f| f == id) {
                        new_selected = Some(id);
                    }
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(scroll_by.with("offset"), scrolled.state.clamped_offset().y));
        if !spell_actions.is_empty() {
            *check_memo = None;
        }
        for action in spell_actions {
            match action {
                SpellAction::Ignore(word) => spell.add_word(&word),
                SpellAction::IgnoreGrammar(key) => grammar.ignore(key),
                SpellAction::GrammarRuleOff(rule) => {
                    if !grammar_off.contains(&rule) {
                        grammar_off.push(rule);
                        grammar.set_off_rules(grammar_off);
                    }
                }
                SpellAction::Add(word) => {
                    spell.add_word(&word);
                    if !book.custom_words.contains(&word) {
                        book.custom_words.push(word);
                        *dirty = true;
                    }
                }
            }
        }
        if let Some(s) = new_selected {
            *selected = Some(s);
        }
    }

    // ---------- window layout ----------

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            self.recorder.status(ui);
            // Counting a long book every frame slows typing; a few times a
            // second is plenty for the status bar.
            let now = ui.input(|i| i.time);
            if now - self.word_total.0 > WORD_COUNT_SECS {
                self.word_total = (now, self.book.total_word_count(), super::notes::note_count(&self.book));
            } else {
                ui.ctx().request_repaint_after_secs(WORD_COUNT_SECS as f32);
            }
            let words = self.word_total.1;
            let count = match self.book.goals.percent(words) {
                Some(pct) => format!(
                    "{} words · {} of {}",
                    fmt_thousands(words),
                    if pct == 0 && words > 0 { "under 1%".to_string() } else { format!("{pct}%") },
                    fmt_thousands(self.book.goals.target_words.unwrap_or(0) as usize)
                ),
                None => format!("{} words", fmt_thousands(words)),
            };
            let resp = ui
                .add(egui::Label::new(count).sense(Sense::click()))
                .on_hover_text(
                    "Words in your sections. The cover, title page and copyright page aren't counted. \
                     Click for a length target, a writing log and sprints.",
                );
            if self.sprint.is_some() {
                ui.separator();
            }
            if let Some(s) = self.sprint_status(ui)
                && s.clicked()
            {
                egui::Popup::toggle_id(ui.ctx(), egui::Popup::default_response_id(&resp));
            }
            egui::Popup::from_toggle_button_response(&resp)
                .align(egui::RectAlign::TOP_START)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| self.target_ui(ui));
            ui.label(format!("about {} pages", fmt_thousands(pages::estimated_pages(words))))
                .on_hover_text(format!(
                    "The usual estimate of {} words a page, so it doesn't change with screen size. \
                     The cover, title page and copyright page aren't counted.",
                    pages::WORDS_PER_PAGE
                ));
            if self.front.is_none()
                && let Some(n) = self.selected.and_then(|s| self.book.find(s)) {
                    ui.separator();
                    ui.label(format!("{} in section", fmt_thousands(n.word_count())));
                }
            self.notes_status(ui, self.word_total.2);
            let vi = self.vi.status();
            if self.vi_on && !vi.is_empty() {
                ui.separator();
                ui.label(egui::RichText::new(vi).monospace().strong());
            }
            ui.separator();
            ui.weak(
                self.path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Unsaved".into()),
            );
            self.activity_status(ui);
        });
    }

    pub(super) fn format_bar(ui: &mut egui::Ui, state: editor::FormattingState, include_note: bool) -> (Option<FormatCmd>, bool) {
        let mut fmt = None;
        let mut pointer_on_menu = false;
        let toolbar = ui.vertical(|ui| {
            ui.add_space(12.0);
            ui.weak("PARAGRAPH STYLE");
            ui.separator();
            use crate::format::{ListKind, ParagraphStyle};
            egui::ComboBox::from_id_salt("fmt_paragraph")
                .selected_text(state.paragraph.label())
                .width((ui.available_width() - 16.0).max(112.0))
                .show_ui(ui, |ui| {
                    for (style, cmd) in [
                        (ParagraphStyle::Body, FormatCmd::Body),
                        (ParagraphStyle::Heading(1), FormatCmd::Heading(1)),
                        (ParagraphStyle::Heading(2), FormatCmd::Heading(2)),
                        (ParagraphStyle::Heading(3), FormatCmd::Heading(3)),
                        (ParagraphStyle::List(ListKind::Unordered), FormatCmd::UnorderedList),
                        (ParagraphStyle::List(ListKind::Ordered), FormatCmd::OrderedList),
                    ] {
                        if ui.selectable_label(state.paragraph == style, style.label()).clicked() {
                            fmt = Some(cmd);
                        }
                    }
                    pointer_on_menu |= ui.rect_contains_pointer(ui.min_rect());
                });
            ui.add_space(14.0);
            ui.weak("EMPHASIS");
            ui.separator();
            ui.horizontal(|ui| {
                for (i, (label, cmd, hover)) in [
                    // In the book's serif, so B is really bold (the interface font has no bold).
                    (
                        egui::RichText::new("B").font(FontId::new(15.0, FontFamily::Name(editor::SERIF_BOLD.into()))),
                        FormatCmd::Bold,
                        "Bold (Cmd/Ctrl+B)",
                    ),
                    (
                        egui::RichText::new("I").font(FontId::new(15.0, FontFamily::Name(editor::SERIF.into()))).italics(),
                        FormatCmd::Italic,
                        "Italic (Cmd/Ctrl+I)",
                    ),
                    (
                        egui::RichText::new("U").font(FontId::new(15.0, FontFamily::Name(editor::SERIF.into()))).underline(),
                        FormatCmd::Underline,
                        "Underline (Cmd/Ctrl+U)",
                    ),
                ].into_iter().enumerate() {
                    let mixed = state.inline[i] == editor::InlineSelection::Mixed;
                    let label = if mixed { label.color(ui.visuals().selection.stroke.color) } else { label };
                    let response = ui.add(egui::Button::new(label).min_size(vec2(30.0, 24.0))
                        .selected(state.inline[i] == editor::InlineSelection::On));
                    if mixed {
                        let y = response.rect.bottom() - 4.0;
                        let x = response.rect.center().x;
                        ui.painter().hline(x - 4.0..=x + 4.0, y, ui.visuals().selection.stroke);
                    }
                    let hover = if mixed { format!("{hover}— mixed selection") } else { hover.into() };
                    if response.on_hover_text(hover).clicked() {
                        fmt = Some(cmd);
                    }
                }
            });
            if include_note {
                ui.add_space(14.0);
                ui.weak("WRITING");
                ui.separator();
                if ui
                    .add(egui::Button::new("Add note").corner_radius(14.0).fill(crate::editor::note_fill(ui.visuals())).min_size(vec2(44.0, 24.0)))
                    .on_hover_text(
                        "A note to yourself, in [[double brackets]]. Notes never print or export, \
                         and aren't counted as words. (Cmd/Ctrl+Shift+N)",
                    )
                    .clicked()
                {
                    fmt = Some(FormatCmd::Note);
                }
            }
        });
        (fmt, toolbar.response.contains_pointer() || pointer_on_menu)
    }

    pub(super) fn manuscript_outline(&mut self, ui: &mut egui::Ui, focus: bool) {
        let visible = if focus {
            self.focus.as_ref().is_some_and(|view| view.outline)
        } else {
            self.edit_outline
        };
        let mut show = visible;
        let mut actions = Vec::new();
        if visible {
            egui::Panel::left("manuscript_outline").default_size(212.0).min_size(200.0).frame(Self::workspace_column(ui))
                .show(ui, |ui| {
                    show = !Self::format_panel_header(ui, "Outline", "‹", "Hide outline");
                    actions = self.outline_ui(ui, true);
                });
        } else {
            show = Self::collapsed_column(ui, egui::Panel::left("outline_strip"), "›", "Show outline");
        }
        if focus {
            if let Some(view) = &mut self.focus {
                view.outline = show;
            }
        } else {
            self.edit_outline = show;
        }

        let typing = ui.ctx().memory(|m| m.focused().is_some())
            || actions.iter().any(|action| matches!(action, OutlineAction::Rename(..)));
        if visible && self.front.is_none() && !typing && ui.input(|i| i.key_pressed(Key::Enter))
            && let Some(node) = self.selected.and_then(|id| self.book.find(id))
        {
            editor::start_rename(ui.ctx(), outline_rename_id(node.id), &node.title);
        }
        self.apply_outline_actions(ui.ctx(), actions);
    }

    pub(super) fn apply_outline_actions(&mut self, ctx: &egui::Context, actions: Vec<OutlineAction>) {
        for action in actions {
            let added = matches!(action, OutlineAction::AddRoot | OutlineAction::AddChild(_) | OutlineAction::AddAfter(_));
            self.apply(action);
            if added && let Some(node) = self.selected.and_then(|id| self.book.find(id)) {
                editor::start_rename(ctx, outline_rename_id(node.id), &node.title);
            }
        }
    }

    pub(super) fn writing_inspector(&mut self, ui: &mut egui::Ui, focus: bool) -> (Option<FormatCmd>, bool) {
        let visible = if focus {
            self.focus.as_ref().is_some_and(|view| view.inspector)
        } else if self.side == Side::World {
            self.background_inspector
        } else {
            self.edit_inspector
        };
        let mut show = visible;
        let mut result = (None, false);
        if visible {
            let ctx = ui.ctx();
            let formatting = self.fmt_focus.filter(|id| ctx.memory(|m| m.has_focus(*id))).and_then(|id| {
                if self.side == Side::Text {
                    self.book.find(self.selected?).filter(|node| egui::Id::unique(("body", node.id)) == id)
                        .map(|node| editor::formatting_state(ctx, id, &node.body))
                } else {
                    self.book.world.iter().find(|entry| egui::Id::unique(("world-description", entry.id)) == id)
                        .map(|entry| editor::formatting_state(ctx, id, &entry.description))
                }
            }).unwrap_or_default();
            egui::Panel::right("writing_inspector").resizable(false).exact_size(271.0).frame(Self::workspace_column(ui))
                .show(ui, |ui| {
                    show = !Self::format_panel_header(ui, "Formatting", "›", "Hide formatting controls");
                    result = Self::format_bar(ui, formatting, true);
                });
        } else {
            show = Self::collapsed_column(ui, egui::Panel::right("inspector_strip"), "‹", "Show formatting controls");
        }
        if focus {
            if let Some(view) = &mut self.focus {
                view.inspector = show;
            }
        } else if self.side == Side::World {
            self.background_inspector = show;
        } else {
            self.edit_inspector = show;
        }
        result
    }

    pub(super) fn keep_formatting_focus(&self, ui: &egui::Ui, pointer_inside: bool) -> Option<egui::SurrenderFocusOn> {
        let keep = pointer_inside && self.fmt_focus.is_some_and(|id| ui.memory(|m| m.has_focus(id)));
        keep.then(|| ui.ctx().options_mut(|options| {
            std::mem::replace(&mut options.input_options.surrender_focus_on, egui::SurrenderFocusOn::Never)
        }))
    }

    pub(super) fn edit_tab(&mut self, ui: &mut egui::Ui, mut fmt: Option<FormatCmd>) {
        if self.side == Side::Text && self.tab == Tab::Audio {
            self.audio_workspace(ui);
            return;
        }
        match self.side {
            Side::Text => self.manuscript_outline(ui, false),
            Side::Characters => self.story_sidebar(ui, "Characters", Self::character_list_ui),
            Side::World => self.story_sidebar(ui, "Background", Self::world_list_ui),
            Side::Timeline => self.story_sidebar(ui, "Moments", Self::timeline_list_ui),
            Side::History => self.story_sidebar(ui, "Saved versions", Self::history_list_ui),
            Side::Cards | Side::Plot => unreachable!("board views use their own layout"),
        }
        let writing = (self.side == Side::Text && self.front.is_none()) || self.side == Side::World;
        let (command, on_inspector) = if writing {
            self.writing_inspector(ui, false)
        } else {
            (None, false)
        };
        fmt = command.or(fmt);
        let surrender = self.keep_formatting_focus(ui, on_inspector);

        egui::CentralPanel::default().show(ui, |ui| {
            let search = |app: &Self| {
                if app.find.open && !app.find.query.needle.is_empty() {
                    search::find_all(&app.book, &app.find.query)
                } else {
                    Vec::new()
                }
            };
            let mut matches = search(self);
            if self.find.open {
                if self.find_bar(ui, &matches) || !self.find.open {
                    matches = search(self);
                }
                ui.separator();
            }
            if !matches.is_empty() {
                self.find.current = self.find.current.min(matches.len() - 1);
            }
            if self.find.open && self.find.focus {
                self.show_text();
            }
            let fmt = self.fmt_focus.zip(fmt);
            match self.side {
                Side::Characters => self.characters_ui(ui),
                Side::World => self.world_ui(ui, fmt),
                Side::Timeline => self.timeline_ui(ui),
                Side::Text => match self.front {
                    Some(f) => self.front_ui(ui, f),
                    None => self.document_ui(ui, &matches, fmt, false),
                },
                Side::History => self.history_ui(ui),
                Side::Cards | Side::Plot => unreachable!("board views use their own layout"),
            }
        });
        if let Some(surrender) = surrender {
            ui.ctx().options_mut(|options| options.input_options.surrender_focus_on = surrender);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::text::{CCursor, CCursorRange};
    use egui::text_edit::TextEditState;

    #[test]
    fn workspace_rail_and_text_tabs_keep_independent_navigation() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        let frame = |app: &mut App, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 800.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                app.workspace_navigation(ui);
                egui::CentralPanel::default().show(ui, |_| {});
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap().nodes.into_iter()
                .filter_map(|(_, node)| Some((node.label()?.to_owned(), node.bounds()?)))
                .collect::<Vec<_>>()
        };
        let _ = frame(&mut app, vec![]);
        let click = |app: &mut App, label| {
            let widgets = frame(app, vec![]);
            let (_, bounds) = widgets.iter().find(|(name, _)| name == label).unwrap();
            let point = egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32);
            let event = |pressed| egui::Event::PointerButton {
                pos: point, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            };
            let _ = frame(app, vec![egui::Event::PointerMoved(point), event(true)]);
            let _ = frame(app, vec![event(false)]);
        };

        let mut rail: Vec<_> = frame(&mut app, vec![]).into_iter()
            .filter(|(name, _)| Side::ALL.iter().any(|side| side.label() == name))
            .collect();
        rail.sort_by(|a, b| a.1.y0.total_cmp(&b.1.y0));
        assert_eq!(rail.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), Side::ALL.map(Side::label));
        click(&mut app, "Audio");
        assert!(app.side == Side::Text && app.tab == Tab::Audio);
        click(&mut app, "Plot");
        assert_eq!(app.side, Side::Plot);
        assert!(!frame(&mut app, vec![]).iter().any(|(name, _)| name == "Audio"));
        click(&mut app, "Text");
        assert!(app.side == Side::Text && app.tab == Tab::Audio);
        click(&mut app, "Edit");
        assert!(app.tab == Tab::Edit);
    }

    #[test]
    fn workspace_status_opens_notes_and_writing_tools() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        app.book.roots[0].body = "One two. [[Check the opening]]".into();
        let frame = |app: &mut App, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 800.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::Panel::bottom("status").show(ui, |ui| app.status_bar(ui));
                app.workspace_navigation(ui);
                app.edit_tab(ui, None);
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap().nodes
                .into_iter().filter_map(|(_, node)| Some((node.label().or_else(|| node.value())?.to_owned(), node.bounds()?)))
                .collect::<Vec<_>>()
        };
        let _ = frame(&mut app, vec![]);
        let click = |app: &mut App, label| {
            let widgets = frame(app, vec![]);
            let (_, bounds) = widgets.iter().find(|(name, _)| name == label)
                .unwrap_or_else(|| panic!("Missing control {label}"));
            let pos = egui::pos2(((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
            let event = |pressed| egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            };
            let _ = frame(app, vec![egui::Event::PointerMoved(pos), event(true)]);
            let _ = frame(app, vec![event(false)]);
        };
        click(&mut app, "1 note");
        click(&mut app, "Check the opening");
        assert_eq!(app.selected, Some(app.book.roots[0].id));

        click(&mut app, "2 words");
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique("target_words_input"), "80000".to_owned()));
        click(&mut app, "Set target");
        assert_eq!(app.book.goals.target_words, Some(80_000));
        click(&mut app, "Keep a writing log for this book");
        assert!(app.book.goals.log_on);
        click(&mut app, "Start sprint");
        assert!(app.sprint.is_some());
    }

    #[test]
    fn provenance_follows_body_input() {
        let ctx = egui::Context::default();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        app.spell_on = false;
        app.grammar_on = false;
        app.book.roots[0].body.clear();
        let dir = tempfile::tempdir().unwrap();
        app.recorder = crate::provenance::Recorder::test_session(&app.book, dir.path());
        let editor = egui::Id::unique(("body", app.book.roots[0].id));
        let frame = |app: &mut App, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 800.0))),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| app.edit_tab(ui, None)).textures_delta.clear();
        };
        frame(&mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(editor));
        frame(&mut app, vec![egui::Event::Text("a".into())]);
        frame(&mut app, vec![egui::Event::Paste("draft".into())]);
        assert_eq!(app.book.roots[0].body, "adraft");
        assert_eq!(app.recorder.pending_sources(), ["typed", "pasted"]);
        app.recorder.saved(&app.book);
        assert!(app.recorder.pending_sources().is_empty());
    }

    #[test]
    fn formatting_controls_keep_the_manuscript_selection() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        app.spell_on = false;
        app.grammar_on = false;
        app.book.roots[0].body = "First line\nSecond line\nThird line".into();
        let editor = egui::Id::unique(("body", app.book.roots[0].id));
        let frame = |app: &mut App, events, format_command| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 800.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.edit_tab(ui, format_command));
            output.textures_delta.clear();
            output
        };
        let location = |output: egui::FullOutput, label: &str| {
            let bounds = output.platform_output.accesskit_update.unwrap().nodes.into_iter()
                .find_map(|(_, node)| {
                    let matches = node.label() == Some(label) || node.value() == Some(label);
                    matches.then(|| node.bounds()).flatten()
                })
                .unwrap_or_else(|| panic!("Missing formatting control: {label}"));
            egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32)
        };
        let click = |app: &mut App, point, pressed| {
            frame(app, vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point, button: egui::PointerButton::Primary, pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ], None)
        };
        let _ = frame(&mut app, vec![], None);
        let mut state = TextEditState::load(&ctx, editor).unwrap();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new("First line\nSecond line".len()))));
        state.store(&ctx, editor);
        ctx.memory_mut(|m| m.request_focus(editor));

        let list = location(frame(&mut app, vec![], None), "Body");
        let _ = click(&mut app, list, true);
        assert!(ctx.memory(|m| m.has_focus(editor)));
        let _ = click(&mut app, list, false);
        assert!(ctx.memory(|m| m.has_focus(editor)));
        let bullet = location(frame(&mut app, vec![], None), "Bulleted list");
        let _ = click(&mut app, bullet, true);
        assert!(ctx.memory(|m| m.has_focus(editor)));
        let _ = click(&mut app, bullet, false);
        assert!(ctx.memory(|m| m.has_focus(editor)));
        assert_eq!(app.book.roots[0].body, "- First line\n- Second line\nThird line");
        let selection = TextEditState::load(&ctx, editor).unwrap().cursor.char_range().unwrap();
        let [start, end] = selection.sorted_cursors();
        let selected = "- First line\n- Second line";
        assert_eq!(&app.book.roots[0].body[start.index.0..end.index.0], selected);

        let bold = location(frame(&mut app, vec![], None), "B");
        let _ = click(&mut app, bold, true);
        assert!(ctx.memory(|m| m.has_focus(editor)));
        let _ = click(&mut app, bold, false);
        assert!(ctx.memory(|m| m.has_focus(editor)));
        let from_button = app.book.roots[0].body.clone();
        assert_eq!(from_button, "- **First line**\n- **Second line**\nThird line");

        // Native menu and keyboard shortcuts supply their command to edit_tab.
        let _ = frame(&mut app, vec![], Some(FormatCmd::Bold));
        assert_eq!(app.book.roots[0].body, format!("{selected}\nThird line"));
        let _ = frame(&mut app, vec![], Some(FormatCmd::Bold));
        assert_eq!(app.book.roots[0].body, from_button);
        assert!(ctx.memory(|m| m.has_focus(editor)));
        app.launcher = false;
        app.menu_history(&ctx, true);
        assert_eq!(app.book.roots[0].body, format!("{selected}\nThird line"));
        app.menu_history(&ctx, false);
        assert_eq!(app.book.roots[0].body, from_button);

        // Between words, the toggles wait for text without saving empty markers.
        app.book.roots[0].body = "One   two".into();
        let mut state = TextEditState::load(&ctx, editor).unwrap();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(4))));
        state.store(&ctx, editor);
        let _ = frame(&mut app, vec![], Some(FormatCmd::Underline));
        assert_eq!(app.book.roots[0].body, "One   two");
        let _ = frame(&mut app, vec![egui::Event::Text("a".into())], None);
        let _ = frame(&mut app, vec![egui::Event::Text("b".into())], None);
        assert_eq!(app.book.roots[0].body, "One __ab__  two");
    }
}
