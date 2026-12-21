//! Only closed categories can cross the reporting boundary.
use std::{
    fs,
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
static SENT: AtomicUsize = AtomicUsize::new(0);
const CONSENT: &str = "diagnostics-enabled";
const PENDING: &str = "panic-pending";

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Event {
    Panic,
    Open,
    Save,
    Autosave,
    History,
    Import,
    Export,
}

pub fn enabled() -> bool {
    DIRECTORY.get().is_some_and(|d| d.join(CONSENT).is_file())
}

pub fn consent(on: bool) -> std::io::Result<()> {
    let dir = DIRECTORY.get().ok_or(std::io::ErrorKind::NotFound)?;
    set_consent(dir, on)
}

fn set_consent(dir: &std::path::Path, on: bool) -> std::io::Result<()> {
    if !on {
        fs::remove_file(dir.join(CONSENT))?;
    }
    let _ = fs::remove_file(dir.join(PENDING));
    if on {
        fs::create_dir_all(dir)?;
        fs::File::create_new(dir.join(CONSENT))?;
    }
    Ok(())
}

fn mark_panic(dir: &std::path::Path) {
    if dir.join(CONSENT).is_file() {
        let _ = fs::File::create_new(dir.join(PENDING));
    }
}

fn take_panic(dir: &std::path::Path) -> bool {
    fs::remove_file(dir.join(PENDING)).is_ok() && dir.join(CONSENT).is_file()
}

pub fn init() {
    let Some(dir) = crate::recents::config_dir() else {
        return;
    };
    if DIRECTORY.set(dir.clone()).is_err() {
        return;
    }
    if take_panic(&dir) {
        report(Event::Panic);
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        mark_panic(&dir);
        previous(info);
    }));
}

fn payload(event: Event) -> serde_json::Value {
    serde_json::json!({"version":crate::VERSION,"os":std::env::consts::OS,"event":event})
}

pub fn report(event: Event) {
    if !enabled() || SENT.fetch_or(1 << event as usize, SeqCst) & (1 << event as usize) != 0 {
        return;
    }
    let _ = std::thread::Builder::new().spawn(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .into();
        if enabled() {
            let _ = agent
                .post("https://cloud.wordmill.app/api/diagnostics")
                .send_json(payload(event));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consent_and_recovery() {
        let dir = std::env::temp_dir().join(format!(
            "wm-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        mark_panic(&dir);
        assert!(!dir.join(PENDING).exists());
        set_consent(&dir, true).unwrap();
        mark_panic(&dir);
        assert_eq!(fs::metadata(dir.join(PENDING)).unwrap().len(), 0);
        assert!(take_panic(&dir));
        assert!(!take_panic(&dir));
        mark_panic(&dir);
        set_consent(&dir, false).unwrap();
        assert!(!take_panic(&dir));
        assert!(!dir.join(CONSENT).exists());
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn closed_schema() {
        for (event, name) in [
            (Event::Panic, "panic"),
            (Event::Open, "open"),
            (Event::Save, "save"),
            (Event::Autosave, "autosave"),
            (Event::History, "history"),
            (Event::Import, "import"),
            (Event::Export, "export"),
        ] {
            assert_eq!(
                payload(event),
                serde_json::json!({"version":crate::VERSION,"os":std::env::consts::OS,"event":name})
            );
        }
    }
}
