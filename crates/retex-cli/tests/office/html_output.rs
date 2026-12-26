//! `--output-format=html` and `md`: an article as an HTML document and
//! as Markdown with its pictures.

use std::path::PathBuf;
use std::process::Command;

const ARTICLE: &str = r"\documentclass[twocolumn]{article}
\usepackage{hyperref}
\title{The Title}
\author{An Author}
\date{1 January 2026}
\begin{document}
\maketitle
\section{Introduction}
Some text with a footnote\footnote{The footnote text.} and an inline
formula $\frac{a}{b}$, see \href{https://example.org}{the site}, some
\textbf{bold}, \emph{emphasised} and \texttt{typewriter} words. This
paragraph goes on long enough to be broken into several lines by TeX:
the extraordinarily complicated internationalization of
state-of-the-art approaches to multiplication, in two columns.
\begin{enumerate}
  \item One
  \item Two
\end{enumerate}
\subsection{Details}
\begin{figure}[htbp]
  \centering
  \rule{2cm}{1cm}
  \caption{A black box.}\label{fig}
\end{figure}
See Figure~\ref{fig}.
\begin{table}[htbp]
  \centering
  \begin{tabular}{lr}
    \hline
    Name & Value \\
    \hline
    alpha & beta \\
    \hline
  \end{tabular}
  \caption{A table.}
\end{table}
\end{document}
";

/// Typesets the article in a directory of its own with `format`.
fn typeset(name: &str, format: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("retex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("article.tex"), ARTICLE).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            &format!("--output-format={format}"),
            "article.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!dir.join("article.pdf").exists());
    dir
}

#[test]
fn html_headings_columns_lists_footnotes_figures_tables_and_fonts() {
    let dir = typeset("htmlout", "html");
    let html = std::fs::read_to_string(dir.join("article.html")).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains("<title>The Title</title>"), "{html}");
    // The title page in the header, the title the first heading.
    assert!(html.contains("<header>\n<h1 class=\"title\">"), "{html}");
    assert!(html.contains("An Author</p>"));
    assert!(html.contains("1 Introduction</h2>"));
    assert!(html.contains("1.1 Details</h3>"));
    // Two columns.
    assert!(html.contains("<div class=\"cols\" style=\"column-count:2;"));
    assert!(html.contains("<ol>") && html.contains("<li><p"));
    // The footnote at the end, linked both ways.
    assert!(html.contains("<a href=\"#fn1\" id=\"fnref1\">1</a></sup>"));
    assert!(html.contains("<div class=\"footnote\" id=\"fn1\">"));
    assert!(html.contains("The footnote text."));
    assert!(html.contains("<a href=\"https://example.org\">"));
    // Formulas are MathML, drawn figures SVG in the page.
    assert!(html.contains("<mfrac><mi>a</mi><mi>b</mi></mfrac></math>"));
    assert!(html.contains("<span class=\"pic\""));
    assert!(!html.contains("<?xml"));
    // Floats are figures with their captions; references link to labels.
    assert!(html.contains("<figure>"));
    assert!(html.contains("A black box.<a id=\"fig\"></a></figcaption>"));
    assert!(html.contains("<a href=\"#fig\">"));
    assert!(html.contains("<table") && html.contains("border-top:1px solid"));
    // The fonts are in the page, as WOFF.
    assert!(html.contains("@font-face{font-family:\"LM Roman 10\""));
    assert!(
        html.contains("src:url(data:font/woff;base64,d09GR") && html.contains("format(\"woff\")"),
        "{html}"
    );
    assert!(html.contains("some <strong>bold</strong>, <em>emphasised</em> and"));
    // The main text has no element, and the style sheet no rule that the
    // page does not need.
    assert!(!html.contains("<blockquote") && !html.contains("blockquote"));
}

#[test]
fn markdown_headings_emphasis_lists_footnotes_tables_and_pictures() {
    let dir = typeset("mdout", "md");
    let md = std::fs::read_to_string(dir.join("article.md")).unwrap();
    assert!(
        md.starts_with("# The Title\n\nAn Author\n\n1 January 2026\n"),
        "{md}"
    );
    assert!(md.contains("\n## 1 Introduction\n"), "{md}");
    assert!(md.contains("\n### 1.1 Details\n"), "{md}");
    assert!(
        md.contains("some **bold**, *emphasised* and `typewriter` words"),
        "{md}"
    );
    assert!(md.contains("[the site](https://example.org)"), "{md}");
    assert!(md.contains("\n1. One\n2. Two\n"), "{md}");
    assert!(
        md.contains("a footnote[^1]") && md.contains("\n[^1]: The footnote text."),
        "{md}"
    );
    // Formulas and figures are PNG files beside the document.
    assert!(
        md.contains("<img src=\"article_files/picture1.png\" alt=\"ab\""),
        "{md}"
    );
    let png = std::fs::read(dir.join("article_files/picture1.png")).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    assert!(md.contains("A black box.<a id=\"fig\"></a>"), "{md}");
    assert!(md.contains("See Figure [1](#fig)."), "{md}");
    assert!(
        md.contains("| Name | Value |\n|---|---|\n| alpha | beta |\n"),
        "{md}"
    );
}

/// Tables: colortbl's cell colours, a longtable's head (`<thead>`), the
/// rows' least heights and the cells' padding.
#[test]
fn html_table_colours_heads_and_padding() {
    let dir = std::env::temp_dir().join(format!("retex-htmltables-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r"\documentclass{article}
\usepackage[table]{xcolor}
\usepackage{longtable}
\begin{document}
\begin{tabular}{ll}
\cellcolor[HTML]{FFCC00} warm & plain \\[6pt]
two & lines \\
\end{tabular}

\begin{longtable}{ll}
Head A & Head B \\ \hline
\endhead
one & two \\
three & four \\
\end{longtable}
\end{document}
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=html", "t.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let html = std::fs::read_to_string(dir.join("t.html")).unwrap();
    assert!(html.contains("background-color:#ffcc00"), "{html}");
    assert!(html.contains("td{padding:"), "{html}");
    assert!(html.contains("<tr style=\"height:"), "{html}");
    let head = html.find("<thead>").expect("a table head");
    let body = html.find("<tbody>").expect("a table body");
    let at = |t: &str| html.find(t).unwrap_or_else(|| panic!("{t}: {html}"));
    assert!(head < at("Head A") && at("Head A") < body, "{html}");
    assert!(at("three") > body, "{html}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// hyperref's anchors of headings, two lists in a row, a nested tabular:
/// in the Markdown and the HTML output.
#[test]
fn anchors_lists_in_a_row_and_nested_tables() {
    let dir = std::env::temp_dir().join(format!("retex-htmlfixes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r"\documentclass{article}
\usepackage{hyperref}
\begin{document}
\tableofcontents
\section{First}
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
\end{tabular}
\end{document}
",
    )
    .unwrap();
    for format in ["md", "html"] {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args([
                "-interaction=nonstopmode",
                &format!("--output-format={format}"),
                "t.tex",
            ])
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let md = std::fs::read_to_string(dir.join("t.md")).unwrap();
    // The anchor in the heading, not at the end of the contents' line.
    assert!(md.contains("# <a id=\"section.1\"></a>1 First"), "{md}");
    // Two lists, CommonMark's lists kept apart.
    assert!(
        md.contains("1. One\n2. Two\n\n<!-- -->\n\n1. Again one\n2. Again two"),
        "{md}"
    );
    // The inner table's rows are not rows of the outer one.
    assert_eq!(md.matches("| in1 |").count(), 0, "{md}");
    let html = std::fs::read_to_string(dir.join("t.html")).unwrap();
    assert_eq!(html.matches("<ol").count(), 2, "{html}");
    assert_eq!(html.matches(">in1<").count(), 1, "{html}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs retex with `args` on the article in `dir` (made if needed).
fn typeset_in(dir: &std::path::Path, args: &[&str]) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("article.tex"), ARTICLE).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .arg("-interaction=nonstopmode")
        .args(args)
        .arg("article.tex")
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

pub fn fresh_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("retex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// `--html-assets=files`: the fonts and the style sheet beside the page.
#[test]
fn html_files_beside_the_page() {
    let dir = fresh_dir("htmlfiles");
    typeset_in(&dir, &["--output-format=html", "--html-assets=files"]);
    let html = std::fs::read_to_string(dir.join("article.html")).unwrap();
    assert!(
        html.contains("<link rel=\"stylesheet\" href=\"article_files/style.css\">"),
        "{html}"
    );
    assert!(
        !html.contains("<style>") && !html.contains("base64"),
        "{html}"
    );
    let css = std::fs::read_to_string(dir.join("article_files/style.css")).unwrap();
    // The fonts are files, named from the style sheet's directory.
    let font = css
        .split("src:url(")
        .nth(1)
        .and_then(|r| r.split(')').next())
        .expect("a font");
    assert!(!font.starts_with("data:") && !font.contains('/'), "{css}");
    assert!(dir.join("article_files").join(font).is_file(), "{font}");
    // Formulas and drawings stay in the page.
    assert!(html.contains("<mfrac><mi>a</mi>") && html.contains("<svg"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// An ODT or DOCX built in the same directory leaves the HTML's
/// `<job>_files/` alone: only HTML with files and Markdown write there.
#[test]
fn office_output_keeps_the_html_files() {
    let dir = fresh_dir("htmlkeep");
    typeset_in(&dir, &["--output-format=html", "--html-assets=files"]);
    let css = dir.join("article_files/style.css");
    assert!(css.is_file());
    typeset_in(&dir, &["--output-format=odt"]);
    typeset_in(&dir, &["--output-format=docx"]);
    assert!(
        css.is_file(),
        "the ODT or DOCX build removed article_files/"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--html-split=section`: a page per section, with links between them;
/// an earlier build's extra pages go.
#[test]
fn html_split_into_pages() {
    let dir = fresh_dir("htmlsplit");
    std::fs::create_dir_all(&dir).unwrap();
    // A page of an earlier build, which this one does not write.
    std::fs::write(
        dir.join("article-7.html"),
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"generator\" content=\"retex 0\">\n",
    )
    .unwrap();
    typeset_in(&dir, &["--output-format=html", "--html-split=section"]);
    let read = |p: &str| std::fs::read_to_string(dir.join(p)).unwrap();
    let first = read("article.html");
    let intro = read("article-1.html");
    let details = read("article-2.html");
    assert!(!dir.join("article-3.html").exists());
    assert!(!dir.join("article-7.html").exists());
    assert!(
        first.contains("<header>") && !intro.contains("<header>"),
        "{first}"
    );
    assert!(intro.contains("1 Introduction</h2>"), "{intro}");
    assert!(details.contains("1.1 Details</h3>"), "{details}");
    assert!(
        intro.contains("<title>1 Introduction \u{b7} The Title</title>"),
        "{intro}"
    );
    // The navigation: previous, contents, next, and the pages beside.
    assert!(
        intro.contains("<a rel=\"prev\" href=\"article.html\">")
            && intro.contains("<a rel=\"next\" href=\"article-2.html\">"),
        "{intro}"
    );
    assert!(
        intro.contains("<a href=\"article-1.html\" aria-current=\"page\">"),
        "{intro}"
    );
    // The footnote on its page; the reference to the figure on its own.
    assert!(
        intro.contains("<div class=\"footnote\" id=\"fn1\">"),
        "{intro}"
    );
    assert!(details.contains("<a href=\"#fig\">"), "{details}");
    // The pages share the style sheet.
    assert!(details.contains("href=\"article_files/style.css\""));
    assert!(dir.join("article_files/style.css").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--html-raster-above`: pictures larger than the size are images.
#[test]
fn html_pictures_as_images() {
    let dir = fresh_dir("htmlraster");
    typeset_in(&dir, &["--output-format=html", "--html-raster-above=0"]);
    let html = std::fs::read_to_string(dir.join("article.html")).unwrap();
    assert!(!html.contains("<svg"), "{html}");
    assert!(
        html.contains("<img class=\"pic\" src=\"data:image/png;base64,"),
        "{html}"
    );
    // Formulas are not pictures.
    assert!(html.contains("<mfrac><mi>a</mi>"), "{html}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Typesets document `tex` (named `name`) as HTML: the page.
pub fn html_of(name: &str, tex: &str) -> String {
    text_of(name, tex, "html", "html")
}

/// The document (extension `ext`) of format `format` of LaTeX document
/// `tex`.
pub fn text_of(name: &str, tex: &str, format: &str, ext: &str) -> String {
    let dir = fresh_dir(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.tex")), tex).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            &format!("--output-format={format}"),
            &format!("{name}.tex"),
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let text = std::fs::read_to_string(dir.join(format!("{name}.{ext}"))).unwrap_or_else(|_| {
        panic!(
            "no {format}:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let _ = std::fs::remove_dir_all(&dir);
    text
}

/// Formulas are MathML: in the text and displayed, in a heading, in
/// colour; those whose structure retex does not know stay drawn.
#[test]
fn html_formulas_are_mathml() {
    let tex = r"\documentclass{article}
\usepackage{xcolor}
\newcommand\half[1]{\frac{#1}{2}}
\begin{document}
\section{About $x_1$}
Text $\half{a}+n^2$, {\color{red}$\sqrt{b}$} and $y$ here.
\[\sum_{i=1}^n i\]
\begin{equation}c=d\end{equation}
\[\left(\begin{array}{c|c}1&2\\3&4\end{array}\right)\]
\end{document}
";
    let html = html_of("htmlmath", tex);
    let ns = "xmlns=\"http://www.w3.org/1998/Math/MathML\"";
    let body = html.split("<main>").nth(1).unwrap().replace(ns, "NS");
    // The heading keeps its formula.
    let heading = body.split("</h2>").next().unwrap();
    assert!(
        heading.contains("<msub><mi>x</mi><mn>1</mn></msub></math>"),
        "{body}"
    );
    // The spaces around a formula stay, and a macro is what it stands for.
    assert!(
        body.contains(
            "<mfrac><mi>a</mi><mn>2</mn></mfrac><mo>+</mo><msup><mi>n</mi><mn>2</mn></msup></math>"
        ),
        "{body}"
    );
    assert!(
        body.contains("color:#ff0000;\" NS><msqrt><mi>b</mi></msqrt></math>"),
        "{body}"
    );
    assert!(body.contains("<math NS><mi>y</mi></math> here."), "{body}");
    assert!(
        body.contains("<math NS display=\"block\"><munderover>"),
        "{body}"
    );
    // The number of an equation beside it.
    assert!(body.contains("<mi>d</mi></math></span><span"), "{body}");
    // An array with a rule: drawn, with its text.
    assert_eq!(body.matches("<svg").count(), 1, "{body}");
    // The ODT and Markdown outputs are as they were: no trace of the
    // formula's mark.
    assert!(!html.contains("retex-formula"), "{html}");
}

/// tcolorbox's boxes of text: their paragraphs in a frame of CSS (the
/// title on its background), their verbatim lines preformatted text.
#[test]
fn html_boxes_of_text_and_verbatim() {
    let tex = r"\documentclass{article}
\usepackage{tcolorbox,fancyvrb}
\begin{document}
Before.
\begin{tcolorbox}[colback=yellow!10, colframe=red, title=Note]
Inside the box.
\end{tcolorbox}
\begin{tcolorbox}[colback=blue!5, colframe=blue!5]
\begin{Verbatim}
$ retex doc.tex
  indented
\end{Verbatim}
\end{tcolorbox}
\begin{verbatim}
plain
\end{verbatim}
After.
\end{document}
";
    let html = html_of("htmlbox", tex);
    assert!(!html.contains("<svg"), "{html}");
    assert!(
        html.contains("<div class=\"box\" style=\"border-top:"),
        "{html}"
    );
    assert!(html.contains("solid #ff0000;") && html.contains("background:#ffffe5;"));
    assert!(html.contains("<div class=\"box-title\""), "{html}");
    assert!(html.contains(";background:#808080\">"), "{html}");
    assert!(html.contains("Inside the box.</p>"), "{html}");
    // The verbatim lines: one `pre`, the indent spaces.
    let pre = html.split("<pre ").nth(1).expect("a pre");
    assert!(pre.contains("$ retex doc.tex\n"), "{pre}");
    assert!(pre.contains("\n  indented</pre>"), "{pre}");
    assert!(html.contains("plain</pre>"), "{html}");
}

/// Issue #52: the text of an `\fbox` is a span with a CSS border.
#[test]
fn html_fbox_is_a_bordered_span() {
    let html = html_of(
        "htmlfbox",
        "\\documentclass{article}\n\\begin{document}\nBefore \\fbox{Framed} after.\n\\end{document}\n",
    );
    let at = html
        .find(">Framed</span>")
        .unwrap_or_else(|| panic!("{html}"));
    let class = &html[..at];
    let class = &class[class.rfind("class=\"").unwrap() + 7..];
    let class = &class[..class.find('"').unwrap()];
    let rule = html
        .split(&format!(".{class}{{"))
        .nth(1)
        .unwrap_or_else(|| panic!("{class}: {html}"));
    assert!(
        rule[..rule.find('}').unwrap()].contains("border:"),
        "{rule}"
    );
}

/// titlesec's headings split the pages; the table of contents' heading
/// stays on the first page.
#[test]
fn html_split_at_titlesec_headings() {
    let dir = fresh_dir("htmltitlesec");
    std::fs::create_dir_all(&dir).unwrap();
    let tex = r"\documentclass{article}
\usepackage{titlesec}
\usepackage{hyperref}
\titleformat{\section}{\sffamily\Large\bfseries}{\thesection}{1em}{}
\begin{document}
\tableofcontents
\section{One}
First.
\section{Two}
Second.
\end{document}
";
    std::fs::write(dir.join("doc.tex"), tex).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            "--output-format=html",
            "--html-split=chapter",
            "doc.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let read = |p: &str| std::fs::read_to_string(dir.join(p)).unwrap();
    let first = read("doc.html");
    assert!(first.contains(">Contents</h2>"), "{first}");
    assert!(read("doc-1.html").contains("One</h2>"));
    assert!(read("doc-2.html").contains("Two</h2>"));
    assert!(!dir.join("doc-3.html").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Issue #57: a subsection's line of the table of contents is a row with
/// a dotted leader before its page number, its dots not text.
#[test]
fn html_contents_leaders() {
    let html = html_of(
        "toc57",
        "\\documentclass{article}\n\\begin{document}\n\\tableofcontents\n\
         \\section{Foo}\n\\subsection{Bar}\n\\subsection{Baz}\n\\end{document}\n",
    );
    let line = html[html.find("1.1 Bar").unwrap() + 7..]
        .split("</p>")
        .next()
        .unwrap();
    assert!(
        line.contains("<span class=\"fill leader\"></span>"),
        "{line}"
    );
    assert!(!line.contains('.'), "{line}");
}

/// Issue #52 (a comment): a rule in a line is a picture in it.
#[test]
fn html_rules_are_pictures() {
    let html = html_of(
        "rules52",
        "\\documentclass{article}\n\\begin{document}\n\
         Foo \\rule{5cm}{0.4pt} Bar\n\\end{document}\n",
    );
    let line = &html[html.find("Foo").unwrap()..];
    let line = &line[..line.find("Bar").unwrap()];
    assert!(line.contains("<svg"), "{line}");
}

/// Citations link to their entry in the bibliography: hyperref's
/// \hyper@natlinkstart (natbib's and biblatex's citations) to the anchor
/// cite.KEY of the entry, kept because a link goes to it.
#[test]
fn citations_link_to_the_bibliography() {
    let dir = fresh_dir("htmlcite");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("c.tex"),
        r"\documentclass{article}
\usepackage[numbers]{natbib}
\usepackage{hyperref}
\begin{document}
See \cite{knuth}.
\begin{thebibliography}{1}
\bibitem{knuth} Donald E. Knuth. \emph{The \TeX book}. 1984.
\end{thebibliography}
\end{document}
",
    )
    .unwrap();
    for format in ["html", "odt"] {
        let out = Command::new(env!("CARGO_BIN_EXE_retex"))
            .args([
                "-interaction=nonstopmode",
                &format!("--output-format={format}"),
                "c.tex",
            ])
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let html = std::fs::read_to_string(dir.join("c.html")).unwrap();
    assert!(html.contains("<a href=\"#cite.knuth\">"), "{html}");
    assert!(html.contains("id=\"cite.knuth\""), "{html}");
    // content.xml is deflated: read it with unzip, where there is one.
    let content = Command::new("unzip")
        .args(["-p", "c.odt", "content.xml"])
        .current_dir(&dir)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    if !content.is_empty() {
        assert!(content.contains("xlink:href=\"#cite.knuth\""), "{content}");
        assert!(
            content.contains("<text:bookmark text:name=\"cite.knuth\"/>"),
            "{content}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The drawings in the page have their size as attributes, and one of
/// lines only is a frame only of a picture that fits in it.
#[test]
fn drawings_of_lines() {
    let html = html_of(
        "linedrawings",
        "\\documentclass{article}\\usepackage{tikz}\\begin{document}\n\
         \\noindent\\tikz\\draw (0,0) rectangle (4,1);\n\n\
         \\noindent\\tikz\\fill (0,0) rectangle (8,1);\n\\end{document}\n",
    );
    assert_eq!(html.matches("<svg").count(), 2, "{html}");
    assert!(!html.contains("100%\" height="), "{html}");
    assert!(!html.contains("\"framed "), "{html}");
}
