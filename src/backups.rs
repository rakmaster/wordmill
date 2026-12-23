//! Private preview. Only encrypted snapshots and opaque identifiers cross this boundary.
use crate::{model::Book, vault};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use eframe::egui;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, &'static str>;
const STORAGE: &str = "Could not update the local backup queue. Check folder permissions.";
const NETWORK: &str = "Cloud unavailable. Refresh sign-in or try again later.";
const INVALID: &str = "Could not verify the selected backup.";
const CONFLICT: &str =
    "Cloud history changed. Check the version list before enabling a new backup series.";
const CHUNK: usize = 1048576;
const LIMIT: usize = 64 * CHUNK;
fn hash(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn valid(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
pub struct Access {
    pub token: String,
    pub workspace: String,
    pub scope: String,
    pub write: bool,
}
#[derive(Deserialize, Clone)]
struct Version {
    author_version: bool,
    book: String,
    object_id: String,
    bytes: usize,
    checksum: String,
    committed: String,
    purge: Option<String>,
}
impl Access {
    fn request(&self, mut data: Value) -> Result<Value> {
        data["access"] = json!(self.token);
        data["workspace"] = json!(self.workspace);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(35)))
            .build()
            .into();
        let mut response = agent
            .post("https://cloud.wordmill.app/api/backups")
            .send_json(data)
            .map_err(|_| NETWORK)?;
        let status = response.status().as_u16();
        let value: Value = response
            .body_mut()
            .with_config()
            .limit(1600000)
            .read_json()
            .map_err(|_| NETWORK)?;
        match status {
            200 => Ok(value),
            409 if value["error"] == "quota" => {
                Err("Preview storage is full. Your previous backups are intact.")
            }
            409 => Err(CONFLICT),
            403 => Err("Backup access unavailable. Refresh your subscription and try again."),
            _ => Err(NETWORK),
        }
    }
    fn list(&self) -> Result<Vec<Version>> {
        let mut data = self.request(json!({"op":"list"}))?;
        let list: Vec<Version> =
            serde_json::from_value(data["versions"].take()).map_err(|_| INVALID)?;
        if list
            .iter()
            .any(|v| !valid(&v.book) || !valid(&v.object_id) || v.bytes > LIMIT || v.bytes < 256)
        {
            return Err(INVALID);
        }
        Ok(list)
    }
    fn upload(
        &self,
        book: &str,
        id: &str,
        prior: &Option<String>,
        data: &[u8],
        author: bool,
    ) -> Result<()> {
        if !self.write {
            return Err(NETWORK);
        }
        vault::bound(data, &self.scope, book, id)?;
        if data.len() > LIMIT {
            return Err("Encrypted copy exceeds the preview limit.");
        }
        let op = if author { "version" } else { "begin" };
        let begin=self.request(json!({"op":op,"book":book,"object":id,"previous":prior,"size":data.len(),"checksum":hash(data)}))?;
        if begin["done"] == true {
            return Ok(());
        }
        for (part, chunk) in data.chunks(CHUNK).enumerate() {
            self.request(json!({"op":"put","object":id,"part":part,"data":B64.encode(chunk)}))?;
        }
        if self.request(json!({"op":"commit","object":id}))?["done"] != true {
            return Err(INVALID);
        }
        Ok(())
    }
    fn restore(&self, v: &Version, code: &str, out: &Path) -> Result<bool> {
        vault::cloud_restore(
            &self.download(v)?,
            &self.scope,
            &v.book,
            &v.object_id,
            code,
            out,
        )
    }
    fn download(&self, v: &Version) -> Result<Vec<u8>> {
        let mut buf = Vec::with_capacity(v.bytes);
        for part in 0..v.bytes.div_ceil(CHUNK) {
            let reply = self.request(json!({"op":"get","object":v.object_id,"part":part}))?;
            let block = B64
                .decode(reply["data"].as_str().ok_or(INVALID)?)
                .map_err(|_| INVALID)?;
            if block.len() != CHUNK.min(v.bytes - buf.len()) {
                return Err(INVALID);
            }
            buf.extend(block);
        }
        if hash(&buf) != v.checksum {
            return Err(INVALID);
        }
        Ok(buf)
    }
}

// The book carries a random reference only. Consent is also bound to this local
// path and workspace. Opening a copied or restored book cannot enroll it.
#[derive(Serialize, Deserialize, Default)]
struct State {
    head: Option<String>,
    last: Option<String>,
    pending: Option<(String, String, String)>,
}
pub(crate) fn managed(scope: &str, path: &Path, id: &str) -> bool {
    local(scope, path, id).is_ok_and(|f| f.is_file())
}
fn local(scope: &str, path: &Path, id: &str) -> Result<PathBuf> {
    if !valid(id) {
        return Err(STORAGE);
    }
    let key = hash(path.as_os_str().as_encoded_bytes());
    Ok(crate::recents::config_dir()
        .ok_or(STORAGE)?
        .join("preview-backups")
        .join(format!("{scope}-{key}-{id}")))
}
pub(crate) fn store(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or(STORAGE)?;
    fs::create_dir_all(dir).map_err(|_| STORAGE)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| STORAGE)?;
    temp.write_all(bytes).map_err(|_| STORAGE)?;
    temp.as_file().sync_all().map_err(|_| STORAGE)?;
    temp.persist(path).map_err(|_| STORAGE)?;
    Ok(())
}
fn save_state(path: &Path, state: &State) -> Result<()> {
    store(path, &serde_json::to_vec(state).map_err(|_| STORAGE)?)
}
// Explicit History saves get their own immutable, encrypted retry files.
fn versions(cache: &Path) -> Result<Vec<PathBuf>> {
    let dir = cache.with_extension("versions");
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).map_err(|_| STORAGE)? {
        let path = entry.map_err(|_| STORAGE)?.path();
        if path.extension().is_some_and(|e| e == "wmbak") {
            paths.push(path)
        }
    }
    paths.sort();
    Ok(paths)
}
fn enqueue(cache: &Path, object: &str, bytes: &[u8]) -> Result<()> {
    let files = versions(cache)?;
    let mut total = bytes.len() as u64;
    for file in &files {
        total += fs::metadata(file).map_err(|_| STORAGE)?.len();
    }
    if files.len() >= 10 || total > LIMIT as u64 {
        return Err("Cloud version queue full. This version is saved only in local History.");
    }
    let file = format!(
        "{:020}-{object}-{}.wmbak",
        chrono::Utc::now().timestamp_micros(),
        hash(bytes)
    );
    store(&cache.with_extension("versions").join(file), bytes)
}
fn send_versions(access: &Access, id: &str, cache: &Path) -> Result<()> {
    for path in versions(cache)? {
        let name = path.file_stem().and_then(|s| s.to_str()).ok_or(STORAGE)?;
        let mut fields = name.split('-');
        let obj = fields.nth(1).ok_or(STORAGE)?;
        let expected = fields.next().ok_or(STORAGE)?;
        let bytes = fs::read(&path).map_err(|_| STORAGE)?;
        if expected != hash(&bytes) {
            return Err(INVALID);
        }
        access.upload(id, obj, &None, &bytes, true)?;
        fs::remove_file(path).map_err(|_| STORAGE)?;
    }
    Ok(())
}
fn sync(access: Access, path: PathBuf, id: String, cache: PathBuf) -> Result<Outcome> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(cache.with_extension("lock"))
        .map_err(|_| STORAGE)?;
    lock.try_lock().map_err(|_| STORAGE)?;
    send_versions(&access, &id, &cache)?;
    let mut state: State =
        serde_json::from_slice(&fs::read(&cache).map_err(|_| STORAGE)?).map_err(|_| STORAGE)?;
    let queued = cache.with_extension("pending");
    if let Some((obj, fingerprint, expected)) = state.pending.take() {
        let bytes = fs::read(&queued).map_err(|_| STORAGE)?;
        if hash(&bytes) != expected {
            return Err(INVALID);
        }
        access.upload(&id, &obj, &state.head, &bytes, false)?;
        state.head = Some(obj);
        state.last = Some(fingerprint);
        save_state(&cache, &state)?;
        let _ = fs::remove_file(&queued);
    }
    let mut raw = Zeroizing::new(Vec::new());
    fs::File::open(&path)
        .map_err(|_| STORAGE)?
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| STORAGE)?;
    if raw.len() > LIMIT {
        return Err("Saved book exceeds the 64 MiB preview limit.");
    }
    let (mut book, newer) =
        crate::model::parse_book(std::str::from_utf8(&raw).map_err(|_| INVALID)?)
            .map_err(|_| INVALID)?;
    if newer || book.backup_series.as_deref() != Some(&id) {
        return Err("Save this book before backing it up.");
    }
    let history = crate::provenance::snapshot(&access.scope, &path, &book, None)?;
    let fingerprint = match &history {
        Some(h) => format!("{}.{}", hash(&raw), hash(h.source_head.as_bytes())),
        None => hash(&raw),
    };
    if state.last.as_ref() == Some(&fingerprint) {
        return Ok(Outcome::Saved);
    }
    book.recording_id = None;
    book.backup_series = None;
    book.format_version = crate::model::FORMAT_VERSION;
    let object = vault::new_id()?;
    let bytes = vault::cloud_snapshot(
        &access.scope,
        &id,
        &object,
        &book,
        history.as_ref().map(|h| h.bytes.as_slice()),
    )?;
    store(&queued, &bytes)?;
    state.pending = Some((object.clone(), fingerprint.clone(), hash(&bytes)));
    save_state(&cache, &state)?;
    access.upload(&id, &object, &state.head, &bytes, false)?;
    state.pending = None;
    state.head = Some(object);
    state.last = Some(fingerprint);
    save_state(&cache, &state)?;
    let _ = fs::remove_file(queued);
    Ok(Outcome::Saved)
}

enum Outcome {
    Saved,
    Versions(Vec<Version>),
    Restored(bool),
    Revision(Box<Book>, PathBuf),
}
#[derive(Default)]
pub struct Backups {
    history_requested: bool,
    pub(crate) revision: Option<(Box<Book>, PathBuf)>,
    scope: Option<String>,
    binding: Option<(String, PathBuf)>,
    current: Option<PathBuf>,
    next: Option<Instant>,
    changed: bool,
    pending: Option<Receiver<Result<Outcome>>>,
    status: String,
    versions: Vec<Version>,
    selected: Option<Version>,
    code: Zeroizing<String>,
}
impl Backups {
    fn start(
        &mut self,
        ctx: &egui::Context,
        work: impl FnOnce() -> Result<Outcome> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.status = "Contacting Cloud…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }
    pub fn enrolled(
        &self,
        account: &str,
        workspace: &str,
        path: Option<&Path>,
        book: &Book,
    ) -> bool {
        book.backup_series
            .as_deref()
            .zip(path)
            .is_some_and(|(id, p)| {
                local(&vault::scope(account, workspace), p, id).is_ok_and(|cache| cache.exists())
            })
    }
    pub fn save_version(
        &mut self,
        access: Option<Access>,
        path: Option<&Path>,
        book: &Book,
        recorder: &crate::provenance::Recorder,
    ) -> Result<bool> {
        let (Some(a), Some(path), Some(id)) = (access, path, book.backup_series.as_deref()) else {
            return Ok(false);
        };
        let cache = local(&a.scope, path, id)?;
        if !a.write || !cache.exists() {
            return Ok(false);
        }
        if book.format_version > crate::model::FORMAT_VERSION {
            return Err("Newer book format. Version saved locally only.");
        }
        let history = crate::provenance::snapshot(&a.scope, path, book, Some(recorder))?;
        let mut copy = book.clone();
        copy.recording_id = None;
        copy.backup_series = None;
        copy.format_version = crate::model::FORMAT_VERSION;
        let obj = vault::new_id()?;
        let data = vault::cloud_snapshot(
            &a.scope,
            id,
            &obj,
            &copy,
            history.as_ref().map(|h| h.bytes.as_slice()),
        )?;
        enqueue(&cache, &obj, &data)?;
        self.changed = true;
        self.next = None;
        Ok(true)
    }
    pub fn saved(&mut self) {
        self.changed = true;
    }
    pub fn hide(&mut self) {
        self.history_requested = false;
        self.revision = None;
        self.selected = None;
        self.code = Zeroizing::default();
    }
    pub fn tick(
        &mut self,
        ctx: &egui::Context,
        access: Option<Access>,
        book: &Book,
        path: Option<&Path>,
    ) {
        let scope = access.as_ref().map(|a| a.scope.clone());
        if self.scope != scope {
            self.hide();
            self.versions.clear();
            self.status.clear();
            self.scope = scope;
            self.current = None;
            self.binding = None;
            self.pending = None;
        }
        let Some(a) = access else { return };
        let binding = book.backup_series.as_deref().zip(path);
        if self
            .binding
            .as_ref()
            .map(|(id, p)| (id.as_str(), p.as_path()))
            != binding
        {
            self.binding = binding.map(|(id, p)| (id.to_owned(), p.to_owned()));
            self.current = binding.and_then(|(id, p)| local(&a.scope, p, id).ok());
            self.changed = true;
            self.next = None;
            self.status.clear();
            self.pending = None;
        }
        if let Some(rx) = &self.pending {
            let r = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(NETWORK),
            };
            self.pending = None;
            self.status = match r {
                Ok(Outcome::Versions(v)) => {
                    self.versions = v;
                    if self.versions.is_empty() {
                        "No cloud backups."
                    } else {
                        ""
                    }
                }
                Ok(Outcome::Revision(book,path))=>{self.revision=Some((book,path));"Backup verified."}
                Ok(Outcome::Restored(true)) => "Restored the book and encrypted writing history. Enable recording in this workspace to continue.",
                Ok(Outcome::Restored(false)) => "Verified and restored a new local copy.",
                Ok(Outcome::Saved) => {
                    self.versions.clear();
                    self.history_requested=false;
                    if self.changed {
                        "Backup saved. More changes are pending."
                    } else {
                        "Cloud backup is up to date."
                    }
                }
                Err(e) => {
                    self.changed = true;
                    e
                }
            }
            .into();
        }
        if self.selected.is_some()
            || !self.changed
            || !a.write
            || self.next.is_some_and(|n| n > Instant::now())
        {
            return;
        }
        let (Some(cache), Some(id), Some(path)) = (
            self.current.clone(),
            book.backup_series.clone(),
            path.map(Path::to_owned),
        ) else {
            return;
        };
        self.changed = false;
        if !cache.exists() {
            return;
        }
        self.next = Some(Instant::now() + Duration::from_secs(300));
        self.start(ctx, move || sync(a, path, id, cache))
    }
    pub fn disable(&mut self, book: &mut Book, cache: PathBuf) -> Result<()> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(cache.with_extension("lock"));
        if !lock.as_ref().is_ok_and(|f| f.try_lock().is_ok()) {
            return Err("Wait for the current backup to finish.");
        }
        if fs::remove_file(&cache).is_ok() {
            let _ = fs::remove_file(cache.with_extension("pending"));
            if let Ok(files) = versions(&cache) {
                for file in files {
                    let _ = fs::remove_file(file);
                }
            }
            book.backup_series = None;
            self.current = None;
            self.binding = None;
            self.changed = false;
            self.status = "Stopped. Existing Cloud copies follow the retention policy.".into();
        } else {
            return Err(STORAGE);
        }
        Ok(())
    }
    pub fn stop(&mut self, scope: &str, path: &Path, book: &mut Book) -> Result<()> {
        if let Some(id) = &book.backup_series {
            let cache = local(scope, path, id)?;
            if cache.exists() {
                self.disable(book, cache)?;
            }
        }
        Ok(())
    }
    pub fn enable(&mut self, a: &Access, path: &Path, book: &mut Book) -> Result<()> {
        if !a.write {
            return Err("Check your subscription before turning on backups.");
        }
        if let Some(id) = &book.backup_series
            && local(&a.scope, path, id)?.exists()
        {
            return Ok(());
        }

        if !vault::ready(&a.scope)? {
            return Err("Open Security & Recovery to set up your recovery key first.");
        }
        let id = vault::new_id()?;
        save_state(&local(&a.scope, path, &id)?, &State::default())?;
        self.current = Some(local(&a.scope, path, &id)?);
        self.binding = Some((id.clone(), path.to_owned()));
        book.backup_series = Some(id);
        self.next = None;
        self.changed = false;
        self.status = "Save this book to start backups.".into();
        Ok(())
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        access: Option<Access>,
        book: &mut Book,
        path: Option<&Path>,
        dirty: &mut bool,
        only_book: bool,
    ) {
        let Some(a) = access else { return };
        use crate::cloud_style as style;
        if !self.status.is_empty() {
            ui.label(&self.status);
        }
        if self.pending.is_some() {
            ui.spinner();
            return;
        }
        if self.changed && self.next.is_some() {
            ui.weak("Changes pending. Wordmill retries while this book is open.");
        }
        if only_book {
            if let Some(path) = path {
                if let Some(cache) = book
                    .backup_series
                    .as_deref()
                    .and_then(|id| local(&a.scope, path, id).ok())
                    .filter(|c| c.exists())
                {
                    if style::card(ui, |ui| {
                        let clicked = style::row(
                            ui,
                            "Remote backups",
                            a.write,
                            if a.write {
                                "Saved changes update one encrypted recovery copy."
                            } else {
                                "Paused. Check your subscription."
                            },
                            "Turn off remote backups",
                        );
                        if a.write && style::link(ui, "Back up saved changes now").clicked() {
                            self.next = None;
                            self.changed = true;
                        }
                        clicked
                    }) {
                        match self.disable(book, cache) {
                            Ok(()) => *dirty = true,
                            Err(e) => self.status = e.into(),
                        }
                    }
                } else if a.write {
                    if style::card(ui, |ui| {
                        style::row(
                            ui,
                            "Remote backups",
                            false,
                            "New saves stay local. Earlier Cloud copies follow your retention period.",
                            "Turn on remote backups",
                        )
                    }) {
                        match self.enable(&a, path, book) {
                            Ok(()) => *dirty = true,
                            Err(e) => self.status = e.into(),
                        }
                    }
                }
            } else {
                ui.weak("Save this book locally before enabling automatic backups.");
            }
        }
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            style::section(ui, "Cloud backup history");
            refresh = style::link(
                ui,
                if self.versions.is_empty() {
                    "Load backups ›"
                } else {
                    "Refresh"
                },
            )
            .clicked();
        });
        ui.weak("One rolling copy and up to ten saved versions. Restore for 30 days after coverage ends.");
        // Load once when opening an enrolled book. A failed request must
        // wait for an explicit retry instead of polling on each frame.
        let load = only_book
            && book.backup_series.is_some()
            && !self.history_requested
            && self.versions.is_empty()
            && self.selected.is_none();
        if refresh || load {
            self.hide();
            self.history_requested = true;
            self.start(ui.ctx(), move || a.list().map(Outcome::Versions));
            return;
        }
        if only_book
            && self
                .selected
                .as_ref()
                .is_some_and(|v| Some(&v.book) != book.backup_series.as_ref())
        {
            self.hide();
        }
        if let Some(v) = self.selected.clone() {
            ui.label(format!(
                "Restore {} · {} to a new unencrypted .novel file.",
                &v.book[..8],
                v.committed
            ));
            vault::secret_field(ui, &mut self.code);
            if ui.button("Verify and restore…").clicked()
                && let Some(out) = vault::pick_save("novel", "Restored.novel")
            {
                let code = std::mem::take(&mut self.code);
                self.hide();
                self.start(ui.ctx(), move || {
                    a.restore(&v, &code, &out).map(Outcome::Restored)
                });
                return;
            }
            if let Some(path) = path
                && book.backup_series.as_ref() == Some(&v.book)
                && ui
                    .button("Review before replacing open manuscript…")
                    .clicked()
            {
                let path = path.to_owned();
                let code = std::mem::take(&mut self.code);
                self.hide();
                self.start(ui.ctx(), move || {
                    let revision = vault::cloud_revision(
                        &a.download(&v)?,
                        &a.scope,
                        &v.book,
                        &v.object_id,
                        &code,
                    )?;
                    Ok(Outcome::Revision(revision, path))
                });
                return;
            }
            if ui.button("Cancel restore").clicked() {
                self.hide()
            }
        } else {
            let entries = self
                .versions
                .iter()
                .filter(|v| !only_book || Some(&v.book) == book.backup_series.as_ref());
            if entries.clone().next().is_some() {
                style::card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (label, w) in [("Backup", 160.), ("Saved", 210.), ("Size", 85.)] {
                            style::cell(ui, w, |ui| {
                                ui.strong(label);
                            });
                        }
                    });
                    for v in entries {
                        ui.push_id(&v.object_id, |ui| {
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                style::cell(ui, 160., |ui| {
                                    ui.strong(if v.author_version {
                                        "Saved version"
                                    } else {
                                        "Recovery copy"
                                    });
                                });
                                style::cell(ui, 210., |ui| {
                                    ui.label(style::date(&v.committed));
                                });
                                style::cell(ui, 85., |ui| {
                                    ui.label(format!("{} KiB", v.bytes.div_ceil(1024)));
                                });
                                if style::pill(ui, "Restore…", false).clicked() {
                                    self.selected = Some(v.clone());
                                }
                            });
                            if !only_book {
                                ui.weak(format!("Book {}", &v.book[..8]));
                            }
                            if let Some(deadline) = &v.purge {
                                ui.weak(format!("Restore before {}", style::date(deadline)));
                            }
                        });
                    }
                });
            } else if only_book && !self.versions.is_empty() {
                ui.weak("No copies for this book. Check Restore from Cloud for older copies.");
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn preview_check(access: Access) -> Result<()> {
    let dir = tempfile::tempdir().map_err(|_| STORAGE)?;
    let project = vault::new_id()?;
    let obj = vault::new_id()?;
    let (code, encrypted) = vault::sample_archive(&access.scope, &project, &obj);
    let saved = dir.path().join("synthetic.novel");
    let mut book = Book::default();
    book.backup_series = Some(project.clone());
    crate::model::write_book_file(&saved, &book).map_err(|_| STORAGE)?;
    let cache = dir.path().join("queue");
    let state = State {
        pending: Some((
            obj.clone(),
            hash(&fs::read(&saved).map_err(|_| STORAGE)?),
            hash(&encrypted),
        )),
        ..Default::default()
    };
    store(&cache.with_extension("pending"), &encrypted)?;
    save_state(&cache, &state)?;
    let retry = Access {
        token: access.token.clone(),
        scope: access.scope.clone(),
        workspace: access.workspace.clone(),
        write: access.write,
    };
    sync(retry, saved, project.clone(), cache)?;
    access.upload(&project, &obj, &None, &encrypted, false)?;
    let versions = access.list()?;
    let mut matches = versions.iter().filter(|v| v.book == project);
    let version = matches.next().ok_or(INVALID)?;
    if matches.next().is_some() || version.object_id != obj {
        return Err(INVALID);
    }
    let out = dir.path().join("restore.novel");
    access.restore(version, &code, &out)?;
    if fs::read(out).map_err(|_| STORAGE)? != serde_json::to_vec(&Book::default()).unwrap() {
        return Err(INVALID);
    }
    println!("Synthetic series {} verified", &project[..8]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_copy_is_bound_to_workspace_book_and_object() {
        let a = vault::scope("a", "w");
        let b = vault::new_id().unwrap();
        let id = vault::new_id().unwrap();
        let (code, data) = vault::sample_archive(&a, &b, &id);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.novel");
        for (scope, project, obj) in [
            (&a, &id, &b),
            (&a, &b, &b),
            (&vault::scope("a", "other"), &b, &id),
        ] {
            assert!(vault::cloud_restore(&data, scope, project, obj, &code, &dest).is_err());
            assert!(!dest.exists());
        }
        vault::cloud_restore(&data, &a, &b, &id, &code, &dest).unwrap();
        assert!(
            crate::model::read_book_file(&dest)
                .unwrap()
                .0
                .backup_series
                .is_none()
        );
    }
    #[test]
    fn copied_or_unenrolled_books_do_not_queue() {
        let mut book = Book::default();
        let mut queue = Backups::default();
        let path = Path::new("synthetic.novel");
        let access = || Access {
            scope: vault::scope("test", "workspace"),
            token: String::new(),
            workspace: String::new(),
            write: true,
        };
        assert!(
            !queue
                .save_version(Some(access()), Some(path), &book, &Default::default())
                .unwrap()
        );
        book.backup_series = Some(vault::new_id().unwrap());
        assert!(
            !queue
                .save_version(Some(access()), Some(path), &book, &Default::default())
                .unwrap()
        );
        assert!(
            !queue
                .save_version(None, Some(path), &book, &Default::default())
                .unwrap()
        );
    }
    #[test]
    fn author_queue_is_separate_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("queue");
        store(&cache.with_extension("pending"), b"rolling").unwrap();
        for _ in 0..10 {
            enqueue(&cache, &vault::new_id().unwrap(), b"synthetic").unwrap();
        }
        assert_eq!(versions(&cache).unwrap().len(), 10);
        assert!(enqueue(&cache, &vault::new_id().unwrap(), b"synthetic").is_err());
        assert_eq!(
            fs::read(cache.with_extension("pending")).unwrap(),
            b"rolling"
        );
    }
    #[test]
    fn queue_rejects_replaced_bytes_before_network() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("queue");
        let id = vault::new_id().unwrap();
        let state = State {
            pending: Some((id.clone(), "local".into(), hash(b"expected"))),
            ..Default::default()
        };
        save_state(&cache, &state).unwrap();
        store(&cache.with_extension("pending"), b"not the encrypted file").unwrap();
        let access = Access {
            token: String::new(),
            scope: String::new(),
            workspace: String::new(),
            write: true,
        };
        assert!(matches!(
            sync(access, dir.path().join("test"), id, cache),
            Err(INVALID)
        ));
    }
}
