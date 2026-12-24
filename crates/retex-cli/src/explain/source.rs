//! Reading the document's source: lines, keys, braces and the place of a
//! message in them.

use super::Context;
use retex_engine::diag::Diagnostic;

/// The 1-based line `n` of `text`.
pub(super) fn line_of(text: &str, n: u32) -> Option<&str> {
    text.lines().nth((n as usize).checked_sub(1)?)
}

/// Points `d` at `file`, line `line` (1-based), marking the control
/// sequence or character that ends at character `end` of the line.
pub(super) fn locate(d: &mut Diagnostic, ctx: &Context, file: &str, line: u32, end: usize) {
    let Some(text) = ctx.source(file) else { return };
    let Some(src) = line_of(&text, line) else {
        return;
    };
    d.file = Some(file.to_owned());
    d.line = Some(line);
    d.source = Some(src.to_owned());
    d.column = Some(end);
}

/// The character offset just after the first `needle` in `line` at or
/// after character `from`.
pub(super) fn find_after(line: &str, needle: &str, from: usize) -> Option<usize> {
    let start = line.char_indices().nth(from).map_or(line.len(), |(i, _)| i);
    let i = line[start..].find(needle)? + start;
    Some(line[..i].chars().count() + needle.chars().count())
}

/// Where `key` ends in `line` as an argument of a command (`{key}`, or
/// in a list: `{a,key}`), else anywhere: a short key is often part of
/// another word.
pub(super) fn find_key(line: &str, key: &str) -> Option<usize> {
    for (before, after) in [("{", "}"), ("{", ","), (",", "}"), (",", ","), (" ", "}")] {
        if let Some(end) = find_after(line, &format!("{before}{key}{after}"), 0) {
            return Some(end - after.chars().count());
        }
    }
    find_after(line, key, 0)
}

/// The first line (from `from`, 1-based) of `file` containing `needle`,
/// and the character offset after it.
pub(super) fn find_line(text: &str, needle: &str, from: u32) -> Option<(u32, usize)> {
    text.lines()
        .enumerate()
        .skip((from as usize).saturating_sub(1))
        .find_map(|(i, l)| Some((i as u32 + 1, find_after(l, needle, 0)?)))
}

/// The control sequence ending at character `end` of the diagnostic's
/// source line (the one the error marker points at).
pub(super) fn marked_cs(d: &Diagnostic) -> Option<String> {
    let chars: Vec<char> = d.source.as_ref()?.chars().collect();
    let end = d.column?.min(chars.len());
    let mut start = end;
    while start > 0 && chars[start - 1].is_alphabetic() {
        start -= 1;
    }
    (start > 0 && chars[start - 1] == '\\' && start < end)
        .then(|| chars[start - 1..end].iter().collect())
}

/// A position in a source file: 1-based line, 0-based character column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pos {
    pub(super) line: u32,
    pub(super) col: usize,
}

/// An opening brace without its closing one.
#[derive(Debug)]
pub(super) struct Open {
    pub(super) at: Pos,
    /// The command whose argument the brace starts, as `\name`.
    pub(super) command: Option<String>,
}

/// Scans `text` up to `until` (or the end) and returns the braces still
/// open there, outermost first. Comments, escaped braces and `\verb`
/// are skipped.
pub(super) fn open_braces(text: &str, until: Option<Pos>) -> Vec<Open> {
    let mut stack: Vec<Open> = Vec::new();
    // The characters of each line, for looking back at the command.
    let lines: Vec<Vec<char>> = text.lines().map(|l| l.chars().collect()).collect();
    let mut verbatim: Option<String> = None;
    for (n, chars) in lines.iter().enumerate() {
        let line = n as u32 + 1;
        if let Some(end) = &verbatim {
            if chars.iter().collect::<String>().contains(end.as_str()) {
                verbatim = None;
            }
            continue;
        }
        let mut i = 0;
        while i < chars.len() {
            let here = Pos { line, col: i };
            if until.is_some_and(|u| (here.line, here.col) >= (u.line, u.col)) {
                return stack;
            }
            match chars[i] {
                '%' => break,
                '\\' => {
                    let mut j = i + 1;
                    while j < chars.len() && chars[j].is_ascii_alphabetic() {
                        j += 1;
                    }
                    let name: String = chars[i + 1..j].iter().collect();
                    if name == "verb" && j < chars.len() {
                        let delim = chars[j];
                        let close = chars[j + 1..].iter().position(|&c| c == delim);
                        i = close.map_or(chars.len(), |k| j + 2 + k);
                        continue;
                    }
                    if name == "begin" {
                        let rest: String = chars[j..].iter().collect();
                        for env in ["verbatim", "lstlisting", "minted", "comment"] {
                            if rest.starts_with(&format!("{{{env}")) {
                                verbatim = Some(format!("\\end{{{env}"));
                            }
                        }
                        if verbatim.is_some() {
                            break;
                        }
                    }
                    i = if j == i + 1 { i + 2 } else { j };
                    continue;
                }
                '{' => stack.push(Open {
                    at: here,
                    command: command_before(&lines, n, i),
                }),
                '}' => {
                    stack.pop();
                }
                _ => {}
            }
            i += 1;
        }
    }
    stack
}

/// The command whose argument starts with the `{` at `lines[n][i]`: looks
/// back over earlier arguments (`{…}`, `[…]`) and spaces on the line.
pub(super) fn command_before(lines: &[Vec<char>], n: usize, i: usize) -> Option<String> {
    let chars = &lines[n];
    let mut k = i;
    loop {
        while k > 0 && chars[k - 1] == ' ' {
            k -= 1;
        }
        if k == 0 {
            return None;
        }
        match chars[k - 1] {
            c @ ('}' | ']') => {
                let open = if c == '}' { '{' } else { '[' };
                let mut depth = 0;
                let mut j = k;
                loop {
                    if j == 0 {
                        return None;
                    }
                    j -= 1;
                    if chars[j] == c {
                        depth += 1;
                    } else if chars[j] == open {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                k = j;
            }
            c if c.is_ascii_alphabetic() || c == '*' => {
                let end = k;
                if chars[k - 1] == '*' {
                    k -= 1;
                }
                while k > 0 && chars[k - 1].is_ascii_alphabetic() {
                    k -= 1;
                }
                return (k > 0 && chars[k - 1] == '\\').then(|| chars[k - 1..end].iter().collect());
            }
            _ => return None,
        }
    }
}
