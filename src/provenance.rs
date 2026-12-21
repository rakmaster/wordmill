//! Private, device-local OMP H1 revision journal. No witness or export here.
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

#[derive(Serialize, Deserialize, Debug)]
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
#[derive(Serialize, Deserialize)]
struct Revision {
    id: String,
    parents: Vec<String>,
    length: usize,
    events: Vec<Edit>,
}
#[derive(Serialize, Deserialize)]
struct Journal {
    history: String,
    revisions: Vec<Revision>,
    fingerprint: String,
    paused: bool,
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
struct Session {
    _lock: fs::File,
    file: PathBuf,
    key: Zeroizing<Vec<u8>>,
    journal: Journal,
    current: Bodies,
    pending: Vec<Edit>,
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
        let binding = file.file_name().and_then(|n| n.to_str()).ok_or(STORAGE)?;
        let entry = keyring::Entry::new("app.wordmill.provenance.v1", binding).map_err(|_| KEY)?;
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
            if fs::metadata(&file).map_err(|_| STORAGE)?.len() > LIMIT as u64 {
                return Err(INVALID);
            }
            let sealed = fs::read(&file).map_err(|_| STORAGE)?;
            let bytes = vault::open(&key, binding.as_bytes(), &sealed).map_err(|_| INVALID)?;
            serde_json::from_slice::<Journal>(&bytes).map_err(|_| INVALID)?
        } else {
            Journal::baseline(&current)?
        };
        let write = !exists || journal.resume(&current)?;
        let session = Self {
            file,
            key,
            journal,
            current,
            pending: vec![],
            _lock: lock,
        };
        if write {
            session.persist()?
        }
        Ok(session)
    }
    fn persist(&self) -> Result<()> {
        let plain = Zeroizing::new(serde_json::to_vec(&self.journal).map_err(|_| STORAGE)?);
        if plain.len() + 28 > LIMIT {
            return Err("Recording paused. Local history reached its 16 MiB preview limit.");
        }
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
        if self.pending.is_empty() && !mismatch {
            return Ok(());
        }
        self.journal
            .append(&self.current, std::mem::take(&mut self.pending))?;
        if mismatch {
            self.journal.append(&actual, vec![Edit::gap()])?
        }
        self.current = actual;
        self.persist()
    }
}

#[derive(Default)]
pub struct Recorder {
    file: Option<PathBuf>,
    session: Option<Session>,
    error: Option<&'static str>,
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
        if let Some(mut session) = self.session.take() {
            session.journal.paused = true;
            if let Err(e) = session.persist() {
                self.error = Some(e)
            }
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
        if added + removed > 0 {
            s.pending.push(Edit {
                kind: "restored".into(),
                added: Some(added),
                removed: Some(removed),
            });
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
            session.pending.push(edit);
            *previous = after;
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
    fn enable(&mut self, scope: &str, path: &Path, book: &mut Book) -> Result<()> {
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
        if self.session.is_some() {
            ui.label("Recording locally")
                .on_hover_text("Writing provenance · Settings → Wordmill Cloud");
        } else if let Some(e) = self.error {
            ui.label("Recording paused").on_hover_text(e);
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        scope: Option<String>,
        path: Option<&Path>,
        book: &mut Book,
        dirty: &mut bool,
    ) {
        let Some(scope) = scope else { return };
        ui.separator();
        ui.strong("Writing provenance · Private preview");
        let Some(path) = path else {
            ui.label("Save your book before enabling recording.");
            return;
        };
        if let Some(s) = &self.session {
            let gaps = s
                .journal
                .revisions
                .iter()
                .flat_map(|r| &r.events)
                .filter(|e| e.kind == "gap")
                .count();
            ui.label(format!(
                "Recording locally · {} saved revisions · {gaps} gaps · {} edits awaiting save",
                s.journal.revisions.len() - 1,
                s.pending.len()
            ));
            let mut counts = BTreeMap::new();
            for event in s.journal.revisions.iter().flat_map(|r| &r.events) {
                *counts.entry(event.kind.as_str()).or_insert(0usize) += event.added.unwrap_or(0);
            }
            ui.label(format!(
                "Saved character additions · {} typed · {} pasted · {} other input · {} restored",
                counts.get("typed").unwrap_or(&0),
                counts.get("pasted").unwrap_or(&0),
                counts.get("unknown").unwrap_or(&0),
                counts.get("restored").unwrap_or(&0)
            ));
            ui.weak("These counts include edits later removed. Existing text is excluded. A gap marks changes outside recording. This history has no independent timestamps yet.");
            ui.label("Save the book before pausing to keep pending edits. Resuming marks a gap.");
            if ui.button("Pause recording").clicked() {
                if fs::remove_file(s.file.with_extension("on")).is_err() {
                    self.error = Some(STORAGE);
                } else if let Some(mut s) = self.session.take() {
                    s.journal.paused = true;
                    self.error = s.persist().err();
                }
            }
        } else {
            ui.label("Record edit counts and input sources when this book is saved. Existing text starts as a baseline. Wordmill adds a random ID to the book and resumes automatically on this device at this location.");
            ui.label("Only use sample books. The encrypted journal stays on this device outside Cloud backups. Losing the device key loses the history. No text, keystrokes or clipboard contents are stored in the journal. No witness submissions yet.");
            if ui
                .button("Enable or resume recording for this book")
                .clicked()
            {
                let new = book.recording_id.is_none();
                match self.enable(&scope, path, book) {
                    Ok(()) => *dirty |= new,
                    Err(e) => self.error = Some(e),
                }
            }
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
}
