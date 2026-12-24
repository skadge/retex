//! PDF strings, and pages with too much on them.

use super::source::{find_after, line_of, locate};
use super::{Context, State, rewrite};
use retex_engine::diag::Diagnostic;

/// hyperref's "Token not allowed in a PDF string".
pub(super) fn pdf_strings(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(rest) = d.message.strip_prefix("Token not allowed in a PDF string") else {
        return false;
    };
    let tok = rest
        .split_once("removing `")
        .and_then(|(_, t)| t.strip_suffix('\''))
        .unwrap_or("")
        .to_owned();
    rewrite(
        d,
        "a title contains commands that cannot go into the PDF bookmarks",
    );
    if let (Some(file), Some(line)) = (d.file.clone(), d.line)
        && let Some(text) = ctx.source(&file)
        && let Some(src) = line_of(&text, line)
        && let Some(end) = [
            "\\section",
            "\\subsection",
            "\\chapter",
            "\\title",
            "\\begin{frame}",
            "\\frametitle",
            "\\part",
            "\\caption",
        ]
        .iter()
        .find_map(|c| find_after(src, c, 0))
    {
        locate(d, ctx, &file, line, end);
    }
    d.notes
        .push(format!("hyperref leaves out of the bookmark text: `{tok}`"));
    d.help.push(
        "give the bookmarks a plain-text version: \\texorpdfstring{<as typeset>}{<plain text>}, \
         e.g. \\section{The \\texorpdfstring{$\\alpha$}{alpha} case}"
            .to_owned(),
    );
    d.facts.push(("pdfstring_token".to_owned(), tok));
    true
}

/// Whether the document is a Beamer presentation.
pub(super) fn is_beamer(ctx: &Context) -> bool {
    ctx.main_file()
        .and_then(|f| ctx.source(&f))
        .is_some_and(|t| {
            t.lines()
                .take(50)
                .any(|l| l.contains("\\documentclass") && l.contains("{beamer}"))
        })
}

/// The Beamer frame containing line `line` of `text`: the line of its
/// `\begin{frame}` and its title, if any.
fn frame_at(text: &str, line: u32) -> Option<(u32, Option<String>)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut n = (line as usize).min(lines.len());
    while n > 0 {
        n -= 1;
        if let Some(i) = lines[n].find("\\begin{frame}") {
            let rest = &lines[n][i + "\\begin{frame}".len()..];
            let rest = if rest.starts_with('[') {
                rest.split_once(']').map_or("", |(_, r)| r)
            } else {
                rest
            };
            let title = rest
                .strip_prefix('{')
                .and_then(|r| r.split_once('}'))
                .map(|(t, _)| t.to_owned())
                .or_else(|| {
                    lines[n..(line as usize).min(lines.len())]
                        .iter()
                        .find_map(|l| {
                            l.split_once("\\frametitle{")
                                .and_then(|(_, r)| r.split_once('}'))
                                .map(|(t, _)| t.to_owned())
                        })
                });
            return Some((n as u32 + 1, title.filter(|t| !t.trim().is_empty())));
        }
    }
    None
}

/// "Overfull \vbox": slides and pages too full.
pub(super) fn pages(d: &mut Diagnostic, ctx: &Context, _: &mut State) -> bool {
    let Some(rest) = d.message.strip_prefix("Overfull \\vbox (") else {
        return false;
    };
    let amount: f64 = rest
        .split("pt")
        .next()
        .and_then(|a| a.parse().ok())
        .unwrap_or(0.0);
    let pt = format!("{amount:.1}pt");
    let output = rest.contains("while \\output is active");
    let line = d.line;
    if is_beamer(ctx)
        && let (Some(file), Some(line)) = (d.file.clone(), line)
        && let Some(text) = ctx.source(&file)
        && let Some((begin, title)) = frame_at(&text, line)
    {
        rewrite(
            d,
            match &title {
                Some(t) => format!("slide “{t}” is {pt} too tall"),
                None => format!("a slide is {pt} too tall"),
            },
        );
        if let Some(src) = line_of(&text, begin)
            && let Some(end) = find_after(src, "\\begin{frame}", 0)
        {
            locate(d, ctx, &file, begin, end);
        }
        d.notes
            .push("its content runs off the bottom of the slide".to_owned());
        if amount < 1.0 {
            d.notes
                .push("by less than 1pt: barely visible, usually safe to ignore".to_owned());
        }
        d.help.push(
            "shorten it or split it into two frames; or let beamer scale it down: \
             \\begin{frame}[shrink=5] (or [allowframebreaks] to continue on more slides)"
                .to_owned(),
        );
        return true;
    }
    if output {
        rewrite(d, format!("the page content is {pt} taller than the page"));
        let (table, image) = match (d.file.clone(), line) {
            (Some(file), Some(line)) => ctx
                .source(&file)
                .map_or((false, false), |text| tall_material(&text, line)),
            _ => (false, false),
        };
        if table && !image {
            d.help.push(
                "a table is probably taller than the page: let it continue on the next \
                 page (longtable, xltabular, or tabularray's longtblr instead of tabular), \
                 or split it into two tables"
                    .to_owned(),
            );
        } else {
            d.help.push(
                "an image or table is probably too tall: scale it, e.g. \
                 \\includegraphics[height=0.8\\textheight]{…}, or let a long table \
                 continue on the next page (longtable)"
                    .to_owned(),
            );
        }
    } else {
        rewrite(d, format!("box content is {pt} taller than the box"));
        d.help.push("a minipage or \\parbox with a fixed height holds too much: make it taller or put less in it".to_owned());
    }
    true
}

/// Whether the lines before `line` (where TeX reports a page too tall,
/// often just after what made it so) hold a table and an image.
pub(super) fn tall_material(text: &str, line: u32) -> (bool, bool) {
    let lines: Vec<&str> = text.lines().collect();
    let end = (line as usize).min(lines.len());
    let start = end.saturating_sub(400);
    let window = lines[start..end].join("\n");
    let table = [
        "\\begin{tabular",
        "\\begin{tblr",
        "\\begin{tabu",
        "\\begin{NiceTabular",
    ]
    .iter()
    .any(|t| window.contains(t));
    (table, window.contains("\\includegraphics"))
}
