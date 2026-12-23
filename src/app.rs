use crate::autosave;
use crate::elevenlabs::{self, KeySource, Voice};
use crate::editor::{self, FormatCmd};
use crate::pages;
#[cfg(target_os = "macos")]
use crate::macos_menu::{MenuAction, NativeMenu};
use crate::model::{Book, DropPos, NodeId, NodeKind};
use crate::search::{Match, Query};
use crate::versions;
use crate::shots::{Inject, Shots};
use crate::grammar::GrammarChecker;
use crate::spell::SpellChecker;
use eframe::egui::{self, Align, Align2, Color32, FontFamily, FontId, Key, Sense, Stroke, vec2};
use std::collections::HashMap;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const MAX_UNDO: usize = 50;

/// Rename state for a section's title in the outline and above its text.
fn outline_rename_id(id: NodeId) -> egui::Id {
    egui::Id::unique(("outline_rename", id))
}

fn title_rename_id(id: NodeId) -> egui::Id {
    egui::Id::unique(("title_rename", id))
}

fn load_splash_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let bytes = include_bytes!("../assets/splash.jpg");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    let max_w = 1920u32;
    let max_h = 1080u32;
    let (tw, th) = if w > max_w || h > max_h {
        let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32);
        ((w as f32 * scale) as u32, (h as f32 * scale) as u32)
    } else {
        (w, h)
    };
    let resized = if tw != w || th != h {
        image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let color_image = egui::ColorImage::from_rgba_unmultiplied(
        [resized.width() as usize, resized.height() as usize],
        resized.as_raw(),
    );
    Some(ctx.load_texture("splash", color_image, egui::TextureOptions::LINEAR))
}

/// Tabs within the Text workspace.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Edit,
    Format,
    Audio,
}

/// The permanent front-matter pages pinned above the outline.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Front {
    Cover,
    TitlePage,
    Copyright,
}

impl Front {
    const ALL: [Front; 3] = [Front::Cover, Front::TitlePage, Front::Copyright];

    fn label(self) -> &'static str {
        match self {
            Front::Cover => "Cover",
            Front::TitlePage => "Title page",
            Front::Copyright => "Copyright",
        }
    }
}

/// The two halves of the Audio tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AudioPage {
    Setup,
    Review,
}

/// A section being generated.
struct GenJob {
    section: NodeId,
    done: usize,
    total: usize,
    cancel: Arc<AtomicBool>,
    file: String,
    fingerprint: String,
}

/// Generation waiting for the user to accept the cost.
struct GenConfirm {
    sections: Vec<NodeId>,
    chars: usize,
    unreviewed: usize,
}

/// A section's generated audio, as shown in the Audio view.
enum GenState {
    /// No audio yet; maybe a failed attempt's message.
    None(Option<String>),
    Queued,
    Generating(usize, usize),
    Current(PathBuf),
    /// Audio exists but the text, voices or settings changed since.
    Stale(PathBuf, Option<String>),
}

/// The panel colour moved `t` of the way toward the text colour (a slightly
/// darker shade in light mode, a lighter one in dark mode), keeping the
/// panel's opacity.
fn shade(v: &egui::Visuals, t: f32) -> Color32 {
    let opacity = v.panel_fill.a() as f32 / 255.0;
    v.panel_fill.to_opaque().lerp_to_gamma(v.text_color(), t).gamma_multiply(opacity)
}

/// How often the status bar recounts the book's words while it has changes.
const WORD_COUNT_SECS: f64 = 0.5;

fn fmt_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(not(target_os = "macos"))]
fn webbrowser_open(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(not(target_os = "windows"))]
    let cmd = "xdg-open";
    std::process::Command::new(cmd).arg(dir).spawn().map(|_| ())
}

/// State of the ElevenLabs connection, as shown in Audio Setup.
#[derive(Clone, PartialEq, Eq)]
enum Connection {
    /// No key, or the key was edited and not checked yet.
    Unchecked,
    Checking,
    Connected(usize),
    Failed(String),
}

/// Views on the workspace rail.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Side {
    Text,
    Cards,
    Characters,
    World,
    Timeline,
    Plot,
    History,
}

impl Side {
    const ALL: [Self; 7] = [Self::Text, Self::Cards, Self::Characters, Self::World, Self::Timeline, Self::Plot, Self::History];

    fn label(self) -> &'static str {
        match self {
            Side::Text => "Text",
            Side::Characters => "Characters",
            Side::World => "Background",
            Side::Timeline => "Timeline",
            Side::Cards => "Cards",
            Side::Plot => "Plot",
            Side::History => "Versions",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImportMode {
    Outline,
    Characters,
    World,
    Combined,
}

#[derive(Clone)]
enum Pending {
    Manage(PathBuf),
    New,
    Open,
    ImportDocument,
    Quit,
    /// Open a saved version as an unsaved copy.
    OpenVersion(Box<Book>, String),
}

enum OutlineAction {
    Filter(Filter),
    SetPov(NodeId, Option<NodeId>),
    Label(NodeId, labels::LabelChange),
    /// Mark a character or Background entry as in a section, or not.
    Appearing(NodeId, NodeId, bool),
    /// Put a section in a plotline, or take it out.
    Plot(NodeId, NodeId, bool),
    /// Select a section and show it in the Edit tab.
    Open(NodeId),
    SetStatus(NodeId, Option<crate::model::Status>),
    Select(NodeId),
    Toggle(NodeId),
    AddRoot,
    AddChild(NodeId),
    AddAfter(NodeId),
    Up(NodeId),
    Down(NodeId),
    Indent(NodeId),
    Outdent(NodeId),
    SetKind(NodeId, NodeKind),
    Rename(NodeId, String),
    Delete(NodeId),
    Drop(NodeId, NodeId, DropPos),
    Front(Front),
}

struct Row {
    id: NodeId,
    depth: usize,
    title: String,
    synopsis: String,
    has_children: bool,
    collapsed: bool,
    kind: NodeKind,
    /// Chapter number, empty for parts and front/back matter.
    label: String,
    status: Option<crate::model::Status>,
    pov: Option<NodeId>,
    labels: Vec<String>,
    /// The plotlines the section is in, in the book's plotline order.
    plot: Vec<NodeId>,
    /// Doesn't match the outline filter, so it's drawn faded.
    dim: bool,
}

#[derive(Default)]
struct FindState {
    open: bool,
    replace: bool,
    query: Query,
    with: String,
    current: usize,
    focus: bool,
    status: String,
}

mod activity;
#[cfg(test)]
mod profile;
mod focus;
mod goals;
mod sprint;
mod status;
mod outline_filter;
mod labels;
mod cards;
mod notes;
mod bible;
mod connections;
mod secrets;
mod vi_keys;
mod text_history;
mod checks;
mod header;
mod plot;
mod questionnaire;
#[cfg(test)]
mod entry_undo;
mod snowflake;
mod timeline;
use outline_filter::Filter;
mod import_export;
mod preferences;
mod cloud_settings;
mod reporting;
mod updates;
mod screenshots;
mod document;
mod outline;
mod find;
mod cast;
mod editing;
mod workspace;
mod history;
mod preview;
mod page_formatting;
mod dialogs;
mod audio_view;
mod launcher;
mod help;

/// Book-wide attribution stats and flagged lines, keyed by a hash.
type AttributionCache = (u64, crate::audio::Stats, Vec<(NodeId, String)>);

/// A version being compared: its file, a hash of the current book, the
/// version itself and the section-by-section differences.
type Comparison = (String, u64, Arc<Book>, Arc<Vec<versions::SectionDiff>>);

pub struct App {
    book: Book,
    path: Option<PathBuf>,
    dirty: bool,
    selected: Option<NodeId>,
    /// A front-matter page chosen in the outline; shown instead of `selected`.
    front: Option<Front>,
    tab: Tab,
    audio_page: AudioPage,
    audio_sidebar_open: [bool; 2],
    audio_inspector_open: [bool; 2],
    /// Rail icon under the pointer and when the pointer arrived.
    rail_hover: Option<(Side, f64)>,
    format_device: pages::Device,
    format_text: pages::TextSize,
    format_cache: Option<(u64, Arc<pages::Layout>)>,
    story_columns: [bool; Side::ALL.len()],
    background_inspector: bool,
    edit_outline: bool,
    edit_inspector: bool,
    format_thumbs: bool,
    format_inspector: bool,
    /// Page to scroll the Format view to.
    format_jump: Option<usize>,
    format_selection: Option<page_formatting::Selection>,
    format_history: Option<NodeId>,
    format_dragging: bool,
    format_reveal_selection: bool,
    /// First page visible in the Format view.
    format_page: usize,
    /// Thumbnails visible last frame, and the page they last followed.
    thumb_range: std::ops::Range<usize>,
    thumb_followed: usize,
    cover_tex: Option<(u64, egui::TextureHandle)>,
    font_size: f32,
    manuscript_format: bool,
    spell: SpellChecker,
    spell_on: bool,
    grammar: GrammarChecker,
    grammar_on: bool,
    /// Grammar rules turned off in Settings or from the right-click menu.
    grammar_off: Vec<String>,
    /// Check spelling and grammar as you type, or only when you save.
    check_on: crate::settings::CheckOn,
    /// What the open section's checks found at the last save.
    check_memo: Option<editor::Checked>,
    /// The editor as a console: monospace, 80 columns, no animations.
    terminal: bool,
    /// vi keys in the editor, and their state.
    vi_on: bool,
    vi: crate::vi::Vi,
    /// Keys taken from egui for vi before the editor runs.
    vi_keys: Vec<crate::vi::ViKey>,
    vi_effects: Vec<crate::vi::Effect>,
    vi_layout: Option<(String, std::sync::Arc<egui::Galley>)>,
    vi_shown: Option<((usize, usize), crate::vi::Cur)>,
    /// The section vi is in; another one starts afresh.
    vi_node: Option<NodeId>,
    /// For clearing widget state when another book opens.
    ctx: egui::Context,
    /// When Esc was last pressed in focus mode with vi keys on; a second
    /// press soon after leaves.
    vi_esc_at: f64,
    /// The window background's opacity; only below 1 when `transparent`.
    opacity: f32,
    /// Whether the window was opened see-through. Without it, opacity
    /// below 1 waits for a restart.
    transparent: bool,
    /// The appearance last installed: (opacity, terminal).
    look_applied: (f32, bool),
    /// The book's word count and when it was counted, for the status bar.
    /// When the status bar last counted, the book's words and its notes.
    word_total: (f64, usize, usize),
    /// Word counts on the chapter cards, and when they were taken.
    card_words: (f64, HashMap<NodeId, usize>),
    spell_open: bool,
    /// The Story checks window.
    checks_open: bool,
    checks_cache: Option<(u64, Vec<crate::story_checks::Finding>)>,
    /// Which place each check's Show button goes to next.
    checks_step: HashMap<String, usize>,
    spell_suggestions: Option<(String, Vec<String>)>,
    import_open: bool,
    import_text: String,
    import_mode: ImportMode,
    settings_open: bool,
    recorder: crate::provenance::Recorder,
    backups: crate::backups::Backups,
    cloud_ui: cloud_settings::CloudUi,
    vault: crate::vault::Panel,
    cloud: crate::cloud::Cloud,
    update_check: updates::Check,
    /// Messages, running work and redraw counts, for the status bar.
    activity: activity::Activity,
    /// Contact details for the title page of Word and ODT manuscripts.
    contact: crate::contact::Contact,
    pdf_open: bool,
    pdf_size: crate::pdf::PageSize,
    pdf_chapters_on_right: bool,
    /// Preferences as last saved, to notice when one changes.
    settings_saved: crate::settings::Settings,
    /// Book-wide attribution stats and flagged lines (section, paragraph),
    /// keyed by a hash of everything attribution depends on.
    audio_cache: Option<AttributionCache>,
    /// Position in the flagged-line list reached with Next/Previous.
    audio_flag: Option<usize>,
    /// Paragraph highlighted in the Audio view; scrolled to once when
    /// `audio_scroll` is set.
    audio_focus: Option<String>,
    audio_scroll: bool,
    /// Audio version being written: (section, printed paragraph, draft).
    audio_edit: Option<(NodeId, String, String)>,
    // Voice discovery belongs to the account. Playback and generation belong to the open book.
    voice_catalog: elevenlabs::Client,
    eleven: elevenlabs::Client,
    player: elevenlabs::Player,
    api_key: String,
    key_source: KeySource,
    /// Audio service chosen in Settings; on when a key exists at startup.
    audio_service_on: bool,
    /// The Settings window's topic, search text and content size.
    settings_topic: crate::settings::Topic,
    settings_search: String,
    settings_size: [f32; 2],
    audio_help_open: bool,
    gen_active: Option<GenJob>,
    gen_queue: VecDeque<NodeId>,
    gen_errors: HashMap<NodeId, String>,
    gen_confirm: Option<GenConfirm>,
    /// Folder of the most recent audio export this session.
    last_audio_export: Option<PathBuf>,
    connection: Connection,
    voices: Vec<Voice>,
    /// Voices are fetched automatically once per run when a key exists.
    voices_tried: bool,
    voice_filter: String,
    /// Downloaded preview samples by voice ID.
    previews: HashMap<String, Vec<u8>>,
    /// Voice whose sample is downloading and should play when it arrives.
    preview_wanted: Option<String>,
    playing: Option<String>,
    new_char_name: String,
    /// Character card to scroll to in Audio Setup.
    audio_setup_jump: Option<NodeId>,
    side: Side,
    selected_char: Option<NodeId>,
    selected_world: Option<NodeId>,
    spell_terms: Vec<String>,
    mention_cache: Option<(u64, HashMap<NodeId, Vec<Match>>)>,
    portraits: HashMap<NodeId, (u64, egui::TextureHandle)>,
    find: FindState,
    undo: Vec<outline::Undo>,
    scroll_request: Option<NodeId>,
    goto: Option<(NodeId, usize)>,
    /// The scroll/goto request the app last repainted for, and how many
    /// frames it has repainted for it. A request only the Text view can use
    /// waits for the next input elsewhere instead of redrawing forever.
    nav_wait: (Option<NodeId>, Option<(NodeId, usize)>, u8),
    last_focus: Option<NodeId>,
    /// Text edit that receives toolbar/native-menu formatting commands.
    fmt_focus: Option<egui::Id>,
    /// Focus mode: only the current section's text, full screen.
    focus: Option<focus::Focus>,
    /// Keeps today's writing-log entry current, when the book keeps a log.
    log: Option<crate::writing_log::Tracker>,
    sprint: Option<sprint::Sprint>,
    /// The end-of-sprint notice, until dismissed.
    sprint_done: Option<sprint::SprintDone>,
    /// The sprint length last chosen, in minutes.
    sprint_minutes: u32,
    /// Which sections the outline shows.
    /// Show the appearances map instead of one character or entry.
    bible_map: bool,
    outline_filter: Filter,
    card_size: cards::CardSize,
    card_color_by: cards::ColorBy,
    /// The plot-grid note being edited: section, plotline, text, and
    /// whether it still needs focus.
    plot_edit: Option<(NodeId, NodeId, String, bool)>,
    /// The plotline being renamed in the grid's header, likewise.
    plot_rename: Option<(NodeId, String, bool)>,
    /// How far the plot grid is scrolled sideways, so its header follows.
    plot_scroll_x: f32,
    /// The timeline moment open for editing.
    timeline_sel: Option<NodeId>,
    /// The timeline field being typed in, so typing there is one undo step.
    timeline_typing: Option<(NodeId, timeline::TlField)>,
    /// Put the cursor in the selected moment's first field next frame.
    timeline_focus: bool,
    /// Scroll the selected moment into view next frame.
    timeline_scroll: bool,
    /// Plotlines or Snowflake, in the Plot tab.
    plot_view: plot::PlotView,
    /// The Snowflake step on screen.
    sf_step: usize,
    /// The Snowflake field being typed in, so typing there is one undo step.
    sf_typing: Option<snowflake::SfField>,
    pending: Option<Pending>,
    allow_close: bool,
    autosave: autosave::Timer,
    /// Whether the window had focus last frame, to save when it loses it.
    was_focused: bool,
    message: String,
    last_title: String,
    launcher: bool,
    walkthrough_step: Option<usize>,
    walkthrough_seen: bool,
    contextual_help: bool,
    recents: Vec<PathBuf>,
    launcher_error: String,
    splash_texture: Option<egui::TextureHandle>,
    #[cfg(target_os = "macos")]
    native_menu: Option<NativeMenu>,
    /// Screenshot mode for the website (`--screenshots <dir>`).
    shots: Option<Shots>,
    history: History,
}

/// Saved versions of the open book, as shown in the History view.
#[derive(Default)]
struct History {
    /// Book file the list was read for.
    for_path: Option<PathBuf>,
    list: Vec<versions::VersionInfo>,
    /// File name of the version being compared.
    selected: Option<String>,
    /// (version file, hash of the current book, the version, its diff).
    compare: Option<Comparison>,
    new_name: String,
    show_same: bool,
    /// (version file, name being typed).
    renaming: Option<(String, String)>,
    confirm: Option<HistoryConfirm>,
    error: String,
}

#[derive(Clone, PartialEq, Eq)]
enum HistoryConfirm {
    RestoreBook,
    Delete,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shots_dir: Option<PathBuf>, transparent: bool) -> Self {
        editor::install_fonts(&cc.egui_ctx);
        crate::theme::apply(&cc.egui_ctx, 1.0, false);
        let book = Book::default();
        let selected = book.roots.first().map(|n| n.id);
        let (api_key, key_source) = elevenlabs::load_key();
        let mut app = Self {
            spell: SpellChecker::new(&book.custom_words),
            book,
            path: None,
            dirty: false,
            selected,
            front: None,
            tab: Tab::Edit,
            audio_page: AudioPage::Setup,
            audio_sidebar_open: [true; 2],
            audio_inspector_open: [true; 2],
            rail_hover: None,
            format_device: pages::Device::default(),
            format_text: pages::TextSize::default(),
            format_cache: None,
            story_columns: [true; Side::ALL.len()],
            background_inspector: true,
            edit_outline: true,
            edit_inspector: true,
            format_thumbs: true,
            format_inspector: true,
            format_jump: None,
            format_selection: None,
            format_history: None,
            format_dragging: false,
            format_reveal_selection: false,
            format_page: 0,
            thumb_range: 0..0,
            thumb_followed: 0,
            cover_tex: None,
            font_size: 20.0,
            manuscript_format: true,
            spell_on: true,
            grammar: GrammarChecker::new(Some(cc.egui_ctx.clone())),
            grammar_on: true,
            grammar_off: Vec::new(),
            check_on: crate::settings::CheckOn::Save,
            check_memo: None,
            terminal: false,
            vi_on: false,
            vi: crate::vi::Vi::new(),
            vi_keys: Vec::new(),
            vi_effects: Vec::new(),
            vi_layout: None,
            vi_shown: None,
            vi_node: None,
            vi_esc_at: f64::NEG_INFINITY,
            opacity: 1.0,
            transparent,
            look_applied: (1.0, false),
            word_total: (f64::NEG_INFINITY, 0, 0),
            card_words: (f64::NEG_INFINITY, HashMap::new()),
            spell_open: false,
            checks_open: false,
            checks_cache: None,
            checks_step: HashMap::new(),
            spell_suggestions: None,
            import_open: false,
            import_text: String::new(),
            import_mode: ImportMode::Combined,
            settings_open: false,
            recorder: Default::default(),
            backups: Default::default(),
            cloud_ui: Default::default(),
            vault: Default::default(),
            cloud: Default::default(),
            update_check: updates::Check::default(),
            activity: activity::Activity::default(),
            audio_cache: None,
            audio_flag: None,
            audio_focus: None,
            audio_scroll: false,
            audio_edit: None,
            voice_catalog: elevenlabs::Client::new(cc.egui_ctx.clone()),
            eleven: elevenlabs::Client::new(cc.egui_ctx.clone()),
            ctx: cc.egui_ctx.clone(),
            player: elevenlabs::Player::default(),
            api_key,
            key_source,
            audio_service_on: key_source != KeySource::None,
            settings_topic: crate::settings::Topic::default(),
            settings_search: String::new(),
            settings_size: crate::settings::Settings::default().settings_size,
            audio_help_open: false,
            gen_active: None,
            gen_queue: VecDeque::new(),
            gen_errors: HashMap::new(),
            gen_confirm: None,
            last_audio_export: None,
            connection: Connection::Unchecked,
            voices: Vec::new(),
            voices_tried: false,
            voice_filter: String::new(),
            previews: HashMap::new(),
            preview_wanted: None,
            playing: None,
            new_char_name: String::new(),
            audio_setup_jump: None,
            side: Side::Text,
            selected_char: None,
            selected_world: None,
            spell_terms: Vec::new(),
            mention_cache: None,
            portraits: HashMap::new(),
            find: FindState::default(),
            undo: Vec::new(),
            scroll_request: None,
            goto: None,
            nav_wait: (None, None, 0),
            last_focus: None,
            fmt_focus: None,
            focus: None,
            log: None,
            sprint: None,
            sprint_done: None,
            sprint_minutes: 25,
            outline_filter: Filter::All,
            bible_map: false,
            card_size: cards::CardSize::default(),
            card_color_by: cards::ColorBy::default(),
            plot_edit: None,
            plot_rename: None,
            plot_scroll_x: 0.0,
            timeline_sel: None,
            timeline_typing: None,
            timeline_focus: false,
            timeline_scroll: false,
            plot_view: plot::PlotView::default(),
            sf_step: 0,
            sf_typing: None,
            pending: None,
            allow_close: false,
            autosave: autosave::Timer::default(),
            was_focused: true,
            message: String::new(),
            last_title: String::new(),
            launcher: true,
            walkthrough_step: None,
            walkthrough_seen: false,
            contextual_help: true,
            recents: crate::recents::load(),
            contact: crate::contact::Contact::load(),
            pdf_open: false,
            pdf_size: crate::pdf::PageSize::default(),
            pdf_chapters_on_right: false,
            settings_saved: crate::settings::Settings::default(),
            launcher_error: String::new(),
            splash_texture: load_splash_texture(&cc.egui_ctx),
            #[cfg(target_os = "macos")]
            native_menu: None,
            shots: None,
            history: History::default(),
        };
        if let Some(dir) = shots_dir {
            app.start_shots(&cc.egui_ctx, dir);
        } else {
            app.apply_settings(&cc.egui_ctx, crate::settings::Settings::load());
            if !app.walkthrough_seen {
                app.walkthrough_step = Some(0);
            }
        }
        app
    }
}

impl App {
    /// Dialogs and floating windows, drawn over whichever view is showing.
    fn windows(&mut self, ctx: &egui::Context) {
        self.walkthrough_ui(ctx);
        self.sprint_done_window(ctx);
        if self.spell_open {
            self.spelling_window(ctx);
        }
        if self.checks_open {
            self.story_checks_window(ctx);
        }
        if self.import_open {
            self.import_window(ctx);
        }
        if self.audio_help_open {
            self.audio_help_window(ctx);
        }
        self.generate_confirm_window(ctx);
        if self.settings_open {
            self.settings_window(ctx);
        }
        self.enrollment_dialog(ctx);
        self.review_restore(ctx);
        if !self.settings_open || self.settings_topic != crate::settings::Topic::Security { self.vault.clear(); }
        if !self.settings_open || self.settings_topic != crate::settings::Topic::Cloud { self.backups.hide(); self.cloud_ui.reset_page(); }
        if self.pdf_open {
            self.pdf_window(ctx);
        }
        self.confirm_window(ctx);
        self.repaint_for_navigation(ctx);
    }
}

impl App {
    /// Frames to repaint for one scroll or goto request. The editor uses a
    /// request on the frame after it is made; one shown in another view
    /// waits until the user opens the Text view.
    const NAV_REPAINTS: u8 = 3;

    fn repaint_for_navigation(&mut self, ctx: &egui::Context) {
        let (scroll, goto, count) = self.nav_wait;
        if self.scroll_request.is_none() && self.goto.is_none() {
            self.nav_wait = (None, None, 0);
            return;
        }
        let count = if (scroll, goto) == (self.scroll_request, self.goto) { count } else { 0 };
        if count < Self::NAV_REPAINTS {
            ctx.request_repaint();
        }
        self.nav_wait = (self.scroll_request, self.goto, count.saturating_add(1));
    }
}

impl eframe::App for App {
    /// In screenshot mode, keep the real pointer out so nothing is hovered,
    /// and feed in the right-click that opens the spelling menu.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.vi_capture(ctx, raw);
        let Some(sh) = &mut self.shots else { return };
        raw.events.retain(|e| {
            !matches!(
                e,
                egui::Event::PointerMoved(_)
                    | egui::Event::PointerButton { .. }
                    | egui::Event::MouseWheel { .. }
                    | egui::Event::MouseMoved(_)
                    | egui::Event::Key { .. }
            )
        });
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        match sh.inject.take() {
            Some(Inject::Press(pos)) => {
                raw.events.push(egui::Event::PointerMoved(pos));
                raw.events.push(button(pos, true));
                sh.inject = Some(Inject::Release(pos));
            }
            Some(Inject::Release(pos)) => raw.events.push(button(pos, false)),
            None => {}
        }
    }

    /// Clear to nothing, so a see-through window shows the desktop behind
    /// the panels; an opaque window's panels cover it anyway.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let look = (if self.transparent { self.opacity } else { 1.0 }, self.terminal);
        if look != self.look_applied {
            crate::theme::apply(&ctx, look.0, look.1);
            self.look_applied = look;
        }
        if self.shots.is_none() {
            self.cloud.tick(&ctx);
            self.recorder.tick(self.cloud.recording_scope(), self.path.as_deref(), &self.book);
            if self.recorder.witness_tick(&ctx, &self.cloud) { self.backups.saved(); }
            self.backups.tick(&ctx,self.cloud.backup_session(),&self.book,self.path.as_deref());
        }
        self.activity_frame(&ctx);
        self.drive_shots(&ctx);
        self.vi_effects(&ctx);
        self.save_settings_if_changed(&ctx);
        self.tick_sprint(&ctx);
        let mut fmt: Option<FormatCmd> = None;

        #[cfg(target_os = "macos")]
        {
            if self.native_menu.is_none() {
                self.native_menu = Some(NativeMenu::new());
            }
            let menu = self.native_menu.as_ref().unwrap();
            menu.backup_access(!self.launcher && self.cloud.backup_owner().is_some(),self.cloud.backup_session().is_some());
            menu.sync(self.spell_on, self.grammar_on, self.focus.is_some(), !self.undo.is_empty());
            for action in menu.poll() {
                match action {
                    MenuAction::New => self.request(&ctx, Pending::New),
                    MenuAction::Open => self.request(&ctx, Pending::Open),
                    MenuAction::Save => {
                        self.save(false);
                    }
                    MenuAction::LocalRestore => self.local_backup_menu(false),
                    MenuAction::CloudRestore => self.cloud_restore_menu(),
                    MenuAction::SaveBackup => self.local_backup_menu(true),
                    MenuAction::SaveAs => {
                        self.save(true);
                    }
                    MenuAction::Import => self.import_open = true,
                    MenuAction::ImportDocument => self.request(&ctx, Pending::ImportDocument),
                    MenuAction::ExportEpub => self.export_epub(),
                    MenuAction::ExportDocx => self.export_docx(),
                    MenuAction::ExportOdt => self.export_odt(),
                    MenuAction::ExportPdf => self.pdf_open = true,
                    MenuAction::ExportMarkdown => self.export(true),
                    MenuAction::ExportText => self.export(false),
                    MenuAction::ExportAudio => {
                        self.go_audio(AudioPage::Review);
                    }
                    MenuAction::Quit => self.request(&ctx, Pending::Quit),
                    MenuAction::Undo => self.menu_history(&ctx, true),
                    MenuAction::Redo => self.menu_history(&ctx, false),
                    MenuAction::OutlineUndo => self.undo_outline(),
                    MenuAction::Find => {
                        self.find.open = true;
                        self.find.focus = true;
                    }
                    MenuAction::FindReplace => {
                        self.find.open = true;
                        self.find.replace = true;
                        self.find.focus = true;
                    }
                    MenuAction::CheckSpelling => self.spell_open = true,
                    MenuAction::CheckStory => self.checks_open = true,
                    MenuAction::ToggleSpell => self.spell_on = !self.spell_on,
                    MenuAction::ToggleGrammar => self.grammar_on = !self.grammar_on,
                    MenuAction::FocusMode => self.toggle_focus(&ctx),
                    MenuAction::Settings => self.settings_open = true,
                    MenuAction::HowTo => ctx.open_url(egui::OpenUrl::new_tab(help::HOW_TO)),
                    MenuAction::Walkthrough => self.walkthrough_step = Some(0),
                    MenuAction::ReportProblem => {
                        ctx.open_url(egui::OpenUrl::new_tab(reporting::report_url()));
                    }
                    MenuAction::Format(cmd) => fmt = Some(cmd),
                    MenuAction::CleanSpacing => {
                        self.clean_manuscript_spacing();
                    }
                }
            }
        }

        if self.launcher {
            #[cfg(not(target_os = "macos"))]
            ui.menu_button("Help", |ui| self.help_menu(ui));
            self.launcher_ui(ui);
            self.windows(&ctx);
            return;
        }

        self.history_shortcuts(&ctx);
        // Shortcuts
        let key = |k: Key| {
            ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, k)))
        };
        if key(Key::S) {
            self.save(false);
        }
        if key(Key::O) {
            self.request(&ctx, Pending::Open);
        }
        // Before ⌘N, which would otherwise take ⇧⌘N too.
        if ctx.input_mut(|i| {
            i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::N))
        }) {
            fmt = Some(FormatCmd::Note);
        }
        if key(Key::N) {
            self.request(&ctx, Pending::New);
        }
        if ctx.input_mut(|i| {
            i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::F))
        }) {
            self.toggle_focus(&ctx);
        }
        if key(Key::F) {
            self.find.open = true;
            self.find.focus = true;
        }
        if key(Key::R) {
            self.find.open = true;
            self.find.replace = true;
            self.find.focus = true;
        }
        if key(Key::B) {
            fmt = Some(FormatCmd::Bold);
        }
        if key(Key::I) {
            fmt = Some(FormatCmd::Italic);
        }
        if key(Key::U) {
            fmt = Some(FormatCmd::Underline);
        }

        self.autosave(&ctx);
        if ctx.input(|i| i.viewport().close_requested())
            && self.dirty
            && !self.allow_close
            && !self.save_automatically()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Pending::Quit);
        }

        let title = format!(
            "{}{} — Wordmill",
            self.book.title,
            if self.dirty { " •" } else { "" }
        );
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }

        if self.focus.is_some() {
            self.sync_spell_names();
            self.focus_ui(ui, fmt);
            self.windows(&ctx);
            return;
        }

        // Menu bar (macOS uses the native menu instead)
        #[cfg(not(target_os = "macos"))]
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                #[cfg(not(target_os = "macos"))]
                ui.menu_button("File", |ui| {
                    if ui.button("New").clicked() {
                        self.request(&ctx, Pending::New);
                        ui.close();
                    }
                    if ui.button("Open…").clicked() {
                        self.request(&ctx, Pending::Open);
                        ui.close();
                    }
                    if ui.button("Save").clicked() {
                        self.save(false);
                        ui.close();
                    }
                    if ui.button("Save As…").clicked() {
                        self.save(true);
                        ui.close();
                    }
                    if self.cloud.backup_owner().is_some() && ui.button("Save As Encrypted Backup…").clicked(){
                        self.local_backup_menu(true);
                        ui.close();
                    }
                    ui.menu_button("Restore",|ui|{
                        if ui.button("Backup…").clicked(){self.local_backup_menu(false);ui.close();}
                        if self.cloud.backup_session().is_some() && ui.button("Cloud Backup…").clicked(){self.cloud_restore_menu();ui.close();}
                    });
                    if ui.button("Import Word or ODT document…").clicked() {
                        self.request(&ctx, Pending::ImportDocument);
                        ui.close();
                    }
                    if ui.button("Import outline & notes…").clicked() {
                        self.import_open = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Export EPUB…").clicked() {
                        self.export_epub();
                        ui.close();
                    }
                    if ui.button("Export Word manuscript…").clicked() {
                        self.export_docx();
                        ui.close();
                    }
                    if ui.button("Export ODT manuscript…").clicked() {
                        self.export_odt();
                        ui.close();
                    }
                    if ui.button("Export PDF…").clicked() {
                        self.pdf_open = true;
                        ui.close();
                    }
                    if ui.button("Export Markdown…").clicked() {
                        self.export(true);
                        ui.close();
                    }
                    if ui.button("Export plain text…").clicked() {
                        self.export(false);
                        ui.close();
                    }
                    if ui.button("Audio script…").clicked() {
                        self.go_audio(AudioPage::Review);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Quit").clicked() {
                        self.request(&ctx, Pending::Quit);
                        ui.close();
                    }
                });
                #[cfg(not(target_os = "macos"))]
                ui.menu_button("Edit", |ui| {
                    for (label, back) in [("Undo", true), ("Redo", false)] {
                        if ui.button(label).clicked() {
                            self.menu_history(&ctx, back);
                            ui.close();
                        }
                    }
                    if ui
                        .add_enabled(!self.undo.is_empty(), egui::Button::new("Undo outline change"))
                        .clicked()
                    {
                        self.undo_outline();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Find…").clicked() {
                        self.find.open = true;
                        self.find.focus = true;
                        ui.close();
                    }
                    if ui.button("Find & Replace…").clicked() {
                        self.find.open = true;
                        self.find.replace = true;
                        self.find.focus = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Check spelling…").clicked() {
                        self.spell_open = true;
                        ui.close();
                    }
                    if ui.button("Check story…").clicked() {
                        self.checks_open = true;
                        ui.close();
                    }
                    if ui
                        .button("Clean up manuscript spacing")
                        .on_hover_text("Remove tabs, leading and double spaces, and blank lines between paragraphs in every section")
                        .clicked()
                    {
                        self.clean_manuscript_spacing();
                        ui.close();
                    }
                    ui.checkbox(&mut self.spell_on, "Underline misspelled words");
                    ui.checkbox(&mut self.grammar_on, "Underline grammar problems");
                });
                ui.menu_button("View", |ui| {
                    if ui.button("Focus mode (Ctrl+Shift+F)").clicked() {
                        self.toggle_focus(ui.ctx());
                        ui.close();
                    }
                });
                #[cfg(not(target_os = "macos"))]
                if ui.button("Settings…").clicked() {
                    self.settings_open = true;
                }
                #[cfg(not(target_os = "macos"))]
                ui.menu_button("Help", |ui| self.help_menu(ui));

            });
        });

        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));

        self.poll_elevenlabs();
        self.sync_spell_names();

        if self.find.open && self.find.focus {
            self.show_text();
        }
        self.workspace_navigation(ui);
        if self.side != Side::Text || self.tab == Tab::Audio {
            self.refresh_mentions();
        }

        let format_visible = self.side == Side::Text && self.tab == Tab::Format;
        if !format_visible {
            self.format_selection = None;
            self.format_dragging = false;
        }
        match self.side {
            Side::Cards => self.cards_tab(ui),
            Side::Plot => self.plot_tab(ui),
            Side::Text if format_visible => self.format_tab(ui, fmt),
            _ => self.edit_tab(ui, fmt),
        }

        self.windows(&ctx);
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_book_autosave(label: &str, original: &str, expected_version: u32) {
        let dir = std::env::temp_dir().join(format!("wordmill-{label}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("book.novel");
        std::fs::write(&path, original).unwrap();
        let start = std::time::Instant::now();
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&context, None, false);
        println!("Headless app initialization: {:.2?}", start.elapsed());
        let start = std::time::Instant::now();
        app.read_book(&path).unwrap();
        println!("Open book in app: {:.2?}", start.elapsed());
        assert_eq!(app.book.format_version, expected_version);
        let chapter = app.book.roots[0].id;
        app.apply(OutlineAction::Rename(chapter, "Autosaved section".into()));
        assert!(app.dirty);

        let frame = |app: &mut App, time| {
            let input = egui::RawInput { time: Some(time), ..Default::default() };
            let mut output = context.egui_ctx.run_ui(input, |ui| app.autosave(ui.ctx()));
            // No renderer consumes texture updates in this headless test.
            output.textures_delta.clear();
        };
        frame(&mut app, 0.0);
        frame(&mut app, autosave::DELAY_SECS - 1.0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let start = std::time::Instant::now();
        frame(&mut app, autosave::DELAY_SECS);
        println!("Autosave with daily snapshot: {:.2?}", start.elapsed());
        assert!(!app.dirty);
        assert_eq!(app.message, "Saved automatically · the earlier book is kept in History");
        let expected = serde_json::to_value(&app.book).unwrap();

        app.read_book(&path).unwrap();
        assert_eq!(app.book.format_version, crate::model::FORMAT_VERSION);
        assert_eq!(app.book.roots[0].title, "Autosaved section");
        assert_eq!(serde_json::to_value(&app.book).unwrap(), expected);

        app.apply(OutlineAction::Rename(chapter, "Manually saved section".into()));
        assert!(app.write_book(path.clone(), false));
        assert!(!app.dirty);
        let expected = serde_json::to_value(&app.book).unwrap();
        app.read_book(&path).unwrap();
        assert_eq!(app.book.roots[0].title, "Manually saved section");
        assert_eq!(serde_json::to_value(&app.book).unwrap(), expected);

        let history_dir = versions::dir_for(&path).unwrap();
        let history = versions::list(&history_dir);
        assert_eq!(history.len(), 1);
        let before_edit = versions::load(&history_dir, &history[0]).unwrap();
        let (original_book, _) = crate::model::parse_book(original).unwrap();
        assert_eq!(serde_json::to_value(before_edit).unwrap(), serde_json::to_value(original_book).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A book written by Wordmill 0.10.3 (format 15) opens, gains
    /// connections and secrets, saves as format 16 in place, and reopens
    /// with them and with everything it had before.
    #[test]
    fn a_format_15_book_keeps_connections_and_secrets_through_a_format_16_save() {
        use crate::model::ConnectionKind;
        let original = include_str!("../tests/fixtures/book-0.10.3.novel");
        let dir = std::env::temp_dir().join(format!("wordmill-format-15-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Don Quixote.novel");
        std::fs::write(&path, original).unwrap();
        let open = |path: &std::path::Path| {
            let context = eframe::CreationContext::_new_kittest(egui::Context::default());
            let mut app = App::new(&context, None, false);
            app.read_book(path).unwrap();
            app
        };

        let mut app = open(&path);
        assert_eq!(app.book.format_version, 15);
        assert_eq!(app.path.as_deref(), Some(path.as_path()), "a format 15 book saves in place");
        assert!(app.book.connections.is_empty() && app.book.secrets.is_empty());
        let before = serde_json::to_value(&app.book).unwrap();
        assert_eq!(before["characters"][0]["questionnaire"]["wants"], "To revive knight-errantry.", "format 15 data read");

        let character = |app: &App, name: &str| app.book.characters.iter().find(|c| c.name == name).unwrap().id;
        let (quixote, sancho) = (character(&app, "Don Quixote"), character(&app, "Sancho Panza"));
        let inn = app.book.world.iter().find(|e| e.name == "The Inn").unwrap().id;
        let (chapter, _, _) = *app.book.flatten().last().unwrap();
        app.snapshot();
        let tie = app.book.add_connection(quixote, sancho, ConnectionKind::Relationship).unwrap();
        app.book.connections[0].label = "knight and squire".into();
        app.book.connections[0].notes = "Sancho stays for the island.".into();
        app.book.add_connection(sancho, inn, ConnectionKind::Location).unwrap();
        let secret = app.book.add_secret(Some(quixote), Some(inn));
        let s = app.book.secrets.iter_mut().find(|s| s.id == secret).unwrap();
        s.text = "The inn is no castle.".into();
        s.set_knows(sancho, true);
        s.knowers[1].learns_in = Some(chapter);
        s.revealed_in = Some(chapter);
        let (connections, secrets) = (app.book.connections.clone(), app.book.secrets.clone());
        app.dirty = true;
        assert!(app.write_book(path.clone(), false));

        let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["format_version"], 16);
        assert_eq!(saved["connections"].as_array().unwrap().len(), 2);
        assert_eq!(saved["secrets"][0]["text"], "The inn is no castle.");

        let again = open(&path);
        assert_eq!(again.book.format_version, 16);
        assert_eq!(again.path.as_deref(), Some(path.as_path()));
        assert_eq!(again.book.connections, connections);
        assert_eq!(again.book.secrets, secrets);
        assert_eq!(again.book.connections.iter().find(|c| c.id == tie).unwrap().other(sancho), Some(quixote));
        // Everything the format 15 book had is still there, unchanged.
        let strip = |mut v: serde_json::Value| {
            for key in ["format_version", "next_id", "connections", "secrets"] {
                v.as_object_mut().unwrap().remove(key);
            }
            v
        };
        assert_eq!(strip(serde_json::to_value(&again.book).unwrap()), strip(before));
        // And the format 15 file is kept in the book's history.
        let history = versions::dir_for(&path).unwrap();
        let kept = versions::list(&history).iter().map(|v| versions::load(&history, v).unwrap()).collect::<Vec<_>>();
        let (original_book, _) = crate::model::parse_book(original).unwrap();
        assert!(kept.iter().any(|b| serde_json::to_value(b).unwrap() == serde_json::to_value(&original_book).unwrap()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn autosave_upgrades_an_older_book_and_keeps_its_history() {
        check_book_autosave("legacy-book", include_str!("../tests/fixtures/book-0.2.0.novel"), 2);
    }

    #[test]
    #[ignore = "requires WORDMILL_LONG_BOOK pointing to the generated Jane Eyre fixture"]
    fn long_book_app_autosave() {
        let path = std::env::var_os("WORDMILL_LONG_BOOK").expect("set WORDMILL_LONG_BOOK");
        let original = std::fs::read_to_string(path).unwrap();
        check_book_autosave("long-book-autosave", &original, 15);
    }

    #[test]
    #[ignore = "requires WORDMILL_LONG_BOOK pointing to the generated Jane Eyre fixture"]
    fn long_book_edit_typing() {
        let path = std::env::var_os("WORDMILL_LONG_BOOK").expect("set WORDMILL_LONG_BOOK");
        let ctx = egui::Context::default();
        let creation = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&creation, None, false);
        app.read_book(std::path::Path::new(&path)).unwrap();
        let section = app.book.roots[0].id;
        app.selected = Some(section);
        let original = app.book.roots[0].body.clone();
        let frame = |app: &mut App, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.edit_tab(ui, None));
            output.textures_delta.clear();
        };
        frame(&mut app, vec![]);
        let editor = egui::Id::unique(("body", section));
        ctx.memory_mut(|memory| memory.request_focus(editor));

        let mut samples = Vec::new();
        for ch in "A sentence.".chars() {
            let start = std::time::Instant::now();
            frame(&mut app, vec![egui::Event::Text(ch.to_string())]);
            samples.push(start.elapsed());
        }
        samples.sort_unstable();
        println!("Edit input frame median: {:.2?}, slowest: {:.2?}", samples[samples.len() / 2], samples.last().unwrap());
        assert!(app.book.roots[0].body.contains("A sentence."));
        assert_eq!(app.book.roots[0].body.len(), original.len() + "A sentence.".len());
        assert!(app.dirty);
    }

    #[test]
    fn autosave_protects_a_book_from_a_newer_format() {
        let dir = std::env::temp_dir().join(format!("wordmill-newer-book-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("future.novel");
        let mut future = Book::default();
        future.format_version += 1;
        let mut original = serde_json::to_value(future).unwrap();
        original["future_field"] = serde_json::json!({"preserve": true});
        let bytes = serde_json::to_string(&original).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&context, None, false);
        app.read_book(&path).unwrap();
        assert!(app.path.is_none());
        assert!(app.message.contains("newer version"));
        let chapter = app.book.roots[0].id;
        app.apply(OutlineAction::Rename(chapter, "Edited".into()));
        assert!(app.dirty);
        assert!(!app.save_automatically());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_scroll_request_off_the_text_view_stops_repainting() {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&context, None, false);
        let chapter = app.book.roots[0].id;
        app.side = Side::Cards;
        // Clicking a card asks the editor to scroll there, but the editor
        // isn't drawn in Cards, so nothing takes the request.
        app.apply(OutlineAction::Select(chapter));
        let frame = |app: &mut App| {
            let mut output = context.egui_ctx.run_ui(egui::RawInput::default(), |ui| app.repaint_for_navigation(ui.ctx()));
            output.textures_delta.clear();
            output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
        };
        let delays: Vec<_> = (0..10).map(|_| frame(&mut app)).collect();
        assert!(app.scroll_request.is_some(), "the request waits for the Text view");
        // egui repaints a new context's first frame once more on its own.
        assert!(
            delays[App::NAV_REPAINTS as usize + 1..].iter().all(|d| !d.is_zero()),
            "repainted every frame for a request nobody takes: {delays:?}"
        );
        // A new request repaints again.
        app.goto = Some((chapter, 0));
        assert!(frame(&mut app).is_zero());
    }

    #[test]
    fn a_no_op_preserves_a_full_undo_history() {
        let context = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&context, None, false);
        for i in 0..MAX_UNDO {
            app.book.title = format!("Draft {i}");
            app.snapshot();
        }

        let section = app.book.roots[0].id;
        app.apply(OutlineAction::Up(section));

        assert_eq!(app.undo.len(), MAX_UNDO);
        assert!(matches!(&app.undo[0], outline::Undo::Metadata(b, _) if b.title == "Draft 0"));
        assert!(!app.dirty);
    }
}
