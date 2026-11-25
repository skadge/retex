//! `--output-format=docx`: documents as Office Open XML text documents.
//!
//! Every package is checked for consistency (each part parses and has a
//! content type, each relationship leads to a part, each relationship id
//! a part refers to is one of its own) and for the order of the elements
//! that Word reads as sequences (`w:pPr`, `w:rPr`, `w:tblPr`, `w:tcPr`,
//! `w:sectPr`: ECMA-376 Part 1, transitional); then for what each
//! document should have.

use std::collections::HashMap;
use std::process::Command;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

const ARTICLE: &str = r"\documentclass{article}
\usepackage[english]{babel}
\usepackage{graphicx,xcolor,multirow}
\usepackage{hyperref}
\title{The Title}
\author{An Author}
\date{1 January 2026}
\begin{document}
\maketitle
\section{Introduction}\label{sec:intro}
Some text with a footnote\footnote{The footnote text.} and an inline
formula $\frac{a}{b}$, see \href{https://example.org/?a=1&b=2}{the site}.
Text in \textbf{bold}, \textit{italic}, \textcolor{red}{red} and a
raised\textsuperscript{up} word.
{\renewcommand\thefootnote{\fnsymbol{footnote}}A symbol\footnote{A note
with a symbol.}.}
\begin{itemize}
  \item One
  \item Two
  \begin{enumerate}
    \item Nested a
    \item Nested b
  \end{enumerate}
\end{itemize}
Between the lists.
\begin{enumerate}
  \item First
  \item Second
\end{enumerate}
\subsection{Details}
\begin{figure}[h]
  \centering
  \includegraphics[width=3cm]{example-image-a.png}\quad
  \includegraphics[width=2cm]{example-image-a.jpg}
  \caption{Two images.}\label{fig}
\end{figure}
See Figure~\ref{fig} and Section~\ref{sec:intro}.
\begin{table}[h]
  \centering
  \begin{tabular}{|l|r|c|}
    \hline
    Name & Value & Rows \\
    \hline\hline
    alpha & $x^2$ & \multirow{2}{*}{two} \\
    \cline{1-2}
    \multicolumn{2}{|c|}{both} & \\
    \hline
  \end{tabular}
  \caption{A table.}
\end{table}
\newpage
\section{After a page break}
Text after the break.
\end{document}
";

const TWO_COLUMNS: &str = r"\documentclass[twocolumn]{article}
\begin{document}
\section{One}
First column text, long enough to be a paragraph of a few lines in a
column of its own: the text flows from the first column to the second.
\newpage
\section{Two}
Second column text.
\end{document}
";

/// The files of the DOCX package retex makes of document `tex` (named
/// `name`), with the files `extra` beside it.
fn docx(name: &str, tex: &str, extra: &[(&str, Vec<u8>)]) -> HashMap<String, Vec<u8>> {
    let dir = std::env::temp_dir().join(format!("retex-docx{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.tex")), tex).unwrap();
    for (f, data) in extra {
        std::fs::write(dir.join(f), data).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            "--output-format=docx",
            &format!("{name}.tex"),
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join(format!("{name}.docx"))).unwrap_or_else(|_| {
        panic!(
            "no DOCX:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    assert!(!dir.join(format!("{name}.pdf")).exists());
    let _ = std::fs::remove_dir_all(&dir);
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    assert_eq!(files[0].0, "[Content_Types].xml");
    let files: HashMap<String, Vec<u8>> = files.into_iter().collect();
    check_package(&files);
    files
}

fn text(files: &HashMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(
        files
            .get(name)
            .unwrap_or_else(|| panic!("no {name}"))
            .clone(),
    )
    .unwrap()
}

/// The extension of part `name`.
fn extension(name: &str) -> String {
    name.rsplit('/')
        .next()
        .and_then(|f| f.rsplit_once('.'))
        .map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// Part `target` of a relationship of `source` (relative to the
/// source's folder).
fn resolve(source: &str, target: &str) -> String {
    let mut parts: Vec<&str> = match source.rsplit_once('/') {
        Some((d, _)) => d.split('/').collect(),
        None => Vec::new(),
    };
    for p in target.split('/') {
        match p {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// Every part has a content type and parses (XML), every relationship
/// leads to a part, every relationship id a part uses is its own, and
/// the elements Word reads in order are in order.
fn check_package(files: &HashMap<String, Vec<u8>>) {
    let types = text(files, "[Content_Types].xml");
    let types = roxmltree::Document::parse(&types).unwrap();
    let defaults: Vec<&str> = types
        .descendants()
        .filter(|n| n.has_tag_name("Default"))
        .filter_map(|n| n.attribute("Extension"))
        .collect();
    let overrides: Vec<String> = types
        .descendants()
        .filter(|n| n.has_tag_name("Override"))
        .filter_map(|n| n.attribute("PartName"))
        .map(|p| p.trim_start_matches('/').to_owned())
        .collect();
    for o in &overrides {
        assert!(files.contains_key(o), "an override for a missing part {o}");
    }
    for name in files.keys() {
        if name == "[Content_Types].xml" {
            continue;
        }
        let ext = extension(name);
        assert!(
            defaults.contains(&ext.as_str()) || overrides.contains(name),
            "{name} has no content type"
        );
        if ext == "xml" || ext == "rels" {
            let s = text(files, name);
            let doc = roxmltree::Document::parse(&s).unwrap_or_else(|e| panic!("{name}: {e}"));
            check_order(name, &doc);
        }
    }
    // The relationships of each part.
    let mut ids: HashMap<String, Vec<String>> = HashMap::new();
    for name in files.keys().filter(|n| n.ends_with(".rels")) {
        let source = {
            let (dir, file) = name.rsplit_once("_rels/").unwrap();
            format!("{dir}{}", file.trim_end_matches(".rels"))
        };
        let s = text(files, name);
        let doc = roxmltree::Document::parse(&s).unwrap();
        for r in doc.descendants().filter(|n| n.has_tag_name("Relationship")) {
            let id = r.attribute("Id").unwrap().to_owned();
            assert!(
                !ids.get(&source).is_some_and(|l| l.contains(&id)),
                "{name}: {id} twice"
            );
            ids.entry(source.clone()).or_default().push(id);
            let target = r.attribute("Target").unwrap();
            if r.attribute("TargetMode") == Some("External") {
                continue;
            }
            let part = resolve(&source, target);
            assert!(files.contains_key(&part), "{name}: {target} is not a part");
        }
    }
    assert!(text(files, "_rels/.rels").contains("Target=\"word/document.xml\""));
    for part in [
        "word/document.xml",
        "word/footnotes.xml",
        "word/numbering.xml",
        "word/fontTable.xml",
    ] {
        let Some(data) = files.get(part) else {
            continue;
        };
        let s = String::from_utf8(data.clone()).unwrap();
        let doc = roxmltree::Document::parse(&s).unwrap();
        let own = ids.get(part).cloned().unwrap_or_default();
        for n in doc.descendants().filter(|n| n.is_element()) {
            for a in n.attributes() {
                if a.namespace() == Some(R) {
                    assert!(own.contains(&a.value().to_owned()), "{part}: {}", a.value());
                }
            }
        }
    }
}

/// The children of the elements Word reads as sequences, in the order of
/// ECMA-376 Part 1 (transitional).
fn check_order(name: &str, doc: &roxmltree::Document) {
    const PPR: &[&str] = &[
        "pStyle",
        "keepNext",
        "keepLines",
        "pageBreakBefore",
        "framePr",
        "widowControl",
        "numPr",
        "suppressLineNumbers",
        "pBdr",
        "shd",
        "tabs",
        "suppressAutoHyphens",
        "kinsoku",
        "wordWrap",
        "overflowPunct",
        "topLinePunct",
        "autoSpaceDE",
        "autoSpaceDN",
        "bidi",
        "adjustRightInd",
        "snapToGrid",
        "spacing",
        "ind",
        "contextualSpacing",
        "mirrorIndents",
        "suppressOverlap",
        "jc",
        "textDirection",
        "textAlignment",
        "textboxTightWrap",
        "outlineLvl",
        "divId",
        "cnfStyle",
        "rPr",
        "sectPr",
        "pPrChange",
    ];
    const RPR: &[&str] = &[
        "rStyle",
        "rFonts",
        "b",
        "bCs",
        "i",
        "iCs",
        "caps",
        "smallCaps",
        "strike",
        "dstrike",
        "outline",
        "shadow",
        "emboss",
        "imprint",
        "noProof",
        "snapToGrid",
        "vanish",
        "webHidden",
        "color",
        "spacing",
        "w",
        "kern",
        "position",
        "sz",
        "szCs",
        "highlight",
        "u",
        "effect",
        "bdr",
        "shd",
        "fitText",
        "vertAlign",
        "rtl",
        "cs",
        "em",
        "lang",
        "eastAsianLayout",
        "specVanish",
        "oMath",
    ];
    const TBLPR: &[&str] = &[
        "tblStyle",
        "tblpPr",
        "tblOverlap",
        "bidiVisual",
        "tblStyleRowBandSize",
        "tblStyleColBandSize",
        "tblW",
        "jc",
        "tblCellSpacing",
        "tblInd",
        "tblBorders",
        "shd",
        "tblLayout",
        "tblCellMar",
        "tblLook",
        "tblCaption",
        "tblDescription",
    ];
    const TCPR: &[&str] = &[
        "cnfStyle",
        "tcW",
        "gridSpan",
        "hMerge",
        "vMerge",
        "tcBorders",
        "shd",
        "noWrap",
        "tcMar",
        "textDirection",
        "tcFitText",
        "vAlign",
        "hideMark",
    ];
    const BORDERS: &[&str] = &[
        "top", "left", "start", "bottom", "right", "end", "insideH", "insideV",
    ];
    const SECTPR: &[&str] = &[
        "headerReference",
        "footnotePr",
        "endnotePr",
        "type",
        "pgSz",
        "pgMar",
        "paperSrc",
        "pgBorders",
        "lnNumType",
        "pgNumType",
        "cols",
        "formProt",
        "vAlign",
        "noEndnote",
        "titlePg",
        "textDirection",
        "bidi",
        "rtlGutter",
        "docGrid",
        "printerSettings",
    ];
    const STYLE: &[&str] = &[
        "name",
        "aliases",
        "basedOn",
        "next",
        "link",
        "autoRedefine",
        "hidden",
        "uiPriority",
        "semiHidden",
        "unhideWhenUsed",
        "qFormat",
        "locked",
        "rsid",
        "pPr",
        "rPr",
        "tblPr",
        "trPr",
        "tcPr",
        "tblStylePr",
    ];
    const LVL: &[&str] = &[
        "start",
        "numFmt",
        "lvlRestart",
        "pStyle",
        "isLgl",
        "suff",
        "lvlText",
        "lvlPicBulletId",
        "legacy",
        "lvlJc",
        "pPr",
        "rPr",
    ];
    for n in doc.descendants().filter(|n| n.is_element()) {
        if n.tag_name().namespace() != Some(W) {
            continue;
        }
        let order = match n.tag_name().name() {
            "pPr" => PPR,
            "rPr" => RPR,
            "tblPr" => TBLPR,
            "tcPr" => TCPR,
            "tcBorders" | "tblBorders" => BORDERS,
            "sectPr" => SECTPR,
            "style" => STYLE,
            "lvl" => LVL,
            _ => continue,
        };
        let mut last = 0;
        for c in n.children().filter(|c| c.is_element()) {
            let mut child = c.tag_name().name();
            if child == "footerReference" {
                child = "headerReference";
            }
            let k = order
                .iter()
                .position(|o| *o == child)
                .unwrap_or_else(|| panic!("{name}: {child} in {}", n.tag_name().name()));
            assert!(
                k >= last,
                "{name}: {child} out of order in {}",
                n.tag_name().name()
            );
            last = k;
        }
    }
}

/// The paragraphs of `document` (`w:p` elements) with `text` in them.
fn para_with<'a>(document: &'a str, text: &str) -> &'a str {
    let i = document
        .find(text)
        .unwrap_or_else(|| panic!("no {text}: {document}"));
    let start = document[..i].rfind("<w:p>").unwrap();
    let end = i + document[i..].find("</w:p>").unwrap();
    &document[start..end]
}

#[test]
fn article_headings_lists_footnotes_tables_pictures_and_links() {
    let files = docx("article", ARTICLE, &[]);
    let document = text(&files, "word/document.xml");
    let styles = text(&files, "word/styles.xml");
    // The title page's parts and the headings have Word's built-in
    // styles, under the names Word knows them by.
    assert!(para_with(&document, ">The Title<").contains("<w:pStyle w:val=\"Title\"/>"));
    assert!(para_with(&document, ">1 Introduction<").contains("<w:pStyle w:val=\"Heading1\"/>"));
    assert!(para_with(&document, ">1.1 Details<").contains("<w:pStyle w:val=\"Heading2\"/>"));
    assert!(styles.contains("<w:name w:val=\"heading 1\"/>"));
    assert!(styles.contains("<w:outlineLvl w:val=\"1\"/>"));
    assert!(styles.contains("<w:name w:val=\"caption\"/>"));
    assert!(styles.contains("<w:name w:val=\"footnote text\"/>"));
    assert!(styles.contains("<w:lang w:val=\"en-US\"/>"));
    assert!(text(&files, "docProps/core.xml").contains("<dc:title>The Title</dc:title>"));
    // Runs: bold, italic, colour, raised text.
    assert!(document.contains("<w:b/>"));
    assert!(document.contains("<w:i/>"));
    assert!(document.contains("<w:color w:val=\"FF0000\"/>"));
    let raised = para_with(&document, ">up<");
    assert!(raised.contains("<w:position w:val=\""), "{raised}");
    // Lists: numbered paragraphs, the nested list a level below, and a
    // list (w:num) for each list.
    let numbering = text(&files, "word/numbering.xml");
    assert!(para_with(&document, ">One<").contains("<w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/>"));
    assert!(
        para_with(&document, ">Nested a<").contains("<w:ilvl w:val=\"1\"/><w:numId w:val=\"1\"/>")
    );
    assert!(para_with(&document, ">First<").contains("<w:numId w:val=\"2\"/>"));
    assert!(document.contains("<w:numPr>"));
    assert_eq!(numbering.matches("<w:num w:numId=").count(), 2);
    assert!(numbering.contains("<w:numFmt w:val=\"bullet\"/>"));
    assert!(numbering.contains("<w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/>"));
    // Footnotes: Word's numbers, and LaTeX's symbol as the mark that
    // follows the reference.
    let footnotes = text(&files, "word/footnotes.xml");
    assert!(
        para_with(&document, "Some text").contains("<w:footnoteReference w:id=\"1\"/>"),
        "{document}"
    );
    assert!(document.contains(
        "<w:footnoteReference w:customMarkFollows=\"1\" w:id=\"2\"/><w:t>\u{2020}</w:t>"
    ));
    assert!(footnotes.contains("<w:footnote w:type=\"separator\" w:id=\"-1\">"));
    assert!(footnotes.contains("<w:footnoteRef/>"));
    assert!(footnotes.contains("The footnote text."));
    assert!(footnotes.contains("<w:pStyle w:val=\"FootnoteText\"/>"));
    assert!(text(&files, "word/settings.xml").contains("<w:footnotePr>"));
    // The table: its grid, the spans, the cell spanning rows, the double
    // rule.
    let start = document.find("<w:tbl>").unwrap();
    let table = &document[start..start + document[start..].find("</w:tbl>").unwrap()];
    assert_eq!(table.matches("<w:gridCol ").count(), 3);
    assert!(table.contains("<w:gridSpan w:val=\"2\"/>"), "{table}");
    assert!(table.contains("<w:vMerge w:val=\"restart\"/>"), "{table}");
    assert!(table.contains("<w:vMerge/>"), "{table}");
    assert!(table.contains("w:val=\"double\""), "{table}");
    assert!(table.contains("<w:tblLayout w:type=\"fixed\"/>"));
    // Pictures: the images as they are, the formula an SVG picture with
    // a PNG beside it, lowered by its depth.
    let names: Vec<&String> = files.keys().collect();
    assert!(names.iter().any(|n| n.ends_with(".jpeg")), "{names:?}");
    assert!(names.iter().any(|n| n.ends_with(".svg")), "{names:?}");
    assert!(document.contains("<wp:inline "));
    assert!(document.contains("<asvg:svgBlip "));
    let formula = para_with(&document, "Some text");
    assert!(formula.contains("<w:position w:val=\"-"), "{formula}");
    assert!(formula.contains("descr=\"ab\""), "{formula}");
    // Links: to the site (a relationship), to labels (bookmarks).
    assert!(document.contains("<w:hyperlink r:id=\""));
    let rels = text(&files, "word/_rels/document.xml.rels");
    assert!(rels.contains("Target=\"https://example.org/?a=1&amp;b=2\" TargetMode=\"External\""));
    assert!(document.contains("<w:bookmarkStart w:id=\""));
    assert!(document.contains("w:name=\"fig\""));
    assert!(document.contains("<w:hyperlink w:anchor=\"fig\">"));
    // The page and its margins.
    assert!(document.contains("<w:pgSz w:w=\""));
    assert!(document.contains("<w:pgMar w:top=\""));
}

#[test]
fn a_new_page_is_a_page_break() {
    let tex = r"\documentclass{article}
\begin{document}
First page.
\newpage
Second page.
\end{document}
";
    let files = docx("pagebreak", tex, &[]);
    let document = text(&files, "word/document.xml");
    assert!(para_with(&document, "Second page.").contains("<w:pageBreakBefore/>"));
    assert!(!para_with(&document, "First page.").contains("<w:pageBreakBefore/>"));
}

/// Issue #56: `\newpage` after lines that stretched spaces spread over
/// the page is a page break too.
#[test]
fn issue_56_newpage_after_stretched_spaces() {
    let tex = "\\documentclass{article}\n\\begin{document}\n\
        Foo\\vspace*{\\stretch{1}}\\par\nFoo\\vspace*{\\stretch{1}}\\par\n\
        Foo\\vspace*{\\stretch{1}}\\par\nFoo\\vspace*{\\stretch{1}}\\par\n\
        \\newpage\nBar (should be on a new page).\n\\end{document}\n";
    let files = docx("newpage56", tex, &[]);
    let document = text(&files, "word/document.xml");
    assert!(para_with(&document, "Bar (should").contains("<w:pageBreakBefore/>"));
    assert_eq!(
        document.matches("<w:pageBreakBefore/>").count(),
        1,
        "{document}"
    );
}

#[test]
fn two_columns_are_a_section_of_two_columns() {
    let files = docx("twocol", TWO_COLUMNS, &[]);
    let document = text(&files, "word/document.xml");
    assert!(
        document.contains("<w:cols w:num=\"2\" w:space=\""),
        "{document}"
    );
    assert!(para_with(&document, ">1 One<").contains("<w:pStyle w:val=\"Heading1\"/>"));
}

/// `tests/odt/tables.tex`: one case per kind of table.
#[test]
fn tables_of_the_odt_test_document() {
    let tex = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/odt/tables.tex"
    ))
    .unwrap();
    let files = docx("tables", &tex, &[]);
    let document = text(&files, "word/document.xml");
    // A longtable's head is repeated on each page.
    assert!(document.contains("<w:tblHeader/>"), "no header rows");
    // multirow: a cell spanning rows.
    assert!(document.contains("<w:vMerge w:val=\"restart\"/>"));
    // booktabs: rules of TeX's thickness (0.8pt: 6 eighths).
    assert!(document.contains("w:val=\"single\" w:sz=\"6\""));
    // colortbl: backgrounds.
    assert!(document.contains("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\""));
    // Row heights, and two tables in a row kept apart.
    assert!(document.contains("w:hRule=\"atLeast\""));
    assert!(!document.contains("</w:tbl><w:tbl>"));
    assert!(document.matches("<w:tbl>").count() > 20);
}

/// A table of contents with hyperref, lists in a row, a nested tabular,
/// captions.
const CONTENTS: &str = r"\documentclass{article}
\usepackage{hyperref}
\begin{document}
\tableofcontents
\section{First}
Text.
\begin{enumerate}
  \item One
  \item Two
\end{enumerate}
\begin{enumerate}
  \item Again one
  \item Again two
\end{enumerate}
\section{Second}
\begin{tabular}{|l|l|}
\hline
Outer & \begin{tabular}{|c|c|}\hline in1 & in2\\\hline in3 & in4\\\hline\end{tabular}\\
\hline
Last & row\\
\hline
\end{tabular}
\begin{figure}[h]\centering\rule{2cm}{1cm}\caption{A figure.}\end{figure}
\begin{table}[h]\centering\begin{tabular}{l}x\end{tabular}\caption{A table.}\end{table}
\begin{figure}[h]\centering\rule{2cm}{1cm}\caption{Another figure.}\end{figure}
\end{document}
";

#[test]
fn contents_lists_nested_tables_and_captions() {
    let files = docx("contents", CONTENTS, &[]);
    let document = text(&files, "word/document.xml");
    // hyperref's anchor of a heading is in the heading, not in the line
    // of the table of contents before it.
    let heading = para_with(&document, "w:name=\"section_1\"");
    assert!(
        heading.contains("<w:pStyle w:val=\"Heading1\"/>"),
        "{heading}"
    );
    assert!(heading.contains(">1 First<"), "{heading}");
    // Two enumerates in a row are two lists, each from 1.
    let one = para_with(&document, ">One<");
    let again = para_with(&document, ">Again one<");
    assert!(one.contains("<w:numId w:val=\"1\"/>"), "{one}");
    assert!(again.contains("<w:numId w:val=\"2\"/>"), "{again}");
    // The nested tabular's rows are its own: the outer table has two.
    let start = document.find("<w:tbl>").unwrap();
    let outer = &document[start..];
    let inner = outer[5..].find("<w:tbl>").unwrap() + 5;
    let inner_end = inner + outer[inner..].find("</w:tbl>").unwrap() + 8;
    let end = inner_end + outer[inner_end..].find("</w:tbl>").unwrap();
    let rows =
        outer[..inner].matches("<w:tr>").count() + outer[inner_end..end].matches("<w:tr>").count();
    assert_eq!(rows, 2, "{}", &outer[..end]);
    assert_eq!(outer[inner..inner_end].matches("<w:tr>").count(), 2);
    // Caption numbers are sequence fields with their values.
    let caption = para_with(&document, ": Another figure.");
    assert!(caption.contains(" SEQ Figure \\* ARABIC "), "{caption}");
    assert!(caption.contains("<w:fldChar w:fldCharType=\"separate\"/>"));
    assert!(caption.contains(">2</w:t>"), "{caption}");
    assert!(document.contains(" SEQ Table \\* ARABIC "));
}

/// A book: chapters on right-hand pages, a drop cap, picture bullets.
const BOOK: &str = r"\documentclass{book}
\usepackage{lettrine,tikz}
\renewcommand\labelitemi{\tikz\fill[blue] (0,0) circle (2.5pt);}
\begin{document}
\chapter{One}
\lettrine{T}{his} is a paragraph with a drop cap, long enough to run over
a few lines so that the dropped letter has lines beside it, and further
still, until it ends here.
\begin{itemize}
\item A picture bullet
\item Another one
\end{itemize}
\chapter{Two}
Text of chapter two.
\end{document}
";

#[test]
fn right_hand_pages_drop_caps_picture_bullets_and_fonts() {
    let files = docx("book", BOOK, &[]);
    let document = text(&files, "word/document.xml");
    // The second chapter starts a section on the next odd page; its
    // heading has no page break of its own.
    assert_eq!(document.matches("<w:sectPr>").count(), 2, "{document}");
    let last = &document[document.rfind("<w:sectPr>").unwrap()..];
    assert!(last.contains("<w:type w:val=\"oddPage\"/>"), "{last}");
    let first = para_with(&document, "<w:sectPr>");
    assert!(!first.contains("oddPage"), "{first}");
    assert!(!para_with(&document, ">Two<").contains("<w:pageBreakBefore/>"));
    // The drop cap: its letter in a frame over two lines, the rest of the
    // paragraph after it.
    let cap = para_with(&document, ">T<");
    assert!(
        cap.contains("<w:framePr w:dropCap=\"drop\" w:lines=\"2\""),
        "{cap}"
    );
    assert!(para_with(&document, ">his<").contains("is a paragraph"));
    // The bullets: a picture (VML), the bullet character as a fallback.
    let numbering = text(&files, "word/numbering.xml");
    assert!(numbering.contains("<w:numPicBullet w:numPicBulletId=\"0\"><w:pict>"));
    assert!(numbering.contains("<w:lvlPicBulletId w:val=\"0\"/>"));
    assert!(text(&files, "word/_rels/numbering.xml.rels").contains("media/image"));
    // The fonts: embedded, obfuscated with their keys (Part 1, 17.8.1).
    let fonts = text(&files, "word/fontTable.xml");
    assert!(text(&files, "word/settings.xml").contains("<w:embedTrueTypeFonts/>"));
    let doc = roxmltree::Document::parse(&fonts).unwrap();
    let rels = text(&files, "word/_rels/fontTable.xml.rels");
    let rels = roxmltree::Document::parse(&rels).unwrap();
    let mut embedded = 0;
    for e in doc
        .descendants()
        .filter(|n| n.tag_name().name().starts_with("embed"))
    {
        let id = e.attribute((R, "id")).unwrap();
        let key = e.attribute((W, "fontKey")).unwrap();
        let target = rels
            .descendants()
            .find(|r| r.attribute("Id") == Some(id))
            .and_then(|r| r.attribute("Target"))
            .unwrap();
        let data = &files[&resolve("word/fontTable.xml", target)];
        let hex: String = key.chars().filter(char::is_ascii_hexdigit).collect();
        let bytes: Vec<u8> = (0..16)
            .map(|k| u8::from_str_radix(&hex[2 * k..2 * k + 2], 16).unwrap())
            .collect();
        let head: Vec<u8> = (0..4).map(|k| data[k] ^ bytes[15 - k]).collect();
        assert!(head == b"OTTO" || head == [0, 1, 0, 0], "{head:?}");
        embedded += 1;
    }
    assert!(embedded > 0, "{fonts}");
}

/// The headers or footers (`kind`: `header`, `footer`) of each section of
/// `files`' document, by reference type (`default`, `even`, `first`):
/// their parts' XML.
fn head_feet(files: &HashMap<String, Vec<u8>>, kind: &str) -> Vec<HashMap<String, String>> {
    let document = text(files, "word/document.xml");
    let rels = text(files, "word/_rels/document.xml.rels");
    let rels = roxmltree::Document::parse(&rels).unwrap();
    let doc = roxmltree::Document::parse(&document).unwrap();
    doc.descendants()
        .filter(|n| n.has_tag_name((W, "sectPr")))
        .map(|s| {
            s.children()
                .filter(|r| r.has_tag_name((W, &*format!("{kind}Reference"))))
                .map(|r| {
                    let id = r.attribute((R, "id")).unwrap();
                    let target = rels
                        .descendants()
                        .find(|x| x.attribute("Id") == Some(id))
                        .and_then(|x| x.attribute("Target"))
                        .unwrap();
                    (
                        r.attribute((W, "type")).unwrap().to_owned(),
                        text(files, &resolve("word/document.xml", target)),
                    )
                })
                .collect()
        })
        .collect()
}

/// Running heads and feet: fancyhdr's parts (left, centre and right, the
/// page number a field), a two-sided document's left-hand pages.
#[test]
fn running_heads_of_fancyhdr() {
    let files = docx(
        "fancyhdr",
        "\\documentclass{article}\n\\usepackage{lipsum}\n\\usepackage{fancyhdr}\n\
         \\pagestyle{fancy}\n\\fancyhead[L,C]{}\n\
         \\fancyhead[R]{\\textbf{The performance of new graduates}}\n\
         \\fancyfoot[L]{From: K. Grant}\n\\fancyfoot[C]{To: Dean A. Smith}\n\
         \\fancyfoot[R]{\\thepage}\n\\begin{document}\n\\lipsum[1-10]\n\\end{document}\n",
        &[],
    );
    let document = text(&files, "word/document.xml");
    assert!(!document.contains("K. Grant"), "{document}");
    let heads = head_feet(&files, "header");
    let feet = head_feet(&files, "footer");
    assert_eq!(heads.len(), 1);
    assert!(heads[0]["default"].contains("The performance of new graduates"));
    assert!(heads[0]["default"].contains("<w:pStyle w:val=\"Header\"/>"));
    let foot = &feet[0]["default"];
    let grant = foot.find("From: K. Grant").expect(foot);
    let smith = foot.find("To: Dean A. Smith").expect(foot);
    let page = foot.find(" PAGE ").expect(foot);
    assert!(grant < smith && smith < page, "{foot}");
    assert_eq!(foot.matches("<w:tab/>").count(), 2, "{foot}");
    assert!(foot.contains("<w:tab w:val=\"right\""), "{foot}");

    let files = docx(
        "twoside",
        "\\documentclass[twoside]{article}\n\\usepackage{lipsum}\n\\usepackage{fancyhdr}\n\
         \\pagestyle{fancy}\n\\fancyhf{}\n\\fancyhead[LE,RO]{\\thepage}\n\
         \\fancyhead[RE]{Even head}\n\\fancyhead[LO]{Odd head}\n\
         \\begin{document}\n\\lipsum[1-16]\n\\end{document}\n",
        &[],
    );
    assert!(text(&files, "word/settings.xml").contains("<w:evenAndOddHeaders/>"));
    // The even pages' margins are the odd pages' mirrored.
    assert!(text(&files, "word/settings.xml").contains("<w:mirrorMargins/>"));
    let uline = docx(
        "uline",
        "\\documentclass{article}\n\\begin{document}\nSome \\underline{underlined} text.\n\
         \\end{document}\n",
        &[],
    );
    let doc = text(&uline, "word/document.xml");
    let at = doc.find("underlined").expect(&doc);
    let run = &doc[doc[..at].rfind("<w:r>").unwrap()..at];
    assert!(run.contains("<w:u w:val=\"single\"/>"), "{run}");
    let heads = head_feet(&files, "header");
    assert!(heads[0]["default"].contains("Odd head"), "{heads:?}");
    assert!(heads[0]["even"].contains("Even head"), "{heads:?}");
}

/// Issues #42 to #44 in DOCX: a chapter's first page has its own foot
/// (`w:titlePg`); book's heads that change are `STYLEREF` fields in
/// capitals; `\frontmatter`'s pages are numbered in roman numerals,
/// `\mainmatter`'s from 1.
#[test]
fn running_heads_of_books() {
    let files = docx(
        "frontmatter",
        "\\documentclass{book}\n\\usepackage{lipsum}\n\\begin{document}\n\\frontmatter\n\
         \\chapter{Preface}\n\\lipsum[1-20]\n\\mainmatter\n\\chapter{A chapter}\n\
         \\section{A section}\n\\lipsum[1-20]\n\\end{document}\n",
        &[],
    );
    let document = text(&files, "word/document.xml");
    let doc = roxmltree::Document::parse(&document).unwrap();
    let sects: Vec<String> = doc
        .descendants()
        .filter(|n| n.has_tag_name((W, "sectPr")))
        .map(|n| document[n.range()].to_owned())
        .collect();
    assert_eq!(sects.len(), 2, "{document}");
    assert!(
        sects[0].contains("<w:pgNumType w:fmt=\"lowerRoman\"/>"),
        "{}",
        sects[0]
    );
    assert!(
        sects[1].contains("<w:pgNumType w:start=\"1\"/>"),
        "{}",
        sects[1]
    );
    for s in &sects {
        assert!(s.contains("<w:titlePg/>"), "{s}");
    }
    assert!(text(&files, "word/settings.xml").contains("<w:evenAndOddHeaders/>"));
    let heads = head_feet(&files, "header");
    let feet = head_feet(&files, "footer");
    // The chapters' first pages: no head, the page number in the foot.
    for k in 0..2 {
        assert!(!heads[k]["first"].contains("<w:t"), "{:?}", heads[k]);
        assert!(feet[k]["first"].contains(" PAGE "), "{:?}", feet[k]);
    }
    // The heads: the chapter's title on the left pages, the section's on
    // the right ones, in capitals.
    let even = &heads[1]["even"];
    assert!(even.contains(" STYLEREF &quot;heading 1&quot; "), "{even}");
    assert!(even.contains("<w:caps/>"), "{even}");
    assert!(heads[1]["default"].contains(" STYLEREF &quot;heading 2&quot; "));
    assert!(heads[0]["even"].contains(">Preface<"), "{:?}", heads[0]);
    // No bookmark of the master pages is left in the text.
    assert!(!document.contains("retex-page"), "{document}");
}

/// The samples' article: OpenType fonts and mathematics, two columns,
/// floats, a listing, a bibliography.
#[test]
#[ignore = "slow: the samples' article (pgfplots, minted, biber, Libertinus)"]
fn the_samples_article() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/paper/");
    let tex = std::fs::read_to_string(format!("{dir}paper.tex")).unwrap();
    let bib = std::fs::read(format!("{dir}refs.bib")).unwrap();
    let files = docx("paper", &tex, &[("refs.bib", bib)]);
    let document = text(&files, "word/document.xml");
    assert!(document.contains("<w:pStyle w:val=\"Title\"/>"));
    assert!(document.contains("<w:cols w:num=\"2\""));
    assert!(document.contains("<w:pStyle w:val=\"Caption\"/>"));
    assert!(document.contains("<w:footnoteReference "));
    assert!(document.contains("<asvg:svgBlip "));
    // Mathematical italic letters are italic letters.
    assert!(!document.contains('\u{1D714}'));
}

/// A tcolorbox of text: its paragraphs with the box's rules and
/// background (`w:pBdr`, `w:shd`), its verbatim lines text.
#[test]
fn a_box_of_text_is_paragraphs_with_borders() {
    let tex = r"\documentclass{article}
\usepackage{tcolorbox,fancyvrb}
\begin{document}
Before.
\begin{tcolorbox}[colback=yellow!10, colframe=red, title=Note]
Inside the box.
\end{tcolorbox}
\begin{tcolorbox}
\begin{Verbatim}
$ retex doc.tex
\end{Verbatim}
\end{tcolorbox}
After.
\end{document}
";
    let files = docx("textbox", tex, &[]);
    let document = text(&files, "word/document.xml");
    let inside = para_with(&document, "Inside the box.");
    assert!(
        inside.contains("<w:pBdr><w:top w:val=\"single\""),
        "{inside}"
    );
    assert!(inside.contains("w:color=\"FF0000\""), "{inside}");
    assert!(inside.contains("<w:shd w:val=\"clear\""), "{inside}");
    assert!(
        para_with(&document, "Note").contains("<w:pBdr>"),
        "{document}"
    );
    assert!(para_with(&document, "$ retex doc.tex").contains("<w:pBdr>"));
    assert!(!para_with(&document, "After.").contains("<w:pBdr>"));
    assert!(!document.contains("<w:drawing>"), "{document}");
}

/// Issue #52: the text of an `\fbox` has a border (`w:bdr`), the text
/// around it none.
#[test]
fn fbox_is_a_run_border() {
    let files = docx(
        "fbox",
        "\\documentclass{article}\n\\begin{document}\nBefore \\fbox{Framed} after.\n\\end{document}\n",
        &[],
    );
    let document = text(&files, "word/document.xml");
    let run = |t: &str| {
        let at = document
            .find(t)
            .unwrap_or_else(|| panic!("{t}: {document}"));
        let start = document[..at].rfind("<w:r>").unwrap();
        &document[start..at]
    };
    assert!(
        run(">Framed<")
            .contains("<w:bdr w:val=\"single\" w:sz=\"3\" w:space=\"3\" w:color=\"000000\"/>"),
        "{document}"
    );
    assert!(!run(">Before<").contains("<w:bdr"), "{document}");
}

/// Issue #57: the lines of a table of contents end in a right tab at the
/// text width, with a dotted leader for a subsection's, its dots not
/// text.
#[test]
fn issue_57_contents_page_numbers_at_the_right() {
    let tex = "\\documentclass{article}\n\\begin{document}\n\\tableofcontents\n\
        \\section{Foo}\n\\subsection{Bar}\n\\subsection{Baz}\n\\end{document}\n";
    let files = docx("toc57", tex, &[]);
    let document = text(&files, "word/document.xml");
    let line = para_with(&document, ">1.1 Bar<");
    assert!(
        line.contains("<w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"6874\"/>"),
        "{line}"
    );
    assert!(!line[line.find("Bar<").unwrap()..].contains('.'), "{line}");
    assert!(
        para_with(&document, ">1 Foo<").contains("<w:tab w:val=\"right\" w:pos=\"6874\"/>"),
        "{document}"
    );
}

/// Issue #52 (a comment): TeX's rules are pictures, `\hrulefill` before
/// text a tab's leader; an `\fbox`'s frame stays a run's border.
#[test]
fn issue_52_rules_are_pictures() {
    let tex = "\\documentclass{article}\n\\begin{document}\n\
        Foo \\rule{5cm}{0.4pt} Bar\n\n\\hrule\nA line \\hrulefill\\ filled, \\fbox{framed}.\n\
        \\end{document}\n";
    let files = docx("rules52", tex, &[]);
    let document = text(&files, "word/document.xml");
    assert!(
        para_with(&document, ">Foo<").contains("<wp:inline "),
        "{document}"
    );
    assert_eq!(document.matches("<wp:inline ").count(), 2, "{document}");
    let line = para_with(&document, ">A line<");
    assert!(line.contains("w:leader=\"underscore\""), "{line}");
    assert!(document.contains("<w:bdr "), "{document}");
}
