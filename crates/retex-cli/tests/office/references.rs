//! Cross-references as fields of the word processors: references to
//! footnotes, pages, and the numbers of headings, captions, equations,
//! theorems and list items.

use crate::docx_output::docx;
use crate::flow_output::markdown;
use crate::odt_output::odt_content;
use crate::text;

const DOC: &str = r"\documentclass{article}
\newtheorem{thm}{Theorem}
\begin{document}
\section{One}\label{sec}
Text\footnote{First, before note~\ref{fn}.}
and more.\footnote{Second.\label{fn}}
{\renewcommand\thefootnote{\fnsymbol{footnote}}\footnote[2]{Dagger.\label{dag}}}
\begin{equation}a=b\label{eq}\end{equation}
\begin{thm}\label{thm}A theorem.\end{thm}
\begin{figure}[h]Pic\caption{A picture}\label{fig}\end{figure}
\begin{enumerate}\item First\label{it}\item Second\begin{enumerate}\item\label{in}Inner\end{enumerate}\end{enumerate}

\noindent Notes \ref{fn} and \ref{dag}, pages \pageref{fn} and \pageref{sec},
section \ref{sec}, equation \ref{eq}, theorem \ref{thm}, figure \ref{fig},
items \ref{it} and \ref{in}, missing \ref{none}.
\end{document}
";

/// The text of `content` from `from` to the end of the paragraph.
fn after(content: &str, from: &str) -> String {
    let content = content.replace("<text:s text:c=\"1\"/>", " ");
    let start = content.find(from).unwrap_or_else(|| panic!("no {from}"));
    let rest = &content[start..];
    rest[..rest.find("</text:p>").unwrap_or(rest.len())].to_owned()
}

#[test]
fn odt_references_are_fields() {
    let content = odt_content("reffields", DOC);
    let line = after(&content, "Notes ");
    let field = |element: &str, format: &str, name: &str, shown: &str| {
        let format = match format {
            "" => String::new(),
            f => format!(" text:reference-format=\"{f}\""),
        };
        let end = element.split(' ').next().unwrap();
        let field =
            format!("<text:{element}{format} text:ref-name=\"{name}\">{shown}</text:{end}>");
        assert!(line.contains(&field), "no {field} in\n{line}");
    };
    let note = "note-ref text:note-class=\"footnote\"";
    field(note, "text", "ftn1", "2");
    field(note, "text", "ftn2", "\u{2020}");
    field(note, "", "ftn1", "1");
    field("bookmark-ref", "", "sec", "1");
    for name in ["sec", "eq", "thm", "fig"] {
        field("bookmark-ref", "text", &format!("{name}:number"), "1");
        let start = format!("<text:bookmark-start text:name=\"{name}:number\"/>");
        assert_eq!(content.matches(&start).count(), 1, "{name}\n{content}");
        let end = format!("<text:bookmark-end text:name=\"{name}:number\"/>");
        assert_eq!(content.matches(&end).count(), 1, "{name}");
    }
    field("bookmark-ref", "number", "it", "1");
    // The number of an inner item is not that of its label: a link.
    assert!(line.contains("xlink:href=\"#in\""), "{line}");
    // (A footnote's reference to the next one.)
    assert!(after(&content, "First, before").contains("text:ref-name=\"ftn1\">2<"));
}

#[test]
fn docx_references_are_fields() {
    let files = docx("reffields", DOC, &[]);
    let document = text(&files, "word/document.xml");
    for code in [
        "NOTEREF ftn1 \\h",
        "PAGEREF ftn1 \\h",
        "PAGEREF sec \\h",
        "REF sec_number \\h",
        "REF eq_number \\h",
        "REF thm_number \\h",
        "REF fig_number \\h",
        "REF it \\r \\h",
    ] {
        let at = format!("<w:instrText xml:space=\"preserve\"> {code} ");
        assert_eq!(document.matches(&at).count(), 1, "{code}\n{document}");
        let name = code.split(' ').nth(1).unwrap();
        assert!(document.contains(&format!("w:name=\"{name}\"")), "{name}");
    }
    // Word has no field for a mark of the author's.
    assert!(!document.contains("NOTEREF ftn2"));
    assert!(document.contains("<w:hyperlink w:anchor=\"dag\""));
    assert!(text(&files, "word/footnotes.xml").contains(" NOTEREF ftn1 \\h "));
}

/// The links of hyperref and cleveref: the page of a section is no
/// reference to its number, nor is an entry of the contents.
#[test]
fn references_of_packages() {
    let tex = r"\documentclass{article}
\usepackage[hidelinks,linktoc=all]{hyperref}
\usepackage{cleveref}
\begin{document}
\tableofcontents
\section{Alpha}\label{sec}
Text.

\noindent See \cref{sec} on \cpageref{sec}, \autoref{sec}, \nameref{sec}.
\end{document}
";
    let content = odt_content("refpackages", tex);
    let line = after(&content, "See ");
    let number = "text:reference-format=\"text\" text:ref-name=\"section.1:number\">1<";
    assert_eq!(line.matches(number).count(), 2, "{line}");
    let page = "<text:bookmark-ref text:ref-name=\"section.1\">1<";
    assert!(line.contains(page), "{line}");
    assert!(line.contains(">Alpha</text:bookmark-ref>"), "{line}");
    let contents = &content[..content.find("<text:h ").unwrap()];
    assert!(!contents.contains("-ref "), "{contents}");
}

/// Formats without fields have the links, and the text once.
#[test]
fn markdown_references_are_links() {
    let md = markdown("refmd", DOC);
    assert!(
        md.contains("section [1](#sec), equation [1](#eq), theorem"),
        "{md}"
    );
    assert!(md.contains("pages [1](#fn) and [1](#sec)"), "{md}");
}

/// A label before the text of a caption does not break it.
#[test]
fn label_at_the_start_of_a_caption() {
    let tex = r"\documentclass{article}
\begin{document}
\begin{table}[h]\caption{\label{tab}A table}\centering Cell\end{table}
See table \ref{tab}.
\end{document}
";
    let content = odt_content("refcaption", tex);
    let caption = after(&content, "<text:bookmark text:name=\"tab\"/>");
    assert!(caption.ends_with(": A table"), "{caption}");
    assert!(after(&content, "See table").contains("text:ref-name=\"tab:number\">1<"));
}
