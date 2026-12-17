//! Front matter and the Format tab.

use crate::{editor::FormatCmd, icons, pages};
use super::page_formatting;
use crate::icons::Icon;
use crate::model::{BodyFont, ChapterHeading, CopyrightTemplate, FirstLine, HeadingAlign, NodeId, SceneBreak};
use eframe::egui::{Align, Align2, FontId, Sense, Stroke, self, vec2};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use super::{App, Front, fmt_thousands};

impl App {
    fn set_cover(&mut self, bytes: &[u8]) {
        match crate::portrait::encode_cover(bytes) {
            Ok(b64) => {
                self.snapshot();
                self.book.front.cover = Some(b64);
                self.dirty = true;
                self.message = "Cover updated".into();
            }
            Err(e) => self.message = e,
        }
    }

    fn cover_texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let Some(b64) = self.book.front.cover.as_ref() else {
            self.cover_tex = None;
            return None;
        };
        let mut h = DefaultHasher::new();
        b64.hash(&mut h);
        let sig = h.finish();
        if let Some((s, tex)) = &self.cover_tex
            && *s == sig {
                return Some(tex.clone());
            }
        let img = crate::portrait::decode(b64)?;
        let tex = ctx.load_texture("cover", img, egui::TextureOptions::LINEAR);
        self.cover_tex = Some((sig, tex.clone()));
        Some(tex)
    }

    pub(super) fn front_ui(&mut self, ui: &mut egui::Ui, f: Front) {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add_space(8.0);
            ui.heading(f.label());
            ui.add_space(8.0);
            match f {
                Front::Cover => self.cover_ui(ui),
                Front::TitlePage => self.title_page_ui(ui),
                Front::Copyright => self.copyright_ui(ui),
            }
        });
    }

    fn cover_ui(&mut self, ui: &mut egui::Ui) {
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.clone());
        if let Some(file) = dropped.first() {
            match file.bytes() {
                Ok(bytes) => self.set_cover(&bytes),
                Err(e) => self.message = format!("Read failed: {e}"),
            }
        }
        let tex = self.cover_texture(ui.ctx());
        let mut choose = false;
        let mut remove = false;
        ui.horizontal_top(|ui| {
            let size = vec2(200.0, 320.0);
            match &tex {
                Some(t) => {
                    ui.add(egui::Image::new(t).max_size(size).corner_radius(3.0));
                }
                None => {
                    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                    let v = ui.visuals();
                    ui.painter().rect_stroke(
                        rect,
                        6.0,
                        Stroke::new(1.0, v.weak_text_color()),
                        egui::StrokeKind::Inside,
                    );
                    icons::paint(
                        ui.painter(),
                        egui::Rect::from_center_size(rect.center() - vec2(0.0, 18.0), vec2(30.0, 30.0)),
                        Icon::Cover,
                        v.weak_text_color(),
                    );
                    ui.painter().text(
                        rect.center() + vec2(0.0, 16.0),
                        Align2::CENTER_CENTER,
                        "Drop an image here\nor choose a file",
                        FontId::proportional(12.0),
                        v.weak_text_color(),
                    );
                    if resp.clicked() {
                        choose = true;
                    }
                }
            }
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.label("JPG or PNG. Stores recommend 1600 \u{d7} 2560 pixels (a 1 : 1.6 shape).");
                ui.weak("It's the ebook's cover and its first screen in Format.");
                ui.add_space(8.0);
                if ui.button("Choose image\u{2026}").clicked() {
                    choose = true;
                }
                if tex.is_some() && ui.button("Remove cover").clicked() {
                    remove = true;
                }
            });
        });
        if choose
            && let Some(path) = rfd::FileDialog::new().add_filter("Image", &["jpg", "jpeg", "png"]).pick_file() {
                match std::fs::read(&path) {
                    Ok(b) => self.set_cover(&b),
                    Err(e) => self.message = format!("Could not read image: {e}"),
                }
            }
        if remove {
            self.snapshot();
            self.book.front.cover = None;
            self.dirty = true;
        }
    }

    fn title_page_ui(&mut self, ui: &mut egui::Ui) {
        let book = &mut self.book;
        let mut changed = false;
        egui::Grid::new("title_page").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
            for (label, value, hint) in [
                ("Title", &mut book.title, "Your book's title"),
                ("Subtitle", &mut book.front.subtitle, "Optional"),
                ("Author", &mut book.author, "Name as it appears on the cover"),
                ("Publisher", &mut book.front.publisher, "Optional"),
            ] {
                ui.label(label);
                changed |= ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(360.0)).changed();
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        ui.weak("The author's name also fills in the copyright notice.");
        self.dirty |= changed;
    }

    fn copyright_ui(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let before = self.book.front.copyright;
        ui.horizontal(|ui| {
            ui.label("Template");
            egui::ComboBox::from_id_salt("copyright_template")
                .selected_text(before.label())
                .width(240.0)
                .show_ui(ui, |ui| {
                    for t in CopyrightTemplate::ALL {
                        changed |= ui.selectable_value(&mut self.book.front.copyright, t, t.label()).changed();
                    }
                });
        });
        // Switching to custom text starts from the notice you had.
        if before != CopyrightTemplate::Custom
            && self.book.front.copyright == CopyrightTemplate::Custom
            && self.book.front.copyright_custom.trim().is_empty()
        {
            let mut tmp = self.book.clone();
            tmp.front.copyright = before;
            self.book.front.copyright_custom = tmp.copyright_text();
        }
        ui.add_space(8.0);
        let year_hint = crate::model::current_year().to_string();
        let author_hint = if self.book.author.trim().is_empty() { "The author".to_string() } else { self.book.author.clone() };
        let f = &mut self.book.front;
        if f.copyright == CopyrightTemplate::Custom {
            changed |= ui
                .add(egui::TextEdit::multiline(&mut f.copyright_custom).desired_rows(12).desired_width(f32::INFINITY))
                .changed();
        } else {
            egui::Grid::new("copyright_fields").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
                for (label, value, hint) in [
                    ("Year", &mut f.copyright_year, year_hint.as_str()),
                    ("Copyright holder", &mut f.copyright_holder, author_hint.as_str()),
                    ("ISBN", &mut f.isbn, "Optional"),
                    ("Edition", &mut f.edition, "First edition"),
                ] {
                    ui.label(label);
                    changed |= ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(300.0)).changed();
                    ui.end_row();
                }
            });
            changed |= ui.checkbox(&mut f.fiction_notice, "Add \u{201c}This is a work of fiction\u{2026}\u{201d}").changed();
            ui.add_space(10.0);
            ui.label(egui::RichText::new("Preview").weak().small());
            let text = self.book.copyright_text();
            egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
                ui.set_max_width(520.0);
                ui.label(text);
            });
        }
        self.dirty |= changed;
    }

    // ---------- Format tab ----------

    pub(super) fn format_tab(&mut self, ui: &mut egui::Ui, mut command: Option<FormatCmd>) {
        let ctx = ui.ctx().clone();
        let key = pages::key(&self.book, self.format_device, self.format_text, ctx.pixels_per_point());
        if self.format_cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let layout = pages::paginate(&ctx, &self.book, self.format_device, self.format_text);
            self.format_cache = Some((key, Arc::new(layout)));
        }
        let layout = self.format_cache.as_ref().unwrap().1.clone();
        let cover = self.cover_texture(&ctx);
        if std::mem::take(&mut self.format_reveal_selection)
            && let Some(page) = self.format_selection.and_then(|selection| page_formatting::page_for_selection(&layout, selection))
            && page != self.format_page
        {
            self.format_jump = Some(page);
        }

        egui::Panel::top("format_toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("format_device")
                    .selected_text(self.format_device.label())
                    .show_ui(ui, |ui| {
                        for d in pages::Device::ALL {
                            ui.selectable_value(&mut self.format_device, d, d.label());
                        }
                    });
                egui::ComboBox::from_id_salt("format_text")
                    .selected_text(self.format_text.label())
                    .show_ui(ui, |ui| {
                        for t in pages::TextSize::ALL {
                            ui.selectable_value(&mut self.format_text, t, t.label());
                        }
                    });
                ui.label(format!(
                    "{} screens on this {}",
                    fmt_thousands(layout.body_pages),
                    self.format_device.label().to_lowercase()
                ))
                .on_hover_text(
                    "Ebooks reflow to each reader's screen and text size, so this count changes with the device. \
                     Chapters always start on a new screen. The cover, title page and copyright aren't counted.",
                );
            });
        });

        let canvas = ui.visuals().panel_fill;
        if self.format_thumbs {
            egui::Panel::left("thumbs")
                .resizable(false)
                .exact_size(212.0)
                .frame(Self::workspace_column(ui))
                .show(ui, |ui| {
                    if Self::format_panel_header(ui, "Pages", "‹", "Hide page thumbnails") {
                        self.format_thumbs = false;
                    }
                    self.thumbs_ui(ui, &layout, cover.as_ref());
                });
        } else {
            self.format_thumbs = Self::collapsed_column(ui, egui::Panel::left("thumbs_tab"), "›", "Show page thumbnails");
        }

        if self.format_inspector {
            egui::Panel::right("book_style")
                .resizable(false)
                .exact_size(271.0)
                .frame(Self::workspace_column(ui))
                .show(ui, |ui| {
                    if Self::format_panel_header(ui, "Formatting", "›", "Hide formatting controls") {
                        self.format_inspector = false;
                    }
                    egui::ScrollArea::vertical().id_salt("book_style_controls").auto_shrink(false)
                        .show(ui, |ui| {
                            ui.strong("Selection");
                            let state = self.page_formatting_state();
                            let (toolbar_command, _) = ui.add_enabled_ui(state.is_some(), |ui| {
                                Self::format_bar(ui, state.unwrap_or_default(), false)
                            }).inner;
                            command = toolbar_command.or(command);
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.strong("Book style");
                                super::help::tip(ui, self.contextual_help, "formatting", "Book style controls the layout used by this preview and by EPUB and PDF exports.");
                            });
                            self.book_style_ui(ui);
                        });
                });
        } else {
            self.format_inspector = Self::collapsed_column(ui, egui::Panel::right("book_style_tab"), "‹", "Show formatting controls");
        }

        let mut open: Option<(Option<NodeId>, pages::PageKind)> = None;
        let (pointer, pressed, released) = ui.input(|i| {
            let button = egui::PointerButton::Primary;
            (i.pointer.interact_pos(), i.pointer.button_pressed(button), i.pointer.button_released(button))
        });
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(canvas)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let gap = 28.0;
            let row_h = layout.page.y + gap;
            let mut area = egui::ScrollArea::vertical().id_salt("format_pages").auto_shrink(false);
            if let Some(i) = self.format_jump.take() {
                area = area.vertical_scroll_offset(i as f32 * row_h);
            }
            area.show_rows(ui, row_h, layout.pages.len(), |ui, range| {
                self.format_page = range.start;
                for i in range {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                    let rect = egui::Rect::from_center_size(
                        egui::pos2(row.center().x, row.top() + gap / 2.0 + layout.page.y / 2.0),
                        layout.page,
                    );
                    let page = &layout.pages[i];
                    pages::paint_page(ui.painter(), rect, &layout, page, cover.as_ref());
                    let resp = ui.interact(rect, ui.scope_id().with(("page", i)), Sense::click_and_drag());
                    if (pressed || self.format_dragging)
                        && let Some(point) = pointer.filter(|point| rect.contains(*point) && ui.rect_contains_pointer(rect))
                    {
                        let hit = page_formatting::hit(rect, &layout, page, point);
                        if pressed {
                            self.begin_page_selection(hit);
                            self.format_dragging = hit.is_some();
                            ctx.request_repaint();
                        } else if self.format_dragging && let Some(hit) = hit {
                            self.extend_page_selection(hit);
                            ctx.request_repaint();
                        }
                    }
                    if let Some(selection) = self.format_selection {
                        let color = egui::Color32::from_rgba_unmultiplied(178, 77, 38, 50);
                        selection.paint(ui.painter(), rect, &layout, page, color);
                    }
                    if resp.double_clicked() {
                        open = Some((page.section, page.kind));
                    }
                }
            });
        });
        if released {
            self.format_dragging = false;
        }
        if let Some(command) = command {
            self.format_page_selection(command);
            ctx.request_repaint();
        }
        if let Some((section, kind)) = open {
            self.show_text();
            match kind {
                pages::PageKind::Cover => self.front = Some(Front::Cover),
                pages::PageKind::Title => self.front = Some(Front::TitlePage),
                pages::PageKind::Copyright => self.front = Some(Front::Copyright),
                pages::PageKind::Body(_) => {
                    if let Some(id) = section {
                        self.selected = Some(id);
                        self.scroll_request = Some(id);
                    }
                }
            }
        }
    }

    pub(super) fn format_panel_header(ui: &mut egui::Ui, title: &str, arrow: &str, action: &str) -> bool {
        ui.horizontal(|ui| {
            if arrow == "›" {
                let clicked = Self::column_button(ui, arrow, action).clicked();
                ui.heading(title);
                return clicked;
            }
            ui.heading(title);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                Self::column_button(ui, arrow, action).clicked()
            }).inner
        }).inner
    }

    fn thumbs_ui(&mut self, ui: &mut egui::Ui, layout: &pages::Layout, cover: Option<&egui::TextureHandle>) {
        let w = 84.0;
        let h = w * layout.page.y / layout.page.x;
        let row_h = h + 30.0;
        let current = self.format_page;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::vertical().id_salt("format_thumbs").auto_shrink(false);
        // Follow the page view, but only when it moves, so the thumbnails
        // can still be scrolled on their own.
        if current != self.thumb_followed {
            self.thumb_followed = current;
            let r = &self.thumb_range;
            if !(r.start < current && current + 1 < r.end) {
                area = area.vertical_scroll_offset((current as f32 - 1.0).max(0.0) * row_h);
            }
        }
        let shown = area.show_rows(
            ui,
            row_h,
            layout.pages.len(),
            |ui, range| {
                for i in range {
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                    let rect = egui::Rect::from_min_size(egui::pos2(row.center().x - w / 2.0, row.top() + 8.0), vec2(w, h));
                    let v = ui.visuals();
                    let page = &layout.pages[i];
                    pages::paint_thumb(ui.painter(), rect, layout, page, cover);
                    let on = i == current;
                    let stroke = if on {
                        Stroke::new(2.0, v.selection.stroke.color)
                    } else {
                        Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color)
                    };
                    ui.painter().rect_stroke(rect, 1.0, stroke, egui::StrokeKind::Outside);
                    let label = match page.kind {
                        pages::PageKind::Cover => "Cover".to_string(),
                        pages::PageKind::Title => "Title page".to_string(),
                        pages::PageKind::Copyright => "Copyright".to_string(),
                        pages::PageKind::Body(n) => n.to_string(),
                    };
                    ui.painter().text(
                        egui::pos2(row.center().x, rect.bottom() + 11.0),
                        Align2::CENTER_CENTER,
                        label,
                        FontId::proportional(11.0),
                        if on { v.selection.stroke.color } else { v.weak_text_color() },
                    );
                    if resp.clicked() {
                        self.format_jump = Some(i);
                    }
                }
            },
        );
        let first = (shown.state.clamped_offset().y / row_h).floor().max(0.0) as usize;
        let count = (shown.inner_rect.height() / row_h).ceil() as usize;
        self.thumb_range = first..first + count;
    }

    fn book_style_ui(&mut self, ui: &mut egui::Ui) {
        let before = self.book.style;
        let st = &mut self.book.style;
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Typography").strong());
        let combo = |ui: &mut egui::Ui, label: &str, id: &str, current: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.label(egui::RichText::new(label).small().weak());
            egui::ComboBox::from_id_salt(id).selected_text(current).width(190.0).show_ui(ui, |ui| add(ui));
            ui.add_space(4.0);
        };
        let font_label = |f: BodyFont| match f {
            BodyFont::Serif => "Serif (Crimson Text)",
            BodyFont::Sans => "Sans serif (Noto Sans)",
        };
        combo(ui, "Body font", "style_font", font_label(st.body_font), &mut |ui| {
            for f in [BodyFont::Serif, BodyFont::Sans] {
                ui.selectable_value(&mut st.body_font, f, font_label(f));
            }
        });
        ui.checkbox(&mut st.justify, "Justify text");
        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new("Chapters and scenes").strong());
        let heading_label = |h: ChapterHeading| match h {
            ChapterHeading::NumberAndTitle => "Number and title",
            ChapterHeading::TitleOnly => "Title only",
            ChapterHeading::NumberOnly => "Number only",
        };
        combo(ui, "Chapter heading", "style_heading", heading_label(st.chapter_heading), &mut |ui| {
            for h in [ChapterHeading::NumberAndTitle, ChapterHeading::TitleOnly, ChapterHeading::NumberOnly] {
                ui.selectable_value(&mut st.chapter_heading, h, heading_label(h));
            }
        });
        let align_label = |a: HeadingAlign| match a {
            HeadingAlign::Center => "Centred",
            HeadingAlign::Left => "Left",
        };
        combo(ui, "Heading alignment", "style_align", align_label(st.heading_align), &mut |ui| {
            for a in [HeadingAlign::Center, HeadingAlign::Left] {
                ui.selectable_value(&mut st.heading_align, a, align_label(a));
            }
        });
        combo(ui, "Scene break", "style_break", st.scene_break.label(), &mut |ui| {
            for b in SceneBreak::ALL {
                ui.selectable_value(&mut st.scene_break, b, b.label());
            }
        });
        let first_label = |f: FirstLine| match f {
            FirstLine::Flush => "Flush left",
            FirstLine::FlushCaps => "Flush left, opening words in capitals",
            FirstLine::Indent => "Indented",
        };
        combo(ui, "First paragraph", "style_first", first_label(st.first_line), &mut |ui| {
            for f in [FirstLine::Flush, FirstLine::FlushCaps, FirstLine::Indent] {
                ui.selectable_value(&mut st.first_line, f, first_label(f));
            }
        });
        if self.book.style != before {
            self.dirty = true;
        }
        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new("Export").strong());
        ui.horizontal_wrapped(|ui| {
            if ui.button("Export EPUB…").clicked() {
                self.export_epub();
            }
            if ui.button("Export PDF…").clicked() {
                self.pdf_open = true;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_drag_formats_manuscript_and_keeps_selection_after_reflow() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        let original = "alpha [[private]] café and **bold** text.";
        app.book.roots[0].body = original.into();
        app.format_jump = Some(3);
        let frame = |app: &mut App, events, command| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 800.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.format_tab(ui, command));
            output.textures_delta.clear();
            output
        };
        fn locate(shape: &egui::Shape) -> Option<&egui::epaint::TextShape> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text.contains("café and bold text") => Some(text),
                egui::Shape::Vec(shapes) => shapes.iter().find_map(locate),
                _ => None,
            }
        }
        let _ = frame(&mut app, vec![], None);
        let output = frame(&mut app, vec![], None);
        let text = output.shapes.iter().find_map(|shape| locate(&shape.shape)).unwrap();
        let offset = text.galley.job.text.split("café").next().unwrap().chars().count();
        let at = |index| {
            let cursor = egui::text::CCursor::new(index);
            text.pos + text.galley.pos_from_cursor(cursor).center().to_vec2()
        };
        let start = at(offset);
        let end = at(offset + 4);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(&mut app, vec![egui::Event::PointerMoved(start), button(start, true)], None);
        let _ = frame(&mut app, vec![egui::Event::PointerMoved(end)], None);
        let _ = frame(&mut app, vec![button(end, false)], None);
        assert!(app.page_formatting_state().is_some());

        let output = frame(&mut app, vec![], None);
        let italic = output.platform_output.accesskit_update.unwrap().nodes.into_iter()
            .find_map(|(_, node)| (node.label() == Some("I")).then(|| node.bounds()).flatten())
            .unwrap();
        let italic = egui::pos2(((italic.x0 + italic.x1) / 2.0) as f32, ((italic.y0 + italic.y1) / 2.0) as f32);
        let _ = frame(&mut app, vec![egui::Event::PointerMoved(italic), button(italic, true)], None);
        let _ = frame(&mut app, vec![button(italic, false)], None);
        assert_eq!(app.book.roots[0].body, "alpha [[private]] *café* and **bold** text.");
        let _ = frame(&mut app, vec![], None);
        assert_eq!(app.page_formatting_state().unwrap().inline[1], crate::editor::InlineSelection::On);
        let _ = frame(&mut app, vec![], Some(FormatCmd::Heading(2)));
        let output = frame(&mut app, vec![], None);
        let heading = output.shapes.iter().find_map(|shape| locate(&shape.shape)).unwrap();
        assert_eq!(heading.galley.job.text, "alpha café and bold text.");
        assert!(app.book.roots[0].body.starts_with("## "));
        assert!(app.page_formatting_state().is_some());
        app.launcher = false;
        app.tab = crate::app::Tab::Format;
        app.menu_history(&ctx, true);
        assert_eq!(app.book.roots[0].body, "alpha [[private]] *café* and **bold** text.");

        // The same selected paragraph can switch list styles before saving.
        let section = app.book.roots[0].id;
        let start = app.book.roots[0].body.find("café").unwrap();
        app.begin_page_selection(Some((section, start)));
        app.extend_page_selection((section, start + "café".len()));
        let style = app.book.style;
        let _ = frame(&mut app, vec![], Some(FormatCmd::UnorderedList));
        assert!(app.book.roots[0].body.starts_with("- "));
        let _ = frame(&mut app, vec![], Some(FormatCmd::OrderedList));
        assert!(app.book.roots[0].body.starts_with("1. "));
        assert_eq!(app.book.style, style);

        let file = std::env::temp_dir().join(format!("wordmill-preview-{}.novel", std::process::id()));
        crate::model::write_book_file(&file, &app.book).unwrap();
        let (reopened, newer) = crate::model::read_book_file(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(!newer);
        assert_eq!(reopened.roots[0].body, app.book.roots[0].body);

        let epub = crate::epub::build(&reopened, "2026-12-09T00:00:00Z").unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(epub)).unwrap();
        let mut chapter = String::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            if entry.name().unwrap().ends_with(".xhtml") {
                std::io::Read::read_to_string(&mut entry, &mut chapter).unwrap();
            }
        }
        assert!(chapter.contains("<ol>"), "{chapter}");
        assert!(chapter.contains("<em>café</em>"), "{chapter}");
        assert!(!chapter.contains("private"));
    }

    #[test]
    fn panel_arrows_reverse_when_collapsed_and_fit_on_one_line() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        let frame = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 800.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.format_tab(ui, None));
            output.textures_delta.clear();
            let mut arrows = output.platform_output.accesskit_update.unwrap().nodes.into_iter()
                .filter_map(|(_, node)| {
                    let label = node.label()?;
                    if !matches!(label, "Show page thumbnails" | "Hide page thumbnails" | "Show formatting controls" | "Hide formatting controls") {
                        return None;
                    }
                    Some((label.to_string(), node.bounds()?))
                }).collect::<Vec<_>>();
            arrows.sort_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
            arrows
        };
        let _ = frame(&mut app);
        let open = frame(&mut app);
        assert_eq!(open.iter().map(|(label, _)| label.as_str()).collect::<Vec<_>>(), ["Hide page thumbnails", "Hide formatting controls"]);

        app.format_thumbs = false;
        app.format_inspector = false;
        let _ = frame(&mut app);
        let closed = frame(&mut app);
        assert_eq!(closed.iter().map(|(label, _)| label.as_str()).collect::<Vec<_>>(), ["Show page thumbnails", "Show formatting controls"]);
        for (_, bounds) in closed {
            assert!(bounds.width() >= 30.0 && bounds.height() <= 29.0, "{bounds:?}");
        }
    }
}
