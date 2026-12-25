//! Lines of the document being built: text, links, pictures and marks in
//! order.

use std::collections::HashSet;

use retex_flow::{Block, Field, Group, Heading, Inline, Para, TextId};

/// The style of text without one (spaces between the styles' text).
pub const PLAIN: TextId = 0;

/// `text` without the characters that XML does not allow.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|&c| !matches!(c, '\0'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'))
        .collect()
}

/// Adds text `text` of style `style` to `line`.
pub fn push_text(line: &mut Vec<Inline>, text: &str, style: TextId) {
    let text = clean(text);
    if !text.is_empty() {
        push(line, Inline::Text(text, style));
    }
}

/// Adds `i` to `line`: a space without a style to one before it, what
/// shows a formula to the formula, if it has begun, with the tabs and
/// line breaks between.
pub fn push(line: &mut Vec<Inline>, mut i: Inline) {
    match &mut i {
        Inline::Text(t, PLAIN) => {
            if let Some(Inline::Text(before, PLAIN)) = line.last_mut() {
                before.push_str(t);
                return;
            }
        }
        Inline::Formula(f) => {
            let at = line
                .iter()
                .rposition(|i| !matches!(i, Inline::Tab | Inline::Break));
            if let Some(at) = at
                && matches!(&line[at], Inline::Formula(g) if g.number == f.number)
            {
                let between = line.split_off(at + 1);
                if let Some(Inline::Formula(g)) = line.last_mut() {
                    g.shown.extend(between);
                    g.shown.append(&mut f.shown);
                }
                return;
            }
        }
        _ => {}
    }
    line.push(i);
}

/// Adds `more` to `line`.
pub fn append(line: &mut Vec<Inline>, more: Vec<Inline>) {
    for i in more {
        push(line, i);
    }
}

/// `line` with `first` before it.
pub fn prepend(line: &mut Vec<Inline>, mut first: Vec<Inline>) {
    if !first.is_empty() {
        append(&mut first, std::mem::take(line));
        *line = first;
    }
}

/// Whether `line` is pictures only, with tabs and spaces between.
pub fn pictures_only(line: &[Inline]) -> bool {
    let mut any = false;
    line.iter().all(|i| match i {
        Inline::Picture(_) => {
            any = true;
            true
        }
        Inline::Formula(f) => {
            let only = pictures_only(&f.shown);
            any |= only;
            only
        }
        Inline::Tab => true,
        Inline::Text(t, PLAIN) => t.trim().is_empty(),
        _ => false,
    }) && any
}

/// Takes label `label` off the start of the text of `line`, and the
/// punctuation and spaces after it (`1. `, `1) `).
pub fn strip_label(line: &mut Vec<Inline>, label: &str) {
    /// Whether the search is over (text or a picture was met).
    fn strip(line: &mut Vec<Inline>, label: &str) -> bool {
        for k in 0..line.len() {
            let over = match &mut line[k] {
                Inline::Text(t, _) => {
                    if let Some(after) = t.strip_prefix(label) {
                        *t = after
                            .trim_start_matches(['.', ')'])
                            .trim_start_matches(char::is_whitespace)
                            .to_owned();
                        if t.is_empty() {
                            line.remove(k);
                        }
                    }
                    true
                }
                Inline::Link(_, l) | Inline::Field(_, l) => strip(l, label),
                Inline::Formula(f) => strip(&mut f.shown, label),
                Inline::Picture(_) | Inline::Note(_) => true,
                Inline::Anchor(_) | Inline::Page(_) | Inline::Break | Inline::Tab => false,
            };
            if over {
                return true;
            }
        }
        false
    }
    strip(line, label);
}

/// Adds `n` spaces before the text of `line`, in the style of its first
/// text.
pub fn indent(line: &mut Vec<Inline>, n: usize) {
    let spaces = " ".repeat(n);
    match line.first_mut() {
        Some(Inline::Text(t, _)) => t.insert_str(0, &spaces),
        _ => prepend(line, vec![Inline::Text(spaces, PLAIN)]),
    }
}

/// Calls `f` for each line of `blocks` in reading order, those of the
/// notes after the lines that hold their marks.
pub fn each_line(blocks: &mut [Block], f: &mut dyn FnMut(&mut Vec<Inline>)) {
    fn notes(line: &mut [Inline], f: &mut dyn FnMut(&mut Vec<Inline>)) {
        for i in line {
            match i {
                Inline::Note(n) => each_line(&mut n.blocks, f),
                Inline::Link(_, l) | Inline::Field(_, l) => notes(l, f),
                Inline::Formula(m) => notes(&mut m.shown, f),
                _ => {}
            }
        }
    }
    for b in blocks {
        match b {
            Block::Para(Para { content, .. }) => {
                f(content);
                notes(content, f);
            }
            Block::Heading(Heading { label, content, .. }) => {
                if let Some(l) = label {
                    f(&mut l.content);
                    notes(&mut l.content, f);
                }
                f(content);
                notes(content, f);
            }
            Block::List(l) => l.items.iter_mut().for_each(|i| each_line(&mut i.blocks, f)),
            Block::Table(t) => t
                .rows
                .iter_mut()
                .flat_map(|r| &mut r.cells)
                .for_each(|c| each_line(&mut c.blocks, f)),
            Block::Group(Group { blocks, .. }) => each_line(blocks, f),
        }
    }
}

/// Marks the footnotes of `blocks` whose marks are the numbers that
/// counting them gives (others have a symbol, or a number that restarts).
pub fn count_notes(blocks: &mut [Block]) {
    let mut count = 0;
    each_line(blocks, &mut |line| {
        mark_notes(line, &mut count);
    });
}

fn mark_notes(line: &mut [Inline], count: &mut usize) {
    for i in line {
        match i {
            Inline::Note(n) => {
                n.automatic = n.label.trim() == (*count + 1).to_string();
                *count += usize::from(n.automatic);
            }
            Inline::Link(_, l) | Inline::Field(_, l) => mark_notes(l, count),
            _ => {}
        }
    }
}

/// `blocks` with each anchor once, at its first place (hyperref may set
/// an anchor twice, and a name that is not unique is not a valid target),
/// and those of `optional` (hyperref's anchors: a list item, a page and
/// an equation have one each) only where a link goes.
pub fn unique_anchors(blocks: &mut [Block], optional: &HashSet<String>) {
    fn targets(line: &[Inline], out: &mut HashSet<String>) {
        for i in line {
            match i {
                Inline::Link(to, l) => {
                    if let Some(name) = to.anchor() {
                        out.insert(name.to_owned());
                    }
                    targets(l, out);
                }
                Inline::Field(_, l) => targets(l, out),
                Inline::Formula(f) => targets(&f.shown, out),
                _ => {}
            }
        }
    }
    let mut linked = HashSet::new();
    each_line(blocks, &mut |l| targets(l, &mut linked));
    let mut seen = HashSet::new();
    each_line(blocks, &mut |l| {
        l.retain(|i| match i {
            Inline::Anchor(name) => {
                (!optional.contains(name) || linked.contains(name)) && seen.insert(name.clone())
            }
            _ => true,
        });
    });
}

/// The sequence that numbers the caption `line`, if one.
pub fn sequence_of(line: &[Inline]) -> Option<&str> {
    line.iter().find_map(|i| match i {
        Inline::Field(Field::Sequence { name, .. }, _) => Some(name.as_str()),
        Inline::Link(_, l) => sequence_of(l),
        _ => None,
    })
}
