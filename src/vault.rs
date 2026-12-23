//! Portable encrypted .novel snapshots. No network or telemetry.
use age::{pq::Identity, secrecy::ExposeSecret};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};
use std::{
    io::{Read, Write},
    path::Path,
};
use zeroize::Zeroizing as Z;

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Could not verify this backup. Check the recovery key and file.";
const FAILED: &str = "Could not create the encrypted backup.";
const STORE: &str = "Secure storage unavailable. Unlock the system credential store and retry.";
const IO: &str = "Could not write a new file. Choose an unused name in a writable folder.";
const MAGIC: &[u8] = b"WMBK\x01";
const LIMIT: usize = 64 * 1024 * 1024;
const MAX_ARCHIVE: usize = LIMIT + 1024 * 1024;
const PREFIX: &str = "WM1-";
type Secret = Z<Vec<u8>>;

pub(crate) fn random(n: usize) -> Result<Secret> {
    let mut bytes = Z::new(vec![0; n]);
    SystemRandom::new().fill(&mut bytes).map_err(|_| FAILED)?;
    Ok(bytes)
}
fn aead(key: &[u8]) -> Result<LessSafeKey> {
    Ok(LessSafeKey::new(
        UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| INVALID)?,
    ))
}
pub(crate) fn seal(key: &[u8], aad: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let mut result = random(12)?.to_vec();
    let mut encrypted = Z::new(data.to_vec());
    aead(key)?
        .seal_in_place_append_tag(
            Nonce::try_assume_unique_for_key(&result).map_err(|_| FAILED)?,
            Aad::from(aad),
            &mut *encrypted,
        )
        .map_err(|_| FAILED)?;
    result.extend_from_slice(&encrypted);
    Ok(result)
}
pub(crate) fn open(key: &[u8], aad: &[u8], data: &[u8]) -> Result<Secret> {
    let (nonce, cipher) = data.split_at_checked(12).ok_or(INVALID)?;
    let mut bytes = Z::new(cipher.to_vec());
    let len = aead(key)?
        .open_in_place(
            Nonce::try_assume_unique_for_key(nonce).map_err(|_| INVALID)?,
            Aad::from(aad),
            &mut bytes,
        )
        .map_err(|_| INVALID)?
        .len();
    bytes.truncate(len);
    Ok(bytes)
}
fn recovery(text: &str) -> Result<Secret> {
    let bytes = Z::new(
        B64.decode(text.trim().strip_prefix(PREFIX).ok_or(INVALID)?)
            .map_err(|_| INVALID)?,
    );
    if bytes.len() != 32 {
        return Err(INVALID);
    }
    Ok(bytes)
}
pub(crate) fn scope(account: &str, workspace: &str) -> String {
    B64.encode(digest(
        &SHA256,
        format!("wordmill.backup.v1/{account}/{workspace}").as_bytes(),
    ))
}

// Scope digest and key epoch remain opaque. Only the wrapped master travels with a file.
struct Vault {
    master: Secret,
    header: Vec<u8>,
}
const CONTEXT: usize = 5 + 32 + 16;
const HEADER: usize = CONTEXT + 60;
impl Vault {
    fn create(scope: &str, code: &str) -> Result<Self> {
        let mut header = MAGIC.to_vec();
        header.extend(B64.decode(scope).map_err(|_| FAILED)?);
        header.extend_from_slice(&random(16)?);
        let master = random(32)?;
        header.extend(seal(&recovery(code)?, &header, &master)?);
        Ok(Self { master, header })
    }
    fn entry(scope: &str) -> Result<keyring::Entry> {
        keyring::Entry::new("app.wordmill.backup.v1", scope).map_err(|_| STORE)
    }
    fn load(scope: &str) -> Result<Option<Self>> {
        Self::read_entry(scope, &Self::entry(scope)?)
    }
    fn read_entry(scope: &str, entry: &keyring::Entry) -> Result<Option<Self>> {
        let raw = match entry.get_secret() {
            Ok(b) => Z::new(b),
            Err(keyring::Error::NoEntry) => return Ok(None),
            Err(_) => return Err(STORE),
        };
        if raw.len() != HEADER + 64
            || digest(&SHA256, &raw[..HEADER + 32]).as_ref() != &raw[HEADER + 32..]
            || !raw.starts_with(MAGIC)
            || B64.encode(&raw[5..37]) != scope
        {
            return Err(STORE);
        }
        Ok(Some(Self {
            master: Z::new(raw[HEADER..HEADER + 32].to_vec()),
            header: raw[..HEADER].to_vec(),
        }))
    }
    fn verifies(&self, code: &str) -> bool {
        recovery(code)
            .and_then(|key| open(&key, &self.header[..CONTEXT], &self.header[CONTEXT..]))
            .is_ok_and(|v| v.as_slice() == self.master.as_slice())
    }
    fn save(&self, scope: &str, previous: Option<&[u8]>) -> Result<()> {
        // Avoid replacing another setup completed while the confirmation page was open.
        let dir = crate::recents::config_dir().ok_or(STORE)?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(dir.join("backup-setup.lock"))
            .map_err(|_| STORE)?;
        lock.try_lock()
            .map_err(|_| "Another Wordmill window is setting up backups.")?;
        self.store_if_current(scope, &Self::entry(scope)?, previous)
    }
    #[cfg(test)]
    fn write_entry(&self, scope: &str, entry: &keyring::Entry) -> Result<()> {
        self.store_if_current(scope, entry, None)
    }
    fn store_if_current(
        &self,
        scope: &str,
        entry: &keyring::Entry,
        previous: Option<&[u8]>,
    ) -> Result<()> {
        if Self::read_entry(scope, entry)?
            .as_ref()
            .map(|old| old.header.as_slice())
            != previous
        {
            return Err("This workspace already has a backup key. Try again.");
        }
        let mut raw = Z::new(Vec::with_capacity(HEADER + 32 + 32));
        raw.extend_from_slice(&self.header);
        raw.extend_from_slice(&self.master);
        // Detect accidental damage to the local record before writing an unrecoverable copy.
        let checksum = digest(&SHA256, &raw);
        raw.extend_from_slice(checksum.as_ref());
        entry.set_secret(&raw).map_err(|_| STORE)?;
        let saved = Self::read_entry(scope, entry)?.ok_or(STORE)?;
        if saved.header != self.header || saved.master != self.master {
            return Err(STORE);
        }
        Ok(())
    }
    fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>> {
        self.encrypt_bound(plain, &random(32)?)
    }
    fn encrypt_bound(&self, plain: &[u8], ids: &[u8]) -> Result<Vec<u8>> {
        if ids.len() != 32 {
            return Err(FAILED);
        }
        if plain.len() > LIMIT {
            return Err("This preview supports manuscripts up to 64 MiB.");
        }
        let mut archive = self.header.clone();
        archive.extend_from_slice(ids);
        let project = random(32)?;
        archive.extend(seal(&self.master, &archive, &project)?);
        let identity = Identity::generate();
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(plain).map_err(|_| FAILED)?;
        let compressed = Z::new(encoder.finish().map_err(|_| FAILED)?);
        let payload = age::encrypt(&identity.to_public(), &compressed).map_err(|_| FAILED)?;
        let mut manifest = Z::new(digest(&SHA256, &payload).as_ref().to_vec());
        manifest.extend_from_slice(&(plain.len() as u64).to_be_bytes());
        manifest.extend_from_slice(identity.to_string().expose_secret().as_bytes());
        let sealed = seal(&project, &archive, &manifest)?;
        archive.extend_from_slice(&(sealed.len() as u32).to_be_bytes());
        archive.extend(sealed);
        archive.extend(payload);
        if archive.len() > MAX_ARCHIVE {
            return Err(FAILED);
        }
        Ok(archive)
    }
}
fn decrypt(archive: &[u8], code: &str) -> Result<Secret> {
    const OBJECT: usize = HEADER + 32;
    const END: usize = OBJECT + 60;
    if !archive.starts_with(MAGIC) || archive.len() < END + 4 || archive.len() > MAX_ARCHIVE {
        return Err(INVALID);
    }
    let master = open(
        &recovery(code)?,
        &archive[..CONTEXT],
        &archive[CONTEXT..HEADER],
    )?;
    let project = open(&master, &archive[..OBJECT], &archive[OBJECT..END])?;
    let n = u32::from_be_bytes(archive[END..END + 4].try_into().map_err(|_| INVALID)?) as usize;
    if n > 16384 {
        return Err(INVALID);
    }
    let (sealed, payload) = archive[END + 4..].split_at_checked(n).ok_or(INVALID)?;
    let manifest = open(&project, &archive[..END], sealed)?;
    if manifest.len() < 41 || manifest[..32] != *digest(&SHA256, payload).as_ref() {
        return Err(INVALID);
    }
    let size = u64::from_be_bytes(manifest[32..40].try_into().map_err(|_| INVALID)?);
    if size > LIMIT as u64 {
        return Err(INVALID);
    }
    let identity: Identity = std::str::from_utf8(&manifest[40..])
        .map_err(|_| INVALID)?
        .parse()
        .map_err(|_| INVALID)?;
    let compressed = Z::new(age::decrypt(&identity, payload).map_err(|_| INVALID)?);
    let mut plain = Z::new(Vec::new());
    ZlibDecoder::new(&compressed[..])
        .take(size + 1)
        .read_to_end(&mut plain)
        .map_err(|_| INVALID)?;
    if plain.len() as u64 != size {
        return Err(INVALID);
    }
    Ok(plain)
}
pub(crate) fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or(IO)?).map_err(|_| IO)?;
    tmp.write_all(data).map_err(|_| IO)?;
    tmp.as_file().sync_all().map_err(|_| IO)?;
    tmp.persist_noclobber(path).map_err(|_| IO)?;
    Ok(())
}
pub(crate) fn new_id() -> Result<String> {
    Ok(random(16)?.iter().map(|b| format!("{b:02x}")).collect())
}
fn binding(project: &str, object: &str) -> Result<Vec<u8>> {
    if [project, object]
        .iter()
        .any(|v| v.len() != 32 || !v.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(INVALID);
    }
    let ids = format!("{project}{object}");
    (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(&ids[i..i + 2], 16).map_err(|_| INVALID))
        .collect()
}
// Only the encrypted payload changes. Older book-only objects remain readable.
const BUNDLE: &[u8] = b"WMPH\x01";
fn payload(book: &crate::model::Book, history: Option<&[u8]>) -> Result<Secret> {
    let mut data = Z::new(Vec::new());
    if let Some(bytes) = history {
        data.extend_from_slice(BUNDLE);
        data.extend_from_slice(
            &u32::try_from(bytes.len())
                .map_err(|_| FAILED)?
                .to_be_bytes(),
        );
        data.extend_from_slice(bytes);
    }
    serde_json::to_writer(&mut *data, book).map_err(|_| FAILED)?;
    Ok(data)
}
fn unpack(data: &[u8]) -> Result<(&[u8], Option<&[u8]>)> {
    let Some(rest) = data.strip_prefix(BUNDLE) else {
        return Ok((data, None));
    };
    let (size, rest) = rest.split_at_checked(4).ok_or(INVALID)?;
    let n = u32::from_be_bytes(size.try_into().map_err(|_| INVALID)?) as usize;
    if n == 0 || n > 16 * 1024 * 1024 {
        return Err(INVALID);
    }
    let (history, book) = rest.split_at_checked(n).ok_or(INVALID)?;
    if book.is_empty() {
        return Err(INVALID);
    }
    Ok((book, Some(history)))
}
pub(crate) fn cloud_snapshot(
    scope: &str,
    project: &str,
    object: &str,
    book: &crate::model::Book,
    history: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let vault =
        Vault::load(scope)?.ok_or("Set up a recovery key with Save encrypted backup first.")?;
    let data = payload(book, history)?;
    vault.encrypt_bound(&data, &binding(project, object)?)
}
pub(crate) fn bound(data: &[u8], scope: &str, project: &str, object: &str) -> Result<()> {
    if data.len() < HEADER + 32
        || !data.starts_with(MAGIC)
        || B64.encode(&data[5..37]) != scope
        || data[HEADER..HEADER + 32] != binding(project, object)?
    {
        return Err(INVALID);
    }
    Ok(())
}
pub(crate) fn cloud_restore(
    data: &[u8],
    scope: &str,
    project: &str,
    object: &str,
    code: &str,
    out: &Path,
) -> Result<bool> {
    bound(data, scope, project, object)?;
    let plain = decrypt(data, code)?;
    restore_payload(&plain, out, |book, history| {
        crate::provenance::recover(scope, out, book, history)
    })
}
fn restore_payload(
    plain: &[u8],
    out: &Path,
    recover: impl FnOnce(&mut crate::model::Book, &[u8]) -> Result<()>,
) -> Result<bool> {
    let (raw, history) = unpack(plain)?;
    let (mut book, newer) =
        crate::model::parse_book(std::str::from_utf8(raw).map_err(|_| INVALID)?)
            .map_err(|_| INVALID)?;
    if let Some(history) = history {
        if newer {
            return Err("Update Wordmill before restoring this book.");
        }
        recover(&mut book, history)?;
        Ok(true)
    } else {
        write_new(out, raw)?;
        Ok(false)
    }
}
pub(crate) fn ready(scope: &str) -> Result<bool> {
    Ok(Vault::load(scope)?.is_some())
}

fn restore(source: &Path, out: &Path, code: &str) -> Result<()> {
    restore_bytes(&read_archive(source)?, out, code)
}
fn read_archive(source: &Path) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    std::fs::File::open(source)
        .map_err(|_| INVALID)?
        .take(MAX_ARCHIVE as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| INVALID)?;
    Ok(buf)
}
fn revision(raw: &[u8]) -> Result<Box<crate::model::Book>> {
    let (book, newer) = crate::model::parse_book(std::str::from_utf8(raw).map_err(|_| INVALID)?)
        .map_err(|_| INVALID)?;
    if newer {
        return Err("Update Wordmill before restoring this book.");
    }
    Ok(Box::new(book))
}
pub(crate) fn cloud_revision(
    data: &[u8],
    scope: &str,
    project: &str,
    object: &str,
    code: &str,
) -> Result<Box<crate::model::Book>> {
    bound(data, scope, project, object)?;
    let plain = decrypt(data, code)?;
    revision(unpack(&plain)?.0)
}
fn restore_bytes(buf: &[u8], out: &Path, code: &str) -> Result<()> {
    let plain = decrypt(buf, code)?;
    crate::model::parse_book(std::str::from_utf8(&plain).map_err(|_| INVALID)?)
        .map_err(|_| INVALID)?;
    write_new(out, &plain)
}

use eframe::egui;
use std::sync::mpsc::{self, Receiver};
enum Page {
    Idle,
    Verify {
        scope: String,
        code: Z<String>,
        replace: bool,
    },
    Setup {
        previous: Option<Vec<u8>>,
        scope: String,
        code: Z<String>,
        confirm: Z<String>,
        hidden: bool,
    },
    Restore {
        source: std::path::PathBuf,
        code: Z<String>,
    },
}
#[derive(Default)]
pub struct Panel {
    key_state: Option<(String, Result<bool>)>,
    pub(crate) completed: Option<String>,
    pub(crate) revision: Option<Receiver<Box<crate::model::Book>>>,
    request: Option<bool>,
    page: Option<Page>,
    message: String,
    worker: Option<Receiver<Result<&'static str>>>,
}
fn generate() -> Result<Z<String>> {
    let mut text = Z::new(String::with_capacity(47));
    text.push_str(PREFIX);
    B64.encode_string(random(32)?.as_slice(), &mut text);
    Ok(text)
}
pub(crate) fn pick_save(ext: &str, default: &str) -> Option<std::path::PathBuf> {
    let mut out = rfd::FileDialog::new()
        .add_filter(ext, &[ext])
        .set_file_name(default)
        .save_file()?;
    if !out.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        out.set_extension(ext);
    }
    Some(out)
}
impl Panel {
    pub fn setting_up(&self) -> bool {
        self.request == Some(true) || matches!(self.page, Some(Page::Setup { .. }))
    }
    pub fn request(&mut self, save: bool) {
        self.clear();
        self.request = Some(save);
    }
    pub fn clear(&mut self) {
        self.key_state = None;
        self.completed = None;
        self.revision = None;
        self.request = None;
        self.page = None;
    }
    fn start(
        &mut self,
        ctx: &egui::Context,
        work: impl FnOnce() -> Result<&'static str> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        self.message.clear();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        owner: Option<(&str, &str)>,
        book: &crate::model::Book,
        can_replace: bool,
    ) {
        ui.separator();
        use crate::cloud_style as style;
        if let Some(worker) = &self.worker {
            match worker.try_recv() {
                Ok(result) => self.message = result.unwrap_or_else(|e| e).into(),
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Err(_) => self.message = "Backup task interrupted.".into(),
            }
            self.worker = None;
        }
        let active = owner.map(|(a, w)| scope(a, w));
        if matches!(&self.page,Some(Page::Setup{scope,..}|Page::Verify{scope,..}) if active.as_ref()!=Some(scope))
        {
            self.clear();
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let page = self.page.take().unwrap_or(Page::Idle);
        self.page = match page {
            Page::Idle => {
                let request = self.request.take();
                let mut setup = false;
                if let Some(scope) = &active {
                    if self.key_state.as_ref().map(|x| &x.0) != Some(scope) {
                        self.key_state = Some((scope.clone(), ready(scope)));
                    }
                    let state = self.key_state.as_ref().unwrap().1;
                    let mut verify = None;
                    style::card(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(style::title("Protect your manuscripts"));
                            style::status(
                                ui,
                                state == Ok(true),
                                match state {
                                    Ok(true) => "Key set up",
                                    Ok(false) => "Setup needed",
                                    Err(_) => "Key unavailable",
                                },
                            );
                        });
                        ui.label("Your recovery key unlocks encrypted backups if you lose access to this computer.");
                        ui.label("Keep it in a password manager, separate from your backups.");
                        ui.label(
                            egui::RichText::new(
                                "Wordmill cannot recover a lost key. Never send it to anyone.",
                            )
                            .color(style::accent(ui))
                            .strong(),
                        );
                        ui.horizontal_wrapped(|ui| match state {
                            Ok(true) => {
                                if style::pill(ui, "Verify recovery key", true).clicked() {
                                    verify = Some(false);
                                }
                                if style::pill(ui, "Replace recovery key", false).clicked() {
                                    verify = Some(true);
                                }
                            }
                            Ok(false) => {
                                setup = style::pill(ui, "Set up recovery key", true).clicked()
                            }
                            Err(e) => {
                                ui.label(e);
                                if style::link(ui, "Try again").clicked() {
                                    self.key_state = None;
                                }
                            }
                        });
                    });
                    if let Some(replace) = verify {
                        self.message.clear();
                        self.page = Some(Page::Verify {
                            scope: scope.clone(),
                            code: Z::default(),
                            replace,
                        });
                        return;
                    }
                }
                style::section(ui, "Local backups");
                if let Some(scope) = active
                    && (setup
                        || request == Some(true)
                        || self.key_state.as_ref().is_some_and(|s| s.1 == Ok(true))
                            && style::pill(ui, "Save encrypted backup…", false).clicked())
                {
                    self.message.clear();
                    match Vault::load(&scope) {
                        Ok(Some(vault)) => {
                            if let Some(out) = pick_save("wmbak", "Backup.wmbak") {
                                let mut snapshot = book.clone();
                                if snapshot.format_version > crate::model::FORMAT_VERSION {
                                    self.message="Open this book with a newer Wordmill to avoid losing data.".into();
                                    return;
                                }
                                snapshot.format_version = crate::model::FORMAT_VERSION;
                                snapshot.backup_series = None;
                                self.start(ui.ctx(), move || {
                                    let plain =
                                        Z::new(serde_json::to_vec(&snapshot).map_err(|_| FAILED)?);
                                    let bytes = vault.encrypt(&plain)?;
                                    write_new(&out, &bytes)?;
                                    Ok("Encrypted backup saved. Keep the recovery key separate.")
                                });
                            }
                        }
                        Ok(None) => match generate() {
                            Ok(code) => {
                                self.page = Some(Page::Setup {
                                    previous: None,
                                    scope,
                                    code,
                                    confirm: Z::default(),
                                    hidden: false,
                                });
                                return;
                            }
                            Err(e) => self.message = e.into(),
                        },
                        Err(e) => self.message = e.into(),
                    }
                }
                if (style::pill(ui, "Restore from a local file…", false).clicked()
                    || request == Some(false))
                    && let Some(source) = rfd::FileDialog::new()
                        .add_filter("Encrypted Wordmill backup", &["wmbak"])
                        .pick_file()
                {
                    self.message.clear();
                    Some(Page::Restore {
                        source,
                        code: Z::default(),
                    })
                } else {
                    None
                }
            }
            Page::Setup {
                previous,
                scope,
                code,
                mut confirm,
                mut hidden,
            } => {
                ui.label(style::title("Save your recovery key"));
                ui.label("Save this key in a password manager, separate from your backups. Anyone with the key and a backup can read that book. Wordmill cannot reset this key. It covers backups made with this workspace key on this device.");
                if !hidden {
                    ui.add(
                        egui::Label::new(egui::RichText::new(code.as_str()).monospace())
                            .wrap()
                            .selectable(true),
                    );
                    if ui.button("I saved my key").clicked() {
                        hidden = true;
                    }
                } else {
                    ui.label("Enter the saved key to confirm. Wordmill stores a separate backup key in your system credential store.");
                    secret_field(ui, &mut confirm);
                    if ui
                        .button(if previous.is_some() {
                            "Confirm replacement"
                        } else {
                            "Confirm recovery key"
                        })
                        .clicked()
                    {
                        if confirm.trim() != code.as_str() {
                            self.message = "Keys do not match. Check the saved key.".into();
                        } else {
                            match Vault::create(&scope, &code)
                                .and_then(|v| v.save(&scope, previous.as_deref()))
                            {
                                Ok(()) => {
                                    self.key_state = None;
                                    if previous.is_none() {
                                        self.completed = Some(scope);
                                    }
                                    self.message="Key verified. Keep earlier keys for older backups. Manage remote backups in Wordmill Cloud.".into();
                                    return;
                                }
                                Err(e) => self.message = e.into(),
                            }
                        }
                    }
                    if ui.button("Show key again").clicked() {
                        hidden = false;
                        confirm = Z::default();
                    }
                }
                if ui.button("Cancel setup").clicked() {
                    self.message.clear();
                    None
                } else {
                    Some(Page::Setup {
                        previous,
                        scope,
                        code,
                        confirm,
                        hidden,
                    })
                }
            }
            Page::Verify {
                scope,
                mut code,
                replace,
            } => {
                let mut confirm = false;
                style::card(ui, |ui| {
                    ui.label(style::title(if replace {
                        "Replace your recovery key?"
                    } else {
                        "Check your saved key"
                    }));
                    if replace {
                        ui.label("Use a new key for future backups on this device. Keep your old key for earlier copies.");
                        ui.strong("Enter the current key to continue.");
                    } else {
                        ui.label("Wordmill checks the key on this computer. This won’t change your backups.");
                    }
                    ui.strong("Recovery key");
                    secret_field(ui, &mut code);
                    confirm = style::pill(
                        ui,
                        if replace {
                            "Verify and create replacement"
                        } else {
                            "Verify key"
                        },
                        true,
                    )
                    .clicked();
                });
                if confirm {
                    match Vault::load(&scope) {
                        Ok(Some(v)) if v.verifies(&code) => {
                            if !replace {
                                self.message =
                                    "Key verified. It matches your current backup key.".into();
                                return;
                            }
                            match generate() {
                                Ok(next) => {
                                    self.message.clear();
                                    self.page = Some(Page::Setup {
                                        scope,
                                        previous: Some(v.header),
                                        code: next,
                                        confirm: Z::default(),
                                        hidden: false,
                                    });
                                    return;
                                }
                                Err(e) => self.message = e.into(),
                            }
                        }
                        Ok(None) => {
                            self.message = "Set up a recovery key on this device first.".into()
                        }
                        Ok(Some(_)) => {
                            self.message =
                                "Key did not match. Check the saved key for this device.".into()
                        }
                        Err(e) => self.message = e.into(),
                    }
                }
                if ui.button("Cancel").clicked() {
                    self.message.clear();
                    None
                } else {
                    Some(Page::Verify {
                        scope,
                        code,
                        replace,
                    })
                }
            }
            Page::Restore { source, mut code } => {
                ui.label("Enter the recovery key. The restored .novel file will be readable without a key. Choose a private location and a new name.");
                secret_field(ui, &mut code);
                if ui.button("Restore as a new book…").clicked() {
                    if recovery(&code).is_err() {
                        self.message = INVALID.into();
                    } else if let Some(out) = pick_save("novel", "Restored.novel") {
                        self.start(ui.ctx(), move || {
                            restore(&source, &out, &code)?;
                            Ok("Verified and restored a new copy. Open the .novel file to read it.")
                        });
                        return;
                    }
                }
                if can_replace
                    && ui
                        .button("Review before replacing open manuscript…")
                        .clicked()
                {
                    let (tx, rx) = mpsc::channel();
                    self.revision = Some(rx);
                    self.start(ui.ctx(), move || {
                        let book = revision(&decrypt(&read_archive(&source)?, &code)?)?;
                        tx.send(book).map_err(|_| "Restore cancelled.")?;
                        Ok("Backup verified.")
                    });
                    return;
                }
                if ui.button("Cancel restore").clicked() {
                    self.message.clear();
                    None
                } else {
                    Some(Page::Restore { source, code })
                }
            }
        };
    }
}
pub(crate) fn secret_field(ui: &mut egui::Ui, code: &mut Z<String>) {
    ui.add(
        egui::TextEdit::singleline(&mut **code)
            .password(true)
            .char_limit(64)
            .desired_width(f32::INFINITY)
            .hint_text("WM1-…"),
    );
}

#[cfg(test)]
pub(crate) fn round_trip_history(
    book: &crate::model::Book,
    history: &[u8],
    out: &Path,
    recover: impl FnOnce(&mut crate::model::Book, &[u8]) -> Result<()>,
) -> Result<bool> {
    let scope = scope("author", "workspace");
    let project = new_id()?;
    let object = new_id()?;
    let code = generate()?;
    let encrypted = Vault::create(&scope, &code)?
        .encrypt_bound(&payload(book, Some(history))?, &binding(&project, &object)?)?;
    bound(&encrypted, &scope, &project, &object)?;
    restore_payload(&decrypt(&encrypted, &code)?, out, recover)
}

#[cfg(test)]
pub(crate) fn sample_archive(scope: &str, book: &str, id: &str) -> (Z<String>, Vec<u8>) {
    let code = generate().unwrap();
    let vault = Vault::create(scope, &code).unwrap();
    let body = serde_json::to_vec(&crate::model::Book::default()).unwrap();
    let bytes = vault
        .encrypt_bound(&body, &binding(book, id).unwrap())
        .unwrap();
    (code, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn fixture() -> (Z<String>, Vec<u8>, Vec<u8>) {
        let code = generate().unwrap();
        let v = Vault::create(&scope("author", "personal"), &code).unwrap();
        let mut book = crate::model::Book::default();
        book.title = "A private and unexpected title".into();
        book.author = "A private author".into();
        let bytes = serde_json::to_vec(&book).unwrap();
        let a = v.encrypt(&bytes).unwrap();
        (code, bytes, a)
    }
    #[test]
    fn encrypted_bundle_requires_recovery_key_and_original_object() {
        let scope = scope("test", "workspace");
        let project = new_id().unwrap();
        let object = new_id().unwrap();
        let code = generate().unwrap();
        let vault = Vault::create(&scope, &code).unwrap();
        let book = crate::model::Book::default();
        let history = b"private history example";
        let body = payload(&book, Some(history)).unwrap();
        let mut encrypted = vault
            .encrypt_bound(&body, &binding(&project, &object).unwrap())
            .unwrap();
        assert!(!encrypted.windows(history.len()).any(|w| w == history));
        assert!(bound(&encrypted, &scope, &project, &new_id().unwrap()).is_err());
        assert!(decrypt(&encrypted, &generate().unwrap()).is_err());
        let data = decrypt(&encrypted, &code).unwrap();
        let (raw, h) = unpack(&data).unwrap();
        assert_eq!(h, Some(history.as_slice()));
        assert_eq!(raw, serde_json::to_vec(&book).unwrap());
        assert!(unpack(&body[..BUNDLE.len() + 5]).is_err());
        assert!(unpack(raw).unwrap().1.is_none());
        *encrypted.last_mut().unwrap() ^= 1;
        assert!(decrypt(&encrypted, &code).is_err());
    }
    #[test]
    fn replacement_checks_current_key_and_preserves_old_archive() {
        let entry =
            keyring::Entry::new_with_credential(Box::new(keyring::mock::MockCredential::default()));
        let id = scope("test", "mine");
        let first = generate().unwrap();
        let second = generate().unwrap();
        let old = Vault::create(&id, &first).unwrap();
        old.write_entry(&id, &entry).unwrap();
        let bytes = old.encrypt(b"draft").unwrap();
        assert!(old.verifies(&first) && !old.verifies(&second));
        let next = Vault::create(&id, &second).unwrap();
        next.store_if_current(&id, &entry, Some(&old.header))
            .unwrap();
        assert!(
            next.store_if_current(&id, &entry, Some(&old.header))
                .is_err()
        );
        assert!(
            Vault::read_entry(&id, &entry)
                .unwrap()
                .unwrap()
                .verifies(&second)
        );
        assert!(decrypt(&bytes, &second).is_err());
        assert_eq!(decrypt(&bytes, &first).unwrap().as_slice(), b"draft");
    }
    #[test]
    fn credential_round_trip_is_scoped_and_refuses_replacement() {
        let entry =
            keyring::Entry::new_with_credential(Box::new(keyring::mock::MockCredential::default()));
        let id = scope("account", "personal");
        let code = generate().unwrap();
        let original = Vault::create(&id, &code).unwrap();
        original.write_entry(&id, &entry).unwrap();
        assert!(original.write_entry(&id, &entry).is_err());
        assert!(Vault::read_entry(&scope("account", "team"), &entry).is_err());
        let loaded = Vault::read_entry(&id, &entry).unwrap().unwrap();
        let backup = loaded.encrypt(b"synthetic manuscript").unwrap();
        let mut damaged = entry.get_secret().unwrap();
        damaged[HEADER] ^= 1;
        entry.set_secret(&damaged).unwrap();
        assert!(Vault::read_entry(&id, &entry).is_err());
        entry.delete_credential().unwrap();
        assert_eq!(&**decrypt(&backup, &code).unwrap(), b"synthetic manuscript");
    }
    #[test]
    fn restore_with_only_file_and_recovery_key() {
        let (code, bytes, archive) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wmbak");
        let out = dir.path().join("b.novel");
        write_new(&path, &archive).unwrap();
        for text in [
            "A private and unexpected title",
            "A private author",
            code.as_str(),
        ] {
            assert!(!archive.windows(text.len()).any(|s| s == text.as_bytes()));
        }
        assert!(restore(&path, &out, &generate().unwrap()).is_err());
        assert!(!out.exists());
        restore(&path, &out, &code).unwrap();
        assert_eq!(fs::read(&out).unwrap(), bytes);
        fs::write(&out, b"existing").unwrap();
        assert!(restore(&path, &out, &code).is_err());
        assert_eq!(fs::read(&out).unwrap(), b"existing");
    }
    #[test]
    fn reject_damaged_or_mixed_envelopes() {
        let (code, _, a) = fixture();
        for pos in [
            0,
            5,
            38,
            CONTEXT,
            HEADER - 1,
            HEADER,
            HEADER + 32,
            HEADER + 92,
            HEADER + 97,
            a.len() - 1,
        ] {
            let mut edit = a.clone();
            edit[pos] ^= 1;
            assert!(decrypt(&edit, &code).is_err());
            assert!(decrypt(&a[..pos], &code).is_err());
        }
        let mut extra = a.clone();
        extra.push(0);
        assert!(decrypt(&extra, &code).is_err());
        let mut swapped = fixture().2;
        swapped[..HEADER].copy_from_slice(&a[..HEADER]);
        assert!(decrypt(&swapped, &code).is_err());
        assert!(recovery("WM1-invalid").is_err());
        assert_ne!(scope("a", "w"), scope("a", "x"));
        assert_ne!(scope("a", "w"), scope("b", "w"));
    }
    #[test]
    fn independent_multichunk_objects_and_no_invalid_output() {
        let code = generate().unwrap();
        let vault = Vault::create(&scope("one", "two"), &code).unwrap();
        let plain = random(256 * 1024).unwrap();
        let a = vault.encrypt(&plain).unwrap();
        let b = vault.encrypt(&plain).unwrap();
        assert_ne!(&a[HEADER..HEADER + 32], &b[HEADER..HEADER + 32]);
        assert_eq!(decrypt(&a, &code).unwrap().as_slice(), plain.as_slice());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bad.wmbak");
        let out = dir.path().join("out.novel");
        write_new(&file, &a).unwrap();
        assert!(restore(&file, &out, &code).is_err());
        assert!(!out.exists());
    }
}
