//! Encrypted OMP H1 revisions and optional S1 activity.
mod activity;
pub(crate) mod witness;
use crate::{
    model::{Book, Node, NodeId},
    vault,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use eframe::egui::{self, Event, ImeEvent};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, &'static str>;
const STORAGE: &str = "Recording paused. Check local storage and close other copies of this book.";
const KEY: &str = "Recording paused. Unlock the original system credential store.";
const INVALID: &str = "Recording paused. The original history could not be verified.";
const LIMIT: usize = 16 * 1024 * 1024;
fn id() -> Result<String> {
    Ok(B64.encode(vault::random(16)?))
}
fn hash(bytes: &[u8]) -> String {
    B64.encode(digest(&SHA256, bytes))
}
fn visible(body: &str) -> String {
    crate::format::spans(body)
        .into_iter()
        .filter(|(_, s)| !s.marker && !s.note)
        .map(|(r, _)| &body[r])
        .collect()
}
type Bodies = BTreeMap<NodeId, String>;
fn bodies(book: &Book) -> Bodies {
    fn walk(nodes: &[Node], out: &mut Bodies) {
        for n in nodes {
            out.insert(n.id, visible(&n.body));
            walk(&n.children, out);
        }
    }
    let mut out = Bodies::new();
    walk(&book.roots, &mut out);
    out
}
fn length(b: &Bodies) -> usize {
    b.values().map(|s| s.chars().count()).sum()
}
fn fingerprint(b: &Bodies) -> String {
    let mut h = ring::digest::Context::new(&SHA256);
    for (node, text) in b.iter().filter(|(_, s)| !s.is_empty()) {
        h.update(&node.to_be_bytes());
        h.update(&(text.len() as u64).to_be_bytes());
        h.update(text.as_bytes());
    }
    B64.encode(h.finish())
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Edit {
    kind: String,
    added: Option<usize>,
    removed: Option<usize>,
}
impl Edit {
    fn gap() -> Self {
        Self {
            kind: "gap".into(),
            added: None,
            removed: None,
        }
    }
}
fn change(before: &str, after: &str, input: &[Event]) -> Option<Edit> {
    if before == after {
        return None;
    }
    let prefix = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let (a, b) = (&before[prefix..], &after[prefix..]);
    let suffix = a
        .chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let inserted = &b[..b.len() - suffix];
    let removed = a[..a.len() - suffix].chars().count();
    let mut sources = input.iter().filter_map(|e| match e {
        Event::Text(t) | Event::Ime(ImeEvent::Commit(t)) => Some(("typed", t)),
        Event::Paste(t) => Some(("pasted", t)),
        _ => None,
    });
    let kind = if inserted.is_empty() {
        "deleted"
    } else {
        match (sources.next(), sources.next()) {
            (Some((kind, t)), None) if inserted == t => kind,
            _ => "unknown",
        }
    };
    Some(Edit {
        kind: kind.into(),
        added: Some(inserted.chars().count()),
        removed: Some(removed),
    })
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    id: String,
    parents: Vec<String>,
    length: usize,
    events: Vec<Edit>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    history: String,
    revisions: Vec<Revision>,
    fingerprint: String,
    paused: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sessions: Vec<activity::Row>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    witness: Option<witness::Chain>,
}
impl Journal {
    fn baseline(b: &Bodies) -> Result<Self> {
        Ok(Self {
            history: id()?,
            revisions: vec![Revision {
                id: id()?,
                parents: vec![],
                length: length(b),
                events: vec![],
            }],
            fingerprint: fingerprint(b),
            paused: false,
            sessions: vec![],
            witness: None,
        })
    }
    fn append(&mut self, b: &Bodies, events: Vec<Edit>) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let parent = self.revisions.last().ok_or(INVALID)?.id.clone();
        self.revisions.push(Revision {
            id: id()?,
            parents: vec![parent],
            length: length(b),
            events,
        });
        self.fingerprint = fingerprint(b);
        Ok(())
    }
    fn resume(&mut self, b: &Bodies) -> Result<bool> {
        if self.paused || self.fingerprint != fingerprint(b) {
            self.append(b, vec![Edit::gap()])?;
            self.paused = false;
            return Ok(true);
        }
        Ok(false)
    }
}
const BAD_HISTORY: &str =
    "Backup history does not match the book or could not be verified. Save and retry.";
fn valid_id(value: &str) -> bool {
    value.len() == 22 && B64.decode(value).is_ok_and(|v| v.len() == 16)
}
impl Journal {
    fn validate(&self) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        let mut length = 0usize;
        if !valid_id(&self.history) || self.revisions.is_empty() {
            return Err(BAD_HISTORY);
        }
        for (i, r) in self.revisions.iter().enumerate() {
            if !valid_id(&r.id) || !seen.insert(&r.id) || r.length > 64 * 1024 * 1024 {
                return Err(BAD_HISTORY);
            }
            if i == 0 {
                if !r.parents.is_empty() || !r.events.is_empty() {
                    return Err(BAD_HISTORY);
                }
                length = r.length;
                continue;
            }
            if r.parents.as_slice() != std::slice::from_ref(&self.revisions[i - 1].id)
                || r.events.is_empty()
            {
                return Err(BAD_HISTORY);
            }
            for e in &r.events {
                match (e.kind.as_str(), e.added, e.removed) {
                    ("gap", None, None) if r.events.len() == 1 => length = r.length,
                    (kind, Some(a), Some(d))
                        if match kind {
                            "typed" | "pasted" | "unknown" => a > 0,
                            "deleted" => a == 0 && d > 0,
                            "restored" => a > 0 || d > 0,
                            _ => false,
                        } =>
                    {
                        length = length
                            .checked_sub(d)
                            .and_then(|n| n.checked_add(a))
                            .filter(|n| *n <= 9_007_199_254_740_991u64 as usize)
                            .ok_or(BAD_HISTORY)?
                    }
                    _ => return Err(BAD_HISTORY),
                }
            }
            if length != r.length {
                return Err(BAD_HISTORY);
            }
        }
        if let Some(c) = &self.witness {
            c.validate()?;
        }
        self.validate_sessions()
    }
    fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        let bytes = Zeroizing::new(serde_json::to_vec(self).map_err(|_| STORAGE)?);
        if bytes.len() + 28 > LIMIT {
            return Err("Local history reached its 16 MiB preview limit.");
        }
        Ok(bytes)
    }
    fn read(file: &Path, key: &[u8]) -> Result<Self> {
        if fs::metadata(file).map_err(|_| STORAGE)?.len() > LIMIT as u64 {
            return Err(INVALID);
        }
        let sealed = fs::read(file).map_err(|_| STORAGE)?;
        let bytes = vault::open(
            key,
            file.file_name().ok_or(STORAGE)?.as_encoded_bytes(),
            &sealed,
        )
        .map_err(|_| INVALID)?;
        let j: Self = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        j.validate()?;
        Ok(j)
    }
}

pub(crate) struct Snapshot {
    pub bytes: Zeroizing<Vec<u8>>,
    // Source revision, before any snapshot-only gap. Rechecking a paused
    // journal must not create a new upload for unchanged manuscript bytes.
    pub source_head: String,
}

// Automatic backups read the committed journal. Explicit versions freeze pending
// edits on a private branch, without advancing or draining the working history.
pub(crate) fn snapshot(
    scope: &str,
    path: &Path,
    book: &Book,
    recorder: Option<&Recorder>,
) -> Result<Option<Snapshot>> {
    let Some(reference) = &book.recording_id else {
        return Ok(None);
    };
    let file = location(scope, path, reference).ok_or(STORAGE)?;
    snapshot_at(&file, book, recorder, || {
        let entry = credential(&file)?;
        Ok(Zeroizing::new(entry.get_secret().map_err(|_| KEY)?))
    })
}
fn snapshot_at(
    file: &Path,
    book: &Book,
    recorder: Option<&Recorder>,
    read_key: impl FnOnce() -> Result<Zeroizing<Vec<u8>>>,
) -> Result<Option<Snapshot>> {
    let active = recorder
        .and_then(|r| r.session.as_ref())
        .filter(|s| s.file == file);
    let mut j = if let Some(s) = active {
        let mut j = s.journal.clone();
        s.capture
            .clone()
            .flush(&mut j, &s.current, &mut s.pending.clone())?;
        j
    } else {
        if !file.try_exists().map_err(|_| STORAGE)? {
            if file
                .with_extension("lock")
                .try_exists()
                .map_err(|_| STORAGE)?
                || file
                    .with_extension("on")
                    .try_exists()
                    .map_err(|_| STORAGE)?
            {
                return Err(BAD_HISTORY);
            }
            return Ok(None);
        }
        Journal::read(file, &read_key()?)?
    };
    let mut source_head = j.revisions.last().ok_or(BAD_HISTORY)?.id.clone();
    if let Some(c) = &j.witness {
        source_head.push_str(&c.cache_tag());
    }
    let actual = bodies(book);
    if j.fingerprint != fingerprint(&actual) {
        if recorder.is_none() && !j.paused && file.with_extension("on").exists() {
            return Err(BAD_HISTORY);
        }
        j.append(&actual, vec![Edit::gap()])?;
    }
    j.validate()?;
    if j.revisions
        .last()
        .is_none_or(|r| r.length != length(&actual))
    {
        return Err(BAD_HISTORY);
    }
    Ok(Some(Snapshot {
        bytes: j.encode()?,
        source_head,
    }))
}

fn credential(file: &Path) -> Result<keyring::Entry> {
    let name = file.file_name().and_then(|n| n.to_str()).ok_or(STORAGE)?;
    keyring::Entry::new("app.wordmill.provenance.v1", name).map_err(|_| KEY)
}

// Publish the book last. A restored history gets a new local key and binding,
// retains its immutable ancestors and never carries an activation marker.
pub(crate) fn recover(scope: &str, out: &Path, book: &mut Book, bytes: &[u8]) -> Result<()> {
    let reference = id()?;
    let file = location(scope, out, &reference).ok_or(STORAGE)?;
    recover_at(out, book, bytes, reference, &file, &credential(&file)?)
}
fn recover_at(
    out: &Path,
    book: &mut Book,
    bytes: &[u8],
    reference: String,
    file: &Path,
    entry: &keyring::Entry,
) -> Result<()> {
    if bytes.len() + 28 > LIMIT {
        return Err(BAD_HISTORY);
    }
    if out.try_exists().map_err(|_| STORAGE)?
        || file.try_exists().map_err(|_| STORAGE)?
        || file
            .with_extension("on")
            .try_exists()
            .map_err(|_| STORAGE)?
    {
        return Err("Choose a new location for the restored book.");
    }
    let mut j: Journal = serde_json::from_slice(bytes).map_err(|_| BAD_HISTORY)?;
    j.validate()?;
    let actual = bodies(book);
    if j.fingerprint != fingerprint(&actual)
        || j.revisions
            .last()
            .is_none_or(|r| r.length != length(&actual))
    {
        return Err(BAD_HISTORY);
    }
    j.paused = true;
    book.recording_id = Some(reference);
    book.backup_series = None;
    let plain = Zeroizing::new(serde_json::to_vec(book).map_err(|_| STORAGE)?);
    let key = vault::random(32)?;
    let sealed = vault::seal(
        &key,
        file.file_name().ok_or(STORAGE)?.as_encoded_bytes(),
        &j.encode()?,
    )?;
    fs::create_dir_all(file.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;

    if !matches!(entry.get_secret(), Err(keyring::Error::NoEntry)) {
        return Err(KEY);
    }
    entry.set_secret(&key).map_err(|_| KEY)?;
    let result = (|| {
        if Zeroizing::new(entry.get_secret().map_err(|_| KEY)?) != key {
            return Err(KEY);
        }
        vault::write_new(file, &sealed)?;
        if let Err(e) = vault::write_new(out, &plain) {
            let _ = fs::remove_file(file);
            return Err(e);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = entry.delete_credential();
    }
    result
}

struct Session {
    _lock: fs::File,
    file: PathBuf,
    key: Zeroizing<Vec<u8>>,
    journal: Journal,
    current: Bodies,
    pending: Vec<Edit>,
    capture: activity::Capture,
    worker: witness::Worker,
}
impl Session {
    fn start(file: PathBuf, book: &Book) -> Result<Self> {
        fs::create_dir_all(file.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(file.with_extension("lock"))
            .map_err(|_| STORAGE)?;
        lock.try_lock().map_err(|_| STORAGE)?;
        let entry = credential(&file)?;
        let exists = file.try_exists().map_err(|_| STORAGE)?;
        let key = match entry.get_secret() {
            Ok(bytes) if bytes.len() == 32 => Zeroizing::new(bytes),
            Err(keyring::Error::NoEntry) if !exists => {
                let bytes = vault::random(32)?;
                entry.set_secret(&bytes).map_err(|_| KEY)?;
                if Zeroizing::new(entry.get_secret().map_err(|_| KEY)?) != bytes {
                    return Err(KEY);
                }
                bytes
            }
            _ => return Err(KEY),
        };
        let current = bodies(book);
        let mut journal = if exists {
            Journal::read(&file, &key)?
        } else {
            Journal::baseline(&current)?
        };
        let write = !exists || journal.resume(&current)?;
        let mut session = Self {
            file,
            key,
            journal,
            current,
            pending: vec![],
            capture: Default::default(),
            worker: Default::default(),
            _lock: lock,
        };
        session.worker.enabled =
            fs::read(session.file.with_extension("witness")).is_ok_and(|v| v == b"1");
        session.capture.enabled =
            fs::read(session.file.with_extension("s1")).is_ok_and(|v| v == b"1");
        if write {
            session.persist()?
        }
        Ok(session)
    }
    fn persist(&self) -> Result<()> {
        let plain = self.journal.encode()?;
        let sealed = vault::seal(
            &self.key,
            self.file.file_name().ok_or(STORAGE)?.as_encoded_bytes(),
            &plain,
        )?;
        crate::backups::store(&self.file, &sealed).map_err(|_| STORAGE)
    }
    fn save(&mut self, book: &Book) -> Result<()> {
        let actual = bodies(book);
        // Never infer typing from unobserved changes (imports, bulk edits, restores).
        let mismatch = fingerprint(&actual) != fingerprint(&self.current);
        if self.pending.is_empty() && !self.capture.staged && !mismatch && !self.worker.enabled {
            return Ok(());
        }
        self.flush_edits()?;
        if mismatch {
            self.break_stream();
            self.journal.append(&actual, vec![Edit::gap()])?
        }
        self.current = actual;
        self.checkpoint_save(book)?;
        self.persist()?;
        self.capture.staged = false;
        Ok(())
    }
}

#[derive(Default)]
pub struct Recorder {
    file: Option<PathBuf>,
    session: Option<Session>,
    error: Option<&'static str>,
}
pub(crate) fn managed(scope:&str,path:&Path,id:&str)->bool{
 location(scope,path,id).is_some_and(|f|f.with_extension("on").is_file())
}
fn location(scope: &str, path: &Path, book_id: &str) -> Option<PathBuf> {
    let path_hash = hash(path.as_os_str().as_encoded_bytes());
    let binding = hash(format!("v1/{scope}/{path_hash}/{book_id}").as_bytes());
    Some(
        crate::recents::config_dir()?
            .join("provenance-v1")
            .join(binding),
    )
}
impl Recorder {
    pub fn tick(&mut self, scope: Option<String>, path: Option<&Path>, book: &Book) {
        let file = scope
            .as_deref()
            .zip(path)
            .zip(book.recording_id.as_deref())
            .and_then(|((s, p), id)| location(s, p, id));
        if self.file == file {
            return;
        }
        if let Some(mut session) = self.session.take()
            && let Err(e) = session.pause()
        {
            self.error = Some(e)
        }
        self.file = file;
        if let Some(f) = &self.file {
            self.error = None;
            if f.with_extension("on").exists() {
                if !f.exists() {
                    self.error = Some(INVALID);
                    return;
                }
                match Session::start(f.clone(), book) {
                    Ok(s) => self.session = Some(s),
                    Err(e) => self.error = Some(e),
                }
            }
        }
    }
    pub fn before_input(&self, node: &Node, ui: &egui::Ui) -> Option<String> {
        self.session.as_ref()?;
        ui.input(|i| {
            i.events.iter().any(|event| {
                matches!(
                    event,
                    Event::Text(_)
                        | Event::Paste(_)
                        | Event::Ime(_)
                        | Event::Key { .. }
                        | Event::Cut
                )
            })
        })
        .then(|| node.body.clone())
    }
    pub fn restored(&mut self, book: &Book) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let next = bodies(book);
        let mut removed = 0;
        let mut added = 0;
        for node in s
            .current
            .keys()
            .chain(next.keys())
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
        {
            let a = s.current.get(&node).map_or("", String::as_str);
            let b = next.get(&node).map_or("", String::as_str);
            if let Some(edit) = change(a, b, &[]) {
                removed += edit.removed.unwrap_or(0);
                added += edit.added.unwrap_or(0);
            }
        }
        if added + removed > 0
            && let Err(e) = s.record(Edit {
                kind: "restored".into(),
                added: Some(added),
                removed: Some(removed),
            })
        {
            self.error = Some(e);
            self.session = None;
            return;
        }
        s.current = next;
    }
    pub fn observe(&mut self, node: &Node, before: Option<String>, ui: &egui::Ui) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let after = visible(&node.body);
        let previous = session.current.entry(node.id).or_default();
        let Some(before) = before else { return };
        if visible(&before) != *previous {
            return;
        }
        if let Some(edit) = ui.input(|i| change(previous, &after, &i.events)) {
            if let Err(e) = session.record(edit) {
                self.error = Some(e);
                self.session = None;
                return;
            }
            session.current.insert(node.id, after);
        }
    }
    pub fn saved(&mut self, book: &Book) {
        if let Some(s) = self.session.as_mut()
            && let Err(e) = s.save(book)
        {
            self.session = None;
            self.error = Some(e);
        }
    }
    pub fn recording(&self)->bool {self.session.is_some()}
    pub fn stop(&mut self, scope:&str,path:&Path,book:&Book)->Result<()> {
        if let Some(file)=book.recording_id.as_deref().and_then(|id|location(scope,path,id)) {
            if file.with_extension("on").exists(){fs::remove_file(file.with_extension("on")).map_err(|_|STORAGE)?;}
            if let Some(mut session)=self.session.take(){session.pause()?;}
        }
        Ok(())
    }
    pub fn enable(&mut self, scope: &str, path: &Path, book: &mut Book) -> Result<()> {
        let book_id = match &book.recording_id {
            Some(s) => s.clone(),
            None => id()?,
        };
        let file = location(scope, path, &book_id).ok_or(STORAGE)?;
        if file.with_extension("on").exists() && !file.exists() {
            return Err(INVALID);
        }
        let session = Session::start(file.clone(), book)?;
        crate::backups::store(&file.with_extension("on"), b"1").map_err(|_| STORAGE)?;
        book.recording_id = Some(book_id);
        self.file = Some(file);
        self.session = Some(session);
        self.error = None;
        Ok(())
    }
    #[cfg(test)]
    pub fn test_session(book: &Book, dir: &Path) -> Self {
        let current = bodies(book);
        Self {
            session: Some(Session {
                _lock: fs::File::create(dir.join("lock")).unwrap(),
                file: dir.join("history"),
                key: vault::random(32).unwrap(),
                journal: Journal::baseline(&current).unwrap(),
                current,
                pending: vec![],
                capture: Default::default(),
                worker: Default::default(),
            }),
            ..Default::default()
        }
    }
    #[cfg(test)]
    pub fn pending_sources(&self) -> Vec<&str> {
        self.session
            .as_ref()
            .unwrap()
            .pending
            .iter()
            .map(|e| e.kind.as_str())
            .collect()
    }
    pub fn status(&self, ui: &mut egui::Ui) {
        if let Some(s) = &self.session {
            s.witness_status(ui);
            ui.label(if s.capture.enabled {
                "Recording locally · S1"
            } else {
                "Recording locally"
            })
            .on_hover_text("Writing provenance · Settings → Wordmill Cloud");
        } else if let Some(e) = self.error {
            ui.label("Recording paused").on_hover_text(e);
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        scope: Option<String>,
        witness_covered: bool,
        path: Option<&Path>,
        book: &mut Book,
        dirty: &mut bool,
    ) {
        let Some(scope) = scope else { return };
        use crate::cloud_style as style;
        let Some(path) = path else {
            ui.label("Save your book before enabling recording.");
            return;
        };
        let active = self.session.is_some();
        let mut toggle = false;
        style::card(ui, |ui| {
            toggle = style::row(
                ui,
                "Provenance tracking",
                active,
                if active {
                    "Recording revisions on this device."
                } else {
                    "Start a record of edits from this point forward."
                },
                if active {
                    "Turn off provenance tracking"
                } else {
                    "Turn on provenance tracking"
                },
            );
            if witness_covered
                || self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.worker.enabled || s.journal.witness.is_some())
            {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label(style::title("Manuscript Witness"));
                    let on = self.session.as_ref().is_some_and(|s| s.worker.enabled);
                    let running = on && witness_covered;
                    style::status(
                        ui,
                        running,
                        if running {
                            "Automatic checkpoints on"
                        } else if on {
                            "Paused"
                        } else {
                            "Automatic checkpoints off"
                        },
                    );
                });
                if let Some(s) = &mut self.session {
                    if let Err(e) = s.witness_ui(ui, witness_covered) {
                        self.error = Some(e);
                    }
                } else {
                    ui.label("Give an agent or publisher independently dated evidence of how your draft developed. Turn on provenance tracking first, then choose signed checkpoints.");
                }
            }
        });
        if toggle {
            if active {
                self.error = self.stop(&scope, path, book).err();
            } else {
                let new = book.recording_id.is_none();
                match self.enable(&scope, path, book) {
                    Ok(()) => *dirty |= new,
                    Err(e) => self.error = Some(e),
                }
            }
        }
        if let Some(s) = &mut self.session {
            ui.collapsing("Writing sessions and revision details",|ui|{
            if let Err(e)=s.activity_ui(ui){self.error=Some(e);}
            let gaps = s
                .journal
                .revisions
                .iter()
                .flat_map(|r| &r.events)
                .filter(|e| e.kind == "gap")
                .count();
            ui.label(format!(
                "Recording locally · {} recorded revisions · {gaps} gaps · {} edits awaiting save",
                s.journal.revisions.len() - 1,
                s.pending.len()
            ));
            let mut counts = BTreeMap::new();
            for event in s.journal.revisions.iter().flat_map(|r| &r.events) {
                *counts.entry(event.kind.as_str()).or_insert(0usize) += event.added.unwrap_or(0);
            }
            ui.label(format!(
                "Recorded character additions · {} typed · {} pasted · {} other input · {} restored",
                counts.get("typed").unwrap_or(&0),
                counts.get("pasted").unwrap_or(&0),
                counts.get("unknown").unwrap_or(&0),
                counts.get("restored").unwrap_or(&0)
            ));
            ui.weak("These counts include edits later removed. Existing text is excluded. A gap marks changes outside recording. A signed checkpoint dates receipt of a draft commitment. Session dates come from your device.");
            ui.label("Save before pausing. Resuming marks a gap and starts a new session with the next edit.");
            });
        }
        if let Some(e) = self.error {
            ui.label(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_sources_and_privacy() {
        assert_eq!(visible("# **café**[[private]]\n🐈"), "café\n🐈");
        let e = change("aéz", "a🐈z", &[Event::Paste("🐈".into())]).unwrap();
        assert_eq!(
            (e.kind.as_str(), e.added, e.removed),
            ("pasted", Some(1), Some(1))
        );
        assert_eq!(
            change("", "語", &[Event::Ime(ImeEvent::Commit("語".into()))])
                .unwrap()
                .kind,
            "typed"
        );
        assert_eq!(change("ab", "a", &[]).unwrap().kind, "deleted");
        assert_eq!(
            change("", "test", &[Event::Text("a".into())]).unwrap().kind,
            "unknown"
        );
        assert!(change("x", "x", &[]).is_none());
    }
    #[test]
    fn unchanged_save_pause_and_equal_length_external_edit() {
        let mut b = Bodies::from([(1, "abc".into())]);
        let mut j = Journal::baseline(&b).unwrap();
        assert!(!j.resume(&b).unwrap());
        j.paused = true;
        assert!(j.resume(&b).unwrap());
        b.insert(1, "def".into());
        assert!(j.resume(&b).unwrap());
        assert_eq!(j.revisions.len(), 3);
        for pair in j.revisions.windows(2) {
            assert_eq!(pair[1].parents, [pair[0].id.clone()]);
            assert_eq!(pair[1].events[0].kind, "gap");
            assert_eq!(pair[1].events[0].added, None);
        }
    }
    #[test]
    fn loss_of_access_stops_capture_and_marks_resume() {
        let dir = tempfile::tempdir().unwrap();
        let book = Book::default();
        let mut r = Recorder::test_session(&book, dir.path());
        r.file = Some(dir.path().join("history"));
        let key = r.session.as_ref().unwrap().key.clone();
        r.tick(None, Some(Path::new("book.novel")), &book);
        assert!(r.session.is_none());
        let sealed = fs::read(dir.path().join("history")).unwrap();
        let bytes = vault::open(&key, b"history", &sealed).unwrap();
        let j: Journal = serde_json::from_slice(&bytes).unwrap();
        assert!(j.paused);
        assert_ne!(
            location("a", Path::new("a"), "1"),
            location("a", Path::new("copy"), "1")
        );
        assert_ne!(
            location("a", Path::new("a"), "1"),
            location("b", Path::new("a"), "1")
        );
    }
    #[test]
    fn encrypted_save_and_restore() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("journal");
        let mut book = Book::default();
        book.roots[0].body = "private baseline".into();
        let current = bodies(&book);
        let mut s = Session {
            _lock: fs::File::create(d.path().join("lock")).unwrap(),
            file: file.clone(),
            key: vault::random(32).unwrap(),
            journal: Journal::baseline(&current).unwrap(),
            current,
            pending: vec![],
            capture: Default::default(),
            worker: Default::default(),
        };
        for (text, input) in [
            ("!", Event::Text("!".into())),
            ("draft", Event::Paste("draft".into())),
        ] {
            let value = s.current.get_mut(&book.roots[0].id).unwrap();
            let next = format!("{value}{text}");
            s.pending.push(change(value, &next, &[input]).unwrap());
            *value = next.clone();
            book.roots[0].body = next;
        }
        s.save(&book).unwrap();
        s.save(&book).unwrap();
        assert_eq!(s.journal.revisions.len(), 2);
        let mut r = Recorder {
            session: Some(s),
            ..Default::default()
        };
        book.roots[0].body = "prior".into();
        r.restored(&book);
        r.saved(&book);
        book.roots[0].body = "other".into();
        r.saved(&book);
        let s = r.session.unwrap();
        let data = fs::read(file).unwrap();
        assert!(vault::open(&s.key, b"other", &data).is_err());
        let plain = vault::open(&s.key, b"journal", &data).unwrap();
        assert!(!String::from_utf8_lossy(&plain).contains("private baseline"));
        let j: Journal = serde_json::from_slice(&plain).unwrap();
        assert_eq!(j.revisions[2].events[0].kind, "restored");
        assert_eq!(j.revisions[3].events[0].kind, "gap");
        let h = serde_json::json!({"version":"omp-history/1","history":j.history,"project":id().unwrap(),"export_hash":hash(b"other"),"head":j.revisions.last().unwrap().id,"revisions":j.revisions});
        if std::env::var_os("WORDMILL_PRINT_H1_FIXTURE").is_some() {
            println!("{h}");
        }

        assert_eq!(h["revisions"][3]["length"], 5);
    }
    #[test]
    fn snapshot_preserves_pending_edits_and_restores_under_new_key() {
        let d = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        book.roots[0].body = "before".into();
        let mut recorder = Recorder::test_session(&book, d.path());
        let s = recorder.session.as_mut().unwrap();
        s.persist().unwrap();
        let file = s.file.clone();
        let key = s.key.clone();
        let saved = snapshot_at(&file, &book, None, || Ok(key.clone()))
            .unwrap()
            .unwrap();
        let saved_j: Journal = serde_json::from_slice(&saved.bytes).unwrap();
        assert_eq!(saved_j.revisions.len(), 1);
        book.roots[0].body.push('!');
        s.current = bodies(&book);
        s.capture.enabled = true;
        s.record(change("before", "before!", &[Event::Text("!".into())]).unwrap())
            .unwrap();
        let manual = snapshot_at(&file, &book, Some(&recorder), || panic!())
            .unwrap()
            .unwrap();
        assert_eq!(recorder.pending_sources(), ["typed"]);
        assert_eq!(Journal::read(&file, &key).unwrap().revisions.len(), 1);
        let entry =
            keyring::Entry::new_with_credential(Box::new(keyring::mock::MockCredential::default()));
        let out = d.path().join("copy.novel");
        let new_file = d.path().join("copy-journal");
        let reference = id().unwrap();
        assert!(
            recover_at(
                &out,
                &mut book,
                &saved.bytes,
                reference.clone(),
                &new_file,
                &entry
            )
            .is_err()
        );
        let mut damaged: Journal = serde_json::from_slice(&manual.bytes).unwrap();
        damaged.revisions[1].events[0].added = Some(400);
        assert!(
            recover_at(
                &out,
                &mut book,
                &damaged.encode().unwrap(),
                reference.clone(),
                &new_file,
                &entry
            )
            .is_err()
        );
        assert!(!out.exists() && !new_file.exists());
        assert!(matches!(entry.get_secret(), Err(keyring::Error::NoEntry)));
        assert!(
            vault::round_trip_history(&book, &manual.bytes, &out, |decoded, history| {
                recover_at(&out, decoded, history, reference.clone(), &new_file, &entry)
            })
            .unwrap()
        );
        let restored = crate::model::read_book_file(&out).unwrap().0;
        assert_eq!(restored.roots[0].body, "before!");
        assert_eq!(restored.recording_id, Some(reference));
        assert!(restored.backup_series.is_none());
        assert!(!new_file.with_extension("on").exists());
        let fresh = entry.get_secret().unwrap();
        assert_ne!(&*key, &fresh);
        let mut j = Journal::read(&new_file, &fresh).unwrap();
        assert!(j.paused);
        assert_eq!(j.sessions.len(), 1);
        assert!(!new_file.with_extension("s1").exists());
        assert_eq!(j.history, saved_j.history);
        assert_eq!(j.revisions[0].id, saved_j.revisions[0].id);
        assert_eq!(j.revisions[1].events[0].kind, "typed");
        assert!(j.resume(&bodies(&restored)).unwrap());
        assert_eq!(j.revisions[2].events[0].kind, "gap");
        assert!(
            recover_at(
                &out,
                &mut book,
                &manual.bytes,
                id().unwrap(),
                &new_file,
                &entry
            )
            .is_err()
        );
        assert_eq!(entry.get_secret().unwrap(), fresh);
    }
    #[test]
    fn paused_snapshots_and_missing_history() {
        let d = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        let mut r = Recorder::test_session(&book, d.path());
        let s = r.session.as_mut().unwrap();
        let file = &s.file;
        assert!(
            snapshot_at(file, &book, None, || panic!())
                .unwrap()
                .is_none()
        );
        fs::write(file.with_extension("on"), b"1").unwrap();
        assert!(snapshot_at(file, &book, None, || panic!()).is_err());
        s.persist().unwrap();
        assert!(snapshot_at(file, &book, None, || Err(KEY)).is_err());
        book.roots[0].body.push('x');
        assert!(snapshot_at(file, &book, None, || Ok(s.key.clone())).is_err());
        s.journal.paused = true;
        s.persist().unwrap();
        let read = || {
            snapshot_at(file, &book, None, || Ok(s.key.clone()))
                .unwrap()
                .unwrap()
        };
        let a = read();
        let b = read();
        assert_eq!(a.source_head, b.source_head);
        let journal: Journal = serde_json::from_slice(&a.bytes).unwrap();
        assert_eq!(journal.revisions[1].events[0].kind, "gap");
    }
}
