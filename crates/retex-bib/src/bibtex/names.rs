//! Names: `num.names$` and `format.name$`.
//!
//! A name list is split at the word "and" (any case) surrounded by white
//! space at brace level 0. A name is split into tokens at white space,
//! hyphens and ties at level 0, and into parts by its commas: "First von
//! Last", "von Last, First" or "von Last, Jr, First". A von token is one
//! whose first ASCII letter at level 0 (or in a special character) is
//! lower case.
//!
//! A format string's groups at level 1 hold one part letter (`f`, `v`,
//! `l`, `j`; doubled for the whole tokens, single for their first letter)
//! and text around it, output only if the part is not empty.

use super::{is_alpha, is_sep, is_white};

/// A part of a name: tokens `[start, end)` (BibTeX lets the von part
/// end at -1).
type Range = (isize, isize);

/// The `[start, end)` byte ranges of the names of a list.
fn split_names(s: &[u8]) -> Vec<(usize, usize)> {
    let mut names = Vec::new();
    let mut start = 0;
    let mut level = 0u32;
    let mut preceding_white = false;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        match c {
            b'a' | b'A' => {
                if preceding_white
                    && level == 0
                    && i + 3 < s.len()
                    && matches!(s[i + 1], b'n' | b'N')
                    && matches!(s[i + 2], b'd' | b'D')
                    && is_white(s[i + 3])
                {
                    names.push((start, i));
                    i += 3;
                    start = i;
                } else {
                    i += 1;
                }
                preceding_white = false;
                continue;
            }
            b'{' => {
                level += 1;
                preceding_white = false;
            }
            b'}' => {
                level = level.saturating_sub(1);
                preceding_white = false;
            }
            _ => preceding_white = level == 0 && is_white(c),
        }
        i += 1;
    }
    names.push((start, s.len()));
    names
}

/// `num.names$`.
pub(super) fn num_names(s: &[u8]) -> i32 {
    if s.is_empty() {
        return 0;
    }
    split_names(s).len() as i32
}

/// A name split into tokens.
struct Name {
    /// The token texts, separators left out.
    toks: Vec<Vec<u8>>,
    /// The separator before each token (`b' '`, `-`, `~` or `,`; 0 for
    /// none).
    sep_before: Vec<u8>,
    commas: usize,
    comma1: usize,
    comma2: usize,
}

fn tokenize(s: &[u8], errs: &mut Vec<Vec<u8>>, which: i32, list: &[u8]) -> Name {
    let mut name = Name {
        toks: Vec::new(),
        sep_before: Vec::new(),
        commas: 0,
        comma1: 0,
        comma2: 0,
    };
    let mut pending_sep = 0u8;
    let mut starting = true;
    let mut i = 0;
    let begin = |name: &mut Name, sep: &mut u8| {
        name.toks.push(Vec::new());
        name.sep_before.push(*sep);
        *sep = 0;
    };
    while i < s.len() {
        let c = s[i];
        match c {
            b',' => {
                if name.commas == 2 {
                    let mut m = format!("Too many commas in name {which} of \"").into_bytes();
                    m.extend_from_slice(list);
                    m.push(b'"');
                    errs.push(m);
                } else {
                    name.commas += 1;
                    if name.commas == 1 {
                        name.comma1 = name.toks.len();
                    } else {
                        name.comma2 = name.toks.len();
                    }
                    pending_sep = b',';
                }
                i += 1;
                starting = true;
            }
            b'{' => {
                if starting {
                    begin(&mut name, &mut pending_sep);
                }
                let mut level = 0u32;
                while i < s.len() {
                    let d = s[i];
                    if d == b'{' {
                        level += 1;
                    } else if d == b'}' {
                        level -= 1;
                    }
                    name.toks.last_mut().unwrap().push(d);
                    i += 1;
                    if level == 0 {
                        break;
                    }
                }
                starting = false;
            }
            b'}' => {
                if starting {
                    begin(&mut name, &mut pending_sep);
                }
                let mut m = format!("Name {which} of \"").into_bytes();
                m.extend_from_slice(list);
                m.extend_from_slice(b"\" isn't brace balanced");
                errs.push(m);
                i += 1;
                starting = false;
            }
            _ if is_white(c) => {
                if !starting {
                    pending_sep = b' ';
                }
                i += 1;
                starting = true;
            }
            _ if is_sep(c) => {
                if !starting {
                    pending_sep = c;
                }
                i += 1;
                starting = true;
            }
            _ => {
                if starting {
                    begin(&mut name, &mut pending_sep);
                }
                name.toks.last_mut().unwrap().push(c);
                i += 1;
                starting = false;
            }
        }
    }
    name
}

/// Whether a token is a von token.
fn is_von(tok: &[u8]) -> bool {
    let mut i = 0;
    while i < tok.len() {
        let c = tok[i];
        if c.is_ascii_uppercase() {
            return false;
        }
        if c.is_ascii_lowercase() {
            return true;
        }
        if c == b'{' {
            let mut level = 1u32;
            i += 1;
            if i + 1 < tok.len() && tok[i] == b'\\' {
                // A special character: by its control sequence, or by its
                // first letter.
                i += 1;
                let start = i;
                while i < tok.len() && is_alpha(tok[i]) {
                    i += 1;
                }
                match &tok[start..i] {
                    b"OE" | b"AE" | b"AA" | b"O" | b"L" => return false,
                    b"i" | b"j" | b"oe" | b"ae" | b"aa" | b"o" | b"l" | b"ss" => return true,
                    _ => {}
                }
                while i < tok.len() && level > 0 {
                    let d = tok[i];
                    if d.is_ascii_uppercase() {
                        return false;
                    }
                    if d.is_ascii_lowercase() {
                        return true;
                    }
                    if d == b'}' {
                        level -= 1;
                    } else if d == b'{' {
                        level += 1;
                    }
                    i += 1;
                }
                return false;
            }
            while i < tok.len() && level > 0 {
                if tok[i] == b'}' {
                    level -= 1;
                } else if tok[i] == b'{' {
                    level += 1;
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    false
}

/// Counts text characters of `s` up to `enough` (braces count; a special
/// character counts as one).
fn enough_text_chars(s: &[u8], enough: usize) -> bool {
    let mut n = 0;
    let mut level = 0u32;
    let mut i = 0;
    while i < s.len() && n < enough {
        let c = s[i];
        i += 1;
        if c == b'{' {
            level += 1;
            if level == 1 && i < s.len() && s[i] == b'\\' {
                i += 1;
                while i < s.len() && level > 0 {
                    if s[i] == b'}' {
                        level -= 1;
                    } else if s[i] == b'{' {
                        level += 1;
                    }
                    i += 1;
                }
            }
        } else if c == b'}' {
            level = level.saturating_sub(1);
        }
        n += 1;
    }
    n >= enough
}

/// The first letter of a token, for an abbreviated part: its first
/// letter byte, or its first special character whole.
fn first_letter(tok: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < tok.len() {
        let c = tok[i];
        if is_alpha(c) {
            out.push(c);
            return;
        }
        if c == b'{' && i + 1 < tok.len() && tok[i + 1] == b'\\' {
            let mut level = 0u32;
            while i < tok.len() {
                let d = tok[i];
                out.push(d);
                if d == b'{' {
                    level += 1;
                } else if d == b'}' {
                    level -= 1;
                    if level == 0 {
                        return;
                    }
                }
                i += 1;
            }
            return;
        }
        i += 1;
    }
}

/// `format.name$`: name `which` of `list`, formatted by `fmt`. Errors go
/// to `errs` (each a message for BibTeX's run-time warning).
pub(super) fn format_name(list: &[u8], which: i32, fmt: &[u8], errs: &mut Vec<Vec<u8>>) -> Vec<u8> {
    let names = split_names(list);
    let idx = if which >= 1 { which as usize } else { 1 };
    let Some(&(start, end)) = names.get(idx - 1) else {
        let mut m = if which == 1 {
            b"There is no name in \"".to_vec()
        } else {
            format!("There aren't {which} names in \"").into_bytes()
        };
        m.extend_from_slice(list);
        m.push(b'"');
        errs.push(m);
        return Vec::new();
    };
    // Trim white space and separators at both ends, then a comma at the
    // end.
    let mut s = &list[start..end];
    fn trim(mut s: &[u8]) -> &[u8] {
        while let [c, rest @ ..] = s
            && (is_white(*c) || is_sep(*c))
        {
            s = rest;
        }
        while let [rest @ .., c] = s
            && (is_white(*c) || is_sep(*c))
        {
            s = rest;
        }
        s
    }
    s = trim(s);
    if s.last() == Some(&b',') {
        let mut m = format!("Name {which} in \"").into_bytes();
        m.extend_from_slice(list);
        m.extend_from_slice(b"\" has a comma at the end");
        errs.push(m);
        s = trim(&s[..s.len() - 1]);
    }
    let name = tokenize(s, errs, which, list);
    let n = name.toks.len();
    // The parts, as token ranges.
    let (first, von, last, jr): (Range, Range, Range, Range);
    match name.commas {
        0 => {
            let last_end = n;
            let mut von_start = 0;
            let mut found = false;
            while von_start + 1 < last_end {
                if is_von(&name.toks[von_start]) {
                    found = true;
                    break;
                }
                von_start += 1;
            }
            let von_end = if found {
                von_end_of(&name, von_start, last_end)
            } else {
                // No von part: the last name takes the tokens joined by
                // hyphens before the last one.
                while von_start > 0 {
                    let sep = name.sep_before[von_start];
                    if !is_sep(sep) || sep == b'~' {
                        break;
                    }
                    von_start -= 1;
                }
                von_start
            };
            first = (0, von_start as isize);
            von = (von_start as isize, von_end as isize);
            last = (von_end as isize, last_end as isize);
            jr = (last_end as isize, last_end as isize);
        }
        _ => {
            let last_end = name.comma1;
            let jr_end = if name.commas == 2 {
                name.comma2
            } else {
                last_end
            };
            // With nothing before the comma, the von part ends before it
            // starts and the last name is an empty token: both are
            // written (empty), as BibTeX does.
            let von_end = if last_end == 0 {
                -1
            } else {
                von_end_of(&name, 0, last_end) as isize
            };
            von = (0, von_end);
            last = (von_end, last_end as isize);
            jr = (last_end as isize, jr_end as isize);
            first = (jr_end as isize, n as isize);
        }
    }
    format_parts(fmt, &name, first, von, last, jr)
}

/// The end of the von part starting at `von_start`: after its last von
/// token before the last token of `last_end`.
fn von_end_of(name: &Name, von_start: usize, last_end: usize) -> usize {
    let mut von_end = last_end.saturating_sub(1);
    while von_end > von_start {
        if is_von(&name.toks[von_end - 1]) {
            return von_end;
        }
        von_end -= 1;
    }
    von_end
}

fn format_parts(
    fmt: &[u8],
    name: &Name,
    first: Range,
    von: Range,
    last: Range,
    jr: Range,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < fmt.len() {
        let c = fmt[i];
        if c == b'{' {
            i += 1;
            i = format_group(fmt, i, name, [first, von, last, jr], &mut out);
        } else if c == b'}' {
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// A group of a format string from after its `{`; returns the position
/// after it.
fn format_group(
    fmt: &[u8],
    group_start: usize,
    name: &Name,
    parts: [Range; 4],
    out: &mut Vec<u8>,
) -> usize {
    // First pass: find the part letter and the end of the group.
    let mut i = group_start;
    let mut level = 1u32;
    let mut part = None;
    let mut double = false;
    let mut end_of_group = false;
    while !end_of_group && i < fmt.len() {
        let c = fmt[i];
        if is_alpha(c) && level == 1 {
            i += 1;
            if part.is_none() {
                part = match c.to_ascii_lowercase() {
                    b'f' => Some(0),
                    b'v' => Some(1),
                    b'l' => Some(2),
                    b'j' => Some(3),
                    _ => None,
                };
                if part.is_some() && i < fmt.len() && fmt[i].eq_ignore_ascii_case(&c) {
                    double = true;
                    i += 1;
                }
            }
        } else if c == b'}' {
            level -= 1;
            i += 1;
            if level == 0 {
                end_of_group = true;
            }
        } else if c == b'{' {
            level += 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    let after = i;
    let Some(p) = part else {
        // No part letter: the group's text as it is.
        if end_of_group {
            out.extend_from_slice(&fmt[group_start..after - 1]);
        }
        return after;
    };
    let (mut cur, last_tok) = parts[p];
    if cur == last_tok || !end_of_group {
        return after;
    }
    // Second pass: the output.
    let group_out = out.len();
    let mut i = group_start;
    let mut level = 1u32;
    let mut letter_done = false;
    while level > 0 && i < fmt.len() {
        let c = fmt[i];
        if is_alpha(c) && level == 1 && !letter_done {
            letter_done = true;
            i += 1;
            if double {
                i += 1;
            }
            let mut sep: Option<&[u8]> = None;
            if i < fmt.len() && fmt[i] == b'{' {
                // An explicit separator between tokens.
                let s = i + 1;
                let mut l = 1u32;
                let mut j = s;
                while j < fmt.len() && l > 0 {
                    if fmt[j] == b'{' {
                        l += 1;
                    } else if fmt[j] == b'}' {
                        l -= 1;
                    }
                    j += 1;
                }
                let e = if l == 0 { j - 1 } else { j };
                sep = Some(&fmt[s..e]);
                i = j;
            }
            while cur < last_tok {
                let tok: &[u8] = usize::try_from(cur).map_or(&[], |c| &name.toks[c]);
                if double {
                    out.extend_from_slice(tok);
                } else {
                    first_letter(tok, out);
                }
                cur += 1;
                if cur < last_tok {
                    match sep {
                        Some(s) => out.extend_from_slice(s),
                        None => {
                            if !double {
                                out.push(b'.');
                            }
                            let sc = name.sep_before[cur as usize];
                            if is_sep(sc) {
                                out.push(sc);
                            } else if cur == last_tok - 1
                                || !enough_text_chars(&out[group_out..], 3)
                            {
                                out.push(b'~');
                            } else {
                                out.push(b' ');
                            }
                        }
                    }
                }
            }
        } else if c == b'}' {
            level -= 1;
            i += 1;
            if level > 0 {
                out.push(b'}');
            }
        } else if c == b'{' {
            level += 1;
            i += 1;
            out.push(b'{');
        } else {
            out.push(c);
            i += 1;
        }
    }
    // A tie that ends the group is discretionary; a double one is one
    // tie.
    if out.len() > group_out && out.last() == Some(&b'~') {
        out.pop();
        if out.last() != Some(&b'~') {
            if enough_text_chars(&out[group_out..], 3) {
                out.push(b' ');
            } else {
                out.push(b'~');
            }
        }
    }
    after
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(list: &str, n: i32, f: &str) -> String {
        let mut errs = Vec::new();
        String::from_utf8(format_name(list.as_bytes(), n, f.as_bytes(), &mut errs)).unwrap()
    }

    #[test]
    fn plain_style_names() {
        assert_eq!(
            fmt("Donald E. Knuth", 1, "{ff~}{vv~}{ll}{, jj}"),
            "Donald~E. Knuth"
        );
        assert_eq!(
            fmt("Knuth, Donald E.", 1, "{f.~}{vv~}{ll}{, jj}"),
            "D.~E. Knuth"
        );
        assert_eq!(fmt("Ludwig van Beethoven", 1, "{vv~}{ll}"), "van Beethoven");
        assert_eq!(fmt("A and B and C", 2, "{ll}"), "B");
        assert_eq!(num_names(b"A and B and {C and D}"), 3);
    }
}
