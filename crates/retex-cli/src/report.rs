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

/// A help text for well-known messages, replacing TeX's (which refers to
/// TeX's own error display).
fn known_help(message: &str) -> Option<&'static str> {
    if message.starts_with("Undefined control sequence") {
        return Some(
            "this command is not defined: check its spelling, or load the package that defines it",
        );
    }
    if message.starts_with("LaTeX Error: File `") && message.ends_with("not found.") {
        return Some("the file is not installed, or not on TeX's search path");
    }
    if message.starts_with("Missing $ inserted") {
        return Some("math-only material (^, _, \\alpha, ...) must be inside $...$ or \\(...\\)");
    }
    if message.starts_with("LaTeX Error: Environment ") && message.ends_with("undefined.") {
        return Some(
            "this environment is not defined: check its name, or load the package that defines it",
        );
    }
    None
}

/// TeX help lines that carry no information outside TeX's own display.
fn useless_help(help: &[String]) -> bool {
    let joined = help.join(" ");
    joined.contains("Hercule Poirot")
        || joined.contains("See the LaTeX manual or LaTeX Companion")
        || joined.contains("Try typing  <return>")
        || joined.is_empty()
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
    for n in &d.notes {
        let _ = writeln!(out, "  {} {n}", s.paint("1;36", "= note:"));
    }
    if d.severity == Severity::Warning {
        for h in &d.help {
            let _ = writeln!(out, "  {} {h}", s.paint("1;36", "= help:"));
        }
    }
    if d.severity == Severity::Error {
        let help = match known_help(&d.message) {
            Some(h) => Some(h.to_owned()),
            None if !useless_help(&d.help) => Some(d.help.join(" ")),
            None => None,
        };
        if let Some(h) = help {
            let _ = writeln!(out, "  {} {h}", s.paint("1;36", "= help:"));
        }
    }
}

/// Writes all diagnostics and the summary line to stderr.
pub fn present(
    diagnostics: &[Diagnostic],
    output: Option<&(String, u32, u64)>,
    log: &str,
    seconds: f64,
    passes: u32,
) {
    let s = Style::new();
    let mut out = std::io::stderr().lock();
    for d in diagnostics {
        write_one(&mut out, &s, d);
    }
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = diagnostics.len() - errors;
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
        let mut out = Vec::new();
        write_one(&mut out, &Style { color: false }, &d);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "error: Undefined control sequence \\foo\n  --> ./f.tex:12:11\n   |\n12 | Some \
             text \\foo bar\n   |           ^^^^\n  = help: this command is not defined: check \
             its spelling, or load the package that defines it\n"
        );
    }
}
