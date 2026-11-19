//! Sorting: the sorting template's elements for each entry (biber's
//! "sorting object"), compared element by element with the collator.
//! Also the small regular expressions of source maps.

use std::cmp::Ordering;
use std::collections::HashMap;

use super::bcf::SortTemplate;
use super::names::{Name, NameList};
use super::{Biber, Entry, Value};
use crate::collate::{self, Collator};

/// A value of a sorting object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SortVal {
    Str(String),
    Int(i64),
}

impl SortVal {
    pub fn text(&self) -> String {
        match self {
            SortVal::Str(s) => s.clone(),
            SortVal::Int(n) => n.to_string(),
        }
    }
}

/// The maximum length of each name part over the names of a section,
/// which pads the parts in name sort strings.
pub(crate) type PartWidths = HashMap<String, usize>;

/// Text for sorting: LaTeX control words and braces removed, canonical
/// decomposition.
pub(crate) fn sort_text(s: &str) -> String {
    // Decomposed first: `\elseá` loses `elsea`, not the accent.
    let c: Vec<char> = collate::nfd(s).chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '\\' if c.get(i + 1).is_some_and(|x| x.is_ascii_alphabetic()) => {
                i += 1;
                while i < c.len() && c[i].is_ascii_alphabetic() {
                    i += 1;
                }
                while c.get(i) == Some(&' ') {
                    i += 1;
                }
            }
            '{' | '}' => i += 1,
            // A tie is a space.
            '~' => {
                out.push(' ');
                i += 1;
            }
            ch => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

/// Removes what `\DeclareNosort` removes from names (biber's defaults: a
/// two-letter prefix with a hyphen, `al-`, and the ʿayn and left quote).
fn nosort_name(s: &str) -> String {
    let mut s = s.to_owned();
    let c: Vec<char> = s.chars().collect();
    if c.len() > 3 && c[0].is_alphabetic() && c[1].is_alphabetic() && is_dash(c[2]) {
        s = c[3..].iter().collect();
    }
    s.chars()
        .filter(|&ch| ch != '\u{2bf}' && ch != '\u{2018}')
        .collect()
}

fn is_dash(c: char) -> bool {
    matches!(
        c,
        '-' | '\u{2010}'
            ..='\u{2015}' | '\u{2e3a}' | '\u{2e3b}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}'
    )
}

/// The raw text of a name part, as its width is measured.
pub(crate) fn part_raw(n: &Name, part: &str) -> Option<String> {
    n.parts.get(part).map(|els| {
        els.iter()
            .map(|e| {
                if super::names::fully_braced(e) {
                    e[1..e.len() - 1].to_owned()
                } else {
                    e.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    })
}

/// Widths of the name parts over a section's entries.
pub(crate) fn part_widths(entries: &[Entry]) -> PartWidths {
    let mut w = PartWidths::new();
    for e in entries {
        for v in e.fields.values() {
            if let Value::Names(l) = v {
                for n in &l.names {
                    for p in n.parts.keys() {
                        let len = part_raw(n, p).map_or(0, |s| collate::nfd(&s).chars().count());
                        let slot = w.entry(p.clone()).or_insert(0);
                        *slot = (*slot).max(len);
                    }
                }
            }
        }
    }
    w
}

impl Biber<'_> {
    /// The sort string of a name list: each visible name's key parts
    /// padded to the section's widths, then a high character if names
    /// are left out.
    pub(crate) fn name_sort_string(
        &self,
        e: &Entry,
        list: &NameList,
        widths: &PartWidths,
        visible: usize,
    ) -> String {
        let tmpl = self
            .bcf
            .sortingnamekey
            .get("global")
            .cloned()
            .unwrap_or_default();
        let useprefix = self.entry_flag(e, "useprefix");
        let mut out = String::new();
        for n in list.names.iter().take(visible) {
            let up = n
                .options
                .iter()
                .find(|(k, _)| k == "useprefix")
                .map_or(useprefix, |(_, v)| v == "true" || v == "1");
            for keypart in &tmpl {
                for part in keypart {
                    if let Some(u) = part.get("use") {
                        let want = u == "1";
                        if want != up {
                            continue;
                        }
                    }
                    let Some(raw) = part_raw(n, &part.name) else {
                        continue;
                    };
                    // Before the braces go: `Yu{-}An` keeps its `Yu`.
                    let text = sort_text(&nosort_name(&raw));
                    let width = widths.get(&part.name).copied().unwrap_or(0);
                    out.push_str(&text);
                    let pad = width.saturating_sub(collate::nfc(&text).chars().count());
                    out.extend(std::iter::repeat_n(' ', pad));
                }
            }
        }
        if visible < list.names.len() {
            out.push('\u{10FFFD}');
        }
        out
    }

    /// The number of names of a list used for sorting.
    pub(crate) fn sort_visible(&self, e: &Entry, list: &NameList) -> usize {
        let max = self.entry_int(e, "maxsortnames");
        let min = self.entry_int(e, "minsortnames");
        let n = list.names.len();
        if n > max { min.min(n) } else { n }
    }

    /// The sorting object of an entry.
    pub(crate) fn sort_object(
        &self,
        e: &Entry,
        tmpl: &SortTemplate,
        widths: &PartWidths,
        extra: &HashMap<String, String>,
        ul: Option<(String, usize)>,
    ) -> Vec<SortVal> {
        let mut out = Vec::new();
        let mut final_value: Option<SortVal> = None;
        for el in &tmpl.elements {
            if let Some(v) = &final_value {
                out.push(v.clone());
                continue;
            }
            let mut val = SortVal::Str(String::new());
            for item in &el.items {
                if item.flag("literal") {
                    val = match item.name.parse::<i64>() {
                        Ok(n) => SortVal::Int(n),
                        Err(_) => SortVal::Str(item.name.clone()),
                    };
                    break;
                }
                if let Some(v) = self.sort_item(e, &item.name, widths, extra, ul.as_ref()) {
                    val = v;
                    break;
                }
            }
            // A final element with a value stands for the rest (its own
            // place empty).
            if el.attrs.get("final").is_some_and(|f| f == "1")
                && matches!(&val, SortVal::Str(s) if !s.is_empty())
            {
                final_value = Some(val);
                out.push(SortVal::Str(String::new()));
                continue;
            }
            out.push(val);
        }
        out
    }

    fn sort_item(
        &self,
        e: &Entry,
        name: &str,
        widths: &PartWidths,
        extra: &HashMap<String, String>,
        ul: Option<&(String, usize)>,
    ) -> Option<SortVal> {
        if name == "presort" {
            let v = e
                .literal("presort")
                .map(str::to_owned)
                .or_else(|| self.bcf.presort.get(&e.ty).cloned())
                .or_else(|| self.bcf.presort.get("").cloned())
                .unwrap_or_default();
            return Some(SortVal::Str(v));
        }
        if let Some(v) = extra.get(name) {
            if (name == "citeorder" || name == "intciteorder")
                && let Ok(n) = v.parse()
            {
                return Some(SortVal::Int(n));
            }
            return Some(SortVal::Str(sort_text(v)));
        }
        let def = self.bcf.datamodel.fields.get(name)?;
        if def.datatype == "name" {
            if name != "sortname" && !self.use_field(e, name) {
                return None;
            }
            let list = e.names(name)?;
            let mut vis = self.sort_visible(e, list);
            if let Some((f, u)) = ul
                && f == name
            {
                vis = vis.max(*u);
            }
            return Some(SortVal::Str(self.name_sort_string(e, list, widths, vis)));
        }
        let v = match e.field(name)? {
            Value::Literal(s) => s.clone(),
            Value::List(items, _) => items.join(" "),
            _ => return None,
        };
        if matches!(def.datatype.as_str(), "integer" | "datepart") {
            if let Ok(n) = v.parse::<i64>() {
                return Some(SortVal::Int(n));
            }
            if def.datatype == "integer"
                && let Some(n) = roman(&v)
            {
                return Some(SortVal::Int(n));
            }
        }
        Some(SortVal::Str(sort_text(&v)))
    }

    /// Whether a name field is used (`useauthor`...).
    pub(crate) fn use_field(&self, e: &Entry, name: &str) -> bool {
        match self.entry_opt(e, &format!("use{name}")) {
            Some(v) => v == "1" || v == "true",
            None => true,
        }
    }

    /// The collator of a data list.
    pub(crate) fn collator(&self, tmpl: &SortTemplate) -> Collator {
        self.collator_level(tmpl, 0)
    }

    /// The collator of a data list, at a given level (0: its own).
    pub(crate) fn collator_level(&self, tmpl: &SortTemplate, level: u8) -> Collator {
        let locale = self
            .options
            .sort_locale
            .clone()
            .or_else(|| tmpl.locale.clone())
            .or_else(|| self.opt("sortlocale").map(|v| v.as_str().to_owned()))
            .unwrap_or_else(|| "en_US".into());
        let mut opts = collate::Options::default();
        if let Some(v) = self.bcf.biber.get("sortupper") {
            opts.upper_before_lower = v.as_str() == "1";
        }
        if let Some(v) = self.bcf.biber.get("sortcase")
            && v.as_str() == "0"
        {
            opts.level = 2;
        }
        if level > 0 {
            opts.level = level;
        }
        Collator::new(&locale, &opts)
    }
}

/// A Roman numeral's value.
pub(crate) fn roman(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let val = |c: char| match c.to_ascii_uppercase() {
        'I' => Some(1),
        'V' => Some(5),
        'X' => Some(10),
        'L' => Some(50),
        'C' => Some(100),
        'D' => Some(500),
        'M' => Some(1000),
        _ => None,
    };
    let vals: Option<Vec<i64>> = s.chars().map(val).collect();
    let vals = vals?;
    let mut total = 0;
    for (i, &v) in vals.iter().enumerate() {
        if vals.get(i + 1).is_some_and(|&n| n > v) {
            total -= v;
        } else {
            total += v;
        }
    }
    Some(total)
}

/// Compares two sorting objects element by element.
pub(crate) fn compare(
    a: &[SortVal],
    b: &[SortVal],
    keys_a: &[Option<Vec<u16>>],
    keys_b: &[Option<Vec<u16>>],
    descending: &[bool],
) -> Ordering {
    for i in 0..a.len().min(b.len()) {
        let o = match (&a[i], &b[i]) {
            (SortVal::Int(x), SortVal::Int(y)) => x.cmp(y),
            _ => keys_a[i].cmp(&keys_b[i]),
        };
        let o = if descending.get(i).copied().unwrap_or(false) {
            o.reverse()
        } else {
            o
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

/// A small regular expression engine for source maps: literals, `.`,
/// classes, `\s \d \w`, `* + ?`, groups, alternation, anchors.
#[derive(Debug, Clone)]
enum Node {
    Char(char),
    Any,
    Class(Vec<(char, char)>, bool),
    Start,
    End,
    Group(Box<Node>, Option<usize>),
    Alt(Vec<Node>),
    Seq(Vec<Node>),
    Repeat(Box<Node>, usize, usize),
}

struct ReParser<'a> {
    c: &'a [char],
    i: usize,
    groups: usize,
}

impl ReParser<'_> {
    fn alt(&mut self) -> Node {
        let mut alts = vec![self.seq()];
        while self.c.get(self.i) == Some(&'|') {
            self.i += 1;
            alts.push(self.seq());
        }
        if alts.len() == 1 {
            alts.pop().unwrap()
        } else {
            Node::Alt(alts)
        }
    }

    fn seq(&mut self) -> Node {
        let mut items = Vec::new();
        while let Some(&ch) = self.c.get(self.i) {
            if ch == '|' || ch == ')' {
                break;
            }
            let atom = self.atom();
            let atom = match self.c.get(self.i) {
                Some('*') => {
                    self.i += 1;
                    Node::Repeat(Box::new(atom), 0, usize::MAX)
                }
                Some('+') => {
                    self.i += 1;
                    Node::Repeat(Box::new(atom), 1, usize::MAX)
                }
                Some('?') => {
                    self.i += 1;
                    Node::Repeat(Box::new(atom), 0, 1)
                }
                _ => atom,
            };
            items.push(atom);
        }
        Node::Seq(items)
    }

    fn escape_class(ch: char) -> Option<(Vec<(char, char)>, bool)> {
        Some(match ch {
            's' => (vec![(' ', ' '), ('\t', '\r')], false),
            'S' => (vec![(' ', ' '), ('\t', '\r')], true),
            'd' => (vec![('0', '9')], false),
            'D' => (vec![('0', '9')], true),
            'w' => (vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], false),
            'W' => (vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], true),
            _ => return None,
        })
    }

    fn atom(&mut self) -> Node {
        let ch = self.c[self.i];
        self.i += 1;
        match ch {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                let capture =
                    if self.c.get(self.i) == Some(&'?') && self.c.get(self.i + 1) == Some(&':') {
                        self.i += 2;
                        None
                    } else {
                        self.groups += 1;
                        Some(self.groups)
                    };
                let inner = self.alt();
                if self.c.get(self.i) == Some(&')') {
                    self.i += 1;
                }
                Node::Group(Box::new(inner), capture)
            }
            '[' => {
                let neg = self.c.get(self.i) == Some(&'^');
                if neg {
                    self.i += 1;
                }
                let mut ranges = Vec::new();
                let mut first = true;
                while let Some(&c) = self.c.get(self.i) {
                    if c == ']' && !first {
                        self.i += 1;
                        break;
                    }
                    first = false;
                    self.i += 1;
                    let lo = if c == '\\' {
                        let e = self.c.get(self.i).copied().unwrap_or('\\');
                        self.i += 1;
                        if let Some((r, false)) = Self::escape_class(e) {
                            ranges.extend(r);
                            continue;
                        }
                        e
                    } else {
                        c
                    };
                    if self.c.get(self.i) == Some(&'-')
                        && self.c.get(self.i + 1).is_some_and(|x| *x != ']')
                    {
                        let hi = self.c[self.i + 1];
                        self.i += 2;
                        ranges.push((lo, hi));
                    } else {
                        ranges.push((lo, lo));
                    }
                }
                Node::Class(ranges, neg)
            }
            '\\' => {
                let e = self.c.get(self.i).copied().unwrap_or('\\');
                self.i += 1;
                match Self::escape_class(e) {
                    Some((r, neg)) => Node::Class(r, neg),
                    None => Node::Char(match e {
                        'n' => '\n',
                        't' => '\t',
                        _ => e,
                    }),
                }
            }
            c => Node::Char(c),
        }
    }
}

fn compile(re: &str) -> (Node, usize) {
    let chars: Vec<char> = re.chars().collect();
    let mut p = ReParser {
        c: &chars,
        i: 0,
        groups: 0,
    };
    let n = p.alt();
    (n, p.groups)
}

/// The capture groups of a match: start and end of each.
type Caps = Vec<Option<(usize, usize)>>;

/// What follows a node: called with the position after it.
type Cont<'k> = &'k mut dyn FnMut(usize, &mut Caps) -> Option<usize>;

/// Matches `node` at `pos`, continuing with `k`; returns the end.
fn m(node: &Node, s: &[char], pos: usize, caps: &mut Caps, k: Cont) -> Option<usize> {
    match node {
        Node::Char(c) => (s.get(pos) == Some(c))
            .then_some(())
            .and_then(|_| k(pos + 1, caps)),
        Node::Any => (pos < s.len() && s[pos] != '\n')
            .then_some(())
            .and_then(|_| k(pos + 1, caps)),
        Node::Class(r, neg) => {
            let ch = *s.get(pos)?;
            let inside = r.iter().any(|(lo, hi)| (*lo..=*hi).contains(&ch));
            if inside != *neg {
                k(pos + 1, caps)
            } else {
                None
            }
        }
        Node::Start => (pos == 0).then_some(()).and_then(|_| k(pos, caps)),
        Node::End => (pos == s.len()).then_some(()).and_then(|_| k(pos, caps)),
        Node::Group(inner, cap) => {
            let cap = *cap;
            m(inner, s, pos, caps, &mut |end,
                                         caps: &mut Vec<
                Option<(usize, usize)>,
            >| {
                let old = cap.map(|c| caps[c]);
                if let Some(c) = cap {
                    caps[c] = Some((pos, end));
                }
                let r = k(end, caps);
                if r.is_none()
                    && let (Some(c), Some(o)) = (cap, old)
                {
                    caps[c] = o;
                }
                r
            })
        }
        Node::Alt(alts) => alts.iter().find_map(|a| m(a, s, pos, caps, k)),
        Node::Seq(items) => seq(items, s, pos, caps, k),
        Node::Repeat(inner, min, max) => rep(inner, *min, *max, s, pos, caps, k),
    }
}

fn seq(items: &[Node], s: &[char], pos: usize, caps: &mut Caps, k: Cont) -> Option<usize> {
    match items.split_first() {
        None => k(pos, caps),
        Some((first, rest)) => m(first, s, pos, caps, &mut |p,
                                                            caps: &mut Vec<
            Option<(usize, usize)>,
        >| {
            seq(rest, s, p, caps, k)
        }),
    }
}

fn rep(
    inner: &Node,
    min: usize,
    max: usize,
    s: &[char],
    pos: usize,
    caps: &mut Caps,
    k: Cont,
) -> Option<usize> {
    if max > 0 {
        let r = m(inner, s, pos, caps, &mut |p,
                                             caps: &mut Vec<
            Option<(usize, usize)>,
        >| {
            if p == pos {
                return None;
            }
            rep(inner, min.saturating_sub(1), max - 1, s, p, caps, k)
        });
        if r.is_some() {
            return r;
        }
    }
    if min == 0 { k(pos, caps) } else { None }
}

/// The first match of `re` in `s`: `(start, end, captures)`.
fn find(re: &str, s: &[char], from: usize) -> Option<(usize, usize, Caps)> {
    let (node, groups) = compile(re);
    for start in from..=s.len() {
        let mut caps = vec![None; groups + 1];
        if let Some(end) = m(&node, s, start, &mut caps, &mut |p, _| Some(p)) {
            return Some((start, end, caps));
        }
    }
    None
}

/// The text of the first match of `re` in `s`.
pub(crate) fn regex_match(re: &str, s: &str) -> Option<String> {
    let c: Vec<char> = s.chars().collect();
    find(re, &c, 0).map(|(a, b, _)| c[a..b].iter().collect())
}

/// The groups of the first match of `re` in `s` (0 the whole match), if
/// it matches.
pub(crate) fn regex_captures(re: &str, s: &str) -> Option<Vec<Option<String>>> {
    let c: Vec<char> = s.chars().collect();
    find(re, &c, 0).map(|(a, b, caps)| {
        let mut out = vec![Some(c[a..b].iter().collect())];
        out.extend(
            caps.iter()
                .skip(1)
                .map(|g| g.map(|(x, y)| c[x..y].iter().collect())),
        );
        out
    })
}

/// Replaces every match of `re` in `s` by `repl` (`$1` for groups).
pub(crate) fn regex_replace(re: &str, s: &str, repl: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut pos = 0;
    while pos <= c.len() {
        let Some((a, b, caps)) = find(re, &c, pos) else {
            break;
        };
        out.extend(&c[pos..a]);
        let r: Vec<char> = repl.chars().collect();
        let mut i = 0;
        while i < r.len() {
            if r[i] == '$' && r.get(i + 1).is_some_and(char::is_ascii_digit) {
                let g = r[i + 1].to_digit(10).unwrap() as usize;
                if let Some(Some((x, y))) = caps.get(g) {
                    out.extend(&c[*x..*y]);
                }
                i += 2;
            } else {
                out.push(r[i]);
                i += 1;
            }
        }
        if b == a {
            if a < c.len() {
                out.push(c[a]);
            }
            pos = a + 1;
        } else {
            pos = b;
        }
    }
    if pos < c.len() {
        out.extend(&c[pos..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regexes() {
        assert_eq!(regex_replace("T(\\d)", "T15", "Title$1"), "Title15");
        assert!(regex_match("Arthur\\s+Smith", "Bob and Arthur  Smith").is_some());
        assert!(regex_match("^Arthur\\s+Smith$", "Arthur Smith and X").is_none());
        assert_eq!(regex_replace("\\s+and\\s+", "a and b and c", ","), "a,b,c");
    }

    #[test]
    fn sort_texts() {
        assert_eq!(sort_text("The {\\TeX book}"), "The book");
        assert_eq!(sort_text("\\emph{Emph} \\& x"), "Emph \\& x");
    }
}
