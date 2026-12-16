//! On-demand checks for the latest stable GitHub release.

use eframe::egui;
use serde::Deserialize;
use std::{sync::mpsc, time::Duration};

const RELEASES: &str = "https://github.com/rakmaster/wordmill/releases";
const LATEST_API: &str = "https://api.github.com/repos/rakmaster/wordmill/releases/latest";

#[derive(Default)]
pub(super) enum Check {
    #[default]
    Idle,
    Running(mpsc::Receiver<Result<Option<Update>, ()>>),
    Finished(Result<Option<Update>, ()>),
}

pub(super) struct Update {
    version: String,
    notes: String,
    download: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

fn version(text: &str) -> Option<[u64; 3]> {
    let mut components = text.split('.');
    let result = [
        components.next()?.parse().ok()?,
        components.next()?.parse().ok()?,
        components.next()?.parse().ok()?,
    ];
    components.next().is_none().then_some(result)
}

fn available(
    release: Release,
    installed: &str,
    suffix: Option<&str>,
) -> Result<Option<Update>, ()> {
    let tag = release.tag_name.strip_prefix('v').ok_or(())?;
    let latest = version(tag).ok_or(())?;
    let installed = version(installed).ok_or(())?;
    if release.draft || release.prerelease {
        return Err(());
    }
    if latest <= installed {
        return Ok(None);
    }

    let version = format!("{}.{}.{}", latest[0], latest[1], latest[2]);
    if version != tag {
        return Err(());
    }
    let download = suffix.and_then(|suffix| {
        [
            format!("Wordmill-{version}-macos-{suffix}.zip"),
            format!("Wordmill-{version}-macos.zip"),
        ]
        .into_iter()
        .find(|name| release.assets.iter().any(|asset| asset.name == *name))
        .map(|name| format!("{RELEASES}/download/v{version}/{name}"))
    });
    Ok(Some(Update {
        notes: format!("{RELEASES}/tag/v{version}"),
        version,
        download,
    }))
}

fn check() -> Result<Option<Update>, ()> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .new_agent();
    let release = agent
        .get(LATEST_API)
        .header(
            "User-Agent",
            concat!("Wordmill/", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| ())?
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_json::<Release>()
        .map_err(|_| ())?;
    available(release, crate::VERSION, mac_download_arch())
}

fn mac_download_arch() -> Option<&'static str> {
    #[cfg(target_os = "macos")]
    {
        // An Intel build may be running under Rosetta on Apple silicon.
        let apple_silicon = cfg!(target_arch = "aarch64")
            || std::process::Command::new("/usr/sbin/sysctl")
                .args(["-n", "hw.optional.arm64"])
                .output()
                .is_ok_and(|output| output.status.success() && output.stdout == b"1\n");
        Some(if apple_silicon { "arm64" } else { "x86_64" })
    }
    #[cfg(not(target_os = "macos"))]
    None
}

impl Check {
    pub(super) fn running(&self) -> bool {
        matches!(self, Self::Running(_))
    }

    /// Take the answer if it has come, and say what it was. Called every
    /// frame, so a check finishes even with Settings closed.
    pub(super) fn poll(&mut self) -> Option<String> {
        let Self::Running(result) = self else { return None };
        let result = match result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Disconnected) => Err(()),
            Err(mpsc::TryRecvError::Empty) => return None,
        };
        let text = match &result {
            Ok(None) => "Update check: you're up to date".to_string(),
            Ok(Some(u)) => format!("Update check: Wordmill {} is available", u.version),
            Err(()) => "Update check failed".to_string(),
        };
        *self = Self::Finished(result);
        Some(text)
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) {

        ui.label(format!("Installed version {}", crate::VERSION));
        let running = matches!(self, Self::Running(_));
        if ui
            .add_enabled(!running, egui::Button::new("Check for Updates"))
            .clicked()
        {
            let ctx = ui.ctx().clone();
            let (send, receive) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = send.send(check());
                ctx.request_repaint();
            });
            *self = Self::Running(receive);
        }

        match self {
            Self::Idle => {}
            Self::Running(_) => {
                ui.spinner();
            }
            Self::Finished(Ok(None)) => {
                ui.label("You're up to date.");
            }
            Self::Finished(Ok(Some(update))) => {
                ui.label(format!("Wordmill {} is available.", update.version));
                if let Some(download) = &update.download {
                    ui.hyperlink_to("Download update", download);
                    ui.weak("Save your work and quit Wordmill. Open the ZIP, then replace Wordmill in Applications.");
                    ui.hyperlink_to(
                        "If macOS asks for approval",
                        "https://support.apple.com/en-us/102445",
                    );
                }
                ui.hyperlink_to("Release notes", &update.notes);
            }
            Self::Finished(Err(())) => {
                ui.label("Couldn't check for updates. Try again or visit the releases page.");
                ui.hyperlink_to("GitHub releases", RELEASES);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically_and_picks_the_native_asset() {
        let release: Release = serde_json::from_str(r#"{
            "tag_name": "v0.8.10", "draft": false, "prerelease": false,
            "assets": [{"name":"Wordmill-0.8.10-macos.zip"},{"name":"Wordmill-0.8.10-macos-arm64.zip"}]
        }"#).unwrap();
        let update = available(release, "0.8.9", Some("arm64")).unwrap().unwrap();
        assert_eq!(update.version, "0.8.10");
        assert_eq!(
            update.download.as_deref(),
            Some(
                "https://github.com/rakmaster/wordmill/releases/download/v0.8.10/Wordmill-0.8.10-macos-arm64.zip"
            )
        );
    }

    #[test]
    fn skips_current_and_older_releases_and_rejects_prereleases() {
        for (tag, prerelease, expected) in [
            ("v0.8.4", false, true),
            ("v0.8.3", false, true),
            ("v0.9.0", true, false),
        ] {
            let outcome = available(
                Release {
                    tag_name: tag.into(),
                    draft: false,
                    prerelease,
                    assets: vec![],
                },
                "0.8.4",
                None,
            );
            assert_eq!(matches!(outcome, Ok(None)), expected);
            if !expected {
                assert!(outcome.is_err());
            }
        }
    }
}
