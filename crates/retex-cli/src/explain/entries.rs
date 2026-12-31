//! Undefined commands in the files that index and bibliography programs
//! write from the document's entries (`.ind`, `.gls`, `.bbl`): the mistake
//! is in the entry, often `|` for `!` in an `\index`.

use std::path::Path;

use super::commands::add_package_fix;
use super::references::project_sources;
use super::source::locate;
use super::{Context, rewrite};
use retex_engine::diag::{Diagnostic, Fix};
use retex_lsp::scan::code_of;

/// Whether a program writes `file` from the document's entries.
pub(super) fn is_generated(file: &str) -> bool {
    Path::new(file)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e, "ind" | "gls" | "acr" | "nls" | "bbl"))
}

/// An `\index{entry|format}` of a source line.
#[derive(Debug, PartialEq)]
struct IndexEntry {
    /// The argument of `\index`.
    argument: String,
    /// What precedes the `|`.
    entry: String,
    /// What follows it, without the `(` or `)` of a page range.
    format: String,
    /// Whether it is the start or the end of a page range.
    range: bool,
    /// The character offset of the `|` in the line.
    bar: usize,
}

impl IndexEntry {
    /// Whether the format is the command `name`, with or without arguments.
    fn uses(&self, name: &str) -> bool {
        self.format
            .strip_prefix(name)
            .is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphabetic()))
    }

    /// The text that the index shows for the entry: its last level, after
    /// the sort key.
    fn shown(&self) -> &str {
        let last = self.entry.rsplit('!').next().unwrap_or(&self.entry);
        last.rsplit('@').next().unwrap_or(last).trim()
    }
}

/// The `\index{…|…}` (and `\index[name]{…|…}`) of `line`.
fn index_entries(line: &str) -> Vec<IndexEntry> {
    let chars: Vec<char> = code_of(line).chars().collect();
    let command: Vec<char> = "\\index".chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i..].starts_with(&command) {
            i += 1;
            continue;
        }
        i += command.len();
        if chars.get(i) == Some(&'[') {
            let Some(k) = chars[i..].iter().position(|&c| c == ']') else {
                break;
            };
            i += k + 1;
        }
        if chars.get(i) != Some(&'{') {
            continue;
        }
        let start = i + 1;
        let mut depth = 0;
        let mut bar = None;
        let mut end = None;
        let mut k = i;
        while k < chars.len() {
            match chars[k] {
                // `"|` is a bar of the entry's text; `\{` is no brace.
                '"' | '\\' => k += 1,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(k);
                        break;
                    }
                }
                '|' if bar.is_none() => bar = Some(k),
                _ => {}
            }
            k += 1;
        }
        let Some(end) = end else { break };
        i = end;
        let Some(bar) = bar else { continue };
        let text = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
        let format = text(bar + 1, end);
        let range = format.starts_with(['(', ')']);
        out.push(IndexEntry {
            argument: text(start, end),
            entry: text(start, bar),
            format: format.trim_start_matches(['(', ')']).to_owned(),
            range,
            bar,
        });
    }
    out
}

/// The `\item` line of the entry that line `line` of an index belongs to.
fn item_line(index: &str, line: u32) -> Option<&str> {
    let before: Vec<&str> = index.lines().take(line as usize).collect();
    before.into_iter().rev().find(|l| {
        ["\\item", "\\subitem", "\\subsubitem"]
            .iter()
            .any(|c| l.trim_start().starts_with(c))
    })
}

/// Explains that `name` (`\foo`) is undefined in an index, from the `\index`
/// that asks for it; whether it was found.
pub(super) fn index_format(d: &mut Diagnostic, ctx: &Context, name: &str) -> bool {
    let bare = name.trim_start_matches('\\');
    let Some(file) = d.file.clone() else {
        return false;
    };
    if !file.ends_with(".ind") {
        return false;
    }
    let Some(item) = ctx
        .source(&file)
        .and_then(|t| item_line(&t, d.line?).map(str::to_owned))
    else {
        return false;
    };
    let mut found = Vec::new();
    for (f, text) in project_sources(ctx) {
        for (n, line) in text.lines().enumerate() {
            for e in index_entries(line) {
                if e.uses(bare) && item.contains(e.shown()) {
                    found.push((f.clone(), n as u32 + 1, e));
                }
            }
        }
    }
    let Some((source, line, e)) = found.first() else {
        return false;
    };
    rewrite(
        d,
        format!("undefined command {name}, from \\index{{{}}}", e.argument),
    );
    d.facts.retain(|(k, _)| k != "similar");
    locate(d, ctx, source, *line, e.bar + 1);
    d.notes.push(format!(
        "in \\index, the text after | names a command that formats the page number: here {name}"
    ));
    let mut places: Vec<String> = found
        .iter()
        .filter(|(f, l, _)| (f, l) != (source, line))
        .map(|(f, l, _)| format!("{f}:{l}"))
        .collect();
    places.dedup();
    if !places.is_empty() {
        d.notes.push(format!("also at {}", places.join(", ")));
    }
    if matches!(bare, "see" | "seealso") {
        d.help.push(format!(
            "{name} is defined by the makeidx package: add \\usepackage{{makeidx}} to the preamble"
        ));
        d.fixes.extend(add_package_fix(ctx, "makeidx"));
        return true;
    }
    // Words after the bar: a level of the entry was meant.
    if !e.range && !e.format.contains(['{', '\\']) {
        d.help.push(format!(
            "for a subentry, write ! instead of |: \\index{{{}!{}}}",
            e.entry, e.format
        ));
        d.fixes = vec![Fix::new(e.bar, e.bar + 1, "!").titled("Make it a subentry (!)")];
    }
    d.help.push(format!(
        "for a format of your own, define it: \\newcommand{{{name}}}[1]{{\\textbf{{#1}}}}"
    ));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_with_a_format() {
        let of = |line: &str| -> Vec<(String, String, bool)> {
            index_entries(line)
                .into_iter()
                .map(|e| (e.shown().to_owned(), e.format, e.range))
                .collect()
        };
        let e = |a: &str, b: &str, r: bool| (a.to_owned(), b.to_owned(), r);
        assert_eq!(
            of("a\\index{x|y} \\index{z} \\index[names]{p!q@\\emph{q}|see{r}}"),
            [e("x", "y", false), e("\\emph{q}", "see{r}", false)]
        );
        assert_eq!(of("\\index{x|(textbf}"), [e("x", "textbf", true)]);
        // A quoted bar, a comment, other commands, no end on the line.
        assert_eq!(of("\\index{a\"|b} % \\index{x|y}"), []);
        assert_eq!(of("\\indexname{x|y} \\index{x|y"), []);
        // Offsets are in characters.
        let e = &index_entries("é\\index{à|b}")[0];
        assert_eq!(e.bar, 9);
        assert!(e.uses("b") && !e.uses("a"));
    }

    #[test]
    fn the_item_of_a_line() {
        let ind = "\\begin{theindex}\n  \\item a, 1\n    \\subitem b, 2, \n\t\t\\x{3}\n";
        assert_eq!(item_line(ind, 4), Some("    \\subitem b, 2, "));
        assert_eq!(item_line(ind, 1), None);
    }
}
