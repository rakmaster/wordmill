//! Optional Cloud preview. No book, editor or manuscript paths enter this module.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use eframe::egui;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
    signature::{ED25519, UnparsedPublicKey},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
const SITE: &str = "https://cloud.wordmill.app";
const KEY: &str = "qhGE1mYrVrld0WDaGzYf_vNz3KQaNrkyOHFU0QjAPHM";
const NETWORK: &str = "Cloud is unavailable. Check your connection and try again.";
const INVALID: &str = "Could not verify Cloud access. Check the system clock or sign in again.";
const STORE_FAILED: &str = "Could not save sign-in. Unlock the credential store and sign in again.";
const STORE_OFFLINE: &str = "Could not save sign-in. Disconnect this device on the Cloud website.";
const STORE: &str = "Unlock your system credential store and try again.";
const REVOKED: &str = "This connection has expired or was disconnected. Sign in again.";
type Result<T> = std::result::Result<T, &'static str>;
fn random() -> Result<String> {
    let mut b = [0; 32];
    SystemRandom::new().fill(&mut b).map_err(|_| INVALID)?;
    Ok(B64.encode(b))
}
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
#[derive(Deserialize)]
struct Workspace {
    id: String,
    name: String,
    owner: bool,
    services: BTreeMap<String, i64>,
}
#[derive(Deserialize)]
struct Device {
    id: String,
    refreshed: i64,
}
#[derive(Deserialize)]
struct Snapshot {
    #[serde(default)]
    devices: Vec<Device>,
    issuer: String,
    audience: String,
    policy: u32,
    nonce: String,
    issued: i64,
    expires: i64,
    account: String,
    device: String,
    email: String,
    workspaces: Vec<Workspace>,
}
impl Snapshot {
    fn current(&self, t: i64) -> bool {
        self.issued <= t + 30
            && self.expires > t
            && self.expires > self.issued
            && self.expires <= self.issued.saturating_add(900)
    }
    fn covered(&self, workspace: &str, service: &str, t: i64) -> bool {
        self.current(t)
            && self
                .workspaces
                .iter()
                .find(|w| w.id == workspace)
                .and_then(|w| w.services.get(service))
                .is_some_and(|expiry| *expiry > t)
    }
}
#[derive(Deserialize)]
struct Reply {
    payload: String,
    signature: String,
    refresh: Option<String>,
    access: String,
}
#[derive(Serialize, Deserialize)]
struct Credential {
    account: String,
    device: String,
    refresh: String,
}
fn verify(
    reply: &Reply,
    nonce: &str,
    prior: Option<&Credential>,
    key: &str,
    t: i64,
) -> Result<Snapshot> {
    let bytes = B64.decode(&reply.payload).map_err(|_| INVALID)?;
    UnparsedPublicKey::new(&ED25519, B64.decode(key).map_err(|_| INVALID)?)
        .verify(&bytes, &B64.decode(&reply.signature).map_err(|_| INVALID)?)
        .map_err(|_| INVALID)?;
    let s: Snapshot = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    if s.issuer != SITE
        || s.audience != "wordmill-desktop-preview"
        || s.policy != 1
        || s.nonce != nonce
        || !s.current(t)
        || s.device.len() != 36
        || s.account.len() != 36
        || prior.is_some_and(|p| p.device != s.device || p.account != s.account)
    {
        return Err(INVALID);
    }
    Ok(s)
}
fn post(body: Value) -> Result<ureq::http::Response<ureq::Body>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    agent
        .post(format!("{SITE}/api/desktop"))
        .send_json(body)
        .map_err(|e| match e {
            ureq::Error::StatusCode(401) => REVOKED,
            _ => NETWORK,
        })
}
fn callback(line: &str, state: &str) -> Option<String> {
    let path = line
        .strip_prefix("GET /callback?")?
        .strip_suffix(" HTTP/1.1\r\n")?;
    let params: Vec<_> = url::form_urlencoded::parse(path.as_bytes()).collect();
    if params.len() != 2 || !params.iter().any(|(k, v)| k == "state" && v == state) {
        return None;
    }
    let code = params.iter().find(|(k, _)| k == "code")?.1.as_ref();
    (code.len() == 43
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then(|| code.to_owned())
}
// The browser callback precedes token exchange. Keep it static and offline.
fn write_return_page(out: &mut impl Write) -> std::io::Result<()> {
    let icon = base64::engine::general_purpose::STANDARD
        .encode(include_bytes!("../assets/icon/Wordmill.png"));
    let page = include_str!("cloud-return.html").replace("{{icon}}", &icon);
    write!(
        out,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
        Content-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
        X-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; \
        img-src data:; style-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'\r\n\
        Connection: close\r\n\r\n",
        page.len()
    )?;
    out.write_all(page.as_bytes())
}
fn authorize(state: String, cancel: Receiver<()>) -> Result<Value> {
    authorize_in(state, Some(cancel), |url| {
        webbrowser::open(url).map_err(|_| "Open your default browser and try again.")
    })
}
fn authorize_in(
    state: String,
    cancel: Option<Receiver<()>>,
    open: impl FnOnce(&str) -> Result<()>,
) -> Result<Value> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| NETWORK)?;
    let port = listener.local_addr().map_err(|_| NETWORK)?.port();
    listener.set_nonblocking(true).map_err(|_| NETWORK)?;
    let verifier = random()?;
    let challenge = B64.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
    open(&format!(
        "{SITE}/account.html#desktop={port}&state={state}&challenge={challenge}"
    ))?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(300) {
        if cancel.as_ref().is_some_and(|rx| rx.try_recv().is_ok()) {
            return Err("Sign-in canceled.");
        }
        if let Ok((mut client, _)) = listener.accept() {
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .map_err(|_| NETWORK)?;
            let mut line = String::new();
            let mut reader = BufReader::new((&client).take(4096));
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            if let Some(code) = callback(&line, &state) {
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    if reader.read_line(&mut headers).unwrap_or(0) == 0 {
                        break;
                    }
                }
                if !headers
                    .lines()
                    .any(|s| s.eq_ignore_ascii_case(&format!("Host: 127.0.0.1:{port}")))
                {
                    continue;
                }
                let _ = write_return_page(&mut client);
                return Ok(
                    json!({"action":"exchange","code":code,"verifier":verifier,"port":port}),
                );
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err("Sign-in timed out. Start again in Wordmill.")
}

fn marker() -> Result<std::path::PathBuf> {
    crate::recents::config_dir()
        .map(|d| d.join("cloud-connected"))
        .ok_or(STORE)
}
enum Task {
    Link(String, Receiver<()>),
    Sync(Option<String>),
    Logout,
}
struct Session {
    snapshot: Snapshot,
    access: String,
}
fn run(task: Task) -> Result<Option<Session>> {
    let entry = keyring::Entry::new("app.wordmill.cloud.preview", "desktop").map_err(|_| STORE)?;
    let file = marker()?;
    // Two processes rotating the same credential would trigger replay protection.
    std::fs::create_dir_all(file.parent().ok_or(STORE)?).map_err(|_| STORE)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file.with_extension("lock"))
        .map_err(|_| STORE)?;
    lock.try_lock()
        .map_err(|_| "Cloud is busy in another Wordmill window. Try again shortly.")?;
    let nonce = random()?;
    let prior = if matches!(task, Task::Link(..)) {
        None
    } else {
        let text = entry.get_password().map_err(|e| match e {
            keyring::Error::NoEntry => REVOKED,
            _ => STORE,
        })?;
        Some(serde_json::from_str::<Credential>(&text).map_err(|_| STORE)?)
    };
    let mut body = match task {
        Task::Link(state, cancel) => authorize(state, cancel)?,
        Task::Sync(Some(access)) => json!({"action":"status","access":access}),
        Task::Sync(None) => {
            json!({"action":"refresh","refresh":prior.as_ref().ok_or(STORE)?.refresh})
        }
        Task::Logout => {
            let result = post(
                json!({"action":"logout","nonce":nonce,"refresh":prior.ok_or(STORE)?.refresh}),
            );
            entry.delete_credential().map_err(|_| STORE)?;
            let _ = std::fs::remove_file(file);
            return if result.is_err() {
                Err("Signed out locally. Disconnect this device on the Cloud website.")
            } else {
                Ok(None)
            };
        }
    };
    body["nonce"] = json!(nonce);
    let rotating = body["action"] != "status";
    let response = post(body);
    if matches!(response, Err(REVOKED)) && !rotating {
        // Another process may have rotated the access token since our last check.
        drop(lock);
        return run(Task::Sync(None));
    }
    let reply: Reply = response?.body_mut().read_json().map_err(|_| INVALID)?;
    let snapshot = verify(&reply, &nonce, prior.as_ref(), KEY, now())?;
    if rotating {
        let record = Credential {
            account: snapshot.account.clone(),
            device: snapshot.device.clone(),
            refresh: reply.refresh.ok_or(INVALID)?,
        };

        let serialized =
            zeroize::Zeroizing::new(serde_json::to_string(&record).map_err(|_| STORE)?);
        let saved = entry.set_password(&serialized).is_ok();
        if !saved || std::fs::write(&file, b"1").is_err() {
            // A successful exchange must not silently leave an unusable session linked.
            if saved {
                let _ = entry.delete_credential();
            }
            let _ = std::fs::remove_file(file);
            let cleanup =
                post(json!({"action":"logout","nonce":random()?,"refresh":record.refresh}));
            return Err(if cleanup.is_ok() {
                STORE_FAILED
            } else {
                STORE_OFFLINE
            });
        }
    }
    Ok(Some(Session {
        snapshot,
        access: reply.access,
    }))
}
#[derive(Default)]
pub struct Cloud {
    initialized: bool,
    connected: bool,
    session: Option<Session>,
    selected: String,
    cancel: Option<mpsc::Sender<()>>,
    pending: Option<Receiver<Result<Option<Session>>>>,
    message: String,
    next: Option<Instant>,
    focused: bool,
}
impl Cloud {
    #[cfg(test)]
    pub(crate) fn sample_subscription() -> Self {
        let t = now();
        let snapshot:Snapshot=serde_json::from_value(json!({
            "issuer":SITE,"audience":"wordmill-desktop-preview","policy":1,"issued":t,
            "expires":t+600,"account":"test","device":"this","email":"author@example.org","nonce":"test",
            "devices":[{"id":"that","refreshed":t}],
            "workspaces":[{"id":"w","name":"Personal","owner":true,"services":{"provenance.record":t+600,"provenance.witness":t+600,"backup.encrypted":t+600}}]
        })).unwrap();
        Cloud {
            connected: true,
            selected: "w".into(),
            session: Some(Session {
                snapshot,
                access: String::new(),
            }),
            ..Default::default()
        }
    }
    fn start(&mut self, task: Task, ctx: &egui::Context) {
        if self.pending.is_some() {
            return;
        }
        self.message = match &task {
            Task::Link(state, _) => format!(
                "Check that your browser shows {} before approving.",
                &state[..8]
            ),
            Task::Sync(_) => "Checking subscription…".into(),
            Task::Logout => "Signing out…".into(),
        };
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(run(task));
            ctx.request_repaint();
        });
    }
    fn sync(&mut self, ctx: &egui::Context) {
        let access = self
            .session
            .as_ref()
            .filter(|s| s.snapshot.expires > now() + 90)
            .map(|s| s.access.clone());
        self.start(Task::Sync(access), ctx)
    }
    pub fn tick(&mut self, ctx: &egui::Context) {
        if !self.initialized {
            self.initialized = true;
            self.connected = marker().is_ok_and(|f| f.exists());
            if self.connected {
                self.sync(ctx)
            }
        }
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(NETWORK),
            };
            self.pending = None;
            self.cancel = None;
            match result {
                Ok(session) => {
                    self.session = session;
                    self.connected = self.session.is_some();
                    self.message = if self.connected {
                        "Subscription status updated."
                    } else {
                        "Signed out."
                    }
                    .into();
                    if let Some(s) = &self.session {
                        let spaces = &s.snapshot.workspaces;
                        if !spaces.iter().any(|w| w.id == self.selected) {
                            self.selected = spaces
                                .iter()
                                .find(|w| {
                                    w.owner && w.services.values().any(|expiry| *expiry > now())
                                })
                                .or_else(|| spaces.first())
                                .map(|w| w.id.clone())
                                .unwrap_or_default();
                        }
                    } else {
                        self.selected.clear()
                    }
                }
                Err(msg) => {
                    self.message = msg.into();
                    if matches!(msg, REVOKED | INVALID | STORE_FAILED | STORE_OFFLINE)
                        || msg.starts_with("Signed out")
                    {
                        self.session = None;
                        self.connected = false;
                        self.selected.clear();
                        if let Ok(f) = marker() {
                            let _ = std::fs::remove_file(f);
                        }
                    } else if msg == NETWORK && self.session.is_some() {
                        self.session = None;
                    }
                }
            }
            self.next = Some(Instant::now() + Duration::from_secs(300));
        }
        if self.connected {
            let focus = ctx.input(|i| i.focused);
            let resumed = focus && !self.focused;
            self.focused = focus;
            if self.next.is_some_and(|n| {
                Instant::now() >= n
                    || (resumed
                        && n.saturating_duration_since(Instant::now()) < Duration::from_secs(295))
            }) {
                self.sync(ctx)
            }
            ctx.request_repaint_after(Duration::from_secs(30));
        }
    }
    pub fn witness_access(&self) -> Option<crate::provenance::witness::Access> {
        let session = self.session.as_ref()?;
        let s = &session.snapshot;
        let w = s
            .workspaces
            .iter()
            .find(|w| w.owner && w.id == self.selected)?;
        let t = now();
        (s.covered(&w.id, "provenance.record", t) && s.covered(&w.id, "provenance.witness", t))
            .then(|| crate::provenance::witness::Access {
                token: session.access.clone(),
                workspace: w.id.clone(),
                export: s.covered(&w.id, "provenance.export", t),
            })
    }
    pub fn recording_scope(&self) -> Option<String> {
        let s = &self.session.as_ref()?.snapshot;
        let w = s
            .workspaces
            .iter()
            .find(|w| w.owner && w.id == self.selected)?;
        s.covered(&w.id, "provenance.record", now())
            .then(|| crate::vault::scope(&s.account, &w.id))
    }
    pub fn backup_session(&self) -> Option<crate::backups::Access> {
        let session = self.session.as_ref()?;
        let s = &session.snapshot;
        if !s.current(now()) {
            return None;
        }
        let workspace = s
            .workspaces
            .iter()
            .find(|w| w.id == self.selected && w.owner)?;
        Some(crate::backups::Access {
            token: session.access.clone(),
            scope: crate::vault::scope(&s.account, &workspace.id),
            workspace: workspace.id.clone(),
            write: s.covered(&workspace.id, "backup.encrypted", now()),
        })
    }
    pub fn backup_owner(&self) -> Option<(&str, &str)> {
        let snapshot = &self.session.as_ref()?.snapshot;
        let w = snapshot
            .workspaces
            .iter()
            .find(|w| w.id == self.selected && w.owner)?;
        snapshot
            .covered(&w.id, "backup.encrypted", now())
            .then_some((&snapshot.account, &w.id))
    }
    pub fn checking(&self) -> bool {
        self.connected && self.session.is_none() && self.pending.is_some()
    }
    pub fn subscribed(&self) -> bool {
        self.session.as_ref().is_some_and(|s| {
            let info = &s.snapshot;
            let t = now();
            info.workspaces
                .iter()
                .any(|w| w.services.keys().any(|code| info.covered(&w.id, code, t)))
        })
    }
    pub fn offer(&self) -> bool {
        !self.subscribed()
            && (!self.connected
                || self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.snapshot.current(now())))
    }
    pub fn email(&self) -> Option<&str> {
        self.session.as_ref().map(|s| s.snapshot.email.as_str())
    }
    fn sign_in(&mut self, ctx: &egui::Context) {
        match random() {
            Ok(state) => {
                let (tx, rx) = mpsc::channel();
                self.cancel = Some(tx);
                self.start(Task::Link(state, rx), ctx)
            }
            Err(e) => self.message = e.into(),
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui) {
        use crate::cloud_style as style;
        let ctx = ui.ctx().clone();
        let paid = self.subscribed();
        let offer = self.offer();
        let mut logout = false;
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(style::title("Wordmill Cloud"));
            if paid {
                style::status(ui, true, "Active");
            }
            if offer && let Some(mail) = self.email() {
                ui.label(format!("{mail}   ·   Free account"));
            }
            if self.connected && !offer {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    logout = style::pill(ui, "Sign out", false).clicked();
                });
            }
        });
        if !self.message.is_empty() && self.message != "Subscription status updated." {
            ui.label(&self.message);
        }
        if let Some(stop) = &self.cancel
            && ui.button("Cancel sign-in").clicked()
        {
            let _ = stop.send(());
        }
        if offer {
            let mut login = false;
            style::card(ui, |ui| {
                ui.label(style::title("Get More from Wordmill"));
                ui.label(
                    egui::RichText::new("Your writing deserves more than a place to write.")
                        .size(17.)
                        .strong()
                        .color(style::accent(ui)),
                );
                ui.label("You’ve invested countless hours developing characters, building your world and telling your story. Wordmill Cloud helps protect your work and document your creative journey on the road to publication.");
                ui.label("Choose the services that make sense for you and your writing.");
                ui.add_space(4.);
                ui.horizontal_wrapped(|ui| {
                    if explore(ui).clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(SITE));
                    }
                    if self.connected {
                        logout = style::link(ui, "Sign out of Cloud").clicked();
                    } else {
                        ui.label("Already a subscriber?");
                        login = style::link(ui, "Sign in to Wordmill Cloud").clicked();
                    }
                });
                ui.add_space(4.);
                ui.strong("Cloud is optional. Writing and exporting your manuscript in Wordmill will stay free.");
            });
            if login && self.pending.is_none() {
                self.sign_in(&ctx);
            }
        }
        if let Some(s) = &self.session {
            let info = &s.snapshot;
            if !offer {
                ui.strong(&info.email);
                if info.current(now()) {
                    ui.label(
                        "Wordmill signs you in automatically until you sign out on this device.",
                    );
                } else {
                    ui.label("Refresh to check your subscription.");
                }
            }
            if info.workspaces.len() > 1 {
                ui.horizontal_wrapped(|ui| {
                    for w in &info.workspaces {
                        refresh |= ui
                            .radio_value(&mut self.selected, w.id.clone(), &w.name)
                            .changed();
                    }
                });
            }
            let details = |ui: &mut egui::Ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to(
                        "Manage your Cloud subscription ↗",
                        "https://cloud.wordmill.app/account.html",
                    );
                    ui.label("Sign in on the website to change billing or cancel.");
                    refresh |= style::link(ui, "Refresh").clicked();
                });
                ui.separator();
                style::section(ui, "Registered devices");
                ui.label("To add a device, install Wordmill there and sign in with this account.");
                style::card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong("This device");
                        ui.label(format!(
                            "ID  {}",
                            info.device.chars().take(8).collect::<String>()
                        ));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            style::status(ui, true, "Connected")
                        });
                    });
                    for device in info.devices.iter().filter(|d| d.id != info.device) {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            let when = chrono::DateTime::from_timestamp(device.refreshed, 0)
                                .map(|t| {
                                    t.with_timezone(&chrono::Local)
                                        .format("%b %-d, %Y at %-I:%M %p")
                                        .to_string()
                                })
                                .unwrap_or_default();
                            ui.strong(format!(
                                "Device {}",
                                device.id.chars().take(8).collect::<String>()
                            ));
                            ui.label(format!("Last connected {when}"));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                if style::pill(ui,"Disconnect ↗",false).on_hover_text("On the Cloud website, find this device ID and choose Disconnect. Local files stay on the device.").clicked(){
                                    ui.ctx().open_url(egui::OpenUrl::new_tab("https://cloud.wordmill.app/account.html#computers"));
                                }
                            });
                        });
                    }
                });
            };
            let mut details = details;
            if offer {
                ui.collapsing("Account and devices", details);
            } else {
                details(ui);
            }
        } else if self.connected && self.pending.is_none() {
            refresh = style::pill(ui, "Refresh subscription", false).clicked();
        }
        if self.pending.is_none() {
            if logout {
                self.start(Task::Logout, &ctx);
            } else if refresh {
                self.sync(&ctx);
            }
        }
    }
}

pub(crate) fn explore(ui: &mut egui::Ui) -> egui::Response {
    let r = ui.add(
        egui::Button::new(
            egui::RichText::new("          Explore Wordmill Cloud").color(egui::Color32::WHITE),
        )
        .min_size(egui::vec2(202., 26.))
        .corner_radius(14.)
        .fill(egui::Color32::from_rgb(146, 62, 32)),
    );
    let p = r.rect.left_center() + egui::vec2(14., 0.);
    let points = [
        (0., 5.),
        (-2., 4.),
        (-3., 1.),
        (-2., -1.),
        (0., -2.),
        (2., -5.),
        (5., -6.),
        (8., -5.),
        (10., -2.),
        (13., -1.),
        (15., 2.),
        (14., 4.),
        (12., 5.),
    ];
    ui.painter().add(egui::Shape::closed_line(
        points.map(|(x, y)| p + egui::vec2(x, y)).to_vec(),
        egui::Stroke::new(1.4, egui::Color32::WHITE),
    ));
    r
}
#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    #[test]
    fn cloud_offer_follows_verified_coverage_and_ignores_pending_sign_in() {
        let t = now();
        let snapshot:Snapshot=serde_json::from_value(json!({
            "issuer":SITE,"audience":"wordmill-desktop-preview","policy":1,"issued":t,
            "expires":t+600,"account":"test","device":"this","email":"author@example.org","nonce":"test",
            "devices":[{"id":"that","refreshed":t}],
            "workspaces":[{"id":"w","name":"Personal","owner":true,"services":{"provenance.record":t+60}}]
        })).unwrap();
        let mut cloud = Cloud {
            connected: true,
            selected: "w".into(),
            ..Default::default()
        };
        assert!(!cloud.offer());
        cloud.session = Some(Session {
            snapshot,
            access: String::new(),
        });
        assert!(!cloud.offer());
        assert!(cloud.recording_scope().is_some());
        assert!(cloud.backup_owner().is_none());
        assert!(cloud.witness_access().is_none());
        cloud.session.as_mut().unwrap().snapshot.workspaces[0]
            .services
            .clear();
        assert!(cloud.offer());
        assert!(cloud.recording_scope().is_none());
        assert!(!cloud.backup_session().unwrap().write);
        cloud.session.as_mut().unwrap().snapshot.expires = t;
        assert!(!cloud.offer());
        assert!(cloud.backup_session().is_none());
    }
    #[test]
    fn return_page_is_self_contained() {
        let mut response = Vec::new();
        write_return_page(&mut response).unwrap();
        let response = String::from_utf8(response).unwrap();
        let (headers, html) = response.split_once("\r\n\r\n").unwrap();
        assert!(headers.contains(&format!("Content-Length: {}", html.len())));
        assert!(headers.contains("Cache-Control: no-store"));
        assert!(headers.contains("default-src 'none'"));
        assert!(html.contains("Return to Wordmill"));
        assert!(html.contains("data:image/png;base64,iVBOR"));
        assert!(!html.contains("{{icon}}") && !html.contains("https://"));
    }

    #[test]
    fn callback_requires_one_matching_state_and_code() {
        let code = "a".repeat(43);
        let request = |q: &str| callback(&format!("GET /callback?{q} HTTP/1.1\r\n"), "expected");
        assert_eq!(
            request(&format!("state=expected&code={code}")),
            Some(code.clone())
        );
        for tail in [
            "state=another",
            "state=expected&state=expected",
            "state=expected&code=bad",
        ] {
            assert!(request(&format!("code={code}&{tail}")).is_none())
        }
    }
    #[test]
    fn snapshot_checks_signature_identity_and_coverage_windows() {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[3; 32]).unwrap();
        let key = B64.encode(pair.public_key());
        let cred = Credential {
            account: "a".repeat(36),
            device: "d".repeat(36),
            refresh: String::new(),
        };
        let bytes=serde_json::to_vec(&json!({"issuer":SITE,"audience":"wordmill-desktop-preview","policy":1,"issued":100,"expires":1000,"account":cred.account,"device":cred.device,"nonce":"one","email":"test@example.org","workspaces":[{"id":"w","name":"Personal","owner":true,"services":{"backup.encrypted":110,"provenance.record":1250}}]})).unwrap();
        let mut reply = Reply {
            payload: B64.encode(&bytes),
            signature: B64.encode(pair.sign(&bytes)),
            refresh: None,
            access: String::new(),
        };
        let check = |n: &str, t, cred: &Credential| verify(&reply, n, Some(cred), &key, t);
        let s = check("one", 100, &cred).unwrap();
        assert!(s.covered("w", "backup.encrypted", 109));
        assert!(!s.covered("w", "backup.encrypted", 110));
        assert!(!s.covered("other", "backup.encrypted", 100));
        assert!(s.covered("w", "provenance.record", 110));
        assert!(!s.covered("other", "provenance.record", 110));
        assert!(!s.covered("w", "provenance.record", 1000));
        assert!(check("one", 1000, &cred).is_err());
        assert!(check("other", 100, &cred).is_err());
        assert!(
            check(
                "one",
                100,
                &Credential {
                    device: "z".repeat(36),
                    ..cred
                }
            )
            .is_err()
        );
        reply.signature = B64.encode([1; 64]);
        assert!(verify(&reply, "one", None, &key, 100).is_err());
    }
    #[test]
    #[ignore = "contacts the private preview with a synthetic invalid token"]
    fn preview_rejects_unknown_access() {
        assert!(matches!(
            post(json!({"action":"status","nonce":random().unwrap(),"access":random().unwrap()})),
            Err(REVOKED)
        ));
    }

    #[test]
    #[ignore = "manual private preview browser approval, revokes the temporary device"]
    fn preview_browser_round_trip() {
        let mut body = authorize_in(random().unwrap(), None, |url| {
            println!("Open {url}");
            Ok(())
        })
        .unwrap();
        let nonce = random().unwrap();
        body["nonce"] = json!(nonce);
        let send = |v| post(v).unwrap().body_mut().read_json::<Reply>().unwrap();
        let first = send(body);
        let snapshot = verify(&first, &nonce, None, KEY, now()).unwrap();
        let prior = Credential {
            account: snapshot.account,
            device: snapshot.device,
            refresh: first.refresh.unwrap(),
        };
        let n = random().unwrap();
        let second = send(json!({"action":"refresh","refresh":prior.refresh,"nonce":n}));
        let checked = verify(&second, &n, Some(&prior), KEY, now());
        assert!(
            post(json!({"action":"logout","refresh":second.refresh,"nonce":random().unwrap()}))
                .is_ok()
        );
        assert!(matches!(
            post(json!({"action":"status","access":second.access,"nonce":random().unwrap()})),
            Err(REVOKED)
        ));
        assert!(!checked.unwrap().workspaces.is_empty());
    }

    #[test]
    #[ignore = "requires private preview approval and stores one synthetic encrypted book"]
    fn preview_encrypted_backup() {
        let mut body = authorize_in(random().unwrap(), None, |url| {
            println!("Open {url}");
            Ok(())
        })
        .unwrap();
        let nonce = random().unwrap();
        body["nonce"] = json!(nonce);
        let reply: Reply = post(body).unwrap().body_mut().read_json().unwrap();
        let snapshot = verify(&reply, &nonce, None, KEY, now()).unwrap();
        let selected = snapshot
            .workspaces
            .iter()
            .find(|w| w.name == "Personal" && w.owner)
            .unwrap()
            .id
            .clone();
        let cloud = Cloud {
            selected,
            session: Some(Session {
                snapshot,
                access: reply.access,
            }),
            ..Default::default()
        };
        let result = crate::backups::preview_check(cloud.backup_session().unwrap());
        assert!(
            post(json!({"action":"logout","refresh":reply.refresh,"nonce":random().unwrap()}))
                .is_ok()
        );
        result.unwrap();
    }
}
