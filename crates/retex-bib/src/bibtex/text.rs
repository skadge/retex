//! The string built-ins that know about TeX: `purify$`, `change.case$`,
//! `text.length$`, `text.prefix$`, `width$`, `add.period$`, and
//! `substring$`.
//!
//! A "special character" is a group at brace level 1 that starts with a
//! backslash, `{\"o}`: it counts as one character, and the control
//! sequences in it are handled by name (`\ss`, `\oe`, `\i`...). Other
//! groups at level 1 and deeper are left alone by case changes. Only ASCII
//! letters change case; other bytes are letters that do not.

use super::{is_alpha, is_numeric, is_sep, is_white};

/// The control sequences that stand for letters.
const SPECIAL_CS: &[&[u8]] = &[
    b"i", b"j", b"oe", b"OE", b"ae", b"AE", b"aa", b"AA", b"o", b"O", b"l", b"L", b"ss",
];

fn is_special_cs(name: &[u8]) -> bool {
    SPECIAL_CS.contains(&name)
}

/// Scans a control sequence after its backslash at `i`: a run of letters,
/// or one other character. Returns the name and the position after it.
fn control_sequence(s: &[u8], i: usize) -> (&[u8], usize) {
    let mut j = i;
    while j < s.len() && is_alpha(s[j]) {
        j += 1;
    }
    if j == i && j < s.len() {
        j += 1;
    }
    (&s[i..j], j)
}

/// Whether a special character starts at `i` (a `{` at level 0 followed
/// by a backslash).
fn special_at(s: &[u8], i: usize, level: u32) -> bool {
    level == 0 && s[i] == b'{' && s.get(i + 1) == Some(&b'\\')
}

/// The position after the group that starts at `i` (a `{`), or the end.
fn group_end(s: &[u8], i: usize) -> usize {
    let mut level = 0u32;
    let mut j = i;
    while j < s.len() {
        match s[j] {
            b'{' => level += 1,
            b'}' => {
                level = level.saturating_sub(1);
                if level == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
        j += 1;
    }
    j
}

/// `purify$`: letters and digits are kept, white space, hyphens and ties
/// become spaces, other characters go; in special characters, control
/// sequences go but those standing for letters, which leave their name.
pub(super) fn purify(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut level = 0u32;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if special_at(s, i, level) {
            level = 1;
            i += 1;
            while i < s.len() && level > 0 {
                match s[i] {
                    b'\\' => {
                        let (name, j) = control_sequence(s, i + 1);
                        match name {
                            b"aa" | b"AA" => out.push(name[0]),
                            _ if is_special_cs(name) => out.extend_from_slice(name),
                            _ => {}
                        }
                        i = j;
                        continue;
                    }
                    b'{' => level += 1,
                    b'}' => level -= 1,
                    c if is_alpha(c) || is_numeric(c) => out.push(c),
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        match c {
            b'{' => level += 1,
            b'}' => level = level.saturating_sub(1),
            c if is_white(c) || is_sep(c) => out.push(b' '),
            c if is_alpha(c) || is_numeric(c) => out.push(c),
            _ => {}
        }
        i += 1;
    }
    out
}

/// The conversions of `change.case$`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    /// `t`: lower case but the first character and the first after a
    /// colon and white space.
    Title,
    /// `l`.
    Lower,
    /// `u`.
    Upper,
}

/// `change.case$`.
pub(super) fn change_case(s: &[u8], mode: Case) -> Vec<u8> {
    let conv = |c: u8| match mode {
        Case::Upper => c.to_ascii_uppercase(),
        _ => c.to_ascii_lowercase(),
    };
    let mut out = Vec::with_capacity(s.len());
    let mut level = 0u32;
    let mut prev_colon = false;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if special_at(s, i, level) {
            let keep = mode == Case::Title && (i == 0 || (prev_colon && is_white(s[i - 1])));
            let end = group_end(s, i);
            if keep {
                out.extend_from_slice(&s[i..end]);
            } else {
                // Inside: control sequences by name, the rest converted.
                let mut j = i;
                let mut lvl = 0u32;
                while j < end {
                    match s[j] {
                        b'\\' => {
                            let (name, k) = control_sequence(s, j + 1);
                            out.extend_from_slice(&special_cs_case(name, mode));
                            j = k;
                            continue;
                        }
                        b'{' => lvl += 1,
                        b'}' => lvl = lvl.saturating_sub(1),
                        _ => {}
                    }
                    out.push(if s[j] == b'{' || s[j] == b'}' {
                        s[j]
                    } else {
                        conv(s[j])
                    });
                    j += 1;
                }
                let _ = lvl;
            }
            prev_colon = false;
            i = end;
            continue;
        }
        match c {
            b'{' => {
                level += 1;
                out.push(c);
                prev_colon = false;
            }
            b'}' => {
                level = level.saturating_sub(1);
                out.push(c);
            }
            _ if level > 0 => out.push(c),
            _ => {
                let keep = mode == Case::Title && (i == 0 || (prev_colon && is_white(s[i - 1])));
                out.push(if keep { c } else { conv(c) });
                if c == b':' {
                    prev_colon = true;
                } else if !is_white(c) {
                    prev_colon = false;
                }
            }
        }
        i += 1;
    }
    out
}

/// A control sequence in a special character (with its backslash),
/// case-changed: those standing for letters change, others do not; in
/// upper case `\i`, `\j` and `\ss` become plain `I`, `J` and `SS`.
fn special_cs_case(name: &[u8], mode: Case) -> Vec<u8> {
    let mut out = vec![b'\\'];
    if !is_special_cs(name) {
        out.extend_from_slice(name);
        return out;
    }
    match mode {
        Case::Upper => match name {
            b"i" | b"j" | b"ss" => return name.to_ascii_uppercase(),
            _ => out.extend(name.to_ascii_uppercase()),
        },
        _ => out.extend(name.to_ascii_lowercase()),
    }
    out
}

/// `text.length$`: characters but braces, a special character counting
/// as one.
pub(super) fn text_length(s: &[u8]) -> i32 {
    let mut n = 0;
    let mut level = 0u32;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        i += 1;
        match c {
            b'{' => {
                level += 1;
                if level == 1 && s.get(i) == Some(&b'\\') {
                    while i < s.len() && level > 0 {
                        match s[i] {
                            b'{' => level += 1,
                            b'}' => level -= 1,
                            _ => {}
                        }
                        i += 1;
                    }
                    n += 1;
                }
            }
            b'}' => level = level.saturating_sub(1),
            _ => n += 1,
        }
    }
    n
}

/// `text.prefix$`: the first `n` text characters, with the braces left
/// open closed.
pub(super) fn text_prefix(s: &[u8], n: i32) -> Vec<u8> {
    let mut count = 0;
    let mut level = 0u32;
    let mut i = 0;
    while i < s.len() && count < n {
        let c = s[i];
        i += 1;
        match c {
            b'{' => {
                level += 1;
                if level == 1 && s.get(i) == Some(&b'\\') {
                    while i < s.len() && level > 0 {
                        match s[i] {
                            b'{' => level += 1,
                            b'}' => level -= 1,
                            _ => {}
                        }
                        i += 1;
                    }
                    count += 1;
                }
            }
            b'}' => level = level.saturating_sub(1),
            _ => count += 1,
        }
    }
    let mut out = s[..i].to_vec();
    out.extend(std::iter::repeat_n(b'}', level as usize));
    out
}

/// Widths of the characters of cmr10 in hundredths of a point (BibTeX's
/// table: the printable ASCII characters).
fn char_width(c: u8) -> i32 {
    const PRINTABLE: [i32; 95] = [
        // ' ' ! " # $ % & ' ( ) * + , - . /
        278, 278, 500, 833, 500, 833, 778, 278, 389, 389, 500, 778, 278, 333, 278, 500,
        // 0-9
        500, 500, 500, 500, 500, 500, 500, 500, 500, 500, // : ; < = > ? @
        278, 278, 278, 778, 472, 472, 778, // A-Z
        750, 708, 722, 764, 681, 653, 785, 750, 361, 514, 778, 625, 917, 750, 778, 681, 778, 736,
        556, 722, 750, 750, 1028, 750, 750, 611, // [ \ ] ^ _ `
        278, 500, 278, 500, 278, 278, // a-z
        500, 556, 444, 556, 444, 306, 500, 556, 278, 306, 528, 278, 833, 556, 500, 556, 528, 392,
        394, 389, 556, 528, 722, 528, 528, 444, // { | } ~
        500, 1000, 500, 500,
    ];
    match c {
        32..=126 => PRINTABLE[usize::from(c - 32)],
        _ => 0,
    }
}

/// The width of a control sequence standing for a letter (0 for others).
fn cs_width(name: &[u8]) -> i32 {
    match name {
        b"ss" => 500,
        b"ae" => 722,
        b"oe" => 778,
        b"AE" => 903,
        b"OE" => 1014,
        _ if is_special_cs(name) => char_width(name[0]),
        _ => 0,
    }
}

/// `width$`.
pub(super) fn width(s: &[u8]) -> i32 {
    let mut w = 0;
    let mut level = 0u32;
    let mut i = 0;
    while i < s.len() {
        if special_at(s, i, level) {
            level = 1;
            i += 1;
            while i < s.len() && level > 0 {
                match s[i] {
                    b'\\' => {
                        let (name, j) = control_sequence(s, i + 1);
                        w += cs_width(name);
                        i = j;
                        continue;
                    }
                    b'{' => level += 1,
                    b'}' => level -= 1,
                    c if is_white(c) => {}
                    c => w += char_width(c),
                }
                i += 1;
            }
            continue;
        }
        match s[i] {
            b'{' => level += 1,
            b'}' => level = level.saturating_sub(1),
            _ => {}
        }
        w += char_width(s[i]);
        i += 1;
    }
    w
}

/// `add.period$`: a period unless the last character but closing braces
/// is a period, a question mark or an exclamation mark.
pub(super) fn add_period(s: &[u8]) -> Vec<u8> {
    if s.is_empty() {
        return Vec::new();
    }
    let last = s.iter().rev().find(|&&c| c != b'}');
    let mut out = s.to_vec();
    if !matches!(last, Some(b'.' | b'?' | b'!')) {
        out.push(b'.');
    }
    out
}

/// `substring$`: `len` bytes from `start` (1-based; from the end when
/// negative).
pub(super) fn substring(s: &[u8], start: i32, len: i32) -> Vec<u8> {
    let n = s.len() as i64;
    let (start, len) = (i64::from(start), i64::from(len));
    if len <= 0 || start == 0 || start.abs() > n {
        return Vec::new();
    }
    if start > 0 {
        let b = start - 1;
        let e = (b + len).min(n);
        s[b as usize..e as usize].to_vec()
    } else {
        let e = n + start + 1;
        let b = (e - len).max(0);
        s[b as usize..e as usize].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purify_special_characters() {
        assert_eq!(
            purify(br#"{\"O}ttinger-Smith, J.~R."#),
            b"Ottinger Smith J R"
        );
        assert_eq!(purify(br"{\ss}e {\relax Ch}"), b"sse Ch");
    }

    #[test]
    fn substring_from_both_ends() {
        assert_eq!(substring(b"abcde", 2, 3), b"bcd");
        assert_eq!(substring(b"abcde", -1, 2), b"de");
        assert_eq!(substring(b"abcde", -2, 9), b"abcd");
        assert_eq!(substring(b"abcde", 6, 1), b"");
    }

    #[test]
    fn widths_of_cmr10() {
        assert_eq!(width(b"a b"), 1334);
        assert_eq!(width(b"a\tb"), 1056);
        assert_eq!(width(br#"{\"o}"#), 500);
        assert_eq!(width(br"{\AE}"), 903);
        assert_eq!(width(b"{a}"), 1500);
    }
}
