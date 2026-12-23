//! Start screen and recent books.

use crate::editor;
use crate::model::Book;
use eframe::egui::{Align2, Color32, FontFamily, FontId, Sense, Stroke, self, vec2};
use std::path::PathBuf;
use super::App;

impl App {
    /// The start screen, styled like the Wordmill website: parchment paper,
    /// ink text, rust accents, Crimson Text headings and the watercolor splash
    /// on a tilted paper card.
    pub(super) fn launcher_ui(&mut self, ui: &mut egui::Ui) {
        use launcher_style::*;

        let screen = ui.max_rect();
        let painter = ui.painter().clone();
        painter.rect_filled(screen, 0.0, PAPER);
        painter.text(
            screen.left_bottom() + vec2(16.0, -12.0),
            Align2::LEFT_BOTTOM,
            format!("Version {}", crate::VERSION),
            FontId::proportional(11.0),
            INK_SOFT,
        );

        // Two columns like the site's hero; the image is dropped when narrow.
        let pad = (screen.width() * 0.05).clamp(28.0, 72.0);
        let content = screen.shrink2(vec2(pad, pad * 0.8));
        let wide = content.width() >= 720.0;
        let text_w = if wide { (content.width() * 0.46).clamp(300.0, 460.0) } else { content.width() };
        let text_rect = egui::Rect::from_min_size(content.min, vec2(text_w, content.height()));

        if wide && let Some(tex) = &self.splash_texture {
            let gap = (content.width() * 0.06).max(32.0);
            let area = egui::Rect::from_min_max(egui::pos2(text_rect.right() + gap, content.top()), content.max);
            // Contain, not cover: the title is painted into the artwork.
            let [iw, ih] = tex.size();
            let aspect = iw as f32 / ih as f32;
            let side_h = area.height().min(area.width() / aspect);
            let size = vec2(side_h * aspect, side_h) * 0.94;
            let img = egui::Rect::from_center_size(area.center(), size);

            // Paper card behind the image, turned 2° anticlockwise.
            let card = img.expand(12.0);
            let (s, c) = (-2.0_f32).to_radians().sin_cos();
            let center = card.center();
            let corners = [card.left_top(), card.right_top(), card.right_bottom(), card.left_bottom()].map(|p| {
                let d = p - center;
                center + vec2(d.x * c - d.y * s, d.x * s + d.y * c)
            });
            painter.add(egui::Shape::convex_polygon(corners.to_vec(), PAPER_DEEP, Stroke::NONE));
            painter.add(
                egui::epaint::Shadow { offset: [0, 20], blur: 48, spread: 0, color: INK.gamma_multiply(0.30) }
                    .as_shape(img, 2),
            );
            painter.image(
                tex.id(),
                img,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        let mut new_clicked = false;
        let mut open_clicked = false;
        let mut import_clicked = false;
        let mut to_open: Option<PathBuf> = None;
        let mut to_remove: Option<PathBuf> = None;

        ui.scope_builder(egui::UiBuilder::new().max_rect(text_rect), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.visuals_mut().override_text_color = Some(INK);

            ui.add_space((text_rect.height() * 0.08).min(48.0));
            ui.label(eyebrow("Novel-writing software", RUST));
            ui.add_space(14.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new("Write the whole book in one quiet window.")
                        .font(FontId::new(40.0, FontFamily::Name(editor::SERIF_BOLD.into())))
                        .line_height(Some(42.0))
                        .color(INK),
                )
                .wrap(),
            );
            ui.add_space(26.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                new_clicked = pill(ui, "New book", true).clicked();
                open_clicked = pill(ui, "Open\u{2026}", false).clicked();
                import_clicked = pill(ui, "Import\u{2026}", false)
                    .on_hover_text("Open a Word (.docx) or LibreOffice (.odt) manuscript as a new book")
                    .clicked();
            });

            ui.add_space(40.0);
            ui.label(eyebrow("Recent", RUST));
            ui.add_space(10.0);
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(line, 0.0, INK.gamma_multiply(0.12));
            ui.add_space(8.0);

            if !self.launcher_error.is_empty() {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(&self.launcher_error).size(12.0).color(RUST_DEEP));
                ui.add_space(8.0);
            }

            if self.recents.is_empty() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Books you open will appear here.").size(13.0).color(INK_SOFT));
                return;
            }

            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for path in &self.recents {
                    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
                    let dir = path.parent().map(|p| p.display().to_string()).unwrap_or_default();

                    let row_w = ui.available_width();
                    let (row, resp) = ui.allocate_exact_size(vec2(row_w, 50.0), Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let hovered = resp.hovered() || ui.rect_contains_pointer(row);
                    let p = ui.painter();
                    if hovered {
                        p.rect_filled(row, 6.0, PAPER_DEEP);
                    }
                    let inner = row.shrink2(vec2(10.0, 7.0));
                    let text_w = inner.width() - 24.0;
                    let name_g = p.layout(
                        name,
                        FontId::new(18.0, FontFamily::Name(editor::SERIF_BOLD.into())),
                        INK,
                        text_w,
                    );
                    let dir_g = p.layout(truncate_middle(&dir, 64), FontId::proportional(11.5), INK_SOFT, text_w);
                    p.with_clip_rect(inner.intersect(p.clip_rect())).galley(inner.left_top(), name_g, INK);
                    p.with_clip_rect(inner.intersect(p.clip_rect())).galley(
                        egui::pos2(inner.left(), inner.bottom() - 14.0),
                        dir_g,
                        INK_SOFT,
                    );

                    let mut removed = false;
                    if hovered {
                        let x_rect = egui::Rect::from_center_size(egui::pos2(row.right() - 16.0, row.center().y), vec2(20.0, 20.0));
                        let x_resp = ui
                            .interact(x_rect, ui.scope_id().with(("rm", path)), Sense::click())
                            .on_hover_text("Remove from list");
                        ui.painter().text(
                            x_rect.center(),
                            Align2::CENTER_CENTER,
                            "\u{d7}",
                            FontId::proportional(16.0),
                            if x_resp.hovered() { RUST } else { INK_SOFT },
                        );
                        if x_resp.clicked() {
                            to_remove = Some(path.clone());
                            removed = true;
                        }
                    }
                    if resp.clicked() && !removed {
                        to_open = Some(path.clone());
                    }
                    resp.on_hover_text(path.display().to_string());
                    ui.add_space(2.0);
                }
            });
        });

        if new_clicked {
            self.load_book(Book::default(), None);
            self.cloud_ui.prompt(&self.cloud);
        } else if open_clicked {
            self.open_dialog();
        } else if import_clicked {
            self.import_document();
        } else if let Some(p) = to_remove {
            crate::recents::remove(&mut self.recents, &p);
        } else if let Some(p) = to_open {
            self.open_recent(p);
        }
    }
}

/// Colours and widgets for the start screen, taken from the website's
/// watercolor palette (parchment sky, ink, sail rust).
mod launcher_style {
    use eframe::egui::{self, Color32, FontId, Sense, Stroke, vec2};

    pub const PAPER: Color32 = Color32::from_rgb(0xF4, 0xEE, 0xE2);
    pub const PAPER_DEEP: Color32 = Color32::from_rgb(0xE9, 0xDF, 0xCB);
    pub const INK: Color32 = Color32::from_rgb(0x2B, 0x26, 0x22);
    pub const INK_SOFT: Color32 = Color32::from_rgb(0x5D, 0x55, 0x4C);
    pub const RUST: Color32 = Color32::from_rgb(0xA3, 0x46, 0x2A);
    pub const RUST_DEEP: Color32 = Color32::from_rgb(0x84, 0x37, 0x22);

    /// Small, spaced-out capitals above a heading.
    pub fn eyebrow(text: &str, color: Color32) -> egui::RichText {
        egui::RichText::new(text.to_uppercase()).size(12.0).extra_letter_spacing(2.2).color(color)
    }

    /// A rounded-full button: rust-filled for the main action, outlined otherwise.
    pub fn pill(ui: &mut egui::Ui, text: &str, primary: bool) -> egui::Response {
        let font = FontId::proportional(15.0);
        let galley = ui.painter().layout_no_wrap(text.to_string(), font, Color32::PLACEHOLDER);
        let size = vec2(galley.size().x + 48.0, 44.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let hover = resp.hovered();
        let p = ui.painter();
        let (fill, stroke, fg) = if primary {
            (if hover { RUST_DEEP } else { RUST }, Stroke::NONE, PAPER)
        } else {
            (Color32::TRANSPARENT, Stroke::new(1.0, INK.gamma_multiply(if hover { 0.4 } else { 0.15 })), INK)
        };
        if primary {
            p.add(
                egui::epaint::Shadow { offset: [0, 1], blur: 2, spread: 0, color: INK.gamma_multiply(0.15) }
                    .as_shape(rect, 22),
            );
        }
        p.rect(rect, 22.0, fill, stroke, egui::StrokeKind::Inside);
        p.galley(rect.center() - galley.size() / 2.0, galley, fg);
        if resp.has_focus() {
            p.rect_stroke(rect.expand(3.0), 25.0, Stroke::new(2.0, RUST), egui::StrokeKind::Outside);
        }
        resp
    }

    /// Shorten long folder paths from the middle, keeping both ends.
    pub fn truncate_middle(s: &str, max: usize) -> String {
        let n = s.chars().count();
        if n <= max {
            return s.to_string();
        }
        let keep = max.saturating_sub(1) / 2;
        let head: String = s.chars().take(keep).collect();
        let tail: String = s.chars().skip(n - keep).collect();
        format!("{head}\u{2026}{tail}")
    }
}
