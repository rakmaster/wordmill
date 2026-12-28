use super::App;
use crate::cloud_style as style;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
#[derive(serde::Deserialize)]
struct Entry {
    title: String,
    backup_series: Option<String>,
    recording_id: Option<String>,
}
struct Managed {
    path: PathBuf,
    title: String,
    backed: bool,
    recorded: bool,
}
fn inspect(path: PathBuf, id: &str) -> Option<Managed> {
    let file = std::fs::File::open(&path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let entry: Entry = serde_json::from_reader(std::io::BufReader::new(file)).ok()?;
    let backed = entry
        .backup_series
        .is_some_and(|v| crate::backups::managed(id, &path, &v));
    let recorded = entry
        .recording_id
        .is_some_and(|v| crate::provenance::managed(id, &path, &v));
    (backed || recorded).then_some(Managed {
        path,
        title: entry.title,
        backed,
        recorded,
    })
}
fn directory(id: &str) -> Option<PathBuf> {
    Some(crate::recents::config_dir()?.join("managed-books").join(id))
}
fn index_path(dir: &Path, path: &Path) -> PathBuf {
    let hash = ring::digest::digest(&ring::digest::SHA256, path.as_os_str().as_encoded_bytes());
    dir.join(
        hash.as_ref()
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect::<String>(),
    )
}
fn remember(id: &str, path: &Path, active: bool) {
    let Some(dir) = directory(id) else { return };
    let key = index_path(&dir, path);
    if active {
        if !key.exists()
            && let Ok(data) = serde_json::to_vec(path)
        {
            let _ = crate::backups::store(&key, &data);
        }
    } else {
        let _ = std::fs::remove_file(key);
    }
}

use crate::settings::Topic;
use eframe::egui;
#[derive(Default)]
pub(super) struct CloudUi {
    revision: Option<(Box<crate::model::Book>, PathBuf)>,
    waiting: bool,
    setup: Option<(String, PathBuf)>,
    prompt: Option<String>,
    catalog: Option<String>,
    scan: Option<mpsc::Receiver<Managed>>,
    books: Vec<Managed>,
    backup: bool,
    record: bool,
    book: bool,
    stop: bool,
    restore: bool,
    notice: String,
}
fn scope(cloud: &crate::cloud::Cloud) -> Option<String> {
    cloud
        .recording_scope()
        .or_else(|| cloud.backup_owner().map(|(a, w)| crate::vault::scope(a, w)))
}
fn manuscript_row(
    ui: &mut egui::Ui,
    title: &str,
    path: Option<&Path>,
    record: bool,
    backup: bool,
) -> bool {
    let mut open = false;
    ui.horizontal_wrapped(|ui| {
        let w = ui.available_width();
        style::cell(ui, w * 0.34, |ui| {
            let label = ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate());
            if let Some(path) = path {
                label.on_hover_text(path.display().to_string());
            }
        });
        style::cell(ui, 135., |ui| {
            style::status(ui, record, if record { "Recording" } else { "Off" })
        });
        style::cell(ui, 130., |ui| {
            style::status(ui, backup, if backup { "On" } else { "Off" })
        });
        open = style::link(ui, "Manage ›").clicked();
    });
    open
}
impl CloudUi {
    pub(super) fn in_book(&self) -> bool {
        self.book
    }
    pub(super) fn manage(&mut self) {
        self.book = true;
    }
    pub(super) fn reset_page(&mut self) {
        self.catalog = None;
        self.scan = None;
        self.books.clear();
        self.restore = false;
        self.book = false;
        self.stop = false;
    }
    pub(super) fn prompt(&mut self, c: &crate::cloud::Cloud) {
        self.waiting = c.checking();
        self.prompt = scope(c);
        self.backup = false;
        self.record = false;
    }
}
fn replace_revision(
    path: &Path,
    current: &crate::model::Book,
    next: &mut crate::model::Book,
) -> Result<(), String> {
    if next.format_version > crate::model::FORMAT_VERSION
        || current.format_version > crate::model::FORMAT_VERSION
    {
        return Err("Update Wordmill before restoring.".into());
    }
    let dir = crate::versions::dir_for(path).ok_or("No local History folder")?;
    crate::versions::save_named(&dir, current, "Before restoring backup")?;
    next.format_version = crate::model::FORMAT_VERSION;
    next.recording_id = current.recording_id.clone();
    next.backup_series = current.backup_series.clone();
    crate::model::write_book_file(path, next)
}
impl App {
    pub(super) fn remember_manuscript(&self) {
        if let (Some(path), Some(id)) = (self.path.as_deref(), scope(&self.cloud)) {
            let tracked = self
                .book
                .backup_series
                .as_ref()
                .is_some_and(|v| crate::backups::managed(&id, path, v))
                || self
                    .book
                    .recording_id
                    .as_ref()
                    .is_some_and(|v| crate::provenance::managed(&id, path, v));
            remember(&id, path, tracked);
        }
    }
    fn managed_books(&mut self, ui: &mut egui::Ui, id: String) {
        if self.cloud_ui.catalog.as_ref() != Some(&id) {
            self.cloud_ui.catalog = Some(id.clone());
            self.cloud_ui.books.clear();
            let (tx, rx) = mpsc::channel();
            self.cloud_ui.scan = Some(rx);
            let mut paths = self.recents.clone();
            let current = self.path.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                if let Some(dir) = directory(&id)
                    && let Ok(entries) = std::fs::read_dir(&dir)
                {
                    for item in entries.flatten() {
                        if let Ok(bytes) = std::fs::read(item.path())
                            && let Ok(path) = serde_json::from_slice::<PathBuf>(&bytes)
                            && path.is_absolute()
                            && index_path(&dir, &path) == item.path()
                            && !paths.contains(&path)
                        {
                            paths.push(path);
                        }
                    }
                }
                for path in paths {
                    if current.as_ref() == Some(&path) {
                        continue;
                    }
                    if let Some(row) = inspect(path, &id) {
                        remember(&id, &row.path, true);
                        if tx.send(row).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                }
            });
        }
        if let Some(rx) = &self.cloud_ui.scan {
            self.cloud_ui.books.extend(rx.try_iter());
        }
        let mut open = None;
        for row in &self.cloud_ui.books {
            ui.push_id(&row.path, |ui| {
                ui.separator();
                if manuscript_row(ui, &row.title, Some(&row.path), row.recorded, row.backed) {
                    open = Some(row.path.clone());
                }
            });
        }
        if let Some(path) = open {
            self.settings_open = false;
            self.request(ui.ctx(), super::Pending::Manage(path));
        }
    }

    pub(super) fn cloud_restore_menu(&mut self) {
        self.open_settings(Topic::Cloud);
        self.cloud_ui.reset_page();
        self.cloud_ui.restore = true;
    }
    pub(super) fn local_backup_menu(&mut self, save: bool) {
        self.open_settings(Topic::Security);
        self.vault.request(save);
    }
    pub(super) fn review_restore(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            self.cloud_ui.revision = None;
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        if let Some((book, target)) = self.backups.revision.take()
            && path == target
        {
            self.cloud_ui.revision = Some((book, target));
        }
        if let Some(rx) = &self.vault.revision
            && let Ok(book) = rx.try_recv()
        {
            self.cloud_ui.revision = Some((book, path.clone()));
        }
        let Some((book, target)) = &self.cloud_ui.revision else {
            return;
        };
        if target != &path {
            self.cloud_ui.revision = None;
            return;
        }
        let mut replace = false;
        let mut cancel = false;
        let modal=egui::Modal::new(egui::Id::unique("replace_book")).show(ctx,|ui|{
            ui.set_width(420.);
            ui.heading("Replace the open manuscript?");
            ui.label(format!("Replace “{}” with “{}” ({} words)?",self.book.title,book.title,book.total_word_count()));
            ui.label(path.display().to_string());
            ui.label("Wordmill will keep your current draft in local History first. This book keeps its tracking settings. To recover the backup’s separate writing history, restore a new copy instead.");
            ui.horizontal(|ui|{
                cancel=ui.button("Cancel").clicked();
                replace=ui.button("Replace manuscript").clicked();
            });
        });
        if replace {
            let (mut next, _) = self.cloud_ui.revision.take().unwrap();
            if let Err(e) = replace_revision(&path, &self.book, &mut next) {
                self.settings_open = false;
                self.message = format!("Restore failed: {e}");
                return;
            }
            let mut recorder = std::mem::take(&mut self.recorder);
            recorder.restored(&next);
            recorder.saved(&next);
            self.load_book(*next, Some(path));
            self.recorder = recorder;
            self.backups.saved();
            self.settings_open = false;
            self.message = "Restored. Your previous draft is in History.".into();
        } else if cancel || modal.should_close() {
            self.cloud_ui.revision = None;
        }
    }
    pub(super) fn enrollment_dialog(&mut self, ctx: &egui::Context) {
        if self.cloud_ui.waiting && !self.cloud.checking() {
            self.cloud_ui.prompt(&self.cloud);
        }
        if let Some(id) = self.vault.completed.take()
            && let Some((target, path)) = self.cloud_ui.setup.take()
            && id == target
            && self.path.as_ref() == Some(&path)
            && let Some(a) = self
                .cloud
                .backup_session()
                .filter(|a| a.write && a.scope == id)
        {
            match self.backups.enable(&a, &path, &mut self.book) {
                Ok(()) => {
                    self.dirty = true;
                    self.cloud_ui.notice = if self.save(false) {
                        "Key verified. Remote backups enabled."
                    } else {
                        "Save failed. Save again to start backups."
                    }
                    .into();
                    self.cloud_ui.manage();
                    self.open_settings(Topic::Cloud);
                }
                Err(e) => self.cloud_ui.notice = e.into(),
            }
        }
        if !self.settings_open || self.settings_topic != Topic::Security || !self.vault.setting_up()
        {
            self.cloud_ui.setup = None;
        }
        let Some(id) = self.cloud_ui.prompt.clone() else {
            return;
        };
        if scope(&self.cloud).as_ref() != Some(&id) {
            self.cloud_ui.prompt = None;
            return;
        }
        let mut apply = false;
        let mut skip = false;
        let response=egui::Modal::new(egui::Id::unique("cloud_enrollment")).frame(egui::Frame::window(&ctx.global_style()).inner_margin(26.).corner_radius(16.)).show(ctx,|ui|{
            ui.set_width(540_f32.min((ctx.content_rect().width()-70.).max(240.)));
            ui.spacing_mut().item_spacing=egui::vec2(12.,12.);
            ui.add_space(6.);
            ui.label(style::title("Protect your new manuscript"));
            ui.label(format!("Choose what to turn on for “{}”.",self.book.title));
            if self.cloud.recording_scope().is_some(){
                style::card(ui,|ui|{
                    ui.checkbox(&mut self.cloud_ui.record,egui::RichText::new("Record book provenance").size(16.).strong());
                    ui.label(if self.cloud.witness_access().is_some(){
                        "Wordmill records revisions on this device. For independently signed checkpoints, turn on Manuscript Witness separately in book settings."
                    }else{"Record revisions from this point forward. Earlier writing can’t be added later."});
                });
            }
            if self.cloud.backup_owner().is_some(){
                style::card(ui,|ui|{
                    ui.checkbox(&mut self.cloud_ui.backup,egui::RichText::new("Encrypted remote backups").size(16.).strong());
                    ui.label("Keep an extra copy in Cloud. Wordmill encrypts it on this device before uploading. Keep your recovery key somewhere safe.");
                });
            }
            ui.label("Change either choice later in Settings → Wordmill Cloud → Managed manuscripts.");
            ui.separator();
            ui.horizontal_wrapped(|ui|{
                let selected=self.cloud_ui.backup||self.cloud_ui.record;
                if selected{skip=style::link(ui,"Not now").clicked();}
                else{ui.weak("Leave both off to save only on this computer.");}
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    if selected{apply=style::pill(ui,"Apply choices",true).clicked();}
                    else{skip=style::pill(ui,"Not now",true).clicked();}
                });
            });
            ui.add_space(4.);
        });
        if apply {
            if self.path.is_none() && !self.save(false) {
                return;
            }
            self.cloud_ui.prompt = None;
            let Some(path) = self.path.clone() else {
                return;
            };
            let mut notes = vec![];
            if self.cloud_ui.record && self.cloud.recording_scope().as_ref() == Some(&id) {
                match self.recorder.enable(&id, &path, &mut self.book) {
                    Ok(()) => {
                        self.dirty = true;
                        notes.push("Recording started.");
                    }
                    Err(e) => notes.push(e),
                }
            }
            if self.cloud_ui.backup
                && let Some(a) = self
                    .cloud
                    .backup_session()
                    .filter(|a| a.write && a.scope == id)
            {
                if matches!(crate::vault::ready(&id), Ok(false)) {
                    self.cloud_ui.setup = Some((id.clone(), path.clone()));
                } else {
                    match self.backups.enable(&a, &path, &mut self.book) {
                        Ok(()) => {
                            self.dirty = true;
                            notes.push("Remote backups enabled.");
                        }
                        Err(e) => notes.push(e),
                    }
                }
            }
            if self.dirty && !self.save(false) {
                notes.push("Save failed. Save again to keep the new settings.");
            }
            if self.cloud_ui.setup.is_some() {
                self.local_backup_menu(true);
                return;
            }
            self.cloud_ui.notice = notes.join(" ");
            self.cloud_ui.book = true;
            self.open_settings(Topic::Cloud);
        } else if skip || response.should_close() {
            self.cloud_ui.prompt = None;
            self.message =
                "Cloud is off for this book. Add it later in Settings → Wordmill Cloud.".into();
        }
    }
    pub(super) fn cloud_settings(&mut self, ui: &mut egui::Ui) {
        if scope(&self.cloud).is_none() {
            self.cloud_ui.reset_page();
        }
        if !self.cloud_ui.book {
            self.cloud.show(ui);
            ui.separator();
            if scope(&self.cloud).is_some() {
                let mut add = false;
                ui.horizontal_wrapped(|ui| {
                    style::section(ui, "Managed manuscripts");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        add = style::pill(ui, "+ Add manuscript", true).clicked()
                    });
                });
                if self.cloud.witness_access().is_some() {
                    ui.label("Choose Manage to set up Manuscript Witness, review signed checkpoints or change remote backups.");
                } else {
                    ui.label("Manage writing history and remote backups separately for each book.");
                }
                let backed = self.cloud.backup_owner().is_some_and(|(a, w)| {
                    self.backups
                        .enrolled(a, w, self.path.as_deref(), &self.book)
                });
                style::card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let width = ui.available_width();
                        for (name, w) in [
                            ("Manuscript", width * 0.34),
                            ("Provenance", 135.),
                            ("Remote backup", 130.),
                        ] {
                            style::cell(ui, w, |ui| {
                                ui.label(egui::RichText::new(name).size(14.).strong());
                            });
                        }
                    });
                    if !self.launcher {
                        ui.separator();
                        if manuscript_row(
                            ui,
                            &self.book.title,
                            self.path.as_deref(),
                            self.recorder.recording(),
                            backed,
                        ) {
                            self.cloud_ui.manage();
                            self.cloud_ui.notice.clear();
                        }
                    }
                    if let Some(id) = scope(&self.cloud) {
                        self.managed_books(ui, id);
                    }
                });
                if add
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Novel", &["novel"])
                        .pick_file()
                {
                    if self.path.as_ref() == Some(&path) {
                        self.cloud_ui.manage();
                    } else {
                        self.settings_open = false;
                        self.request(ui.ctx(), super::Pending::Manage(path));
                    }
                }
            }
            if self.cloud.subscribed() {
                if style::link(ui, "Local recovery and key settings ›").clicked() {
                    self.open_settings(Topic::Security);
                }
            } else {
                style::section(ui, "Local recovery");
                ui.label(
                    "Use your recovery key to open a protected copy already on this computer.",
                );
                if style::pill(ui, "Restore from a local file…", false).clicked() {
                    self.local_backup_menu(false);
                }
            }
            if self.cloud.backup_session().is_some() {
                egui::CollapsingHeader::new("Restore from Cloud")
                    .open(self.cloud_ui.restore.then_some(true))
                    .show(ui, |ui| {
                        self.backups.show(
                            ui,
                            self.cloud.backup_session(),
                            &mut self.book,
                            self.path.as_deref(),
                            &mut self.dirty,
                            false,
                        );
                    });
            }
            if self.cloud.subscribed() {
                ui.collapsing("How Cloud works",|ui|{
                    ui.label("Use sample manuscripts during the private preview. Wordmill checks your subscription at launch. Signing out disconnects this device. Cancel billing on the Cloud website.");
                    ui.label("Save a recovery key in Security & Recovery before your first remote backup. One rolling copy updates while you work. History → Save version keeps a local milestone and queues a separate encrypted copy. Cloud keeps your last ten versions.");
                    ui.label("Choose recording to document revisions. Enable writing sessions and signed checkpoints separately. Save your work before preparing a publisher package.");
                    ui.label("Use File → Restore to recover a book. After coverage ends, you have 30 days to restore Cloud copies.");
                });
            }
            return;
        }
        if style::link(ui, "‹  Managed manuscripts").clicked() {
            self.cloud_ui.reset_page();
            self.backups.hide();
            return;
        }
        ui.label(style::title(&self.book.title));
        if !self.cloud_ui.notice.is_empty() {
            ui.label(&self.cloud_ui.notice);
        }
        self.recorder.show(
            ui,
            self.cloud.recording_scope(),
            self.cloud.witness_access().is_some(),
            self.path.as_deref(),
            &mut self.book,
            &mut self.dirty,
        );
        if self.cloud.witness_access().is_some_and(|a| a.export)
            && self.recorder.delivery_ui(ui, &self.book, self.dirty)
        {
            self.backups.saved();
        }
        self.backups.show(
            ui,
            self.cloud.backup_session(),
            &mut self.book,
            self.path.as_deref(),
            &mut self.dirty,
            true,
        );

        ui.horizontal_wrapped(|ui| {
            if self.cloud.backup_owner().is_some()
                && style::link(ui, "Security & Recovery ›").clicked()
            {
                self.open_settings(Topic::Security);
            }
        });
        if !self.recorder.recording()
            && !self.cloud.backup_owner().is_some_and(|(a, w)| {
                self.backups
                    .enrolled(a, w, self.path.as_deref(), &self.book)
            })
        {
            self.cloud_ui.stop = false;
            return;
        }
        ui.separator();
        if !self.cloud_ui.stop {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Stop Cloud tracking for this book");
                self.cloud_ui.stop = style::pill(ui, "Stop tracking…", false).clicked();
            });
        } else {
            ui.label("Stop remote backups and provenance recording for this book on this device? Your local book is unchanged. Existing backups follow their retention schedule.");
            if ui.button("Keep tracking").clicked() {
                self.cloud_ui.stop = false;
            }
            if ui.button("Stop tracking").clicked()
                && let Some(path) = self.path.as_deref()
                && let Some(id) = scope(&self.cloud)
            {
                let result = self
                    .backups
                    .stop(&id, path, &mut self.book)
                    .and_then(|_| self.recorder.stop(&id, path, &self.book));
                self.dirty = true;
                self.cloud_ui.stop = false;
                self.cloud_ui.notice = match result {
                    Ok(()) => "Tracking stopped. Save the book to keep your changes.",
                    Err(e) => e,
                }
                .into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Book, read_book_file, write_book_file};
    #[test]
    fn replacement_keeps_tracking_and_preserves_unsaved_draft() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("current.novel");
        let mut current = Book::default();
        current.title = "Original".into();
        current.recording_id = Some("current recording".into());
        current.backup_series = Some("current series".into());
        write_book_file(&file, &current).unwrap();
        current.title = "Unsaved edits".into();
        let mut next = Book::default();
        next.title = "Recovered".into();
        replace_revision(&file, &current, &mut next).unwrap();
        let (read, _) = read_book_file(&file).unwrap();
        assert_eq!(read.title, "Recovered");
        assert_eq!(read.recording_id, current.recording_id);
        assert_eq!(read.backup_series, current.backup_series);
        let history = crate::versions::dir_for(&file).unwrap();
        let entry = &crate::versions::list(&history)[0];
        assert_eq!(
            crate::versions::load(&history, entry).unwrap().title,
            "Unsaved edits"
        );
    }
    #[test]
    fn failed_history_prevents_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("current.novel");
        std::fs::write(crate::versions::dir_for(&file).unwrap(), b"blocked").unwrap();
        let mut book = Book::default();
        book.title = "Do not lose".into();
        write_book_file(&file, &book).unwrap();
        assert!(replace_revision(&file, &book, &mut Book::default()).is_err());
        assert_eq!(read_book_file(&file).unwrap().0.title, "Do not lose");
    }
    #[test]
    fn subscription_changes_the_rendered_settings_and_new_book_prompt() {
        let ctx = egui::Context::default();
        let mut app = App::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            None,
            false,
        );
        let render = |app: &mut App| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                app.cloud_settings(ui);
                app.enrollment_dialog(ui.ctx());
            });
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let free = render(&mut app);
        assert!(free.contains("Get More from Wordmill") && free.contains("Explore Wordmill Cloud"));
        assert!(!free.contains("Managed manuscripts"));
        app.cloud = crate::cloud::Cloud::sample_subscription();
        let active = render(&mut app);
        assert!(active.contains("Managed manuscripts") && active.contains("Registered devices"));
        assert!(!active.contains("Explore Wordmill Cloud"));
        assert!(active.contains("Disconnect ↗"));
        let dir = tempfile::tempdir().unwrap();
        app.path = Some(dir.path().join("book.novel"));
        app.cloud_ui.manage();
        let off = render(&mut app);
        assert!(off.find("Manuscript Witness").unwrap() < off.find("Remote backups").unwrap());
        assert!(!off.contains("Stop tracking…"));
        app.recorder = crate::provenance::Recorder::test_session(&app.book, dir.path());
        let recording = render(&mut app);
        assert!(
            recording
                .find("Automatically request signed checkpoints")
                .unwrap()
                < recording.find("Remote backups").unwrap()
        );
        assert!(!recording.contains("Last signed checkpoint"));
        assert!(recording.contains("Automatic checkpoints off"));
        assert!(recording.contains("Wordmill is recording locally"));
        app.perform(&ctx, super::super::Pending::New);
        assert!(app.cloud_ui.prompt.is_some());
        assert!(!app.cloud_ui.record && !app.cloud_ui.backup);
        render(&mut app);
        let prompt = render(&mut app);
        assert!(
            prompt.contains("Encrypted remote backups")
                && prompt.contains("Record book provenance")
                && prompt.contains("turn on Manuscript Witness separately"),
            "{prompt}"
        );
        app.cloud = Default::default();
        render(&mut app);
        assert!(app.cloud_ui.prompt.is_none());
    }

    #[test]
    fn signed_out_writer_is_never_prompted() {
        let mut ui = CloudUi::default();
        let cloud = crate::cloud::Cloud::default();
        ui.prompt(&cloud);
        assert!(ui.prompt.is_none() && !ui.backup && !ui.record && !ui.waiting);
        assert!(cloud.offer());
    }
}
