//! Hints about `.bib` files: entries that BibTeX or biber read without an
//! error but that give a wrong or poor bibliography (a month in words, a
//! DOI given as a URL, names separated by commas, capitals that a style
//! lowercases), and mistakes they report only at the end of a build
//! (duplicate keys, missing fields, undefined macros).
//!
//! As for the hints of `.tex` files ([`crate::lint`]), the rules stay on
//! the safe side: each is about a field whose meaning is fixed by the
//! BibTeX and biblatex documentation, and a hint that is wrong is worse
//! than one not given.

use std::collections::{HashMap, HashSet};

use retex_diag::Fix;

use crate::lint::Hint;

/// A field of an entry.
struct Field {
    /// Its name, in lower case.
    name: String,
    /// The line of its name (1-based) and the character offsets of the
    /// name on it.
    line: u32,
    name_span: (usize, usize),
    /// The value as written, delimiters included, and where it starts
    /// (line, character offset); `end` is the offset after it on the line
    /// of its last character.
    raw: String,
    value_line: u32,
    value_start: usize,
    value_end_line: u32,
    value_end: usize,
    /// The value without its outer delimiters (for a single braced or
    /// quoted part), or the bare word.
    inner: String,
    /// How it is written.
    kind: ValueKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ValueKind {
    /// `{...}` or `"..."`.
    Delimited,
    /// A number.
    Number,
    /// A macro name (`jan`, a `@string`).
    Macro,
    /// Several parts joined with `#`.
    Joined,
}

/// An entry: `@type{key, fields}`.
struct Entry {
    kind: String,
    key: String,
    line: u32,
    /// The character offsets of `@type` on its line.
    type_span: (usize, usize),
    key_span: Option<(u32, usize, usize)>,
    fields: Vec<Field>,
    closed: bool,
}

/// The `.bib` source as characters, with positions.
struct Scanner<'a> {
    chars: Vec<char>,
    pos: usize,
    line: u32,
    col: usize,
    _text: &'a str,
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Scanner<'a> {
        Scanner {
            chars: text.chars().collect(),
            pos: 0,
            line: 1,
            col: 0,
            _text: text,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 0;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    /// A name: letters, digits and the punctuation BibTeX allows in
    /// types, keys and field names.
    fn word(&mut self, key: bool) -> String {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            let ok = if key {
                !c.is_whitespace()
                    && !matches!(c, ',' | '}' | ')' | '{' | '(' | '=' | '"' | '#' | '%')
            } else {
                c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.' | '+' | '/' | '\'')
            };
            if !ok {
                break;
            }
            s.push(c);
            self.bump();
        }
        s
    }

    /// A delimited part, from its opening `{` or `"`: false if it runs
    /// to the end of the file. As in BibTeX, only braces count: a
    /// backslash escapes nothing.
    fn delimited(&mut self, out: &mut String) -> bool {
        let open = self.bump().unwrap_or('{');
        out.push(open);
        let mut depth = 0usize;
        while let Some(c) = self.bump() {
            out.push(c);
            match c {
                '{' => depth += 1,
                '}' if depth == 0 && open == '{' => return true,
                '}' => depth = depth.saturating_sub(1),
                '"' if depth == 0 && open == '"' => return true,
                _ => {}
            }
        }
        false
    }
}

/// The entries of `text` (`@string`, `@preamble` and `@comment` left
/// out), and the names `@string` defines.
fn parse(text: &str) -> (Vec<Entry>, HashSet<String>) {
    let mut s = Scanner::new(text);
    let mut entries = Vec::new();
    let mut strings = HashSet::new();
    while let Some(c) = s.peek() {
        if c != '@' {
            s.bump();
            continue;
        }
        let (line, col) = (s.line, s.col);
        s.bump();
        s.skip_space();
        let kind = s.word(false).to_ascii_lowercase();
        let type_span = (col, s.col);
        s.skip_space();
        let close = match s.peek() {
            Some('{') => '}',
            Some('(') => ')',
            _ => continue,
        };
        s.bump();
        if kind == "comment" || kind == "preamble" {
            let mut skipped = String::new();
            let mut depth = 1usize;
            while let Some(c) = s.bump() {
                skipped.push(c);
                match c {
                    '{' | '(' => depth += 1,
                    '}' | ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }
        let mut entry = Entry {
            kind,
            key: String::new(),
            line,
            type_span,
            key_span: None,
            fields: Vec::new(),
            closed: false,
        };
        s.skip_space();
        if entry.kind != "string" {
            let (kl, kc) = (s.line, s.col);
            entry.key = s.word(true);
            if !entry.key.is_empty() {
                entry.key_span = Some((kl, kc, s.col));
            }
            s.skip_space();
            if s.peek() == Some(',') {
                s.bump();
            }
        }
        loop {
            s.skip_space();
            match s.peek() {
                None => break,
                Some(c) if c == close => {
                    s.bump();
                    entry.closed = true;
                    break;
                }
                Some(',') => {
                    s.bump();
                    continue;
                }
                // A new entry before this one was closed.
                Some('@') => break,
                _ => {}
            }
            let (line, col) = (s.line, s.col);
            let name = s.word(false).to_ascii_lowercase();
            if name.is_empty() {
                s.bump();
                continue;
            }
            let name_span = (col, s.col);
            s.skip_space();
            if s.peek() != Some('=') {
                continue;
            }
            s.bump();
            s.skip_space();
            let (value_line, value_start) = (s.line, s.col);
            let mut raw = String::new();
            let mut parts = 0;
            let mut kind;
            let mut ok = true;
            loop {
                parts += 1;
                match s.peek() {
                    Some('{' | '"') => {
                        ok = s.delimited(&mut raw);
                        kind = ValueKind::Delimited;
                    }
                    Some(c) if c.is_ascii_digit() => {
                        let w = s.word(false);
                        kind = if w.chars().all(|c| c.is_ascii_digit()) {
                            ValueKind::Number
                        } else {
                            ValueKind::Macro
                        };
                        raw.push_str(&w);
                    }
                    _ => {
                        raw.push_str(&s.word(false));
                        kind = ValueKind::Macro;
                    }
                }
                let (end_line, end) = (s.line, s.col);
                s.skip_space();
                if ok && s.peek() == Some('#') {
                    s.bump();
                    s.skip_space();
                    raw.push_str(" # ");
                    continue;
                }
                if parts > 1 {
                    kind = ValueKind::Joined;
                }
                let inner = match kind {
                    ValueKind::Delimited if raw.len() >= 2 => {
                        raw[raw.chars().next().map_or(1, char::len_utf8)..raw.len() - 1].to_owned()
                    }
                    _ => raw.clone(),
                };
                if entry.kind == "string" {
                    strings.insert(name.clone());
                } else {
                    entry.fields.push(Field {
                        name: name.clone(),
                        line,
                        name_span,
                        raw: raw.clone(),
                        value_line,
                        value_start,
                        value_end_line: end_line,
                        value_end: end,
                        inner,
                        kind,
                    });
                }
                break;
            }
            if !ok {
                break;
            }
        }
        if entry.kind != "string" {
            entries.push(entry);
        }
    }
    (entries, strings)
}

/// The entry types of BibTeX's standard styles and of biblatex, and the
/// fields each needs: alternatives separated by `|` (BibTeX's name and
/// biblatex's, or either of two fields).
const TYPES: &[(&str, &[&str])] = &[
    (
        "article",
        &["author", "title", "journal|journaltitle", "year|date"],
    ),
    (
        "book",
        &["author|editor", "title", "publisher", "year|date"],
    ),
    ("booklet", &["title"]),
    (
        "inbook",
        &[
            "author|editor",
            "title",
            "chapter|pages|booktitle",
            "publisher",
            "year|date",
        ],
    ),
    (
        "incollection",
        &["author", "title", "booktitle", "publisher", "year|date"],
    ),
    (
        "inproceedings",
        &["author", "title", "booktitle", "year|date"],
    ),
    ("conference", &["author", "title", "booktitle", "year|date"]),
    ("manual", &["title"]),
    (
        "mastersthesis",
        &["author", "title", "school|institution", "year|date"],
    ),
    (
        "phdthesis",
        &["author", "title", "school|institution", "year|date"],
    ),
    ("misc", &[]),
    ("proceedings", &["title", "year|date"]),
    (
        "techreport",
        &["author", "title", "institution", "year|date"],
    ),
    ("unpublished", &["author", "title", "note"]),
    // biblatex's own types.
    ("online", &["title", "url|doi|eprint"]),
    (
        "thesis",
        &["author", "title", "type", "institution|school", "year|date"],
    ),
    (
        "report",
        &["author", "title", "type", "institution", "year|date"],
    ),
    ("collection", &["editor", "title", "year|date"]),
    ("periodical", &["editor", "title", "year|date"]),
    ("patent", &["author", "title", "number", "year|date"]),
    ("dataset", &["title"]),
    ("software", &["title"]),
    ("electronic", &[]),
    ("www", &[]),
    ("mvbook", &[]),
    ("bookinbook", &[]),
    ("suppbook", &[]),
    ("mvcollection", &[]),
    ("suppcollection", &[]),
    ("mvproceedings", &[]),
    ("reference", &[]),
    ("mvreference", &[]),
    ("inreference", &[]),
    ("suppperiodical", &[]),
    ("set", &[]),
    ("xdata", &[]),
    ("artwork", &[]),
    ("audio", &[]),
    ("bibnote", &[]),
    ("commentary", &[]),
    ("image", &[]),
    ("jurisdiction", &[]),
    ("legislation", &[]),
    ("legal", &[]),
    ("letter", &[]),
    ("movie", &[]),
    ("music", &[]),
    ("performance", &[]),
    ("review", &[]),
    ("standard", &[]),
    ("video", &[]),
];

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

const MONTH_NAMES: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// The month that `s` names (an English name or abbreviation, or a
/// number), from 0.
fn month_of(s: &str) -> Option<usize> {
    let t = s.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Ok(n) = t.parse::<usize>() {
        return (1..=12).contains(&n).then(|| n - 1);
    }
    if t == "sept" {
        return Some(8);
    }
    MONTHS
        .iter()
        .position(|m| *m == t)
        .or_else(|| MONTH_NAMES.iter().position(|m| *m == t))
}

/// Whether `s` is a date of biblatex's `date` field: ISO 8601 `YYYY`,
/// `YYYY-MM` or `YYYY-MM-DD`, or a range of two of these with `/`
/// (either end may be empty: an open range).
fn is_iso_date(s: &str) -> bool {
    fn one(d: &str) -> bool {
        let d = d.trim_end_matches(['?', '~', '%']);
        let parts: Vec<&str> = d.trim_start_matches('-').split('-').collect();
        let digits = |p: &str, n: usize| p.len() == n && p.chars().all(|c| c.is_ascii_digit());
        match parts.as_slice() {
            [y] => digits(y, 4),
            [y, m] => digits(y, 4) && digits(m, 2),
            [y, m, d] => digits(y, 4) && digits(m, 2) && digits(d, 2),
            _ => false,
        }
    }
    let s = s.trim();
    match s.split_once('/') {
        Some((a, b)) => {
            (a.is_empty() || a == ".." || one(a)) && (b.is_empty() || b == ".." || one(b))
        }
        None => one(s),
    }
}

/// The macros that BibTeX's standard styles define.
const STYLE_MACROS: &[&str] = &[
    "acmcs", "acta", "cacm", "ibmjrd", "ibmsj", "ieeese", "ieeetc", "ieeetcad", "ipl", "jacm",
    "jcss", "scp", "sicomp", "tocs", "tods", "tog", "toms", "toois", "toplas", "tcs",
];

/// The words of a title that a style setting titles in sentence case
/// would lowercase: words outside braces with a capital after their first
/// letter (`DNA`, `LaTeX`, `iPhone`), as `(start, end)` character offsets
/// in `inner`.
fn unprotected_capitals(inner: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = inner.chars().collect();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '{' {
            depth += 1;
            i += 1;
            continue;
        }
        if c == '}' {
            depth = depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if c == '\\' {
            // A command and its name are left alone.
            i += 1;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            continue;
        }
        if c == '$' {
            // Math is left alone.
            i += 1;
            while i < chars.len() && chars[i] != '$' {
                i += 1;
            }
            i += 1;
            continue;
        }
        if c.is_alphanumeric() {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '-') {
                i += 1;
            }
            let word: Vec<char> = chars[start..i].to_vec();
            let later_capital = word.iter().skip(1).any(|c| c.is_uppercase());
            if depth == 0 && later_capital {
                out.push((start, i));
            }
            continue;
        }
        i += 1;
    }
    out
}

/// Whether a bibliography style changes the case of titles, which
/// decides whether capitals in a `.bib` file's titles need braces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleCase {
    /// The style sets titles in sentence case: BibTeX's standard styles
    /// and most others apply `change.case$` to titles, biblatex's styles
    /// do so with `\MakeSentenceCase`.
    Sentence,
    /// The style prints titles as written (biblatex's standard styles).
    AsWritten,
    /// Not known (a `.bib` file alone): no hints about capitals, which
    /// would mostly be noise.
    Unknown,
}

/// The hints of the `.bib` file `text`, shown as `file`. `case`: whether
/// the bibliography style changes the case of titles; only with
/// [`TitleCase::Sentence`] are capitals in titles reported.
pub fn hints(file: &str, text: &str, case: TitleCase) -> Vec<Hint> {
    hints_of(file, text, case, true)
}

/// The hints of [`hints`] that BibTeX and biber do not report themselves
/// (entries not closed, duplicate keys and fields, missing fields and
/// undefined macros are in their messages): those shown at the end of a
/// build, after the tools' own.
pub fn hints_after_build(file: &str, text: &str, case: TitleCase) -> Vec<Hint> {
    hints_of(file, text, case, false)
}

/// Whether the BibTeX style (`.bst` program) `bst` changes the case of
/// titles: whether it applies `"t" change.case$` (sentence case) to the
/// `title` field shortly after pushing it, as the standard styles do in
/// `format.title`.
pub fn bst_title_case(bst: &str) -> TitleCase {
    let tokens: Vec<&str> = bst
        .lines()
        .map(|l| l.split('%').next().unwrap_or(""))
        .flat_map(|l| l.split(|c: char| c.is_whitespace() || c == '{' || c == '}'))
        .filter(|t| !t.is_empty())
        .collect();
    let sentence = tokens.iter().enumerate().any(|(i, t)| {
        let after: Vec<&str> = tokens[i + 1..]
            .iter()
            .take(16)
            .take_while(|t| **t != "FUNCTION")
            .copied()
            .collect();
        *t == "title"
            && after
                .windows(2)
                .any(|w| w[0] == "\"t\"" && w[1].trim_end_matches('$').ends_with("change.case"))
    });
    if sentence {
        TitleCase::Sentence
    } else {
        TitleCase::AsWritten
    }
}

/// The help of the hint about capitals in a title.
const CASING_HELP: &str = "styles that set titles in sentence case (BibTeX's standard styles, \
     most journals', biblatex's with `\\MakeSentenceCase`) lowercase capitals outside braces: \
     write `{DNA}`";

fn hints_of(file: &str, text: &str, case: TitleCase, all: bool) -> Vec<Hint> {
    let lines: Vec<&str> = text.lines().collect();
    let source = |l: u32| lines.get(l as usize - 1).copied().unwrap_or("").to_owned();
    let mut out = Vec::new();
    let mut hint =
        |line: u32, span: (usize, usize), message: String, help: String, fix: Option<Fix>| {
            let fix = fix.map(|f| match retex_diag::fix_title(&help) {
                Some(t) if f.title.is_none() => f.titled(t),
                _ => f,
            });
            out.push(Hint {
                file: file.to_owned(),
                line,
                source: source(line),
                column: span.1,
                message,
                minor: help == CASING_HELP,
                help,
                span: Some(span),
                fix,
                fix_end_line: None,
                category: "citations",
            });
        };
    let (entries, strings) = parse(text);
    let mut keys: HashMap<String, u32> = HashMap::new();
    for e in &entries {
        // The entry itself.
        if !e.closed && all {
            hint(
                e.line,
                e.type_span,
                format!("the entry `{}` is not closed", e.key),
                "a brace is missing in the entry or one of its fields; BibTeX and biber \
                 skip what follows up to the next entry"
                    .to_owned(),
                None,
            );
        }
        let known = TYPES.iter().find(|(t, _)| *t == e.kind);
        if known.is_none() {
            hint(
                e.line,
                e.type_span,
                format!("unknown entry type `@{}`", e.kind),
                "styles treat it as `@misc`; check the spelling (`@inproceedings`, \
                 `@phdthesis`, ...)"
                    .to_owned(),
                None,
            );
        }
        if let Some((kl, ks, ke)) = e.key_span {
            match keys.get(&e.key.to_lowercase()) {
                Some(_) if !all => {}
                Some(first) => hint(
                    kl,
                    (ks, ke),
                    format!("the key `{}` is used twice (also on line {first})", e.key),
                    "BibTeX keeps the first entry and reports the second; biber keeps the \
                     first and warns: rename one"
                        .to_owned(),
                    None,
                ),
                None => {
                    keys.insert(e.key.to_lowercase(), kl);
                }
            }
        }
        let names: HashSet<&str> = e.fields.iter().map(|f| f.name.as_str()).collect();
        if let Some((_, needed)) = known
            && all
            && e.closed
            && !names.contains("crossref")
            && !names.contains("xref")
        {
            let missing: Vec<&str> = needed
                .iter()
                .filter(|alt| !alt.split('|').any(|n| names.contains(n)))
                .map(|alt| alt.split('|').next().unwrap_or(alt))
                .collect();
            if !missing.is_empty() {
                let list = missing
                    .iter()
                    .map(|m| format!("`{m}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                hint(
                    e.line,
                    e.type_span,
                    format!("`@{}` without {list}", e.kind),
                    format!(
                        "the style needs {} for this type and warns, or leaves a gap in \
                         the entry",
                        if missing.len() == 1 { "it" } else { "them" }
                    ),
                    None,
                );
            }
        }
        let mut seen: HashMap<&str, u32> = HashMap::new();
        for f in &e.fields {
            if let Some(first) = seen.get(f.name.as_str()) {
                if !all {
                    continue;
                }
                hint(
                    f.line,
                    f.name_span,
                    format!(
                        "the field `{}` is given twice (also on line {first})",
                        f.name
                    ),
                    "BibTeX uses the first and reports the second; biber uses the last: \
                     keep one"
                        .to_owned(),
                    None,
                );
            } else {
                seen.insert(&f.name, f.line);
            }
            field_hints(f, &strings, case, all, &mut hint);
        }
    }
    // The data's errors first, capitals in titles after them.
    out.sort_by_key(|h| h.minor);
    out
}

type HintFn<'a> = dyn FnMut(u32, (usize, usize), String, String, Option<Fix>) + 'a;

/// The hints of field `f`.
fn field_hints(
    f: &Field,
    strings: &HashSet<String>,
    case: TitleCase,
    all: bool,
    hint: &mut HintFn<'_>,
) {
    let one_line = f.value_line == f.value_end_line;
    let value_span = (
        f.value_start,
        if one_line {
            f.value_end
        } else {
            f.value_start + 1
        },
    );
    let replace = |text: String| one_line.then_some(Fix::new(f.value_start, f.value_end, text));
    // Undefined macros.
    if f.kind == ValueKind::Macro {
        let m = f.inner.to_ascii_lowercase();
        if !all && !MONTHS.contains(&m.as_str()) {
            return;
        }
        if !strings.contains(&m)
            && !MONTHS.contains(&m.as_str())
            && !STYLE_MACROS.contains(&m.as_str())
        {
            hint(
                f.value_line,
                value_span,
                format!("`{}` is not defined (no `@string` gives it)", f.inner),
                "a value in words needs braces or quotes: BibTeX and biber read a bare word \
                 as a macro, and an undefined one as empty"
                    .to_owned(),
                replace(format!("{{{}}}", f.inner)),
            );
            return;
        }
    }
    match f.name.as_str() {
        "month" => {
            if f.kind == ValueKind::Macro && MONTHS.contains(&f.inner.to_ascii_lowercase().as_str())
            {
                return;
            }
            if f.kind == ValueKind::Joined {
                return;
            }
            match month_of(&f.inner) {
                Some(m) => hint(
                    f.value_line,
                    value_span,
                    format!("the month `{}` as text", f.raw),
                    format!(
                        "write `month = {}`: the styles abbreviate or translate the macro \
                         and sort by it, BibTeX's and biblatex's alike, and biblatex wants a \
                         number or a macro here",
                        MONTHS[m]
                    ),
                    replace(MONTHS[m].to_owned()),
                ),
                None => hint(
                    f.value_line,
                    value_span,
                    format!("`{}` is not a month", f.raw),
                    "`month` takes one month, as `jan` to `dec`; biblatex rejects other \
                     values; a season or a range goes in `date` (biblatex) or `note`"
                        .to_owned(),
                    None,
                ),
            }
        }
        "year" => {
            let y = f.inner.trim().trim_matches(['{', '}']);
            let four = y.len() == 4 && y.chars().all(|c| c.is_ascii_digit());
            if !four && y.chars().any(|c| c.is_ascii_digit()) {
                hint(
                    f.value_line,
                    value_span,
                    format!("the year `{y}` is not a number of four digits"),
                    "styles sort and label by the year as a number; a range or a full date \
                     goes in biblatex's `date` (`2019/2020`, `2020-03-14`), a letter after \
                     the year is added by the style"
                        .to_owned(),
                    None,
                );
            }
        }
        "date" | "urldate" | "eventdate" | "origdate" => {
            if f.kind == ValueKind::Delimited && !is_iso_date(&f.inner) {
                hint(
                    f.value_line,
                    value_span,
                    format!("`{}` is not a date biber reads", f.inner),
                    "biblatex's dates are ISO 8601: `2020`, `2020-03`, `2020-03-14`, or a \
                     range such as `2019/2020`"
                        .to_owned(),
                    None,
                );
            }
        }
        "doi" => {
            let v = f.inner.trim();
            let lower = v.to_ascii_lowercase();
            for prefix in [
                "https://doi.org/",
                "http://doi.org/",
                "https://dx.doi.org/",
                "http://dx.doi.org/",
                "doi:",
            ] {
                if lower.starts_with(prefix) {
                    let bare = v[prefix.len()..].trim();
                    let open = f.raw.chars().next().unwrap_or('{');
                    let close = if open == '"' { '"' } else { '}' };
                    hint(
                        f.value_line,
                        value_span,
                        format!("the DOI is given as `{}`", &v[..prefix.len()]),
                        "styles add the resolver themselves (`https://doi.org/`): give the \
                         DOI alone, or the link is doubled"
                            .to_owned(),
                        replace(format!("{open}{bare}{close}")),
                    );
                    break;
                }
            }
        }
        "isbn" if matches!(f.kind, ValueKind::Delimited | ValueKind::Number) => {
            if let Some(p) = isbn_problem(&f.inner) {
                let fix = p.keep.as_ref().and_then(|k| {
                    let open = f.raw.chars().next().unwrap_or('{');
                    let (open, close) = match open {
                        '"' => ('"', '"'),
                        _ => ('{', '}'),
                    };
                    replace(format!("{open}{k}{close}")).map(|x| x.titled(format!("Keep {k}")))
                });
                hint(f.value_line, value_span, p.message, p.help, fix);
            }
        }
        "pages" => {
            let v = f.inner.trim();
            for prefix in ["pp.", "p."] {
                if v.to_ascii_lowercase().starts_with(prefix) {
                    let rest = v[prefix.len()..].trim_start();
                    let open = f.raw.chars().next().unwrap_or('{');
                    let close = if open == '"' { '"' } else { '}' };
                    hint(
                        f.value_line,
                        value_span,
                        format!("`{prefix}` in the pages"),
                        "styles write `pp.` or `p.` themselves: give the numbers alone".to_owned(),
                        replace(format!("{open}{rest}{close}")),
                    );
                    break;
                }
            }
        }
        "author" | "editor" | "translator" => {
            let v = &f.inner;
            let lower = v.to_lowercase();
            if let Some(i) = lower.find("et al") {
                let mut text = v.clone();
                let end = lower[i..].find('.').map_or(i + 5, |d| i + d + 1);
                let before = text[..i]
                    .trim_end()
                    .trim_end_matches(',')
                    .trim_end()
                    .to_owned();
                text = format!("{before} and others{}", &text[end.min(text.len())..]);
                let open = f.raw.chars().next().unwrap_or('{');
                let close = if open == '"' { '"' } else { '}' };
                hint(
                    f.value_line,
                    value_span,
                    "`et al.` in a list of names".to_owned(),
                    "write `and others`: the style writes `et al.` in its own language and \
                     place, and does not take `et al.` for a name"
                        .to_owned(),
                    replace(format!("{open}{text}{close}")),
                );
            } else if !lower.contains(" and ") && top_level_commas(v) >= 2 {
                hint(
                    f.value_line,
                    value_span,
                    "names separated by commas".to_owned(),
                    "separate names with `and` (`Knuth, Donald E. and Lamport, Leslie`): \
                     a comma separates the last name from the first names of one person"
                        .to_owned(),
                    None,
                );
            }
        }
        "title" if case == TitleCase::Sentence && f.kind == ValueKind::Delimited => {
            // Offsets into the line: only on a value of one line.
            if !one_line {
                return;
            }
            let words = unprotected_capitals(&f.inner);
            if let Some(&(s, e)) = words.first() {
                let word: String = f.inner.chars().skip(s).take(e - s).collect();
                // The value's text starts after its opening delimiter.
                let base = f.value_start + 1;
                let mut line_fix = f.inner.chars().collect::<Vec<char>>();
                for &(s, e) in words.iter().rev() {
                    line_fix.insert(e, '}');
                    line_fix.insert(s, '{');
                }
                let open = f.raw.chars().next().unwrap_or('{');
                let close = if open == '"' { '"' } else { '}' };
                let more = if words.len() > 1 {
                    format!(" (and {} more)", words.len() - 1)
                } else {
                    String::new()
                };
                hint(
                    f.value_line,
                    (base + s, base + e),
                    format!("`{word}` in a title{more} may be lowercased"),
                    CASING_HELP.to_owned(),
                    replace(format!(
                        "{open}{}{close}",
                        line_fix.into_iter().collect::<String>()
                    )),
                );
            }
        }
        _ => {}
    }
}

/// What is wrong with the value of an `isbn` field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IsbnProblem {
    /// What is wrong.
    pub message: String,
    /// What to do.
    pub help: String,
    /// The ISBN to keep as the field's whole value, when that is clear.
    pub keep: Option<String>,
}

/// An ISBN as written in a field: its text and its digits (`X` for ten).
struct Isbn {
    text: String,
    digits: Vec<u32>,
}

impl Isbn {
    /// Whether its check digit is right: for ISBN-10, the sum of the
    /// digits weighted 10 to 1 is a multiple of 11; for ISBN-13, the sum
    /// of the digits weighted 1, 3, 1, ... is a multiple of 10.
    fn valid(&self) -> bool {
        let d = &self.digits;
        match d.len() {
            10 => {
                d[..9].iter().all(|&x| x < 10)
                    && d.iter()
                        .enumerate()
                        .map(|(i, &x)| (10 - i as u32) * x)
                        .sum::<u32>()
                        % 11
                        == 0
            }
            13 => {
                d.iter().all(|&x| x < 10)
                    && d.iter()
                        .enumerate()
                        .map(|(i, &x)| if i % 2 == 0 { x } else { 3 * x })
                        .sum::<u32>()
                        % 10
                        == 0
            }
            _ => false,
        }
    }

    /// The digits of the ISBN-13 of the same book: `978`, the first
    /// nine digits of an ISBN-10, and a new check digit.
    fn thirteen(&self) -> Vec<u32> {
        if self.digits.len() == 13 {
            return self.digits.clone();
        }
        let mut d = vec![9, 7, 8];
        d.extend(self.digits.iter().take(9));
        let sum: u32 = d
            .iter()
            .enumerate()
            .map(|(i, &x)| if i % 2 == 0 { x } else { 3 * x })
            .sum();
        d.push((10 - sum % 10) % 10);
        d
    }
}

/// The ISBNs in `value` (runs of digits and hyphens, an `X` as the last
/// digit of an ISBN-10, groups separated by single spaces joined while
/// they make up no more than 13 digits) and the text around them that
/// is not a separator (labels such as `(Hardcover)`, `pbk.`).
fn isbns_in(value: &str) -> (Vec<Isbn>, Vec<String>) {
    let chars: Vec<char> = value.chars().collect();
    // The runs of digits and hyphens, with where they start and end.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let s = i;
            while i < chars.len()
                && (chars[i].is_ascii_digit()
                    || chars[i] == '-'
                    || (matches!(chars[i], 'X' | 'x')
                        && !chars.get(i + 1).is_some_and(|c| c.is_alphanumeric())))
            {
                i += 1;
            }
            runs.push((s, i));
        } else {
            i += 1;
        }
    }
    let count = |(s, e): (usize, usize)| {
        chars[s..e]
            .iter()
            .filter(|c| c.is_ascii_digit() || matches!(c, 'X' | 'x'))
            .count()
    };
    // Groups separated by single spaces (`978 3 319 11972 4`) make one
    // ISBN while together they have at most 13 digits.
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for r in runs {
        if let Some(last) = groups.last_mut() {
            let n = count(*last);
            let joined = r.0 == last.1 + 1 && chars[last.1] == ' ';
            if joined && n != 10 && n != 13 && n + count(r) <= 13 {
                last.1 = r.1;
                continue;
            }
        }
        groups.push(r);
    }
    let mut isbns = Vec::new();
    let mut rest = String::new();
    let mut at = 0;
    // Fewer than nine digits: a number in a label (`2nd ed.`).
    groups.retain(|&g| count(g) >= 9);
    for &(s, e) in &groups {
        rest.extend(&chars[at..s]);
        rest.push(' ');
        at = e;
        let text: String = chars[s..e]
            .iter()
            .collect::<String>()
            .trim_matches('-')
            .to_owned();
        let digits = text
            .chars()
            .filter_map(|c| match c {
                'X' | 'x' => Some(10),
                _ => c.to_digit(10),
            })
            .collect();
        isbns.push(Isbn { text, digits });
    }
    rest.extend(&chars[at..]);
    let labels = rest
        .split([',', ';', '/', '|'])
        .map(|l| l.trim().trim_matches(['{', '}']).trim())
        .filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("and"))
        .map(str::to_owned)
        .collect();
    (isbns, labels)
}

/// What is wrong with `value`, an `isbn` field's: biber takes one ISBN
/// and warns about anything else (several ISBNs, a label such as
/// `(Hardcover)`, a check digit that does not match), and styles print
/// the field as it is.
pub fn isbn_problem(value: &str) -> Option<IsbnProblem> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let (isbns, labels) = isbns_in(value);
    let quoted = |l: &[String]| {
        l.iter()
            .map(|l| format!("`{l}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    // A number of 10 or 13 digits; anything else is not an ISBN.
    let (sized, unsized_): (Vec<&Isbn>, Vec<&Isbn>) = isbns
        .iter()
        .partition(|i| matches!(i.digits.len(), 10 | 13));
    // An ISBN-13 starts with 978 or 979 (979-0 is the ISMN of printed
    // music).
    if let Some(bad) = sized.iter().find(|i| {
        i.digits.len() == 13
            && !(i.digits[..3] == [9, 7, 8] || (i.digits[..3] == [9, 7, 9] && i.digits[3] != 0))
    }) {
        return Some(IsbnProblem {
            message: format!("`{}` in `isbn` is not an ISBN", bad.text),
            help: "an ISBN of 13 digits starts with 978 or 979 (not 979-0); check the number \
                   against the book"
                .to_owned(),
            keep: None,
        });
    }
    if let Some(bad) = unsized_.first() {
        return Some(IsbnProblem {
            message: format!(
                "`{}` in `isbn` is not an ISBN: it has {} digits",
                bad.text,
                bad.digits.len()
            ),
            help: "an ISBN has 10 or 13 digits; check the number against the book".to_owned(),
            keep: None,
        });
    }
    match sized.as_slice() {
        [] => None,
        [one] if !one.valid() => Some(IsbnProblem {
            message: format!("the check digit of the ISBN `{}` does not match", one.text),
            help: "a digit is mistyped or missing; check the number against the book (biber \
                   reports it as invalid)"
                .to_owned(),
            keep: None,
        }),
        [_] if labels.is_empty() => None,
        [one] => Some(IsbnProblem {
            message: format!("`isbn` holds {} besides the ISBN", quoted(&labels)),
            help: format!(
                "`isbn` takes the ISBN alone: keep `{}`, and move the rest to `note` if it \
                 matters",
                one.text
            ),
            keep: Some(one.text.clone()),
        }),
        [a, b] if a.digits.len() != b.digits.len() && a.thirteen() == b.thirteen() => {
            let thirteen = if a.digits.len() == 13 { a } else { b };
            Some(IsbnProblem {
                message: "`isbn` holds the ISBN-10 and the ISBN-13 of one book".to_owned(),
                help: format!(
                    "`isbn` takes one ISBN: keep the ISBN-13 `{}` and drop the ISBN-10",
                    thirteen.text
                ),
                keep: thirteen.valid().then(|| thirteen.text.clone()),
            })
        }
        several => {
            let n = match several.len() {
                2 => "two".to_owned(),
                3 => "three".to_owned(),
                n => n.to_string(),
            };
            let first = several.iter().find(|i| i.valid());
            Some(IsbnProblem {
                message: format!("`isbn` holds {n} ISBNs"),
                help: match first {
                    Some(f) => format!(
                        "`isbn` takes one ISBN: keep `{}` and drop the others, or move them to \
                         `note`",
                        f.text
                    ),
                    None => {
                        "`isbn` takes one ISBN; none of these has a matching check digit".to_owned()
                    }
                },
                keep: first.map(|f| f.text.clone()),
            })
        }
    }
}

/// The commas of `s` outside braces.
fn top_level_commas(s: &str) -> usize {
    let mut depth = 0usize;
    let mut n = 0;
    for c in s.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => n += 1,
            _ => {}
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(text: &str) -> Vec<String> {
        hints("refs.bib", text, TitleCase::Sentence)
            .into_iter()
            .map(|h| h.message)
            .collect()
    }

    fn fixed(text: &str) -> String {
        let h = hints("refs.bib", text, TitleCase::Sentence);
        let h = h.iter().find(|h| h.fix.is_some()).expect("a fix");
        let f = h.fix.as_ref().unwrap();
        let chars: Vec<char> = h.source.chars().collect();
        let mut s: String = chars[..f.start].iter().collect();
        s.push_str(&f.replacement);
        s.extend(&chars[f.end..]);
        s
    }

    const GOOD: &str = "@string{tug = {TeX Users Group}}\n\
        @article{knuth84,\n  author = {Knuth, Donald E. and Lamport, Leslie},\n  \
        title = {Literate {P}rogramming with {\\TeX}},\n  journal = tug,\n  year = 1984,\n  \
        month = mar,\n  pages = {97--111},\n  doi = {10.1093/comjnl/27.2.97},\n}\n\
        @book{b, editor = \"E. Ditor\", title = \"T\", publisher = {P}, date = {2019/2020}}\n\
        @online{o, title = {Site}, url = {https://example.org}, urldate = {2024-05-01}}\n\
        @comment{anything {goes} here}\n";

    #[test]
    fn a_good_file_has_no_hints() {
        assert_eq!(messages(GOOD), Vec::<String>::new());
    }

    #[test]
    fn months() {
        let e = |m: &str| format!("@misc{{k, title = {{T}}, month = {m}}}\n");
        assert_eq!(fixed(&e("{January}")), "@misc{k, title = {T}, month = jan}");
        assert_eq!(fixed(&e("\"Sept.\"")), "@misc{k, title = {T}, month = sep}");
        assert_eq!(fixed(&e("{3}")), "@misc{k, title = {T}, month = mar}");
        assert_eq!(messages(&e("{Spring}")), ["`{Spring}` is not a month"]);
        assert_eq!(messages(&e("{13}")), ["`{13}` is not a month"]);
        assert!(messages(&e("dec")).is_empty());
        assert!(messages(&e("jan # \"~1\"")).is_empty());
    }

    #[test]
    fn entries_and_keys() {
        let text = "@article{a, title = {T}}\n@article{A, author = {X}, title = {T}, \
                    journal = {J}, year = 2000, title = {U}}\n@artcle{c, title = {T}}\n\
                    @book{d, title = {T}\n";
        let m = messages(text);
        assert!(
            m.contains(&"`@article` without `author`, `journal`, `year`".to_owned()),
            "{m:?}"
        );
        assert!(
            m.contains(&"the key `A` is used twice (also on line 1)".to_owned()),
            "{m:?}"
        );
        assert!(
            m.contains(&"the field `title` is given twice (also on line 2)".to_owned()),
            "{m:?}"
        );
        assert!(
            m.contains(&"unknown entry type `@artcle`".to_owned()),
            "{m:?}"
        );
        assert!(
            m.contains(&"the entry `d` is not closed".to_owned()),
            "{m:?}"
        );
        // A crossref gives the missing fields.
        assert!(
            messages("@inproceedings{p, author = {A}, title = {T}, crossref = {c}}\n").is_empty()
        );
    }

    #[test]
    fn values() {
        let e = |f: &str| format!("@misc{{k, {f}}}\n");
        assert_eq!(
            fixed(&e("doi = {https://doi.org/10.1000/x}")),
            "@misc{k, doi = {10.1000/x}}"
        );
        assert_eq!(fixed(&e("pages = {pp. 3--9}")), "@misc{k, pages = {3--9}}");
        assert_eq!(
            fixed(&e("author = {A. One and B. Two et al.}")),
            "@misc{k, author = {A. One and B. Two and others}}"
        );
        assert_eq!(
            messages(&e("author = {Knuth, D., Lamport, L.}")),
            ["names separated by commas"]
        );
        assert_eq!(
            fixed(&e("publisher = Springer")),
            "@misc{k, publisher = {Springer}}"
        );
        assert_eq!(
            messages(&e("year = {2020a}")),
            ["the year `2020a` is not a number of four digits"]
        );
        assert_eq!(
            messages(&e("date = {14 March 2020}")),
            ["`14 March 2020` is not a date biber reads"]
        );
        assert!(messages(&e("year = {in press}")).is_empty());
    }

    #[test]
    fn capitals_in_titles() {
        let e = |t: &str| format!("@misc{{k, title = {t}}}\n");
        assert_eq!(
            fixed(&e("{The DNA of LaTeX and {CERN}}")),
            "@misc{k, title = {The {DNA} of {LaTeX} and {CERN}}}"
        );
        assert_eq!(
            messages(&e("{The DNA of LaTeX}")),
            ["`DNA` in a title (and 1 more) may be lowercased"]
        );
        // Capitals at the start of words, commands and math are fine.
        assert!(messages(&e("{A Study of $\\mathcal{O}(N)$ in \\LaTeX}")).is_empty());
        // Not for biblatex's styles.
        assert!(hints("refs.bib", &e("{The DNA}"), TitleCase::AsWritten).is_empty());
        // The span is the word.
        let h = &hints("refs.bib", &e("{The DNA}"), TitleCase::Sentence)[0];
        let (s, end) = h.span.unwrap();
        assert_eq!(&h.source[s..end], "DNA");
    }

    #[test]
    fn capitals_only_for_a_style_that_lowercases() {
        let text = "@misc{a, title = {The DNA of LaTeX}}\n@misc{b, month = {May}}\n";
        let m = |case| {
            hints("refs.bib", text, case)
                .into_iter()
                .map(|h| (h.message, h.minor))
                .collect::<Vec<_>>()
        };
        // Data errors first, capitals after them.
        assert_eq!(
            m(TitleCase::Sentence),
            [
                ("the month `{May}` as text".to_owned(), false),
                (
                    "`DNA` in a title (and 1 more) may be lowercased".to_owned(),
                    true
                )
            ]
        );
        for case in [TitleCase::AsWritten, TitleCase::Unknown] {
            assert_eq!(m(case), [("the month `{May}` as text".to_owned(), false)]);
        }
    }

    #[test]
    fn isbns() {
        let e = |v: &str| format!("@misc{{k, isbn = {{{v}}}}}\n");
        let one = |v: &str| {
            let h = hints("refs.bib", &e(v), TitleCase::Unknown);
            assert_eq!(
                h.len(),
                1,
                "{v}: {:?}",
                h.iter().map(|h| &h.message).collect::<Vec<_>>()
            );
            let h = &h[0];
            (h.message.clone(), h.help.clone())
        };
        // Valid ones, also as a bare number and with spaces.
        for ok in [
            "978-3-319-11972-4",
            "0-521-15011-6",
            "9780521150118",
            "978 3 319 11972 4",
            "0-8044-2957-X",
        ] {
            assert!(
                hints("refs.bib", &e(ok), TitleCase::Unknown).is_empty(),
                "{ok}"
            );
        }
        assert!(
            hints(
                "refs.bib",
                "@misc{k, isbn = 9780521150118}\n",
                TitleCase::Unknown
            )
            .is_empty()
        );
        // The user's examples (GitLab #50).
        assert_eq!(
            one("978-3-319-11972-4 978-3-319-11973-1"),
            (
                "`isbn` holds two ISBNs".to_owned(),
                "`isbn` takes one ISBN: keep `978-3-319-11972-4` and drop the others, or move \
                 them to `note`"
                    .to_owned()
            )
        );
        assert_eq!(
            fixed(&e("978-3-319-11972-4 978-3-319-11973-1")),
            "@misc{k, isbn = {978-3-319-11972-4}}"
        );
        assert_eq!(
            one("0521150116, 9780521150118").0,
            "`isbn` holds the ISBN-10 and the ISBN-13 of one book"
        );
        assert_eq!(
            fixed(&e("0521150116, 9780521150118")),
            "@misc{k, isbn = {9780521150118}}"
        );
        assert_eq!(
            one("0-08-040236-4 (Hardcover); 0-08-040235-6 (Paperback)").0,
            "`isbn` holds two ISBNs"
        );
        assert_eq!(
            fixed(&e("0-08-040236-4 (Hardcover); 0-08-040235-6 (Paperback)")),
            "@misc{k, isbn = {0-08-040236-4}}"
        );
        assert_eq!(
            one("978-0-470-17913-0 (Hardcover)").0,
            "`isbn` holds `(Hardcover)` besides the ISBN"
        );
        assert_eq!(
            fixed(&e("978-0-470-17913-0 (Hardcover)")),
            "@misc{k, isbn = {978-0-470-17913-0}}"
        );
        let h = &hints(
            "refs.bib",
            &e("978-0-470-17913-0 (pbk.)"),
            TitleCase::Unknown,
        )[0];
        assert_eq!(
            h.fix.as_ref().unwrap().title.as_deref(),
            Some("Keep 978-0-470-17913-0")
        );
        // Two ISBNs of different books, not one book's two.
        assert_eq!(
            one("0-521-15011-6, 978-3-319-11972-4").0,
            "`isbn` holds two ISBNs"
        );
        // Check digits.
        assert_eq!(
            one("978-3-319-11972-5").0,
            "the check digit of the ISBN `978-3-319-11972-5` does not match"
        );
        assert_eq!(
            one("0-521-15011-7").0,
            "the check digit of the ISBN `0-521-15011-7` does not match"
        );
        assert!(
            hints("refs.bib", &e("978-3-319-11972-5"), TitleCase::Unknown)[0]
                .fix
                .is_none()
        );
        assert_eq!(
            one("978-3-319-1197-4").0,
            "`978-3-319-1197-4` in `isbn` is not an ISBN: it has 12 digits"
        );
        // A data error: before the capitals in titles.
        let text = "@misc{k, title = {On DNA}, isbn = {9780521150118 (pbk.)}}\n";
        let h = hints("refs.bib", text, TitleCase::Sentence);
        assert!(!h[0].minor && h[1].minor);
    }

    #[test]
    fn bst_styles() {
        let plain = "FUNCTION {format.title}\n{ title empty$\n    { \"\" }\n    \
                     { title \"t\" change.case$ }\n  if$\n}\n";
        assert_eq!(bst_title_case(plain), TitleCase::Sentence);
        // babelbib's own function.
        let babel = "{ title \"t\" language.change.case titlefont }";
        assert_eq!(bst_title_case(babel), TitleCase::Sentence);
        // Commented out, or applied to another field.
        let kept = "FUNCTION {format.title}\n{ title\n%%  { \"t\" change.case$ }\n  \
                    \"title\" bibinfo.check\n}\nFUNCTION {format.edition}\n\
                    { edition \"l\" change.case$ }\nFUNCTION {x}{ type \"t\" change.case$ }\n";
        assert_eq!(bst_title_case(kept), TitleCase::AsWritten);
    }

    #[test]
    fn after_a_build_only_what_the_tools_do_not_report() {
        let text = "@book{d, title = {T}\n@misc{a, publisher = Springer, month = {May}}\n\
                    @misc{a, doi = {doi:10.1/x}}\n";
        let m: Vec<String> = hints_after_build("refs.bib", text, TitleCase::Sentence)
            .into_iter()
            .map(|h| h.message)
            .collect();
        assert_eq!(
            m,
            ["the month `{May}` as text", "the DOI is given as `doi:`"]
        );
    }

    #[test]
    fn iso_dates() {
        for d in [
            "2020",
            "2020-03",
            "2020-03-14",
            "2019/2020",
            "2020/",
            "2020-03-14/2020-03-16",
            "2020?",
        ] {
            assert!(is_iso_date(d), "{d}");
        }
        for d in ["20", "March 2020", "2020-3", "14.03.2020"] {
            assert!(!is_iso_date(d), "{d}");
        }
    }

    /// A backslash does not escape a brace or a quote, for BibTeX and for
    /// biber.
    #[test]
    fn a_backslash_before_a_delimiter() {
        let e = |title: &str| format!("@misc{{k, title = {title}, month = {{January}}}}\n");
        for title in ["{C:\\}", "\"C:\\\"", "{\\{a}}"] {
            assert_eq!(messages(&e(title)), messages(&e("{T}")), "{title}");
        }
        assert_eq!(messages(&e("{T}")).len(), 1);
    }
}
