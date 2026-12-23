//! A frozen disclosure survives retries, later edits and application restarts.
use super::*;
use std::io::{Cursor, Write};

#[derive(Default)]
pub(super) struct Options {
    history: bool,
    activity: bool,
    message: Option<&'static str>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Delivery {
    start: usize,
    created: String,
    // In commitment order, ending with the exact Word export.
    parts: Vec<String>,
}
const BAD: &str = "The publisher package could not be verified. Keep this history for review.";
const NAMES: [&str; 3] = ["activity.json", "history.json", "manuscript.docx"];
impl Delivery {
    fn freeze(j: &Journal, doc: &[u8], created: String, opts: &Options) -> Result<Self> {
        let c = j.witness.as_ref().ok_or(BAD)?;
        let mut parts = vec![];
        if opts.history {
            let history=serde_json::to_vec(&serde_json::json!({"version":"omp-history/1","history":j.history,"project":c.project,"export_hash":hash(doc),"head":j.revisions.last().ok_or(BAD)?.id,"revisions":j.revisions})).map_err(|_|BAD)?;
            if opts.activity && !j.sessions.is_empty() {
                parts.push(B64.encode(j.activity_bytes(&history)?));
            }
            parts.push(B64.encode(history));
        }
        parts.push(B64.encode(doc));
        if c.accepted.len() + parts.len() > MAX_RECEIPTS {
            return Err("The checkpoint limit for this book has been reached.");
        }
        Ok(Self {
            start: c.accepted.len(),
            created,
            parts,
        })
    }
    fn end(&self) -> usize {
        self.start + self.parts.len()
    }
    fn commitment_input(&self, i: usize) -> Result<(String, &'static str)> {
        let raw = Zeroizing::new(B64.decode(&self.parts[i - self.start]).map_err(|_| BAD)?);
        Ok((
            hash(&raw),
            if i + 1 == self.end() {
                "export"
            } else {
                "draft"
            },
        ))
    }
}
impl Chain {
    pub(super) fn delivering(&self) -> bool {
        self.delivery
            .as_ref()
            .is_some_and(|d| self.accepted.len() < d.end())
    }
    pub(super) fn validate_delivery(&self) -> Result<()> {
        let Some(d) = &self.delivery else {
            return Ok(());
        };
        if d.start == 0
            || d.start > self.accepted.len()
            || !(1..=3).contains(&d.parts.len())
            || d.end() > MAX_RECEIPTS
        {
            return Err(BAD);
        }
        for (i, o) in self
            .accepted
            .iter()
            .map(|a| &a.opening)
            .chain(self.pending.iter())
            .enumerate()
            .take(d.end())
            .skip(d.start)
        {
            let (digest, kind) = d.commitment_input(i)?;
            if digest != o.file_hash || kind != o.kind {
                return Err(BAD);
            }
        }
        Ok(())
    }
    pub(super) fn prepare_delivery(&mut self) -> Result<()> {
        if self.pending.is_none() && self.delivering() {
            let (file_hash, kind) = self
                .delivery
                .as_ref()
                .ok_or(BAD)?
                .commitment_input(self.accepted.len())?;
            self.pending = Some(Opening {
                file_hash,
                kind: kind.into(),
                project: self.project.clone().ok_or(BAD)?,
                seq: self.accepted.len() as u64 + 1,
                nonce: B64.encode(vault::random(32)?),
                stats: (),
            });
        }
        Ok(())
    }
    fn archive(&self, pin: &str, kid: &str) -> Result<Vec<u8>> {
        self.validate_delivery()?;
        let d = self.delivery.as_ref().ok_or(BAD)?;
        let prefix = self.accepted.get(..d.end()).ok_or(BAD)?;
        let receipts: Vec<_> = prefix.iter().map(|a| &a.receipt).collect();
        let openings: Vec<_> = prefix[d.start..].iter().map(|a| &a.opening).collect();
        let evidence=serde_json::to_vec(&serde_json::json!({"receipts":receipts,"openings":openings,"timestamps":[],"version":"0.1"})).map_err(|_|BAD)?;
        let pins = serde_json::to_vec(
            &serde_json::json!({"issuer":ISSUER,"keys":[{"kid":kid,"key":pin}]}),
        )
        .map_err(|_| BAD)?;
        let files = d
            .parts
            .iter()
            .rev()
            .map(|s| B64.decode(s).map_err(|_| BAD))
            .collect::<Result<Vec<_>>>()?;
        omp_verify::verify_with_activity(
            &evidence,
            files[0].as_slice(),
            &pins,
            files.get(1).map(Vec::as_slice),
            files.get(2).map(Vec::as_slice),
        )
        .map_err(|_| BAD)?;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mut add = |name: &str, bytes: &[u8]| -> Result<()> {
            zip.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .map_err(|_| BAD)?;
            zip.write_all(bytes).map_err(|_| BAD)
        };
        for (name, data) in NAMES.iter().rev().zip(&files) {
            add(name, data)?;
        }
        add("evidence.json", &evidence)?;
        let mut note = String::from(
            "Wordmill manuscript submission\n\nKeep the original files together. Verify before editing or resaving the Word document. Work on a copy for comments.\n\nOffline verification with the OMP reference verifier requires independently trusted issuer keys. Run in the extracted folder\n\nomp-verify evidence.json manuscript.docx --pins trusted-keys.json",
        );
        if files.len() > 1 {
            note.push_str(" --history history.json");
        }
        if files.len() > 2 {
            note.push_str(" --activity activity.json");
        }
        note.push_str("\n\nThe final receipt binds this exact file. Prior receipt dates show when commitments were received. Edit counts and session dates, if included, come from the app and are bound at export.\n\nFor hosted review, get author permission to upload the readable files. In Manuscript Witness choose New submission and select the extracted Wordmill files. Review the credit cost and retention before confirming.\n");
        add("README.txt", note.as_bytes())?;
        Ok(zip.finish().map_err(|_| BAD)?.into_inner())
    }
}
impl Recorder {
    pub fn delivery_ui(&mut self, ui: &mut egui::Ui, book: &Book, dirty: bool) -> bool {
        let Some(s) = self.session.as_mut() else {
            return false;
        };
        let mut changed = false;
        ui.collapsing("Send a manuscript to an agent or publisher", |ui| {
            match s.publisher(ui, book, dirty) {
                Ok(b) => changed = b,
                Err(e) => s.worker.options.message = Some(e),
            }
            if let Some(m) = s.worker.options.message {
                ui.label(m);
            }
        });
        changed
    }
}
impl Session {
    fn set_delivery(&mut self, d: Option<Delivery>) -> Result<bool> {
        let old = std::mem::replace(&mut self.journal.witness.as_mut().ok_or(BAD)?.delivery, d);
        if let Err(e) = self.journal.encode().and_then(|bytes| {
            if bytes.len() + 8192 > LIMIT && old.is_none() {
                Err("Package too large for local history. Try without edit history.")
            } else {
                self.persist()
            }
        }) {
            self.journal.witness.as_mut().ok_or(BAD)?.delivery = old;
            return Err(e);
        }
        self.worker.options = Options::default();
        self.worker.next = None;
        Ok(true)
    }
    fn publisher(&mut self, ui: &mut egui::Ui, book: &Book, dirty: bool) -> Result<bool> {
        let Some(c) = self
            .journal
            .witness
            .as_ref()
            .filter(|c| !c.accepted.is_empty())
        else {
            ui.label("Turn on signed checkpoints and save your book. Wait for the first receipt.");
            return Ok(false);
        };
        if let Some(d) = &c.delivery {
            ui.label(format!(
                "Saved copy from {} · {}",
                d.created,
                NAMES[3 - d.parts.len()..].join(", ")
            ));
            if c.delivering() {
                ui.label("Waiting for signed receipts. Keep signed checkpoints on and Wordmill connected.");
                return Ok(false);
            }
            ui.label("Save the ZIP and send it privately. Anyone with the ZIP can read your manuscript. Later edits are separate.");
            if d.end() > 512
                || d.parts.iter().map(String::len).sum::<usize>() * 3 / 4 + d.end() * 600
                    >= 4 * 1024 * 1024
            {
                ui.label(
                    "This package may exceed the hosted review limits. Use offline verification.",
                );
            }
            if ui.button("Verify and save ZIP…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_file_name("submission.zip")
                    .add_filter("ZIP", &["zip"])
                    .save_file()
            {
                let bytes = Zeroizing::new(c.archive(KEY_PIN, KID)?);
                vault::write_new(&path, &bytes)
                    .map_err(|_| "Choose a new filename in a writable folder.")?;
                self.worker.options.message =
                    Some("Verified and saved. Nothing was sent to a publisher.");
            }
            if ui.button("Remove prepared copy to start another").clicked() {
                return self.set_delivery(None);
            }
            return Ok(false);
        }
        if !self.worker.enabled || c.blocked || c.pending.is_some() || self.worker.rx.is_some() {
            ui.label("Signed checkpoints must be on and the current request finished.");
            return Ok(false);
        }
        if dirty
            || !self.pending.is_empty()
            || self.journal.fingerprint != fingerprint(&bodies(book))
        {
            ui.label("Save your book first.");
            return Ok(false);
        }
        ui.label("Make a readable Word document with your byline and signed evidence. The recipient sees all checkpoint dates. Earlier drafts and your contact settings stay private.");
        let opts = &mut self.worker.options;
        ui.checkbox(
            &mut opts.history,
            "Include revision counts, input sources and gaps",
        );
        if opts.history && !self.journal.sessions.is_empty() {
            ui.checkbox(
                &mut opts.activity,
                format!(
                    "Include {} sessions with dates and active minutes",
                    self.journal.sessions.len()
                ),
            );
        } else {
            opts.activity = false;
        }
        ui.label("Only commitments go to the signing service. The prepared copy stays in your encrypted history and any Cloud backups. You choose who gets the ZIP.");
        if ui.button("Prepare and request signatures").clicked() {
            let created = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
            let doc = Zeroizing::new(
                crate::docx::build(book, &crate::contact::Contact::default(), &created)
                    .map_err(|_| BAD)?,
            );
            self.journal.validate()?;
            let d = Delivery::freeze(&self.journal, &doc, created, opts)?;
            self.break_stream();
            return self.set_delivery(Some(d));
        }
        Ok(false)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    #[test]
    fn portable_disclosures() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[42; 32]).unwrap();
        let pin = B64.encode(key.public_key().as_ref());
        let kid = "test";
        let sign = |c: &mut Chain| {
            let request = c.prepare(0).unwrap().unwrap();
            *c = serde_json::from_slice(&serde_json::to_vec(c).unwrap()).unwrap();
            assert_eq!(request, c.prepare(0).unwrap().unwrap());
            let o = c.pending.as_ref().unwrap();
            let body = Body {
                commitment: hash(&tagged("checkpoint", o).unwrap()),
                issuer: ISSUER.into(),
                kid: kid.into(),
                previous: previous(c.accepted.last()).unwrap(),
                project: o.project.clone(),
                received: "2026-12-21T12:00:00Z".into(),
                seq: o.seq,
                version: "0.1".into(),
            };
            let sig = B64.encode(key.sign(&tagged("body", &body).unwrap()));
            c.apply(
                &serde_json::to_vec(&Receipt { body, sig }).unwrap(),
                &pin,
                kid,
            )
            .unwrap();
        };
        let mut j = Journal::baseline(&Bodies::new()).unwrap();
        let mut c = Chain {
            project: Some(id().unwrap()),
            ..Default::default()
        };
        c.queue(hash(b"private"));
        sign(&mut c);
        j.witness = Some(c);
        let mut book = Book::default();
        book.roots[0].body = "x".into();
        j.append(
            &bodies(&book),
            vec![Edit {
                kind: "typed".into(),
                added: Some(1),
                removed: Some(0),
            }],
        )
        .unwrap();
        j.sessions = serde_json::from_value(
            serde_json::json!([{"day":"2026-12-20","minutes":1,"revisions":[j.revisions[1].id]}]),
        )
        .unwrap();
        let doc = crate::docx::build(&book, &Default::default(), "2026-12-21T12:00:00Z").unwrap();
        for n in 1..=3 {
            let mut c = j.witness.clone().unwrap();
            c.delivery = Some(
                Delivery::freeze(
                    &j,
                    &doc,
                    "today".into(),
                    &Options {
                        history: n >= 2,
                        activity: n == 3,
                        message: None,
                    },
                )
                .unwrap(),
            );
            c.queue(hash(b"later"));
            for _ in 0..n {
                assert!(c.archive(&pin, kid).is_err());
                sign(&mut c);
            }
            assert!(c.latest.is_some());
            let bytes = c.archive(&pin, kid).unwrap();
            if let Some(dir) = std::env::var_os("WORDMILL_FIXTURE_DIR") {
                fs::write(Path::new(&dir).join(format!("{n}.zip")), &bytes).unwrap();
            }
            let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            assert_eq!(zip.len(), n + 2);
            let data: serde_json::Value =
                serde_json::from_reader(zip.by_name("evidence.json").unwrap()).unwrap();
            assert_eq!(data["openings"].as_array().unwrap().len(), n);
            assert_eq!(data["openings"][0]["seq"], 2);
            *c.delivery.as_mut().unwrap().parts.last_mut().unwrap() = B64.encode(b"changed");
            assert!(c.archive(&pin, kid).is_err());
        }
    }
}
