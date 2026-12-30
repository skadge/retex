//! Lines of the document being built: text, links, pictures and marks in
//! order.

use std::collections::{HashMap, HashSet};

use retex_flow::{
    Block, Field, Inline, Note, Referred, Role, Target, TextId, TextStyle, each_line, fixed_pitch,
};

use crate::collect::Run;
use crate::para::link_pieces;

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

/// Adds `i` to `line`: text to text of the same style before it, what
/// shows a formula to the formula, if it has begun, with the tabs and
/// line breaks between.
pub fn push(line: &mut Vec<Inline>, mut i: Inline) {
    match &mut i {
        // Runs of one style are one text (also for the scripts whose
        // letters join: what draws it shapes a text at a time).
        Inline::Text(t, s) if matches!(line.last(), Some(Inline::Text(_, z)) if z == s) => {
            if let Some(Inline::Text(before, _)) = line.last_mut() {
                before.push_str(t);
            }
            return;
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

/// Makes the last link of `line` one with the link before it, if both go to
/// the same place and only a space is between them (a link broken at the
/// end of a line has a rectangle on each).
pub fn join_links(line: &mut Vec<Inline>) {
    let link = |i: &Inline| matches!(i, Inline::Link(..));
    let Some(last) = line.iter().rposition(link) else {
        return;
    };
    let Some(first) = line[..last].iter().rposition(link) else {
        return;
    };
    let space = |i: &Inline| matches!(i, Inline::Text(t, _) if t.trim().is_empty());
    let same = match (&line[first], &line[last]) {
        (Inline::Link(a, _), Inline::Link(b, _)) => a == b,
        _ => false,
    };
    if !same || !line[first + 1..last].iter().all(space) {
        return;
    }
    let mut more: Vec<Inline> = line.drain(first + 1..=last).collect();
    if let Some(Inline::Link(_, inner)) = more.pop() {
        more.extend(inner);
    }
    if let Inline::Link(_, inner) = &mut line[first] {
        append(inner, more);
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

/// Puts the spaces at the ends of the emphasised texts of `line` (italics,
/// bold, small capitals, typewriter...) in the text around them; `styles`: those of the
/// texts. Between two texts emphasised alike, they stay.
pub fn spaces_outside(line: &mut Vec<Inline>, styles: &[TextStyle]) {
    // How many ways a text is emphasised in.
    let marks = |s: TextId| {
        styles.get(s).map_or(0, |s| {
            let raised = s.raise != 0.0;
            let fixed = s.family.as_deref().is_some_and(fixed_pitch);
            [s.bold, s.italic, s.small_caps, s.underline, raised, fixed]
                .into_iter()
                .filter(|m| *m)
                .count()
        })
    };
    // Whether the space of a text of style `s` goes to `other`, beside it:
    // some, the style it has there.
    let to = |s: TextId, other: Option<&Inline>| match other? {
        Inline::Text(_, o) => (marks(*o) < marks(s)).then_some(*o),
        Inline::Tab | Inline::Break | Inline::Anchor(_) | Inline::Page(_) => None,
        // (A link, or a caption's number, in the style of the text.)
        Inline::Link(_, l) | Inline::Field(_, l) if matches!(&l[..], [Inline::Text(_, o)] if marks(*o) >= marks(s)) => {
            None
        }
        _ => (marks(s) > 0).then_some(PLAIN),
    };
    let mut rest = std::mem::take(line).into_iter().peekable();
    while let Some(i) = rest.next() {
        let Inline::Text(t, s) = i else {
            push(line, i);
            continue;
        };
        let word = t.trim_matches(' ');
        if word.is_empty() || styles.get(s).is_some_and(|s| s.border.is_some()) {
            push(line, Inline::Text(t, s));
            continue;
        }
        let start = t.len() - t.trim_start_matches(' ').len();
        let end = t.trim_end_matches(' ').len();
        let before = to(s, line.last()).filter(|_| start > 0);
        let after = to(s, rest.peek()).filter(|_| end < t.len());
        if let Some(o) = before {
            push_text(line, &t[..start], o);
        }
        let from = before.map_or(0, |_| start);
        let until = after.map_or(t.len(), |_| end);
        push_text(line, &t[from..until], s);
        if let Some(o) = after {
            push_text(line, &t[end..], o);
        }
    }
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

/// Takes the spaces off the start of `line`.
pub fn trim_start(line: &mut Vec<Inline>) {
    while let Some(Inline::Text(t, _)) = line.iter_mut().find(|i| !matches!(i, Inline::Anchor(_))) {
        *t = t.trim_start().to_owned();
        if !t.is_empty() {
            return;
        }
        let empty = |i: &Inline| matches!(i, Inline::Text(t, _) if t.is_empty());
        let Some(k) = line.iter().position(empty) else {
            return;
        };
        line.remove(k);
    }
}

/// Marks the notes of `blocks` whose marks are the numbers that counting
/// those of their kind gives (others have a symbol, or a number that
/// restarts). Where there are notes that become footnotes (`merged`, by
/// their numbers), they are numbered in one series with the footnotes; so
/// are the end notes where one has no mark.
pub fn count_notes(blocks: &mut [Block], merged: &dyn Fn(usize) -> bool) {
    let mut any = [false; 2];
    each_note(blocks, &mut |n| {
        any[usize::from(n.endnote)] |= merged(n.number) || n.label.trim().is_empty();
    });
    let letters = |l: &str| l.chars().all(char::is_alphanumeric);
    for endnote in [false, true] {
        if any[usize::from(endnote)] {
            renumber(&mut [&mut *blocks], &|n| {
                let label = n.label.trim();
                n.endnote == endnote
                    && (is_number(label)
                        || label.is_empty()
                        || (merged(n.number) && letters(label)))
            });
        }
    }
    mark_automatic(blocks);
}

fn mark_automatic(blocks: &mut [Block]) {
    let mut counts = [0, 0];
    each_note(blocks, &mut |n| {
        let count = &mut counts[usize::from(n.endnote)];
        n.automatic = n.label.trim() == (*count + 1).to_string();
        *count += usize::from(n.automatic);
    });
}

/// For the formats with one kind of notes: the end notes of `blocks` are
/// footnotes, numbered in one series with the others. Whether there are
/// end notes.
pub fn one_kind_of_notes(blocks: &mut [Block]) -> bool {
    let mut any = false;
    each_note(blocks, &mut |n| {
        if std::mem::take(&mut n.endnote) {
            any = true;
            for b in &mut n.blocks {
                if let Block::Para(p) = b
                    && p.role == Role::Endnote
                {
                    p.role = Role::Note;
                }
            }
        }
    });
    if any {
        renumber(&mut [&mut *blocks], &|n| is_number(&n.label));
        mark_automatic(blocks);
    }
    any
}

/// Numbers the notes of each of `pages` (the files of a document) from 1,
/// but those with a symbol or a letter: a file has its notes at its end.
pub fn number_notes_by_page(pages: &mut [Vec<Block>]) {
    let mut pages: Vec<&mut [Block]> = pages.iter_mut().map(Vec::as_mut_slice).collect();
    renumber(&mut pages, &|n| is_number(&n.label));
}

fn is_number(label: &str) -> bool {
    label.trim().parse::<usize>().is_ok()
}

/// Calls `f` for each note of `blocks`.
fn each_note(blocks: &mut [Block], f: &mut dyn FnMut(&mut Note)) {
    fn notes(line: &mut [Inline], f: &mut dyn FnMut(&mut Note)) {
        for i in line {
            match i {
                Inline::Note(n) => f(n),
                Inline::Link(_, l) | Inline::Field(_, l) => notes(l, f),
                _ => {}
            }
        }
    }
    each_line(blocks, &mut |line| notes(line, f));
}

/// Numbers the notes that are `counted` from 1 in each of `parts`, and the
/// references to them in all.
fn renumber(parts: &mut [&mut [Block]], counted: &dyn Fn(&Note) -> bool) {
    // The old and the new label, by the anchors in the note and its name.
    let mut changed: HashMap<String, (String, String)> = HashMap::new();
    for blocks in parts.iter_mut() {
        let mut count = 0;
        each_note(blocks, &mut |n| {
            if !counted(n) {
                return;
            }
            count += 1;
            let new = count.to_string();
            let old = std::mem::replace(&mut n.label, new.clone());
            let old = old.trim().to_owned();
            if old.is_empty() || old == new {
                return;
            }
            let mut names: Vec<String> = n.name.iter().cloned().collect();
            each_line(&mut n.blocks, &mut |line| {
                names.extend(line.iter().filter_map(|i| match i {
                    Inline::Anchor(name) => Some(name.clone()),
                    _ => None,
                }));
            });
            changed.extend(names.into_iter().map(|k| (k, (old.clone(), new.clone()))));
        });
    }
    if changed.is_empty() {
        return;
    }
    for blocks in parts.iter_mut() {
        each_line(blocks, &mut |line| {
            for i in line {
                if let Inline::Link(Target::Anchor(name), l) = i
                    && let Some((old, new)) = changed.get(name)
                {
                    relabel(l, old, new);
                }
            }
        });
    }
}

/// Makes the number `old` that ends `line`, the text of a reference,
/// `new` (not the number of a page).
fn relabel(line: &mut [Inline], old: &str, new: &str) {
    match line.last_mut() {
        Some(Inline::Text(t, _)) => {
            if let Some(before) = t.strip_suffix(old)
                && !before.ends_with(char::is_alphanumeric)
            {
                *t = format!("{before}{new}");
            }
        }
        Some(Inline::Field(Field::Reference { what, .. }, l)) if *what == Referred::Note => {
            relabel(l, old, new);
        }
        _ => {}
    }
}

/// Gives the links of `blocks` to anchors that are not there another
/// target: those to a page of hyperref's (`page.N`, an index's) the
/// closest page before with an anchor (of an Arabic number). The others
/// (an undefined reference's) are text.
pub fn resolve_links(blocks: &mut [Block]) {
    let mut anchors = HashSet::new();
    each_line(blocks, &mut |l| {
        for i in l.iter() {
            if let Inline::Anchor(name) = i {
                anchors.insert(name.clone());
            }
        }
    });
    let number = |id: &str| id.strip_prefix("page.")?.parse::<u32>().ok();
    let mut pages: Vec<u32> = anchors.iter().filter_map(|a| number(a)).collect();
    pages.sort_unstable();
    let other = |name: &str| {
        let n = number(name)?;
        let before = pages.iter().rev().find(|&&p| p < n);
        before.or(pages.first()).map(|p| format!("page.{p}"))
    };
    fn line(l: &mut Vec<Inline>, there: &HashSet<String>, other: &dyn Fn(&str) -> Option<String>) {
        for mut i in std::mem::take(l) {
            match &mut i {
                Inline::Link(to, inner) => {
                    line(inner, there, other);
                    if let Target::Anchor(name) = to
                        && !there.contains(name)
                    {
                        match other(name) {
                            Some(page) => *name = page,
                            None => {
                                l.append(inner);
                                continue;
                            }
                        }
                    }
                }
                Inline::Field(_, inner) => line(inner, there, other),
                Inline::Formula(f) => line(&mut f.shown, there, other),
                _ => {}
            }
            l.push(i);
        }
    }
    each_line(blocks, &mut |l| line(l, &anchors, &other));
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

/// Text `text` of run `r` (`prefix` more characters before the run's,
/// spaces) in style `style`, in pieces in and out of the boxes of `links`.
pub fn linked(
    r: &Run,
    text: &str,
    prefix: isize,
    style: TextId,
    links: &[([f64; 4], String)],
) -> Vec<Inline> {
    let mut out = Vec::new();
    for (piece, href) in link_pieces(r, text, prefix, links) {
        let mut shown = Vec::new();
        push_text(&mut shown, &piece, style);
        match href {
            Some(href) => out.push(Inline::Link(Target::new(&clean(href)), shown)),
            None => out.append(&mut shown),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use retex_flow::Para;

    #[test]
    fn links_to_what_is_not_there() {
        let text = |t: &str| Inline::Text(t.to_owned(), PLAIN);
        let link = |to: &str, t: &str| Inline::Link(Target::new(to), vec![text(t)]);
        let anchor = |name: &str| Inline::Anchor(name.to_owned());
        let para = |content: Vec<Inline>| {
            Block::Para(Para {
                content,
                ..Para::default()
            })
        };
        let mut blocks = [para(vec![
            anchor("page.3"),
            anchor("page.7"),
            anchor("fig"),
            link("#page.5", "5"),
            link("#page.7", "7"),
            link("#page.1", "1"),
            link("#page.ii", "ii"),
            link("#fig", "2"),
            link("#gone", "??"),
            link("https://example.org/#gone", "a page"),
        ])];
        resolve_links(&mut blocks);
        let Block::Para(p) = &blocks[0] else {
            panic!("a paragraph");
        };
        assert_eq!(
            p.content[3..],
            [
                link("#page.3", "5"),
                link("#page.7", "7"),
                link("#page.3", "1"),
                text("ii"),
                link("#fig", "2"),
                text("??"),
                link("https://example.org/#gone", "a page"),
            ]
        );
    }
}
