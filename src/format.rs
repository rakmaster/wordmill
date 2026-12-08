//! Lightweight Markdown-style inline formatting stored directly in chapter text:
//! `**bold**`, `*italic*`, `__underline__`, `#`/`##`/`###` heading lines,
//! `-`/`1.` list lines, and `[[inline notes]]` that are the writer's own and
//! never print, export or count as words.

use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub heading: u8,
    /// True for list item lines.
    pub list: bool,
    /// True for the formatting characters themselves (shown dimmed).
    pub marker: bool,
    /// Inside an inline note, `[[...]]`, brackets included.
    pub note: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Unordered,
    Ordered,
}

/// Split `text` into consecutive styled byte ranges covering the whole string.
pub fn spans(text: &str) -> Vec<(Range<usize>, Style)> {
    let mut out: Vec<(Range<usize>, Style)> = Vec::new();
    let mut push = |range: Range<usize>, style: Style| {
        if range.is_empty() {
            return;
        }
        if let Some((r, s)) = out.last_mut()
            && *s == style && r.end == range.start {
                r.end = range.end;
                return;
            }
        out.push((range, style));
    };

    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        let heading = heading_level(line);
        let list = list_marker(line);
        let base = Style {
            heading,
            list: list.is_some(),
            ..Style::default()
        };
        let mut cur = base;
        let mut i = 0;
        if heading > 0 {
            let n = heading as usize + 1;
            push(line_start..line_start + n, Style { marker: true, ..base });
            i = n;
        } else if let Some((_, n)) = list {
            push(line_start..line_start + n, Style { marker: true, ..base });
            i = n;
        }
        let bytes = line.as_bytes();
        let mut seg_start = i;
        while i < bytes.len() {
            let rest = &bytes[i..];
            if rest.starts_with(NOTE_OPEN.as_bytes()) {
                // A note runs to its `]]`, or to the end of the line while
                // it's still being typed. Formatting inside it is left alone.
                push(line_start + seg_start..line_start + i, cur);
                let body = i + NOTE_OPEN.len();
                let close = line[body..].find(NOTE_CLOSE).map(|p| body + p);
                let end = close.unwrap_or(line.trim_end_matches(['\n', '\r']).len().max(body));
                let note = Style { note: true, ..base };
                push(line_start + i..line_start + body, Style { marker: true, ..note });
                push(line_start + body..line_start + end, note);
                i = match close {
                    Some(c) => {
                        push(line_start + c..line_start + c + NOTE_CLOSE.len(), Style { marker: true, ..note });
                        c + NOTE_CLOSE.len()
                    }
                    None => end,
                };
                seg_start = i;
                continue;
            }
            let (len, toggle): (usize, fn(&mut Style)) = if rest.starts_with(b"**") {
                (2, |s| s.bold = !s.bold)
            } else if rest.starts_with(b"__") {
                (2, |s| s.underline = !s.underline)
            } else if rest[0] == b'*' {
                (1, |s| s.italic = !s.italic)
            } else {
                i += 1;
                continue;
            };
            push(line_start + seg_start..line_start + i, cur);
            let mut m = cur;
            m.marker = true;
            push(line_start + i..line_start + i + len, m);
            toggle(&mut cur);
            i += len;
            seg_start = i;
        }
        push(line_start + seg_start..line_start + line.len(), cur);
        line_start += line.len();
    }
    out
}

pub const NOTE_OPEN: &str = "[[";
pub const NOTE_CLOSE: &str = "]]";

/// Byte ranges of the inline notes in `text`, brackets included. A note
/// stays on its line: an unclosed `[[` runs to the end of the line.
pub fn notes(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        let mut from = 0;
        while let Some(p) = content[from..].find(NOTE_OPEN) {
            let a = from + p;
            let body = a + NOTE_OPEN.len();
            let b = content[body..].find(NOTE_CLOSE).map_or(content.len(), |q| body + q + NOTE_CLOSE.len());
            out.push(line_start + a..line_start + b);
            from = b;
        }
        line_start += line.len();
    }
    out
}

/// What a note says, without its brackets or surrounding spaces.
pub fn note_text(text: &str, range: Range<usize>) -> &str {
    let t = &text[range];
    let t = t.strip_prefix(NOTE_OPEN).unwrap_or(t);
    t.strip_suffix(NOTE_CLOSE).unwrap_or(t).trim()
}

/// True if any of `notes` overlaps `range`.
pub fn in_note(notes: &[Range<usize>], range: &Range<usize>) -> bool {
    notes.iter().any(|n| n.start < range.end && range.start < n.end)
}

/// `text` as readers see it: notes removed along with a space beside them,
/// and lines that held nothing but notes dropped altogether.
pub fn strip_notes(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains(NOTE_OPEN) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (content, ending) = line.split_at(line.trim_end_matches(['\n', '\r']).len());
        let ranges = notes(content);
        if ranges.is_empty() {
            out.push_str(line);
            continue;
        }
        let mut kept = String::with_capacity(content.len());
        let mut at = 0;
        for r in ranges {
            kept.push_str(&content[at..r.start]);
            at = r.end;
            // "said [[x]] hi" -> "said hi"; "[[x]] He" -> "He".
            if kept.ends_with(' ') || kept.trim().is_empty() {
                while content[at..].starts_with(' ') {
                    at += 1;
                }
            }
            // "said [[x]]." -> "said."
            if content[at..].starts_with(['.', ',', ';', ':', '!', '?', ')', '\u{201D}']) {
                kept.truncate(kept.trim_end_matches(' ').len());
            }
        }
        kept.push_str(&content[at..]);
        let kept = kept.trim_end();
        // Nothing left but markers: a note-only line, heading or list item.
        if kept.trim_matches(|c: char| c == ' ' || c == '#' || c == '-' || c == '*').is_empty() {
            continue;
        }
        out.push_str(kept);
        out.push_str(ending);
    }
    out.into()
}

fn heading_level(line: &str) -> u8 {
    for (n, p) in [(3u8, "### "), (2, "## "), (1, "# ")] {
        if line.starts_with(p) {
            return n;
        }
    }
    0
}

const INDENT: &str = "    ";

fn indent_len(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// Return the list kind and byte length (including any leading indent) of a
/// `- ` or `N. ` marker.
fn list_marker(line: &str) -> Option<(ListKind, usize)> {
    let ind = indent_len(line);
    let rest = &line[ind..];
    if rest.starts_with("- ") {
        return Some((ListKind::Unordered, ind + 2));
    }
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && rest[digits..].starts_with(". ") {
        Some((ListKind::Ordered, ind + digits + 2))
    } else {
        None
    }
}

pub fn paragraph_prefix_len(line: &str) -> usize {
    let heading = heading_level(line);
    if heading > 0 { usize::from(heading) + 1 } else { list_marker(line).map_or(0, |(_, len)| len) }
}

/// A line that marks a scene break: a lone `#`, or `***` / `* * *` as many
/// writers type it. The Format tab and exports draw it in the Book style.
pub fn is_scene_break(line: &str) -> bool {
    matches!(line.trim(), "#" | "***" | "* * *")
}

/// True if the line containing char position `pos` is a list item.
pub fn is_list_line(text: &str, pos: usize) -> bool {
    let b = char_to_byte(text, pos);
    let start = text[..b].rfind('\n').map_or(0, |p| p + 1);
    let end = text[b..].find('\n').map_or(text.len(), |p| b + p);
    list_marker(&text[start..end]).is_some()
}

/// Indent (or outdent) every list line touched by `sel`. Returns the new
/// char selection.
pub fn shift_list_indent(text: &mut String, sel: Range<usize>, outdent: bool) -> Range<usize> {
    let a = char_to_byte(text, sel.start);
    let b = char_to_byte(text, sel.end);
    let start = text[..a].rfind('\n').map_or(0, |p| p + 1);
    let end = text[b..].find('\n').map_or(text.len(), |p| b + p);
    let region = text[start..end].to_string();
    let mut first_delta = 0i64;
    let mut total = 0i64;
    let new_region = region
        .split('\n')
        .enumerate()
        .map(|(i, l)| {
            let (out, delta) = if list_marker(l).is_none() {
                (l.to_string(), 0)
            } else if outdent {
                let cut = if l.starts_with('\t') {
                    1
                } else {
                    l.bytes().take(INDENT.len()).take_while(|c| *c == b' ').count()
                };
                (l[cut..].to_string(), -(cut as i64))
            } else {
                (format!("{INDENT}{l}"), INDENT.len() as i64)
            };
            if i == 0 {
                first_delta = delta;
            }
            total += delta;
            out
        })
        .collect::<Vec<_>>()
        .join("\n");
    let line_start_char = byte_to_char(text, start) as i64;
    text.replace_range(start..end, &new_region);
    let s = (sel.start as i64 + first_delta).max(line_start_char) as usize;
    let e = ((sel.end as i64 + total).max(s as i64)) as usize;
    s..e
}

fn char_to_byte(s: &str, c: usize) -> usize {
    s.char_indices().nth(c).map_or(s.len(), |(b, _)| b)
}

fn byte_to_char(s: &str, b: usize) -> usize {
    s[..b].chars().count()
}

/// Normalise body text to standard manuscript conventions: no tabs or leading
/// spaces (indentation is applied by the editor), single spaces between
/// words and sentences, no trailing spaces, and no blank lines between
/// paragraphs. Scene breaks should be a lone `#` line.
pub fn clean_manuscript(text: &str) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(|l| {
            let l = l.replace('\t', INDENT);
            let keep = if list_marker(&l).is_some() { indent_len(&l) } else { 0 };
            format!("{}{}", &l[..keep], l.split_whitespace().collect::<Vec<_>>().join(" "))
        })
        .filter(|l| !l.trim().is_empty())
        .collect();
    lines.join("\n")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineStyle {
    Bold,
    Italic,
    Underline,
}

impl InlineStyle {
    pub const ALL: [Self; 3] = [Self::Bold, Self::Italic, Self::Underline];

    pub fn marker(self) -> &'static str {
        match self {
            Self::Bold => "**",
            Self::Italic => "*",
            Self::Underline => "__",
        }
    }

    pub fn active(self, style: Style) -> bool {
        match self {
            Self::Bold => style.bold,
            Self::Italic => style.italic,
            Self::Underline => style.underline,
        }
    }

    fn set(self, style: &mut Style, on: bool) {
        match self {
            Self::Bold => style.bold = on,
            Self::Italic => style.italic = on,
            Self::Underline => style.underline = on,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParagraphStyle {
    #[default]
    Body,
    Heading(u8),
    List(ListKind),
    Mixed,
}

impl ParagraphStyle {
    pub fn of(line: &str) -> Self {
        let heading = heading_level(line);
        if heading > 0 {
            Self::Heading(heading)
        } else if let Some((kind, _)) = list_marker(line) {
            Self::List(kind)
        } else {
            Self::Body
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Heading(1) => "Heading 1",
            Self::Heading(2) => "Heading 2",
            Self::Heading(_) => "Heading 3",
            Self::List(ListKind::Unordered) => "Bulleted list",
            Self::List(ListKind::Ordered) => "Numbered list",
            Self::Body => "Body",
            Self::Mixed => "Mixed",
        }
    }
}

/// The word at the caret, including apostrophes inside words.
pub fn word_at_caret(text: &str, caret: usize) -> Range<usize> {
    let byte = char_to_byte(text, caret);
    let word_char = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’');
    let left = text[..byte].chars().rev().take_while(|&c| word_char(c)).count();
    let right = text[byte..].chars().take_while(|&c| word_char(c)).count();
    let range = caret.saturating_sub(left)..caret + right;
    let word = &text[char_to_byte(text, range.start)..char_to_byte(text, range.end)];
    if !word.chars().any(char::is_alphanumeric) {
        return caret..caret;
    }
    let start = word.chars().take_while(|c| !c.is_alphanumeric()).count();
    let end = word.chars().rev().take_while(|c| !c.is_alphanumeric()).count();
    let range = range.start + start..range.end - end;
    if caret < range.start || caret > range.end { caret..caret } else { range }
}

pub fn write_inline_transition(out: &mut String, from: Style, to: Style) {
    for style in InlineStyle::ALL {
        if style.active(from) != style.active(to) {
            out.push_str(style.marker());
        }
    }
}

/// Set a mixed selection to one style, or clear a style applied throughout.
/// Only affected paragraphs are rewritten. Their other styles and notes stay intact.
pub fn toggle_inline(text: &mut String, selection: Range<usize>, target: InlineStyle) -> Range<usize> {
    if selection.is_empty() {
        return selection;
    }
    let start = char_to_byte(text, selection.start);
    let end = char_to_byte(text, selection.end);
    let bounds = selected_paragraphs(text, &selection);
    let first_char = byte_to_char(text, bounds.start);
    let source = &text[bounds.clone()];
    let start = start - bounds.start;
    let end = end - bounds.start;
    let styled = spans(source);
    let mut selected = styled.iter().filter(|(r, style)| {
        !style.marker && !style.note && r.start < end && start < r.end
            && source[r.start.max(start)..r.end.min(end)].chars().any(|c| !matches!(c, '\r' | '\n'))
    }).peekable();
    if selected.peek().is_none() {
        return selection;
    }
    let on = !selected.all(|(_, style)| target.active(*style));

    let mut rewritten = String::with_capacity(source.len());
    let mut current = Style::default();
    let mut mapped_start = None;
    let mut mapped_end = 0;
    for (range, original) in styled {
        if original.marker && !original.note {
            let line_start = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
            if range.start == line_start && (original.heading > 0 || original.list) {
                let line = &source[line_start..];
                let prefix = list_marker(line).map_or(usize::from(original.heading) + 1, |(_, n)| n);
                rewritten.push_str(&line[..prefix]);
            }
            continue;
        }
        for (i, ch) in source[range.clone()].char_indices() {
            let included = (start..end).contains(&(range.start + i));
            if original.note || matches!(ch, '\n' | '\r') {
                write_inline_transition(&mut rewritten, current, Style::default());
                current = Style::default();
            } else {
                let mut style = original;
                if included {
                    target.set(&mut style, on);
                }
                write_inline_transition(&mut rewritten, current, style);
                current = style;
            }
            if included {
                mapped_start.get_or_insert(rewritten.len());
            }
            rewritten.push(ch);
            if included {
                mapped_end = rewritten.len();
            }
        }
    }
    write_inline_transition(&mut rewritten, current, Style::default());
    let mapped_start = first_char + byte_to_char(&rewritten, mapped_start.unwrap_or(mapped_end));
    let mapped_end = first_char + byte_to_char(&rewritten, mapped_end);
    text.replace_range(bounds, &rewritten);
    mapped_start..mapped_end
}

/// Wrap the char range `sel` in a note, or unwrap the note the cursor is in.
/// With nothing selected, insert an empty note with the cursor inside.
/// Returns the new char selection.
pub fn toggle_note(text: &mut String, sel: Range<usize>) -> Range<usize> {
    let (a, b) = (char_to_byte(text, sel.start), char_to_byte(text, sel.end));
    let inside = |n: &Range<usize>| {
        let closed = text[n.clone()].ends_with(NOTE_CLOSE);
        // A bare cursor must be strictly inside, so a note just typed isn't undone.
        if a == b { n.start < a && (a < n.end || !closed) } else { n.start <= a && b <= n.end }
    };
    if let Some(n) = notes(text).into_iter().find(inside) {
        let closed = text[n.clone()].ends_with(NOTE_CLOSE) && n.len() >= NOTE_OPEN.len() + NOTE_CLOSE.len();
        let inner_start = byte_to_char(text, n.start);
        let inner_len = byte_to_char(text, n.end) - inner_start - NOTE_OPEN.len() - if closed { NOTE_CLOSE.len() } else { 0 };
        if closed {
            text.replace_range(n.end - NOTE_CLOSE.len()..n.end, "");
        }
        text.replace_range(n.start..n.start + NOTE_OPEN.len(), "");
        return inner_start..inner_start + inner_len;
    }
    // A note stays on one line.
    let b = text[a..b].find('\n').map_or(b, |p| a + p);
    let end = sel.start + text[a..b].chars().count();
    text.insert_str(b, NOTE_CLOSE);
    text.insert_str(a, NOTE_OPEN);
    let open = NOTE_OPEN.chars().count();
    sel.start + open..end + open
}

/// Byte range of the paragraphs touched by a character selection.
pub fn selected_paragraphs(text: &str, selection: &Range<usize>) -> Range<usize> {
    let first = char_to_byte(text, selection.start);
    let after_last = char_to_byte(text, selection.end);
    let start = text[..first].rfind('\n').map_or(0, |i| i + 1);
    // A selected newline belongs to the preceding paragraph.
    let end = if after_last > first && text.as_bytes()[after_last - 1] == b'\n' {
        after_last - 1
    } else {
        text[after_last..].find('\n').map_or(text.len(), |i| after_last + i)
    };
    start..end
}

/// Remove heading and list prefixes from the selected paragraphs.
pub fn clear_paragraph_style(text: &mut String, selection: Range<usize>) -> Range<usize> {
    let bounds = selected_paragraphs(text, &selection);
    let first = byte_to_char(text, bounds.start);
    let replacement = text[bounds.clone()].split('\n').map(|line| {
        let heading = heading_level(line);
        let prefix = if heading > 0 { usize::from(heading) + 1 } else {
            list_marker(line).map_or(0, |(_, width)| width)
        };
        &line[prefix..]
    }).collect::<Vec<_>>().join("\n");
    let end = first + replacement.chars().count();
    text.replace_range(bounds, &replacement);
    selection.start.min(end)..end
}

/// Set the heading level (0 = plain) of every line touched by `sel`; toggles
/// off when all selected lines already have that level.
pub fn toggle_heading(text: &mut String, sel: Range<usize>, level: u8) -> Range<usize> {
    let bounds = selected_paragraphs(text, &sel);
    let start = bounds.start;
    let end = bounds.end;
    let region = &text[bounds];
    let target = if region.split('\n').all(|line| heading_level(line) == level) { 0 } else { level };

    let new_region: Vec<String> = region
        .split('\n')
        .map(|l| {
            let lv = heading_level(l);
            let body = &l[if lv > 0 { lv as usize + 1 } else { 0 }..];
            if target > 0 {
                format!("{} {}", "#".repeat(target as usize), body)
            } else {
                body.to_string()
            }
        })
        .collect();
    let new_region = new_region.join("\n");
    let new_end_char = byte_to_char(text, start) + new_region.chars().count();
    text.replace_range(start..end, &new_region);
    let s = sel.start.min(new_end_char);
    s..new_end_char.max(s)
}

/// Turn every line touched by `sel` into a list item, or remove that list
/// marker when every non-blank line already has the requested kind.
/// Numbered lists are renumbered from 1 across the touched non-blank lines.
pub fn toggle_list(text: &mut String, sel: Range<usize>, kind: ListKind) -> Range<usize> {
    let bounds = selected_paragraphs(text, &sel);
    let start = bounds.start;
    let end = bounds.end;
    let region = &text[bounds];
    let lines: Vec<&str> = region.split('\n').collect();
    let mut non_blank = lines.iter().filter(|line| !line.trim().is_empty()).peekable();
    let remove = non_blank.peek().is_some() && non_blank.all(|line| list_marker(line).is_some_and(|(k, _)| k == kind));
    let target = (!remove).then_some(kind);
    let mut counts: Vec<(usize, usize)> = Vec::new();

    let new_region = lines
        .iter()
        .map(|l| {
            let ind = indent_len(l);
            let indent = &l[..ind];
            let body = list_marker(l).map_or(&l[ind..], |(_, len)| &l[len..]);
            match target {
                Some(ListKind::Unordered) if lines.len() == 1 || !l.trim().is_empty() => {
                    format!("{indent}- {body}")
                }
                Some(ListKind::Ordered) if lines.len() == 1 || !l.trim().is_empty() => {
                    while counts.last().is_some_and(|c| c.0 > ind) {
                        counts.pop();
                    }
                    match counts.last_mut() {
                        Some(c) if c.0 == ind => c.1 += 1,
                        _ => counts.push((ind, 1)),
                    }
                    format!("{indent}{}. {body}", counts.last().unwrap().1)
                }
                Some(_) => (*l).to_string(),
                None => format!("{indent}{body}"),
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let new_end_char = byte_to_char(text, start) + new_region.chars().count();
    text.replace_range(start..end, &new_region);
    let s = sel.start.min(new_end_char);
    s..new_end_char.max(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_formatting_splits_runs_and_unifies_mixed_selections() {
        for target in InlineStyle::ALL {
            let marker = target.marker();
            let mut text = format!("{marker}one two three{marker}");
            let start = marker.len() + 4;
            let selected = toggle_inline(&mut text, start..start + 3, target);
            assert_eq!(text, format!("{marker}one {marker}two{marker} three{marker}"));
            assert_eq!(&text[selected], "two");

            let end = text.chars().count();
            let selected = toggle_inline(&mut text, 0..end, target);
            assert_eq!(text, format!("{marker}one two three{marker}"));
            toggle_inline(&mut text, selected, target);
            assert_eq!(text, "one two three");
        }
    }

    #[test]
    fn inline_formatting_preserves_other_styles_and_notes() {
        let mut text = "*Café* and [[ignore **these**]] tea".to_string();
        let end = text.chars().count();
        toggle_inline(&mut text, 0..end, InlineStyle::Bold);
        let styled = spans(&text);
        assert!(styled.iter().any(|(r, s)| &text[r.clone()] == "Café" && s.bold && s.italic));
        assert!(styled.iter().any(|(r, s)| &text[r.clone()] == "ignore **these**" && s.note));
        assert_eq!(word_at_caret("«l’été»", 3), 1..6);
        assert_eq!(word_at_caret("one   two", 4), 4..4);

        let mut unclosed_note = "A line [[an unfinished note".to_string();
        let end = unclosed_note.chars().count();
        toggle_inline(&mut unclosed_note, 0..end, InlineStyle::Bold);
        assert_eq!(unclosed_note, "**A line **[[an unfinished note");
    }

    #[test]
    fn paragraph_formatting_skips_the_unselected_next_line() {
        let mut text = "Café\nNext".to_string();
        let selected = "Café\n".chars().count();
        toggle_heading(&mut text, 0..selected, 2);
        assert_eq!(text, "## Café\nNext");

        let mut text = "Café\nNext".to_string();
        toggle_list(&mut text, 0..selected, ListKind::Unordered);
        assert_eq!(text, "- Café\nNext");
    }

    #[test]
    fn paragraph_formatting_applies_to_mixed_selections() {
        let mut text = "## First\nSecond".to_string();
        let end = text.chars().count();
        let selection = toggle_heading(&mut text, 0..end, 2);
        assert_eq!(text, "## First\n## Second");
        toggle_heading(&mut text, selection, 3);
        assert_eq!(text, "### First\n### Second");

        let mut text = "- First\nSecond\n1. Third".to_string();
        let end = text.chars().count();
        let selection = toggle_list(&mut text, 0..end, ListKind::Unordered);
        assert_eq!(text, "- First\n- Second\n- Third");
        let selection = toggle_list(&mut text, selection, ListKind::Ordered);
        assert_eq!(text, "1. First\n2. Second\n3. Third");
        toggle_list(&mut text, selection, ListKind::Ordered);
        assert_eq!(text, "First\nSecond\nThird");
    }

    #[test]
    fn parses_inline_styles() {
        let sp = spans("a **b** *c*");
        let bold: Vec<_> = sp.iter().filter(|(_, s)| s.bold && !s.marker).collect();
        assert_eq!(bold.len(), 1);
        assert_eq!(bold[0].0, 4..5);
        assert!(sp.iter().any(|(r, s)| s.italic && !s.marker && r == &(9..10)));
    }

    #[test]
    fn spans_cover_everything() {
        let t = "# H\nsome **x** and\n*y*";
        let sp = spans(t);
        assert_eq!(sp.first().unwrap().0.start, 0);
        assert_eq!(sp.last().unwrap().0.end, t.len());
        for w in sp.windows(2) {
            assert_eq!(w[0].0.end, w[1].0.start);
        }
    }

    #[test]
    fn toggle_wraps_and_unwraps() {
        let mut t = String::from("hello world");
        let sel = toggle_inline(&mut t, 0..5, InlineStyle::Bold);
        assert_eq!(t, "**hello** world");
        assert_eq!(sel, 2..7);
        let sel = toggle_inline(&mut t, sel, InlineStyle::Bold);
        assert_eq!(t, "hello world");
        assert_eq!(sel, 0..5);
    }

    #[test]
    fn cleans_manuscript_spacing() {
        let t = "\tIndented  line.  Two spaces. \n\n\n    Next paragraph\t\n#\n\nAfter break.\n";
        assert_eq!(
            clean_manuscript(t),
            "Indented line. Two spaces.\nNext paragraph\n#\nAfter break."
        );
        assert_eq!(clean_manuscript(""), "");
    }

    #[test]
    fn heading_toggle() {
        let mut t = String::from("Title\nbody");
        toggle_heading(&mut t, 0..0, 1);
        assert_eq!(t, "# Title\nbody");
        toggle_heading(&mut t, 0..0, 2);
        assert_eq!(t, "## Title\nbody");
        toggle_heading(&mut t, 0..0, 2);
        assert_eq!(t, "Title\nbody");
    }

    #[test]
    fn list_toggle_and_conversion() {
        let mut t = String::from("one\ntwo\nthree");
        let selection = toggle_list(&mut t, 0..7, ListKind::Unordered);
        assert_eq!(t, "- one\n- two\nthree");
        let selection = toggle_list(&mut t, selection, ListKind::Ordered);
        assert_eq!(t, "1. one\n2. two\nthree");
        toggle_list(&mut t, selection, ListKind::Ordered);
        assert_eq!(t, "one\ntwo\nthree");
    }

    #[test]
    fn list_indent_and_outdent() {
        let mut t = String::from("- a\n- b");
        let sel = shift_list_indent(&mut t, 5..5, false);
        assert_eq!(t, "- a\n    - b");
        assert_eq!(sel, 9..9);
        assert!(is_list_line(&t, 9));
        shift_list_indent(&mut t, 9..9, true);
        assert_eq!(t, "- a\n- b");
        assert_eq!(clean_manuscript("- a\n\t- b\ntext  x"), "- a\n    - b\ntext x");
    }

    #[test]
    fn list_markers_are_styled() {
        let sp = spans("- bullet\n12. number");
        assert!(sp.iter().any(|(r, s)| s.list && s.marker && r == &(0..2)));
        assert!(sp.iter().any(|(r, s)| s.list && s.marker && r == &(9..13)));
    }

    #[test]
    fn notes_are_found_and_styled() {
        let t = "He **left** [[check *date*]] early.\nOpen [[unclosed";
        let n = notes(t);
        assert_eq!(n.len(), 2);
        assert_eq!(&t[n[0].clone()], "[[check *date*]]");
        assert_eq!(&t[n[1].clone()], "[[unclosed");
        assert_eq!(note_text(t, n[0].clone()), "check *date*");
        let sp = spans(t);
        // Inside the note, `*` is text, not italics.
        assert!(sp.iter().any(|(r, s)| s.note && !s.marker && !s.italic && &t[r.clone()] == "check *date*"));
        assert!(sp.iter().any(|(r, s)| s.note && s.marker && &t[r.clone()] == "]]"));
        assert!(sp.iter().any(|(r, s)| s.note && !s.marker && &t[r.clone()] == "unclosed"));
        assert!(sp.iter().any(|(r, s)| s.bold && &t[r.clone()] == "left"));
    }

    #[test]
    fn stripping_notes_leaves_clean_text() {
        assert_eq!(strip_notes("He said [[fix]] hello."), "He said hello.");
        assert_eq!(strip_notes("[[fix]] He said."), "He said.");
        assert_eq!(strip_notes("He said hello [[fix]]."), "He said hello.");
        assert_eq!(strip_notes("One.\n[[a whole line]]\nTwo."), "One.\nTwo.");
        assert_eq!(strip_notes("## [[title idea]]\nText"), "Text");
        assert_eq!(strip_notes("Plain text."), "Plain text.");
        assert_eq!(strip_notes("Keep\n#\n[[x]]"), "Keep\n#\n");
    }

    #[test]
    fn toggling_a_note() {
        let mut t = String::from("He left early.");
        let sel = toggle_note(&mut t, 3..7);
        assert_eq!(t, "He [[left]] early.");
        assert_eq!(sel, 5..9);
        let sel = toggle_note(&mut t, 6..6);
        assert_eq!(t, "He left early.");
        assert_eq!(sel, 3..7);
        let sel = toggle_note(&mut t, 14..14);
        assert_eq!(t, "He left early.[[]]");
        assert_eq!(sel, 16..16);
        // Right after a finished note, a new one starts instead.
        let mut t = String::from("A [[b]]");
        toggle_note(&mut t, 7..7);
        assert_eq!(t, "A [[b]][[]]");
    }
}
