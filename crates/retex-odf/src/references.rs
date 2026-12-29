//! Cross-references as fields: `\ref` to the number of a caption, a
//! heading, an equation, a theorem or a footnote, and `\pageref`, for the
//! word processor to compute again when the document changes. A reference
//! is a field in the link to its label ([`Field::Reference`]). What it
//! repeats is a footnote that has a name, or a part of a paragraph that
//! does ([`Field::Number`]). A reference whose text is not found where its
//! label is (a subfigure's `1a`, a list item's number) stays a link.

use std::collections::{HashMap, HashSet};

use retex_flow::{
    Block, Field, Flow, Heading, Inline, Label, List, ListStyle, Note, Para, Referred, Role,
    Target, each_line,
};

use crate::inlines::clean;

/// The longest text before a number (`Appendix A`, `Theorem 1`), in
/// characters.
const LEAD: usize = 40;

/// What a line is, for the place of its number.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Heading,
    Caption,
    Equation,
    /// An entry of the contents, whose links are no references.
    Contents,
    Other,
}

/// Where a line is: its number in reading order; the footnote and the
/// list item that have it, if they do (the item's number, if the label is
/// one that the word processors repeat: `1.`, in a list in no other).
#[derive(Clone, Default)]
struct Site {
    line: usize,
    note: Option<usize>,
    item: Option<String>,
}

/// A line of [`Walk`], its kind and place.
type Visit<'a> = dyn FnMut(&mut Vec<Inline>, Kind, &Site) + 'a;

/// The link to label `k` that shows `shown`, for a `page` the page's
/// number (`\pageref`). Without a label: the text of pages whose numbers
/// have their links (cleveref's `\cpageref`).
pub fn reference(k: &str, page: bool, mut shown: Vec<Inline>) -> Vec<Inline> {
    let what = Referred::Page;
    if k.is_empty() {
        for i in &mut shown {
            if let Inline::Link(Target::Anchor(to), l) = i {
                let (to, number) = (to.clone(), std::mem::take(l));
                *l = vec![Inline::Field(Field::Reference { to, what }, number)];
            }
        }
        return shown;
    }
    let to = clean(k);
    if page {
        let to = to.clone();
        shown = vec![Inline::Field(Field::Reference { to, what }, shown)];
    }
    vec![Inline::Link(Target::Anchor(to), shown)]
}

/// The field that `i`, a cross-reference, is, without the link around it
/// (the fields of the word processors go to their places); any other
/// element as it is.
pub fn field_of(i: &Inline) -> &Inline {
    match i {
        Inline::Link(_, l) if is_page(l) => l.first().unwrap_or(i),
        i => i,
    }
}

/// Makes the references in `blocks` fields; `lists`: the lists' styles.
pub fn references(blocks: &mut [Block], lists: &[ListStyle]) {
    let mut sites = HashMap::new();
    let mut labels = HashMap::new();
    let mut wanted: Vec<(String, String)> = Vec::new();
    walk(blocks, lists, &mut |line, kind, site| {
        each(line, &mut |i| match i {
            Inline::Anchor(name) => {
                sites.insert(name.clone(), site.clone());
            }
            Inline::Note(n) => {
                labels.insert(n.number, (n.label.trim().to_owned(), note_name(n)));
            }
            Inline::Link(Target::Anchor(name), l) if !is_page(l) && kind != Kind::Contents => {
                // (An index's link to the top of a page is not to what is
                // there.)
                if name.starts_with("page.") {
                    return;
                }
                let text = text_of(l);
                if let Some((_, number)) = last_number(l) {
                    wanted.push((name.clone(), number));
                }
                if !text.is_empty() {
                    wanted.push((name.clone(), text));
                }
            }
            _ => {}
        });
    });
    // What each reference repeats: a footnote, or the texts of a line that
    // get a name.
    let mut found: HashMap<(String, String), (String, Referred)> = HashMap::new();
    let mut notes = HashSet::new();
    let mut lines: HashMap<usize, Vec<(String, String)>> = HashMap::new();
    for (to, text) in &wanted {
        let Some(site) = sites.get(to) else {
            continue;
        };
        if site.item.as_ref() == Some(text) {
            let of = (to.clone(), Referred::Item);
            found.insert((to.clone(), text.clone()), of);
            continue;
        }
        if let Some(n) = site.note {
            if let Some((_, name)) = labels.get(&n).filter(|l| l.0 == *text) {
                notes.insert(n);
                let of = (name.clone(), Referred::Note);
                found.insert((to.clone(), text.clone()), of);
            }
            continue;
        }
        let names = lines.entry(site.line).or_default();
        if !names.iter().any(|(t, _)| t == text) {
            names.push((text.clone(), format!("{to}:number")));
        }
    }
    let mut named = HashMap::new();
    let mut used: HashSet<String> = sites.keys().cloned().collect();
    walk(blocks, lists, &mut |line, kind, site| {
        for (text, name) in lines.get(&site.line).into_iter().flatten() {
            let mut name = name.clone();
            while used.contains(&name) {
                name.push('_');
            }
            if name_text(line, text, &name, kind) {
                used.insert(name.clone());
                named.insert((site.line, text.clone()), name);
            }
        }
    });
    for (to, text) in wanted {
        if let Some(site) = sites.get(&to)
            && let Some(name) = named.get(&(site.line, text.clone()))
        {
            found.insert((to, text), (name.clone(), Referred::Number));
        }
    }
    // (The page of a footnote is that of its mark.)
    let mut paged = HashSet::new();
    let none = HashMap::new();
    walk(blocks, lists, &mut |line, kind, _| {
        let found = if kind == Kind::Contents {
            &none
        } else {
            &found
        };
        links(line, found, &mut |to| {
            let n = sites.get(to)?.note?;
            paged.insert(n);
            labels.get(&n).map(|l| l.1.clone())
        });
    });
    notes.extend(paged);
    walk(blocks, lists, &mut |line, _, _| {
        for i in line {
            if let Inline::Note(n) = i
                && notes.contains(&n.number)
            {
                n.name = Some(note_name(n));
            }
        }
    });
}

/// The name of note `n`: `ftn0`, or `edn0` for an end note.
pub fn note_name(n: &Note) -> String {
    let kind = if n.endnote { "edn" } else { "ftn" };
    format!("{kind}{}", n.number)
}

/// Whether `name`, that of a note, is an end note's.
pub fn is_endnote(name: &str) -> bool {
    name.starts_with("edn")
}

/// Whether `l`, the content of a link, is a cross-reference's field (at
/// first, only a page's).
fn is_page(l: &[Inline]) -> bool {
    let page = |i: &Inline| matches!(i, Inline::Field(Field::Reference { .. }, _));
    !l.is_empty() && l.iter().all(page)
}

/// The number that ends the link `l` after other words (`section 1`, of
/// `\autoref`), and where it starts in its last text.
fn last_number(l: &[Inline]) -> Option<(usize, String)> {
    let Inline::Text(t, _) = l.last()? else {
        return None;
    };
    let at = t.rfind(char::is_whitespace)?;
    let at = at + t[at..].chars().next()?.len_utf8();
    let number = &t[at..];
    let digits = number.contains(|c: char| c.is_ascii_digit());
    (digits && !t[..at].trim().is_empty()).then(|| (at, number.to_owned()))
}

/// Makes the references of `line` that were `found` fields; a page's
/// number whose link has gone is text. `note`: the name of the footnote
/// that has an anchor.
fn links(
    line: &mut Vec<Inline>,
    found: &HashMap<(String, String), (String, Referred)>,
    note: &mut dyn FnMut(&str) -> Option<String>,
) {
    for mut i in std::mem::take(line) {
        match &mut i {
            Inline::Link(Target::Anchor(name), l) if is_page(l) => {
                let shown = l.drain(..).flat_map(|i| match i {
                    Inline::Field(_, shown) => shown,
                    i => vec![i],
                });
                let shown = shown.collect();
                let (to, what) = match note(name) {
                    Some(to) => (to, Referred::NotePage),
                    None => (name.clone(), Referred::Page),
                };
                *l = vec![Inline::Field(Field::Reference { to, what }, shown)];
            }
            Inline::Link(Target::Anchor(name), l) => {
                if let Some((to, what)) = found.get(&(name.clone(), text_of(l))) {
                    let (to, what) = (to.clone(), *what);
                    let shown = std::mem::take(l);
                    *l = vec![Inline::Field(Field::Reference { to, what }, shown)];
                } else if let Some((at, number)) = last_number(l)
                    && let Some((to, what)) = found.get(&(name.clone(), number))
                    && let Some(Inline::Text(t, s)) = l.last_mut()
                {
                    let (to, what) = (to.clone(), *what);
                    let shown = vec![Inline::Text(t.split_off(at), *s)];
                    l.push(Inline::Field(Field::Reference { to, what }, shown));
                }
            }
            Inline::Link(_, l) => links(l, found, note),
            Inline::Field(Field::Reference { .. }, l) => {
                line.append(l);
                continue;
            }
            Inline::Field(_, l) => links(l, found, note),
            Inline::Formula(f) => links(&mut f.shown, found, note),
            _ => {}
        }
        line.push(i);
    }
}

/// Calls `f` for each line of `blocks` and of their footnotes; `lists`:
/// the lists' styles.
fn walk(blocks: &mut [Block], lists: &[ListStyle], f: &mut Visit) {
    let mut w = Walk {
        lists,
        site: Site::default(),
        f,
    };
    w.blocks(blocks);
}

struct Walk<'a, 'f> {
    lists: &'a [ListStyle],
    /// The place of the next line.
    site: Site,
    f: &'a mut Visit<'f>,
}

impl Walk<'_, '_> {
    fn blocks(&mut self, blocks: &mut [Block]) {
        for b in blocks {
            match b {
                Block::Para(Para { role, content, .. }) => {
                    let kind = match role {
                        Role::Caption(_) => Kind::Caption,
                        Role::Equation => Kind::Equation,
                        Role::ContentsEntry(_) => Kind::Contents,
                        _ if is_entry(content) => Kind::Contents,
                        _ => Kind::Other,
                    };
                    self.line(content, kind);
                }
                Block::Heading(Heading { content, .. }) => self.line(content, Kind::Heading),
                Block::List(l) => self.list(l),
                Block::Table(t) => {
                    let cells = t.rows.iter_mut().flat_map(|r| &mut r.cells);
                    cells.for_each(|c| self.blocks(&mut c.blocks));
                }
                Block::Group(g) => self.blocks(&mut g.blocks),
            }
        }
    }

    fn line(&mut self, line: &mut Vec<Inline>, kind: Kind) {
        (self.f)(line, kind, &self.site);
        self.site.line += 1;
        self.notes(line);
    }

    fn notes(&mut self, line: &mut [Inline]) {
        for i in line {
            match i {
                Inline::Note(n) => {
                    let note = self.site.note.replace(n.number);
                    let item = self.site.item.take();
                    self.blocks(&mut n.blocks);
                    (self.site.note, self.site.item) = (note, item);
                }
                Inline::Link(_, l) | Inline::Field(_, l) => self.notes(l),
                _ => {}
            }
        }
    }

    fn list(&mut self, l: &mut List) {
        let level = self.lists.get(l.style).and_then(|s| s.levels.first());
        let label = match level.map(|l| &l.label) {
            Some(Label::Number {
                format,
                prefix,
                suffix,
                start,
            }) if l.depth == 1 && prefix.is_empty() && suffix.trim() == "." => {
                Some((*format, *start))
            }
            _ => None,
        };
        let saved = self.site.item.take();
        let mut next = label.map_or(1, |l| l.1);
        for item in &mut l.items {
            let value = item.value.unwrap_or(next);
            next = value.saturating_add(1);
            let number = label.map(|(format, _)| format.text(value));
            // (The label is the first paragraph's.)
            for (k, b) in item.blocks.iter_mut().enumerate() {
                self.site.item = number.clone().filter(|_| k == 0);
                self.blocks(std::slice::from_mut(b));
            }
        }
        self.site.item = saved;
    }
}

/// Whether `line` has the form of an entry of the contents: a tab before
/// a page's number.
fn is_entry(line: &[Inline]) -> bool {
    let tab = line.iter().rposition(|i| matches!(i, Inline::Tab));
    tab.is_some_and(|k| {
        let page = text_of(&line[k..]);
        !page.is_empty() && page.len() <= 6 && page.chars().all(char::is_alphanumeric)
    })
}

/// Calls `f` for each element of `line`, also those in links, fields and
/// formulas.
fn each(line: &[Inline], f: &mut dyn FnMut(&Inline)) {
    for i in line {
        f(i);
        match i {
            Inline::Link(_, l) | Inline::Field(_, l) => each(l, f),
            Inline::Formula(m) => each(&m.shown, f),
            _ => {}
        }
    }
}

/// The text of `line`, without the spaces around it.
fn text_of(line: &[Inline]) -> String {
    let mut out = String::new();
    each(line, &mut |i| {
        if let Inline::Text(t, _) = i {
            out.push_str(t);
        }
    });
    out.trim().to_owned()
}

/// Gives the part of `line` that is `text`, the number of its caption,
/// heading, equation or theorem (or the title of a heading), the name
/// `name`; whether there is one.
fn name_text(line: &mut Vec<Inline>, text: &str, name: &str, kind: Kind) -> bool {
    // The line's characters, and the element each one is in; what is no
    // text is a character of its own.
    let mut chars: Vec<(char, usize)> = Vec::new();
    for (k, i) in line.iter().enumerate() {
        match i {
            Inline::Text(t, _) => chars.extend(t.chars().map(|c| (c, k))),
            Inline::Field(Field::Sequence { .. }, l) => {
                chars.extend(text_of(l).chars().map(|c| (c, k)));
            }
            Inline::Anchor(_) | Inline::Page(_) => {}
            _ => chars.push(('\0', k)),
        }
    }
    let text: Vec<char> = text.chars().collect();
    let last = chars.iter().rposition(|c| !c.0.is_whitespace());
    let word = |k: Option<usize>| {
        k.and_then(|k| chars.get(k))
            .is_some_and(|c| c.0.is_alphanumeric())
    };
    let fits = |&at: &usize| {
        let end = at + text.len();
        if !chars[at..end].iter().map(|c| c.0).eq(text.iter().copied()) {
            return false;
        }
        let (before, after) = (at.checked_sub(1), chars.get(end).map(|c| c.0));
        // (`1` is no part of `1.2`.)
        if word(before) || word(Some(end)) || after == Some('.') && word(Some(end + 1)) {
            return false;
        }
        let lead = &chars[..at];
        let words = lead.len() <= LEAD
            && lead
                .iter()
                .all(|c| c.0.is_alphabetic() || c.0.is_whitespace() || c.0 == '§');
        let number = text.iter().any(char::is_ascii_digit);
        let ends = last.is_some_and(|l| l + 1 == end);
        let open = before.is_some_and(|b| chars[b].0 == '(');
        let brackets = open && after == Some(')');
        match kind {
            Kind::Heading => words || ends,
            Kind::Caption => words,
            Kind::Equation => ends || brackets,
            Kind::Contents => false,
            Kind::Other => {
                // (`Theorem 1`, which the text's style or a sign ends, not
                // `In 1 case`.)
                let next = chars[end..].iter().find(|c| c.0 != ' ');
                let head = next.is_none_or(|n| n.1 != chars[end - 1].1 || ".:(".contains(n.0));
                let theorem = words && head && lead.iter().any(|c| c.0.is_alphabetic());
                // (A line of an alignment, `(1)` at its end.)
                let line = brackets && last == Some(end);
                number && (theorem || line)
            }
        }
    };
    let places = 0..(chars.len() + 1).saturating_sub(text.len());
    let at = match kind {
        Kind::Equation => places.rev().find(fits),
        _ => places.into_iter().find(fits),
    };
    let Some(at) = at.filter(|_| !text.is_empty()) else {
        return false;
    };
    let end = at + text.len();
    let (first, final_) = (chars[at].1, chars[end - 1].1);
    // How many characters of element `k` are before `at`, and before `end`.
    let within = |k: usize| {
        let start = chars.iter().position(|c| c.1 == k).unwrap_or(0);
        let len = chars.iter().filter(|c| c.1 == k).count();
        (
            at.saturating_sub(start).min(len),
            end.saturating_sub(start).min(len),
            len,
        )
    };
    // (A part of a sequence's value has no name of its own.)
    if (first..=final_).any(|k| {
        let (a, b, len) = within(k);
        matches!(line[k], Inline::Field(..)) && (a, b) != (0, len)
    }) {
        return false;
    }
    let mut out = Vec::with_capacity(line.len() + 2);
    let mut inner = Vec::new();
    let mut rest = None;
    for (k, i) in line.iter().enumerate() {
        match i {
            _ if k < first || k > final_ => {
                if k > final_ && !inner.is_empty() {
                    out.push(number(name, &mut inner));
                    out.extend(rest.take());
                }
                out.push(i.clone());
            }
            Inline::Text(t, s) => {
                let (a, b, _) = within(k);
                let part = |from: usize, to: usize| -> Option<Inline> {
                    let t: String = t.chars().skip(from).take(to - from).collect();
                    (!t.is_empty()).then_some(Inline::Text(t, *s))
                };
                out.extend(part(0, a));
                inner.extend(part(a, b));
                rest = part(b, usize::MAX);
            }
            i => inner.push(i.clone()),
        }
    }
    if !inner.is_empty() {
        out.push(number(name, &mut inner));
        out.extend(rest);
    }
    *line = out;
    true
}

fn number(name: &str, inner: &mut Vec<Inline>) -> Inline {
    let name = name.to_owned();
    Inline::Field(Field::Number { name }, std::mem::take(inner))
}

/// Makes the references to the footnotes whose marks are not the numbers
/// that counting gives text (Word shows other marks after the
/// footnote's reference, not as its number).
pub fn without_custom_notes(flow: &mut Flow) {
    let mut custom = HashSet::new();
    each_line(&mut flow.blocks, &mut |line| {
        each(line, &mut |i| {
            if let Inline::Note(n) = i
                && !n.automatic
            {
                custom.extend(n.name.clone());
            }
        });
    });
    each_line(&mut flow.blocks, &mut |line| {
        for i in line {
            if let Inline::Link(_, l) = i
                && let [Inline::Field(Field::Reference { to, what }, shown)] = &mut l[..]
                && *what == Referred::Note
                && custom.contains(to)
            {
                *l = std::mem::take(shown);
            }
        }
    });
}
