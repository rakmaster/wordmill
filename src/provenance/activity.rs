//! S1 capture for a single local editing stream. Only Row is persisted.
use super::*;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use std::time::{Duration, Instant};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Row {
    day: String,
    minutes: u16,
    revisions: Vec<String>,
}

#[derive(Clone, Copy)]
struct Sample {
    utc: DateTime<Utc>,
    instant: Instant,
}
impl Sample {
    fn now() -> Self {
        Self {
            utc: Utc::now(),
            instant: Instant::now(),
        }
    }
    fn reliable(self, previous: Option<Self>) -> bool {
        if !(1..=9999).contains(&self.utc.year()) {
            return false;
        }
        let Some(p) = previous else { return true };
        let Ok(wall) = (self.utc - p.utc).to_std() else {
            return false;
        };
        let Some(elapsed) = self.instant.checked_duration_since(p.instant) else {
            return false;
        };
        // A sleep or clock correction can make the two clocks disagree.
        wall.abs_diff(elapsed) <= Duration::from_secs(2)
    }
}

#[derive(Clone, Default)]
pub(super) struct Capture {
    pub(super) enabled: bool,
    previous: Option<Sample>,
    minutes: u16,
    row: Option<usize>,
    pub(super) staged: bool,
}

impl Capture {
    fn close(&mut self) {
        self.previous = None;
        self.minutes = 0;
        self.row = None;
    }
    pub(super) fn flush(
        &mut self,
        j: &mut Journal,
        current: &Bodies,
        pending: &mut Vec<Edit>,
    ) -> Result<()> {
        if pending.is_empty() {
            return Ok(());
        }
        j.append(current, std::mem::take(pending))?;
        self.staged = true;
        if let Some(last) = self.previous.filter(|_| self.minutes > 0) {
            let i = *self.row.get_or_insert_with(|| {
                j.sessions.push(Row {
                    day: last.utc.date_naive().to_string(),
                    minutes: 0,
                    revisions: vec![],
                });
                j.sessions.len() - 1
            });
            j.sessions[i].minutes = self.minutes;
            j.sessions[i]
                .revisions
                .push(j.revisions.last().ok_or(INVALID)?.id.clone());
        }
        Ok(())
    }
}

impl Session {
    fn record_at(&mut self, edit: Edit, now: Sample) -> Result<()> {
        if self.capture.enabled {
            let prev = self.capture.previous;
            let reliable = now.reliable(prev);
            let boundary = !reliable
                || self.capture.minutes == 0
                || prev.is_some_and(|p| {
                    now.instant.saturating_duration_since(p.instant) >= Duration::from_secs(900)
                        || now.utc.date_naive() != p.utc.date_naive()
                });
            if boundary {
                self.flush_edits()?;
                self.capture.close();
            }
            if reliable
                && (boundary
                    || prev.is_none_or(|p| {
                        p.utc.timestamp().div_euclid(60) != now.utc.timestamp().div_euclid(60)
                    }))
            {
                self.capture.minutes += 1;
            }
            self.capture.previous = Some(now);
        }
        self.pending.push(edit);
        Ok(())
    }
    pub(super) fn record(&mut self, edit: Edit) -> Result<()> {
        if !self.capture.enabled {
            self.pending.push(edit);
            return Ok(());
        }
        self.record_at(edit, Sample::now())
    }
    pub(super) fn flush_edits(&mut self) -> Result<()> {
        self.capture
            .flush(&mut self.journal, &self.current, &mut self.pending)
    }
    pub(super) fn break_stream(&mut self) {
        self.capture.close();
    }
    pub(super) fn pause(&mut self) -> Result<()> {
        self.flush_edits()?;
        self.journal.paused = true;
        self.persist()
    }
    fn set_activity(&mut self, on: bool) -> Result<()> {
        self.flush_edits()?;
        let marker = self.file.with_extension("s1");
        if on {
            crate::backups::store(&marker, b"1").map_err(|_| STORAGE)?;
        } else {
            fs::remove_file(marker).map_err(|_| STORAGE)?;
        }
        self.break_stream();
        self.capture.enabled = on;
        Ok(())
    }
    pub(super) fn activity_ui(&mut self, ui: &mut egui::Ui) -> Result<()> {
        ui.separator();
        let mut enabled = self.capture.enabled;
        if ui
            .checkbox(
                &mut enabled,
                "Record writing sessions for this book (OMP S1)",
            )
            .changed()
        {
            self.set_activity(enabled)?;
        }
        ui.weak("Keeps UTC dates and counts of minutes with body edits. Dates can reveal writing routines. Includes these summaries in encrypted Cloud backups when enabled. Sharing is separate.");
        if self.capture.previous.is_some() && self.capture.minutes == 0 {
            ui.label("Clock change detected. Affected edits are retained without session dates.");
        }
        if self.journal.sessions.is_empty() {
            ui.label("No session dates recorded yet. Save after editing to update activity.");
        } else {
            ui.collapsing("Review recorded activity", |ui| self.journal.summary(ui));
        }
        Ok(())
    }
}

fn eligible(r: &Revision) -> bool {
    r.events.iter().any(|e| e.kind != "gap")
}
impl Journal {
    pub(super) fn validate_sessions(&self) -> Result<()> {
        if self.sessions.is_empty() {
            return Ok(());
        }
        let positions: std::collections::HashMap<_, _> = self
            .revisions
            .iter()
            .enumerate()
            .filter(|(_, r)| eligible(r))
            .map(|(i, r)| (r.id.as_str(), i))
            .collect();
        let mut used = std::collections::HashSet::new();
        for row in &self.sessions {
            let date = NaiveDate::parse_from_str(&row.day, "%Y-%m-%d").map_err(|_| INVALID)?;
            if !(1..=9999).contains(&date.year())
                || date.to_string() != row.day
                || !(1..=1440).contains(&row.minutes)
                || row.revisions.is_empty()
            {
                return Err(INVALID);
            }
            let mut next = None;
            for id in &row.revisions {
                let i = *positions.get(id.as_str()).ok_or(INVALID)?;
                // Wordmill's linear H1 writer emits no structure-only revisions.
                if !used.insert(i) || next.is_some_and(|n| n != i) {
                    return Err(INVALID);
                }
                next = Some(i + 1);
            }
        }
        Ok(())
    }
}
#[derive(Default)]
struct Totals<'a> {
    sessions: usize,
    minutes: u64,
    revisions: usize,
    kinds: BTreeMap<&'a str, (u64, u64)>,
}
impl<'a> Totals<'a> {
    fn add(&mut self, row: &Row, by_id: &std::collections::HashMap<&str, &'a Revision>) {
        self.sessions += 1;
        self.minutes += u64::from(row.minutes);
        self.revisions += row.revisions.len();
        for id in &row.revisions {
            let revision = by_id[id.as_str()];
            for event in &revision.events {
                let (added, removed) = self.kinds.entry(&event.kind).or_default();
                *added += event.added.unwrap_or(0) as u64;
                *removed += event.removed.unwrap_or(0) as u64;
            }
        }
    }
    fn label(&self) -> String {
        format!(
            "{} sessions · {} session editing minutes · {} revisions",
            self.sessions, self.minutes, self.revisions
        )
    }
    fn show(&self, ui: &mut egui::Ui) {
        for (kind, (added, removed)) in &self.kinds {
            ui.label(format!("{kind} · {added} added · {removed} removed"));
        }
    }
}
#[derive(Default)]
struct Review<'a> {
    days: BTreeMap<&'a str, Totals<'a>>,
    months: BTreeMap<&'a str, Totals<'a>>,
    eligible: usize,
}
impl Journal {
    fn review(&self) -> Review<'_> {
        let by_id: std::collections::HashMap<_, _> = self
            .revisions
            .iter()
            .filter(|r| eligible(r))
            .map(|r| (r.id.as_str(), r))
            .collect();
        let mut report = Review {
            eligible: by_id.len(),
            ..Default::default()
        };
        for row in &self.sessions {
            report.days.entry(&row.day).or_default().add(row, &by_id);
            report
                .months
                .entry(&row.day[..7])
                .or_default()
                .add(row, &by_id);
        }
        report
    }
    fn summary(&self, ui: &mut egui::Ui) {
        let r = self.review();
        let minutes: u64 = r.days.values().map(|d| d.minutes).sum();
        let assigned: usize = r.days.values().map(|d| d.revisions).sum();
        if let (Some(first), Some(last)) = (r.days.keys().next(), r.days.keys().next_back()) {
            ui.label(format!("{first} to {last} · {} UTC dates", r.days.len()));
        }
        ui.label(format!(
            "{} sessions · {minutes} session editing minutes",
            self.sessions.len()
        ));
        ui.label(format!(
            "{assigned} of {} eligible revisions have session dates. {} unassigned.",
            r.eligible,
            r.eligible - assigned
        ));
        ui.weak("Each minute with edits counts once per session. These device dates describe editing activity. Character counts below include only revisions with session dates.");
        egui::ScrollArea::vertical()
            .max_height(185.)
            .show(ui, |ui| {
                for (month, totals) in r.months.iter().rev() {
                    ui.collapsing(format!("{month} · {}", totals.label()), |ui| {
                        totals.show(ui);
                        for (day, d) in r
                            .days
                            .range::<str, _>((
                                std::ops::Bound::Included(*month),
                                std::ops::Bound::Unbounded,
                            ))
                            .take_while(|(day, _)| day.starts_with(*month))
                        {
                            ui.collapsing(format!("{day} UTC · {}", d.label()), |ui| d.show(ui));
                        }
                    });
                }
            });
    }
    // Private preview only. No export or sharing command.
    #[cfg(test)]
    fn activity_bytes(&self, history: &[u8]) -> Result<Vec<u8>> {
        self.validate()?;
        let mut sessions = self.sessions.clone();
        sessions.sort_by(|a, b| (&a.day, &a.revisions[0]).cmp(&(&b.day, &b.revisions[0])));
        serde_json::to_vec(&serde_json::json!({"history_hash":hash(history),"sessions":sessions,"version":"omp-activity/1"})).map_err(|_|INVALID)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Stream {
        session: Session,
        book: Book,
        base: Sample,
        _dir: tempfile::TempDir,
    }
    impl Stream {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let book = Book::default();
            let mut session = Recorder::test_session(&book, dir.path()).session.unwrap();
            session.set_activity(true).unwrap();
            Self {
                session,
                book,
                base: Sample {
                    utc: "2026-02-28T12:00:00Z".parse().unwrap(),
                    instant: Instant::now(),
                },
                _dir: dir,
            }
        }
        fn edit(&mut self, t: u64) {
            self.sample(t, t as i64)
        }
        fn sample(&mut self, elapsed: u64, wall: i64) {
            let at = Sample {
                utc: self.base.utc + chrono::Duration::seconds(wall),
                instant: self.base.instant + Duration::from_secs(elapsed),
            };
            self.session
                .record_at(
                    Edit {
                        kind: "typed".into(),
                        added: Some(1),
                        removed: Some(0),
                    },
                    at,
                )
                .unwrap();
            self.book.roots[0].body.push('x');
            self.session.current = bodies(&self.book);
        }
        fn save(&mut self) {
            self.session.save(&self.book).unwrap();
            self.session.journal.validate().unwrap();
        }
    }
    #[test]
    fn minute_boundaries_inactivity_and_midnight() {
        let mut s = Stream::new();
        s.save();
        s.edit(0);
        s.save();
        s.save();
        s.edit(59);
        s.edit(60);
        s.edit(959);
        s.edit(1859);
        s.edit(43199);
        s.edit(43200);
        s.save();
        let j = &s.session.journal;
        let rows = &j.sessions;
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].minutes, 3);
        assert_eq!(rows[0].revisions.len(), 2);
        assert_eq!(rows[1].minutes, 1);
        assert_eq!(rows[2].day, "2026-02-28");
        assert_eq!(rows[3].day, "2026-03-01");
        assert_eq!(j.revisions.len(), 6);
        let review = j.review();
        assert_eq!(review.months["2026-02"].minutes, 5);
        assert_eq!(review.days["2026-03-01"].kinds["typed"], (1, 0));
        assert_eq!(review.months["2026-02"].kinds["typed"], (6, 0));
        let history=serde_json::to_vec(&serde_json::json!({"version":"omp-history/1","history":j.history,"project":id().unwrap(),"export_hash":hash(b"xxxxxxx"),"head":j.revisions.last().unwrap().id,"revisions":j.revisions})).unwrap();
        let bytes = j.activity_bytes(&history).unwrap();
        let json = std::str::from_utf8(&bytes).unwrap();
        assert!(!json.contains("12:00"));
        if std::env::var_os("WORDMILL_PRINT_S1_FIXTURE").is_some() {
            println!("H1 {}", std::str::from_utf8(&history).unwrap());
            println!("S1 {json}");
        }
    }
    #[test]
    fn clock_discontinuity_leaves_edits_unassigned_without_a_gap() {
        let mut s = Stream::new();
        s.edit(10);
        s.sample(11, 1);
        s.sample(12, 2);
        s.sample(13, 400);
        s.sample(14, 401);
        s.save();
        let j = &s.session.journal;
        assert_eq!(j.revisions.len(), 6);
        assert_eq!(j.sessions.len(), 3);
        let review = j.review();
        assert_eq!(review.eligible, 5);
        assert_eq!(review.days["2026-02-28"].kinds["typed"], (3, 0));
        for (row, i) in j.sessions.iter().zip([1, 3, 5]) {
            assert_eq!(row.revisions, [j.revisions[i].id.clone()]);
        }
        assert!(j.revisions.iter().skip(1).all(eligible));
    }
    #[test]
    fn separate_consent_gap_restart_and_legacy_journals() {
        let mut s = Stream::new();
        s.session.set_activity(false).unwrap();
        s.edit(1);
        s.save();
        let old = s.session.journal.encode().unwrap();
        assert!(!std::str::from_utf8(&old).unwrap().contains("sessions"));
        assert!(
            serde_json::from_slice::<Journal>(&old)
                .unwrap()
                .sessions
                .is_empty()
        );
        s.session.set_activity(true).unwrap();
        s.edit(2);
        s.session.set_activity(false).unwrap();
        s.edit(3);
        s.session.set_activity(true).unwrap();
        s.edit(4);
        s.save();
        s.book.roots[0].body.push('y');
        s.save();
        s.edit(5);
        s.save();
        s.session.capture = Capture {
            enabled: true,
            ..Default::default()
        };
        s.edit(6);
        s.save();
        let j = Journal::read(&s.session.file, &s.session.key).unwrap();
        assert_eq!(j.sessions.len(), 4);
        assert!(
            j.sessions
                .iter()
                .all(|r| r.minutes == 1 && r.revisions.len() == 1)
        );
        assert_eq!(j.revisions[5].events[0].kind, "gap");
        assert_eq!(j.sessions[0].revisions, [j.revisions[2].id.clone()]);
        assert_eq!(j.sessions[1].revisions, [j.revisions[4].id.clone()]);
    }
    #[test]
    fn reject_invalid_session_coverage() {
        let mut s = Stream::new();
        for t in 1..4 {
            s.edit(t);
            s.save()
        }
        let j = &s.session.journal;
        for invalid in ["2026-02-29", "0000-01-01", "2026-1-1"] {
            let mut x = j.clone();
            x.sessions[0].day = invalid.into();
            assert!(x.validate().is_err());
        }
        for n in [0, 1441] {
            let mut x = j.clone();
            x.sessions[0].minutes = n;
            assert!(x.validate().is_err());
        }
        let mut x = j.clone();
        x.sessions.push(x.sessions[0].clone());
        assert!(x.validate().is_err());
        let mut x = j.clone();
        x.sessions[0].revisions.remove(1);
        assert!(x.validate().is_err());
        let mut x = j.clone();
        x.sessions[0].revisions = vec![x.revisions[0].id.clone()];
        assert!(x.validate().is_err());
    }
}
