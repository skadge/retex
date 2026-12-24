//! Over- and underfull boxes.

use super::source::{find_after, line_of, locate};
use super::{Context, State, loaded, rewrite};
use retex_engine::diag::Diagnostic;
use retex_lsp::scan::code_of;

/// What TeX's box warnings say.
struct BoxWarning<'a> {
    /// `Overfull` or `Underfull`.
    pub(super) kind: &'a str,
    /// The amount in pt (too wide), or the badness.
    pub(super) amount: f64,
    /// The first and last lines of the paragraph.
    pub(super) lines: Option<(u32, u32)>,
    /// Where: `in paragraph at lines …`, `detected at line …`, ….
    pub(super) place: &'a str,
}

/// Parses TeX's "Overfull \hbox (…) in paragraph at lines a--b".
fn box_warning(message: &str) -> Option<BoxWarning<'_>> {
    let (kind, rest) = message.split_once(" \\hbox (")?;
    if kind != "Overfull" && kind != "Underfull" {
        return None;
    }
    let amount: f64 = rest
        .trim_start_matches("badness ")
        .split(['p', ')'])
        .next()?
        .parse()
        .ok()?;
    let (_, place) = rest.split_once(") ")?;
    let lines = place.rsplit_once("lines ").and_then(|(_, r)| {
        let (a, b) = r.split_once("--")?;
        Some((a.parse().ok()?, b.parse().ok()?))
    });
    Some(BoxWarning {
        kind,
        amount,
        lines,
        place,
    })
}

/// Shortens `text` around `word` for a note.
fn excerpt(text: &str, word: Option<&str>) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 70 {
        return text.to_owned();
    }
    let at = word
        .and_then(|w| text.find(w))
        .map_or(0, |i| text[..i].chars().count());
    let start = at.saturating_sub(40);
    let end = (start + 70).min(chars.len());
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        chars[start..end].iter().collect::<String>(),
        if end < chars.len() { "…" } else { "" }
    )
}

/// Points `d` at the first occurrence of `word` (or its start) in lines
/// `from..=to` of its file.
fn locate_word(d: &mut Diagnostic, ctx: &Context, from: u32, to: u32, word: &str) {
    let Some(file) = d.file.clone() else { return };
    let Some(text) = ctx.source(&file) else {
        return;
    };
    let probe: String = word.chars().take(12).collect();
    if probe.trim().is_empty() {
        return;
    }
    for n in from..=to {
        if let Some(src) = line_of(&text, n)
            && let Some(end) = find_after(src, &probe, 0)
        {
            let start = end - probe.chars().count();
            locate(d, ctx, &file, n, start + 1);
            return;
        }
    }
}

/// Points `d` at the first of `commands` found in lines `from..=to`.
fn locate_command(d: &mut Diagnostic, ctx: &Context, from: u32, to: u32, commands: &[&str]) {
    let Some(file) = d.file.clone() else { return };
    let Some(text) = ctx.source(&file) else {
        return;
    };
    for n in from..=to {
        if let Some(src) = line_of(&text, n)
            && let Some(end) = commands.iter().find_map(|c| {
                find_after(src, c, 0)
                    .map(|e| e - c.chars().count() + c.find('{').unwrap_or(c.len()))
            })
        {
            locate(d, ctx, &file, n, end);
            return;
        }
    }
}

/// Whether `word` looks like a URL or a file path.
fn is_url_like(word: &str) -> bool {
    word.contains("://") || word.starts_with("www.") || word.matches('/').count() >= 2
}

/// Rewrites over- and underfull hbox warnings.
pub(super) fn boxes(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(BoxWarning {
        kind,
        amount,
        lines,
        place,
    }) = box_warning(&d.message)
    else {
        return false;
    };
    let in_paragraph = place.starts_with("in paragraph");
    let in_alignment = place.starts_with("in alignment");
    let text = d.fact("text").unwrap_or("").to_owned();
    let overflow = d.fact("overflow").map(str::to_owned);
    let is_box = d.fact("overflow_box").is_some();
    let width: Option<f64> = d.fact("width").and_then(|w| w.parse().ok());
    // A box as wide as the line that the paragraph's indent pushes out.
    let indent: Option<f64> = d
        .fact("indent")
        .and_then(|w| w.parse().ok())
        .filter(|i: &f64| is_box && amount <= i + 0.05);
    let indent_help = |d: &mut Diagnostic, what: &str, i: f64| {
        d.notes.push(format!(
            "the {what} is as wide as the line and starts after the paragraph's indent ({i:.1}pt)"
        ));
        d.help
            .push("start the paragraph with \\noindent, or make it narrower".to_owned());
    };
    let (from, to) = lines.unwrap_or((d.line.unwrap_or(0), d.line.unwrap_or(0)));
    let facts = vec![
        (
            "box".to_owned(),
            if kind == "Overfull" {
                "overfull"
            } else {
                "stretched"
            }
            .to_owned(),
        ),
        ("paragraph".to_owned(), format!("{from}-{to}")),
    ];
    let done = |d: &mut Diagnostic| {
        if in_paragraph {
            d.facts.extend(facts.clone());
        }
        true
    };
    if kind == "Overfull" {
        let pt = format!("{amount:.1}pt");
        if in_alignment {
            rewrite(d, format!("table wider than the text by {pt}"));
            d.help.push(
                "let long cells wrap with p{width} columns (or tabularx's X columns), use a \
                 smaller font (\\small), or scale the table with \\resizebox{\\linewidth}{!}{…}"
                    .to_owned(),
            );
            return done(d);
        }
        let table = is_box
            && d.file
                .as_ref()
                .and_then(|f| ctx.source(f))
                .is_some_and(|t| {
                    (from..=to).any(|n| {
                        line_of(&t, n).is_some_and(|l| {
                            l.contains("\\begin{tabular")
                                || l.contains("\\end{tabular")
                                || l.contains("tblr}")
                                || l.contains("&")
                        })
                    })
                });
        if table {
            rewrite(d, format!("table wider than the text by {pt}"));
            locate_command(d, ctx, from, to, &["\\begin{tabular", "\\begin{array}"]);
            if let Some(i) = indent {
                indent_help(d, "table", i);
                return done(d);
            }
            d.help.push(
                "let long cells wrap with p{width} columns (or tabularx's X columns), use a \
                 smaller font (\\small), or scale the table with \\resizebox{\\linewidth}{!}{…}"
                    .to_owned(),
            );
            return done(d);
        }
        match overflow
            .as_deref()
            .filter(|w| !w.trim().is_empty() && !is_box)
        {
            Some(word) => {
                rewrite(d, format!("`{word}` sticks {pt} into the margin"));
                locate_word(d, ctx, from, to, word);
                if !text.is_empty() && text != word {
                    d.notes
                        .push(format!("the line: “{}”", excerpt(&text, Some(word))));
                }
                let letters = word.chars().filter(|c| c.is_alphabetic()).count();
                if is_url_like(word) {
                    d.help.push(
                        "typeset it with \\url{…} (url or hyperref package): it can break \
                         after / and ."
                            .to_owned(),
                    );
                } else if letters >= 12
                    && word
                        .chars()
                        .all(|c| c.is_alphabetic() || ".,;:!?)".contains(c))
                {
                    let w: String = word.chars().filter(|c| c.is_alphabetic()).collect();
                    d.notes
                        .push(format!("TeX found no place to hyphenate `{w}`"));
                    d.help.push(format!(
                        "mark where it may break with \\- (e.g. {}), or once in the preamble with \
                         \\hyphenation{{…}} using hyphens",
                        hyphen_example(&w)
                    ));
                } else if word.trim_end_matches('-').contains('-') || word.contains('/') {
                    // An explicit hyphen inside the word; one at its end
                    // is TeX's own hyphenation.
                    d.help.push(
                        "TeX only breaks such words at their explicit hyphen or slash; rephrase, \
                         or allow breaks with \\slash or \\allowbreak"
                            .to_owned(),
                    );
                } else if loaded("microtype") {
                    d.help.push(
                        "microtype could not fit it; rephrase the sentence, or allow looser \
                         lines with \\setlength{\\emergencystretch}{1em} in the preamble"
                            .to_owned(),
                    );
                } else {
                    d.help.push(
                        "\\usepackage{microtype} often avoids this by adjusting the spacing; \
                         otherwise rephrase the sentence"
                            .to_owned(),
                    );
                }
            }
            None if is_box => {
                rewrite(d, format!("an image or box is {pt} wider than the line"));
                locate_command(
                    d,
                    ctx,
                    from,
                    to,
                    &[
                        "\\includegraphics",
                        "\\rule",
                        "\\makebox",
                        "\\parbox",
                        "\\begin{minipage}",
                        "\\mbox",
                        "\\fbox",
                        "\\begin{tikzpicture}",
                    ],
                );
                if let Some(w) = width {
                    d.notes.push(format!("the line is {w}pt wide"));
                }
                if let Some(i) = indent {
                    indent_help(d, "box", i);
                } else {
                    d.help.push(
                        "scale it to the line: \\includegraphics[width=\\linewidth]{…}".to_owned(),
                    );
                }
            }
            None => {
                rewrite(d, format!("a line sticks {pt} into the margin"));
                if !text.is_empty() {
                    d.notes
                        .push(format!("the line: “{}”", excerpt(&text, None)));
                }
                d.help.push(if loaded("microtype") {
                    "microtype could not fit it; rephrase, or allow looser lines with \
                     \\setlength{\\emergencystretch}{1em} in the preamble"
                        .to_owned()
                } else {
                    "\\usepackage{microtype} often avoids this; otherwise rephrase".to_owned()
                });
            }
        }
        if amount < 1.0 {
            d.notes
                .push("it is less than 1pt: barely visible".to_owned());
        }
        return done(d);
    }
    // Underfull.
    if text.trim().is_empty() {
        rewrite(d, "empty line made by `\\\\`");
        if let Some(file) = d.file.clone()
            && let Some(src) = ctx.source(&file)
            && let Some((n, end)) = empty_line_break(&src, from, to)
        {
            locate(d, ctx, &file, n, end);
        }
        d.notes.push(
            "`\\\\` twice in a row, or `\\\\` at the end of a paragraph, makes a line with \
             nothing on it"
                .to_owned(),
        );
        d.help.push(
            "for space between lines use \\medskip, \\bigskip or \\vspace{…}; for a new \
             paragraph leave a blank line instead of `\\\\`"
                .to_owned(),
        );
        return done(d);
    }
    if !in_paragraph {
        rewrite(d, "box contents are stretched");
        if !text.is_empty() {
            d.notes.push(format!("the box: “{}”", excerpt(&text, None)));
        }
        d.help
            .push("this only changes spacing; it is usually harmless".to_owned());
        return done(d);
    }
    rewrite(d, "the spaces of this line are stretched too far");
    let first = text
        .split(' ')
        .find(|w| w.chars().count() > 2)
        .unwrap_or(&text)
        .to_owned();
    locate_word(d, ctx, from, to, &first);
    d.notes
        .push(format!("the line: “{}”", excerpt(&text, None)));
    match width {
        Some(w) if w < 200.0 => {
            d.notes.push(format!("the column is only {w}pt wide"));
            d.help.push(
                "in narrow boxes and columns, \\raggedright avoids stretched lines".to_owned(),
            );
        }
        _ => {
            d.help.push(if loaded("microtype") {
                "a word that cannot be hyphenated, or a `\\\\` or \\linebreak that breaks the \
                 line early, often causes this"
                    .to_owned()
            } else {
                "a word that cannot be hyphenated, or a `\\\\` or \\linebreak that breaks the \
                 line early, often causes this; \\usepackage{microtype} also helps"
                    .to_owned()
            });
        }
    }
    done(d)
}

/// A hyphenation example for a long word: a `\-` every few letters.
fn hyphen_example(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let mut s = String::new();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && i % 5 == 0 && chars.len() - i > 2 {
            s.push_str("\\-");
        }
        s.push(*c);
    }
    s
}

/// The `\\` that makes an empty line in lines `from..=to`: one followed
/// by another `\\` or by the end of the paragraph. Returns its line and the
/// character offset after it.
fn empty_line_break(text: &str, from: u32, to: u32) -> Option<(u32, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut prev_break = false;
    for n in from..=to.max(from) {
        let l = code_of(lines.get((n as usize).checked_sub(1)?)?);
        let trimmed = l.trim();
        if trimmed.is_empty() {
            if prev_break {
                // `\\` at the end of a paragraph.
                let pl = lines[n as usize - 2];
                return Some((
                    n - 1,
                    pl.rfind("\\\\").map_or(0, |i| pl[..i].chars().count() + 2),
                ));
            }
            continue;
        }
        if prev_break && trimmed.starts_with("\\\\") {
            let i = l.find("\\\\").unwrap_or(0);
            return Some((n, l[..i].chars().count() + 2));
        }
        if let Some(i) = l.find("\\\\\\\\") {
            return Some((n, l[..i].chars().count() + 4));
        }
        prev_break = trimmed.ends_with("\\\\");
    }
    None
}
