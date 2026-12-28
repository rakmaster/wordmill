//! OMP 0.1 draft checkpoints. Only a salted commitment and chain coordinates
//! cross the witness boundary. Only chosen openings leave the encrypted journal on export.
mod delivery;
use super::*;
use chrono::{DateTime, Utc};
use ring::signature::{ED25519, UnparsedPublicKey};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

const ISSUER: &str = "https://manuscriptwitness.org";
const KID: &str = "8230c23b28fb3ea74d159f8b23167d60";
const KEY_PIN: &str = "511ut0sqasV7x7VlcpPSF4gjwgMpbD1mwbzKWAoWWdU";
const INVALID_RECEIPT: &str =
    "Receipt verification failed. Submissions stopped. Keep this history for review.";
const RETRY: &str = "Witness unavailable. The checkpoint is queued for retry.";
const CONFLICT: &str =
    "Witness history diverged. Submissions stopped. Keep both copies for review.";
const PERIOD: i64 = 900;
const MAX_RECEIPTS: usize = 10000;
fn binary(s: &str, n: usize) -> bool {
    B64.decode(s).is_ok_and(|b| b.len() == n)
}
fn nullable<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    Option::<String>::deserialize(d)
}

// Field order is the canonical ASCII key order. The only wire scalars are
// validated ASCII strings, null and nonnegative safe integers.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Opening {
    file_hash: String,
    kind: String,
    nonce: String,
    project: String,
    seq: u64,
    stats: (),
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    commitment: String,
    issuer: String,
    kid: String,
    #[serde(deserialize_with = "nullable")]
    previous: Option<String>,
    project: String,
    received: String,
    seq: u64,
    version: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    body: Body,
    sig: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Accepted {
    opening: Opening,
    receipt: Receipt,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Chain {
    project: Option<String>,
    accepted: Vec<Accepted>,
    pending: Option<Opening>,
    latest: Option<String>,
    blocked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delivery: Option<delivery::Delivery>,
}
fn tagged(tag: &str, value: &impl Serialize) -> Result<Vec<u8>> {
    let mut data = format!("omp/0.1/{tag}\0").into_bytes();
    serde_json::to_writer(&mut data, value).map_err(|_| INVALID_RECEIPT)?;
    Ok(data)
}
fn previous(last: Option<&Accepted>) -> Result<Option<String>> {
    last.map(|x| tagged("receipt", &x.receipt).map(|data| hash(&data)))
        .transpose()
}
fn check_opening(o: &Opening, project: Option<&str>, seq: usize) -> Result<()> {
    if Some(o.project.as_str()) != project
        || o.seq != seq as u64
        || !matches!(o.kind.as_str(), "draft" | "export")
        || !binary(&o.nonce, 32)
        || !binary(&o.file_hash, 32)
    {
        return Err(INVALID_RECEIPT);
    }
    Ok(())
}
fn verify(o: &Opening, r: &Receipt, last: Option<&Accepted>, pin: &str, kid: &str) -> Result<()> {
    let b = &r.body;
    let time = DateTime::parse_from_rfc3339(&b.received).map_err(|_| INVALID_RECEIPT)?;
    if b.received.len() != 20
        || !b.received.ends_with('Z')
        || b.received.starts_with("0000")
        || time.format("%Y-%m-%dT%H:%M:%SZ").to_string() != b.received
        || b.version != "0.1"
        || b.issuer != ISSUER
        || b.kid != kid
        || b.project != o.project
        || b.seq != o.seq
        || b.previous != previous(last)?
        || b.commitment != hash(&tagged("checkpoint", o)?)
        || last.is_some_and(|p| p.receipt.body.received > b.received)
    {
        return Err(INVALID_RECEIPT);
    }
    let key = B64.decode(pin).map_err(|_| INVALID_RECEIPT)?;
    let sig = B64.decode(&r.sig).map_err(|_| INVALID_RECEIPT)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&tagged("body", b)?, &sig)
        .map_err(|_| INVALID_RECEIPT)
}
impl Chain {
    pub(super) fn validate(&self) -> Result<()> {
        if self.project.as_ref().is_some_and(|p| !valid_id(p))
            || self.latest.as_ref().is_some_and(|h| !binary(h, 32))
            || self.accepted.len() > MAX_RECEIPTS
        {
            return Err(INVALID_RECEIPT);
        }
        self.validate_delivery()?;
        let mut last = None;
        for (i, a) in self.accepted.iter().enumerate() {
            check_opening(&a.opening, self.project.as_deref(), i + 1)?;
            verify(&a.opening, &a.receipt, last, KEY_PIN, KID)?;
            last = Some(a);
        }
        if let Some(o) = &self.pending {
            check_opening(o, self.project.as_deref(), self.accepted.len() + 1)?
        }
        Ok(())
    }
    pub(super) fn cache_tag(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}",
            self.delivery.is_some(),
            self.accepted.len(),
            self.project.as_deref().unwrap_or(""),
            self.pending.as_ref().map_or("", |o| &o.nonce),
            self.latest.as_deref().unwrap_or("")
        )
    }
    fn queue(&mut self, digest: String) {
        let prior = self
            .pending
            .as_ref()
            .or_else(|| self.accepted.last().map(|a| &a.opening));
        self.latest = (!prior.is_some_and(|o| o.file_hash == digest)).then_some(digest);
    }
    fn prepare(&mut self, now: i64) -> Result<Option<serde_json::Value>> {
        if self.blocked || self.accepted.len() >= MAX_RECEIPTS {
            return Ok(None);
        }
        self.prepare_delivery()?;
        if self.pending.is_none() {
            let Some(digest) = &self.latest else {
                return Ok(None);
            };
            let Some(project) = &self.project else {
                return Ok(Some(serde_json::json!({})));
            };
            if let Some(last) = self.accepted.last() {
                let t = DateTime::parse_from_rfc3339(&last.receipt.body.received)
                    .map_err(|_| INVALID_RECEIPT)?;
                if now < t.timestamp() + PERIOD {
                    return Ok(None);
                }
            }
            self.pending = Some(Opening {
                file_hash: digest.clone(),
                kind: "draft".into(),
                nonce: B64.encode(vault::random(32)?),
                project: project.clone(),
                seq: self.accepted.len() as u64 + 1,
                stats: (),
            });
            self.latest = None;
        }
        let o = self.pending.as_ref().ok_or(INVALID_RECEIPT)?;
        Ok(Some(
            serde_json::json!({"commitment":hash(&tagged("checkpoint",o)?),"previous":previous(self.accepted.last())?,"project":o.project,"seq":o.seq}),
        ))
    }
    fn apply(&mut self, data: &[u8], pin: &str, kid: &str) -> Result<()> {
        if self.project.is_none() {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Project {
                project: String,
            }
            let p: Project = serde_json::from_slice(data).map_err(|_| INVALID_RECEIPT)?;
            if !valid_id(&p.project) {
                return Err(INVALID_RECEIPT);
            }
            self.project = Some(p.project);
        } else {
            let receipt: Receipt = serde_json::from_slice(data).map_err(|_| INVALID_RECEIPT)?;
            let opening = self.pending.as_ref().ok_or(INVALID_RECEIPT)?;
            verify(opening, &receipt, self.accepted.last(), pin, kid)?;
            self.accepted.push(Accepted {
                opening: opening.clone(),
                receipt,
            });
            self.pending = None;
        }
        Ok(())
    }
}

pub(crate) struct Access {
    pub export: bool,
    pub token: String,
    pub workspace: String,
}
impl Access {
    fn post(self, request: serde_json::Value) -> Result<Vec<u8>> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(25)))
            .build()
            .into();
        let mut response=agent.post("https://cloud.wordmill.app/api/witness").send_json(serde_json::json!({"access":self.token,"workspace":self.workspace,"request":request})).map_err(|_|RETRY)?;
        match response.status().as_u16() {
            200 => response
                .body_mut()
                .with_config()
                .limit(2048)
                .read_to_vec()
                .map_err(|_| INVALID_RECEIPT),
            409 => Err(CONFLICT),
            404 => Err("Witness project unavailable. Check the preview setup."),
            403 | 401 => Err("Refresh your subscription to retry the checkpoint."),
            _ => Err(RETRY),
        }
    }
}
#[derive(Default)]
pub(super) struct Worker {
    options: delivery::Options,
    pub(super) enabled: bool,
    pub(super) covered: bool,
    rx: Option<mpsc::Receiver<Result<Vec<u8>>>>,
    next: Option<Instant>,
    message: Option<&'static str>,
}
// Derive a retry identifier without disclosing the private journal ID.
fn creation_request(history: &str) -> serde_json::Value {
    let value = digest(
        &SHA256,
        format!("wordmill/witness/create/v1\0{history}").as_bytes(),
    );
    serde_json::json!({"create":B64.encode(&value.as_ref()[..16])})
}
impl Session {
    pub(super) fn checkpoint_save(&mut self, book: &Book) -> Result<()> {
        if self.worker.enabled && self.worker.covered {
            let raw = Zeroizing::new(serde_json::to_vec_pretty(book).map_err(|_| STORAGE)?);
            self.journal
                .witness
                .get_or_insert_default()
                .queue(hash(&raw));
        }
        Ok(())
    }
    fn pump(&mut self, ctx: &egui::Context, access: Option<Access>) -> Result<bool> {
        let mut changed = false;
        if let Some(rx) = &self.worker.rx {
            let result = match rx.try_recv() {
                Ok(data) => data.and_then(|bytes| {
                    self.journal
                        .witness
                        .as_mut()
                        .ok_or(INVALID_RECEIPT)?
                        .apply(&bytes, KEY_PIN, KID)
                }),
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(_) => Err(RETRY),
            };
            self.worker.rx = None;
            self.worker.message = result.err();
            match result {
                Ok(()) => {
                    self.persist()?;
                    changed = true;
                }
                Err(INVALID_RECEIPT | CONFLICT) => {
                    self.journal
                        .witness
                        .as_mut()
                        .ok_or(INVALID_RECEIPT)?
                        .blocked = true;
                    self.persist()?;
                    return Ok(true);
                }
                Err(_) => self.worker.next = Some(Instant::now() + Duration::from_secs(300)),
            }
        }
        let Some(access) = access else {
            return Ok(changed);
        };
        if !self.worker.enabled || self.worker.next.is_some_and(|t| Instant::now() < t) {
            return Ok(changed);
        }
        let Some(chain) = self.journal.witness.as_mut() else {
            return Ok(changed);
        };
        if !access.export && chain.delivering() {
            return Ok(changed);
        }
        let Some(request) = chain.prepare(Utc::now().timestamp())? else {
            return Ok(changed);
        };
        let request = if chain.project.is_none() {
            creation_request(&self.journal.history)
        } else {
            request
        };
        // No request leaves until the exact opening is durably encrypted.
        self.persist()?;
        let (tx, rx) = mpsc::channel();
        self.worker.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(access.post(request));
            ctx.request_repaint();
        });
        Ok(true)
    }
    pub(super) fn witness_status(&self, ui: &mut egui::Ui) {
        if !self.worker.enabled {
            return;
        }
        let chain = self.journal.witness.as_ref();
        let text = if chain.is_some_and(|c| c.blocked) {
            "Witness stopped"
        } else if !self.worker.covered {
            "Witness paused"
        } else if self.worker.rx.is_some()
            || chain.is_some_and(|c| c.pending.is_some() || c.latest.is_some())
        {
            "Witness pending"
        } else if chain.is_some_and(|c| !c.accepted.is_empty()) {
            "Receipt verified"
        } else {
            "Witness on"
        };
        ui.label(text)
            .on_hover_text("Signed draft checkpoints · Settings → Wordmill Cloud");
    }
    pub(super) fn witness_ui(&mut self, ui: &mut egui::Ui, covered: bool) -> Result<()> {
        if !covered && !self.worker.enabled && self.journal.witness.is_none() {
            return Ok(());
        }
        let latest = self
            .journal
            .witness
            .as_ref()
            .and_then(|c| c.accepted.last());
        if let Some(last) = latest {
            crate::cloud_style::status(
                ui,
                true,
                &format!(
                    "Last signed checkpoint  ·  {}",
                    crate::cloud_style::date(&last.receipt.body.received)
                ),
            );
        }
        if !self.worker.enabled && covered {
            ui.label("Wordmill is recording locally. Turn on signed checkpoints to give agents and publishers independent evidence of when each draft existed.");
        } else if latest.is_none() && self.worker.enabled && covered {
            ui.label("Waiting for the first signed checkpoint. Save your changes to begin.");
        }
        let mut enabled = self.worker.enabled;
        if ui
            .add_enabled(
                covered || enabled,
                egui::Checkbox::new(
                    &mut enabled,
                    egui::RichText::new("Automatically request signed checkpoints").strong(),
                ),
            )
            .changed()
        {
            let marker = self.file.with_extension("witness");
            if enabled {
                crate::backups::store(&marker, b"1").map_err(|_| STORAGE)?
            } else {
                fs::remove_file(marker).map_err(|_| STORAGE)?
            }
            self.worker.enabled = enabled;
            self.worker.covered = covered;
        }
        ui.weak(
            "Only a digital fingerprint goes to Manuscript Witness. Your manuscript stays private.",
        );
        if let Some(c) = &self.journal.witness {
            if c.blocked {
                ui.label("Stopped. Keep this history and contact support before continuing.");
            } else if c.accepted.len() >= MAX_RECEIPTS {
                ui.label("Preview checkpoint limit reached.");
            } else if self.worker.rx.is_some() {
                ui.label("Requesting a signed checkpoint…");
            } else if c.pending.is_some() || c.latest.is_some() {
                ui.label(if enabled {
                    "Checkpoint pending. Keep this book open to submit."
                } else {
                    "Checkpoint paused. Enabling submissions again will retry pending work."
                });
            }
        }
        if !covered {
            ui.label("Witness coverage unavailable.");
        }
        if let Some(m) = self.worker.message {
            ui.label(m);
        }
        Ok(())
    }
}
impl Recorder {
    pub(crate) fn witness_coverage(&mut self, covered: bool) {
        if let Some(s) = self.session.as_mut() {
            s.worker.covered = covered;
        }
    }
    pub(crate) fn witness_tick(
        &mut self,
        ctx: &egui::Context,
        cloud: &crate::cloud::Cloud,
    ) -> bool {
        let Some(s) = self.session.as_mut() else {
            return false;
        };
        let access = cloud.witness_access();
        s.worker.covered = access.is_some();
        if !s.worker.enabled && s.worker.rx.is_none() {
            return false;
        }
        match s.pump(ctx, access) {
            Ok(changed) => changed,
            Err(e) => {
                self.session = None;
                self.error = Some(e);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    // Produced by signer/lib/omp.js issueReceipt with a disposable Ed25519 key.
    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../tests/fixtures/omp-witness.json")).unwrap()
    }
    #[test]
    fn stable_private_project_retry_id() {
        let journal = id().unwrap();
        let request = creation_request(&journal);
        assert_eq!(request, creation_request(&journal));
        assert_ne!(request, creation_request(&id().unwrap()));
        assert_ne!(request["create"], journal);
        assert!(binary(request["create"].as_str().unwrap(), 16));
    }
    #[test]
    fn issuer_interop_and_exact_retry() {
        let f = fixture();
        let mut c = Chain::default();
        c.queue(hash(b"draft1"));
        assert_eq!(c.prepare(0).unwrap(), Some(json!({})));
        c.apply(
            serde_json::to_vec(&json!({"project":f["project"]}))
                .unwrap()
                .as_slice(),
            KEY_PIN,
            KID,
        )
        .unwrap();
        for sample in f["examples"].as_array().unwrap() {
            c.pending = Some(serde_json::from_value(sample["opening"].clone()).unwrap());
            c.latest = None;
            let wire = c.prepare(0).unwrap().unwrap();
            assert_eq!(wire, sample["request"]);
            c = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
            assert_eq!(c.prepare(100).unwrap(), Some(wire));
            let response = serde_json::to_vec(&sample["receipt"]).unwrap();
            assert!(c.apply(&response, KEY_PIN, KID).is_err());
            let mut bad = sample["receipt"].clone();
            bad["body"]["received"] = json!("2026-12-21T12:59:00Z");
            let pin = f["key"].as_str().unwrap();
            let kid = f["kid"].as_str().unwrap();
            assert!(
                c.apply(&serde_json::to_vec(&bad).unwrap(), pin, kid)
                    .is_err()
            );
            assert!(c.pending.is_some());
            c.apply(&response, pin, kid).unwrap();
            assert!(c.pending.is_none());
        }
        assert_eq!(c.accepted.len(), 2);
        let t = DateTime::parse_from_rfc3339("2026-12-21T12:15:00Z")
            .unwrap()
            .timestamp();
        c.queue(hash(b"draft2"));
        assert!(c.prepare(t + 900).unwrap().is_none());
        c.queue(hash(b"draft3"));
        assert!(c.prepare(t + 899).unwrap().is_none());
        let wire = c.prepare(t + 900).unwrap().unwrap();
        assert_eq!(wire["seq"], 3);
        c.queue(hash(b"draft4"));
        assert_eq!(c.prepare(t + 901).unwrap().unwrap(), wire);
        c.blocked = true;
        assert!(c.prepare(t + 999).unwrap().is_none());
    }
    #[test]
    fn saved_book_hash_is_private_and_retry_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        book.title = "Private test title".into();
        let mut r = Recorder::test_session(&book, dir.path());
        let s = r.session.as_mut().unwrap();
        s.save(&book).unwrap();
        assert!(s.journal.witness.is_none());
        s.worker.enabled = true;
        s.worker.covered = true;
        s.worker.covered = false;
        s.save(&book).unwrap();
        assert!(s.journal.witness.is_none());
        s.worker.covered = true;
        let path = dir.path().join("test.novel");
        crate::model::write_book_file(&path, &book).unwrap();
        s.save(&book).unwrap();
        let c = s.journal.witness.as_mut().unwrap();
        c.project = Some(id().unwrap());
        let request = c.prepare(0).unwrap().unwrap();
        let o = c.pending.as_ref().unwrap();
        assert_eq!(o.file_hash, hash(&fs::read(path).unwrap()));
        assert_eq!(request.as_object().unwrap().len(), 4);
        for secret in [&o.nonce, &o.file_hash, &book.title] {
            assert!(!request.to_string().contains(secret));
        }
        s.persist().unwrap();
        let mut recovered = Journal::read(&s.file, &s.key).unwrap().witness.unwrap();
        assert_eq!(recovered.prepare(0).unwrap().unwrap(), request);
        let retry = snapshot_at(&s.file, &book, None, || Ok(s.key.clone()))
            .unwrap()
            .unwrap();
        let j: Journal = serde_json::from_slice(&retry.bytes).unwrap();
        assert_eq!(j.witness.unwrap().prepare(0).unwrap().unwrap(), request);
    }
    #[test]
    fn invalid_receipt_and_conflict_stop_the_queue() {
        for response in [Ok(b"{}".to_vec()), Err(CONFLICT)] {
            let dir = tempfile::tempdir().unwrap();
            let book = Book::default();
            let mut r = Recorder::test_session(&book, dir.path());
            let s = r.session.as_mut().unwrap();
            s.worker.enabled = true;
            s.worker.covered = true;
            s.save(&book).unwrap();
            let c = s.journal.witness.as_mut().unwrap();
            c.project = Some(id().unwrap());
            c.prepare(0).unwrap();
            let (tx, rx) = mpsc::channel();
            tx.send(response).unwrap();
            s.worker.rx = Some(rx);
            assert!(s.pump(&egui::Context::default(), None).unwrap());
            let chain = Journal::read(&s.file, &s.key).unwrap().witness.unwrap();
            assert!(chain.blocked && chain.pending.is_some() && chain.accepted.is_empty());
        }
    }
}
