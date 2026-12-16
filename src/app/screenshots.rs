//! Screenshot-mode setup and frame driver.

use crate::{pages, shots};
use crate::shots::{Inject, Shot, Shots};
use eframe::egui::{self, vec2};
use std::path::PathBuf;
use super::{App, AudioPage, Connection, Front, Side, Tab, focus};

impl App {
    /// Open the sample book with a stand-in ElevenLabs account, in light mode.
    pub(super) fn start_shots(&mut self, ctx: &egui::Context, dir: PathBuf) {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("Cannot create {}: {e}", dir.display());
            std::process::exit(1);
        }
        let (book, ids) = shots::sample_book();
        let history = shots::sample_history(&book, ids);
        self.load_book(book, None);
        match history {
            Ok((path, version)) => {
                self.path = Some(path);
                self.history.selected = Some(version);
            }
            Err(e) => eprintln!("No sample history: {e}"),
        }
        self.voices = shots::sample_voices();
        self.connection = Connection::Connected(self.voices.len());
        self.api_key = "sample".into();
        self.audio_service_on = true;
        self.voices_tried = true;
        self.font_size = 17.0;
        ctx.set_theme(egui::ThemePreference::Light);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(1280.0, 820.0)));
        self.shots = Some(Shots::new(dir, ids));
    }

    fn setup_shot(&mut self, shot: Shot, ids: shots::SampleIds) {
        self.tab = Tab::Edit;
        self.side = Side::Text;
        self.front = None;
        self.selected = Some(ids.mills);
        self.spell_open = false;
        self.checks_open = false;
        self.settings_open = false;
        self.focus = None;
        self.message.clear();
        self.activity.footer.clear();
        match shot {
            Shot::Edit | Shot::Spellcheck => {}
            Shot::Format => {
                self.tab = Tab::Format;
                self.format_device = pages::Device::Ereader;
                self.format_thumbs = true;
                self.format_inspector = true;
            }
            Shot::FrontMatter => self.front = Some(Front::Copyright),
            Shot::Characters => {
                self.side = Side::Characters;
                self.selected_char = Some(ids.quixote);
            }
            Shot::Background => {
                self.side = Side::World;
                self.selected_world = Some(ids.plain);
            }
            Shot::AudioSetup => {
                self.tab = Tab::Audio;
                self.audio_page = AudioPage::Setup;
                self.selected_char = Some(ids.quixote);
            }
            Shot::Audio => {
                self.tab = Tab::Audio;
                self.audio_page = AudioPage::Review;
            }
            Shot::History => self.side = Side::History,
            Shot::Settings => self.open_settings(crate::settings::Topic::Editor),
            Shot::Focus => self.focus = Some(focus::Focus::for_screenshot()),
            Shot::Cards => self.side = Side::Cards,
            Shot::Timeline => self.side = Side::Timeline,
            Shot::Plot => self.side = Side::Plot,
        }
    }

    /// One frame of screenshot mode: set up each screen, let it settle,
    /// capture it, then move on; close the window when all are saved.
    pub(super) fn drive_shots(&mut self, ctx: &egui::Context) {
        let Some(mut sh) = self.shots.take() else { return };
        ctx.request_repaint();
        let finished = sh.capture.as_ref().and_then(|c| c.lock().ok()?.take());
        if let Some(result) = finished {
            match result {
                Ok(path) => {
                    eprintln!("Saved {}", path.display());
                    sh.saved.push(path);
                }
                Err(e) => eprintln!("Screenshot failed: {e}"),
            }
            sh.capture = None;
            sh.step += 1;
            sh.frame = 0;
            ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique(shots::SPELL_PROBE)));
            egui::Popup::close_all(ctx);
        }
        match sh.current() {
            None if sh.capture.is_none() => {
                eprintln!("{} screenshots saved in {}", sh.saved.len(), sh.dir.display());
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                self.allow_close = true;
            }
            Some(shot) if sh.capture.is_none() => {
                if sh.frame == 0 {
                    self.setup_shot(shot, sh.ids);
                }
                if shot == Shot::Format && sh.frame == 6
                    && let Some((_, layout)) = &self.format_cache {
                        self.format_jump = layout.pages.iter().position(|p| p.section == Some(sh.ids.mills));
                    }
                if shot == Shot::Spellcheck {
                    if sh.frame == 4 {
                        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(shots::SPELL_PROBE), true));
                    }
                    if sh.frame == 8 {
                        match ctx.data(|d| d.get_temp::<egui::Pos2>(egui::Id::unique(shots::SPELL_POS))) {
                            Some(pos) => sh.inject = Some(Inject::Press(pos)),
                            None => eprintln!("No misspelled word on screen to right-click"),
                        }
                    }
                }
                if sh.frame >= shots::SETTLE {
                    let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
                    let out = slot.clone();
                    let path = sh.dir.join(format!("{}.png", shot.file()));
                    ctx.request_screenshot(move |img| {
                        let r = shots::save_png(&img, &path).map(|()| path);
                        if let Ok(mut o) = out.lock() {
                            *o = Some(r);
                        }
                    });
                    sh.capture = Some(slot);
                }
                sh.frame += 1;
            }
            _ => {}
        }
        self.shots = Some(sh);
    }
}
