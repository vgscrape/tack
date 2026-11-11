//! A note is plain text with a little markup, styled live as you type:
//!   `[ ] ` and `[x] ` at the start of a line are checklist items (drawn as boxes you can click),
//!   `• ` is a bullet, and `**bold**`, `*italic*`, `~~strike~~`, `__underline__` style text in a line.
//! Plain text keeps notes readable anywhere they're pasted. Cursor positions here are char
//! indices, the unit egui's text cursor uses.
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Stroke};

use crate::styles::{Bold, Look, with_alpha};

pub const OPEN: &str = "[ ] ";
pub const DONE: &str = "[x] ";
pub const BULLET: &str = "• ";
/// Both checklist prefixes are this many chars; the text editor hides them behind a drawn box.
pub const CHECK_CHARS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Check(bool),
    Bullet,
    Plain,
}

impl Kind {
    pub fn prefix_chars(self) -> usize {
        match self {
            Kind::Check(_) => CHECK_CHARS,
            Kind::Bullet => 2,
            Kind::Plain => 0,
        }
    }
}

pub fn kind_of(line: &str) -> Kind {
    if line.starts_with(OPEN) {
        Kind::Check(false)
    } else if line.starts_with(DONE) || line.starts_with("[X] ") {
        Kind::Check(true)
    } else if line.starts_with(BULLET) {
        Kind::Bullet
    } else {
        Kind::Plain
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// Char index of the line's first char.
    pub start: usize,
    /// Length in chars, without the newline.
    pub len: usize,
    pub kind: Kind,
}

pub fn lines(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut start = 0;
    for l in text.split('\n') {
        let len = l.chars().count();
        out.push(Line { start, len, kind: kind_of(l) });
        start += len + 1;
    }
    out
}

pub fn line_at(text: &str, cursor: usize) -> Line {
    let all = lines(text);
    *all.iter().rev().find(|l| l.start <= cursor).unwrap_or(&all[0])
}

fn byte_at(text: &str, ci: usize) -> usize {
    text.char_indices().nth(ci).map_or(text.len(), |(b, _)| b)
}

fn splice(text: &str, from: usize, to: usize, with: &str) -> String {
    let (a, b) = (byte_at(text, from), byte_at(text, to));
    format!("{}{with}{}", &text[..a], &text[b..])
}

// ---- inline markup ----

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Flags {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    /// The `**`, `*`, `~~`, `__` themselves, shown faint.
    pub marker: bool,
    pub url: bool,
}

const MARKERS: [&str; 4] = ["**", "~~", "__", "*"];

fn with_marker(f: Flags, m: &str) -> Flags {
    match m {
        "**" => Flags { bold: true, ..f },
        "~~" => Flags { strike: true, ..f },
        "__" => Flags { underline: true, ..f },
        _ => Flags { italic: true, ..f },
    }
}

/// A marker at `i` opens a span if text follows it directly; a lone `*` mustn't be half of `**`.
fn opens(s: &str, i: usize, m: &str) -> bool {
    let after = &s[i + m.len()..];
    match after.chars().next() {
        None => false,
        Some(c) if c.is_whitespace() => false,
        Some('*') if m == "*" => false,
        _ => true,
    }
}

fn find_close(s: &str, from: usize, m: &str) -> Option<usize> {
    let mut i = from;
    while let Some(off) = s[i..].find(m) {
        let at = i + off;
        let before = s[..at].chars().next_back();
        let doubled = m == "*" && (s[at + 1..].starts_with('*') || before == Some('*'));
        if at > from && before.is_some_and(|c| !c.is_whitespace()) && !doubled {
            return Some(at);
        }
        i = at + m.len();
    }
    None
}

fn inline_into(s: &str, offset: usize, base: Flags, out: &mut Vec<(usize, usize, Flags)>) {
    let mut i = 0;
    let mut plain = 0;
    'scan: while i < s.len() {
        for m in MARKERS {
            if s[i..].starts_with(m) && opens(s, i, m) {
                if let Some(close) = find_close(s, i + m.len(), m) {
                    if plain < i {
                        out.push((offset + plain, offset + i, base));
                    }
                    let marked = with_marker(base, m);
                    out.push((offset + i, offset + i + m.len(), Flags { marker: true, ..base }));
                    inline_into(&s[i + m.len()..close], offset + i + m.len(), marked, out);
                    out.push((offset + close, offset + close + m.len(), Flags { marker: true, ..base }));
                    i = close + m.len();
                    plain = i;
                    continue 'scan;
                }
            }
        }
        i += s[i..].chars().next().map_or(1, char::len_utf8);
    }
    if plain < s.len() {
        out.push((offset + plain, offset + s.len(), base));
    }
}

/// Byte ranges of web links in a line, trailing punctuation left out.
pub fn url_ranges(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = s[i..].find("http") {
        let at = i + off;
        let rest = &s[at..];
        if !(rest.starts_with("https://") || rest.starts_with("http://")) {
            i = at + 4;
            continue;
        }
        let end = rest.find(char::is_whitespace).map_or(s.len(), |e| at + e);
        let url = s[at..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'', '"']);
        out.push((at, at + url.len()));
        i = end.max(at + 1);
    }
    out
}

/// Spans covering a line's content (after its prefix), as byte ranges into `s`.
pub fn spans(s: &str) -> Vec<(usize, usize, Flags)> {
    let mut out = Vec::new();
    let mut from = 0;
    for (a, b) in url_ranges(s) {
        inline_into(&s[from..a], from, Flags::default(), &mut out);
        out.push((a, b, Flags { url: true, ..Flags::default() }));
        from = b;
    }
    inline_into(&s[from..], from, Flags::default(), &mut out);
    out
}

// ---- layout for the editor ----

fn coords(weight: Option<f32>, width: Option<f32>) -> egui::epaint::text::VariationCoords {
    let mut v: Vec<(&[u8; 4], f32)> = Vec::new();
    if let Some(w) = weight {
        v.push((b"wght", w));
    }
    if let Some(w) = width {
        v.push((b"wdth", w));
    }
    egui::epaint::text::VariationCoords::new(v)
}

pub fn base_format(look: &Look, scale: f32) -> TextFormat {
    TextFormat {
        font_id: FontId::new(look.size * scale, FontFamily::Name(look.face.into())),
        color: look.ink,
        line_height: Some(look.line * scale),
        extra_letter_spacing: look.tracking,
        coords: coords(look.weight, look.width),
        ..TextFormat::default()
    }
}

fn styled(base: &TextFormat, look: &Look, scale: f32, f: Flags, done: bool) -> TextFormat {
    let mut t = base.clone();
    let line = Stroke::new((scale).max(1.0), look.ink);
    if f.bold {
        match look.bold {
            Bold::Weight(w) => t.coords = coords(Some(w), look.width),
            Bold::Face(face) => t.font_id.family = FontFamily::Name(face.into()),
            Bold::Marker(c) => t.background = c,
            Bold::Ink(c) => t.color = c,
        }
    }
    t.italics = f.italic;
    if f.strike || done {
        t.strikethrough = line;
    }
    if f.underline {
        t.underline = line;
    }
    if f.url {
        t.underline = Stroke::new(1.0, with_alpha(look.ink, 0.6));
    }
    if f.marker {
        t.color = with_alpha(look.ink, 0.32);
        t.background = Color32::TRANSPARENT;
    } else if done {
        t.color = with_alpha(look.ink, 0.5);
    }
    t
}

/// The editor's galley: checklist prefixes are laid out invisible (a box is drawn over them),
/// and every row the same height so ruled paper lines up with the text. Markers show faint on
/// line `reveal` (the caret's, while editing) and fold to nothing everywhere else.
pub fn layout_job(text: &str, look: &Look, scale: f32, wrap_width: f32, reveal: Option<usize>) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let base = base_format(look, scale);
    let hidden = TextFormat { color: Color32::TRANSPARENT, ..base.clone() };
    // A 1pt invisible glyph: the characters stay in the text, so the caret and every char index
    // still line up, but they take no room on the line.
    let folded = TextFormat { font_id: FontId::new(1.0, base.font_id.family.clone()), color: Color32::TRANSPARENT, extra_letter_spacing: 0.0, ..base.clone() };
    let mut first = true;
    for (row, l) in text.split('\n').enumerate() {
        if !first {
            job.append("\n", 0.0, base.clone());
        }
        first = false;
        let kind = kind_of(l);
        let prefix = byte_at(l, kind.prefix_chars());
        match kind {
            Kind::Check(_) => job.append(&l[..prefix], 0.0, hidden.clone()),
            Kind::Bullet => job.append(&l[..prefix], 0.0, TextFormat { color: look.chrome, ..base.clone() }),
            Kind::Plain => {}
        }
        let content = &l[prefix..];
        let done = kind == Kind::Check(true);
        for (a, b, f) in spans(content) {
            let format = if f.marker && reveal != Some(row) { folded.clone() } else { styled(&base, look, scale, f, done) };
            job.append(&content[a..b], 0.0, format);
        }
    }
    job
}

// ---- editing ----

/// Enter on a checklist or bullet line continues the list; on an empty item it ends the list.
pub fn on_enter(text: &str, cursor: usize) -> Option<(String, usize)> {
    let line = line_at(text, cursor);
    let prefix = match line.kind {
        Kind::Check(_) => OPEN,
        Kind::Bullet => BULLET,
        Kind::Plain => return None,
    };
    let n = line.kind.prefix_chars();
    if line.len == n {
        return Some((splice(text, line.start, line.start + n, ""), line.start));
    }
    if cursor < line.start + n {
        return None;
    }
    let insert = format!("\n{prefix}");
    Some((splice(text, cursor, cursor, &insert), cursor + insert.chars().count()))
}

/// Backspace right after a checklist or bullet prefix takes the prefix away, not one char of it.
pub fn on_backspace(text: &str, cursor: usize) -> Option<(String, usize)> {
    let line = line_at(text, cursor);
    let n = line.kind.prefix_chars();
    (n > 0 && cursor == line.start + n).then(|| (splice(text, line.start, cursor, ""), line.start))
}

/// Typing `[] ` or `[x] ` at the start of a line makes a checklist item, `- ` or `* ` a bullet.
pub fn after_typing(text: &str, cursor: usize) -> Option<(String, usize)> {
    let line = line_at(text, cursor);
    let start = byte_at(text, line.start);
    let head = &text[start..];
    let typed = cursor - line.start;
    if typed == 3 && head.starts_with("[] ") {
        return Some((splice(text, line.start, line.start + 3, OPEN), cursor + 1));
    }
    if typed == 2 && (head.starts_with("- ") || head.starts_with("* ")) {
        return Some((splice(text, line.start, line.start + 2, BULLET), cursor));
    }
    None
}

pub fn toggle_check(text: &str, line_start: usize) -> String {
    let line = line_at(text, line_start);
    match line.kind {
        Kind::Check(done) => splice(text, line.start, line.start + CHECK_CHARS, if done { OPEN } else { DONE }),
        _ => text.to_owned(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Check,
    Bullet,
}

/// Turns the selected lines into checklist items or bullets, or back to plain lines when they
/// all already are. Returns the new text and where the selection ends up.
pub fn toggle_lines(text: &str, sel: (usize, usize), mark: Mark) -> (String, (usize, usize)) {
    let (lo, hi) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let all = lines(text);
    let touched = |l: &Line| l.start <= hi && l.start + l.len >= lo;
    let is_mark = |k: Kind| matches!((k, mark), (Kind::Check(_), Mark::Check) | (Kind::Bullet, Mark::Bullet));
    let remove = all.iter().filter(|l| touched(l)).all(|l| is_mark(l.kind));
    let mut out = String::with_capacity(text.len() + 16);
    // (old start, old prefix, new start, new prefix) per line, to carry the selection across.
    let mut map = Vec::with_capacity(all.len());
    let mut new_start = 0;
    for (i, (l, raw)) in all.iter().zip(text.split('\n')).enumerate() {
        if i > 0 {
            out.push('\n');
            new_start += 1;
        }
        let old_prefix = l.kind.prefix_chars();
        let rest = &raw[byte_at(raw, old_prefix)..];
        // new_prefix is the length of whatever prefix the line ends up with, kept or added.
        let (keep, prefix, new_prefix) = if !touched(l) || (!remove && is_mark(l.kind)) {
            (raw, "", old_prefix)
        } else if remove {
            (rest, "", 0)
        } else {
            let p = if mark == Mark::Check { OPEN } else { BULLET };
            (rest, p, p.chars().count())
        };
        out.push_str(prefix);
        out.push_str(keep);
        map.push((l.start, old_prefix, new_start, new_prefix));
        new_start += prefix.chars().count() + keep.chars().count();
    }
    let carry = |pos: usize| {
        let &(os, op, ns, np) = map.iter().rev().find(|m| m.0 <= pos).unwrap_or(&map[0]);
        let off = pos - os;
        if off < op { ns + np } else { ns + np + off - op }
    };
    (out, (carry(sel.0), carry(sel.1)))
}

/// Wraps the selection in a marker, or unwraps it when it's already wrapped. With nothing
/// selected, puts a pair of markers at the caret with the caret between them.
pub fn wrap(text: &str, sel: (usize, usize), marker: &str) -> (String, (usize, usize)) {
    let (lo, hi) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let m = marker.chars().count();
    let chars: Vec<char> = text.chars().collect();
    let has = |at: usize| at + m <= chars.len() && chars[at..at + m].iter().copied().eq(marker.chars());
    if lo == hi {
        let t = splice(text, lo, lo, &format!("{marker}{marker}"));
        return (t, (lo + m, lo + m));
    }
    if lo >= m && has(lo - m) && has(hi) {
        let t = splice(&splice(text, hi, hi + m, ""), lo - m, lo, "");
        return (t, (lo - m, hi - m));
    }
    let t = splice(&splice(text, hi, hi, marker), lo, lo, marker);
    (t, (lo + m, hi + m))
}

// ---- reading notes out ----

fn line_out(l: &str, markdown: bool) -> String {
    let kind = kind_of(l);
    let content = &l[byte_at(l, kind.prefix_chars())..];
    let mut out = String::from(match (kind, markdown) {
        (Kind::Check(false), true) => "- [ ] ",
        (Kind::Check(true), true) => "- [x] ",
        (Kind::Bullet, true) => "- ",
        (Kind::Check(false), false) => "☐ ",
        (Kind::Check(true), false) => "☑ ",
        (Kind::Bullet, false) => BULLET,
        (Kind::Plain, _) => "",
    });
    let mut underline_open = false;
    for (a, b, f) in spans(content) {
        let piece = &content[a..b];
        if f.marker {
            if markdown {
                // Markdown has no underline; __x__ would come out bold.
                if piece == "__" {
                    out.push_str(if underline_open { "</u>" } else { "<u>" });
                    underline_open = !underline_open;
                } else {
                    out.push_str(piece);
                }
            }
        } else {
            out.push_str(piece);
        }
    }
    out
}

pub fn to_markdown(text: &str) -> String {
    text.split('\n').map(|l| line_out(l, true)).collect::<Vec<_>>().join("\n")
}

pub fn to_plain(text: &str) -> String {
    text.split('\n').map(|l| line_out(l, false)).collect::<Vec<_>>().join("\n")
}

/// The first line with words in it, without its markup: the note's name in lists and when rolled up.
pub fn title(text: &str) -> String {
    let line = text
        .split('\n')
        .map(|l| line_out(l, false))
        .map(|l| l.trim_start_matches(['☐', '☑', '•']).trim().to_owned())
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    match line.char_indices().nth(60) {
        Some((b, _)) => format!("{}…", &line[..b]),
        None => line,
    }
}

/// (done, total) checklist items.
pub fn counts(text: &str) -> (usize, usize) {
    lines(text).iter().fold((0, 0), |(d, t), l| match l.kind {
        Kind::Check(done) => (d + usize::from(done), t + 1),
        _ => (d, t),
    })
}

/// The web link under a char position, if any.
pub fn url_at(text: &str, cursor: usize) -> Option<String> {
    let line = line_at(text, cursor);
    let raw = text.split('\n').nth(lines(text).iter().position(|l| *l == line)?)?;
    let at = byte_at(raw, cursor - line.start);
    url_ranges(raw).into_iter().find(|&(a, b)| at >= a && at < b).map(|(a, b)| raw[a..b].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flagged(s: &str) -> Vec<(&str, Flags)> {
        spans(s).into_iter().map(|(a, b, f)| (&s[a..b], f)).collect()
    }

    #[test]
    fn line_kinds() {
        let k: Vec<Kind> = lines("[ ] a\n[x] b\n• c\nd\n[]e").iter().map(|l| l.kind).collect();
        assert_eq!(k, [Kind::Check(false), Kind::Check(true), Kind::Bullet, Kind::Plain, Kind::Plain]);
    }

    #[test]
    fn inline_markup_nests_and_leaves_lone_markers_alone() {
        let f = flagged("a **b *c* d** 2 * 3 * 4");
        let bold_italic = f.iter().find(|(t, _)| *t == "c").unwrap().1;
        assert!(bold_italic.bold && bold_italic.italic);
        assert!(f.iter().any(|(t, fl)| *t == "**" && fl.marker));
        assert!(f.iter().filter(|(_, fl)| fl.italic && !fl.marker).count() == 1);
        assert!(flagged("2 * 3 * 4").iter().all(|(_, fl)| !fl.italic && !fl.marker));
        let u = flagged("__u__ and ~~s~~");
        assert!(u.iter().any(|(t, f)| *t == "u" && f.underline));
        assert!(u.iter().any(|(t, f)| *t == "s" && f.strike));
    }

    #[test]
    fn urls_skip_markup_and_trailing_punctuation() {
        let s = "see https://example.com/a_b_c_d. ok";
        let f = flagged(s);
        assert!(f.iter().any(|(t, fl)| *t == "https://example.com/a_b_c_d" && fl.url));
        assert!(f.iter().all(|(_, fl)| !fl.underline));
        assert_eq!(url_at(s, 6).as_deref(), Some("https://example.com/a_b_c_d"));
        assert_eq!(url_at(s, 1), None);
    }

    #[test]
    fn spans_cover_the_whole_line() {
        for s in ["", "plain", "**a** *b* ~~c~~ __d__ http://x.y", "**unclosed", "a*b*c"] {
            let joined: String = spans(s).iter().map(|&(a, b, _)| &s[a..b]).collect();
            assert_eq!(joined, s);
        }
    }

    #[test]
    fn enter_continues_and_ends_lists() {
        assert_eq!(on_enter("[x] milk", 8), Some(("[x] milk\n[ ] ".into(), 13)));
        assert_eq!(on_enter("• one", 5), Some(("• one\n• ".into(), 8)));
        assert_eq!(on_enter("a\n[ ] ", 6), Some(("a\n".into(), 2)));
        assert_eq!(on_enter("plain", 5), None);
    }

    #[test]
    fn backspace_after_a_prefix_removes_it() {
        assert_eq!(on_backspace("x\n[ ] eggs", 6), Some(("x\neggs".into(), 2)));
        assert_eq!(on_backspace("[ ] eggs", 5), None);
        assert_eq!(on_backspace("• a", 2), Some(("a".into(), 0)));
    }

    #[test]
    fn typing_shortcuts_make_lists() {
        assert_eq!(after_typing("[] ", 3), Some(("[ ] ".into(), 4)));
        assert_eq!(after_typing("a\n- ", 4), Some(("a\n• ".into(), 4)));
        assert_eq!(after_typing("a - ", 4), None);
    }

    #[test]
    fn check_toggles() {
        assert_eq!(toggle_check("a\n[ ] b", 2), "a\n[x] b");
        assert_eq!(toggle_check("[x] b", 0), "[ ] b");
    }

    #[test]
    fn toggling_lines_adds_converts_and_removes() {
        let (t, sel) = toggle_lines("one\ntwo\nthree", (1, 5), Mark::Check);
        assert_eq!(t, "[ ] one\n[ ] two\nthree");
        assert_eq!(sel, (5, 13));
        let (t, _) = toggle_lines(&t, (5, 13), Mark::Check);
        assert_eq!(t, "one\ntwo\nthree");
        let (t, sel) = toggle_lines("• a", (3, 3), Mark::Check);
        assert_eq!((t.as_str(), sel), ("[ ] a", (5, 5)));
    }

    #[test]
    fn wrap_and_unwrap() {
        assert_eq!(wrap("make bold", (5, 9), "**"), ("make **bold**".into(), (7, 11)));
        assert_eq!(wrap("make **bold**", (7, 11), "**"), ("make bold".into(), (5, 9)));
        assert_eq!(wrap("ab", (1, 1), "~~"), ("a~~~~b".into(), (3, 3)));
    }

    #[test]
    fn exports() {
        let t = "**Shop**\n[ ] milk\n[x] __eggs__\n• *soon*";
        assert_eq!(to_markdown(t), "**Shop**\n- [ ] milk\n- [x] <u>eggs</u>\n- *soon*");
        assert_eq!(to_plain(t), "Shop\n☐ milk\n☑ eggs\n• soon");
        assert_eq!(title("\n  \n[ ] **buy** milk"), "buy milk");
        assert_eq!(counts(t), (1, 2));
    }

    #[test]
    fn multibyte_text_is_safe() {
        let t = "• café ☕\n[ ] naïve";
        assert_eq!(on_enter(t, 8), Some(("• café ☕\n• \n[ ] naïve".into(), 11)));
        let _ = layout_job(t, &crate::styles::Style::Index.look(None), 1.0, 200.0, Some(1));
    }
}
