//! vi keys for the prose editor, as a state machine apart from the UI so it
//! can be tested on plain strings.
//!
//! Prose shapes a few choices. A paragraph is one line of the text, so `j`
//! and `k` move by the rows you see on screen (through [`Rows`]), while
//! `{` `}`, `dd`, `ip` and line numbers work on whole paragraphs. `(` `)`
//! and `is`/`as` move over sentences. An apostrophe inside a word ("don't")
//! is part of the word. Searches and `:s` match literal text, ignoring case
//! unless the pattern has a capital letter.
//!
//! The editor lends vi the active section’s history. A whole visit to Insert
//! mode is one step.

use std::collections::HashMap;

/// A key, as vi sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViKey {
    Char(char),
    Esc,
    Enter,
    Backspace,
    Left,
    Right,
    Up,
    Down,
    /// Ctrl and a letter: Ctrl-r redoes, Ctrl-f, b, d and u move by the
    /// page or half page, and Ctrl-e and y scroll by a row.
    Ctrl(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
    VisualLine,
    /// Typing an ex command after `:`.
    Command(String),
    /// Typing a search after `/` (forward) or `?` (back).
    Search { back: bool, text: String },
}

/// What the editor around vi should do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Save,
    /// Leave focus mode: `:q` or `ZZ`.
    Leave,
    /// Esc in Normal mode with nothing to cancel. Two in quick succession
    /// leave focus mode; the app keeps the time between them.
    Escape,
    /// Put this on the system clipboard (`"+y`).
    Copy(String),
    /// A short note for the status bar, such as an unknown command.
    Message(String),
    /// Scroll the text: vi knows the cursor but not the screen.
    View(View),
}

/// Where `z` puts the cursor's row on screen, or how far Ctrl-e and Ctrl-y
/// scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// `zt` and `z<CR>`.
    Top,
    /// `zz` and `z.`.
    Center,
    /// `zb` and `z-`.
    Bottom,
    /// Rows to scroll down (Ctrl-e), or up when negative (Ctrl-y). The
    /// cursor stays put unless it would go off screen.
    Scroll(isize),
}

/// The cursor (`at`) and the other end of the selection (`anchor`), as char
/// indexes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cur {
    pub anchor: usize,
    pub at: usize,
}

impl Cur {
    #[cfg(test)]
    pub fn at(at: usize) -> Self {
        Cur { anchor: at, at }
    }
}

/// Moving by the rows on screen. `None` when the layout doesn't match the
/// text (it changed this frame), and vi falls back to paragraphs.
pub trait Rows {
    /// Move `n` rows down (up when negative) from char `at`, keeping to
    /// `want`, the horizontal position remembered across moves.
    fn down(&self, at: usize, n: isize, want: &mut Option<f32>) -> Option<usize>;
    /// How many rows Ctrl-f moves: a screenful, less two kept for context.
    fn page(&self) -> usize {
        20
    }
}

/// No layout: `j` and `k` move by paragraph.
pub struct NoRows;

impl Rows for NoRows {
    fn down(&self, _: usize, _: isize, _: &mut Option<f32>) -> Option<usize> {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Reg {
    text: String,
    linewise: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    Lower,
    Upper,
    Toggle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    Left,
    Right,
    Down,
    Up,
    Word { big: bool },
    Back { big: bool },
    End { big: bool },
    LineStart,
    FirstNonBlank,
    LineEnd,
    /// `gg`, or a paragraph number.
    First,
    /// `G`, or a paragraph number.
    Last,
    NextLine,
    PrevLine,
    ParaNext,
    ParaPrev,
    /// Ctrl-f and Ctrl-b by the page, Ctrl-d and Ctrl-u by half a page.
    Page { down: bool, half: bool },
    SentenceNext,
    SentencePrev,
    Find { c: char, back: bool, till: bool },
    RepeatFind { reverse: bool },
    Match,
    SearchNext { reverse: bool },
    Mark { c: char, line: bool },
    /// `/` or `?` after an operator: the search typed next says where to.
    Search { back: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Obj {
    Word { big: bool },
    Sentence,
    Para,
    Quote(char),
    Pair(char, char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Motion(Motion),
    Obj { obj: Obj, around: bool },
    /// The operator doubled: `dd`, `>>`, `gUU`.
    Lines,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Move(Motion),
    Op(Op, Target),
    /// A text object in Visual mode: select it.
    Select { obj: Obj, around: bool },
    DelChar { back: bool },
    Subst { line: bool },
    Replace(char),
    ToggleCase,
    Join,
    DelToEnd,
    ChangeToEnd,
    YankLine,
    Put { before: bool },
    Insert(Ins),
    Undo,
    Redo,
    Repeat,
    Visual { line: bool },
    SwapEnds,
    Ex,
    Search { back: bool },
    SearchWord { back: bool },
    SetMark(char),
    Record(char),
    Play(char),
    SaveQuit,
    Quit,
    Esc,
    /// `z` and Ctrl-e/y. `start` moves the cursor to the paragraph's first
    /// non-blank, as `z.`, `z<CR>` and `z-` do.
    View { view: View, start: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ins {
    Before,
    After,
    LineStart,
    LineEnd,
    Below,
    Above,
}

/// A visit to Insert mode: the command that began it, how many times to
/// type the text (`3ihi`), and whether each copy starts a new paragraph
/// (`3ohi`).
struct InsertChange {
    keys: Vec<ViKey>,
    count: usize,
    new_line: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cmd {
    reg: Option<char>,
    count: Option<usize>,
    act: Act,
}

enum Parse {
    Need,
    Bad,
    Done(Cmd),
}

/// How a motion's range is taken by an operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Exclusive,
    Inclusive,
    Linewise,
}

/// How deep macros may play other macros, so `qaq@aq` can't loop forever.
const MAX_DEPTH: usize = 20;
/// The largest count, even when two multiply (`3d4w`).
const MAX_COUNT: usize = 100_000;
/// The most keys one keystroke may play back through macros and `.`, with
/// their counts. Depth alone doesn't bound the work: `qa@a@aq` stays
/// shallow but doubles at every level.
pub const MAX_REPLAY_KEYS: usize = 10_000;
/// The most characters one keystroke may paste or type again, counting
/// every copy a count, `.` or a macro makes (`100000p`, `5000ihi<Esc>`).
pub const MAX_PASTE_CHARS: usize = 1_000_000;

pub struct Vi {
    pub mode: Mode,
    keys: Vec<ViKey>,
    visual_anchor: usize,
    want: Option<f32>,
    regs: HashMap<char, Reg>,
    marks: HashMap<char, usize>,
    last_find: Option<(char, bool, bool)>,
    last_search: Option<(String, bool)>,
    last_ex: Option<String>,
    pub(crate) history: crate::editor::history::History,
    /// The marked-up counterpart of vi's visible text during an editor command.
    pub(crate) source: Option<String>,
    // Wait until a command actually edits the buffer. Entering and leaving
    // Insert without typing must not destroy redo.
    pending_snapshot: Option<usize>,
    /// The keys of the last change, for `.`.
    last_change: Vec<ViKey>,
    /// The change being typed in Insert mode.
    insert_change: Option<InsertChange>,
    /// Keys typed in this visit to Insert mode.
    inserted: Vec<ViKey>,
    recording: Option<(char, Vec<ViKey>)>,
    macros: HashMap<char, Vec<ViKey>>,
    last_macro: Option<char>,
    depth: usize,
    /// Keys played back and characters pasted during this keystroke, and
    /// why it stopped early if it hit a limit.
    replayed: usize,
    pasted: usize,
    halted: Option<String>,
    /// Whether this keystroke's playback has saved its undo step: a macro or
    /// `.` is undone in one go, as in Vim, and doesn't copy the whole text
    /// for every change it makes.
    replay_saved: bool,
    /// The text changed during this key, so the screen layout is stale.
    stale: bool,
    /// An operator waiting for a search to say where it ends (`d/word`).
    search_op: Option<(Op, Option<char>, Vec<ViKey>)>,
}

impl Default for Vi {
    fn default() -> Self {
        Vi::new()
    }
}

impl Vi {
    pub fn new() -> Self {
        Vi {
            mode: Mode::Normal,
            keys: Vec::new(),
            visual_anchor: 0,
            want: None,
            regs: HashMap::new(),
            marks: HashMap::new(),
            last_find: None,
            last_search: None,
            last_ex: None,
            history: Default::default(),
            source: None,
            pending_snapshot: None,
            last_change: Vec::new(),
            insert_change: None,
            inserted: Vec::new(),
            recording: None,
            macros: HashMap::new(),
            last_macro: None,
            depth: 0,
            replayed: 0,
            pasted: 0,
            halted: None,
            replay_saved: false,
            stale: false,
            search_op: None,
        }
    }

    /// A platform undo cancels partially entered commands, but leaves marks alone.
    pub fn cancel_command(&mut self) {
        self.search_op = None;
        self.inserted.clear();
        self.mode = Mode::Normal;
        self.keys.clear();
        self.history = Default::default();
        self.source = None;
        self.pending_snapshot = None;
        self.insert_change = None;
        self.want = None;
    }

    pub fn reset(&mut self) {
        self.cancel_command();
        self.marks.clear();
    }

    pub fn is_insert(&self) -> bool {
        self.mode == Mode::Insert
    }

    /// Normal and Visual modes show a block cursor.
    pub fn block_cursor(&self) -> bool {
        matches!(self.mode, Mode::Normal | Mode::Visual | Mode::VisualLine)
    }

    /// What the status bar shows: the mode, keys typed so far, and a macro
    /// being recorded.
    pub fn status(&self) -> String {
        let mode = match &self.mode {
            Mode::Normal => String::new(),
            Mode::Insert => "-- INSERT --".into(),
            Mode::Visual => "-- VISUAL --".into(),
            Mode::VisualLine => "-- VISUAL LINE --".into(),
            Mode::Command(s) => format!(":{s}"),
            Mode::Search { back, text } => format!("{}{text}", if *back { '?' } else { '/' }),
        };
        let pending: String = self.keys.iter().map(|k| key_text(*k)).collect();
        let rec = self.recording.as_ref().map(|(r, _)| format!("recording @{r}")).unwrap_or_default();
        [mode, pending, rec].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ")
    }

    /// The selection to show, as a char range, in Visual modes.
    pub fn selection(&self, text: &str, at: usize) -> Option<(usize, usize)> {
        let b: Vec<char> = text.chars().collect();
        let (lo, hi) = (self.visual_anchor.min(at), self.visual_anchor.max(at));
        match self.mode {
            Mode::Visual => Some((lo, (hi + 1).min(b.len()))),
            Mode::VisualLine => Some((ls(&b, lo), le(&b, hi))),
            _ => None,
        }
    }

    /// Handle one key on `text` with the cursor `cur`.
    pub fn key(&mut self, k: ViKey, text: &mut String, cur: &mut Cur, rows: &dyn Rows) -> Vec<Effect> {
        let mut b: Vec<char> = text.chars().collect();
        let before = b.clone();
        let mut out = Vec::new();
        self.stale = false;
        self.replayed = 0;
        self.pasted = 0;
        self.halted = None;
        self.replay_saved = false;
        let mut c = cur.at.min(b.len());
        if self.mode == Mode::Insert && cur.anchor != cur.at {
            // A selection made with the mouse or Shift-arrows while inserting.
            let (lo, hi) = (cur.anchor.min(cur.at), cur.anchor.max(cur.at).min(b.len()));
            if matches!(k, ViKey::Char(_) | ViKey::Enter | ViKey::Backspace) {
                b.drain(lo..hi);
                c = lo;
                self.stale = true;
            }
        }
        self.feed(k, &mut b, &mut c, rows, &mut out);
        if let Some(why) = self.halted.take() {
            self.stop(&mut b, &mut c);
            out.push(Effect::Message(why));
        }
        if b != before {
            if let Some(at) = self.pending_snapshot.take()
                && let Some(source) = &self.source
            {
                self.history.save(source.clone(), at);
            }
            *text = b.iter().collect();
        }
        if !self.is_insert() {
            self.pending_snapshot = None;
        }
        cur.at = c.min(b.len());
        cur.anchor = match self.mode {
            Mode::Visual | Mode::VisualLine => self.visual_anchor.min(b.len()),
            _ => cur.at,
        };
        out
    }

    fn feed(&mut self, k: ViKey, b: &mut Vec<char>, c: &mut usize, rows: &dyn Rows, out: &mut Vec<Effect>) {
        if let Some((_, keys)) = &mut self.recording {
            keys.push(k);
        }
        match self.mode.clone() {
            Mode::Insert => self.insert_key(k, b, c),
            Mode::Command(s) => self.line_key(k, s, b, c, out, None),
            Mode::Search { back, text } => self.line_key(k, text, b, c, out, Some(back)),
            Mode::Normal | Mode::Visual | Mode::VisualLine => {
                if self.mode == Mode::Normal {
                    *c = clamp_normal(b, *c);
                }
                self.keys.push(k);
                if self.keys == [ViKey::Char('q')]
                    && let Some((reg, mut keys)) = self.recording.take()
                {
                    keys.pop(); // the `q` that stops it
                    self.macros.insert(reg, keys);
                    self.keys.clear();
                    return;
                }
                match parse(&self.keys, self.mode != Mode::Normal) {
                    Parse::Need => {}
                    Parse::Bad => self.keys.clear(),
                    Parse::Done(cmd) => {
                        let keys = std::mem::take(&mut self.keys);
                        self.run(cmd, keys, b, c, rows, out);
                    }
                }
                if self.mode == Mode::Normal {
                    *c = clamp_normal(b, *c);
                }
            }
        }
    }

    // ---------- Insert mode ----------

    fn insert_key(&mut self, k: ViKey, b: &mut Vec<char>, c: &mut usize) {
        match k {
            ViKey::Esc | ViKey::Ctrl('[') => {
                if let Some(InsertChange { mut keys, count, new_line }) = self.insert_change.take() {
                    let typed = std::mem::take(&mut self.inserted);
                    let copies = count - 1;
                    let size = (typed.len() + usize::from(new_line)).saturating_mul(copies);
                    if copies > 0 && self.paste_allowed(size) {
                        let plain = typed.iter().all(|t| matches!(t, ViKey::Char(_) | ViKey::Enter));
                        if plain {
                            // Typed once, as a single splice: much faster than
                            // a char at a time in a long section.
                            let one: Vec<char> = new_line
                                .then_some('\n')
                                .into_iter()
                                .chain(typed.iter().map(|t| if let ViKey::Char(ch) = t { *ch } else { '\n' }))
                                .collect();
                            let all: Vec<char> = one.iter().copied().cycle().take(one.len() * copies).collect();
                            let len = all.len();
                            b.splice(*c..*c, all);
                            *c += len;
                            self.stale = true;
                        } else {
                            for _ in 0..copies {
                                if new_line {
                                    self.insert_key(ViKey::Enter, b, c);
                                }
                                for &t in &typed {
                                    self.insert_key(t, b, c);
                                }
                            }
                        }
                    }
                    keys.extend(typed);
                    keys.push(ViKey::Esc);
                    self.last_change = keys;
                }
                self.inserted.clear();
                self.mode = Mode::Normal;
                *c = c.saturating_sub(1).max(ls(b, *c));
                self.want = None;
            }
            ViKey::Char(ch) => {
                b.insert(*c, ch);
                *c += 1;
                self.inserted.push(k);
                self.stale = true;
            }
            ViKey::Enter => {
                b.insert(*c, '\n');
                *c += 1;
                self.inserted.push(k);
                self.stale = true;
            }
            ViKey::Backspace => {
                if *c > 0 {
                    b.remove(*c - 1);
                    *c -= 1;
                    self.stale = true;
                }
                self.inserted.push(k);
            }
            _ => {}
        }
    }

    fn enter_insert(&mut self, keys: Vec<ViKey>, count: usize, b: &[char], c: usize) {
        self.snapshot(b, c);
        self.mode = Mode::Insert;
        self.inserted.clear();
        self.insert_change = Some(InsertChange { keys, count: count.max(1), new_line: false });
    }

    // ---------- `:` and `/` ----------

    fn line_key(
        &mut self,
        k: ViKey,
        mut s: String,
        b: &mut Vec<char>,
        c: &mut usize,
        out: &mut Vec<Effect>,
        search: Option<bool>,
    ) {
        let set = |vi: &mut Vi, s: String| {
            vi.mode = match search {
                Some(back) => Mode::Search { back, text: s },
                None => Mode::Command(s),
            }
        };
        match k {
            ViKey::Esc | ViKey::Ctrl('[') => {
                self.mode = Mode::Normal;
                self.search_op = None;
            }
            ViKey::Backspace => {
                if s.pop().is_none() {
                    self.mode = Mode::Normal;
                    self.search_op = None;
                } else {
                    set(self, s);
                }
            }
            ViKey::Char(ch) => {
                s.push(ch);
                set(self, s);
            }
            ViKey::Enter => {
                self.mode = Mode::Normal;
                match search {
                    Some(back) => {
                        if !s.is_empty() {
                            self.last_search = Some((s.clone(), back));
                        }
                        let found = self.search(b, *c, false);
                        match (found, self.search_op.take()) {
                            (None, _) => out.push(Effect::Message(self.not_found())),
                            (Some(to), None) => *c = to,
                            (Some(to), Some((op, reg, mut keys))) => {
                                keys.extend(s.chars().map(ViKey::Char));
                                keys.push(ViKey::Enter);
                                if op != Op::Yank {
                                    self.last_change = keys.clone();
                                }
                                let (lo, hi) = ((*c).min(to), (*c).max(to));
                                self.apply_op(op, lo, hi, Kind::Exclusive, reg, b, c, out, keys);
                            }
                        }
                    }
                    None => {
                        self.last_ex = Some(s.clone());
                        self.ex(&s, b, c, out);
                    }
                }
            }
            _ => {}
        }
    }

    fn not_found(&self) -> String {
        format!("Not found: {}", self.last_search.as_ref().map(|s| s.0.as_str()).unwrap_or(""))
    }

    fn ex(&mut self, cmd: &str, b: &mut Vec<char>, c: &mut usize, out: &mut Vec<Effect>) {
        let cmd = cmd.trim();
        match cmd {
            "w" | "w!" => out.push(Effect::Save),
            "wq" | "wq!" | "x" | "x!" => out.extend([Effect::Save, Effect::Leave]),
            "q" | "q!" => out.push(Effect::Leave),
            "noh" | "nohlsearch" | "" => {}
            _ => {
                if let Ok(n) = cmd.parse::<usize>() {
                    *c = first_nb(b, line_start_n(b, n.saturating_sub(1)));
                    return;
                }
                let (range, rest) = if let Some(r) = cmd.strip_prefix('%') {
                    (Some((0, line_no(b, b.len()))), r)
                } else if let Some(r) = cmd.strip_prefix("'<,'>") {
                    let (a, z) = (self.marks.get(&'<').copied().unwrap_or(*c), self.marks.get(&'>').copied().unwrap_or(*c));
                    (Some((line_no(b, a), line_no(b, z))), r)
                } else {
                    (None, cmd)
                };
                match parse_sub(rest) {
                    Some((pat, with, global)) => {
                        let (first, last) = range.unwrap_or_else(|| {
                            let l = line_no(b, *c);
                            (l, l)
                        });
                        self.substitute(b, c, first, last, &pat, &with, global, out);
                    }
                    None => out.push(Effect::Message(format!("Not an editor command: {cmd}"))),
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn substitute(
        &mut self,
        b: &mut Vec<char>,
        c: &mut usize,
        first: usize,
        last: usize,
        pat: &str,
        with: &str,
        global: bool,
        out: &mut Vec<Effect>,
    ) {
        let pat = if pat.is_empty() { self.last_search.as_ref().map(|s| s.0.clone()).unwrap_or_default() } else { pat.into() };
        if pat.is_empty() {
            return;
        }
        let needle: Vec<char> = pat.chars().collect();
        let with: Vec<char> = with.chars().collect();
        let fold = !pat.chars().any(char::is_uppercase);
        let start = line_start_n(b, first);
        let end = le(b, line_start_n(b, last));
        let region = &b[start..end];
        let mut new = Vec::with_capacity(region.len());
        let (mut i, mut n, mut line_done) = (0, 0, false);
        while i < region.len() {
            if region[i] == '\n' {
                line_done = false;
            }
            if !line_done && matches_at(region, i, &needle, fold) {
                new.extend_from_slice(&with);
                i += needle.len();
                n += 1;
                line_done = !global;
            } else {
                new.push(region[i]);
                i += 1;
            }
        }
        if n == 0 {
            out.push(Effect::Message(format!("Pattern not found: {pat}")));
            return;
        }
        self.snapshot(b, *c);
        b.splice(start..end, new);
        self.stale = true;
        *c = first_nb(b, line_start_n(b, last));
    }

    // ---------- Normal and Visual commands ----------

    fn run(&mut self, cmd: Cmd, keys: Vec<ViKey>, b: &mut Vec<char>, c: &mut usize, rows: &dyn Rows, out: &mut Vec<Effect>) {
        let visual = matches!(self.mode, Mode::Visual | Mode::VisualLine);
        let n = cmd.count.unwrap_or(1);
        let reg = cmd.reg;
        let change = |vi: &mut Vi, keys: &[ViKey]| vi.last_change = keys.to_vec();
        if visual {
            self.run_visual(cmd, b, c, rows, out);
            return;
        }
        match cmd.act {
            Act::Move(m) => {
                if let Some((to, _)) = self.motion(m, cmd.count, b, *c, rows, false) {
                    if !matches!(m, Motion::Up | Motion::Down) {
                        self.want = None;
                    }
                    *c = to;
                }
            }
            Act::Op(op, Target::Motion(Motion::Search { back })) => {
                self.search_op = Some((op, reg, keys));
                self.mode = Mode::Search { back, text: String::new() };
            }
            Act::Op(op, target) => {
                let Some((lo, hi, kind)) = self.op_range(op, target, cmd.count, b, *c, rows) else { return };
                if op != Op::Yank {
                    change(self, &keys);
                }
                self.apply_op(op, lo, hi, kind, reg, b, c, out, keys);
            }
            Act::Select { .. } => {}
            Act::DelChar { back } => {
                let l = ls(b, *c);
                let e = le(b, *c);
                let (lo, hi) = if back { ((*c).saturating_sub(n).max(l), *c) } else { (*c, (*c + n).min(e)) };
                if lo < hi {
                    change(self, &keys);
                    self.apply_op(Op::Delete, lo, hi, Kind::Exclusive, reg, b, c, out, keys);
                }
            }
            Act::Subst { line } => {
                let (lo, hi, kind) = if line {
                    (*c, *c, Kind::Linewise)
                } else {
                    (*c, (*c + n).min(le(b, *c)), Kind::Exclusive)
                };
                let hi = if line { line_end_n(b, *c, n) } else { hi };
                self.apply_op(Op::Change, lo, hi, kind, reg, b, c, out, keys);
            }
            Act::Replace(ch) => {
                let e = le(b, *c);
                if *c + n <= e {
                    change(self, &keys);
                    self.snapshot(b, *c);
                    b[*c..*c + n].fill(ch);
                    *c += n - 1;
                    self.stale = true;
                }
            }
            Act::ToggleCase => {
                let e = le(b, *c);
                let hi = (*c + n).min(e);
                if *c < hi {
                    change(self, &keys);
                    self.snapshot(b, *c);
                    toggle_case(b, *c, hi);
                    *c = hi;
                    self.stale = true;
                }
            }
            Act::Join => {
                change(self, &keys);
                self.snapshot(b, *c);
                for _ in 0..n.max(2) - 1 {
                    join(b, c);
                }
                self.stale = true;
            }
            Act::DelToEnd => {
                let hi = line_end_n(b, *c, n);
                change(self, &keys);
                self.apply_op(Op::Delete, *c, hi, Kind::Exclusive, reg, b, c, out, keys);
            }
            Act::ChangeToEnd => {
                let hi = line_end_n(b, *c, n);
                self.apply_op(Op::Change, *c, hi, Kind::Exclusive, reg, b, c, out, keys);
            }
            Act::YankLine => {
                let hi = line_end_n(b, *c, n);
                self.apply_op(Op::Yank, *c, hi, Kind::Linewise, reg, b, c, out, keys);
            }
            Act::Put { before } => {
                change(self, &keys);
                self.put(reg, before, n, b, c);
            }
            Act::Insert(how) => {
                match how {
                    Ins::Before => {}
                    Ins::After => *c = (*c + 1).min(le(b, *c)),
                    Ins::LineStart => *c = first_nb(b, ls(b, *c)),
                    Ins::LineEnd => *c = le(b, *c),
                    Ins::Below | Ins::Above => {}
                }
                self.enter_insert(keys, n, b, *c);
                if matches!(how, Ins::Below | Ins::Above) {
                    // Open a new paragraph; each copy of `3o` opens its own.
                    if how == Ins::Below {
                        *c = le(b, *c);
                        b.insert(*c, '\n');
                        *c += 1;
                    } else {
                        *c = ls(b, *c);
                        b.insert(*c, '\n');
                    }
                    self.stale = true;
                    if let Some(ic) = &mut self.insert_change {
                        ic.new_line = true;
                    }
                }
            }
            Act::Undo => {
                for _ in 0..n {
                    self.step(b, c, true);
                }
            }
            Act::Redo => {
                for _ in 0..n {
                    self.step(b, c, false);
                }
            }
            Act::Repeat => {
                let keys = self.last_change.clone();
                if keys.is_empty() {
                    return;
                }
                for _ in 0..n {
                    if !self.replay(&keys, b, c, rows, out) {
                        break;
                    }
                }
                self.last_change = keys;
            }
            Act::Visual { line } => {
                self.visual_anchor = *c;
                self.mode = if line { Mode::VisualLine } else { Mode::Visual };
            }
            Act::SwapEnds => {}
            Act::Ex => self.mode = Mode::Command(String::new()),
            Act::Search { back } => self.mode = Mode::Search { back, text: String::new() },
            Act::SearchWord { back } => {
                let (lo, hi) = word_obj(b, *c, false, false);
                let word: String = b[lo..hi].iter().collect();
                if !word.trim().is_empty() {
                    self.last_search = Some((word.to_lowercase(), back));
                    match self.search(b, *c, false) {
                        Some(to) => *c = to,
                        None => out.push(Effect::Message(self.not_found())),
                    }
                }
            }
            Act::SetMark(m) => {
                self.marks.insert(m, *c);
            }
            Act::Record(reg) => self.recording = Some((reg, Vec::new())),
            Act::Play(r) => {
                if r == ':' {
                    if let Some(ex) = self.last_ex.clone() {
                        for _ in 0..n {
                            if !self.count_replayed(1) {
                                break;
                            }
                            self.ex(&ex, b, c, out);
                        }
                    }
                    return;
                }
                let r = if r == '@' { self.last_macro.unwrap_or('@') } else { r };
                self.last_macro = Some(r);
                if let Some(keys) = self.macros.get(&r).cloned() {
                    for _ in 0..n {
                        if !self.replay(&keys, b, c, rows, out) {
                            break;
                        }
                    }
                }
            }
            Act::View { view, start } => self.view(view, start, cmd.count, b, c, out),
            Act::SaveQuit => out.extend([Effect::Save, Effect::Leave]),
            Act::Quit => out.push(Effect::Leave),
            Act::Esc => out.push(Effect::Escape),
        }
    }

    /// `z` and Ctrl-e/y. A count before `z` is a paragraph number to go to
    /// first, as with `G`; before Ctrl-e or Ctrl-y it's how many rows.
    fn view(&mut self, view: View, start: bool, count: Option<usize>, b: &[char], c: &mut usize, out: &mut Vec<Effect>) {
        if let View::Scroll(d) = view {
            out.push(Effect::View(View::Scroll(d * count.unwrap_or(1) as isize)));
            return;
        }
        if let Some(n) = count {
            *c = first_nb(b, line_start_n(b, n - 1));
            self.want = None;
        } else if start {
            *c = first_nb(b, ls(b, *c));
            self.want = None;
        }
        out.push(Effect::View(view));
    }

    /// Play `keys` as if typed. Returns false once this keystroke has hit a
    /// limit, so loops around it stop too.
    fn replay(&mut self, keys: &[ViKey], b: &mut Vec<char>, c: &mut usize, rows: &dyn Rows, out: &mut Vec<Effect>) -> bool {
        if self.depth >= MAX_DEPTH {
            return self.halted.is_none();
        }
        self.depth += 1;
        let saved = self.recording.take();
        for &k in keys {
            if !self.count_replayed(1) {
                break;
            }
            self.feed(k, b, c, rows, out);
        }
        self.recording = saved;
        self.depth -= 1;
        self.halted.is_none()
    }

    /// Count `n` more keys played back. False if that's over the limit, or
    /// this keystroke already stopped.
    fn count_replayed(&mut self, n: usize) -> bool {
        if self.halted.is_some() {
            return false;
        }
        self.replayed += n;
        if self.replayed > MAX_REPLAY_KEYS {
            self.halted = Some(format!("Stopped: more than {} keys played back at once", thousands(MAX_REPLAY_KEYS)));
            return false;
        }
        true
    }

    /// Count `size` more characters pasted. False, and nothing should be
    /// pasted, if that's over the limit or this keystroke already stopped.
    fn paste_allowed(&mut self, size: usize) -> bool {
        if self.halted.is_some() {
            return false;
        }
        let total = self.pasted.saturating_add(size);
        if total > MAX_PASTE_CHARS {
            self.halted = Some(format!("Not pasted: more than {} characters at once", thousands(MAX_PASTE_CHARS)));
            return false;
        }
        self.pasted = total;
        true
    }

    /// After a limit: drop whatever the playback left half-typed and go back
    /// to Normal mode, so the text is ready for the next key.
    fn stop(&mut self, b: &mut Vec<char>, c: &mut usize) {
        self.keys.clear();
        self.search_op = None;
        if self.mode == Mode::Insert {
            if let Some(ic) = &mut self.insert_change {
                ic.count = 1;
            }
            self.insert_key(ViKey::Esc, b, c);
        }
        self.mode = Mode::Normal;
        *c = clamp_normal(b, *c);
    }

    fn run_visual(&mut self, cmd: Cmd, b: &mut Vec<char>, c: &mut usize, rows: &dyn Rows, out: &mut Vec<Effect>) {
        let line = self.mode == Mode::VisualLine;
        let (lo, hi) = (self.visual_anchor.min(*c), self.visual_anchor.max(*c));
        let (lo, hi, kind) = if line { (lo, hi, Kind::Linewise) } else { (lo, hi, Kind::Inclusive) };
        let reg = cmd.reg;
        self.marks.insert('<', lo);
        self.marks.insert('>', hi);
        let done = |vi: &mut Vi| {
            if vi.mode != Mode::Insert {
                vi.mode = Mode::Normal;
            }
        };
        match cmd.act {
            Act::Move(m) => {
                if let Some((to, _)) = self.motion(m, cmd.count, b, *c, rows, false) {
                    *c = to;
                }
            }
            Act::Select { obj, around } => {
                if let Some((a, z, _)) = obj_range(b, *c, obj, around, cmd.count.unwrap_or(1)) {
                    self.visual_anchor = a;
                    *c = z.saturating_sub(1).max(a);
                }
            }
            Act::Op(op, _) => {
                self.apply_op(op, lo, hi, kind, reg, b, c, out, Vec::new());
                done(self);
            }
            Act::DelChar { .. } | Act::DelToEnd => {
                self.apply_op(Op::Delete, lo, hi, if matches!(cmd.act, Act::DelToEnd) { Kind::Linewise } else { kind }, reg, b, c, out, Vec::new());
                done(self);
            }
            Act::Subst { .. } | Act::ChangeToEnd => {
                self.apply_op(Op::Change, lo, hi, kind, reg, b, c, out, Vec::new());
                done(self);
            }
            Act::YankLine => {
                self.apply_op(Op::Yank, lo, hi, kind, reg, b, c, out, Vec::new());
                done(self);
            }
            Act::ToggleCase => {
                self.apply_op(Op::Toggle, lo, hi, kind, reg, b, c, out, Vec::new());
                done(self);
            }
            Act::Join => {
                self.snapshot(b, *c);
                *c = lo;
                let lines = line_no(b, hi) - line_no(b, lo);
                for _ in 0..lines.max(1) {
                    join(b, c);
                }
                self.stale = true;
                done(self);
            }
            Act::Put { .. } => {
                let r = self.reg_get(reg);
                let (a, z) = self.range(b, lo, hi, kind);
                self.snapshot(b, *c);
                b.drain(a..z);
                *c = a;
                if let Some(r) = r {
                    let ins: Vec<char> = r.text.chars().collect();
                    let len = ins.len();
                    b.splice(a..a, ins);
                    *c = (a + len).saturating_sub(1);
                }
                self.stale = true;
                done(self);
            }
            Act::Visual { line: l } => {
                if l == line {
                    self.mode = Mode::Normal;
                } else {
                    self.mode = if l { Mode::VisualLine } else { Mode::Visual };
                }
            }
            Act::SwapEnds => {
                std::mem::swap(&mut self.visual_anchor, c);
            }
            Act::Ex => {
                self.mode = Mode::Command("'<,'>".into());
            }
            Act::Esc => self.mode = Mode::Normal,
            Act::Insert(Ins::Before | Ins::LineStart) => {
                *c = lo;
                self.enter_insert(Vec::new(), 1, b, *c);
            }
            Act::Insert(Ins::After | Ins::LineEnd) => {
                *c = (hi + 1).min(b.len());
                self.enter_insert(Vec::new(), 1, b, *c);
            }
            Act::Search { back } => self.mode = Mode::Search { back, text: String::new() },
            Act::Undo => {
                self.apply_op(Op::Lower, lo, hi, kind, reg, b, c, out, Vec::new());
                done(self);
            }
            Act::View { view, start } => self.view(view, start, cmd.count, b, c, out),
            _ => {}
        }
    }

    /// The char range an operator covers, from `lo` to `hi` taken as `kind`.
    /// Linewise ranges take whole paragraphs and their line breaks.
    fn range(&self, b: &[char], lo: usize, hi: usize, kind: Kind) -> (usize, usize) {
        match kind {
            Kind::Exclusive => (lo, hi),
            Kind::Inclusive => (lo, (hi + 1).min(b.len())),
            Kind::Linewise => {
                let a = ls(b, lo);
                let z = le(b, hi);
                if z < b.len() {
                    (a, z + 1)
                } else if a > 0 {
                    // The last paragraph: take the break before it instead.
                    (a - 1, z)
                } else {
                    (a, z)
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_op(
        &mut self,
        op: Op,
        lo: usize,
        hi: usize,
        kind: Kind,
        reg: Option<char>,
        b: &mut Vec<char>,
        c: &mut usize,
        out: &mut Vec<Effect>,
        keys: Vec<ViKey>,
    ) {
        let (a, z) = self.range(b, lo, hi, kind);
        let linewise = kind == Kind::Linewise;
        let text: String = if linewise {
            let s: String = b[ls(b, lo)..le(b, hi)].iter().collect();
            s + "\n"
        } else {
            b[a..z].iter().collect()
        };
        match op {
            Op::Yank => {
                self.reg_set(reg, Reg { text, linewise }, true, out);
                *c = if linewise { (*c).min(lo) } else { a };
            }
            Op::Delete => {
                self.reg_set(reg, Reg { text, linewise }, false, out);
                self.snapshot(b, *c);
                b.drain(a..z);
                self.stale = true;
                *c = if linewise { first_nb(b, ls(b, a.min(b.len()))) } else { a };
            }
            Op::Change => {
                self.reg_set(reg, Reg { text, linewise }, false, out);
                let (a, z) = if linewise { (ls(b, lo), le(b, hi)) } else { (a, z) };
                self.enter_insert(keys, 1, b, *c);
                b.drain(a..z);
                self.stale = true;
                *c = a;
            }
            Op::Indent | Op::Outdent => {
                self.snapshot(b, *c);
                let mut s: String = b.iter().collect();
                crate::format::shift_list_indent(&mut s, lo..hi, op == Op::Outdent);
                *b = s.chars().collect();
                *c = first_nb(b, ls(b, lo.min(b.len())));
                self.stale = true;
            }
            Op::Lower | Op::Upper | Op::Toggle => {
                self.snapshot(b, *c);
                for ch in &mut b[a..z] {
                    *ch = match op {
                        Op::Lower => ch.to_lowercase().next().unwrap_or(*ch),
                        Op::Upper => ch.to_uppercase().next().unwrap_or(*ch),
                        _ => flip_case(*ch),
                    };
                }
                *c = a;
                self.stale = true;
            }
        }
    }

    fn reg_get(&self, reg: Option<char>) -> Option<Reg> {
        let r = reg.unwrap_or('"').to_ascii_lowercase();
        let r = if r == '*' { '+' } else { r };
        self.regs.get(&r).cloned()
    }

    fn reg_set(&mut self, reg: Option<char>, r: Reg, yank: bool, out: &mut Vec<Effect>) {
        match reg {
            Some('_') => return,
            Some(n @ 'A'..='Z') => {
                let n = n.to_ascii_lowercase();
                let e = self.regs.entry(n).or_default();
                e.text.push_str(&r.text);
                e.linewise |= r.linewise;
            }
            Some('+' | '*') => {
                out.push(Effect::Copy(r.text.clone()));
                self.regs.insert('+', r.clone());
            }
            Some(n) => {
                self.regs.insert(n, r.clone());
            }
            None => {
                if yank {
                    self.regs.insert('0', r.clone());
                } else {
                    for i in (1..9).rev() {
                        let from = char::from_digit(i, 10).unwrap();
                        let to = char::from_digit(i + 1, 10).unwrap();
                        if let Some(v) = self.regs.get(&from).cloned() {
                            self.regs.insert(to, v);
                        }
                    }
                    self.regs.insert('1', r.clone());
                }
            }
        }
        self.regs.insert('"', r);
    }

    fn put(&mut self, reg: Option<char>, before: bool, n: usize, b: &mut Vec<char>, c: &mut usize) {
        let Some(r) = self.reg_get(reg) else { return };
        if !self.paste_allowed(r.text.chars().count().saturating_mul(n)) {
            return;
        }
        self.snapshot(b, *c);
        let mut ins: Vec<char> = r.text.repeat(n).chars().collect();
        if r.linewise {
            // Insert at `at`; the new paragraphs start at `start`.
            let e = le(b, *c);
            let (at, start) = if before {
                (ls(b, *c), ls(b, *c))
            } else if e < b.len() {
                (e + 1, e + 1)
            } else {
                // After the last paragraph: its break goes first.
                ins.pop();
                ins.insert(0, '\n');
                (e, e + 1)
            };
            b.splice(at..at, ins);
            *c = first_nb(b, start.min(b.len()));
        } else {
            let len = ins.len();
            let cursor = (*c).min(b.len());
            // An empty paragraph has a boundary on both sides of the cursor.
            // Scanning to its start on every paste slows down macro playback.
            let empty_paragraph = (cursor == 0 || b[cursor - 1] == '\n')
                && (cursor == b.len() || b[cursor] == '\n');
            let at = if before || empty_paragraph {
                cursor
            } else {
                (cursor + 1).min(b.len())
            };
            b.splice(at..at, ins);
            *c = (at + len).saturating_sub(1);
        }
        self.stale = true;
    }

    // ---------- undo ----------

    fn snapshot(&mut self, b: &[char], c: usize) {
        if self.depth > 0 {
            if self.replay_saved {
                return;
            }
            self.replay_saved = true;
        }
        if self.source.is_some() {
            self.pending_snapshot.get_or_insert(c);
        } else {
            self.history.save(b.iter().collect(), c);
        }
    }

    fn step(&mut self, b: &mut Vec<char>, c: &mut usize, back: bool) {
        self.pending_snapshot = None;
        let editor = self.source.is_some();
        let mut text = self.source.take().unwrap_or_else(|| b.iter().collect());
        let at = self.history.step(&mut text, *c, back);
        if editor {
            if at.is_some() {
                *b = crate::editor::visible_text(&text).chars().collect();
            }
            self.source = Some(text);
        } else if at.is_some() {
            *b = text.chars().collect();
        }
        let Some(at) = at else { return };
        *c = at.min(b.len());
        self.stale = true;
    }

    // ---------- motions ----------

    /// Where motion `m` goes from `c`, and how an operator takes it.
    fn motion(&mut self, m: Motion, count: Option<usize>, b: &[char], c: usize, rows: &dyn Rows, op: bool) -> Option<(usize, Kind)> {
        let n = count.unwrap_or(1);
        let len = b.len();
        Some(match m {
            Motion::Left => ((c.saturating_sub(n)).max(ls(b, c)), Kind::Exclusive),
            Motion::Right => {
                let e = le(b, c);
                ((c + n).min(if op { e } else { e.saturating_sub(1).max(ls(b, c)) }), Kind::Exclusive)
            }
            Motion::Down | Motion::Up => {
                let d = if m == Motion::Down { n as isize } else { -(n as isize) };
                if !op && !self.stale
                    && let Some(to) = rows.down(c, d, &mut self.want)
                {
                    return Some((to, Kind::Linewise));
                }
                let col = c - ls(b, c);
                let want = self.want.map_or(col, |w| w as usize);
                self.want = Some(want as f32);
                let line = (line_no(b, c) as isize + d).clamp(0, line_no(b, len) as isize) as usize;
                let s = line_start_n(b, line);
                ((s + want).min(le(b, s)), Kind::Linewise)
            }
            Motion::Page { down, half } => {
                let page = rows.page().max(1);
                let r = if half { page.div_ceil(2) } else { page } * n;
                return self.motion(if down { Motion::Down } else { Motion::Up }, Some(r), b, c, rows, op);
            }
            Motion::Word { big } => {
                let mut to = c;
                for _ in 0..n {
                    to = word_fwd(b, to, big);
                }
                // `dw` on a paragraph's last word stops at its end.
                if op && to > le(b, c) {
                    to = le(b, c).max(c);
                    if to == c && c < len {
                        to = c + 1;
                    }
                }
                (to, Kind::Exclusive)
            }
            Motion::Back { big } => {
                let mut to = c;
                for _ in 0..n {
                    to = word_back(b, to, big);
                }
                (to, Kind::Exclusive)
            }
            Motion::End { big } => {
                let mut to = c;
                for _ in 0..n {
                    to = word_end(b, to, big);
                }
                (to, Kind::Inclusive)
            }
            Motion::LineStart => (ls(b, c), Kind::Exclusive),
            Motion::FirstNonBlank => (first_nb(b, ls(b, c)), Kind::Exclusive),
            Motion::LineEnd => {
                let e = line_end_n(b, c, n);
                if e == ls(b, e) { (e, Kind::Exclusive) } else { (e - 1, Kind::Inclusive) }
            }
            Motion::First => (first_nb(b, line_start_n(b, count.unwrap_or(1) - 1)), Kind::Linewise),
            Motion::Last => {
                let line = count.map_or(line_no(b, len), |n| n - 1);
                (first_nb(b, line_start_n(b, line)), Kind::Linewise)
            }
            Motion::NextLine | Motion::PrevLine => {
                let d = if m == Motion::NextLine { n as isize } else { -(n as isize) };
                let line = (line_no(b, c) as isize + d).clamp(0, line_no(b, len) as isize) as usize;
                (first_nb(b, line_start_n(b, line)), Kind::Linewise)
            }
            // Each jump lands on the first line of a paragraph: see `para_starts`.
            Motion::ParaNext => {
                let starts = para_starts(b);
                let mut to = c;
                for _ in 0..n {
                    to = starts.iter().copied().find(|&s| s > to).unwrap_or(len);
                }
                (to, Kind::Exclusive)
            }
            Motion::ParaPrev => {
                let starts = para_starts(b);
                let mut to = c;
                for _ in 0..n {
                    to = starts.iter().copied().rev().find(|&s| s < to).unwrap_or(0);
                }
                (to, Kind::Exclusive)
            }
            Motion::SentenceNext => {
                let starts = sentence_starts(b);
                let i = starts.partition_point(|&s| s <= c);
                (starts.get(i + n - 1).copied().unwrap_or(len), Kind::Exclusive)
            }
            Motion::SentencePrev => {
                let starts = sentence_starts(b);
                let i = starts.partition_point(|&s| s < c);
                (starts.get(i.saturating_sub(n)).copied().unwrap_or(0), Kind::Exclusive)
            }
            Motion::Find { c: ch, back, till } => {
                self.last_find = Some((ch, back, till));
                (find_in_line(b, c, ch, back, till, n, false)?, if back { Kind::Exclusive } else { Kind::Inclusive })
            }
            Motion::RepeatFind { reverse } => {
                let (ch, back, till) = self.last_find?;
                let back = back != reverse;
                (find_in_line(b, c, ch, back, till, n, true)?, if back { Kind::Exclusive } else { Kind::Inclusive })
            }
            Motion::Match => (match_pair(b, c)?, Kind::Inclusive),
            Motion::SearchNext { reverse } => {
                let mut to = c;
                for _ in 0..n {
                    to = self.search(b, to, reverse)?;
                }
                (to, Kind::Exclusive)
            }
            Motion::Search { .. } => return None,
            Motion::Mark { c: m, line } => {
                let at = self.marks.get(&m).copied()?.min(len);
                if line { (first_nb(b, ls(b, at)), Kind::Linewise) } else { (at, Kind::Exclusive) }
            }
        })
    }

    fn search(&self, b: &[char], c: usize, reverse: bool) -> Option<usize> {
        let (pat, back) = self.last_search.as_ref()?;
        let back = *back != reverse;
        let needle: Vec<char> = pat.chars().collect();
        if needle.is_empty() || needle.len() > b.len() {
            return None;
        }
        let fold = !pat.chars().any(char::is_uppercase);
        let last = b.len() - needle.len();
        let hits = (0..=last).filter(|&i| matches_at(b, i, &needle, fold));
        if back {
            let all: Vec<usize> = hits.collect();
            all.iter().rev().find(|&&i| i < c).or(all.last()).copied()
        } else {
            let all: Vec<usize> = hits.collect();
            all.iter().find(|&&i| i > c).or(all.first()).copied()
        }
    }

    fn op_range(&mut self, op: Op, target: Target, count: Option<usize>, b: &[char], c: usize, rows: &dyn Rows) -> Option<(usize, usize, Kind)> {
        let n = count.unwrap_or(1);
        match target {
            Target::Lines => Some((c, line_end_n(b, c, n), Kind::Linewise)),
            Target::Obj { obj, around } => {
                let (a, z, line) = obj_range(b, c, obj, around, n)?;
                Some(if line { (a, z.saturating_sub(1).max(a), Kind::Linewise) } else { (a, z, Kind::Exclusive) })
            }
            Target::Motion(m) => {
                // `cw` on a word changes to its end, like `ce`, but from a
                // word's last letter it changes only that letter.
                if let Motion::Word { big } = m
                    && op == Op::Change
                    && b.get(c).is_some_and(|ch| !ch.is_whitespace())
                {
                    let mut i = c;
                    for k in 0..n {
                        let at_end = i + 1 >= b.len() || class(b, i + 1, big) != class(b, i, big);
                        if !(k == 0 && at_end) {
                            i = word_end(b, i, big);
                        }
                    }
                    return Some((c, i, Kind::Inclusive));
                }
                let (to, kind) = self.motion(m, count, b, c, rows, true)?;
                let (lo, hi) = (c.min(to), c.max(to));
                Some((lo, hi, kind))
            }
        }
    }
}

// ---------- parsing ----------

fn digit(k: ViKey) -> Option<usize> {
    match k {
        ViKey::Char(c) => c.to_digit(10).map(|d| d as usize),
        _ => None,
    }
}

/// Read a command from the keys typed so far.
fn parse(keys: &[ViKey], visual: bool) -> Parse {
    use ViKey::*;
    let mut i = 0;
    let mut reg = None;
    if keys.first() == Some(&Char('"')) {
        match keys.get(1) {
            None => return Parse::Need,
            Some(Char(r)) if r.is_ascii_alphanumeric() || "\"+*_".contains(*r) => reg = Some(*r),
            _ => return Parse::Bad,
        }
        i = 2;
    }
    let (count, used) = read_count(&keys[i..]);
    i += used;
    let Some(&k) = keys.get(i) else { return Parse::Need };
    let rest = &keys[i + 1..];
    let done = |act| Parse::Done(Cmd { reg, count, act });

    let op = match k {
        Char('d') => Some(Op::Delete),
        Char('c') => Some(Op::Change),
        Char('y') => Some(Op::Yank),
        Char('>') => Some(Op::Indent),
        Char('<') => Some(Op::Outdent),
        _ => None,
    };
    let (op, rest, op_char) = match (op, k, rest.first()) {
        (Some(op), _, _) => (Some(op), rest, k),
        (None, Char('g'), Some(Char('u'))) => (Some(Op::Lower), &rest[1..], Char('u')),
        (None, Char('g'), Some(Char('U'))) => (Some(Op::Upper), &rest[1..], Char('U')),
        (None, Char('g'), Some(Char('~'))) => (Some(Op::Toggle), &rest[1..], Char('~')),
        _ => (None, rest, k),
    };
    if let Some(op) = op {
        if visual {
            return done(Act::Op(op, Target::Lines));
        }
        let (n2, used2) = read_count(rest);
        let rest = &rest[used2..];
        let count = match (count, n2) {
            (Some(a), Some(b)) => Some(a.saturating_mul(b).min(MAX_COUNT)),
            (a, b) => a.or(b),
        };
        let done = |act| Parse::Done(Cmd { reg, count, act });
        let Some(&t) = rest.first() else { return Parse::Need };
        // `dd`, `>>`, `guu`, `gugu`.
        if t == op_char
            || (matches!(op, Op::Lower | Op::Upper | Op::Toggle) && t == Char('g') && rest.get(1) == Some(&op_char))
        {
            return done(Act::Op(op, Target::Lines));
        }
        if matches!(op, Op::Lower | Op::Upper | Op::Toggle) && t == Char('g') && rest.len() < 2 {
            return Parse::Need;
        }
        if let Char(io @ ('i' | 'a')) = t {
            return match rest.get(1) {
                None => Parse::Need,
                Some(&o) => match obj_of(o) {
                    Some(obj) => done(Act::Op(op, Target::Obj { obj, around: io == 'a' })),
                    None => Parse::Bad,
                },
            };
        }
        return match parse_motion(rest) {
            Ok(m) => done(Act::Op(op, Target::Motion(m))),
            Err(need) => {
                if need {
                    Parse::Need
                } else {
                    Parse::Bad
                }
            }
        };
    }

    let simple = match k {
        Char('x') => Some(Act::DelChar { back: false }),
        Char('X') => Some(Act::DelChar { back: true }),
        Char('s') => Some(Act::Subst { line: false }),
        Char('S') => Some(Act::Subst { line: true }),
        Char('~') => Some(Act::ToggleCase),
        Char('J') => Some(Act::Join),
        Char('D') => Some(Act::DelToEnd),
        Char('C') => Some(Act::ChangeToEnd),
        Char('Y') => Some(Act::YankLine),
        Char('p') => Some(Act::Put { before: false }),
        Char('P') => Some(Act::Put { before: true }),
        Char('i') if !visual => Some(Act::Insert(Ins::Before)),
        Char('a') if !visual => Some(Act::Insert(Ins::After)),
        Char('I') => Some(Act::Insert(Ins::LineStart)),
        Char('A') => Some(Act::Insert(Ins::LineEnd)),
        Char('o') if visual => Some(Act::SwapEnds),
        Char('o') => Some(Act::Insert(Ins::Below)),
        Char('O') => Some(Act::Insert(Ins::Above)),
        Char('u') => Some(Act::Undo),
        Char('U') if visual => Some(Act::Op(Op::Upper, Target::Lines)),
        Ctrl('r') => Some(Act::Redo),
        Ctrl('e') => Some(Act::View { view: View::Scroll(1), start: false }),
        Ctrl('y') => Some(Act::View { view: View::Scroll(-1), start: false }),
        Char('.') => Some(Act::Repeat),
        Char('v') => Some(Act::Visual { line: false }),
        Char('V') => Some(Act::Visual { line: true }),
        Char(':') => Some(Act::Ex),
        Char('/') => Some(Act::Search { back: false }),
        Char('?') => Some(Act::Search { back: true }),
        Char('*') => Some(Act::SearchWord { back: false }),
        Char('#') => Some(Act::SearchWord { back: true }),
        Esc | Ctrl('[') => Some(Act::Esc),
        _ => None,
    };
    if let Some(act) = simple {
        return done(act);
    }
    let arg = rest.first();
    match k {
        Char('r' | 'm' | 'q' | '@' | 'Z' | 'z') if arg.is_none() => return Parse::Need,
        Char('r') => {
            return match arg {
                Some(Char(c)) => done(Act::Replace(*c)),
                Some(Enter) => done(Act::Replace('\n')),
                _ => Parse::Bad,
            };
        }
        Char('m') => {
            return match arg {
                Some(Char(c)) if c.is_ascii_alphabetic() => done(Act::SetMark(*c)),
                _ => Parse::Bad,
            };
        }
        Char('q') => {
            return match arg {
                Some(Char(c)) if c.is_ascii_alphanumeric() => done(Act::Record(c.to_ascii_lowercase())),
                _ => Parse::Bad,
            };
        }
        Char('@') => {
            return match arg {
                Some(Char(c)) if c.is_ascii_alphanumeric() || *c == '@' || *c == ':' => done(Act::Play(c.to_ascii_lowercase())),
                _ => Parse::Bad,
            };
        }
        Char('Z') => {
            return match arg {
                Some(Char('Z')) => done(Act::SaveQuit),
                Some(Char('Q')) => done(Act::Quit),
                _ => Parse::Bad,
            };
        }
        Char('z') => {
            let (view, start) = match arg {
                Some(Char('t')) => (View::Top, false),
                Some(Enter) => (View::Top, true),
                Some(Char('z')) => (View::Center, false),
                Some(Char('.')) => (View::Center, true),
                Some(Char('b')) => (View::Bottom, false),
                Some(Char('-')) => (View::Bottom, true),
                _ => return Parse::Bad,
            };
            return done(Act::View { view, start });
        }
        Char(io @ ('i' | 'a')) if visual => {
            return match arg {
                None => Parse::Need,
                Some(&o) => match obj_of(o) {
                    Some(obj) => done(Act::Select { obj, around: io == 'a' }),
                    None => Parse::Bad,
                },
            };
        }
        _ => {}
    }
    match parse_motion(&keys[i..]) {
        Ok(m) => done(Act::Move(m)),
        Err(true) => Parse::Need,
        Err(false) => Parse::Bad,
    }
}

/// A count typed before a command, and how many keys it took.
fn read_count(keys: &[ViKey]) -> (Option<usize>, usize) {
    let mut n: Option<usize> = None;
    let mut used = 0;
    for &k in keys {
        match digit(k) {
            Some(0) if n.is_none() => break, // `0` is a motion
            Some(d) => {
                n = Some(n.unwrap_or(0).saturating_mul(10).saturating_add(d).min(MAX_COUNT));
                used += 1;
            }
            None => break,
        }
    }
    (n, used)
}

/// A motion from `keys`, or whether more keys could make one (`Err(true)`).
fn parse_motion(keys: &[ViKey]) -> Result<Motion, bool> {
    use ViKey::*;
    let Some(&k) = keys.first() else { return Err(true) };
    let arg = keys.get(1).copied();
    Ok(match k {
        Char('h') | Left | Backspace => Motion::Left,
        Char('l') | Right | Char(' ') => Motion::Right,
        Char('j') | Down => Motion::Down,
        Char('k') | Up => Motion::Up,
        Char('w') => Motion::Word { big: false },
        Char('W') => Motion::Word { big: true },
        Char('b') => Motion::Back { big: false },
        Char('B') => Motion::Back { big: true },
        Char('e') => Motion::End { big: false },
        Char('E') => Motion::End { big: true },
        Char('0') => Motion::LineStart,
        Char('^') => Motion::FirstNonBlank,
        Char('$') => Motion::LineEnd,
        Char('G') => Motion::Last,
        Char('+') | Enter => Motion::NextLine,
        Char('-') => Motion::PrevLine,
        Char('}') => Motion::ParaNext,
        Char('{') => Motion::ParaPrev,
        Ctrl('f') => Motion::Page { down: true, half: false },
        Ctrl('b') => Motion::Page { down: false, half: false },
        Ctrl('d') => Motion::Page { down: true, half: true },
        Ctrl('u') => Motion::Page { down: false, half: true },
        Char(')') => Motion::SentenceNext,
        Char('(') => Motion::SentencePrev,
        Char(';') => Motion::RepeatFind { reverse: false },
        Char(',') => Motion::RepeatFind { reverse: true },
        Char('%') => Motion::Match,
        Char('/') => Motion::Search { back: false },
        Char('?') => Motion::Search { back: true },
        Char('n') => Motion::SearchNext { reverse: false },
        Char('N') => Motion::SearchNext { reverse: true },
        Char('g') => match arg {
            None => return Err(true),
            Some(Char('g')) => Motion::First,
            Some(Char('j')) => Motion::Down,
            Some(Char('k')) => Motion::Up,
            _ => return Err(false),
        },
        Char(f @ ('f' | 'F' | 't' | 'T')) => match arg {
            None => return Err(true),
            Some(Char(c)) => Motion::Find { c, back: f == 'F' || f == 'T', till: f == 't' || f == 'T' },
            _ => return Err(false),
        },
        Char(m @ ('\'' | '`')) => match arg {
            None => return Err(true),
            Some(Char(c)) => Motion::Mark { c, line: m == '\'' },
            _ => return Err(false),
        },
        _ => return Err(false),
    })
}

fn obj_of(k: ViKey) -> Option<Obj> {
    let ViKey::Char(c) = k else { return None };
    Some(match c {
        'w' => Obj::Word { big: false },
        'W' => Obj::Word { big: true },
        's' => Obj::Sentence,
        'p' => Obj::Para,
        '"' | '\'' | '`' => Obj::Quote(c),
        '(' | ')' | 'b' => Obj::Pair('(', ')'),
        '[' | ']' => Obj::Pair('[', ']'),
        '{' | '}' | 'B' => Obj::Pair('{', '}'),
        '<' | '>' => Obj::Pair('<', '>'),
        _ => return None,
    })
}

/// `s/pat/with/` or `s/pat/with/g`, with `\/` for a slash.
fn parse_sub(cmd: &str) -> Option<(String, String, bool)> {
    let rest = cmd.strip_prefix("s").or_else(|| cmd.strip_prefix("substitute"))?;
    let mut chars = rest.chars();
    let sep = chars.next()?;
    if sep.is_alphanumeric() || sep.is_whitespace() {
        return None;
    }
    let mut parts = vec![String::new()];
    let mut escaped = false;
    for ch in chars {
        if escaped {
            if ch != sep {
                parts.last_mut()?.push('\\');
            }
            parts.last_mut()?.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == sep && parts.len() < 3 {
            parts.push(String::new());
        } else {
            parts.last_mut()?.push(ch);
        }
    }
    let pat = parts.first()?.clone();
    let with = parts.get(1).cloned().unwrap_or_default();
    let flags = parts.get(2).cloned().unwrap_or_default();
    if !flags.chars().all(|f| f == 'g') {
        return None;
    }
    Some((pat, with, flags.contains('g')))
}

fn key_text(k: ViKey) -> String {
    match k {
        ViKey::Char(c) => c.to_string(),
        ViKey::Ctrl(c) => format!("^{}", c.to_ascii_uppercase()),
        ViKey::Esc => "<Esc>".into(),
        ViKey::Enter => "<CR>".into(),
        ViKey::Backspace => "<BS>".into(),
        ViKey::Left | ViKey::Right | ViKey::Up | ViKey::Down => String::new(),
    }
}

// ---------- text helpers, on chars ----------

/// 10000 as "10,000", for messages.
fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Where each paragraph starts, for `{` and `}`. As in vi, paragraphs are
/// blocks of lines between blank lines (spaces, tabs and `\r` count as
/// blank), so hard-wrapped text jumps a whole block at a time. Text with no
/// blank lines at all is Wordmill's own kind, where every line is a
/// paragraph, so there each line is one.
fn para_starts(b: &[char]) -> Vec<usize> {
    let mut lines = Vec::new();
    let mut i = 0;
    loop {
        let e = le(b, i);
        lines.push((i, b[i..e].iter().all(|c| c.is_whitespace())));
        if e >= b.len() {
            break;
        }
        i = e + 1;
    }
    // A break at the very end leaves an empty last line that separates nothing.
    let blocks = lines.iter().any(|&(s, blank)| blank && s < b.len());
    let mut starts = Vec::new();
    let mut prev_blank = true;
    for (s, blank) in lines {
        if !blank && (prev_blank || !blocks) {
            starts.push(s);
        }
        prev_blank = blank;
    }
    starts
}

/// Start of the paragraph holding `i`.
fn ls(b: &[char], i: usize) -> usize {
    let mut j = i.min(b.len());
    while j > 0 && b[j - 1] != '\n' {
        j -= 1;
    }
    j
}

/// End of the paragraph holding `i`: its line break, or the end of the text.
fn le(b: &[char], i: usize) -> usize {
    let mut j = i.min(b.len());
    while j < b.len() && b[j] != '\n' {
        j += 1;
    }
    j
}

/// The paragraph's end, `n - 1` paragraphs on from `c`'s.
fn line_end_n(b: &[char], c: usize, n: usize) -> usize {
    let mut e = le(b, c);
    for _ in 1..n {
        if e >= b.len() {
            break;
        }
        e = le(b, e + 1);
    }
    e
}

fn first_nb(b: &[char], start: usize) -> usize {
    let e = le(b, start);
    (start..e).find(|&i| b[i] != ' ' && b[i] != '\t').unwrap_or(start.min(e))
}

fn line_no(b: &[char], i: usize) -> usize {
    b[..i.min(b.len())].iter().filter(|&&c| c == '\n').count()
}

fn line_start_n(b: &[char], n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    let mut seen = 0;
    for (i, &c) in b.iter().enumerate() {
        if c == '\n' {
            seen += 1;
            if seen == n {
                return i + 1;
            }
        }
    }
    ls(b, b.len())
}

/// In Normal mode the cursor sits on a character, not after a paragraph's last.
fn clamp_normal(b: &[char], c: usize) -> usize {
    let c = c.min(b.len());
    let at_end = c == b.len() || b[c] == '\n';
    if at_end && c > 0 && b[c - 1] != '\n' {
        c - 1
    } else {
        c
    }
}

fn is_word_char(b: &[char], i: usize) -> bool {
    let c = b[i];
    if c.is_alphanumeric() || c == '_' {
        return true;
    }
    // "don't" and "o’clock" are one word.
    matches!(c, '\'' | '\u{2019}')
        && i > 0
        && i + 1 < b.len()
        && b[i - 1].is_alphanumeric()
        && b[i + 1].is_alphanumeric()
}

/// 0 for space, 1 for word characters, 2 for punctuation; with `big`, any
/// non-space is 1.
fn class(b: &[char], i: usize, big: bool) -> u8 {
    if b[i].is_whitespace() {
        0
    } else if big || is_word_char(b, i) {
        1
    } else {
        2
    }
}

fn word_fwd(b: &[char], mut i: usize, big: bool) -> usize {
    let len = b.len();
    if i >= len {
        return len;
    }
    let c0 = class(b, i, big);
    if c0 != 0 {
        while i < len && class(b, i, big) == c0 {
            i += 1;
        }
    }
    while i < len && class(b, i, big) == 0 {
        i += 1;
    }
    i
}

fn word_back(b: &[char], mut i: usize, big: bool) -> usize {
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && class(b, i, big) == 0 {
        i -= 1;
    }
    let c0 = class(b, i, big);
    while i > 0 && class(b, i - 1, big) == c0 {
        i -= 1;
    }
    i
}

fn word_end(b: &[char], mut i: usize, big: bool) -> usize {
    let len = b.len();
    if i + 1 >= len {
        return i.min(len.saturating_sub(1));
    }
    i += 1;
    while i + 1 < len && class(b, i, big) == 0 {
        i += 1;
    }
    let c0 = class(b, i, big);
    while i + 1 < len && class(b, i + 1, big) == c0 {
        i += 1;
    }
    i
}

/// Where sentences start: after `.`, `!` or `?` (and any closing quotes or
/// brackets) and a space, and at the start of every paragraph.
fn sentence_starts(b: &[char]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at_start = true;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if at_start && !c.is_whitespace() {
            out.push(i);
            at_start = false;
        }
        if c == '\n' {
            at_start = true;
        } else if matches!(c, '.' | '!' | '?') {
            let mut j = i + 1;
            while j < b.len() && matches!(b[j], '"' | '\'' | ')' | ']' | '\u{201D}' | '\u{2019}') {
                j += 1;
            }
            if j >= b.len() || b[j].is_whitespace() {
                at_start = true;
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn find_in_line(b: &[char], c: usize, ch: char, back: bool, till: bool, n: usize, repeat: bool) -> Option<usize> {
    let (s, e) = (ls(b, c), le(b, c));
    let mut at = c;
    for k in 0..n {
        // `;` after `t` would find the same character again; look past it.
        let skip = usize::from(till && repeat && k == 0);
        at = if back {
            (s..at.saturating_sub(skip)).rev().find(|&i| b[i] == ch)?
        } else {
            (at + 1 + skip..e).find(|&i| b[i] == ch)?
        };
    }
    Some(if till { if back { at + 1 } else { at - 1 } } else { at })
}

fn match_pair(b: &[char], c: usize) -> Option<usize> {
    const PAIRS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('\u{201C}', '\u{201D}')];
    let e = le(b, c);
    let at = (c..e).find(|&i| PAIRS.iter().any(|(o, z)| b[i] == *o || b[i] == *z))?;
    let (o, z) = PAIRS.iter().copied().find(|(o, z)| b[at] == *o || b[at] == *z)?;
    if b[at] == o { close_of(b, at + 1, o, z) } else { open_of(b, at, o, z) }
}

/// The unmatched `z` at or after `from`.
fn close_of(b: &[char], from: usize, o: char, z: char) -> Option<usize> {
    let mut depth = 0;
    for (i, &ch) in b.iter().enumerate().skip(from) {
        if ch == o {
            depth += 1;
        } else if ch == z {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

/// The unmatched `o` before `before`.
fn open_of(b: &[char], before: usize, o: char, z: char) -> Option<usize> {
    let mut depth = 0;
    for i in (0..before).rev() {
        if b[i] == z {
            depth += 1;
        } else if b[i] == o {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

/// The word (or the run of spaces) under `c`; `around` adds the spaces after
/// it, or before it when there are none after.
fn word_obj(b: &[char], c: usize, big: bool, around: bool) -> (usize, usize) {
    if b.is_empty() {
        return (0, 0);
    }
    let c = c.min(b.len() - 1);
    let k = class(b, c, big);
    let (mut a, mut z) = (c, c + 1);
    while a > 0 && b[a - 1] != '\n' && class(b, a - 1, big) == k {
        a -= 1;
    }
    while z < b.len() && b[z] != '\n' && class(b, z, big) == k {
        z += 1;
    }
    if around && k != 0 {
        let z0 = z;
        while z < b.len() && (b[z] == ' ' || b[z] == '\t') {
            z += 1;
        }
        if z == z0 {
            while a > 0 && (b[a - 1] == ' ' || b[a - 1] == '\t') {
                a -= 1;
            }
        }
    }
    (a, z)
}

/// A text object's range and whether it is whole paragraphs.
fn obj_range(b: &[char], c: usize, obj: Obj, around: bool, n: usize) -> Option<(usize, usize, bool)> {
    match obj {
        Obj::Word { big } => {
            let (a, mut z) = word_obj(b, c, big, around);
            for _ in 1..n {
                if z >= b.len() {
                    break;
                }
                z = word_obj(b, z, big, around).1;
            }
            Some((a, z, false))
        }
        Obj::Sentence => {
            let starts = sentence_starts(b);
            let i = starts.partition_point(|&s| s <= c);
            let a = if i == 0 { ls(b, c) } else { starts[i - 1].max(ls(b, c)) };
            let mut z = starts.get(i + n - 1).copied().unwrap_or(b.len()).min(le(b, c));
            if !around {
                while z > a && b[z - 1].is_whitespace() {
                    z -= 1;
                }
            }
            Some((a, z, false))
        }
        Obj::Para => {
            let a = ls(b, c);
            let z = line_end_n(b, c, n);
            Some((a, (z + usize::from(around && z < b.len())).max(a), true))
        }
        Obj::Quote(q) => quote_obj(b, c, q, around),
        Obj::Pair(o, z) => {
            let open = if b.get(c) == Some(&o) { c } else { open_of(b, c, o, z)? };
            let close = close_of(b, open + 1, o, z)?;
            Some(if around { (open, close + 1, false) } else { (open + 1, close, false) })
        }
    }
}

/// Quotes on the paragraph around `c`: straight ones by pairing them from the
/// start, or else curly ones.
fn quote_obj(b: &[char], c: usize, q: char, around: bool) -> Option<(usize, usize, bool)> {
    let (s, e) = (ls(b, c), le(b, c));
    let pick = |a: usize, z: usize| {
        if around {
            let mut z2 = z + 1;
            while z2 < e && b[z2] == ' ' {
                z2 += 1;
            }
            (a, z2, false)
        } else {
            (a + 1, z, false)
        }
    };
    let qs: Vec<usize> = (s..e).filter(|&i| b[i] == q).collect();
    for p in qs.chunks(2) {
        if let [a, z] = *p
            && (a <= c && c <= z || c < a)
        {
            return Some(pick(a, z));
        }
    }
    if q == '"' {
        let open = (s..=c.min(e.saturating_sub(1))).rev().find(|&i| b[i] == '\u{201C}')?;
        let close = (open + 1..e).find(|&i| b[i] == '\u{201D}')?;
        return Some(pick(open, close));
    }
    None
}

fn matches_at(b: &[char], i: usize, needle: &[char], fold: bool) -> bool {
    i + needle.len() <= b.len()
        && needle.iter().zip(&b[i..]).all(|(n, h)| if fold { n.to_lowercase().eq(h.to_lowercase()) } else { n == h })
}

fn flip_case(c: char) -> char {
    if c.is_uppercase() {
        c.to_lowercase().next().unwrap_or(c)
    } else {
        c.to_uppercase().next().unwrap_or(c)
    }
}

fn toggle_case(b: &mut [char], a: usize, z: usize) {
    for ch in &mut b[a..z] {
        *ch = flip_case(*ch);
    }
}

/// Join the paragraph at `c` with the next, with one space between.
fn join(b: &mut Vec<char>, c: &mut usize) {
    let e = le(b, *c);
    if e >= b.len() {
        return;
    }
    let mut z = e + 1;
    while z < b.len() && (b[z] == ' ' || b[z] == '\t') {
        z += 1;
    }
    let mut a = e;
    while a > ls(b, *c) && (b[a - 1] == ' ' || b[a - 1] == '\t') {
        a -= 1;
    }
    let space = a > ls(b, *c) && z < b.len() && b[z] != '\n' && b[z] != ')';
    b.splice(a..z, if space { vec![' '] } else { vec![] });
    *c = a;
}

#[cfg(test)]
mod tests;
