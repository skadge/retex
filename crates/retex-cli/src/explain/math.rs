//! Math mode and special characters.

use super::source::{line_of, locate};
use super::{Context, State, rewrite};
use retex_engine::diag::Diagnostic;

/// Commands that only work in math mode, as found in text.
fn is_math_command(tok: &str) -> bool {
    tok.starts_with('\\') && tok.len() > 2
}

/// Rewrites "Missing $ inserted".
pub(super) fn missing_dollar(d: &mut Diagnostic, ctx: &Context, st: &mut State) -> bool {
    if d.message != "Missing $ inserted" {
        return false;
    }
    let tok = d.fact("token").unwrap_or("").to_owned();
    let math_line: Option<u32> = d.fact("math_line").and_then(|l| l.parse().ok());
    if let Some(start) = math_line {
        // In a formula, at something that cannot be in one: most often
        // the end of the paragraph, because the closing `$` is missing.
        let file = d.file.clone();
        rewrite(d, "formula not closed");
        let mut closing = "`$` (or `\\)`)";
        if let Some(f) = &file
            && let Some(text) = ctx.source(f)
            && let Some(src) = line_of(&text, start)
        {
            let opener = ["\\[", "$$", "\\(", "$"]
                .iter()
                .filter_map(|o| src.rfind(o).map(|i| (i, *o)))
                .max_by_key(|(i, o)| (*i, o.len()));
            if let Some((i, o)) = opener {
                closing = match o {
                    "\\[" => "`\\]`",
                    "$$" => "`$$` (better: write the formula as \\[ … \\])",
                    "\\(" => "`\\)`",
                    _ => closing,
                };
                st.open_display = o == "\\[" || o == "$$";
                locate(
                    d,
                    ctx,
                    f,
                    start,
                    src[..i].chars().count() + o.chars().count(),
                );
            }
        }
        match tok.as_str() {
            "\\par" | "\\end" | "" => {
                d.notes.push(format!(
                    "the formula begun on line {start} is still open at the end of the \
                     paragraph; formulas cannot contain blank lines"
                ));
                d.help
                    .push(format!("add the closing {closing} where the formula ends"));
            }
            t => {
                d.notes.push(format!("{t} cannot be used in a formula"));
                d.help.push(format!(
                    "close the formula before {t}, or check for a missing {closing}"
                ));
            }
        }
        return true;
    }
    st.opened_math = Some((d.file.clone(), d.line.unwrap_or(0)));
    match tok.as_str() {
        "_" | "^" => {
            let what = if tok == "_" {
                "subscript"
            } else {
                "superscript"
            };
            rewrite(d, format!("`{tok}` outside a formula"));
            d.notes.push(format!(
                "in text, `{tok}` is a special character: it makes a {what}, which only exists in math mode"
            ));
            if tok == "_" {
                d.help.push("write \\_ for an underscore in text (\\texttt{my\\_file.txt}, or \\path{…} from the url package for file names)".to_owned());
            } else {
                d.help
                    .push("write \\textasciicircum{} for a caret in text".to_owned());
            }
            d.help
                .push(format!("for a {what}, put it in a formula: $x{tok}{{1}}$"));
        }
        t if is_math_command(t) => {
            // The token may come from the expansion of the command the
            // source shows (\frac gives \over): name the latter.
            let shown = d
                .source
                .as_deref()
                .zip(d.column)
                .and_then(|(s, c)| last_command(s, c));
            let t = match shown {
                Some(cmd) if !d.source.as_deref().is_some_and(|s| s.contains(t)) => cmd,
                _ => t.to_owned(),
            };
            let t = t.as_str();
            rewrite(d, format!("{t} can only be used in math mode"));
            let call = d
                .source
                .as_deref()
                .zip(d.column)
                .and_then(|(s, c)| command_call(s, t, c));
            d.help.push(format!(
                "put it in a formula: ${}$ (or \\({}\\))",
                call.as_deref().unwrap_or(t),
                call.as_deref().unwrap_or(t)
            ));
        }
        _ => return false,
    }
    true
}

/// The last control word before character `col` of `line`.
fn last_command(line: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().take(col).collect();
    let i = chars.iter().rposition(|&c| c == '\\')?;
    let name: String = chars[i + 1..]
        .iter()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    (!name.is_empty()).then(|| format!("\\{name}"))
}

/// The text of the call of `cmd` (with its braced arguments) that ends
/// around character `col` of `line`.
pub(super) fn command_call(line: &str, cmd: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let name: Vec<char> = cmd.chars().collect();
    let mut start = None;
    for i in (0..=col.min(chars.len()).saturating_sub(name.len().min(col))).rev() {
        if chars[i..].starts_with(&name) {
            start = Some(i);
            break;
        }
    }
    let start = start?;
    let mut i = start + name.len();
    while i < chars.len() && chars[i] == '{' {
        let mut depth = 0;
        while i < chars.len() {
            match chars[i] {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    Some(chars[start..i].iter().collect())
}

/// Unescaped `&` and `#`.
pub(super) fn special_characters(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    if d.message == "Misplaced alignment tab character &" {
        rewrite(d, "unescaped `&`");
        d.notes.push(
            "`&` separates the columns of tabular, array, align and other alignments; \
             elsewhere it is an error"
                .to_owned(),
        );
        d.help.push("write \\& for an ampersand".to_owned());
        return true;
    }
    if d.message
        .starts_with("You can't use `macro parameter character #'")
    {
        rewrite(d, "unescaped `#`");
        d.notes
            .push("`#` stands for the arguments (#1, #2, …) in definitions of commands".to_owned());
        d.help.push("write \\# for a hash sign".to_owned());
        return true;
    }
    false
}

/// `x_1_2`, `x^2^3`.
pub(super) fn scripts(d: &mut Diagnostic, _: &Context, _: &mut State) -> bool {
    let (what, c) = match d.message.as_str() {
        "Double subscript" => ("subscript", '_'),
        "Double superscript" => ("superscript", '^'),
        _ => return false,
    };
    rewrite(d, format!("double {what}"));
    d.notes.push(format!(
        "a term can have only one {what}; `x{c}1{c}2` gives x two"
    ));
    d.help.push(format!(
        "group what belongs together: x{c}{{1{c}2}}, x{c}{{12}} or {{x{c}1}}{c}2"
    ));
    true
}
