//! EPUB output: the package, and the text in it.

use std::collections::{BTreeMap, HashSet};
use std::process::Command;

use crate::html_output::fresh_dir;

/// The files of the EPUB publication of document `tex`, by name, and the
/// name of the first.
fn epub(name: &str, tex: &str) -> (BTreeMap<String, Vec<u8>>, String) {
    let dir = fresh_dir(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.tex"), tex).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=epub", "a.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .env("SOURCE_DATE_EPOCH", "1700000000")
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("a.epub"))
        .unwrap_or_else(|_| panic!("no EPUB:\n{}", String::from_utf8_lossy(&out.stderr)));
    let _ = std::fs::remove_dir_all(&dir);
    // The first entry is stored, its name right after its header.
    assert_eq!(&data[30..38], b"mimetype");
    assert_eq!(&data[38..58], b"application/epub+zip");
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let first = files[0].0.clone();
    (files.into_iter().collect(), first)
}

const TEX: &str = r"\documentclass[twocolumn]{article}
\usepackage{hyperref}
\hypersetup{pdfauthor={Ada Example}}
\title{On Examples}
\begin{document}
\maketitle
\tableofcontents
\section{First}\label{sec:first}
Text with a note\footnote{The note.} and $x^2$, see Section~\ref{sec:second}
and \href{https://example.org/a b}{a site}, \href{run:other.pdf}{a file}.
\subsection{Below}
A line\\broken.
\clearpage
\section{Second}\label{sec:second}
Back to \ref{sec:first} and \hyperlink{nowhere}{nowhere}.
\end{document}
";

/// Each file is well-formed and listed, each link leads somewhere, and the
/// contents, the pages, the notes and the formulas are marked as such.
#[test]
fn epub_package() {
    let (files, first) = epub("epubpackage", TEX);
    assert_eq!(first, "mimetype");
    let text = |name: &str| String::from_utf8(files[name].clone()).unwrap();
    let opf = text("EPUB/package.opf");
    let package = roxmltree::Document::parse(&opf).unwrap();
    let listed: HashSet<String> = package
        .descendants()
        .filter(|n| n.has_tag_name(("http://www.idpf.org/2007/opf", "item")))
        .map(|n| format!("EPUB/{}", n.attribute("href").unwrap()))
        .collect();
    let mut ids = HashSet::new();
    let mut links = Vec::new();
    for name in files.keys() {
        if name.starts_with("EPUB/") && !name.ends_with(".opf") {
            assert!(listed.contains(name), "{name}: {opf}");
        }
        let Some(file) = name.strip_prefix("EPUB/").filter(|n| n.ends_with(".xhtml")) else {
            continue;
        };
        let xml = text(name);
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        let doc = roxmltree::Document::parse_with_options(&xml, options).expect(name);
        for n in doc.descendants() {
            if let Some(id) = n.attribute("id") {
                assert!(ids.insert(format!("{file}#{id}")), "{file}#{id} twice");
            }
            match n.attribute("href") {
                Some(to) if to.starts_with('#') => links.push(format!("{file}{to}")),
                Some(to) if to.contains(".xhtml") => links.push(to.to_owned()),
                Some(to) if to.contains(':') => assert_eq!(to, "https://example.org/a%20b"),
                _ => {}
            }
        }
    }
    assert!(links.len() > 8, "{links:?}");
    for l in &links {
        assert!(ids.contains(l), "{l}: {ids:?}");
    }
    for part in [
        "<dc:title>On Examples</dc:title>",
        "<dc:creator>Ada Example</dc:creator>",
        "<dc:identifier id=\"id\">urn:uuid:",
        "<meta property=\"dcterms:modified\">2023-11-14T22:13:20Z</meta>",
        "properties=\"mathml\"",
    ] {
        assert!(opf.contains(part), "{part}: {opf}");
    }
    let nav = text("EPUB/nav.xhtml");
    // The subsection in its section, and the two pages.
    assert!(
        nav.contains(">1 First</a>\n<ol>\n<li><a href=\"text-002.xhtml#"),
        "{nav}"
    );
    assert_eq!(nav.matches("#retex-page-").count(), 2, "{nav}");
    let all: String = (1..=3)
        .map(|k| text(&format!("EPUB/text-00{k}.xhtml")))
        .collect();
    assert!(all.contains("epub:type=\"footnote\""), "{all}");
    assert!(all.contains("epub:type=\"noteref\""), "{all}");
    assert!(all.contains("<msup><mi>x</mi><mn>2</mn></msup>"), "{all}");
    assert!(!all.contains("Contents"), "{all}");
    let css = text("EPUB/media/style.css");
    assert!(!css.contains("column"), "{css}");
}

/// A document without headings or a title has the name of the job, and its
/// contents lead to its text.
#[test]
fn epub_without_headings() {
    let tex = "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n";
    let (files, _) = epub("epubplain", tex);
    let nav = String::from_utf8_lossy(&files["EPUB/nav.xhtml"]).into_owned();
    assert!(
        nav.contains("<li><a href=\"text-001.xhtml\">a</a></li>"),
        "{nav}"
    );
}

/// The style sheet of the publication of document `tex`, and its text.
fn css_and_text(name: &str, tex: &str) -> (String, String) {
    let (files, _) = epub(name, tex);
    let text = files
        .iter()
        .filter(|(name, _)| name.starts_with("EPUB/text-"))
        .map(|(_, data)| String::from_utf8_lossy(data))
        .collect();
    let css = String::from_utf8_lossy(&files["EPUB/media/style.css"]).into_owned();
    (css, text)
}

/// The indent of a paragraph is always said: the style sheet of a reading
/// system may indent paragraphs.
#[test]
fn epub_paragraphs_without_indent() {
    let (css, _) = css_and_text(
        "epubindent",
        "\\documentclass{article}\n\\begin{document}\n\\begin{itemize}\\item One\\end{itemize}\n\\end{document}\n",
    );
    let reset = css.lines().find(|l| l.starts_with("p,h1,")).unwrap();
    assert!(reset.contains("text-indent:0"), "{css}");
}

/// Numbered equations are rows of a table, which reading systems without
/// flexible boxes know; those of `align` start at their margin, a part of
/// the page's width.
#[test]
fn epub_numbered_equations() {
    let (css, text) = css_and_text(
        "epubequations",
        "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\nText.\n\
         \\begin{equation} a=b \\end{equation}\n\
         \\begin{align} c&=d\\\\ e&=f+g \\end{align}\n\\end{document}\n",
    );
    assert!(css.contains(".eq{display:table;"), "{css}");
    assert!(css.contains(".eq>span{display:table-cell;"), "{css}");
    let rows: Vec<&str> = text.lines().filter(|l| l.contains(" eq row\"")).collect();
    assert_eq!(rows.len(), 2, "{text}");
    for (row, number) in rows.iter().zip(["(2)", "(3)"]) {
        assert!(row.contains("<span style=\"width:"), "{row}");
        assert!(row.contains("</math></span><span>"), "{row}");
        assert!(row.contains(number), "{row}");
    }
    assert_eq!(text.matches(" eq\"").count(), 1, "{text}");
}

/// The labels of lists that not every reading system draws are text: a
/// letter in parentheses, a dash. A label of several words is not taken
/// for a number, and a list in an item has its own kind of labels.
#[test]
fn epub_list_labels_are_text() {
    let (css, text) = css_and_text(
        "epublabels",
        "\\documentclass{article}\n\\usepackage{enumitem}\n\\begin{document}\n\
         \\begin{itemize}\n\\item One \\begin{enumerate}\\item sub\\end{enumerate}\n\
         \\item Two \\begin{itemize}\\item dash\\end{itemize}\n\\end{itemize}\nText.\n\
         \\begin{enumerate}[label=(\\alph*)]\\item Alpha\\item Beta\\end{enumerate}\nText.\n\
         \\begin{enumerate}[label=\\arabic*.\\arabic*]\\item Pair\\item Second\\end{enumerate}\n\
         \\begin{description}\\item[A longer term] Described.\n\
         \\item[2.12.1 (2026)] Version.\\end{description}\n\\end{document}\n",
    );
    assert!(!css.contains("::marker"), "{css}");
    for (label, item) in [("\u{2013}", "dash"), ("(a)", "Alpha"), ("(b)", "Beta")] {
        let label = format!("<span class=\"lb\">{label}</span>");
        let line = text.lines().find(|l| l.contains(item)).unwrap();
        assert!(line.contains(&label), "{line}");
    }
    let sub = text.lines().position(|l| l.contains(">sub<")).unwrap();
    assert!(
        text.lines().nth(sub - 1).unwrap().starts_with("<ol"),
        "{text}"
    );
    for label in ["1.1", "2.2", "A longer term", "2.12.1 (2026)"] {
        assert!(text.contains(label), "{label}: {text}");
    }
}

/// Parts are headings above the chapters, in files of their own, and the
/// contents that TeX typeset are left out with microtype too.
#[test]
fn parts_and_contents() {
    let tex = "\\documentclass{report}\\usepackage{microtype}\\begin{document}\n\
               \\tableofcontents\n\
               \\part{Beginnings}\\chapter{One}Text.\\section{Sub}More.\n\
               \\part*{Ends}\\chapter{Two}Text.\n\\end{document}\n";
    let (files, _) = epub("parts", tex);
    let text = |name: &str| String::from_utf8_lossy(&files[name]).into_owned();
    let all: Vec<String> = files
        .keys()
        .filter(|k| k.starts_with("EPUB/text-"))
        .map(|k| text(k))
        .collect();
    let of = |s: &str| all.iter().filter(|t| t.contains(s)).count();
    assert_eq!(
        (of("Beginnings"), of("Sub"), of("Two")),
        (1, 1, 1),
        "{all:?}"
    );
    let nav = text("EPUB/nav.xhtml");
    let at = |s: &str| nav.find(s).unwrap_or_else(|| panic!("no {s}: {nav}"));
    assert!(at("Part I Beginnings") < at("Chapter 1 One"), "{nav}");
    assert!(at("Chapter 1 One") < at(">Ends<"), "{nav}");
}

/// The authors are text, wide margins a part of the page's width.
#[test]
fn epub_authors_and_margins() {
    let (css, text) = css_and_text(
        "epubmargins",
        "\\documentclass{article}\\title{T}\\author{Ann One\\\\ Here \\and Bob Two \\and Cy Three}\n\
         \\begin{document}\\maketitle\n\
         \\hfill\\begin{tabular}{l}right side\\\\at\\end{tabular}\n\n\
         \\noindent\\hspace{7cm}\\begin{tabular}{l}further in\\\\at\\end{tabular}\n\n\
         \\begin{list}{}{\\leftmargin=6cm}\\item Far from the edge.\\end{list}\n\
         \\end{document}\n",
    );
    let authors = text.split("<table").next().unwrap();
    for name in ["Ann One", "Bob Two", "Cy Three"] {
        assert!(authors.contains(name), "{text}");
    }
    assert_eq!(authors.matches(" author\"").count(), 4, "{text}"); // (the date)
    assert!(text.contains("margin-left:auto;margin-right:0"), "{text}");
    assert!(text.contains("<table style=\"margin-left:57."), "{text}");
    assert!(css.contains("margin-left:4") && css.contains("%"), "{css}");
}

/// Sizes are relative to the text around them, once.
#[test]
fn epub_sizes_in_em() {
    let (css, text) = css_and_text(
        "epubem",
        "\\documentclass{article}\\begin{document}\\section{Title}\n\
         Text that is longer than the code is.\\footnote{A note.}\n\n\
         {\\small\\begin{verbatim}\nsmall code\n\\end{verbatim}}\n\\end{document}\n",
    );
    assert!(
        !css.contains("rem") && !text.contains("rem;"),
        "{css}\n{text}"
    );
    assert!(css.contains("font-size:1.4"), "{css}");
    let pre = &text[text.find("<pre").unwrap()..];
    let pre = &pre[..pre.find('>').unwrap()];
    assert!(!pre.contains("font-size"), "{pre}");
    assert!(css.contains(".footnotes{margin-top:2em}"), "{css}");
}
