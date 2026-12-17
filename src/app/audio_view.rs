//! Audio setup, playback, generation and editing.

use crate::{audio, editor, elevenlabs};
use crate::elevenlabs::{Event, KeySource, Voice};
use crate::model::{NodeId, Speaker, Stability, VoiceMode};
use eframe::egui::{Align, Color32, Key, self};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use super::{App, AudioPage, Connection, GenConfirm, GenJob, GenState, Side, Tab, fmt_thousands};

impl App {
    /// One-line ElevenLabs connection status. `short` is for Audio Setup,
    /// where setup instructions live elsewhere.
    fn connection_status(&self, ui: &mut egui::Ui, short: bool) {
        let green = Color32::from_rgb(40, 160, 80);
        let red = ui.visuals().error_fg_color;
        match &self.connection {
            _ if !self.audio_service_on && short => {
                ui.label("No audio service set up. Voices can still be typed in by ID.");
            }
            Connection::Unchecked if self.api_key.trim().is_empty() => {
                ui.label(if short {
                    "ElevenLabs isn't connected yet."
                } else {
                    "Not connected. Get a key from ElevenLabs, paste it above, then Save & check."
                });
            }
            Connection::Unchecked => {
                ui.label("ElevenLabs key not checked yet.");
            }
            Connection::Checking => {
                ui.spinner();
                ui.label("Checking the key and loading voices\u{2026}");
            }
            Connection::Connected(n) => {
                ui.colored_label(green, format!("\u{25CF} ElevenLabs connected \u{b7} {n} voices"));
            }
            Connection::Failed(e) => {
                ui.colored_label(red, format!("\u{2716} {e}"));
            }
        }
    }

    /// The Audio service section of Settings: choose a service and manage
    /// its account.
    pub(super) fn audio_service_ui(&mut self, ui: &mut egui::Ui) {
        let mut load = false;
        ui.horizontal(|ui| {
            ui.label("Service");
            egui::ComboBox::from_id_salt("audio_service")
                .selected_text(if self.audio_service_on { "ElevenLabs" } else { "None" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.audio_service_on, false, "None");
                    ui.selectable_value(&mut self.audio_service_on, true, "ElevenLabs");
                });
        });
        if !self.audio_service_on {
            ui.weak("Add ElevenLabs to browse and preview voices from your account.");
            if self.key_source == KeySource::Saved {
                ui.weak("Your saved ElevenLabs key is kept. Choose ElevenLabs and click Forget to remove it.");
            }
            return;
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("API key");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.api_key)
                    .password(true)
                    .hint_text("Paste your ElevenLabs API key")
                    .desired_width(320.0),
            );
            if edit.changed() {
                self.connection = Connection::Unchecked;
            }
            let can_save = !self.api_key.trim().is_empty();
            if ui
                .add_enabled(can_save, egui::Button::new("Save & check"))
                .on_hover_text("Store the key on this computer and test it with ElevenLabs")
                .clicked()
            {
                match elevenlabs::save_key(&self.api_key) {
                    Ok(()) => {
                        self.key_source = KeySource::Saved;
                        load = true;
                    }
                    Err(e) => self.connection = Connection::Failed(format!("Could not save the key: {e}")),
                }
            }
            if self.key_source == KeySource::Saved && ui.button("Forget").clicked() {
                self.voices.clear();
                match elevenlabs::save_key("") {
                    Ok(()) => {
                        (self.api_key, self.key_source) = elevenlabs::load_key();
                        self.message = "Saved API key removed".into();
                        self.connection = Connection::Unchecked;
                        load = !self.api_key.is_empty();
                    }
                    Err(e) => self.connection = Connection::Failed(format!("Could not remove the key: {e}")),
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            self.connection_status(ui, false);
            if matches!(self.connection, Connection::Connected(_)) && ui.small_button("Reload voices").clicked() {
                load = true;
            }
        });
        match self.key_source {
            KeySource::Saved => {
                ui.weak(format!(
                    "Saved on this computer in {}, never in your book file.",
                    elevenlabs::key_location()
                ));
            }
            KeySource::Environment => {
                ui.weak(format!(
                    "Using the {} environment variable. Click Save & check to keep using it when \
                     Wordmill is opened from Finder or the Dock.",
                    elevenlabs::KEY_ENV
                ));
            }
            KeySource::None => {}
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .button("Get a key\u{2026}")
                .on_hover_text(elevenlabs::KEYS_URL)
                .clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(elevenlabs::KEYS_URL));
            }
            ui.weak("Opens your ElevenLabs API keys page in your browser.");
        });
        egui::CollapsingHeader::new("How to make a key for Wordmill")
            .id_salt("eleven_key_help")
            .default_open(self.api_key.trim().is_empty())
            .show(ui, |ui| {
                ui.label(
                    "Give Wordmill its own restricted key, so it can only do what it needs \
                     and can be turned off without affecting anything else.",
                );
                ui.add_space(4.0);
                for step in [
                    "1. Click Get a key\u{2026}, then Create Key. Name it \u{201C}Wordmill\u{201D}.",
                    "2. Leave Restrict Key switched on. Every endpoint starts at No Access.",
                    "3. Change only the endpoints below. Leave everything else at No Access.",
                ] {
                    ui.label(step);
                }
                ui.add_space(4.0);
                egui::Frame::group(ui.style()).inner_margin(6.0).show(ui, |ui| {
                    egui::Grid::new("eleven_permissions").num_columns(3).spacing([16.0, 6.0]).show(ui, |ui| {
                        ui.strong("Endpoint");
                        ui.strong("Set to");
                        ui.strong("Used for");
                        ui.end_row();
                        for p in elevenlabs::PERMISSIONS {
                            ui.label(p.endpoint);
                            if p.required {
                                ui.strong(p.level);
                            } else {
                                ui.label(format!("{} (later)", p.level));
                            }
                            ui.label(p.used_for);
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(4.0);
                for step in [
                    "4. Optional: under Usage Limits, set a credit limit to cap what the key can spend, \
                     and choose an Expire After date.",
                    "5. Keep \u{201C}Auto-disable if leaked\u{201D} switched on.",
                    "6. Click Create Key, copy the key (it's only shown once), paste it above and click \
                     Save & check.",
                ] {
                    ui.label(step);
                }
                ui.add_space(2.0);
                ui.weak(
                    "If the check says the key isn't allowed to list voices, edit the key on ElevenLabs \
                     and set Voices to Read.",
                );
            });
        if load {
            self.load_voices();
        }
    }


    /// Apply finished background requests and keep playback state current.
    pub(super) fn poll_elevenlabs(&mut self) {
        for ev in self.voice_catalog.poll().into_iter().chain(self.eleven.poll()) {
            match ev {
                Event::Voices(Ok(v)) => {
                    self.activity.note(format!("ElevenLabs connected \u{b7} {} voices", v.len()));
                    self.connection = Connection::Connected(v.len());
                    self.voices = v;
                }
                Event::Voices(Err(e)) => {
                    self.activity.note(format!("ElevenLabs connection failed: {e}"));
                    self.connection = Connection::Failed(e);
                }
                Event::Progress { section, done, total } => {
                    if let Some(job) = self.gen_active.as_mut().filter(|j| j.section == section) {
                        job.done = done;
                        job.total = total;
                    }
                }
                Event::Generated { section, result } => {
                    let job = self.gen_active.take().filter(|j| j.section == section);
                    match result {
                        Ok(()) => {
                            if let (Some(job), Some(n)) = (job, self.book.find_mut(section)) {
                                n.audio = Some(crate::model::SectionAudio { file: job.file, fingerprint: job.fingerprint });
                                self.dirty = true;
                            }
                            self.message = "Audio generated".into();
                        }
                        Err(e) => {
                            if e == "Cancelled" {
                                self.gen_queue.clear();
                                self.message = "Generation cancelled".into();
                            } else {
                                // A failure (credits, key) would repeat for the rest.
                                self.gen_queue.clear();
                                self.message = format!("Audio generation failed: {e}");
                                self.gen_errors.insert(section, e);
                            }
                        }
                    }
                    self.start_next_generation();
                }
                Event::Preview { voice_id, result } => match result {
                    Ok(bytes) => {
                        self.previews.insert(voice_id.clone(), bytes);
                        if self.preview_wanted.as_deref() == Some(voice_id.as_str()) {
                            self.play_preview(&voice_id);
                        }
                    }
                    Err(e) => {
                        self.preview_wanted = None;
                        self.message = format!("Preview failed: {e}");
                    }
                },
            }
        }
        if self.playing.is_some() && !self.player.is_playing() {
            self.playing = None;
        }
    }

    fn load_voices(&mut self) {
        if self.api_key.trim().is_empty() {
            self.connection = Connection::Unchecked;
            return;
        }
        self.voices_tried = true;
        self.connection = Connection::Checking;
        self.voice_catalog.load_voices(self.api_key.trim().to_string());
    }

    /// Play a voice's sample, downloading it first if needed. Pressing the
    /// button of the voice that is playing stops it.
    fn toggle_preview(&mut self, voice_id: &str) {
        if self.playing.as_deref() == Some(voice_id) {
            self.player.stop();
            self.playing = None;
            return;
        }
        if self.previews.contains_key(voice_id) {
            self.play_preview(voice_id);
            return;
        }
        let url = self.voices.iter().find(|v| v.voice_id == voice_id).and_then(|v| v.preview_url.clone());
        match url {
            Some(url) => {
                self.preview_wanted = Some(voice_id.to_string());
                self.eleven.fetch_preview(voice_id.to_string(), url);
            }
            None => self.message = "This voice has no preview sample.".into(),
        }
    }

    fn play_preview(&mut self, voice_id: &str) {
        self.preview_wanted = None;
        let Some(bytes) = self.previews.get(voice_id).cloned() else { return };
        match self.player.play(bytes) {
            Ok(()) => self.playing = Some(voice_id.to_string()),
            Err(e) => self.message = format!("Could not play preview: {e}"),
        }
    }

    /// A voice dropdown with search and per-voice preview, plus a preview
    /// button for the chosen voice. Returns (changed, voice to preview).
    fn voice_picker(
        ui: &mut egui::Ui,
        salt: impl std::hash::Hash + std::fmt::Debug,
        voice_id: &mut String,
        voices: &[Voice],
        filter: &mut String,
        playing: Option<&str>,
    ) -> (bool, Option<String>) {
        let mut changed = false;
        let mut preview = None;
        let play_icon = |id: &str| if playing == Some(id) { "\u{25A0}" } else { "\u{25B6}" };
        let current = voices.iter().find(|v| v.voice_id == *voice_id);
        let shown = match (current, voice_id.trim().is_empty()) {
            (Some(v), _) => v.name.clone(),
            (None, true) => "Not set".to_string(),
            (None, false) => format!("ID {}", voice_id.trim()),
        };
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() - 46.0).clamp(85.0, 240.0);
            egui::ComboBox::from_id_salt(("voice_picker", salt))
                .selected_text(shown)
                .width(width)
                .height(360.0)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| {
                    ui.set_min_width(380.0);
                    if voices.is_empty() {
                        ui.weak("Load voices to pick from your ElevenLabs account, or paste an ID below.");
                    } else {
                        ui.add(egui::TextEdit::singleline(filter).hint_text("Search name, accent, age\u{2026}"));
                        ui.separator();
                        if ui.selectable_label(voice_id.trim().is_empty(), "Not set").clicked() {
                            voice_id.clear();
                            changed = true;
                        }
                        for v in voices.iter().filter(|v| v.matches(filter)) {
                            ui.horizontal(|ui| {
                                let can_play = v.preview_url.is_some();
                                if ui
                                    .add_enabled(can_play, egui::Button::new(play_icon(&v.voice_id)).small())
                                    .on_hover_text("Play sample")
                                    .clicked()
                                {
                                    preview = Some(v.voice_id.clone());
                                }
                                let summary = v.summary();
                                let text = if summary.is_empty() {
                                    egui::RichText::new(&v.name)
                                } else {
                                    egui::RichText::new(format!("{}  \u{b7}  {summary}", v.name))
                                };
                                if ui.selectable_label(*voice_id == v.voice_id, text).clicked() {
                                    *voice_id = v.voice_id.clone();
                                    changed = true;
                                }
                            });
                        }
                    }
                    ui.separator();
                    ui.label(egui::RichText::new("Voice ID").weak().small());
                    changed |= ui.add(egui::TextEdit::singleline(voice_id).desired_width(f32::INFINITY)).changed();
                });
            let can_play = current.is_some_and(|v| v.preview_url.is_some());
            if ui
                .add_enabled(can_play, egui::Button::new(play_icon(voice_id)))
                .on_hover_text("Play this voice's sample")
                .clicked()
            {
                preview = Some(voice_id.clone());
            }
        });
        if let Some(voice) = current {
            ui.weak(voice.summary());
        }
        (changed, preview)
    }

    pub(super) fn audio_workspace(&mut self, ui: &mut egui::Ui) {
        let mut page = self.audio_page;
        egui::Panel::top("audio_pages")
            .frame(egui::Frame::NONE.fill(ui.visuals().panel_fill).inner_margin(egui::Margin::symmetric(16, 7)))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (destination, label) in [(AudioPage::Setup, "Setup"), (AudioPage::Review, "Review and Generate")] {
                        if crate::theme::glass_button(ui, label, page == destination).clicked() {
                            page = destination;
                        }
                    }
                    if ui.button("Help").clicked() {
                        self.audio_help_open = true;
                    }
                });
            });
        self.audio_page = page;
        let index = usize::from(page == AudioPage::Review);
        let (left_title, right_title) = match page {
            AudioPage::Setup => ("Characters", "Voice settings"),
            AudioPage::Review => ("Sections", "Section audio"),
        };
        if self.audio_sidebar_open[index] {
            egui::Panel::left(("audio_sidebar", index)).default_size(212.0).min_size(200.0)
                .frame(Self::workspace_column(ui)).show(ui, |ui| {
                    self.audio_sidebar_open[index] = !Self::format_panel_header(ui, left_title, "‹", &format!("Hide {left_title}"));
                    ui.separator();
                    match page {
                        AudioPage::Setup => {
                            let before = self.selected_char;
                            self.character_list_ui(ui);
                            if before != self.selected_char {
                                self.audio_setup_jump = self.selected_char;
                            }
                        }
                        AudioPage::Review => {
                            let actions = self.outline_ui(ui, false);
                            self.apply_outline_actions(ui.ctx(), actions);
                        }
                    }
                });
        } else {
            self.audio_sidebar_open[index] = Self::collapsed_column(
                ui, egui::Panel::left(("audio_sidebar_closed", index)), "›", &format!("Show {left_title}"),
            );
        }
        if self.audio_inspector_open[index] {
            egui::Panel::right(("audio_inspector", index)).exact_size(271.0).resizable(false)
                .frame(Self::workspace_column(ui)).show(ui, |ui| {
                    self.audio_inspector_open[index] = !Self::format_panel_header(ui, right_title, "›", &format!("Hide {right_title}"));
                    ui.separator();
                    egui::ScrollArea::vertical().id_salt(("audio_controls", index)).show(ui, |ui| {
                        match page {
                            AudioPage::Setup => self.audio_voice_settings(ui),
                            AudioPage::Review => self.audio_review_controls(ui),
                        }
                    });
                });
        } else {
            self.audio_inspector_open[index] = Self::collapsed_column(
                ui, egui::Panel::right(("audio_inspector_closed", index)), "‹", &format!("Show {right_title}"),
            );
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui.visuals().panel_fill).inner_margin(egui::Margin::symmetric(22, 12)))
            .show(ui, |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                match page {
                    AudioPage::Setup => self.audio_setup_ui(ui),
                    AudioPage::Review => self.audio_ui(ui),
                }
            });
    }

    fn audio_voice_settings(&mut self, ui: &mut egui::Ui) {
        let audio = &mut self.book.audio;
        ui.label("Model");
        self.dirty |= ui.text_edit_singleline(&mut audio.model_id).changed();
        ui.label("Stability");
        egui::ComboBox::from_id_salt("audio_stability").selected_text(audio.stability.label()).show_ui(ui, |ui| {
            for choice in Stability::ALL {
                self.dirty |= ui.selectable_value(&mut audio.stability, choice, choice.label()).on_hover_text(choice.help()).changed();
            }
        });
        ui.weak(audio.stability.help());
        if audio.stability == Stability::Robust && audio.mode == VoiceMode::Narrator {
            ui.colored_label(ui.visuals().warn_fg_color,
                "One-narrator mode follows voice directions better with Natural or Creative stability.");
        }

        if let Some(id) = self.selected_char
            && let Some(character) = self.book.find_character_mut(id)
        {
            ui.separator();
            ui.heading(&character.name);
            ui.label("Voice");
            let (changed, preview) = Self::voice_picker(ui, ("cast_inspector", id), &mut character.voice_id,
                &self.voices, &mut self.voice_filter, self.playing.as_deref());
            self.dirty |= changed;
            ui.label("Voice direction");
            self.dirty |= ui.text_edit_singleline(&mut character.voice_direction).changed();
            if let Some(voice) = preview {
                self.toggle_preview(&voice);
            }
        }
    }

    fn audio_setup_ui(&mut self, ui: &mut egui::Ui) {
        if self.audio_service_on && !self.voices_tried && self.voices.is_empty() && !self.api_key.trim().is_empty() {
            self.load_voices();
        }
        let mut preview: Option<String> = None;
        let mut dirty = false;
        let mut add = false;
        let jump = self.audio_setup_jump.take();
        let playing = self.playing.clone();
        let section = |ui: &mut egui::Ui, title: &str| {
            ui.add_space(12.0);
            ui.heading(title);
            ui.add_space(4.0);
        };

        let width = ui.available_width().min(820.0);
        egui::ScrollArea::vertical().auto_shrink(false).max_width(width).show(ui, |ui| {
            ui.set_max_width(width);


            Self::story_heading(ui, "Audio setup");
            ui.horizontal_wrapped(|ui| {
                self.connection_status(ui, true);
                if ui.button("Audio service\u{2026}").on_hover_text("ElevenLabs account and API key, in Settings").clicked() {
                    self.open_settings(crate::settings::Topic::AudioService);
                }
            });

            section(ui, "Narration");
            let a = &mut self.book.audio;
            let before = a.clone();
            Self::story_sheet(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label("Narrator voice");
                    let (c, p) = Self::voice_picker(
                        ui,
                        "narrator",
                        &mut a.narrator_voice_id,
                        &self.voices,
                        &mut self.voice_filter,
                        playing.as_deref(),
                    );
                    dirty |= c;
                    preview = preview.take().or(p);
                });
                ui.radio_value(&mut a.mode, VoiceMode::Narrator, "One narrator performs every character")
                    .on_hover_text("Each character's voice direction is sent as an audio tag, e.g. [gravelly, low].");
                ui.radio_value(&mut a.mode, VoiceMode::Cast, "Full cast: characters with a voice speak in it")
                    .on_hover_text("Characters without a voice are performed by the narrator.");
            });
            dirty |= *a != before;
            let cast_mode = a.mode == VoiceMode::Cast;

            section(ui, "Pronunciation and emphasis");
            ui.weak(
                "Applied to everything spoken automatically, in order. Paragraphs with their own audio \
                 version, and section titles or lead-ins you typed, are read exactly as written.",
            );
            let rules = &mut self.book.audio.rules;
            let mut remove: Option<usize> = None;
            for (i, rule) in rules.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    Self::story_sheet(ui).show(ui, |ui| {
                        let width = ((ui.available_width() - 12.0) / 2.0).clamp(80.0, 240.0);
                        ui.horizontal_wrapped(|ui| {
                            for (label, value, hint) in [
                                ("Find", &mut rule.find, "Siobhan"),
                                ("Say as", &mut rule.say, "shi-VAWN"),
                            ] {
                                ui.vertical(|ui| {
                                    ui.label(label);
                                    dirty |= ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(width)).changed();
                                });
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            dirty |= ui.checkbox(&mut rule.whole_word, "Whole word").changed();
                            dirty |= ui.checkbox(&mut rule.case_sensitive, "Match case").changed();
                            if ui.small_button("Remove rule").clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                });
            }
            if let Some(i) = remove {
                rules.remove(i);
                dirty = true;
            }
            if ui
                .button("+ Add rule")
                .on_hover_text("Respell a name, or add emphasis or a tag wherever a phrase appears")
                .clicked()
            {
                rules.push(crate::model::AudioRule::default());
                dirty = true;
            }

            section(ui, "Cast");
            if self.book.characters.is_empty() {
                ui.weak("No characters yet. Add one below, or on the Characters tab.");
            }
            for c in &mut self.book.characters {
                let resp = egui::Frame::group(ui.style()).inner_margin(8.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    dirty |= editor::editable_heading(
                        ui,
                        egui::TextEdit::singleline(&mut c.name)
                            .font(egui::TextStyle::Heading)
                            .hint_text("Name")
                            .desired_width(f32::INFINITY),
                    )
                    .changed();
                    ui.label(egui::RichText::new("Description").weak().small());
                    dirty |= ui
                        .add(
                            egui::TextEdit::multiline(&mut c.description)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .changed();
                    ui.label(egui::RichText::new("Voice direction (how the narrator performs them)").weak().small());
                    dirty |= ui
                        .add(
                            egui::TextEdit::singleline(&mut c.voice_direction)
                                .hint_text("e.g. gravelly, low, slow")
                                .desired_width(f32::INFINITY),
                        )
                        .changed();
                    let voice_label = if cast_mode { "Voice" } else { "Voice (used in full-cast mode)" };
                    ui.label(egui::RichText::new(voice_label).weak().small());
                    let (ch, p) = Self::voice_picker(
                        ui,
                        ("char", c.id),
                        &mut c.voice_id,
                        &self.voices,
                        &mut self.voice_filter,
                        playing.as_deref(),
                    );
                    dirty |= ch;
                    preview = preview.take().or(p);
                });
                if jump == Some(c.id) {
                    resp.response.scroll_to_me(Some(Align::TOP));
                }
                ui.add_space(4.0);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.new_char_name)
                        .hint_text("New character name")
                        .desired_width(240.0),
                );
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if ui.button("+ Add character").clicked() || enter {
                    add = true;
                }
            });
            ui.add_space(16.0);
        });

        self.dirty |= dirty;
        if let Some(id) = preview {
            self.toggle_preview(&id);
        }
        if add {
            let name = self.new_char_name.trim().to_string();
            let name = if name.is_empty() { "New character".to_string() } else { name };
            self.snapshot();
            let id = self.book.add_character(&name);
            self.selected_char = Some(id);
            self.audio_setup_jump = Some(id);
            self.new_char_name.clear();
            self.dirty = true;
        }
    }

    // ---------- audio generation ----------

    /// Folder beside the book file where generated audio is saved.
    fn audio_dir(&self) -> Option<PathBuf> {
        let p = self.path.as_ref()?;
        let stem = p.file_stem()?.to_string_lossy().to_string();
        Some(p.parent()?.join(format!("{stem} audio")))
    }

    fn section_state(&self, id: NodeId) -> GenState {
        if let Some(job) = self.gen_active.as_ref().filter(|j| j.section == id) {
            return GenState::Generating(job.done, job.total);
        }
        if self.gen_queue.contains(&id) {
            return GenState::Queued;
        }
        let failed = self.gen_errors.get(&id).cloned();
        let Some(node) = self.book.find(id) else { return GenState::None(failed) };
        let Some(rec) = &node.audio else { return GenState::None(failed) };
        let Some(path) = self.audio_dir().map(|d| d.join(&rec.file)).filter(|p| p.exists()) else {
            return GenState::None(failed);
        };
        let current = audio::section(&self.book, id)
            .map(|s| audio::fingerprint(&audio::requests(&self.book, &s)))
            .is_some_and(|fp| fp == rec.fingerprint);
        if current { GenState::Current(path) } else { GenState::Stale(path, failed) }
    }

    /// Check everything needed to generate, then ask for confirmation with
    /// the cost.
    fn request_generate(&mut self, ids: Vec<NodeId>) {
        if !self.audio_service_on || self.api_key.trim().is_empty() {
            self.message = "Connect ElevenLabs first: Settings \u{2192} Audio service.".into();
            self.open_settings(crate::settings::Topic::AudioService);
            return;
        }
        if self.audio_dir().is_none() {
            self.message = "Save the book first; audio is saved in a folder next to it.".into();
            return;
        }
        let mut sections = Vec::new();
        let mut chars = 0;
        for id in ids {
            let Some(sec) = audio::section(&self.book, id) else { continue };
            let reqs = audio::requests(&self.book, &sec);
            if sec.lines.is_empty() {
                continue;
            }
            if audio::missing_voice(&reqs) {
                self.message = "Choose a narrator voice in Audio Setup before generating.".into();
                self.go_audio(AudioPage::Setup);
                return;
            }
            chars += audio::char_count(&reqs);
            sections.push(id);
        }
        if sections.is_empty() {
            self.message = "Nothing to generate: those sections have no text, or their audio is up to date.".into();
            return;
        }
        self.refresh_audio_cache();
        let unreviewed = self
            .audio_cache
            .as_ref()
            .map_or(0, |(_, _, f)| f.iter().filter(|(id, _)| sections.contains(id)).count());
        self.gen_confirm = Some(GenConfirm { sections, chars, unreviewed });
    }

    fn start_next_generation(&mut self) {
        if self.gen_active.is_some() {
            return;
        }
        let Some(dir) = self.audio_dir() else {
            self.gen_queue.clear();
            return;
        };
        let order: Vec<NodeId> = self.book.flatten().into_iter().map(|(id, _, _)| id).collect();
        while let Some(id) = self.gen_queue.pop_front() {
            let Some(sec) = audio::section(&self.book, id) else { continue };
            let reqs = audio::requests(&self.book, &sec);
            if sec.lines.is_empty() || reqs.is_empty() {
                continue;
            }
            let index = order.iter().position(|o| *o == id).unwrap_or(0);
            let file = audio::audio_file_name(index, &sec.title);
            let cancel = Arc::new(AtomicBool::new(false));
            self.gen_errors.remove(&id);
            self.gen_active = Some(GenJob {
                section: id,
                done: 0,
                total: reqs.len(),
                cancel: cancel.clone(),
                file: file.clone(),
                fingerprint: audio::fingerprint(&reqs),
            });
            self.activity.note(format!("Generating audio for \u{201C}{}\u{201D}", sec.title));
            self.eleven.generate(self.api_key.trim().to_string(), id, reqs, dir.join(file), cancel);
            return;
        }
    }

    pub(super) fn cancel_generation(&mut self) {
        self.gen_queue.clear();
        if let Some(job) = &self.gen_active {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Play or stop a section's generated audio.
    fn toggle_section_audio(&mut self, id: NodeId, path: &std::path::Path) {
        let key = format!("section:{id}");
        if self.playing.as_deref() == Some(key.as_str()) {
            self.player.stop();
            self.playing = None;
            return;
        }
        match std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| self.player.play(b)) {
            Ok(()) => self.playing = Some(key),
            Err(e) => self.message = format!("Could not play section audio: {e}"),
        }
    }

    fn reveal(path: &std::path::Path) {
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
        #[cfg(not(target_os = "macos"))]
        if let Some(dir) = path.parent() {
            let _ = super::webbrowser_open(dir);
        }
    }

    pub(super) fn generate_confirm_window(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.gen_confirm else { return };
        let mut go = false;
        let mut cancel = false;
        let n = c.sections.len();
        let dir = self.audio_dir().map(|d| d.display().to_string()).unwrap_or_default();
        egui::Modal::new(egui::Id::unique("generate_confirm")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(if n == 1 { "Generate audio for this section?" } else { "Generate audio?" });
            ui.add_space(6.0);
            ui.label(format!(
                "{n} section{} \u{b7} about {} characters. ElevenLabs bills roughly one credit per \
                 character, so this uses about {} credits.",
                if n == 1 { "" } else { "s" },
                fmt_thousands(c.chars),
                fmt_thousands(c.chars)
            ));
            if c.unreviewed > 0 {
                ui.add_space(4.0);
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    if c.unreviewed == 1 {
                        "1 paragraph still needs review (a guessed speaker or an out-of-date audio version). \
                         Check it first to avoid paying twice."
                            .to_string()
                    } else {
                        format!(
                            "{} paragraphs still need review (guessed speakers or out-of-date audio versions). \
                             Check them first to avoid paying twice.",
                            c.unreviewed
                        )
                    },
                );
            }
            ui.add_space(4.0);
            ui.weak(format!("MP3s are saved in {dir}"));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Generate").clicked() {
                    go = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if go {
            let c = self.gen_confirm.take().unwrap();
            for id in c.sections {
                if !self.gen_queue.contains(&id) {
                    self.gen_queue.push_back(id);
                }
            }
            self.start_next_generation();
        } else if cancel || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.gen_confirm = None;
        }
    }

    // ---------- audio view ----------

    /// Recompute book-wide attribution only when text, hand-set speakers or
    /// character names change.
    pub(super) fn refresh_audio_cache(&mut self) {
        let mut h = DefaultHasher::new();
        for (id, _, _) in self.book.flatten() {
            if let Some(n) = self.book.find(id) {
                n.title.hash(&mut h);
                n.body.hash(&mut h);
                n.audio_speakers.hash(&mut h);
                n.audio_edits.hash(&mut h);
            }
        }
        for c in &self.book.characters {
            (c.id, &c.name, &c.aliases).hash(&mut h);
        }
        let sig = h.finish();
        if self.audio_cache.as_ref().is_some_and(|(s, ..)| *s == sig) {
            return;
        }
        let sections = audio::build(&self.book);
        // Paragraphs to review, in reading order: guessed or missing
        // speakers, and audio versions written for an earlier text.
        let mut flagged: Vec<(NodeId, String)> = Vec::new();
        for sec in &sections {
            for l in &sec.lines {
                let Some(paragraph) = l.paragraph() else {
                    continue;
                };
                let guessed =
                    matches!(l, audio::Line::Dialogue { confidence, .. } if confidence.flagged());
                let stale = matches!(
                    sec.edits.get(paragraph),
                    Some(audio::EditState::Stale { .. })
                );
                let dup = flagged
                    .last()
                    .is_some_and(|(id, p)| *id == sec.id && p == paragraph);
                if (guessed || stale) && !dup {
                    flagged.push((sec.id, paragraph.to_string()));
                }
            }
        }
        self.audio_cache = Some((sig, audio::stats(&sections), flagged));
    }

    /// Shell loop that sends every exported request to Text to Dialogue and
    /// saves an MP3 beside it.
    fn generate_command(dir: Option<&std::path::Path>) -> String {
        let dir = dir.map_or("<export folder>".to_string(), |d| d.display().to_string());
        format!(
            "cd \"{dir}\"\n\
             for f in *.json; do\n  \
               curl --fail -sS -X POST https://api.elevenlabs.io/v1/text-to-dialogue \\\n    \
                 -H \"xi-api-key: $ELEVENLABS_API_KEY\" -H \"Content-Type: application/json\" \\\n    \
                 --data @\"$f\" -o \"${{f%.json}}.mp3\" && echo \"$f\"\n\
             done"
        )
    }

    /// Step-by-step audio workflow with live progress for each step.
    pub(super) fn audio_help_window(&mut self, ctx: &egui::Context) {
        self.refresh_audio_cache();
        let flagged = self.audio_cache.as_ref().map_or(0, |(_, _, f)| f.len());
        let narrator_mode = self.book.audio.mode == VoiceMode::Narrator;
        let total = self.book.characters.len();
        let voiced = self
            .book
            .characters
            .iter()
            .filter(|c| if narrator_mode { !c.voice_direction.trim().is_empty() } else { !c.voice_id.trim().is_empty() })
            .count();
        let connected = matches!(self.connection, Connection::Connected(_));
        let narrator_set = !self.book.audio.narrator_voice_id.trim().is_empty();
        let exported = self.last_audio_export.clone();
        let with_text: Vec<NodeId> = self
            .book
            .flatten()
            .into_iter()
            .map(|(id, _, _)| id)
            .filter(|id| self.book.find(*id).is_some_and(|n| !n.body.trim().is_empty()))
            .collect();
        let generated = with_text.iter().filter(|id| matches!(self.section_state(**id), GenState::Current(_))).count();
        let with_text = with_text.len();

        #[derive(Clone, Copy)]
        enum Go {
            Settings,
            Setup,
            Characters,
            Review,
            Export,
            Copy,
        }
        let go: std::cell::Cell<Option<Go>> = std::cell::Cell::new(None);
        let green = Color32::from_rgb(40, 160, 80);
        let mut open = self.audio_help_open;

        egui::Window::new("Setting up audio")
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .vscroll(true)
            .max_height(680.0)
            .show(ctx, |ui| {
                ui.label(
                    "Wordmill turns your book into a script for ElevenLabs. Work through these steps in order; \
                     each one shows its progress.",
                );
                ui.add_space(8.0);
                let step = |ui: &mut egui::Ui, n: usize, title: &str, done: Option<bool>, body: &dyn Fn(&mut egui::Ui)| {
                    ui.horizontal(|ui| {
                        let (mark, color) = match done {
                            Some(true) => ("\u{2714}", green),
                            Some(false) => ("\u{25CB}", ui.visuals().weak_text_color()),
                            None => ("\u{2022}", ui.visuals().weak_text_color()),
                        };
                        ui.colored_label(color, egui::RichText::new(mark).strong());
                        ui.strong(format!("{n}. {title}"));
                    });
                    ui.indent(("help_step", n), |ui| body(ui));
                    ui.add_space(8.0);
                };

                step(ui, 1, "Connect ElevenLabs", Some(connected), &|ui| {
                    ui.label(
                        "In Settings \u{2192} Audio service, choose ElevenLabs, create a restricted key \
                         (Voices: Read and Text to Speech: Access) and click Save & check.",
                    );
                    ui.weak("Optional: without it you can still paste voice IDs by hand.");
                    if ui.button("Open Audio service settings").clicked() {
                        go.set(Some(Go::Settings));
                    }
                });

                step(ui, 2, "Choose the narration", Some(narrator_set), &|ui| {
                    ui.label(
                        "In Audio Setup \u{2192} Narration, pick the narrator voice (\u{25B6} plays a sample), \
                         One narrator or Full cast, and Stability. Natural or Creative follow voice directions best.",
                    );
                    if ui.button("Open Audio Setup").clicked() {
                        go.set(Some(Go::Setup));
                    }
                });

                let what = if narrator_mode { "a voice direction" } else { "a voice" };
                step(ui, 3, "Give each character a voice", Some(total > 0 && voiced == total), &|ui| {
                    ui.label(format!("{voiced} of {total} characters have {what}."));
                    ui.label(if narrator_mode {
                        "One narrator: write a short direction per character, e.g. \u{201C}gravelly, low, slow\u{201D}. \
                         It's sent as an audio tag such as [gravelly, low, slow]."
                    } else {
                        "Full cast: pick a voice per character. Anyone without one is read by the narrator, \
                         using their voice direction."
                    });
                    ui.label(
                        "Add every name a character is called by (\u{201C}the captain\u{201D}, nicknames) as aliases \
                         on the Characters tab, so their lines are found.",
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Open Audio Setup").clicked() {
                            go.set(Some(Go::Setup));
                        }
                        if ui.button("Open Characters").clicked() {
                            go.set(Some(Go::Characters));
                        }
                    });
                });

                step(ui, 4, "Check who says each line", Some(flagged == 0), &|ui| {
                    if flagged == 0 {
                        ui.label("Every dialogue line has a speaker.");
                    } else {
                        ui.label(format!("{flagged} paragraph{} still to review.", if flagged == 1 { "" } else { "s" }));
                    }
                    ui.label(
                        "In Editor \u{2192} Audio, click Next \u{25B6} to step through guessed lines. \
                         Click \u{2714} Confirm when the guess is right, or pick the speaker from the dropdown.",
                    );
                    if ui.button("Open the Audio review").clicked() {
                        go.set(Some(Go::Review));
                    }
                });

                step(ui, 5, "Export the script (optional)", None, &|ui| {
                    ui.label(
                        "Writes script.txt, a readable version to check or share, and the raw Text to Dialogue \
                         request files. Not needed to generate audio in Wordmill.",
                    );
                    if let Some(d) = &exported {
                        ui.weak(format!("Last exported to {}", d.display()));
                    }
                    if ui.button("Export\u{2026}").clicked() {
                        go.set(Some(Go::Export));
                    }
                });

                step(ui, 6, "Generate the audio", Some(generated > 0 && generated == with_text), &|ui| {
                    ui.label(format!("{generated} of {with_text} sections have up-to-date audio."));
                    ui.label(
                        "In Editor \u{2192} Audio, click Generate audio on a section, or Generate all\u{2026} for \
                         every section that has none or is out of date. You'll see the cost before anything is \
                         sent. MP3s are saved in a folder next to your book; play them with \u{25B6} Play.",
                    );
                    ui.label(
                        "Changing a section's text, speakers, voices or stability marks its audio out of date, \
                         so you know what to regenerate.",
                    );
                    if ui.button("Open the Audio review").clicked() {
                        go.set(Some(Go::Review));
                    }
                    egui::CollapsingHeader::new("Prefer Terminal?").id_salt("help_terminal").show(ui, |ui| {
                        ui.label("After Export, this sends every JSON file to ElevenLabs and saves an MP3 beside it.");
                        let cmd = Self::generate_command(exported.as_deref());
                        egui::Frame::group(ui.style()).inner_margin(6.0).show(ui, |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&cmd).monospace().small()).wrap());
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Copy command").clicked() {
                                go.set(Some(Go::Copy));
                            }
                            ui.weak("First run: export ELEVENLABS_API_KEY=your-key");
                        });
                    });
                });
            });

        self.audio_help_open = open;
        match go.get() {
            Some(Go::Settings) => {
                self.open_settings(crate::settings::Topic::AudioService);
            }
            Some(Go::Setup) => self.go_audio(AudioPage::Setup),
            Some(Go::Characters) => {
                self.tab = Tab::Edit;
                self.side = Side::Characters;
            }
            Some(Go::Review) => {
                self.go_audio(AudioPage::Review);
            }
            Some(Go::Export) => self.export_audio(),
            Some(Go::Copy) => {
                ctx.copy_text(Self::generate_command(self.last_audio_export.as_deref()));
                self.message = "Command copied".into();
            }
            None => {}
        }
    }

    /// Replace the audio version of paragraph `key` in section `id`
    /// (including a stale one re-attached to it); `None` or blank removes it.
    fn set_audio_edit(&mut self, id: NodeId, key: &str, spoken: Option<String>) {
        let Some(n) = self.book.find_mut(id) else {
            return;
        };
        let (map, _) = audio::resolve_edits(&crate::format::strip_notes(&n.body), &n.audio_edits);
        let was = match map.get(key) {
            Some(audio::EditState::Stale { was, .. }) => Some(was.clone()),
            _ => None,
        };
        n.audio_edits
            .retain(|e| e.printed != key && Some(&e.printed) != was.as_ref());
        if let Some(s) = spoken
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            n.audio_edits.push(crate::model::AudioEdit {
                printed: key.to_string(),
                spoken: s,
            });
        }
        self.dirty = true;
    }

    fn export_audio(&mut self) {
        let Some(dir) = rfd::FileDialog::new().set_title("Folder for the audio script").pick_folder() else {
            return;
        };
        self.message = match audio::export(&self.book, &dir) {
            Ok((s, files)) => {
                self.last_audio_export = Some(dir.clone());
                format!(
                "Exported audio script: {files} request files; {} of {} dialogue lines need review",
                    s.guessed + s.unknown,
                    s.dialogue
                )
            }
            Err(e) => format!("Audio export failed: {e}"),
        };
    }

    fn audio_review_controls(&mut self, ui: &mut egui::Ui) {
        if let Some(sel) = self.selected
            && let Some(sec) = audio::section(&self.book, sel)
        {
            self.audio_section_controls(ui, sel, &sec);
        }
        ui.separator();
        ui.heading("Whole book");
        let mut export = false;
        let mut gen_all = false;
        let mut stop_all = false;
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if self.gen_active.is_some() || !self.gen_queue.is_empty() {
                let left = self.gen_queue.len() + usize::from(self.gen_active.is_some());
                ui.spinner();
                ui.label(format!("Generating \u{b7} {left} section{} left", if left == 1 { "" } else { "s" }));
                if ui.button("Stop").clicked() {
                    stop_all = true;
                }
            } else if ui
                .button("Generate all\u{2026}")
                .on_hover_text("Generate audio for every section that has none or is out of date")
                .clicked()
            {
                gen_all = true;
            }
            if ui
                .button("Export\u{2026}")
                .on_hover_text("Write script.txt and ElevenLabs Text to Dialogue request files to a folder")
                .clicked()
            {
                export = true;
            }
        });
        if stop_all {
            self.cancel_generation();
        }
        if export {
            self.export_audio();
        }
        if gen_all {
            let ids: Vec<NodeId> = self
                .book
                .flatten()
                .into_iter()
                .map(|(id, _, _)| id)
                .filter(|id| matches!(self.section_state(*id), GenState::None(_) | GenState::Stale(..)))
                .collect();
            self.request_generate(ids);
        }
    }

    fn audio_section_controls(&mut self, ui: &mut egui::Ui, sel: NodeId, sec: &audio::Section) {
        let warn = ui.visuals().warn_fg_color;
        let state = self.section_state(sel);
        let chars = audio::char_count(&audio::requests(&self.book, sec));
        let playing_this = self.playing.as_deref() == Some(format!("section:{sel}").as_str());
        #[derive(Clone)]
        enum Act {
            Generate,
            Play(PathBuf),
            Reveal(PathBuf),
            Cancel,
        }
        let mut act: Option<Act> = None;
        let mut speech = self
            .book
            .find(sel)
            .map(|n| n.audio_section.clone())
            .unwrap_or_default();
        if !sec.lines.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let play_label = if playing_this { "\u{25A0} Stop" } else { "\u{25B6} Play" };
                let gen_hover = format!("About {} characters (credits)", fmt_thousands(chars));
                let err = |ui: &mut egui::Ui, e: &Option<String>| {
                    if let Some(e) = e {
                        ui.colored_label(ui.visuals().error_fg_color, format!("\u{2716} {e}"));
                    }
                };
                match &state {
                    GenState::None(e) => {
                        let label = if e.is_some() { "Try again" } else { "Generate audio" };
                        if ui.button(label).on_hover_text(gen_hover).clicked() {
                            act = Some(Act::Generate);
                        }
                        err(ui, e);
                    }
                    GenState::Queued => {
                        ui.weak("Queued for generation");
                        if ui.small_button("Stop").clicked() {
                            act = Some(Act::Cancel);
                        }
                    }
                    GenState::Generating(done, total) => {
                        ui.spinner();
                        ui.label(format!("Generating part {} of {total}\u{2026}", (done + 1).min(*total)));
                        if ui.small_button("Stop").clicked() {
                            act = Some(Act::Cancel);
                        }
                    }
                    GenState::Current(p) => {
                        ui.colored_label(Color32::from_rgb(40, 160, 80), "\u{2714} Audio up to date");
                        if ui.button(play_label).clicked() {
                            act = Some(Act::Play(p.clone()));
                        }
                        if ui.button("Show in Finder").clicked() {
                            act = Some(Act::Reveal(p.clone()));
                        }
                        if ui.small_button("Regenerate").on_hover_text(gen_hover).clicked() {
                            act = Some(Act::Generate);
                        }
                    }
                    GenState::Stale(p, e) => {
                        ui.colored_label(warn, "Out of date: the text, voices or settings changed since.");
                        if ui.button("Regenerate").on_hover_text(gen_hover).clicked() {
                            act = Some(Act::Generate);
                        }
                        if ui.button(play_label).on_hover_text("Play the old audio").clicked() {
                            act = Some(Act::Play(p.clone()));
                        }
                        err(ui, e);
                    }
                }
            });
        }
        ui.add_space(8.0);
        ui.heading("Spoken text");
        for (label, value, hint) in [
            ("Spoken title", &mut speech.title, sec.title.as_str()),
            ("Lead-in", &mut speech.before, "Before the title"),
            ("Lead-out", &mut speech.after, "After the last line"),
        ] {
            ui.label(label);
            ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(f32::INFINITY));
        }
        ui.weak("The narrator reads these fields as written.");
        if let Some(n) = self
            .book
            .find_mut(sel)
            .filter(|n| n.audio_section != speech)
        {
            n.audio_section = speech;
            self.dirty = true;
        }
        match act {
            Some(Act::Generate) => self.request_generate(vec![sel]),
            Some(Act::Play(p)) => self.toggle_section_audio(sel, &p),
            Some(Act::Reveal(p)) => Self::reveal(&p),
            Some(Act::Cancel) => self.cancel_generation(),
            None => {}
        }

    }

    fn audio_ui(&mut self, ui: &mut egui::Ui) {
        use audio::{Confidence, Line};
        self.refresh_audio_cache();
        let (stats, flagged) = match &self.audio_cache {
            Some((_, s, f)) => (s.clone(), f.clone()),
            None => return,
        };

        // Review counter and navigation.
        let mut step: Option<isize> = None;
        ui.horizontal(|ui| {
            if flagged.is_empty() {
                ui.label(format!("All {} dialogue lines have a speaker.", stats.dialogue));
            } else {
                let pos = match self.audio_flag {
                    Some(i) if i < flagged.len() => format!("{} of ", i + 1),
                    _ => String::new(),
                };
                let n = flagged.len();
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("{pos}{n} paragraph{} to review", if n == 1 { "" } else { "s" }),
                );
                if ui.button("\u{25C0} Previous").clicked() {
                    step = Some(-1);
                }
                if ui.button("Next \u{25B6}").clicked() {
                    step = Some(1);
                }
            }
        });
        if let Some(d) = step {
            let n = flagged.len() as isize;
            let i = match self.audio_flag {
                Some(i) if (i as isize) < n => (i as isize + d).rem_euclid(n),
                _ if d > 0 => 0,
                _ => n - 1,
            } as usize;
            let (id, para) = flagged[i].clone();
            self.audio_flag = Some(i);
            self.selected = Some(id);
            self.audio_focus = Some(para);
            self.audio_scroll = true;
        }

        ui.separator();

        // Script of the selected section.
        let Some(sel) = self.selected else {
            ui.centered_and_justified(|ui| ui.weak("Select a section in the outline to review its audio script."));
            return;
        };
        let Some(sec) = audio::section(&self.book, sel) else { return };
        let names: Vec<(NodeId, String)> = self.book.characters.iter().map(|c| (c.id, c.name.clone())).collect();
        let name_of = |id: Option<NodeId>| {
            id.and_then(|id| names.iter().find(|(c, _)| *c == id)).map_or("Narrator".to_string(), |(_, n)| n.clone())
        };
        let warn = ui.visuals().warn_fg_color;
        let weak = ui.visuals().weak_text_color();
        let focus_fill = ui.visuals().selection.bg_fill.gamma_multiply(0.35);
        let flag_fill = warn.gamma_multiply(0.12);
        let focus = self.audio_focus.clone();
        let mut scroll = std::mem::take(&mut self.audio_scroll);
        let mut set: Option<(String, Option<Speaker>)> = None;
        enum EditAct {
            /// Open the editor for a paragraph with this draft.
            Start(String, String),
            Save(String, String),
            Cancel,
            /// Replace (or with `None`, remove) a paragraph's audio version.
            Set(String, Option<String>),
            DiscardOrphan(String),
        }
        let mut edit_act: Option<EditAct> = None;
        let mut editing = self.audio_edit.take();
        let accent = ui.visuals().hyperlink_color;

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(860.0));
            Self::story_heading(ui, &sec.title);
            let mode = if self.book.audio.mode == VoiceMode::Cast { "Full cast" } else { "One narrator" };
            let id = self.book.audio.narrator_voice_id.trim();
            let narrator = self.voices.iter().find(|voice| voice.voice_id == id)
                .map_or(if id.is_empty() { "not set" } else { id }, |voice| voice.name.as_str());
            ui.weak(format!("{mode} · narrator: {narrator}"));
            ui.add_space(6.0);
            if sec.lines.is_empty() {
                ui.weak("This section has no text yet.");
            }
            let mut i = 0;
            while i < sec.lines.len() {
                let Some(paragraph) = sec.lines[i].paragraph() else {
                    if let Line::Heading(t) = &sec.lines[i] {
                        ui.label(egui::RichText::new(t).italics().color(weak));
                    }
                    i += 1;
                    continue;
                };
                let start = i;
                while i < sec.lines.len() && sec.lines[i].paragraph() == Some(paragraph) {
                    i += 1;
                }
                let group = &sec.lines[start..i];
                let dialogue = group.iter().find_map(|l| match l {
                    Line::Dialogue { speaker, confidence, .. } => Some((*speaker, *confidence)),
                    _ => None,
                });
                let edit = sec.edits.get(paragraph);
                let stale = matches!(edit, Some(audio::EditState::Stale { .. }));
                let editing_here =
                    editing.as_ref().is_some_and(|(id, key, _)| *id == sel && key == paragraph);
                let focused = focus.as_deref() == Some(paragraph);
                let fill = if focused {
                    focus_fill
                } else if stale || dialogue.is_some_and(|(_, c)| c.flagged()) {
                    flag_fill
                } else {
                    ui.visuals().extreme_bg_color
                };
                let resp = egui::Frame::new()
                    .fill(fill)
                    .corner_radius(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some((speaker, confidence)) = dialogue {
                            ui.horizontal(|ui| {
                                let manual = confidence == Confidence::Manual;
                                let mut shown = name_of(speaker);
                                if confidence == Confidence::Guessed {
                                    shown.push_str(" (?)");
                                }
                                egui::ComboBox::from_id_salt(("audio_speaker", sel, paragraph))
                                    .selected_text(shown)
                                    .width(180.0)
                                    .show_ui(ui, |ui| {
                                        if ui.selectable_label(!manual, "Automatic").clicked() {
                                            set = Some((paragraph.to_string(), None));
                                        }
                                        if ui.selectable_label(manual && speaker.is_none(), "Narrator").clicked() {
                                            set = Some((paragraph.to_string(), Some(Speaker::Narrator)));
                                        }
                                        ui.separator();
                                        for (id, name) in &names {
                                            let on = manual && speaker == Some(*id);
                                            if ui.selectable_label(on, name).clicked() {
                                                set = Some((paragraph.to_string(), Some(Speaker::Character(*id))));
                                            }
                                        }
                                    });
                                if confidence.flagged() {
                                    // One click accepts the guess (or the narrator, when
                                    // no speaker was found) without opening the list.
                                    let keep = match speaker {
                                        Some(id) => Speaker::Character(id),
                                        None => Speaker::Narrator,
                                    };
                                    if ui
                                        .button(format!("\u{2714} Confirm {}", name_of(speaker)))
                                        .on_hover_text("Keep this speaker and clear the flag")
                                        .clicked()
                                    {
                                        set = Some((paragraph.to_string(), Some(keep)));
                                    }
                                }
                                let (badge, color) = match confidence {
                                    Confidence::Named => ("found in text", weak),
                                    Confidence::Guessed => ("guessed from the conversation", warn),
                                    Confidence::Unknown => ("no speaker found", warn),
                                    Confidence::Manual => ("set by you", weak),
                                };
                                ui.label(egui::RichText::new(badge).small().color(color));
                            });
                        }
                        if let Some((_, _, draft)) = editing.as_mut().filter(|_| editing_here) {
                                ui.label(egui::RichText::new("Audio version").small().strong());
                                ui.add(
                                    egui::TextEdit::multiline(draft)
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(3)
                                        .hint_text(
                                            "How this paragraph should be performed: audio tags like [whispers], \
                                             \"quotes\" or CAPS for emphasis, extra punctuation for beats.",
                                        ),
                                );
                                ui.horizontal(|ui| {
                                    if ui.button("Save").clicked() {
                                        edit_act = Some(EditAct::Save(paragraph.to_string(), draft.clone()));
                                    }
                                    if ui.button("Cancel").clicked() {
                                        edit_act = Some(EditAct::Cancel);
                                    }
                                    if edit.is_some()
                                        && ui.button("Remove").on_hover_text("Use the printed text again").clicked()
                                    {
                                        edit_act = Some(EditAct::Set(paragraph.to_string(), None));
                                    }
                                    ui.weak("Only the audiobook uses this; the printed book is unchanged.");
                                });
                                ui.add_space(4.0);
                        }
                        match edit {
                            Some(audio::EditState::Active { spoken, aligned }) if !editing_here => {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new("audio version").small().color(accent));
                                    if !aligned {
                                        ui.label(
                                            egui::RichText::new(
                                                "dialogue doesn't line up with the printed paragraph, \
                                                 so the narrator reads all of it",
                                            )
                                            .small()
                                            .color(warn),
                                        );
                                    }
                                    if ui.small_button("Edit").clicked() {
                                        edit_act = Some(EditAct::Start(paragraph.to_string(), spoken.clone()));
                                    }
                                    if ui.small_button("Remove").on_hover_text("Use the printed text again").clicked() {
                                        edit_act = Some(EditAct::Set(paragraph.to_string(), None));
                                    }
                                })
                                .response
                                .on_hover_text(format!("Printed: {}", audio::plain(paragraph)));
                            }
                            Some(audio::EditState::Stale { spoken, was }) if !editing_here => {
                                ui.colored_label(
                                    warn,
                                    "This paragraph changed after its audio version was written. \
                                     The printed text is used until you decide.",
                                );
                                ui.label(egui::RichText::new(format!("Was: {}", audio::plain(was))).small().color(weak));
                                ui.label(egui::RichText::new(format!("Audio version: {spoken}")).small());
                                ui.horizontal(|ui| {
                                    if ui
                                        .button("Keep audio version")
                                        .on_hover_text("Use it for the paragraph as it reads now")
                                        .clicked()
                                    {
                                        edit_act = Some(EditAct::Set(paragraph.to_string(), Some(spoken.clone())));
                                    }
                                    if ui.button("Edit").clicked() {
                                        edit_act = Some(EditAct::Start(paragraph.to_string(), spoken.clone()));
                                    }
                                    if ui.button("Discard").clicked() {
                                        edit_act = Some(EditAct::Set(paragraph.to_string(), None));
                                    }
                                });
                                ui.add_space(2.0);
                            }
                            _ => {}
                        }
                        for line in group {
                            match line {
                                Line::Narration { text, .. } => {
                                    ui.label(egui::RichText::new(text).color(weak));
                                }
                                Line::Dialogue { text, .. } => {
                                    ui.label(text);
                                }
                                Line::Heading(_) => {}
                            }
                        }
                        if edit.is_none() && !editing_here && ui.small_button("Edit for audio").clicked() {
                            edit_act = Some(EditAct::Start(paragraph.to_string(), audio::plain(paragraph)));
                        }
                    })
                    .response;
                if focused && scroll {
                    resp.scroll_to_me(Some(Align::Center));
                    scroll = false;
                }
            }
            if !sec.orphans.is_empty() {
                ui.add_space(10.0);
                ui.separator();
                ui.label(egui::RichText::new("Audio versions of deleted paragraphs").strong());
                ui.weak("Their paragraphs are gone and nothing similar was found, so they aren't used.");
                for o in &sec.orphans {
                    egui::Frame::new().fill(flag_fill).corner_radius(4.0).inner_margin(6.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(egui::RichText::new(format!("Was: {}", audio::plain(&o.printed))).small().color(weak));
                        ui.label(egui::RichText::new(&o.spoken).small());
                        if ui.small_button("Discard").clicked() {
                            edit_act = Some(EditAct::DiscardOrphan(o.printed.clone()));
                        }
                    });
                }
            }
        });

        self.audio_edit = editing;
        match edit_act {
            Some(EditAct::Start(key, draft)) => {
                self.audio_edit = Some((sel, key.clone(), draft));
                self.audio_focus = Some(key);
            }
            Some(EditAct::Save(key, draft)) => {
                self.set_audio_edit(sel, &key, Some(draft));
                self.audio_edit = None;
            }
            Some(EditAct::Cancel) => self.audio_edit = None,
            Some(EditAct::Set(key, spoken)) => {
                self.set_audio_edit(sel, &key, spoken);
                self.audio_edit = None;
            }
            Some(EditAct::DiscardOrphan(printed)) => {
                if let Some(n) = self.book.find_mut(sel) {
                    n.audio_edits.retain(|e| e.printed != printed);
                    self.dirty = true;
                }
            }
            None => {}
        }

        if let Some((para, sp)) = set {
            // Keep Next/Previous in place when a flagged paragraph is fixed.
            if let (Some(k), Some(i)) = (flagged.iter().position(|(id, p)| *id == sel && *p == para), self.audio_flag)
                && k <= i {
                    self.audio_flag = Some(i.wrapping_sub(1));
                }
            if let Some(n) = self.book.find_mut(sel) {
                match sp {
                    Some(s) => {
                        n.audio_speakers.insert(para.clone(), s);
                    }
                    None => {
                        n.audio_speakers.remove(&para);
                    }
                }
                self.dirty = true;
            }
            self.audio_focus = Some(para);
        }

    }
}


#[cfg(test)]
mod workspace_tests {
    use super::*;

    #[test]
    fn review_generation_controls_quote_costs_without_sending_requests() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        let (book, ids) = crate::shots::sample_book();
        app.book = book;
        let path = std::env::temp_dir().join(format!("wordmill-audio-review-{}.novel", std::process::id()));
        app.path = Some(path.clone());
        app.selected = Some(ids.mills);
        app.audio_service_on = true;
        app.api_key = "fake-key".into();
        app.go_audio(AudioPage::Review);
        let frame = |app: &mut App, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 820.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.audio_workspace(ui));
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap()
        };
        let _ = frame(&mut app, vec![]);
        let click = |app: &mut App, label| {
            let widgets = frame(app, vec![]);
            let bounds = widgets.nodes.iter().find_map(|(_, node)| {
                (node.label() == Some(label)).then(|| node.bounds()).flatten()
            }).expect(label);
            let pos = egui::pos2(((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
            let event = |pressed| egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            };
            let _ = frame(app, vec![egui::Event::PointerMoved(pos), event(true)]);
            let _ = frame(app, vec![event(false)]);
        };
        click(&mut app, "Generate audio");
        let one = app.gen_confirm.take().expect("section cost confirmation");
        assert_eq!(one.sections, [ids.mills]);
        assert!(one.chars > 0);
        click(&mut app, "Generate all…");
        let all = app.gen_confirm.take().expect("whole-book cost confirmation");
        assert!(all.sections.len() > 1 && all.sections.contains(&ids.mills));
        assert!(all.chars > one.chars);
        assert!(app.gen_active.is_none() && app.gen_queue.is_empty());

        crate::model::write_book_file(&path, &app.book).unwrap();
        let (reopened, _) = crate::model::read_book_file(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(reopened.audio, app.book.audio);
        let before = app.book.find(ids.mills).unwrap();
        let after = reopened.find(ids.mills).unwrap();
        assert_eq!(after.audio_section, before.audio_section);
        assert_eq!(after.audio_edits, before.audio_edits);
    }
}
