//! Reading `.idx` files: one entry per line, `keyword{key}{page}`.
//!
//! The key has up to three levels separated by the `level` character
//! (`!`), each with a sort key and, after the `actual` character (`@`), the
//! text to print; after the `encap` character (`|`) comes the command that
//! encapsulates the page number, or the opening or closing of an explicit
//! range (`|(`, `|)`). The `quote` character (`"`) makes the next
//! character ordinary and is removed; after the `escape` character (`\`)
//! the quote is an ordinary character (`\"a` is TeX's umlaut). Braces must
//! balance, unless quoted or escaped.

use crate::Severity;
use crate::log::Log;
use crate::page::{Page, Parser};
use crate::style::Style;

/// An explicit range's opening or closing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Range {
    /// An ordinary page number.
    None,
    /// `|(`: a range starts here.
    Open,
    /// `|)`: a range ends here.
    Close,
}

/// One level of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Level {
    /// The sort key.
    pub sort: Vec<u8>,
    /// The text to print, if not the sort key.
    pub actual: Option<Vec<u8>>,
}

impl Level {
    /// What is printed.
    pub fn text(&self) -> &[u8] {
        self.actual.as_deref().unwrap_or(&self.sort)
    }
}

/// An accepted entry.
#[derive(Debug, Clone)]
pub struct Entry {
    /// One to three levels.
    pub levels: Vec<Level>,
    /// The encapsulating command, if any.
    pub encap: Option<Vec<u8>>,
    /// Whether it opens or closes a range.
    pub range: Range,
    /// The page number.
    pub page: Page,
    /// The input file (an index in the list of inputs).
    pub file: usize,
    /// The line in that file.
    pub line: u32,
}

/// The options that change how entries are read.
pub struct ScanOptions {
    /// `-c`: blanks at the ends of keys removed, runs of blanks inside
    /// made one space.
    pub compress: bool,
    /// `-g`: German umlauts sort as their two-letter forms.
    pub german: bool,
}

/// A file being read.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    /// Skips the rest of the line, unless the last character read ended
    /// it.
    fn skip_line(&mut self) {
        if self.pos > 0 && self.data[self.pos - 1] == b'\n' {
            return;
        }
        while let Some(c) = self.next() {
            if c == b'\n' {
                break;
            }
        }
    }
}

fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// Reads one input file; returns the numbers of entries accepted and
/// rejected.
#[allow(clippy::too_many_arguments)]
pub fn scan(
    name: &str,
    file: usize,
    data: &[u8],
    style: &Style,
    options: &ScanOptions,
    pages: &mut Parser,
    entries: &mut Vec<Entry>,
    log: &mut Log,
) -> (usize, usize) {
    log.both(format!("Scanning input file {name}...").as_bytes());
    let mut r = Reader { data, pos: 0 };
    let (mut accepted, mut rejected) = (0, 0);
    let mut line: u32 = 1;
    loop {
        // Skip white space between entries, counting lines.
        while let Some(c) = r.peek() {
            if c == b'\n' {
                line += 1;
            } else if !c.is_ascii_whitespace() {
                break;
            }
            r.pos += 1;
        }
        if r.peek().is_none() {
            break;
        }
        let start = r.pos;
        match entry(&mut r, style, options, pages, file, line) {
            Ok(e) => {
                entries.push(e);
                accepted += 1;
                log.tick(accepted);
            }
            Err(msg) => {
                rejected += 1;
                index_error(log, name, line, &msg);
                r.skip_line();
            }
        }
        line += data[start..r.pos].iter().filter(|&&c| c == b'\n').count() as u32;
    }
    log.both(format!("done ({accepted} entries accepted, {rejected} rejected).\n").as_bytes());
    (accepted, rejected)
}

fn index_error(log: &mut Log, file: &str, line: u32, msg: &str) {
    log.error_block(
        format!("!! Input index error (file = {file}, line = {line}):\n   -- {msg}").as_bytes(),
    );
    // Observed: this message has no line end.
    if !msg.contains("too many fields") {
        log.ilg.push(b'\n');
    }
    log.diagnostic(
        Severity::Error,
        msg.trim_end_matches('.').to_owned(),
        file,
        line,
    );
}

/// One entry, from its keyword to the end of its line.
fn entry(
    r: &mut Reader,
    style: &Style,
    options: &ScanOptions,
    pages: &mut Parser,
    file: usize,
    line: u32,
) -> Result<Entry, String> {
    // The keyword: up to the argument's opening, blanks left out.
    let mut word = vec![r.next().unwrap_or_default()];
    loop {
        match r.next() {
            None | Some(b'\n') => {
                return Err("Missing arguments -- need two (premature LFD).".into());
            }
            Some(c) if is_blank(c) => {}
            Some(c) if c == style.arg_open => break,
            Some(c) => word.push(c),
        }
    }
    if word != style.keyword {
        return Err(format!(
            "Unknown index keyword {}.",
            String::from_utf8_lossy(&word)
        ));
    }
    let key = first_argument(r, style)?;
    // The page number.
    loop {
        match r.next() {
            None | Some(b'\n') => {
                return Err("Missing arguments -- need two (premature LFD).".into());
            }
            Some(c) if is_blank(c) => {}
            Some(c) if c == style.arg_open => break,
            Some(c) => {
                return Err(format!(
                    "No opening delimiter for second argument (illegal character `{}').",
                    c as char
                ));
            }
        }
    }
    let mut page = Vec::new();
    loop {
        match r.next() {
            None | Some(b'\n') => return Err("Incomplete second argument (premature LFD).".into()),
            Some(c) if c == style.arg_close => break,
            Some(c) if is_blank(c) => {
                if page.is_empty() {
                    continue;
                }
                while r.peek().is_some_and(is_blank) {
                    r.next();
                }
                if r.peek() == Some(style.arg_close) {
                    continue;
                }
                return Err("Illegal space within numerals in second argument.".into());
            }
            Some(c) => {
                page.push(c);
                if page.len() >= 99 {
                    return Err("Second argument too long (max 99).".into());
                }
            }
        }
    }
    loop {
        match r.next() {
            None | Some(b'\n') => break,
            Some(c) if is_blank(c) => {}
            Some(c) => {
                return Err(format!(
                    "No closing delimiter for second argument (illegal character `{}').",
                    c as char
                ));
            }
        }
    }
    let (levels, encap, range) = split_key(&key, style, options)?;
    let page = pages.parse(&page, style)?;
    Ok(Entry {
        levels,
        encap,
        range,
        page,
        file,
        line,
    })
}

/// A character of the first argument: its byte, whether it can be a
/// special character (it is neither quoted nor escaped), and its position
/// in the argument (1-based).
struct Ch {
    c: u8,
    special: bool,
    pos: usize,
}

/// The first argument, up to its closing brace, with quotes resolved.
fn first_argument(r: &mut Reader, style: &Style) -> Result<Vec<Ch>, String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut pos = 0;
    let mut escaped = false;
    loop {
        let Some(c) = r.next() else {
            return Err("Incomplete first argument (premature LFD).".into());
        };
        pos += 1;
        if c == b'\n' {
            return Err("Incomplete first argument (premature LFD).".into());
        }
        if c == style.quote && !escaped {
            // The next character is ordinary; the quote goes.
            let Some(q) = r.next() else {
                return Err("Incomplete first argument (premature LFD).".into());
            };
            pos += 1;
            if q == b'\n' {
                return Err("Incomplete first argument (premature LFD).".into());
            }
            out.push(Ch {
                c: q,
                special: false,
                pos,
            });
            continue;
        }
        if !escaped {
            if c == style.arg_open {
                depth += 1;
            } else if c == style.arg_close {
                if depth == 0 {
                    return Ok(out);
                }
                depth -= 1;
            }
        }
        out.push(Ch {
            c,
            special: true,
            pos,
        });
        escaped = c == style.escape && !escaped;
    }
}

/// The levels, encapsulator and range of a first argument.
#[allow(clippy::type_complexity)]
fn split_key(
    key: &[Ch],
    style: &Style,
    options: &ScanOptions,
) -> Result<(Vec<Level>, Option<Vec<u8>>, Range), String> {
    let extra =
        |c: u8, pos: usize| format!("Extra `{}' at position {pos} of first argument.", c as char);
    let null = || "Illegal null field.".to_owned();
    // With `-c`, blanks are compressed as the argument is read: the
    // positions in messages count what is left (observed).
    let mut chars: Vec<(&Ch, usize)> = Vec::with_capacity(key.len());
    let mut pos = 0;
    let mut last_raw = 0;
    let mut prev_blank = true;
    for ch in key {
        let width = ch.pos - last_raw;
        last_raw = ch.pos;
        if options.compress && is_blank(ch.c) {
            if prev_blank {
                continue;
            }
            prev_blank = true;
        } else {
            prev_blank = false;
        }
        pos += if options.compress { width } else { 0 };
        chars.push((ch, if options.compress { pos } else { ch.pos }));
    }
    // The levels as written, checked for extra special characters first.
    let mut raw: Vec<(Vec<u8>, Option<Vec<u8>>)> = vec![(Vec::new(), None)];
    let mut encap: Option<Vec<u8>> = None;
    for (ch, pos) in chars {
        let c = ch.c;
        let special = |x: u8| ch.special && c == x;
        if let Some(e) = encap.as_mut() {
            if special(style.level) || special(style.actual) || special(style.encap) {
                return Err(extra(c, pos));
            }
            e.push(c);
            continue;
        }
        let cur = raw.last_mut().expect("a level");
        if special(style.level) {
            if raw.len() == 3 {
                return Err(extra(c, pos));
            }
            raw.push((Vec::new(), None));
        } else if special(style.actual) {
            if cur.1.is_some() {
                return Err(extra(c, pos));
            }
            cur.1 = Some(Vec::new());
        } else if special(style.encap) {
            encap = Some(Vec::new());
        } else {
            match cur.1.as_mut() {
                Some(a) => a.push(c),
                None => cur.0.push(c),
            }
        }
    }
    // A last level left empty is no level (`a!`); another empty level is
    // an error.
    if raw.len() > 1
        && raw.last().is_some_and(|(s, a)| {
            let empty = |v: &[u8]| v.iter().all(|&c| options.compress && is_blank(c));
            empty(s) && a.as_deref().is_none_or(empty)
        })
    {
        raw.pop();
    }
    let mut levels = Vec::with_capacity(raw.len());
    for (sort, actual) in raw {
        levels.push(finish_level(sort, actual, options)?);
    }
    if levels.is_empty() {
        return Err(null());
    }
    let mut range = Range::None;
    let encap = encap.and_then(|mut e| {
        if e.first() == Some(&style.range_open) {
            range = Range::Open;
            e.remove(0);
        } else if e.first() == Some(&style.range_close) {
            range = Range::Close;
            e.remove(0);
        }
        (!e.is_empty()).then_some(e)
    });
    Ok((levels, encap, range))
}

/// A level from its sort key and actual text.
fn finish_level(
    sort: Vec<u8>,
    actual: Option<Vec<u8>>,
    options: &ScanOptions,
) -> Result<Level, String> {
    let (mut sort, mut actual) = if options.compress {
        (compress(&sort), actual.map(|a| compress(&a)))
    } else {
        (sort, actual)
    };
    if actual.as_ref().is_some_and(Vec::is_empty) {
        actual = None;
    }
    if sort.is_empty() {
        return Err("Illegal null field.".into());
    }
    if options.german {
        let g = german(&sort);
        if g != sort {
            if actual.is_none() {
                actual = Some(sort);
            }
            sort = g;
        }
    }
    Ok(Level { sort, actual })
}

/// `-c`: blanks at the ends removed, runs of blanks made one space.
fn compress(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut blank = false;
    for &c in s {
        if is_blank(c) {
            blank = true;
            continue;
        }
        if blank && !out.is_empty() {
            out.push(b' ');
        }
        blank = false;
        out.push(c);
    }
    out
}

/// `-g`: `"a`, `"o`, `"u` sort as `ae`, `oe`, `ue` (either case) and `"s`
/// as `ss`.
fn german(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'"' && i + 1 < s.len() {
            let c = s[i + 1];
            let rep: Option<&[u8]> = match c {
                b'a' => Some(b"ae"),
                b'o' => Some(b"oe"),
                b'u' => Some(b"ue"),
                b'A' => Some(b"Ae"),
                b'O' => Some(b"Oe"),
                b'U' => Some(b"Ue"),
                b's' => Some(b"ss"),
                _ => None,
            };
            if let Some(rep) = rep {
                out.extend_from_slice(rep);
                i += 2;
                continue;
            }
        }
        out.push(s[i]);
        i += 1;
    }
    out
}
