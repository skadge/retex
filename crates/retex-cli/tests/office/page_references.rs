//! References to pages in the formats whose text has none: EPUB, HTML and
//! Markdown (TeXCraft issue #252).

use std::process::Command;

use crate::html_output::fresh_dir;

const TEX: &str = r"\documentclass{book}
\usepackage[french]{babel}
\usepackage{hyperref}
\usepackage{cleveref}
\begin{document}
\chapter{Un}
Texte\footnote{\label{fn}Ma note.} ici.
\section{Titre}\label{sec}
Un passage\label{a}.\newpage Et la fin\label{b}.
\chapter{Deux}
A : voir note~\ref{fn}, p.~\pageref{fn}.

B : voir p.~\pageref{a} \emph{et suiv.}

C : voir aussi pp.~\pageref{a}--\pageref{b} et p.~\pageref{sec}.

D : cf. \emph{supra}, p.~\pageref{a}.

E : le passage de la p.~\pageref{a} compte.

F : la \autoref{sec} (p.~\pageref{sec}) compte.

H : voir \autopageref{a}.

G : \ifdefined\retexoutput\retexoutput\else rien\fi.
\end{document}
";

/// The document in `format`: the file, or the EPUB's text.
fn output(name: &str, format: &str, args: &[&str]) -> String {
    let dir = fresh_dir(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.tex"), TEX).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .arg("-interaction=nonstopmode")
        .arg(format!("--output-format={format}"))
        .args(args)
        .arg("a.tex")
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join(format!("a.{format}")))
        .unwrap_or_else(|_| panic!("no output:\n{}", String::from_utf8_lossy(&out.stderr)));
    let _ = std::fs::remove_dir_all(&dir);
    let text = |d: Vec<u8>| String::from_utf8(d).unwrap().replace('\u{a0}', " ");
    if format != "epub" {
        return text(data);
    }
    let files = retex_odf::unzip(&data).unwrap();
    let pages = files.into_iter().filter(|(n, _)| n.contains("text-"));
    pages.map(|(_, d)| text(d)).collect()
}

#[track_caller]
fn has(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(text.contains(p), "{p}\n{text}");
    }
}

#[test]
fn epub_refers_to_places_not_to_pages() {
    let text = output("epubpagerefs", "epub", &[]);
    has(
        &text,
        &[
            "voir note <a href=\"text-001.xhtml#fn\">1</a>.</p>",
            "voir <a href=\"text-001.xhtml#a\">ici</a>.</p>",
            "voir aussi <a href=\"text-001.xhtml#a\">ici</a> et <a href=\"text-001.xhtml#sec\">ici</a>.</p>",
            "<em>supra</em></a>.</p>",
            "le passage de la p. <a href=\"text-001.xhtml#a\">1</a> compte",
            "section 1.1</a> compte",
            "H : voir <a href=\"text-001.xhtml#a\">ici</a>.</p>",
            "epub.</p>",
        ],
    );
    assert!(!text.contains("(p."), "{text}");
    let kept = output("epubpagerefskept", "epub", &["--page-references=keep"]);
    has(
        &kept,
        &["p. <a href=\"text-001.xhtml#fn\">1</a>.</p>", "et suiv."],
    );
}

#[test]
fn html_and_markdown_refer_to_places() {
    let simple = output("htmlpagerefs", "html", &["--layout=simple"]);
    has(&simple, &["voir <a href=\"#a\">ici</a>."]);
    let accurate = output("htmlpagerefskept", "html", &[]);
    has(&accurate, &["p. <a href=\"#a\">1</a>"]);
    let md = output("mdpagerefs", "md", &[]);
    has(&md, &["voir note [1](#fn).", "voir [ici](#a)."]);
}
