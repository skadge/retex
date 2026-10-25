//! Style files (`.ist`): the input format (the keyword and the special
//! characters of entries) and the output format (what goes around items,
//! page lists and groups).
//!
//! A style is a list of `specifier value` pairs, in any order, with `%`
//! starting a comment. A value is a string in double quotes (`\n`, `\t`,
//! `\\` and `\"` are escapes; a string may span lines), a character in
//! single quotes, or a number. What a style does not set keeps its
//! default.

use crate::log::Log;

/// The parameters of a style.
#[derive(Debug, Clone)]
pub struct Style {
    // Input.
    pub keyword: Vec<u8>,
    pub arg_open: u8,
    pub arg_close: u8,
    pub range_open: u8,
    pub range_close: u8,
    pub level: u8,
    pub actual: u8,
    pub encap: u8,
    pub quote: u8,
    pub escape: u8,
    pub page_compositor: Vec<u8>,
    // Output.
    pub preamble: Vec<u8>,
    pub postamble: Vec<u8>,
    pub setpage_prefix: Vec<u8>,
    pub setpage_suffix: Vec<u8>,
    pub group_skip: Vec<u8>,
    pub headings_flag: i32,
    pub heading_prefix: Vec<u8>,
    pub heading_suffix: Vec<u8>,
    pub symhead_positive: Vec<u8>,
    pub symhead_negative: Vec<u8>,
    pub numhead_positive: Vec<u8>,
    pub numhead_negative: Vec<u8>,
    /// `item_0`, `item_1`, `item_2`.
    pub item: [Vec<u8>; 3],
    /// `item_01`, `item_12`: a first subitem under an item with pages.
    pub item_after: [Vec<u8>; 2],
    /// `item_x1`, `item_x2`: a first subitem under an item without pages.
    pub item_x: [Vec<u8>; 2],
    /// `delim_0`, `delim_1`, `delim_2`.
    pub delim: [Vec<u8>; 3],
    pub delim_n: Vec<u8>,
    pub delim_r: Vec<u8>,
    pub delim_t: Vec<u8>,
    pub encap_prefix: Vec<u8>,
    pub encap_infix: Vec<u8>,
    pub encap_suffix: Vec<u8>,
    /// The page types in their order: `r`, `n`, `a`, `R`, `A`.
    pub page_precedence: Vec<u8>,
    /// Whether a style file was read (without one, the built-in order is
    /// not the documented one, see [`Style::page_offset`]).
    pub page_precedence_set: bool,
    pub line_max: i32,
    pub indent_space: Vec<u8>,
    pub indent_length: i32,
    pub suffix_2p: Vec<u8>,
    pub suffix_3p: Vec<u8>,
    pub suffix_mp: Vec<u8>,
}

impl Default for Style {
    fn default() -> Self {
        let s = |v: &str| v.as_bytes().to_vec();
        Style {
            keyword: s("\\indexentry"),
            arg_open: b'{',
            arg_close: b'}',
            range_open: b'(',
            range_close: b')',
            level: b'!',
            actual: b'@',
            encap: b'|',
            quote: b'"',
            escape: b'\\',
            page_compositor: s("-"),
            preamble: s("\\begin{theindex}\n"),
            postamble: s("\n\n\\end{theindex}\n"),
            setpage_prefix: s("\n  \\setcounter{page}{"),
            setpage_suffix: s("}\n"),
            group_skip: s("\n\n  \\indexspace\n"),
            headings_flag: 0,
            heading_prefix: Vec::new(),
            heading_suffix: Vec::new(),
            symhead_positive: s("Symbols"),
            symhead_negative: s("symbols"),
            numhead_positive: s("Numbers"),
            numhead_negative: s("numbers"),
            item: [
                s("\n  \\item "),
                s("\n    \\subitem "),
                s("\n      \\subsubitem "),
            ],
            item_after: [s("\n    \\subitem "), s("\n      \\subsubitem ")],
            item_x: [s("\n    \\subitem "), s("\n      \\subsubitem ")],
            delim: [s(", "), s(", "), s(", ")],
            delim_n: s(", "),
            delim_r: s("--"),
            delim_t: Vec::new(),
            encap_prefix: s("\\"),
            encap_infix: s("{"),
            encap_suffix: s("}"),
            page_precedence: s("rnaRA"),
            page_precedence_set: false,
            line_max: 72,
            indent_space: s("\t\t"),
            indent_length: 16,
            suffix_2p: Vec::new(),
            suffix_3p: Vec::new(),
            suffix_mp: Vec::new(),
        }
    }
}

impl Style {
    /// Where the values of a page type start on the scale page numbers
    /// are compared on, or `None` if `page_precedence` leaves the type out
    /// (such page numbers are rejected).
    ///
    /// Observed: makeindex lays the types out on one scale in the order
    /// of `page_precedence`, roman and arabic numbers taking 10000 values,
    /// letters 26; so an arabic number of 10000 or more sorts with the
    /// next type. Without a style file, the order is
    /// lowercase roman, uppercase roman, arabic, lowercase alphabetic,
    /// uppercase alphabetic, but the sizes are those of the documented
    /// default `rnaRA`, position by position: arabic numbers from 26 on
    /// sort with the letters.
    pub fn page_offset(&self, kind: u8) -> Option<i32> {
        let size = |k: u8| if k == b'a' || k == b'A' { 26 } else { 10000 };
        let (order, sizes): (&[u8], Vec<i32>) = if self.page_precedence_set {
            let p = &self.page_precedence;
            (p, p.iter().map(|&k| size(k)).collect())
        } else {
            (b"rRnaA", b"rnaRA".iter().map(|&k| size(k)).collect())
        };
        // Observed: arabic numbers are accepted whatever the order, after
        // the types it names if it leaves them out.
        let pos = match order.iter().position(|&k| k == kind) {
            Some(p) => p,
            None if kind == b'n' => sizes.len(),
            None => return None,
        };
        Some(sizes[..pos].iter().fold(0i32, |a, &b| a.wrapping_add(b)))
    }
}

/// What a specifier's value is.
enum Value {
    Str,
    Char,
    Num,
}

/// The specifiers, by name.
const SPECIFIERS: &[(&str, Value)] = &[
    ("keyword", Value::Str),
    ("arg_open", Value::Char),
    ("arg_close", Value::Char),
    ("range_open", Value::Char),
    ("range_close", Value::Char),
    ("level", Value::Char),
    ("actual", Value::Char),
    ("encap", Value::Char),
    ("quote", Value::Char),
    ("escape", Value::Char),
    ("page_compositor", Value::Str),
    ("preamble", Value::Str),
    ("postamble", Value::Str),
    ("setpage_prefix", Value::Str),
    ("setpage_suffix", Value::Str),
    ("group_skip", Value::Str),
    ("headings_flag", Value::Num),
    ("heading_prefix", Value::Str),
    ("heading_suffix", Value::Str),
    ("symhead_positive", Value::Str),
    ("symhead_negative", Value::Str),
    ("numhead_positive", Value::Str),
    ("numhead_negative", Value::Str),
    ("item_0", Value::Str),
    ("item_1", Value::Str),
    ("item_2", Value::Str),
    ("item_01", Value::Str),
    ("item_x1", Value::Str),
    ("item_12", Value::Str),
    ("item_x2", Value::Str),
    ("delim_0", Value::Str),
    ("delim_1", Value::Str),
    ("delim_2", Value::Str),
    ("delim_n", Value::Str),
    ("delim_r", Value::Str),
    ("delim_t", Value::Str),
    ("encap_prefix", Value::Str),
    ("encap_infix", Value::Str),
    ("encap_suffix", Value::Str),
    ("page_precedence", Value::Str),
    ("line_max", Value::Num),
    ("indent_space", Value::Str),
    ("indent_length", Value::Num),
    ("suffix_2p", Value::Str),
    ("suffix_3p", Value::Str),
    ("suffix_mp", Value::Str),
];

/// A style file being read.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    /// Lines read, counted as makeindex counts them (see [`Reader::next`]).
    line: u32,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    /// The next byte, counting lines.
    fn next(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.pos += 1;
        if c == b'\n' {
            self.line += 1;
        }
        Some(c)
    }

    /// The next byte, not counting lines (character and number values are
    /// read so: observed in the line numbers of later errors).
    fn next_raw(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn skip_line(&mut self) {
        while let Some(c) = self.next() {
            if c == b'\n' {
                break;
            }
        }
    }
}

/// Reads a style file into `style`, reporting its errors in the
/// transcript (a parameter in error is ignored).
pub fn read(style: &mut Style, name: &str, data: &[u8], log: &mut Log) {
    log.both(format!("Scanning style file {name}").as_bytes());
    // Observed: with a style file, the page types are laid out in the
    // order of `page_precedence` (the documented default if it is not
    // set); the quirk of `Style::page_offset` is makeindex's without one.
    style.page_precedence_set = true;
    let mut r = Reader {
        data,
        pos: 0,
        line: 0,
    };
    let (mut redefined, mut ignored) = (0u32, 0u32);
    loop {
        // A specifier: a word, after white space and comments.
        let mut word = Vec::new();
        let mut c;
        loop {
            c = r.next();
            match c {
                None => break,
                Some(b'%') => r.skip_line(),
                Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'\x0b') => {}
                Some(_) => break,
            }
        }
        let Some(first) = c else { break };
        word.push(first);
        while let Some(c) = r.next() {
            if c.is_ascii_whitespace() || c == b'\x0b' {
                break;
            }
            word.push(c);
        }
        let Some((spec, kind)) = SPECIFIERS
            .iter()
            .find(|(n, _)| n.as_bytes() == word.as_slice())
        else {
            style_error(
                log,
                name,
                r.line + 1,
                &format!("Unknown specifier {}.", String::from_utf8_lossy(&word)),
            );
            ignored += 1;
            // Observed: the rest of the line goes, the next line if the
            // word ended this one.
            r.skip_line();
            continue;
        };
        let skip_rest = |r: &mut Reader| {
            if r.data.get(r.pos.wrapping_sub(1)) != Some(&b'\n') {
                r.skip_line();
            }
        };
        let ok = match kind {
            Value::Str => match read_string(&mut r) {
                Ok(v) => set_string(style, spec, v),
                Err(StrError::NoOpening) => {
                    style_error(log, name, r.line + 1, "No opening delimiter.");
                    skip_rest(&mut r);
                    false
                }
                Err(StrError::Unterminated(v)) => {
                    let msg = format!("No closing delimiter in {}.", String::from_utf8_lossy(&v));
                    style_error(log, name, r.line, &msg);
                    false
                }
            },
            Value::Char => match read_char(&mut r) {
                Ok(v) => set_char(style, spec, v),
                Err(CharError::NoOpening) => {
                    style_error(log, name, r.line + 1, "No opening delimiter.");
                    skip_rest(&mut r);
                    false
                }
                Err(CharError::Premature) => {
                    style_error(log, name, r.line + 1, "Premature closing delimiter.");
                    false
                }
                Err(CharError::NoClosing) => {
                    // Observed: reported on the line before.
                    style_error(
                        log,
                        name,
                        r.line,
                        "No closing delimiter or too many letters.",
                    );
                    false
                }
            },
            Value::Num => {
                // A number that cannot be read is undefined in makeindex
                // (observed: line_max then got 0 or kept its value from run
                // to run); 0 here.
                let n = read_number(&mut r);
                // Observed: a flag that cannot be read is neither set nor
                // ignored.
                if n.is_none() && *spec == "headings_flag" {
                    // (and its dot goes to the terminal only).
                    if !log.quiet {
                        log.term.push(b'.');
                    }
                    continue;
                }
                set_number(style, spec, n, log, name, r.line)
            }
        };
        if ok {
            redefined += 1;
            log.both(b".");
            log.set_nl();
        } else {
            ignored += 1;
        }
    }
    // Observed: checked once the file is read.
    if style.quote == style.escape {
        style_error(
            log,
            name,
            r.line,
            &format!(
                "Quote and escape symbols must be distinct (both `{}' now).",
                style.quote as char
            ),
        );
        ignored += 1;
        let d = Style::default();
        style.quote = d.quote;
        style.escape = d.escape;
    }
    log.both(format!("done ({redefined} attributes redefined, {ignored} ignored).\n").as_bytes());
}

fn style_error(log: &mut Log, file: &str, line: u32, msg: &str) {
    log.error_block(
        format!("** Input style error (file = {file}, line = {line}):\n   -- {msg}\n").as_bytes(),
    );
    log.diagnostic(
        crate::Severity::Error,
        msg.trim_end_matches('.').to_owned(),
        file,
        line,
    );
}

/// Why a string value could not be read.
enum StrError {
    NoOpening,
    /// The end of the file came first; what was read.
    Unterminated(Vec<u8>),
}

/// Why a character value could not be read.
enum CharError {
    NoOpening,
    Premature,
    NoClosing,
}

/// A string value: `"..."`, after white space.
fn read_string(r: &mut Reader) -> Result<Vec<u8>, StrError> {
    loop {
        match r.peek() {
            Some(c) if c.is_ascii_whitespace() => {
                r.next();
            }
            Some(b'"') => {
                r.next();
                break;
            }
            _ => return Err(StrError::NoOpening),
        }
    }
    let mut v = Vec::new();
    loop {
        match r.next() {
            None => return Err(StrError::Unterminated(v)),
            Some(b'"') => return Ok(v),
            Some(b'\\') => match r.next() {
                Some(b'n') => v.push(b'\n'),
                Some(b't') => v.push(b'\t'),
                Some(c) => v.push(c),
                None => return Err(StrError::Unterminated(v)),
            },
            Some(c) => v.push(c),
        }
    }
}

/// A character value: `'c'`, after white space.
fn read_char(r: &mut Reader) -> Result<u8, CharError> {
    loop {
        match r.peek() {
            Some(c) if c.is_ascii_whitespace() => {
                r.next();
            }
            Some(b'\'') => {
                r.next_raw();
                break;
            }
            _ => return Err(CharError::NoOpening),
        }
    }
    let c = match r.next_raw() {
        Some(b'\'') => return Err(CharError::Premature),
        Some(b'\\') => match r.next_raw() {
            Some(b'n') => b'\n',
            Some(b't') => b'\t',
            Some(c) => c,
            None => return Err(CharError::NoClosing),
        },
        Some(c) => c,
        None => return Err(CharError::NoClosing),
    };
    match r.next_raw() {
        Some(b'\'') => Ok(c),
        _ => Err(CharError::NoClosing),
    }
}

/// A number value, read as `scanf("%d")` reads one: white space, a sign,
/// digits; `None` if there are none.
fn read_number(r: &mut Reader) -> Option<i32> {
    while r.peek().is_some_and(|c| c.is_ascii_whitespace()) {
        r.next_raw();
    }
    let save = r.pos;
    let mut neg = false;
    if let Some(c @ (b'+' | b'-')) = r.peek() {
        neg = c == b'-';
        r.next_raw();
    }
    let mut n: i64 = 0;
    let mut digits = false;
    while let Some(c) = r.peek().filter(u8::is_ascii_digit) {
        r.next_raw();
        n = (n * 10 + i64::from(c - b'0')).min(i64::from(u32::MAX) + 1);
        digits = true;
    }
    if !digits {
        r.pos = save;
        return None;
    }
    let n = if neg { -n } else { n };
    Some(n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

fn set_string(style: &mut Style, spec: &str, v: Vec<u8>) -> bool {
    let slot = match spec {
        "keyword" => &mut style.keyword,
        "page_compositor" => &mut style.page_compositor,
        "preamble" => &mut style.preamble,
        "postamble" => &mut style.postamble,
        "setpage_prefix" => &mut style.setpage_prefix,
        "setpage_suffix" => &mut style.setpage_suffix,
        "group_skip" => &mut style.group_skip,
        "heading_prefix" => &mut style.heading_prefix,
        "heading_suffix" => &mut style.heading_suffix,
        "symhead_positive" => &mut style.symhead_positive,
        "symhead_negative" => &mut style.symhead_negative,
        "numhead_positive" => &mut style.numhead_positive,
        "numhead_negative" => &mut style.numhead_negative,
        "item_0" => &mut style.item[0],
        "item_1" => &mut style.item[1],
        "item_2" => &mut style.item[2],
        "item_01" => &mut style.item_after[0],
        "item_12" => &mut style.item_after[1],
        "item_x1" => &mut style.item_x[0],
        "item_x2" => &mut style.item_x[1],
        "delim_0" => &mut style.delim[0],
        "delim_1" => &mut style.delim[1],
        "delim_2" => &mut style.delim[2],
        "delim_n" => &mut style.delim_n,
        "delim_r" => &mut style.delim_r,
        "delim_t" => &mut style.delim_t,
        "encap_prefix" => &mut style.encap_prefix,
        "encap_infix" => &mut style.encap_infix,
        "encap_suffix" => &mut style.encap_suffix,
        "page_precedence" => &mut style.page_precedence,
        "indent_space" => &mut style.indent_space,
        "suffix_2p" => &mut style.suffix_2p,
        "suffix_3p" => &mut style.suffix_3p,
        "suffix_mp" => &mut style.suffix_mp,
        _ => return false,
    };
    *slot = v;
    true
}

fn set_char(style: &mut Style, spec: &str, c: u8) -> bool {
    match spec {
        "quote" => style.quote = c,
        "escape" => style.escape = c,
        "arg_open" => style.arg_open = c,
        "arg_close" => style.arg_close = c,
        "range_open" => style.range_open = c,
        "range_close" => style.range_close = c,
        "level" => style.level = c,
        "actual" => style.actual = c,
        "encap" => style.encap = c,
        _ => return false,
    }
    true
}

fn set_number(
    style: &mut Style,
    spec: &str,
    n: Option<i32>,
    log: &mut Log,
    file: &str,
    line: u32,
) -> bool {
    match spec {
        "headings_flag" => style.headings_flag = n.unwrap_or(style.headings_flag),
        "line_max" => {
            let n = n.unwrap_or(0);
            if n <= 0 {
                // Observed: this message has no period and no line end.
                log.error_block(
                    format!(
                        "** Input style error (file = {file}, line = {line}):\n   -- line_max must be positive (got {n})"
                    )
                    .as_bytes(),
                );
                log.clear_nl();
                log.diagnostic(
                    crate::Severity::Error,
                    format!("line_max must be positive (got {n})"),
                    file,
                    line,
                );
                return false;
            }
            style.line_max = n;
        }
        "indent_length" => {
            let n = n.unwrap_or(0);
            if n < 0 {
                log.error_block(
                    format!(
                        "** Input style error (file = {file}, line = {line}):\n   -- indent_length must be nonnegative (got {n}).\n"
                    )
                    .as_bytes(),
                );
                log.clear_nl();
                log.diagnostic(
                    crate::Severity::Error,
                    format!("indent_length must be nonnegative (got {n})"),
                    file,
                    line,
                );
                return false;
            }
            style.indent_length = n;
        }
        _ => return false,
    }
    true
}
