//! Presenting diagnostics in the default output mode.
//!
//! Errors and warnings are shown like a compiler's: a headline, the source
//! location with the line and a marker, and a short help text. The full
//! TeX transcript is still written to the log file.

use std::io::{IsTerminal, Write};

use retex_engine::diag::{Diagnostic, Severity};

/// Terminal styles.
struct Style {
    color: bool,
}

impl Style {
    fn new() -> Self {
        Style {
            color: std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
        }
    }

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_owned()
        }
    }
}

/// The span to mark in `source`: the control sequence ending at `column`,
/// or the character before it.
fn marker(source: &str, column: usize) -> (usize, usize) {
    let chars: Vec<char> = source.chars().collect();
    let end = column.min(chars.len());
    if end == 0 {
        return (0, 1);
    }
    let mut start = end;
    while start > 0 && chars[start - 1].is_alphabetic() {
        start -= 1;
    }
    if start > 0 && chars[start - 1] == '\\' && start < end {
        (start - 1, end - start + 1)
    } else {
        (end - 1, 1)
    }
}

/// Writes one diagnostic.
fn write_one(out: &mut impl Write, s: &Style, d: &Diagnostic) {
    let head = match d.severity {
        Severity::Error => s.paint("1;31", "error"),
        Severity::Warning => s.paint("1;33", "warning"),
    };
    let origin = d
        .origin
        .as_ref()
        .map(|o| format!(" ({o})"))
        .unwrap_or_default();
    let message = d
        .message
        .strip_prefix("LaTeX Error: ")
        .unwrap_or(&d.message);
    let _ = writeln!(out, "{head}{origin}: {}", s.paint("1", message));
    if let Some(file) = &d.file {
        let line = d.line.map(|l| format!(":{l}")).unwrap_or_default();
        let col = match (&d.source, d.column) {
            (Some(src), Some(c)) => format!(":{}", marker(src, c).0 + 1),
            _ => String::new(),
        };
        let _ = writeln!(out, "  {} {file}{line}{col}", s.paint("1;34", "-->"));
        if let (Some(src), Some(c), Some(l)) = (&d.source, d.column, d.line) {
            let n = l.to_string();
            let pad = " ".repeat(n.len());
            let (start, len) = marker(src, c);
            let _ = writeln!(out, "{pad} {}", s.paint("1;34", "|"));
            let _ = writeln!(
                out,
                "{} {} {}",
                s.paint("1;34", &n),
                s.paint("1;34", "|"),
                src.trim_end()
            );
            let _ = writeln!(
                out,
                "{pad} {} {}{}",
                s.paint("1;34", "|"),
                " ".repeat(start),
                s.paint("1;31", &"^".repeat(len))
            );
        }
    }
    let width = text_width();
    for n in &d.notes {
        for (i, l) in wrap(n, width.saturating_sub(10)).iter().enumerate() {
            let lead = if i == 0 {
                s.paint("1;36", "= note:")
            } else {
                "       ".to_owned()
            };
            let _ = writeln!(out, "  {lead} {l}");
        }
    }
    // Help: a block marked by a bar, its first line headed `help:`.
    let bar = s.paint("1;33", "│");
    for (k, h) in d.help.iter().enumerate() {
        for (i, l) in wrap(h, width.saturating_sub(12)).iter().enumerate() {
            let lead = if k == 0 && i == 0 {
                format!("{} ", s.paint("1;33", "help:"))
            } else {
                "      ".to_owned()
            };
            let _ = writeln!(out, "  {bar} {lead}{l}");
        }
    }
    let _ = writeln!(out);
}

/// The width to wrap notes and help at: the terminal's (`COLUMNS`), at
/// most 100.
fn text_width() -> usize {
    std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(100usize)
        .clamp(40, 100)
}

/// `text` broken into lines of at most `width` characters, at spaces.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    lines.push(cur);
    lines
}

/// The errors shown at terminal prompts: (message, file, line).
static SHOWN: std::sync::Mutex<std::collections::BTreeSet<ErrorKey>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// An error's message, file and line.
type ErrorKey = (String, Option<String>, Option<u32>);

/// The prompt hook of an interactive run: shows the diagnostics recorded
/// since the last prompt, then what the terminal is waiting for.
pub fn before_prompt(diagnostics: &[Diagnostic], prompt: &str) -> bool {
    let s = Style::new();
    let mut out = std::io::stderr().lock();
    let mut shown = crate::explain::explain(diagnostics, &crate::explain::Context::current());
    // Errors already shown at an earlier prompt are not shown again.
    {
        let mut seen = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        shown.retain(|d| {
            let key = (d.message.clone(), d.file.clone(), d.line);
            d.severity != Severity::Error || seen.insert(key)
        });
    }
    for d in &shown {
        write_one(&mut out, &s, d);
    }
    let error_shown = shown.iter().any(|d| d.severity == Severity::Error);
    if prompt.is_empty() && !error_shown {
        // The error repeats one already reported: no need to ask.
        return false;
    }
    if prompt.is_empty() {
        let _ = writeln!(
            out,
            "  {} press Enter to continue, X to stop, H for TeX's own help, I<text> to insert <text>",
            s.paint("1;36", "=")
        );
    } else {
        let _ = write!(out, "{prompt}");
    }
    let _ = out.flush();
    true
}

/// Writes all diagnostics and the summary line to stderr.
pub fn present(
    diagnostics: &[Diagnostic],
    shown: usize,
    output: Option<&(String, u32, u64)>,
    log: &str,
    seconds: f64,
    passes: u32,
) {
    let s = Style::new();
    let mut out = std::io::stderr().lock();
    // Those shown at a terminal prompt are only counted.
    let ctx = crate::explain::Context::current();
    let shown = shown.min(diagnostics.len());
    let before = crate::explain::explain(&diagnostics[..shown], &ctx);
    let explained = crate::explain::explain(&diagnostics[shown..], &ctx);
    for d in &explained {
        write_one(&mut out, &s, d);
    }
    // The run ended at a question asked on the terminal (in nonstop mode).
    if diagnostics.iter().any(|d| {
        d.message == "Emergency stop"
            && d.help
                .iter()
                .any(|h| h.contains("cannot \\read from terminal"))
    }) {
        let _ = writeln!(
            out,
            "{}: the run stopped after the last error, where TeX asked a question on the \
             terminal; fix the error, or run retex in a terminal to answer it",
            s.paint("1;31", "retex")
        );
    }
    let all = || before.iter().chain(&explained);
    let errors = all().filter(|d| d.severity == Severity::Error).count();
    let warnings = all().count() - errors;
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let wrote = match output {
        Some((name, pages, bytes)) => format!(
            "wrote {name} ({}, {} KB)",
            plural(*pages as usize, "page"),
            bytes.div_ceil(1024)
        ),
        None => "no output".to_owned(),
    };
    let status = if errors > 0 {
        s.paint("1;31", "retex")
    } else {
        s.paint("1;32", "retex")
    };
    let _ = writeln!(
        out,
        "{status}: {wrote} in {seconds:.2} s, {}; {}, {} (details in {log})",
        if passes == 1 {
            "1 pass".to_owned()
        } else {
            format!("{passes} passes")
        },
        plural(errors, "error"),
        plural(warnings, "warning"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers() {
        assert_eq!(marker("Some text \\foo bar", 14), (10, 4));
        assert_eq!(marker("x $a^", 5), (4, 1));
        assert_eq!(marker("", 0), (0, 1));
    }

    #[test]
    fn rendering_without_color() {
        let mut d = Diagnostic::new(Severity::Error, "Undefined control sequence \\foo");
        d.file = Some("./f.tex".into());
        d.line = Some(12);
        d.source = Some("Some text \\foo bar".into());
        d.column = Some(14);
        d.help = vec!["did you mean \\fo?".into()];
        let mut out = Vec::new();
        write_one(&mut out, &Style { color: false }, &d);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "error: Undefined control sequence \\foo\n  --> ./f.tex:12:11\n   |\n12 | Some \
             text \\foo bar\n   |           ^^^^\n  │ help: did you mean \\fo?\n\n"
        );
    }
}
