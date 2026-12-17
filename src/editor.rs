mod projection;
pub(crate) mod history;

pub(crate) fn visible_text(source: &str) -> String {
    Projection::new(source).visible
}

use crate::format::{self, InlineStyle, ListKind, ParagraphStyle, Style};
use crate::grammar::{self, Found, GrammarChecker};
use crate::model::{Node, NodeId};
use crate::search::{self, Query};
use crate::spell::SpellChecker;
use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Align, Color32, FontFamily, FontId, Id, Key, Modifiers, Stroke, TextBuffer};
use crate::vi::{self, Cur, ViKey};
use std::{cell::RefCell, ops::Range, sync::Arc};
use projection::{Buffer, Projection};

/// Word's "double" line spacing is about 2 x 1.15 of the font size.
const DOUBLE_SPACING: f32 = 2.3;
const SINGLE_SPACING: f32 = 1.45;
/// Standard manuscript: 0.5" first-line indent at 12 pt = 3 em.
const INDENT_EM: f32 = 3.0;
const LIST_INSET_EM: f32 = 1.5;
/// Standard manuscript: 6.5" text column at 12 pt = 39 em.
const COLUMN_EM: f32 = 39.0;

pub use crate::fonts::{SERIF, SERIF_BOLD};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatCmd {
    Bold,
    Italic,
    Underline,
    Heading(u8),
    Body,
    UnorderedList,
    OrderedList,
    Note,
}

pub enum SpellAction {
    Ignore(String),
    Add(String),
    /// Ignore a grammar issue for this session: its rule and flagged text.
    IgnoreGrammar((String, String)),
    /// Turn off one of the grammar rules.
    GrammarRuleOff(String),
}

pub struct Env<'a> {
    pub spell: Option<&'a SpellChecker>,
    pub grammar: Option<&'a GrammarChecker>,
    pub spell_actions: &'a mut Vec<SpellAction>,
    pub query: Option<&'a Query>,
    pub current: Option<(NodeId, Range<usize>)>,
    /// The egui text-edit ID targeted by a pending format command.
    pub fmt: Option<(Id, FormatCmd)>,
    pub goto: Option<(NodeId, usize)>,
    pub font_size: f32,
    /// Standard manuscript layout: double-spaced, first-line indent, 6.5" column.
    pub manuscript: bool,
    /// The console look: monospace, 80 columns, tight lines.
    pub terminal: bool,
    /// When checking only on save: what the last check found. `None` checks
    /// as you type.
    pub memo: Option<&'a mut Option<Checked>>,
    /// vi keys, when they're on.
    pub vi: Option<ViEnv<'a>>,
    pub last_focus: &'a mut Option<NodeId>,
}

/// vi for the body editor: its state, the keys caught this frame, and what
/// it asks the app to do.
pub struct ViEnv<'a> {
    pub vi: &'a mut vi::Vi,
    pub keys: Vec<ViKey>,
    pub effects: &'a mut Vec<vi::Effect>,
    /// The last frame's layout and the text it was laid out from, for `j`
    /// and `k` by screen rows.
    pub layout: &'a mut Option<(String, Arc<egui::Galley>)>,
    /// The cursor vi last showed and the egui selection it showed it with.
    /// If the selection is still the same, vi's cursor is still right;
    /// otherwise the mouse moved it.
    pub shown: &'a mut Option<((usize, usize), Cur)>,
}

/// Forget every text box's undo history and caret, and the formatting
/// snapshots kept beside them. Widget ids come from section and entry ids,
/// which start at 1 in every book, so after opening another book they would
/// otherwise undo into the text of the book before.
pub fn forget_text_history(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.remove_by_type::<TextEditState>();
        d.remove_by_type::<history::History>();
        d.remove_by_type::<projection::UndoSnapshots>();
        d.remove_by_type::<PendingInline>();
    });
}

/// The egui ID of a section's body editor.
pub fn body_id(node: NodeId) -> Id {
    Id::unique(("body", node))
}

/// `j` and `k` by the rows on screen, and Ctrl-f by the rows that fit in
/// `view`, the height of the visible part of the page.
struct GalleyRows<'a>(&'a egui::Galley, f32);

impl vi::Rows for GalleyRows<'_> {
    fn page(&self) -> usize {
        let row = self.0.rows.first().map_or(0.0, |r| r.height());
        if row <= 0.0 {
            return 1;
        }
        ((self.1 / row) as usize).saturating_sub(2).max(1)
    }

    fn down(&self, at: usize, n: isize, want: &mut Option<f32>) -> Option<usize> {
        let g = self.0;
        let mut c = CCursor::new(at);
        for _ in 0..n.unsigned_abs() {
            let row = g.layout_from_cursor(c).row;
            if n < 0 && row == 0 || n > 0 && row + 1 >= g.rows.len() {
                break;
            }
            let (next, h) = if n > 0 { g.cursor_down_one_row(&c, *want) } else { g.cursor_up_one_row(&c, *want) };
            c = next;
            *want = h;
        }
        Some(c.index.0)
    }
}

/// How far vi's `z`, Ctrl-e and Ctrl-y scroll the page, in points: the
/// editor sets it and the page's scroll area takes it next frame. Scrolling
/// this way is exact and at once, where `scroll_to_rect` lags a frame and
/// can lose a key repeated before it lands.
pub fn vi_scroll_id() -> Id {
    Id::unique("vi_scroll_by")
}

/// Show vi's cursor, or its Visual selection, as the text edit's selection,
/// and remember it so the next frame knows vi's cursor is still right.
fn show_vi_cursor(ctx: &egui::Context, id: Id, mut state: TextEditState, v: &mut ViEnv, text: &str, cur: Cur) {
    let range = match v.vi.selection(text, cur.at) {
        Some((lo, hi)) if cur.at < cur.anchor => CCursorRange::two(CCursor::new(hi), CCursor::new(lo)),
        Some((lo, hi)) => CCursorRange::two(CCursor::new(lo), CCursor::new(hi)),
        None => CCursorRange::one(CCursor::new(cur.at)),
    };
    *v.shown = Some(((range.primary.index.0, range.secondary.index.0), cur));
    state.cursor.set_char_range(Some(range));
    state.store(ctx, id);
}

/// After Ctrl-e or Ctrl-y: where the cursor at `at` goes to stay inside
/// `clip`, on the nearest row fully on screen and near the same column.
/// `None` when it's already on screen. `pos` is where the galley is drawn.
fn onto_screen(g: &egui::Galley, pos: egui::Vec2, at: usize, clip: egui::Rect) -> Option<usize> {
    let rect = |c: CCursor| g.pos_from_cursor(c).translate(pos);
    let now = rect(CCursor::new(at));
    let x = now.left() - pos.x;
    // Half a point of slack for rows that end exactly at the edge.
    let (above, below) = (clip.top() - 0.5, clip.bottom() + 0.5);
    let mut c;
    if now.top() < above {
        c = g.cursor_from_pos(egui::vec2(x, clip.top() - pos.y));
        while rect(c).top() < above {
            let (next, _) = g.cursor_down_one_row(&c, Some(x));
            if next == c {
                break;
            }
            c = next;
        }
    } else if now.bottom() > below {
        c = g.cursor_from_pos(egui::vec2(x, clip.bottom() - pos.y));
        while rect(c).bottom() > below {
            let (next, _) = g.cursor_up_one_row(&c, Some(x));
            if next == c {
                break;
            }
            c = next;
        }
    } else {
        return None;
    }
    Some(c.index.0)
}

/// vi's cursor, from egui's selection: the one vi showed if nothing has
/// moved it since.
fn vi_cursor(range: Option<CCursorRange>, shown: &Option<((usize, usize), Cur)>) -> Cur {
    let Some(r) = range else { return Cur::default() };
    let pair = (r.primary.index.0, r.secondary.index.0);
    match shown {
        Some((p, cur)) if *p == pair => *cur,
        _ => Cur { anchor: pair.1, at: pair.0 },
    }
}

/// Columns of the terminal editor.
pub const TERMINAL_COLUMNS: f32 = 80.0;
/// A monospace glyph is about this many ems wide.
const MONO_EM: f32 = 0.6;
const TERMINAL_SPACING: f32 = 1.25;

/// The margin between the edge of the page and its text, on each side.
pub const PAGE_MARGIN: i8 = 32;

/// The width of the terminal editor's text column at font `size`.
pub fn terminal_width(size: f32) -> f32 {
    size * MONO_EM * TERMINAL_COLUMNS
}

/// The width of the page the terminal editor sits on: its 80 columns and
/// the page's margins.
pub fn terminal_page_width(size: f32) -> f32 {
    terminal_width(size) + 2.0 * PAGE_MARGIN as f32
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    crate::theme::add_system_ui_font(&mut fonts);
    crate::fonts::install(&mut fonts);
    ctx.set_fonts(fonts);
}

fn serif(bold: bool, size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(if bold { SERIF_BOLD } else { SERIF }.into()))
}

fn contains(list: &[Range<usize>], pos: usize) -> bool {
    let i = list.partition_point(|r| r.end <= pos);
    list.get(i).is_some_and(|r| r.start <= pos)
}

/// Spelling and grammar checkers for a text, if they're on.
#[derive(Clone, Copy, Default)]
struct Checks<'a> {
    spell: Option<&'a SpellChecker>,
    grammar: Option<&'a GrammarChecker>,
}

/// Spelling is underlined in red and grammar in blue, as most editors do.
const SPELLING_RED: Color32 = Color32::from_rgb(220, 50, 50);
const GRAMMAR_BLUE: Color32 = Color32::from_rgb(40, 110, 225);

/// How editor text looks: its size, its colours (`weak` for the formatting
/// markers) and whether it's in manuscript layout.
#[derive(Clone, Copy)]
struct Look {
    size: f32,
    color: Color32,
    weak: Color32,
    manuscript: bool,
    terminal: bool,
    /// Behind inline notes: a sticky-note amber.
    note: Color32,
}

/// The fill behind inline notes, in light or dark mode.
pub fn note_fill(visuals: &egui::Visuals) -> Color32 {
    if visuals.dark_mode { Color32::from_rgb(0x4A, 0x3F, 0x24) } else { Color32::from_rgb(0xF7, 0xEB, 0xC6) }
}

fn build_job(
    text: &str,
    wrap: f32,
    look: Look,
    highlights: &[Range<usize>],
    current: Option<&Range<usize>>,
) -> LayoutJob {
    let Look { size, color, weak, manuscript, terminal, note } = look;
    // The console look sets everything in one monospace face, single-spaced.
    let manuscript = manuscript && !terminal;
    let spans = format::spans(text);
    let hidden = projection::hidden_markers(text, &spans);
    let span_ranges: Vec<Range<usize>> = spans.iter().map(|s| s.0.clone()).collect();
    let mut points = vec![0, text.len()];
    for r in span_ranges.iter().chain(highlights).chain(&hidden) {
        points.push(r.start);
        points.push(r.end);
    }
    // Break sections at paragraph starts so each can carry the first-line indent.
    points.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    points.sort_unstable();
    points.dedup();

    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let marker = hidden.partition_point(|r| r.end <= a);
        if hidden.get(marker).is_some_and(|r| r.contains(&a)) {
            continue;
        }
        let si = span_ranges.partition_point(|r| r.end <= a);
        let style: Style = spans.get(si).map(|s| s.1).unwrap_or_default();
        let scale = match style.heading {
            1 => 1.7,
            2 => 1.4,
            3 => 1.2,
            _ => 1.0,
        };
        let mut fmt = TextFormat {
            // Notes are set in the interface font so they read as yours, not the book's.
            font_id: if terminal {
                FontId::monospace(size * scale)
            } else if style.note {
                FontId::proportional(size * scale * 0.9)
            } else {
                serif(style.bold || style.heading > 0, size * scale)
            },
            color: if style.marker { weak } else { color },
            italics: style.italic,
            line_height: Some(
                size * scale
                    * if terminal {
                        TERMINAL_SPACING
                    } else if manuscript && style.heading == 0 {
                        DOUBLE_SPACING
                    } else {
                        SINGLE_SPACING
                    },
            ),
            ..Default::default()
        };
        let para_start = a == 0 || text.as_bytes()[a - 1] == b'\n';
        let indent = if !para_start {
            0.0
        } else if style.list {
            size * if manuscript { INDENT_EM } else { LIST_INSET_EM }
        } else if manuscript && style.heading == 0 {
            size * INDENT_EM
        } else {
            0.0
        };
        if style.note {
            fmt.background = note;
        }
        if style.underline && !style.marker {
            fmt.underline = Stroke::new(1.0, color);
        }
        if current.is_some_and(|c| c.start <= a && a < c.end) {
            fmt.background = Color32::from_rgb(255, 150, 40);
            fmt.color = Color32::BLACK;
        } else if contains(highlights, a) {
            fmt.background = Color32::from_rgba_unmultiplied(255, 220, 0, 120);
        }
        if style.marker && style.list && text[a..b].trim_start().starts_with('-') {
            job.append(&text[a..b].replacen('-', "\u{2022}", 1), indent, fmt);
        } else {
            job.append(&text[a..b], indent, fmt);
        }
    }
    job
}

/// Keep soft-wrapped list lines aligned with the text after the marker.
fn layout_editor_job(ui: &egui::Ui, job: LayoutJob, source: &str) -> std::sync::Arc<egui::Galley> {
    let original = ui.fonts_mut(|fonts| fonts.layout_job(job));
    if !original.job.wrap.max_width.is_finite()
        || !source.lines().any(|line| matches!(ParagraphStyle::of(line), ParagraphStyle::List(_)))
    {
        return original;
    }

    let mut rows = Vec::with_capacity(original.rows.len());
    let mut adjusted = false;
    let mut y_offset = 0.0;
    let mut line_start = 0;
    let paragraphs = original.rows.split_inclusive(|row| row.ends_with_newline);
    for ((paragraph, source_line), visible_line) in paragraphs.zip(source.split('\n')).zip(original.job.text.split('\n')) {
        let first = &paragraph[0];
        let last = &paragraph[paragraph.len() - 1];
        let prefix = format::paragraph_prefix_len(source_line);
        let continuation = if paragraph.len() > 1
            && matches!(ParagraphStyle::of(source_line), ParagraphStyle::List(_))
            && prefix < first.glyphs.len()
        {
            let indent = first.x_offset(egui::text::CharIndex(prefix));
            let first_line_bytes = char_to_byte(visible_line, first.glyphs.len());
            // Read the split from the same displayed string the fonts laid out.
            let tail_start = line_start + first_line_bytes;
            let tail_end = line_start + visible_line.len();
            let mut tail = LayoutJob::default();
            tail.wrap.max_width = (original.job.wrap.max_width - indent).max(1.0);
            let sections = &original.job.sections;
            let first_section = sections.partition_point(|section| section.byte_range.end.0 <= tail_start);
            for section in sections[first_section..].iter().take_while(|section| section.byte_range.start.0 < tail_end) {
                let start = section.byte_range.start.0.max(tail_start);
                let end = section.byte_range.end.0.min(tail_end);
                if start < end {
                    tail.append(&original.job.text[start..end], 0.0, section.format.clone());
                }
            }
            let tail = ui.fonts_mut(|fonts| fonts.layout_job(tail));
            Some((indent, tail))
        } else {
            None
        };
        if let Some((indent, tail)) = continuation {
            adjusted = true;
            let mut first = first.clone();
            first.pos.y += y_offset;
            let top = first.rect().bottom();
            rows.push(first);
            rows.extend(tail.rows.iter().cloned().map(|mut row| {
                row.pos += egui::vec2(indent, top);
                row
            }));
            let end = rows.last_mut().unwrap();
            end.ends_with_newline = last.ends_with_newline;
            y_offset = end.rect().bottom() - last.rect().bottom();
        } else {
            rows.extend(paragraph.iter().cloned().map(|mut row| {
                row.pos.y += y_offset;
                row
            }));
        }
        line_start += visible_line.len() + 1;
    }

    if !adjusted {
        return original;
    }
    let mut galley = (*original).clone();
    galley.rect.max.y += y_offset;
    galley.rect.max.x = rows.iter().map(|row| row.rect().right()).fold(0.0, f32::max);
    galley.mesh_bounds = rows.iter().fold(egui::Rect::NOTHING, |bounds, row| {
        bounds.union(row.visuals.mesh_bounds.translate(row.pos.to_vec2()))
    });
    galley.num_vertices = rows.iter().map(|row| row.visuals.mesh.vertices.len()).sum();
    galley.num_indices = rows.iter().map(|row| row.visuals.mesh.indices.len()).sum();
    galley.rows = rows;
    std::sync::Arc::new(galley)
}

/// A misspelled word or a grammar issue, for the right-click menu.
#[derive(Clone)]
enum Flag {
    Spelling(Range<usize>),
    Grammar(Found),
}

impl Flag {
    fn range(&self) -> &Range<usize> {
        match self {
            Flag::Spelling(r) => r,
            Flag::Grammar(f) => &f.range,
        }
    }

    /// The same flag over `range`, where its words have moved to.
    fn moved(&self, range: Range<usize>) -> Flag {
        match self {
            Flag::Spelling(_) => Flag::Spelling(range),
            Flag::Grammar(f) => Flag::Grammar(Found { range, ..f.clone() }),
        }
    }
}

/// Everything flagged in `text`, spelling first so it wins where both apply.
fn flags(text: &str, checks: Checks) -> Vec<Flag> {
    let spelling = checks.spell.map(|s| s.misspellings(text)).unwrap_or_default().into_iter().map(Flag::Spelling);
    let grammar = checks.grammar.map(|g| g.issues(text)).unwrap_or_default().into_iter().map(Flag::Grammar);
    spelling.chain(grammar).collect()
}

/// What spelling and grammar found in a section's text when it was last
/// checked, for checking only on save. Edited paragraphs lose their flags
/// until the next check; the rest keep theirs.
pub struct Checked {
    node: NodeId,
    text: String,
    flags: Vec<Flag>,
    /// Grammar had answered for every paragraph.
    settled: bool,
    /// Which checks were on: (spelling, grammar).
    with: (bool, bool),
}

impl Checked {
    fn of(node: NodeId, text: &str, checks: Checks) -> Self {
        let with = (checks.spell.is_some(), checks.grammar.is_some());
        let mut c = Checked { node, text: text.to_string(), flags: Vec::new(), settled: false, with };
        c.refresh(checks);
        c
    }

    /// Check the saved text again, to pick up grammar answers that came
    /// after the save.
    fn refresh(&mut self, checks: Checks) {
        self.flags = flags(&self.text, checks);
        self.settled = checks.grammar.is_none_or(|g| g.settled());
    }

    /// The flags moved onto `text`: those in paragraphs before and after
    /// the edited ones, shifted to where those paragraphs are now.
    fn carried_to(&self, text: &str) -> Vec<Flag> {
        if text == self.text {
            return self.flags.clone();
        }
        let (old, new) = (self.text.as_bytes(), text.as_bytes());
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let room = old.len().min(new.len()) - prefix;
        let suffix = old.iter().rev().zip(new.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
        // Paragraphs wholly before the edit end at or before `head`; those
        // wholly after it start at or after `tail` in the old text.
        let head = old[..prefix].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let tail_from = old.len() - suffix;
        let tail = if tail_from == 0 || old[tail_from - 1] == b'\n' {
            tail_from
        } else {
            old[tail_from..].iter().position(|&b| b == b'\n').map_or(usize::MAX, |i| tail_from + i + 1)
        };
        let shift = |b: usize| b + new.len() - old.len();
        self.flags
            .iter()
            .filter_map(|f| {
                let r = f.range();
                if r.end <= head {
                    Some(f.clone())
                } else if r.start >= tail {
                    Some(f.moved(shift(r.start)..shift(r.end)))
                } else {
                    None
                }
            })
            .collect()
    }
}

/// Byte ranges to underline and their colours. Spelling wins where a word
/// has both, and overlapping grammar issues keep the first.
fn marks(flags: &[Flag]) -> Vec<(Range<usize>, Color32)> {
    let mut out: Vec<(Range<usize>, Color32)> = Vec::new();
    for f in flags {
        let color = match f {
            Flag::Spelling(_) => SPELLING_RED,
            Flag::Grammar(_) => GRAMMAR_BLUE,
        };
        let r = f.range().clone();
        if !out.iter().any(|(o, _)| o.start < r.end && r.start < o.end) {
            out.push((r, color));
        }
    }
    out
}

/// Draw `marks` a little below the baseline of their words. egui's own
/// underline sits at the bottom of the line, which in double spacing is
/// nearer the next line than the word it marks.
fn paint_marks(ui: &egui::Ui, galley: &egui::Galley, origin: egui::Pos2, marks: &[(Range<usize>, Color32)], size: f32) {
    if marks.is_empty() {
        return;
    }
    let painter = ui.painter();
    let drop = (size * 0.2).max(2.0);
    let mut first = 0; // char index of the row's first glyph
    for row in &galley.rows {
        let n = row.glyphs.len();
        for (r, color) in marks {
            let (s, e) = (r.start.max(first), r.end.min(first + n));
            if s >= e {
                continue;
            }
            let (a, b) = (&row.glyphs[s - first], &row.glyphs[e - 1 - first]);
            let y = origin.y + row.pos.y + a.pos.y + drop;
            let x0 = origin.x + row.pos.x + a.pos.x;
            let x1 = origin.x + row.pos.x + b.pos.x + b.advance_width;
            painter.hline(x0..=x1, y, Stroke::new(1.5, *color));
        }
        first += row.char_count_including_newline().0;
    }
}

fn byte_to_char(s: &str, b: usize) -> usize {
    s[..b.min(s.len())].chars().count()
}

fn char_to_byte(s: &str, c: usize) -> usize {
    s.char_indices().nth(c).map_or(s.len(), |(b, _)| b)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormattingState {
    pub inline: [InlineSelection; 3],
    pub paragraph: ParagraphStyle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InlineSelection {
    #[default]
    Off,
    On,
    Mixed,
}

pub fn formatting_state(ctx: &egui::Context, id: Id, text: &str) -> FormattingState {
    let Some(selection) = TextEditState::load(ctx, id).and_then(|state| state.cursor.char_range()) else {
        return FormattingState::default();
    };
    let projection = Projection::new(text);
    let [a, b] = selection.sorted_cursors();
    let pending = ctx.data(|d| d.get_temp::<PendingInline>(id.with("pending_inline")))
        .filter(|p| selection.is_empty() && a.index.0 == p.position);
    let range = source_selection(text, &projection, a.index.0..b.index.0);
    selection_formatting(text, range, pending.map(|p| p.styles))
}

fn source_selection(text: &str, projection: &Projection, range: Range<usize>) -> Range<usize> {
    let left = projection.source_end(range.start);
    let right = projection.source_start(range.start, text.len());
    if range.is_empty() {
        // At formatting edges, prefer the side of the marker that shares the
        // neighboring word, so the caret can still format that word.
        let at = if left < right && range.start > 0
            && text[..left].chars().next_back().is_some_and(char::is_alphanumeric)
        {
            left
        } else {
            right
        };
        let at = byte_to_char(text, at);
        return at..at;
    }
    byte_to_char(text, right)..byte_to_char(text, projection.source_end(range.end).max(right))
}

pub fn selection_formatting(text: &str, range: Range<usize>, pending: Option<[bool; 3]>) -> FormattingState {
    let start = char_to_byte(text, range.start);
    let end = char_to_byte(text, range.end);
    let bounds = format::selected_paragraphs(text, &range);
    let selected = &text[bounds.clone()];
    let mut paragraphs = selected.split('\n').map(ParagraphStyle::of);
    let paragraph = paragraphs.next().unwrap_or_default();
    let paragraph = if paragraphs.any(|p| p != paragraph) { ParagraphStyle::Mixed } else { paragraph };
    let mut active = [false; 3];
    let mut inactive = [false; 3];
    let spans = format::spans(selected);
    let start = start - bounds.start;
    let end = end - bounds.start;
    let mut record = |style: Style| {
        for (i, kind) in InlineStyle::ALL.into_iter().enumerate() {
            active[i] |= kind.active(style);
            inactive[i] |= !kind.active(style);
        }
    };
    if range.is_empty() {
        // Marker runs remember the style before the toggle, so each side of a marker
        // reports the same style as typing on that side.
        if let Some((_, style)) = spans.iter().find(|(r, _)| r.contains(&start)) {
            record(*style);
        } else if let Some((_, style)) = spans.last().filter(|(_, style)| !style.marker) {
            record(*style);
        }
    } else {
        for (r, style) in spans {
            if !style.marker && r.start < end && r.end > start
                && selected[r.start.max(start)..r.end.min(end)].chars().any(|c| !matches!(c, '\r' | '\n'))
            {
                record(style);
            }
        }
    }
    let inline = std::array::from_fn(|i| {
        if let Some(pending) = pending {
            if pending[i] { InlineSelection::On } else { InlineSelection::Off }
        } else {
            match (active[i], inactive[i]) {
                (true, true) => InlineSelection::Mixed,
                (true, false) => InlineSelection::On,
                _ => InlineSelection::Off,
            }
        }
    });
    FormattingState { inline, paragraph }
}

pub fn format_range(text: &mut String, range: Range<usize>, command: FormatCmd) -> Range<usize> {
    match command {
        FormatCmd::Bold => format::toggle_inline(text, range, InlineStyle::Bold),
        FormatCmd::Italic => format::toggle_inline(text, range, InlineStyle::Italic),
        FormatCmd::Underline => format::toggle_inline(text, range, InlineStyle::Underline),
        FormatCmd::Heading(level) => format::toggle_heading(text, range, level),
        FormatCmd::Body => format::clear_paragraph_style(text, range),
        FormatCmd::UnorderedList => format::toggle_list(text, range, ListKind::Unordered),
        FormatCmd::OrderedList => format::toggle_list(text, range, ListKind::Ordered),
        FormatCmd::Note => format::toggle_note(text, range),
    }
}

/// Apply a formatting command to the selection stored for text edit `id`.
/// Restores the resulting selection and gives focus back to the edit.
/// Returns whether the command changed the stored text.
pub fn apply_format(ui: &egui::Ui, id: Id, text: &mut String, cmd: FormatCmd) -> bool {
    let state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let visible = state.cursor.char_range().map_or(0..0, |range| {
        let [a, b] = range.sorted_cursors();
        a.index.0..b.index.0
    });
    let projection = Projection::new(text);
    let sel = source_selection(text, &projection, visible.clone());
    let inline = match cmd {
        FormatCmd::Bold => Some(InlineStyle::Bold),
        FormatCmd::Italic => Some(InlineStyle::Italic),
        FormatCmd::Underline => Some(InlineStyle::Underline),
        _ => None,
    };
    let pending_id = id.with("pending_inline");
    if let Some(style) = inline {
        let caret = sel.is_empty().then_some(sel.start);
        let range = caret.map_or(sel, |at| format::word_at_caret(text, at));
        if range.is_empty() {
            let position = visible.start;
            let mut pending = ui.data(|d| d.get_temp::<PendingInline>(pending_id))
                .filter(|pending| pending.position == position)
                .unwrap_or(PendingInline { position, styles: [false; 3] });
            pending.styles[style as usize] ^= true;
            ui.data_mut(|d| d.insert_temp(pending_id, pending));
            ui.memory_mut(|m| m.request_focus(id));
            return false;
        }
        ui.data_mut(|d| d.remove::<PendingInline>(pending_id));
        let before = text.clone();
        let offset = caret.map(|at| at.saturating_sub(range.start));
        let new = format_range(text, range, cmd);
        let new = offset.map_or(new.clone(), |offset| {
            let at = (new.start + offset).min(new.end);
            at..at
        });
        store_format_cursor(ui, id, state, text, new);
        return *text != before;
    }
    ui.data_mut(|d| d.remove::<PendingInline>(pending_id));
    let old_len = text.len();
    let new = format_range(text, sel, cmd);
    if cmd == FormatCmd::Body && text.len() == old_len {
        return false;
    }
    store_format_cursor(ui, id, state, text, new);
    true
}

fn store_format_cursor(ui: &egui::Ui, id: Id, mut state: TextEditState, text: &str, range: Range<usize>) {
    let projection = Projection::new(text);
    let start = projection.visible_index(char_to_byte(text, range.start));
    let end = projection.visible_index(char_to_byte(text, range.end));
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(start), CCursor::new(end))));
    state.store(ui.ctx(), id);
    ui.memory_mut(|m| m.request_focus(id));
}

#[derive(Clone, Copy)]
struct PendingInline {
    position: usize,
    styles: [bool; 3],
}

/// Add markers to the next insertion event so TextEdit records it in its own undo history.
fn format_next_input(ui: &egui::Ui, id: Id) {
    let pending_id = id.with("pending_inline");
    let Some(pending) = ui.data(|d| d.get_temp::<PendingInline>(pending_id)) else { return };
    let cursor = TextEditState::load(ui.ctx(), id).and_then(|state| state.cursor.char_range());
    if !ui.memory(|m| m.has_focus(id))
        || !cursor.is_some_and(|c| c.is_empty() && c.primary.index.0 == pending.position)
        || !pending.styles.contains(&true)
    {
        ui.data_mut(|d| d.remove::<PendingInline>(pending_id));
        return;
    }
    let markers: String = InlineStyle::ALL.into_iter().zip(pending.styles)
        .filter_map(|(style, on)| on.then_some(style.marker())).collect();
    let cancel = ui.input_mut(|input| {
        for event in &mut input.events {
            match event {
                egui::Event::PointerButton { pressed: true, .. }
                | egui::Event::Key {
                    key: Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
                        | Key::Home | Key::End | Key::Escape | Key::Enter | Key::Backspace | Key::Delete,
                    pressed: true, ..
                } => return true,
                egui::Event::Text(text) | egui::Event::Paste(text)
                | egui::Event::Ime(egui::ImeEvent::Commit(text))
                    if !text.is_empty() =>
                {
                    let mut formatted = String::new();
                    for line in text.split_inclusive('\n') {
                        let body = line.strip_suffix('\n').unwrap_or(line);
                        let body = body.strip_suffix('\r').unwrap_or(body);
                        if !body.is_empty() {
                            formatted.push_str(&markers);
                            formatted.push_str(body);
                            formatted.push_str(&markers);
                        }
                        formatted.push_str(&line[body.len()..]);
                    }
                    *text = formatted;
                    return true;
                }
                _ => {}
            }
        }
        false
    });
    if cancel {
        ui.data_mut(|d| d.remove::<PendingInline>(pending_id));
    }
}

/// Tab / Shift+Tab on a list line nests / un-nests the selected list items.
/// Returns true if the key was handled and the text changed.
fn list_tab(ui: &egui::Ui, id: Id, text: &mut String) -> bool {
    if !ui.memory(|m| m.has_focus(id)) || !ui.input(|i| i.key_pressed(Key::Tab)) {
        return false;
    }
    let state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let visible = state.cursor.char_range().map_or(0..0, |range| {
        let [a, b] = range.sorted_cursors();
        a.index.0..b.index.0
    });
    let sel = source_selection(text, &Projection::new(text), visible);
    if !format::is_list_line(text, sel.start) {
        return false;
    }
    let outdent = ui.input(|i| i.modifiers.shift);
    ui.input_mut(|i| {
        i.consume_key(Modifiers::NONE, Key::Tab);
        i.consume_key(Modifiers::SHIFT, Key::Tab);
    });
    let new = format::shift_list_indent(text, sel, outdent);
    store_format_cursor(ui, id, state, text, new);
    true
}

/// Finder-style renaming. A title shows as plain text; double-clicking it, or
/// choosing Rename from its menu, turns it into a framed text box with the
/// whole title selected. Return or clicking away keeps the change, and Esc
/// puts the old title back. The text being typed is kept in egui's memory
/// under the title's rename id.
#[derive(Clone, Default)]
struct RenameState {
    text: String,
    /// Focus and selection have been requested.
    started: bool,
    /// The box has had focus, so losing it now means the author is done.
    had_focus: bool,
}

pub enum Renamed {
    Editing,
    Done(String),
    Cancelled,
}

pub fn start_rename(ctx: &egui::Context, id: Id, current: &str) {
    ctx.data_mut(|d| d.insert_temp(id, RenameState { text: current.to_string(), started: false, had_focus: false }));
}

pub fn is_renaming(ctx: &egui::Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp::<RenameState>(id).is_some())
}

/// The text box for a title being renamed (see [`start_rename`]).
pub fn rename_field(ui: &mut egui::Ui, id: Id, font: FontId) -> Renamed {
    let Some(mut st) = ui.data(|d| d.get_temp::<RenameState>(id)) else { return Renamed::Cancelled };
    let edit_id = id.with("edit");
    let resp = ui.add(
        egui::TextEdit::singleline(&mut st.text).id(edit_id).font(font).desired_width(ui.available_width()),
    );
    let finish = |ui: &egui::Ui, r: Renamed| {
        ui.data_mut(|d| d.remove::<RenameState>(id));
        r
    };
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        return finish(ui, Renamed::Cancelled);
    }
    if !st.started {
        // First frame: take focus and select the whole title, as Finder does.
        resp.request_focus();
        let mut state = TextEditState::load(ui.ctx(), edit_id).unwrap_or_default();
        let end = st.text.chars().count();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(end))));
        state.store(ui.ctx(), edit_id);
        st.started = true;
    } else if resp.has_focus() {
        st.had_focus = true;
    } else if st.had_focus {
        return finish(ui, Renamed::Done(st.text));
    }
    ui.data_mut(|d| d.insert_temp(id, st));
    Renamed::Editing
}

/// A heading the author can rename, such as a section title. It has no box,
/// so it reads as a heading, but shows it can be edited: a faint rule under
/// it at rest, a light box on hover, and an outline while typing.
pub fn editable_heading(ui: &mut egui::Ui, edit: egui::TextEdit) -> egui::Response {
    let backdrop = ui.painter().add(egui::Shape::Noop);
    let resp = ui.add(edit.frame(egui::Frame::NONE).margin(egui::Margin::symmetric(6, 2)));
    let v = ui.visuals();
    let rect = resp.rect;
    let radius = egui::CornerRadius::same(4);
    let shape = if resp.has_focus() {
        egui::Shape::rect_stroke(rect, radius, v.selection.stroke, egui::StrokeKind::Inside)
    } else if resp.hovered() {
        egui::epaint::RectShape::new(
            rect,
            radius,
            v.faint_bg_color,
            v.widgets.hovered.bg_stroke,
            egui::StrokeKind::Inside,
        )
        .into()
    } else {
        let y = rect.bottom() - 0.5;
        egui::Shape::hline(rect.left()..=rect.right(), y, Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color))
    };
    ui.painter().set(backdrop, shape);
    resp
}

/// A multiline text edit using the same visual formatting as manuscript text.
pub fn styled_multiline(
    ui: &mut egui::Ui,
    id: Id,
    text: &mut String,
    size: f32,
    rows: usize,
    hint: &str,
) -> egui::WidgetAtomResponse {
    let tabbed = list_tab(ui, id, text);
    let look =
        Look {
            size,
            color: ui.visuals().text_color(),
            weak: ui.visuals().weak_text_color(),
            manuscript: false,
            terminal: false,
            note: note_fill(ui.visuals()),
        };
    let source = RefCell::new(std::mem::take(text));
    let mut buffer = Buffer::new(&source, projection::load_history(ui.ctx(), id));
    let mut layouter = |ui: &egui::Ui, _: &dyn TextBuffer, wrap: f32| {
        let source = source.borrow();
        let job = build_job(&source, wrap, look, &[], None);
        layout_editor_job(ui, job, &source)
    };
    format_next_input(ui, id);
    let output = egui::TextEdit::multiline(&mut buffer)
        .id(id)
        .font(serif(false, size))
        .hint_text(hint)
        .desired_rows(rows)
        .desired_width(f32::INFINITY)
        .lock_focus(true)
        .layouter(&mut layouter)
        .show(ui);
    projection::store_history(ui.ctx(), id, buffer.undo);
    *text = source.into_inner();
    let mut out = output.response;
    if tabbed {
        out.mark_changed();
    }
    out
}

/// Draw the multiline body editor of a section. Returns true if text changed.
pub fn body_editor(
    ui: &mut egui::Ui,
    node: &mut Node,
    env: &mut Env,
    min_rows: usize,
    fmt_focus: &mut Option<Id>,
) -> bool {
    let id = body_id(node.id);
    let mut changed = false;
    let focused = ui.memory(|m| m.has_focus(id));

    // vi keys caught this frame, before the text edit sees the text.
    let mut vi_moved = false;
    // Where `z` asked for the cursor's row, and the rows Ctrl-e/y scroll.
    let mut vi_place = None;
    let mut vi_scroll = 0isize;
    if let Some(v) = env.vi.as_mut()
        && focused
        && !v.keys.is_empty()
    {
        let state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
        let mut cur = vi_cursor(state.cursor.char_range(), v.shown);
        let before_vi = node.body.clone();
        let mut text = visible_text(&node.body);
        let view = ui.clip_rect().height();
        v.vi.history = history::take(ui.ctx(), id);
        for k in std::mem::take(&mut v.keys) {
            v.vi.source = Some(std::mem::take(&mut node.body));
            let effects = match v.layout.as_ref() {
                Some((shown, g)) if *shown == text => v.vi.key(k, &mut text, &mut cur, &GalleyRows(g, view)),
                _ => v.vi.key(k, &mut text, &mut cur, &vi::NoRows),
            };
            let raw = v.vi.source.take().unwrap();
            let source = RefCell::new(raw);
            let mut buffer = Buffer::new(&source, Default::default());
            if text != buffer.projection.visible {
                buffer.replace_with(&text);
                changed = true;
            }
            node.body = source.into_inner();
            if !effects.is_empty() {
                ui.ctx().request_repaint();
            }
            for e in effects {
                match e {
                    vi::Effect::View(vi::View::Scroll(n)) => vi_scroll = vi_scroll.saturating_add(n),
                    vi::Effect::View(place) => {
                        // Rows scrolled before `z` don't matter after it.
                        vi_place = Some(place);
                        vi_scroll = 0;
                    }
                    e => v.effects.push(e),
                }
            }
        }
        changed |= node.body != before_vi;
        history::put(ui.ctx(), id, std::mem::take(&mut v.vi.history));
        show_vi_cursor(ui.ctx(), id, state, v, &text, cur);
        vi_moved = true;
    }

    let format = env.fmt.take_if(|(target, _)| *target == id);
    if format.is_some() || (focused && ui.input(|i| i.key_pressed(Key::Tab))) {
        let before = node.body.clone();
        let at = history::cursor(ui.ctx(), id);
        if let Some((_, cmd)) = format {
            apply_format(ui, id, &mut node.body, cmd);
        }
        list_tab(ui, id, &mut node.body);
        if before != node.body {
            history::record_edit(ui.ctx(), id, before, at, false);
            changed = true;
        }
    }

    let spell = env.spell;
    let checks = Checks { spell, grammar: env.grammar };
    let query = env.query;
    let current = env.current.as_ref().filter(|(n, _)| *n == node.id).map(|(_, r)| r.clone());
    let look = Look {
        size: env.font_size,
        color: ui.visuals().text_color(),
        weak: ui.visuals().weak_text_color(),
        manuscript: env.manuscript,
        terminal: env.terminal,
        note: note_fill(ui.visuals()),
    };

    let source = RefCell::new(std::mem::take(&mut node.body));
    let at = history::cursor(ui.ctx(), id);
    let mut buffer = Buffer::new(&source, Default::default());
    let mut layouter = |ui: &egui::Ui, _: &dyn TextBuffer, wrap: f32| {
        let t = source.borrow();
        let hl = query.map(|q| search::find_in_text(&t, q)).unwrap_or_default();
        let current = current.as_ref().filter(|r| r.end <= t.len() && t.is_char_boundary(r.start) && t.is_char_boundary(r.end));
        let job = build_job(&t, wrap, look, &hl, current);
        layout_editor_job(ui, job, &t)
    };

    // Indentation comes from the paragraph style, never from tab characters.
    if ui.memory(|m| m.has_focus(id)) {
        ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Tab);
            i.consume_key(Modifiers::SHIFT, Key::Tab);
        });
    }

    // The terminal column is sized by the page around it; fill it.
    let width = if look.manuscript && !look.terminal {
        (look.size * COLUMN_EM).min(ui.available_width())
    } else {
        f32::INFINITY
    };
    format_next_input(ui, id);
    let edit = egui::TextEdit::multiline(&mut buffer)
        .id(id)
        .frame(egui::Frame::NONE)
        .font(if look.terminal { FontId::monospace(look.size) } else { serif(false, look.size) })
        .desired_width(width)
        .desired_rows(min_rows)
        .lock_focus(true)
        .layouter(&mut layouter);
    // In Normal and Visual modes vi draws a block over the character.
    let block = env.vi.as_ref().is_some_and(|v| v.vi.block_cursor()) && focused;
    let caret = ui.visuals().text_cursor.clone();
    if block {
        ui.visuals_mut().text_cursor.stroke.color = Color32::TRANSPARENT;
    }
    let out = edit.show(ui);
    ui.visuals_mut().text_cursor = caret;
    if let Some(v) = env.vi.as_mut() {
        // egui reuses the galley while the text and width are unchanged, so
        // only copy the shown text when the galley is new.
        if !v.layout.as_ref().is_some_and(|(_, g)| Arc::ptr_eq(g, &out.galley)) {
            *v.layout = Some((buffer.projection.visible.clone(), out.galley.clone()));
        }
        let at = vi_cursor(out.cursor_range, v.shown).at;
        let rect = out.galley.pos_from_cursor(CCursor::new(at)).translate(out.galley_pos.to_vec2());
        if block {
            let next = out.galley.pos_from_cursor(CCursor::new(at + 1)).translate(out.galley_pos.to_vec2());
            let w = if (next.min.y - rect.min.y).abs() < 1.0 && next.min.x > rect.min.x {
                next.min.x - rect.min.x
            } else {
                look.size * MONO_EM
            };
            let r = egui::Rect::from_min_size(rect.min, egui::vec2(w, rect.height()));
            ui.painter().rect_filled(r, 1.0, look.color.gamma_multiply(0.45));
        }
        if vi_place.is_some() || vi_scroll != 0 {
            let clip = ui.clip_rect();
            let place = match vi_place {
                Some(vi::View::Top) => rect.top() - clip.top(),
                Some(vi::View::Center) => rect.center().y - clip.center().y,
                Some(vi::View::Bottom) => rect.bottom() - clip.bottom(),
                _ => 0.0,
            };
            let dy = place + vi_scroll as f32 * rect.height().max(1.0);
            // As in vi, not above the top of the text, and down only until
            // the last row is at the top: the page runs on a screen past the
            // text for that (see `edit_tab`).
            let galley = out.galley.rect.translate(out.galley_pos.to_vec2());
            let last_row_top = galley.bottom() - out.galley.rows.last().map_or(0.0, |r| r.height());
            let dy = dy.clamp((galley.top() - clip.top()).min(0.0), (last_row_top - clip.top()).max(0.0));
            if dy != 0.0 {
                // The page's scroll area moves by this next frame.
                ui.data_mut(|d| *d.get_temp_mut_or_default::<f32>(vi_scroll_id()) += dy);
                ui.ctx().request_repaint();
            }
            // Ctrl-e and Ctrl-y leave the cursor where it is unless that's
            // now off screen. `z` puts its row on screen already.
            let pos = out.galley_pos.to_vec2();
            if vi_scroll != 0
                && let Some(at) = onto_screen(&out.galley, pos, at, clip.translate(egui::vec2(0.0, dy)))
            {
                let state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
                let cur = Cur { at, ..vi_cursor(out.cursor_range, v.shown) };
                show_vi_cursor(ui.ctx(), id, state, v, &buffer.projection.visible, cur);
            }
        } else if vi_moved {
            ui.scroll_to_rect(rect, None);
        }
    }

    let Buffer { projection, undo, .. } = buffer;
    node.body = source.into_inner();
    if let Some(before) = undo.first_source().filter(|before| *before != node.body) {
        let typing = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_))));
        history::record_edit(ui.ctx(), id, before, at, typing);
    }
    let display_index = |byte| projection.visible_index(byte);
    // Checking only on save: check when a section opens, keep what was
    // found while typing, and pick up grammar answers as they arrive.
    let flags = match env.memo.as_deref_mut() {
        None => flags(&node.body, checks),
        Some(memo) => {
            let memo = match memo {
                Some(m) if m.node == node.id && m.with == (checks.spell.is_some(), checks.grammar.is_some()) => m,
                _ => memo.insert(Checked::of(node.id, &node.body, checks)),
            };
            if !memo.settled {
                memo.refresh(checks);
            }
            memo.carried_to(&node.body)
        }
    };
    // Flags are byte ranges in the source; the galley shows the projection.
    let marks = marks(&flags).into_iter().map(|(range, color)| {
        (display_index(range.start)..display_index(range.end), color)
    }).collect::<Vec<_>>();
    paint_marks(ui, &out.galley, out.galley_pos, &marks, look.size);

    // Screenshot mode asks where the first misspelled word is drawn.
    if let Some(spell) = spell
        && ui.ctx().data(|d| d.get_temp::<bool>(Id::unique(crate::shots::SPELL_PROBE))).unwrap_or(false)
        && let Some(r) = spell.misspellings(&node.body).first()
    {
        let c = CCursor::new(display_index(r.start) + 1);
        let rect = out.galley.pos_from_cursor(c).translate(out.galley_pos.to_vec2());
        ui.ctx().data_mut(|d| d.insert_temp(Id::unique(crate::shots::SPELL_POS), rect.center()));
    }

    let menu_id = id.with("spell_menu");
    let menu_open = out.response.context_menu_opened();
    let mut menu: Option<Flag> = None;
    if (spell.is_some() || env.grammar.is_some()) && (out.response.secondary_clicked() || menu_open) {
        if out.response.secondary_clicked() {
            menu = out.response.interact_pointer_pos().and_then(|pos| {
                let rel = pos - out.galley_pos;
                let rel = egui::pos2(rel.x, rel.y);
                if !out.galley.rows.iter().any(|row| row.rect_without_leading_space().contains(rel)) {
                    return None;
                }
                let char_index = out.galley.cursor_from_pos(rel.to_vec2()).index.0;
                let byte = projection.source_start(char_index, node.body.len());
                let previous = char_index.checked_sub(1).map(|i| projection.source_start(i, node.body.len()));
                let at = |r: &Range<usize>| {
                    (r.start <= byte && byte < r.end) || previous.is_some_and(|p| r.start <= p && p < r.end)
                };
                flags.iter().find(|f| at(f.range())).cloned()
            });
            match &menu {
                Some(flag) => ui.memory_mut(|m| {
                    m.data.insert_temp(menu_id, flag.range().clone());
                }),
                None => ui.memory_mut(|m| {
                    m.data.remove::<Range<usize>>(menu_id);
                }),
            }
        } else {
            let remembered = ui.memory(|m| m.data.get_temp::<Range<usize>>(menu_id));
            menu = remembered.and_then(|r| flags.into_iter().find(|f| *f.range() == r));
            if menu.is_none() {
                ui.memory_mut(|m| m.data.remove::<Range<usize>>(menu_id));
            }
        }
    }

    match menu {
        Some(Flag::Spelling(range)) => {
            let word = node.body[range.clone()].to_string();
            let suggestions = spell.map(|s| s.suggest(&word)).unwrap_or_default();
            out.response.context_menu(|ui| {
                ui.label(egui::RichText::new(&word).strong());
                ui.separator();
                if suggestions.is_empty() {
                    ui.weak("No suggestions");
                } else {
                    for s in suggestions {
                        if ui.button(&s).clicked() {
                            history::record(ui.ctx(), node.id, node.body.clone());
                            node.body.replace_range(range.clone(), &s);
                            changed = true;
                            ui.close();
                        }
                    }
                }
                ui.separator();
                if ui.button("Ignore for this session").clicked() {
                    env.spell_actions.push(SpellAction::Ignore(word.clone()));
                    ui.close();
                }
                if ui.button("Add to dictionary").clicked() {
                    env.spell_actions.push(SpellAction::Add(word.clone()));
                    ui.close();
                }
            });
        }
        Some(Flag::Grammar(found)) => {
            let key = found.key(&node.body);
            out.response.context_menu(|ui| {
                ui.set_max_width(320.0);
                ui.label(egui::RichText::new(grammar::rule_title(&found.issue.rule)).strong());
                ui.label(&found.issue.message);
                ui.separator();
                if found.issue.fixes.is_empty() {
                    ui.weak("No suggested fix");
                }
                for (label, with) in &found.issue.fixes {
                    if ui.button(label).clicked() {
                        history::record(ui.ctx(), node.id, node.body.clone());
                        node.body.replace_range(found.range.clone(), with);
                        changed = true;
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Ignore for this session").clicked() {
                    env.spell_actions.push(SpellAction::IgnoreGrammar(key.clone()));
                    ui.close();
                }
                if ui
                    .button("Turn off this check")
                    .on_hover_text("Turn it back on in Settings → Grammar")
                    .clicked()
                {
                    env.spell_actions.push(SpellAction::GrammarRuleOff(found.issue.rule.clone()));
                    ui.close();
                }
            });
        }
        None => {}
    }

    if out.response.has_focus() {
        *env.last_focus = Some(node.id);
        *fmt_focus = Some(id);
    }
    if let Some((_, byte)) = env.goto.take_if(|(n, _)| *n == node.id) {
        let c = CCursor::new(display_index(byte));
        let rect = out.galley.pos_from_cursor(c).translate(out.galley_pos.to_vec2());
        ui.scroll_to_rect(rect, Some(Align::Center));
    }
    changed || out.response.changed()
}

#[cfg(test)]
mod formatting_tests {
    use super::*;

    #[test]
    fn detects_uniform_mixed_and_pending_formatting() {
        let text = "## **Café** and *tea*\n- More";
        let bold = selection_formatting(text, 5..9, None);
        assert_eq!(bold.inline, [InlineSelection::On, InlineSelection::Off, InlineSelection::Off]);
        assert_eq!(bold.paragraph, ParagraphStyle::Heading(2));
        let mixed = selection_formatting(text, 0..text.chars().count(), None);
        assert_eq!(mixed.inline, [InlineSelection::Mixed, InlineSelection::Mixed, InlineSelection::Off]);
        assert_eq!(mixed.paragraph, ParagraphStyle::Mixed);
        let caret = selection_formatting(text, 6..6, None);
        assert_eq!(caret.inline[0], InlineSelection::On);
        let pending = selection_formatting("one   two", 4..4, Some([false, false, true]));
        assert_eq!(pending.inline[2], InlineSelection::On);
    }

    #[test]
    fn wrapped_lists_align_with_the_item_text() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let raw = "  - **Café** and other words on a wrapped line\n12. Several more words in a numbered item\nAfter";
        let look = Look {
            size: 18.0, color: Color32::BLACK, weak: Color32::GRAY, manuscript: false, terminal: false, note: Color32::YELLOW,
        };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for manuscript in [false, true] {
                let wrap = 210.0;
                let look = Look { manuscript, ..look };
                let job = build_job(raw, wrap, look, &[], None);
                let galley = layout_editor_job(ui, job, raw);
                assert!(galley.job.text.starts_with("  • Café"));
                let paragraphs: Vec<_> = galley.rows.split_inclusive(|row| row.ends_with_newline).collect();
                let numbered_marker = paragraphs[1][0].x_offset(egui::text::CharIndex(0));
                let nested_bullet = paragraphs[0][0].x_offset(egui::text::CharIndex(2));
                let expected_inset = look.size * if manuscript { INDENT_EM } else { LIST_INSET_EM };
                assert_eq!(numbered_marker, expected_inset);
                assert!(nested_bullet > numbered_marker);
                for paragraph in &paragraphs[..2] {
                    assert!(paragraph.len() > 1);
                    let text_start = paragraph[0].x_offset(egui::text::CharIndex(4));
                    assert!(text_start > 0.0);
                    for row in &paragraph[1..] {
                        assert_eq!(row.pos.x, text_start);
                        assert!(row.rect().right() <= wrap + 1.0);
                    }
                }
                assert_eq!(paragraphs[2][0].pos.x, 0.0);
                let displayed: String = galley.rows.iter().flat_map(|row| {
                    row.glyphs.iter().map(|glyph| glyph.chr).chain(row.ends_with_newline.then_some('\n'))
                }).collect();
                assert_eq!(displayed, galley.job.text);
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn formatted_words_are_visible_without_markers() {
        let raw = "**His right fist** reflexively rested on";
        let look = Look {
            size: 18.0, color: Color32::BLACK, weak: Color32::GRAY, manuscript: false, terminal: false, note: Color32::YELLOW,
        };
        let job = build_job(raw, 400.0, look, &[], None);
        assert_eq!(job.text, "His right fist reflexively rested on");
        assert_eq!(job.sections[0].format.font_id, serif(true, 18.0));
        let projection = Projection::new(raw);
        let state = selection_formatting(raw, source_selection(raw, &projection, 10..17), None);
        assert_eq!(state.inline, [InlineSelection::Mixed, InlineSelection::Off, InlineSelection::Off]);
    }

    #[test]
    fn visible_text_edit_copies_moves_and_deletes_without_touching_markers() {
        let ctx = egui::Context::default();
        let id = Id::unique("projected-markers");
        let source = RefCell::new("**word** plain".to_string());
        let mut buffer = Buffer::new(&source, Default::default());
        let frame = |buffer: &mut Buffer<'_>, events| {
            let mut cursor = None;
            let mut output = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                cursor = egui::TextEdit::multiline(buffer).id(id).show(ui).cursor_range;
            });
            output.textures_delta.clear();
            (cursor, output.platform_output.commands)
        };
        let _ = frame(&mut buffer, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        let select = |range| {
            let mut state = TextEditState::load(&ctx, id).unwrap();
            state.cursor.set_char_range(Some(range));
            state.store(&ctx, id);
        };
        let key = |key| egui::Event::Key {
            key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
        };
        select(CCursorRange::two(CCursor::new(0), CCursor::new(4)));
        let (_, commands) = frame(&mut buffer, vec![egui::Event::Copy]);
        assert!(commands.iter().any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(s) if s == "word")));
        select(CCursorRange::one(CCursor::new(0)));
        let (cursor, _) = frame(&mut buffer, vec![key(Key::ArrowRight)]);
        assert_eq!(cursor.unwrap().primary.index.0, 1);
        let _ = frame(&mut buffer, vec![key(Key::Delete)]);
        assert_eq!(&*source.borrow(), "**wrd** plain");
        select(CCursorRange::one(CCursor::new(3)));
        let _ = frame(&mut buffer, vec![egui::Event::Text("s".into())]);
        assert_eq!(&*source.borrow(), "**wrds** plain");
        buffer.replace_with("word plain");
        assert_eq!(&*source.borrow(), "**word** plain");
    }
}

#[cfg(test)]
pub(crate) fn profile_projection(source: &str) {
    std::hint::black_box(Projection::new(source));
}

#[cfg(test)]
pub(crate) fn profile_layout(ui: &egui::Ui, source: &str) {
    let look = Look {
        size: 18.0,
        color: ui.visuals().text_color(),
        weak: ui.visuals().weak_text_color(),
        manuscript: false,
        terminal: false,
        note: note_fill(ui.visuals()),
    };
    let job = build_job(source, 680.0, look, &[], None);
    std::hint::black_box(layout_editor_job(ui, job, source));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A check of `text` that flagged each of `words` (by first occurrence).
    fn checked(text: &str, words: &[&str]) -> Checked {
        let flags = words
            .iter()
            .map(|w| {
                let at = text.find(w).unwrap();
                Flag::Spelling(at..at + w.len())
            })
            .collect();
        Checked { node: 1, text: text.into(), flags, settled: true, with: (true, false) }
    }

    fn flagged(c: &Checked, text: &str) -> Vec<String> {
        c.carried_to(text).iter().map(|f| text[f.range().clone()].to_string()).collect()
    }

    #[test]
    fn unchanged_text_keeps_every_flag() {
        let c = checked("Teh cat.\nA dgo ran.", &["Teh", "dgo"]);
        assert_eq!(flagged(&c, "Teh cat.\nA dgo ran."), ["Teh", "dgo"]);
    }

    #[test]
    fn an_edited_paragraph_loses_its_flags_until_the_next_check() {
        let c = checked("Teh cat.\nA dgo ran.\nThe ened.", &["Teh", "dgo", "ened"]);
        assert_eq!(flagged(&c, "Teh cat.\nA dgo ran far.\nThe ened."), ["Teh", "ened"]);
        assert_eq!(flagged(&c, "Teh cat.\nA dgo rn.\nThe ened."), ["Teh", "ened"]);
    }

    #[test]
    fn flags_after_an_edit_move_with_their_words() {
        let c = checked("Teh cat.\nA dgo ran.", &["Teh", "dgo"]);
        assert_eq!(flagged(&c, "Teh big cat, then more.\nA dgo ran."), ["dgo"]);
        assert_eq!(flagged(&c, "New first line.\nTeh cat.\nA dgo ran."), ["Teh", "dgo"]);
        assert_eq!(flagged(&c, "A dgo ran."), ["dgo"]);
    }

    #[test]
    fn typing_into_a_flagged_word_drops_it() {
        let c = checked("One teh two.", &["teh"]);
        assert!(flagged(&c, "One tehh two.").is_empty());
    }

    #[test]
    fn non_ascii_text_stays_on_char_boundaries() {
        let c = checked("Café nöt.\nZürich dgo.", &["dgo"]);
        assert_eq!(flagged(&c, "Café nöté.\nZürich dgo."), ["dgo"]);
    }

    #[test]
    fn the_terminal_column_is_eighty_characters() {
        assert_eq!(terminal_width(20.0), 20.0 * MONO_EM * 80.0);
        assert_eq!(terminal_page_width(20.0), terminal_width(20.0) + 64.0);
    }

    /// vi sees the text without its markup, as the text edit does, and its
    /// edits and undo keep the formatting around what it changed.
    #[test]
    fn vi_edits_the_visible_text_and_keeps_the_markup() {
        let source = RefCell::new("**word** plain".to_string());
        let mut buffer = Buffer::new(&source, Default::default());
        let mut vi = vi::Vi::new();
        let mut text = buffer.projection.visible.clone();
        assert_eq!(text, "word plain");
        let mut cur = Cur::default();
        let mut press = |c, text: &mut String, buffer: &mut Buffer<'_>| {
            vi.key(ViKey::Char(c), text, &mut cur, &vi::NoRows);
            buffer.replace_with(text);
        };
        press('x', &mut text, &mut buffer);
        assert_eq!(&*source.borrow(), "**ord** plain");
        press('u', &mut text, &mut buffer);
        assert_eq!(&*source.borrow(), "**word** plain");
        press('$', &mut text, &mut buffer);
        press('x', &mut text, &mut buffer);
        assert_eq!(&*source.borrow(), "**word** plai");
    }
}
