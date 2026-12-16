use super::*;

/// Keys as typed in vi docs: `<Esc>`, `<CR>`, `<BS>`, `<C-r>`, else chars.
fn keys(s: &str) -> Vec<ViKey> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(ch) = rest.chars().next() {
        let named = [
            ("<Esc>", ViKey::Esc),
            ("<CR>", ViKey::Enter),
            ("<BS>", ViKey::Backspace),
            ("<C-r>", ViKey::Ctrl('r')),
            ("<C-f>", ViKey::Ctrl('f')),
            ("<C-b>", ViKey::Ctrl('b')),
            ("<C-d>", ViKey::Ctrl('d')),
            ("<C-u>", ViKey::Ctrl('u')),
            ("<C-e>", ViKey::Ctrl('e')),
            ("<C-y>", ViKey::Ctrl('y')),
        ];
        if let Some((tag, k)) = named.iter().find(|(t, _)| rest.starts_with(t)) {
            out.push(*k);
            rest = &rest[tag.len()..];
        } else {
            out.push(ViKey::Char(ch));
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

/// Type `typed` into `start` (with `|` at the cursor) and return the text
/// with `|` at the new cursor.
fn run_with(vi: &mut Vi, start: &str, typed: &str) -> (String, Vec<Effect>) {
    let at = start.chars().position(|c| c == '|').expect("cursor");
    let mut text: String = start.chars().filter(|&c| c != '|').collect();
    let mut cur = Cur::at(at);
    let mut effects = Vec::new();
    for k in keys(typed) {
        effects.extend(vi.key(k, &mut text, &mut cur, &NoRows));
    }
    let mut shown: Vec<char> = text.chars().collect();
    shown.insert(cur.at.min(shown.len()), '|');
    (shown.into_iter().collect(), effects)
}

fn run(start: &str, typed: &str) -> String {
    run_with(&mut Vi::new(), start, typed).0
}

#[track_caller]
fn check(cases: &[(&str, &str, &str)]) {
    for (start, typed, want) in cases {
        assert_eq!(run(start, typed), *want, "{start:?} after {typed:?}");
    }
}

#[test]
fn motions_move_the_cursor() {
    check(&[
        ("|one two three", "w", "one |two three"),
        ("|one two three", "2w", "one two |three"),
        ("one two |three", "b", "one |two three"),
        ("|one two", "e", "on|e two"),
        ("|one, two", "w", "one|, two"),
        ("|one, two", "W", "one, |two"),
        ("|don't stop", "w", "don't |stop"),
        ("  on|e", "0", "|  one"),
        ("  on|e", "^", "  |one"),
        ("|one two", "$", "one tw|o"),
        ("|abc", "l", "a|bc"),
        ("|abc", "5l", "ab|c"),
        ("ab|c", "h", "a|bc"),
        ("|a(b)c", "fc", "a(b)|c"),
        ("|a(b)c", "tc", "a(b|)c"),
        ("a(b)|c", "Fa", "|a(b)c"),
        ("|a.b.c.d", "f.;", "a.b|.c.d"),
        ("|a.b.c.d", "f.;,", "a|.b.c.d"),
        ("|(a(b)c)", "%", "(a(b)c|)"),
        ("(a(b)c|)", "%", "|(a(b)c)"),
    ]);
}

#[test]
fn paragraphs_are_lines_and_j_k_move_by_them_without_a_layout() {
    check(&[
        ("|one\ntwo\nthree", "j", "one\n|two\nthree"),
        ("|one\ntwo\nthree", "2j", "one\ntwo\n|three"),
        ("one\ntwo\nthr|ee", "k", "one\ntw|o\nthree"),
        ("one\ntwo\nthr|ee", "gg", "|one\ntwo\nthree"),
        ("|one\ntwo\nthree", "G", "one\ntwo\n|three"),
        ("|one\ntwo\nthree", "2G", "one\n|two\nthree"),
        ("on|e\ntwo\nthree", "}", "one\n|two\nthree"),
        ("one\ntw|o\nthree", "{", "one\n|two\nthree"),
        ("one\n|two\nthree", "{", "|one\ntwo\nthree"),
        ("|one\ntwo", ":2<CR>", "one\n|two"),
    ]);
}

#[test]
fn sentences_move_by_full_stops() {
    check(&[
        ("|He ran. She hid! Why?", ")", "He ran. |She hid! Why?"),
        ("|He ran. She hid! Why?", "2)", "He ran. She hid! |Why?"),
        ("He ran. She h|id!", "(", "He ran. |She hid!"),
        ("“Go.” |Then", "(", "|“Go.” Then"),
    ]);
}

#[test]
fn operators_take_motions() {
    check(&[
        ("|one two three", "dw", "|two three"),
        ("|one two three", "d2w", "|three"),
        ("|one two three", "2dw", "|three"),
        ("one |two", "dw", "one| "),
        ("|one two\nnext", "dw", "|two\nnext"),
        ("one |two\nnext", "dw", "one| \nnext"),
        ("|one two", "de", "| two"),
        ("one t|wo", "db", "one |wo"),
        ("|one two", "d$", "|"),
        ("|one two", "dtt", "|two"),
        ("|a\nb\nc", "dj", "|c"),
        ("|one two", "cwyes<Esc>", "ye|s two"),
        ("|a b", "cwx<Esc>", "|x b"),
        ("|one two", "yw$p", "one twoone| "),
        ("|one", "gUw", "|ONE"),
        ("|ONE", "guiw", "|one"),
        ("|One", "g~w", "|oNE"),
    ]);
}

#[test]
fn doubled_operators_take_whole_paragraphs() {
    check(&[
        ("|one\ntwo\nthree", "dd", "|two\nthree"),
        ("one\ntwo\n|three", "dd", "one\n|two"),
        ("|one\ntwo\nthree", "2dd", "|three"),
        ("|one", "dd", "|"),
        ("one\n|two\nthree", "yyP", "one\n|two\ntwo\nthree"),
        ("one\n|two\nthree", "yyp", "one\ntwo\n|two\nthree"),
        ("one\n|two", "yyp", "one\ntwo\n|two"),
        ("one\n|two", "ddP", "|two\none"),
        ("|  one", "ccx<Esc>", "|x"),
        ("|one", "gUU", "|ONE"),
        ("|- item", ">>", "    |- item"),
        ("    |- item", "<<", "|- item"),
        ("|plain", ">>", "|plain"),
    ]);
}

#[test]
fn text_objects_select_words_quotes_brackets_and_sentences() {
    check(&[
        ("one t|wo three", "diw", "one | three"),
        ("one t|wo three", "daw", "one |three"),
        ("one t|wo", "daw", "on|e"),
        ("say \"he|llo\" now", "di\"", "say \"|\" now"),
        ("say \"he|llo\" now", "da\"", "say |now"),
        ("say “he|llo” now", "di\"", "say “|” now"),
        ("f(a, |b)", "di(", "f(|)"),
        ("f(a, |b)", "da(", "|f"),
        ("[x [|y] z]", "di[", "[x [|] z]"),
        ("He ran. She h|id. End.", "dis", "He ran. | End."),
        ("He ran. She h|id. End.", "das", "He ran. |End."),
        ("one\nt|wo\nthree", "dip", "one\n|three"),
        ("one\nt|wo\nthree", "yipP", "one\n|two\ntwo\nthree"),
    ]);
}

#[test]
fn simple_commands_edit_in_place() {
    check(&[
        ("|abc", "x", "|bc"),
        ("|abc", "2x", "|c"),
        ("ab|c", "X", "a|c"),
        ("|abc", "rz", "|zbc"),
        ("|abc", "3rz", "zz|z"),
        ("|abc", "~", "A|bc"),
        ("|one\n  two", "J", "one| two"),
        ("|a\nb\nc", "3J", "a b| c"),
        ("on|e two", "D", "o|n"),
        ("on|e two", "Cx<Esc>", "on|x"),
        ("|abc", "sz<Esc>", "|zbc"),
        ("|one", "Sx<Esc>", "|x"),
        ("|one two", "xp", "n|oe two"),
        ("|ab", "ix<Esc>", "|xab"),
        ("|ab", "ax<Esc>", "a|xb"),
        ("a|b", "Ax<Esc>", "ab|x"),
        ("  a|b", "Ix<Esc>", "  |xab"),
        ("|one\nthree", "otwo<Esc>", "one\ntw|o\nthree"),
        ("one\n|three", "Otwo<Esc>", "one\ntw|o\nthree"),
        ("|ab", "3ix<Esc>", "xx|xab"),
        ("|a", "3ox<Esc>", "a\nx\nx\n|x"),
        ("|ab", "ixy<BS>z<Esc>", "x|zab"),
        ("|ab", "ix<CR>y<Esc>", "x\n|yab"),
    ]);
}

#[test]
fn undo_and_redo_step_through_whole_commands() {
    check(&[
        ("|one two", "dwu", "|one two"),
        ("|one two", "dwdwuu", "|one two"),
        ("|one two", "dwu<C-r>", "|two"),
        ("|ab", "ixyz<Esc>u", "|ab"),
        ("|ab", "ixyz<Esc>u<C-r>", "xy|zab"),
    ]);
}

#[test]
fn dot_repeats_the_last_change() {
    check(&[
        ("|a b c d", "dw.", "|c d"),
        ("|a b c d", "dw2.", "|d"),
        ("|x\ny", "A!<Esc>j.", "x!\ny|!"),
        ("|one one", "cwtwo<Esc>w.", "two tw|o"),
        ("|a\nb", "ddu.", "|b"),
        ("|a b c", "dwyw.", "|c"),
    ]);
}

#[test]
fn registers_hold_what_was_yanked_and_deleted() {
    check(&[
        ("|one two", "\"ayw$\"ap", "one twoone| "),
        ("|one two", "\"ayww\"byw0\"bP", "tw|oone two"),
        ("|one two", "\"ayw\"Ayw$\"ap", "one twoone one| "),
        ("|one two", "yw\"_dw$p", "twoone| "),
        ("|one two", "dw\"1P", "one| two"),
        ("|a\nb", "yyjdd\"0p", "a\n|a"),
    ]);
    let (_, effects) = run_with(&mut Vi::new(), "|one", "\"+yiw");
    assert_eq!(effects, [Effect::Copy("one".into())]);
}

#[test]
fn macros_record_and_play_keys() {
    check(&[
        ("|a\nb\nc", "qaA;<Esc>jq@a", "a;\nb;\n|c"),
        ("|a\nb\nc", "qaA;<Esc>jq2@a", "a;\nb;\nc|;"),
        ("|a\nb\nc", "qaA;<Esc>jq@a@@", "a;\nb;\nc|;"),
        ("|one\ntwo", "qaI- <Esc>jq@a", "- one\n-| two"),
    ]);
    // A macro that plays itself stops instead of looping.
    let (text, _) = run_with(&mut Vi::new(), "|a", "qbq qbx@bq@b");
    assert!(text.starts_with('|') || text.len() <= 2, "{text}");
}

/// Type `typed` into `text` from the start, returning what vi said.
fn type_into(vi: &mut Vi, text: &mut String, cur: &mut Cur, typed: &str) -> Vec<Effect> {
    keys(typed).into_iter().flat_map(|k| vi.key(k, text, cur, &NoRows)).collect()
}

fn said(effects: &[Effect], start: &str) -> bool {
    effects.iter().any(|e| matches!(e, Effect::Message(m) if m.starts_with(start)))
}

#[test]
fn a_count_on_a_macro_stops_at_the_replay_limit() {
    let mut vi = Vi::new();
    let mut text = "a".repeat(20_000);
    let mut cur = Cur::at(0);
    type_into(&mut vi, &mut text, &mut cur, "qaxq");
    assert_eq!(text.len(), 19_999);
    let said_ = type_into(&mut vi, &mut text, &mut cur, "99999@a");
    assert!(said(&said_, "Stopped"), "{said_:?}");
    assert_eq!(text.len(), 19_999 - MAX_REPLAY_KEYS, "exactly the limit's worth of keys ran");
    // Still editable, in Normal mode with nothing pending, and the whole
    // run is one undo step.
    assert_eq!(vi.status(), "");
    type_into(&mut vi, &mut text, &mut cur, "0iok<Esc>");
    assert!(text.starts_with("oka"), "{}", &text[..5]);
    type_into(&mut vi, &mut text, &mut cur, "uu");
    assert_eq!(text.len(), 19_999);
}

#[test]
fn a_macro_that_doubles_itself_stops_at_the_replay_limit() {
    // `@a@a` inside `a` stays under the nesting limit but plays 2^20 times:
    // depth alone would let it type a million x's.
    let mut vi = Vi::new();
    let mut text = String::new();
    let mut cur = Cur::at(0);
    type_into(&mut vi, &mut text, &mut cur, "qaqqaix<Esc>@a@aq");
    assert_eq!(text, "x");
    let started = std::time::Instant::now();
    let said_ = type_into(&mut vi, &mut text, &mut cur, "@a");
    assert!(said(&said_, "Stopped"), "{said_:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
    let xs = text.len();
    assert!(xs > 100 && xs < MAX_REPLAY_KEYS, "{xs}");
    // A macro stopped in the middle of typing leaves Insert mode.
    assert!(!vi.is_insert());
    assert_eq!(vi.status(), "");
    type_into(&mut vi, &mut text, &mut cur, "0x");
    assert_eq!(text.len(), xs - 1);
    // The next keystroke starts a fresh allowance.
    type_into(&mut vi, &mut text, &mut cur, "qbAy<Esc>q3@b");
    assert!(text.ends_with("yyyy"));
}

#[test]
fn a_counted_paste_over_the_size_limit_pastes_nothing() {
    let mut vi = Vi::new();
    let mut text = "abcdefghijk".to_string();
    let mut cur = Cur::at(0);
    let said_ = type_into(&mut vi, &mut text, &mut cur, "yiw100000p");
    assert!(said(&said_, "Not pasted"), "{said_:?}");
    assert_eq!(text, "abcdefghijk");
    // A smaller paste still works, and so does typing.
    type_into(&mut vi, &mut text, &mut cur, "3p");
    assert_eq!(text.len(), 11 * 4);
    type_into(&mut vi, &mut text, &mut cur, "0x");
    assert_eq!(text.len(), 11 * 4 - 1);
    // Exactly the limit is allowed.
    let mut text = "abcdefghij".to_string();
    let mut cur = Cur::at(0);
    let said_ = type_into(&mut vi, &mut text, &mut cur, "yiw99999p");
    assert!(said_.is_empty(), "{said_:?}");
    assert_eq!(text.len(), MAX_PASTE_CHARS);
}

#[test]
fn pastes_repeated_by_a_macro_share_one_size_limit() {
    let mut vi = Vi::new();
    let word = "w".repeat(1_000);
    let mut text = word.clone();
    let mut cur = Cur::at(0);
    type_into(&mut vi, &mut text, &mut cur, "yiwqapq");
    assert_eq!(text.len(), 2_000);
    let started = std::time::Instant::now();
    let said_ = type_into(&mut vi, &mut text, &mut cur, "5000@a");
    assert!(said(&said_, "Not pasted"), "{said_:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(text.len(), 2_000 + MAX_PASTE_CHARS, "a thousand pastes, then none");
    // Still editable, and one `u` takes back the whole run.
    type_into(&mut vi, &mut text, &mut cur, "x");
    assert_eq!(text.len(), 1_999 + MAX_PASTE_CHARS);
    type_into(&mut vi, &mut text, &mut cur, "uu");
    assert_eq!(text.len(), 2_000);
}

#[test]
fn repeated_insert_shares_the_size_limit() {
    let mut vi = Vi::new();
    let mut text = String::new();
    let mut cur = Cur::at(0);
    let said_ = type_into(&mut vi, &mut text, &mut cur, "100000ihello world<Esc>");
    assert!(said(&said_, "Not pasted"), "{said_:?}");
    assert_eq!(text, "hello world", "typed once, not repeated");
    assert!(!vi.is_insert());
    let said_ = type_into(&mut vi, &mut text, &mut cur, "3A!<Esc>");
    assert!(said_.is_empty());
    assert_eq!(text, "hello world!!!");
    type_into(&mut vi, &mut text, &mut cur, "3o-<Esc>");
    assert_eq!(text, "hello world!!!\n-\n-\n-");
}

#[test]
fn two_counts_multiply_only_up_to_the_largest_count() {
    let words = "w ".repeat(1_000);
    let started = std::time::Instant::now();
    assert_eq!(run(&format!("|{words}"), "99999d99999w"), "|");
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
}

#[test]
fn visual_mode_selects_and_operates() {
    check(&[
        ("|one two", "vld", "|e two"),
        ("|one two", "vey$p", "one twoon|e"),
        ("one t|wo three", "viwd", "one | three"),
        ("|one two", "veU", "|ONE two"),
        ("|ONE two", "veu", "|one two"),
        ("|a\nb\nc", "Vjd", "|c"),
        ("|a\nb\nc", "VjJ", "a| b\nc"),
        ("|abc", "lvhd", "|c"),
        ("|abc", "vlohd", "|c"),
        ("|one two", "vecx<Esc>", "|x two"),
        ("|- a\n- b", "Vj>", "    |- a\n    - b"),
        ("|one two", "vy", "|one two"),
        ("|one", "v<Esc>x", "|ne"),
    ]);
    let mut vi = Vi::new();
    let (_, _) = run_with(&mut vi, "|one two", "vl");
    assert_eq!(vi.selection("one two", 1), Some((0, 2)));
    assert_eq!(vi.status(), "-- VISUAL --");
}

#[test]
fn search_finds_text_ignoring_case_unless_capitals() {
    check(&[
        ("|one Two two", "/two<CR>", "one |Two two"),
        ("|one Two two", "/Two<CR>n", "one |Two two"),
        ("|a x a x", "/x<CR>n", "a x a |x"),
        ("|a x a x", "/x<CR>nn", "a |x a x"),
        ("a x a |x", "?x<CR>", "a |x a x"),
        ("|a x a x", "/x<CR>N", "a x a |x"),
        ("|cat dog cat", "*", "cat dog |cat"),
        ("|one two", "d/two<CR>", "|two"),
        ("|a b c b", "d/b<CR>w.", "b |b"),
    ]);
    let (_, effects) = run_with(&mut Vi::new(), "|abc", "/zzz<CR>");
    assert_eq!(effects, [Effect::Message("Not found: zzz".into())]);
}

#[test]
fn marks_remember_places() {
    check(&[
        ("one t|wo\nthree", "majj`a", "one t|wo\nthree"),
        ("one t|wo\nthree", "maj'a", "|one two\nthree"),
        ("|one\ntwo\nthree", "jmaggd'a", "|three"),
    ]);
}

#[test]
fn ex_commands_save_leave_go_and_substitute() {
    let effects = |typed: &str| run_with(&mut Vi::new(), "|x", typed).1;
    assert_eq!(effects(":w<CR>"), [Effect::Save]);
    assert_eq!(effects(":wq<CR>"), [Effect::Save, Effect::Leave]);
    assert_eq!(effects(":x<CR>"), [Effect::Save, Effect::Leave]);
    assert_eq!(effects(":q<CR>"), [Effect::Leave]);
    assert_eq!(effects("ZZ"), [Effect::Save, Effect::Leave]);
    assert_eq!(effects(":nope<CR>"), [Effect::Message("Not an editor command: nope".into())]);
    check(&[
        ("|a a\na a", ":s/a/b/<CR>", "|b a\na a"),
        ("|a a\na a", ":s/a/b/g<CR>", "|b b\na a"),
        ("|a a\na a", ":%s/a/b/g<CR>", "b b\n|b b"),
        ("|A a", ":s/a/b/g<CR>", "|b b"),
        ("|A a", ":s/A/b/g<CR>", "|b a"),
        ("|a/b", ":s/\\//-/<CR>", "|a-b"),
        ("|a\na\na", "Vj:s/a/b/<CR>", "b\n|b\na"),
        ("|a a", ":s/a/b/<CR>@:", "|b b"),
        ("|x", ":s/x<BS>a<Esc>", "|x"),
    ]);
}

#[test]
fn esc_with_nothing_to_cancel_is_passed_to_the_app() {
    // The app leaves focus mode on the second of two in quick succession.
    let effects = |typed: &str| run_with(&mut Vi::new(), "|x", typed).1;
    assert_eq!(effects("<Esc>"), [Effect::Escape]);
    assert_eq!(effects("<Esc><Esc>"), [Effect::Escape, Effect::Escape]);
    assert!(effects("ia<Esc>").is_empty(), "Esc in Insert only returns to Normal");
    assert!(effects("v<Esc>").is_empty());
    assert!(effects("d<Esc>").is_empty(), "Esc cancels a pending command");
}

#[test]
fn the_status_shows_mode_pending_keys_and_recording() {
    let mut vi = Vi::new();
    run_with(&mut vi, "|x", "\"a2d");
    assert_eq!(vi.status(), "\"a2d");
    let mut vi = Vi::new();
    run_with(&mut vi, "|x", "qai");
    assert_eq!(vi.status(), "-- INSERT --  recording @a");
    let mut vi = Vi::new();
    run_with(&mut vi, "|x", ":wq");
    assert_eq!(vi.status(), ":wq");
}

#[test]
fn normal_mode_keeps_the_cursor_on_a_character() {
    check(&[("ab|", "<Esc>", "a|b"), ("ab\n|", "<Esc>", "ab\n|"), ("|", "x", "|"), ("|", "dd", "|"), ("|", "p", "|")]);
}

#[test]
fn a_selection_made_while_inserting_is_typed_over() {
    let mut vi = Vi::new();
    vi.mode = Mode::Insert;
    let mut text = "hello world".to_string();
    let mut cur = Cur { anchor: 0, at: 5 };
    vi.key(ViKey::Char('X'), &mut text, &mut cur, &NoRows);
    assert_eq!((text.as_str(), cur.at), ("X world", 1));
}

/// No screen layout, and a page of `.0` rows.
struct Paged(usize);

impl Rows for Paged {
    fn down(&self, _: usize, _: isize, _: &mut Option<f32>) -> Option<usize> {
        None
    }
    fn page(&self) -> usize {
        self.0
    }
}

#[test]
fn ctrl_f_b_d_and_u_move_by_the_page_and_half_page() {
    let page = |start: &str, typed: &str| {
        let at = start.chars().position(|c| c == '|').unwrap();
        let mut text: String = start.chars().filter(|&c| c != '|').collect();
        let mut cur = Cur::at(at);
        let mut vi = Vi::new();
        for k in keys(typed) {
            vi.key(k, &mut text, &mut cur, &Paged(4));
        }
        let mut shown: Vec<char> = text.chars().collect();
        shown.insert(cur.at, '|');
        shown.into_iter().collect::<String>()
    };
    let lines = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj";
    let at = |line: usize| {
        let mut v: Vec<&str> = lines.split('\n').collect();
        let marked = format!("|{}", v[line]);
        v[line] = &marked;
        v.join("\n")
    };
    assert_eq!(page(&at(0), "<C-f>"), at(4));
    assert_eq!(page(&at(0), "2<C-f>"), at(8));
    assert_eq!(page(&at(0), "<C-f><C-f><C-f>"), at(9), "stops at the end");
    assert_eq!(page(&at(8), "<C-b>"), at(4));
    assert_eq!(page(&at(0), "<C-d>"), at(2));
    assert_eq!(page(&at(5), "<C-u>"), at(3));
    assert_eq!(page(&at(5), "<C-u><C-u><C-u>"), at(0), "stops at the start");
}

#[test]
fn braces_jump_by_paragraph() {
    check(&[
        ("|one two\nthree\nfour", "}", "one two\n|three\nfour"),
        ("|one two\nthree\nfour", "2}", "one two\nthree\n|four"),
        ("one two\nthree\nfo|ur", "{", "one two\nthree\n|four"),
        ("one two\nthree\nfo|ur", "{{", "one two\n|three\nfour"),
        ("one two\nthree\n|four", "d{", "one two\n|four"),
        // Blank lines between paragraphs are skipped both ways.
        ("|one\n\ntwo\n\nthree", "}", "one\n\n|two\n\nthree"),
        ("|one\n\ntwo\n\nthree", "2}", "one\n\ntwo\n\n|three"),
        ("|one\n\n\ntwo", "}", "one\n\n\n|two"),
        ("one\n\ntwo\n\nth|ree", "{", "one\n\ntwo\n\n|three"),
        ("one\n\ntwo\n\n|three", "{", "one\n\n|two\n\nthree"),
        ("one\n\ntwo\n\n|three", "2{", "|one\n\ntwo\n\nthree"),
        ("\n\n|one", "{", "|\n\none"),
        // A break at the very end doesn't make the text hard-wrapped.
        ("|one\ntwo\n", "}", "one\n|two\n"),
    ]);
}

#[test]
fn braces_jump_whole_hard_wrapped_paragraphs() {
    check(&[
        // Several lines per paragraph, Enter at the end of each.
        ("|one a\none b\n\ntwo a\ntwo b", "}", "one a\none b\n\n|two a\ntwo b"),
        ("one a\none |b\n\ntwo a\ntwo b", "}", "one a\none b\n\n|two a\ntwo b"),
        ("one a\none b\n\ntwo a\ntwo |b", "{", "one a\none b\n\n|two a\ntwo b"),
        ("one a\none b\n\n|two a\ntwo b", "{", "|one a\none b\n\ntwo a\ntwo b"),
        ("|a\nb\n\nc\nd\n\ne", "2}", "a\nb\n\nc\nd\n\n|e"),
        // The last paragraph runs to the end of the text.
        ("a\n\n|b\nc", "}", "a\n\nb\n|c"),
        // Lines of spaces, tabs or a Windows \r are blank too.
        ("|a\nb\n  \t\nc", "}", "a\nb\n  \t\n|c"),
        ("|a\r\nb\r\n\r\nc", "}", "a\r\nb\r\n\r\n|c"),
    ]);
}

#[test]
fn z_asks_the_editor_to_place_the_cursor_row() {
    let view = |start: &str, typed: &str| run_with(&mut Vi::new(), start, typed);
    for (typed, want) in [("zt", View::Top), ("zz", View::Center), ("zb", View::Bottom)] {
        assert_eq!(view("one\n  tw|o\nthree", typed), ("one\n  tw|o\nthree".into(), vec![Effect::View(want)]), "{typed}");
    }
    // `z<CR>`, `z.` and `z-` also go to the paragraph's first non-blank.
    for (typed, want) in [("z<CR>", View::Top), ("z.", View::Center), ("z-", View::Bottom)] {
        assert_eq!(view("one\n  tw|o\nthree", typed), ("one\n  |two\nthree".into(), vec![Effect::View(want)]), "{typed}");
    }
    // A count is a paragraph to go to first.
    assert_eq!(view("|one\n  two\nthree", "2zz"), ("one\n  |two\nthree".into(), vec![Effect::View(View::Center)]));
    assert_eq!(view("|one\ntwo", "9zt"), ("one\n|two".into(), vec![Effect::View(View::Top)]));
    // Not a command: nothing moves, and the next key works.
    assert_eq!(view("|one two", "zqw"), ("one |two".into(), vec![]));
}

#[test]
fn ctrl_e_and_ctrl_y_scroll_by_rows() {
    let view = |typed: &str| run_with(&mut Vi::new(), "one\nt|wo", typed);
    assert_eq!(view("<C-e>"), ("one\nt|wo".into(), vec![Effect::View(View::Scroll(1))]));
    assert_eq!(view("<C-y>"), ("one\nt|wo".into(), vec![Effect::View(View::Scroll(-1))]));
    assert_eq!(view("3<C-e>"), ("one\nt|wo".into(), vec![Effect::View(View::Scroll(3))]));
    // In Visual mode too, keeping the selection.
    let mut vi = Vi::new();
    let (_, effects) = run_with(&mut vi, "one\nt|wo", "vzz<C-y>");
    assert_eq!(effects, [Effect::View(View::Center), Effect::View(View::Scroll(-1))]);
    assert_eq!(vi.mode, Mode::Visual);
    // They aren't changes: `.` doesn't repeat them.
    assert_eq!(run("|one two", "dwzz."), "|");
}
