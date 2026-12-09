//! The Edit workspace and its document, controls and status bar.

use crate::{editor, icons, pages, search};
use crate::editor::{Env, FormatCmd, SpellAction};
use crate::icons::Icon;
use crate::model::NodeKind;
use crate::search::Match;
use eframe::egui::{Align, Color32, FontFamily, FontId, Key, Sense, Stroke, self, vec2};
use super::{App, AudioPage, OutlineAction, RAIL_TOOLTIP_SECS, Side, Tab, bible, cards, fmt_thousands, header, outline_filter, outline_rename_id, plot, shade, title_rename_id};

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
            find,
            selected,
            font_size,
            manuscript_format,
            scroll_request,
            goto,
            last_focus,
            fmt_focus,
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
            last_focus,
        };
        let povs = outline_filter::pov_choices(book);
        let all_labels = book.labels();
        let (people, places) = bible::cast(book);
        let plotlines = plot::plot_choices(book);
        let mut new_selected = None;
        let serif_bold = FontFamily::Name(editor::SERIF_BOLD.into());

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.set_max_width(ui.available_width().min(780.0));
                {
                    let pov_color = book.find(id).and_then(|n| n.pov).and_then(|p| cards::pov_color(book, p));
                    let Some(node) = book.find_mut(id) else { return };
                    let top = ui.cursor().top();
                    let kind = node.kind();
                    if !focus {
                        let choices =
                            header::Choices { povs: &povs, labels: &all_labels, people: &people, places: &places, pov_color, plotlines: &plotlines };
                        *dirty |= header::header_row(ui, node, &choices);
                        let font = FontId::new(env.font_size * 1.9, serif_bold.clone());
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

                        {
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
                    }
                    ui.add_space(6.0);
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
                        *dirty |= editor::body_editor(ui, node, &mut env, rows, fmt_focus);
                        if !before && env.last_focus.is_some_and(|f| f == id) {
                            new_selected = Some(id);
                        }
                    }
                }
            });
        });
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

    /// The Edit and Format tabs, drawn as real tabs: the chosen one joins the
    /// content below it.
    pub(super) fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let v = ui.visuals().clone();
        let line = Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color);
        let mut chosen = None;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let mut x = row.left();
        for (tab, label) in [(Tab::Edit, "Edit"), (Tab::Cards, "Cards"), (Tab::Plot, "Plot"), (Tab::Format, "Format")] {
            let on = self.tab == tab;
            let galley = ui.painter().layout_no_wrap(
                label.to_string(),
                FontId::proportional(13.0),
                if on { v.strong_text_color() } else { v.weak_text_color() },
            );
            let rect = egui::Rect::from_min_size(egui::pos2(x, row.top()), vec2(galley.size().x + 40.0, row.height()));
            let resp = ui.interact(rect, ui.scope_id().with(("tab", label)), Sense::click());
            let radius = egui::CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 };
            if on {
                ui.painter().rect_filled(rect, radius, v.panel_fill);
                ui.painter().rect_stroke(rect, radius, line, egui::StrokeKind::Inside);
                // Open the bottom edge so the tab runs into the page below.
                let gap = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 1.0, rect.bottom() - 1.5),
                    egui::pos2(rect.right() - 1.0, rect.bottom() + 0.5),
                );
                ui.painter().rect_filled(gap, 0.0, v.panel_fill);
            } else if resp.hovered() {
                ui.painter().rect_filled(rect.shrink2(vec2(2.0, 3.0)), 5.0, v.widgets.hovered.bg_fill);
            }
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, v.text_color());
            if resp.clicked() {
                chosen = Some(tab);
            }
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, label));
            if on {
                ui.painter().hline(row.left() - 10.0..=rect.left(), row.bottom() - 0.5, line);
                ui.painter().hline(rect.right()..=row.right() + 10.0, row.bottom() - 0.5, line);
            }
            x = rect.right() + 2.0;
        }
        if let Some(t) = chosen {
            self.tab = t;
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let words = self.book.total_word_count();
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
            self.notes_status(ui);
            ui.separator();
            ui.weak(
                self.path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Unsaved".into()),
            );
            if !self.message.is_empty() {
                ui.separator();
                ui.weak(&self.message);
            }
        });
    }

    /// The book-length target, from clicking the word count. Optional and
    /// off by default; it only ever shows how far the book has come.
    /// Icons for Text, Characters, Background and Audio setup. Each name
    /// appears after the pointer has rested on it for a few seconds.
    fn rail_ui(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        let mut hovered = None;
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for side in Side::ALL {
                let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
                let v = ui.visuals();
                let on = self.side == side;
                let accent = v.selection.stroke.color;
                if on {
                    ui.painter().rect_filled(rect, 7.0, accent.gamma_multiply(0.15));
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 7.0, v.widgets.hovered.bg_fill);
                }
                let color = if on { accent } else { v.text_color() };
                let icon = match side {
                    Side::Text => Icon::Text,
                    Side::Characters => Icon::Characters,
                    Side::World => Icon::Background,
                    Side::Timeline => Icon::Timeline,
                    Side::Audio => Icon::Audio,
                    Side::History => Icon::History,
                };
                icons::paint(ui.painter(), rect.shrink(8.0), icon, color);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, side.label()));
                if resp.clicked() {
                    self.side = side;
                }
                if resp.hovered() {
                    hovered = Some(side);
                    match self.rail_hover {
                        Some((s, since)) if s == side => {
                            let waited = now - since;
                            if waited >= RAIL_TOOLTIP_SECS {
                                resp.show_tooltip_text(side.label());
                            } else {
                                ui.ctx().request_repaint_after_secs((RAIL_TOOLTIP_SECS - waited) as f32);
                            }
                        }
                        _ => {
                            self.rail_hover = Some((side, now));
                            ui.ctx().request_repaint_after_secs(RAIL_TOOLTIP_SECS as f32);
                        }
                    }
                }
            }
        });
        if hovered.is_none() {
            self.rail_hover = None;
        }
    }

    pub(super) fn format_bar(ui: &mut egui::Ui, state: editor::FormattingState, include_note: bool) -> (Option<FormatCmd>, bool) {
        let mut fmt = None;
        let mut pointer_on_menu = false;
        let toolbar = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(2.0);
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
            ui.separator();
            use crate::format::{ListKind, ParagraphStyle};
            egui::ComboBox::from_id_salt("fmt_paragraph")
                .selected_text(state.paragraph.label())
                .width(112.0)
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
            if include_note {
                ui.separator();
                if ui
                    .add(egui::Button::new("Note").fill(crate::editor::note_fill(ui.visuals())).min_size(vec2(44.0, 24.0)))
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

    pub(super) fn edit_tab(&mut self, ui: &mut egui::Ui, mut fmt: Option<FormatCmd>) {
        let rail = shade(ui.visuals(), 0.025);
        egui::Panel::left("rail")
            .resizable(false)
            .exact_size(48.0)
            .frame(egui::Frame::NONE.fill(rail).inner_margin(egui::Margin::symmetric(0, 8)))
            .show(ui, |ui| self.rail_ui(ui));

        let mut acts = Vec::new();
        egui::Panel::left("outline").default_size(280.0).min_size(200.0).show(ui, |ui| match self.side {
            Side::Text => acts = self.outline_ui(ui, true),
            Side::Characters => self.character_list_ui(ui),
            Side::World => self.world_list_ui(ui),
            Side::Timeline => self.timeline_list_ui(ui),
            Side::Audio => match self.audio_page {
                AudioPage::Setup => {
                    let before = self.selected_char;
                    self.character_list_ui(ui);
                    if self.selected_char != before {
                        self.audio_setup_jump = self.selected_char;
                    }
                }
                AudioPage::Review => acts = self.outline_ui(ui, false),
            },
            Side::History => self.history_list_ui(ui),
        });
        // Return renames the selected section, as in Finder, when nothing is
        // being typed in.
        // The Return that ends a rename mustn't start another.
        let typing = ui.ctx().memory(|m| m.focused().is_some())
            || acts.iter().any(|a| matches!(a, OutlineAction::Rename(..)));
        if self.side == Side::Text
            && self.front.is_none()
            && !typing
            && ui.input(|i| i.key_pressed(Key::Enter))
            && let Some(id) = self.selected
            && let Some(n) = self.book.find(id)
        {
            editor::start_rename(ui.ctx(), outline_rename_id(id), &n.title);
        }
        for a in acts {
            // A new section starts with its name selected for typing, like a new folder.
            let added = matches!(a, OutlineAction::AddRoot | OutlineAction::AddChild(_) | OutlineAction::AddAfter(_));
            self.apply(a);
            if added && let Some(id) = self.selected && let Some(n) = self.book.find(id) {
                editor::start_rename(ui.ctx(), outline_rename_id(id), &n.title);
            }
        }

        let writing = (self.side == Side::Text && self.front.is_none()) || self.side == Side::World;
        let mut pointer_on_formatting = false;
        if writing {
            let text = self.side == Side::Text;
            let ctx = ui.ctx();
            let formatting = self.fmt_focus.filter(|id| ctx.memory(|m| m.has_focus(*id))).and_then(|id| {
                if text {
                    self.book.find(self.selected?).filter(|n| egui::Id::unique(("body", n.id)) == id)
                        .map(|n| editor::formatting_state(ctx, id, &n.body))
                } else {
                    self.book.world.iter().find(|e| egui::Id::unique(("world-description", e.id)) == id)
                        .map(|e| editor::formatting_state(ctx, id, &e.description))
                }
            }).unwrap_or_default();
            let mut enter_focus = false;
            egui::Panel::top("format_bar").show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (command, pointer_inside) = Self::format_bar(ui, formatting, true);
                    fmt = command.or(fmt);
                    pointer_on_formatting = pointer_inside;
                    if text {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            enter_focus = ui
                                .button("Focus")
                                .on_hover_text("Write with only this section's text on screen (⇧⌘F)")
                                .clicked();
                        });
                    }
                });
            });
            if enter_focus {
                self.toggle_focus(ui.ctx());
            }
        }

        let keep_focus = pointer_on_formatting
            && self.fmt_focus.is_some_and(|id| ui.memory(|m| m.has_focus(id)));
        let surrender = keep_focus.then(|| {
            // egui otherwise drops the text selection on clicks outside its widget.
            ui.ctx().options_mut(|options| {
                std::mem::replace(&mut options.input_options.surrender_focus_on, egui::SurrenderFocusOn::Never)
            })
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let matches = if self.find.open && !self.find.query.needle.is_empty() {
                search::find_all(&self.book, &self.find.query)
            } else {
                Vec::new()
            };
            if self.find.open {
                self.find_bar(ui, &matches);
                ui.separator();
            }
            let matches = if self.find.open && !self.find.query.needle.is_empty() {
                search::find_all(&self.book, &self.find.query)
            } else {
                Vec::new()
            };
            if !matches.is_empty() {
                self.find.current = self.find.current.min(matches.len() - 1);
            }
            if self.find.open && self.find.focus {
                self.show_text();
            }
            let fmt = self.fmt_focus.zip(fmt);
            match self.side {
                Side::Text => match self.front {
                    Some(f) => self.front_ui(ui, f),
                    None => self.document_ui(ui, &matches, fmt, false),
                },
                Side::Characters => self.characters_ui(ui),
                Side::World => self.world_ui(ui, fmt),
                Side::Timeline => self.timeline_ui(ui),
                Side::Audio => {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.audio_page, AudioPage::Setup, "Setup");
                        ui.selectable_value(&mut self.audio_page, AudioPage::Review, "Review and generate");
                    });
                    ui.separator();
                    match self.audio_page {
                        AudioPage::Setup => self.audio_setup_ui(ui),
                        AudioPage::Review => self.audio_ui(ui),
                    }
                }
                Side::History => self.history_ui(ui),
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
    fn formatting_controls_keep_the_manuscript_selection() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None);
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
