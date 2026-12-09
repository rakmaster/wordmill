use super::*;

/// Keys as typed in vi docs: `<Esc>`, `<CR>`, `<BS>`, `<C-r>`, else chars.
fn keys(s: &str) -> Vec<ViKey> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(ch) = rest.chars().next() {
        let named = [("<Esc>", ViKey::Esc), ("<CR>", ViKey::Enter), ("<BS>", ViKey::Backspace), ("<C-r>", ViKey::Ctrl('r'))];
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
fn esc_with_nothing_to_cancel_leaves_focus_mode() {
    let effects = |typed: &str| run_with(&mut Vi::new(), "|x", typed).1;
    assert_eq!(effects("<Esc>"), [Effect::Leave]);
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
