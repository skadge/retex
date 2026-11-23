//! `--output-format=odt`: an article as an OpenDocument text document.

use std::process::Command;

const ARTICLE: &str = r"\documentclass{article}
\usepackage{hyperref}
\title{The Title}
\author{An Author}
\date{1 January 2026}
\begin{document}
\maketitle
\section{Introduction}
Some text with a footnote\footnote{The footnote text.} and an inline
formula $\frac{a}{b}$, see
\href{https://example.org}{the site}. This paragraph goes on long enough
to be broken into several lines by TeX, which Writer breaks again: the
extraordinarily complicated internationalization of state-of-the-art
approaches to multiplication.
\begin{itemize}
  \item One
  \item Two
\end{itemize}
\[ \int_0^1 f(x)\,dx \]
\subsection{Details}
\begin{figure}[h]
  \centering
  \rule{2cm}{1cm}
  \caption{A black box.}\label{fig}
\end{figure}
See Figure~\ref{fig}.
\begin{table}[h]
  \centering
  \begin{tabular}{lr}
    \hline
    Name & Value \\
    \hline
    alpha & $x^2$ \\
    \multicolumn{2}{c}{both} \\
    \hline
  \end{tabular}
  \caption{A table.}
\end{table}
\end{document}
";

#[test]
fn article_flowing_text_headings_lists_footnotes_formulas_figures_and_tables() {
    let dir = std::env::temp_dir().join(format!("retex-odtout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("article.tex"), ARTICLE).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            "--output-format=odt",
            "article.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("article.odt")).unwrap_or_else(|_| {
        panic!(
            "no ODT:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    assert!(!dir.join("article.pdf").exists());
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    assert_eq!(files[0].0, "mimetype");
    assert_eq!(files[0].1, b"application/vnd.oasis.opendocument.text");
    let file = |name: &str| {
        let f = files.iter().find(|f| f.0 == name);
        String::from_utf8(f.unwrap_or_else(|| panic!("no {name}")).1.clone()).unwrap()
    };
    let content = file("content.xml");
    let manifest = file("META-INF/manifest.xml");
    // The title page's parts are paragraphs of their styles, the title the
    // document's.
    let styled = |text: &str| {
        let i = content
            .find(text)
            .unwrap_or_else(|| panic!("no {text}: {content}"));
        let p = content[..i].rfind("<text:p text:style-name=\"").unwrap();
        let name = content[p..].split('"').nth(1).unwrap();
        let def = format!("<style:style style:name=\"{name}\" style:family=\"paragraph\"");
        let def = content.split(&def).nth(1).unwrap();
        def.split('>').next().unwrap().to_owned()
    };
    assert!(styled(">The Title<").contains("style:parent-style-name=\"Title\""));
    assert!(styled(">An Author<").contains("style:parent-style-name=\"Author\""));
    assert!(file("meta.xml").contains("<dc:title>The Title</dc:title>"));
    // Headings with outline levels.
    assert!(content.contains("text:outline-level=\"1\"><text:span"));
    assert!(content.contains(">1 Introduction</text:span></text:h>"));
    assert!(content.contains("text:outline-level=\"2\""));
    // The paragraph is one, its lines joined (no line breaks) and its
    // inline formula a picture anchored as a character.
    let start = content[..content.find("Some text").unwrap()]
        .rfind("<text:p ")
        .unwrap();
    let end = start + content[start..].find("multiplication.").unwrap();
    let para = &content[start..end];
    assert!(!para.contains("<text:line-break/>"), "{para}");
    assert!(para.contains("text:anchor-type=\"as-char\""), "{para}");
    assert!(para.contains("<svg:title>ab</svg:title>"), "{para}");
    assert!(para.contains(
        "<text:a xlink:type=\"simple\" xlink:href=\"https://example.org\">the site</text:a>"
    ));
    // The footnote is a note where its mark is, its text in it.
    assert!(
        para.contains("footnote</text:span><text:note text:id=\"ftn0\" text:note-class=\"footnote\"><text:note-citation>1</text:note-citation><text:note-body><text:p "),
        "{para}"
    );
    assert!(para.contains(">The footnote text.</text:span></text:p></text:note-body></text:note>"));
    assert_eq!(content.matches("The footnote text.").count(), 1);
    // The list is a list.
    assert_eq!(content.matches("<text:list-item>").count(), 2, "{content}");
    assert!(content.contains("<text:list-level-style-bullet text:level=\"1\""));
    // The displayed formula is a paragraph of its own.
    assert!(
        content
            .split("<text:p ")
            .any(|p| p.contains("<svg:title>") && p.contains("f(x)") && !p.contains("Some")),
        "{content}"
    );
    // The figure: its picture (a rule, drawn outside pictures) and its
    // caption, numbered by a sequence, the label a bookmark, the reference
    // a link to it.
    let caption = content
        .split("<text:p ")
        .find(|p| p.contains("A black box."))
        .unwrap();
    assert!(
        caption.contains("<text:sequence text:ref-name=\"refFigure"),
        "{caption}"
    );
    assert!(caption.contains("text:name=\"Figure\" text:formula=\"ooow:Figure+1\" style:num-format=\"1\">1</text:sequence>"));
    assert!(caption.contains("<text:bookmark text:name=\"fig\"/>"));
    assert!(styled("A black box.").contains("style:parent-style-name=\"Caption\""));
    assert!(
        content.contains(
            "<text:sequence-decl text:display-outline-level=\"0\" text:name=\"Figure\"/>"
        )
    );
    let before = &content[..content.find("A black box.").unwrap()];
    let before = &before[..before.rfind("<text:p ").unwrap()];
    let picture = before.rsplit("<text:p ").next().unwrap();
    assert!(picture.contains("<draw:image"), "{picture}");
    assert!(content.contains("fo:keep-with-next=\"always\""));
    assert!(
        content.contains("xlink:href=\"#fig\"><text:span"),
        "{content}"
    );
    // The tabular is a table: its columns, rows and cells, a cell
    // spanning two, the rules borders; its formula a picture in a cell.
    let table = content
        .split("<table:table ")
        .nth(1)
        .unwrap()
        .split("</table:table>")
        .next()
        .unwrap();
    assert_eq!(table.matches("<table:table-column ").count(), 2, "{table}");
    assert_eq!(table.matches("<table:table-row ").count(), 3, "{table}");
    assert!(table.contains(">Name</text:span>") && table.contains(">Value</text:span>"));
    assert!(table.contains("<svg:title>x2</svg:title>"), "{table}");
    assert!(
        table.contains("table:number-columns-spanned=\"2\""),
        "{table}"
    );
    assert!(table.contains("<table:covered-table-cell/>"));
    assert!(content.contains("fo:border-top=\"0.4pt solid #000000\""));
    assert!(content.contains("text:name=\"Table\" text:formula=\"ooow:Table+1\""));
    // The page: the PDF's, its margins LaTeX's text block.
    let styles = file("styles.xml");
    assert!(styles.contains("fo:page-width=\"612pt\""), "{styles}");
    // The page number in the foot is a field in the page's foot, not text
    // of the body.
    let footer = master_part(&styles, "style:footer").unwrap_or_else(|| panic!("{styles}"));
    assert!(
        footer.contains("<text:page-number text:select-page=\"current\">"),
        "{footer}"
    );
    assert!(!content.contains(">1</text:span></text:p>\n</office:text>"));
    // The pictures and fonts are in the package and its manifest.
    for f in files
        .iter()
        .filter(|f| f.0.starts_with("Pictures/") || f.0.starts_with("Fonts/"))
    {
        assert!(manifest.contains(&format!("manifest:full-path=\"{}\"", f.0)));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Issue #20: a `quote` paragraph that a page break interrupts keeps the
/// environment's right margin.
#[test]
fn a_paragraph_across_a_page_break_keeps_its_margins() {
    let dir = std::env::temp_dir().join(format!("retex-odtquote-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let para = "Some words of a sentence that goes on and on. ".repeat(12);
    let body = (0..12)
        .map(|_| para.clone())
        .collect::<Vec<_>>()
        .join("\n\n");
    let tex = format!(
        "\\documentclass{{article}}\\begin{{document}}\\begin{{quote}}\n{body}\n\\end{{quote}}\\end{{document}}\n"
    );
    std::fs::write(dir.join("quote.tex"), tex).unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            "--output-format=odt",
            "quote.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("quote.odt")).expect("an ODT");
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let content = files.iter().find(|f| f.0 == "content.xml").unwrap();
    let content = String::from_utf8(content.1.clone()).unwrap();
    // The right margin of each paragraph's style.
    let margin = |style: &str| {
        let at = content
            .find(&format!("style:name=\"{style}\""))
            .unwrap_or_else(|| panic!("no style {style}"));
        let rest = &content[at..];
        let m = &rest[rest.find("fo:margin-right=\"").unwrap() + 17..];
        m[..m.find('"').unwrap()].to_owned()
    };
    let styles: Vec<&str> = content
        .match_indices("<text:p text:style-name=\"")
        .map(|(i, m)| {
            let s = &content[i + m.len()..];
            &s[..s.find('"').unwrap()]
        })
        .collect();
    assert_eq!(styles.len(), 12, "{content}");
    for s in styles {
        assert_ne!(margin(s), "0pt", "{s}: {content}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Issue #21: a tabular that is not centred keeps its width, at its place
/// (`table:align="margins"` would stretch it to the text width).
#[test]
fn an_indented_tabular_keeps_its_width() {
    let dir = std::env::temp_dir().join(format!("retex-odttab-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("tab.tex"),
        "\\documentclass{article}\\begin{document}\n\\begin{tabular}{cc}\n\\hline\nFoo & Bar \\\\\nFoo & Bar \\\\\n\\hline\n\\end{tabular}\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=odt", "tab.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("tab.odt")).expect("an ODT");
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let content = files.iter().find(|f| f.0 == "content.xml").unwrap();
    let content = String::from_utf8(content.1.clone()).unwrap();
    assert!(
        content.contains("table:align=\"left\" fo:margin-left=\"14.944pt\""),
        "{content}"
    );
    assert!(!content.contains("table:align=\"margins\""), "{content}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Issue #25: a tabularray table (built of boxes, not of an alignment) is
/// a table, its cells side by side in a row.
#[test]
fn a_tabularray_table_is_a_table() {
    let dir = std::env::temp_dir().join(format!("retex-odttblr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("tblr.tex"),
        "\\documentclass{article}\n\\usepackage{tabularray}\n\\begin{document}\n\\begin{tblr}{lX}\nOne & Two \\\\\nThree & Four\n\\end{tblr}\n\nFoo\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            "--output-format=odt",
            "tblr.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("tblr.odt")).expect("an ODT");
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let content = files.iter().find(|f| f.0 == "content.xml").unwrap();
    let content = String::from_utf8(content.1.clone()).unwrap();
    let table = content
        .split("<table:table ")
        .nth(1)
        .unwrap_or_else(|| panic!("no table: {content}"))
        .split("</table:table>")
        .next()
        .unwrap();
    assert_eq!(table.matches("<table:table-column ").count(), 2, "{table}");
    let rows: Vec<&str> = table.split("<table:table-row>").skip(1).collect();
    assert_eq!(rows.len(), 2, "{table}");
    assert!(
        rows[0].contains(">One<") && rows[0].contains(">Two<"),
        "{table}"
    );
    assert!(
        rows[1].contains(">Three<") && rows[1].contains(">Four<"),
        "{table}"
    );
    let after = content.split("</table:table>").nth(1).unwrap();
    assert!(after.contains(">Foo<"), "{content}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Issue #26: the empty page `\cleardoublepage` leaves in a two-sided
/// document does not cancel the page break; the text after it starts a
/// right-hand page.
#[test]
fn cleardoublepage_starts_a_right_hand_page() {
    let dir = std::env::temp_dir().join(format!("retex-odtcdp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("cdp.tex"),
        "\\documentclass[twoside]{article}\n\\begin{document}\nFoo\n\\cleardoublepage\nBar\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=odt", "cdp.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("cdp.odt")).expect("an ODT");
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let file = |name: &str| {
        let f = files.iter().find(|f| f.0 == name).unwrap();
        String::from_utf8(f.1.clone()).unwrap()
    };
    let (content, styles) = (file("content.xml"), file("styles.xml"));
    // The style of the paragraph `Bar`.
    let at = content.find(">Bar<").expect("Bar");
    let p = content[..at].rfind("<text:p text:style-name=\"").unwrap();
    let name = content[p..].split('"').nth(1).unwrap();
    let def = content
        .split(&format!("<style:style style:name=\"{name}\""))
        .nth(1)
        .unwrap();
    let def = &def[..def.find("</style:style>").unwrap()];
    assert!(def.contains("fo:break-before=\"page\""), "{def}");
    assert!(
        def.contains("style:master-page-name=\"Right_20_Page\""),
        "{def}"
    );
    assert!(styles.contains("style:page-usage=\"right\""), "{styles}");
    assert!(
        styles.contains("style:name=\"Right_20_Page\"")
            && styles.contains("style:next-style-name=\"Standard\""),
        "{styles}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// hyperref's anchor of a heading is in the heading (not at the end of
/// the paragraph before it, a line of the contents); two enumerates in a
/// row are two lists.
#[test]
fn heading_anchors_and_lists_in_a_row() {
    let content = odt_content(
        "anchors",
        r"\documentclass{article}
\usepackage{hyperref}
\begin{document}
\tableofcontents
\section{First}
\begin{enumerate}
  \item One
\end{enumerate}
\begin{enumerate}
  \item Again one
\end{enumerate}
\end{document}
",
    );
    let at = content
        .find("<text:bookmark text:name=\"section.1\"/>")
        .expect("the anchor");
    let h = content[..at].rfind("<text:").unwrap();
    assert!(content[h..].starts_with("<text:h "), "{content}");
    let one = content.find(">One<").unwrap();
    let again = content.find(">Again one<").unwrap();
    assert!(content[one..again].contains("</text:list>"), "{content}");
}

/// The content of the ODT that retex makes of document `tex`, in a
/// directory of its own named after `name`.
fn odt_content(name: &str, tex: &str) -> String {
    odt_xml(name, tex).0
}

/// The content and the styles of the ODT that retex makes of document
/// `tex`, in a directory of its own named after `name`.
fn odt_xml(name: &str, tex: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("retex-odt{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.tex")), tex).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            "--output-format=odt",
            &format!("{name}.tex"),
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join(format!("{name}.odt"))).unwrap_or_else(|_| {
        panic!(
            "no ODT:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let file = |n: &str| {
        let f = files.iter().find(|f| f.0 == n).unwrap();
        String::from_utf8(f.1.clone()).unwrap()
    };
    let _ = std::fs::remove_dir_all(&dir);
    (file("content.xml"), file("styles.xml"))
}

/// The tables of `content` (what is inside `table:table`; for nested
/// tables, up to the first end).
fn tables_of(content: &str) -> Vec<&str> {
    content
        .split("<table:table ")
        .skip(1)
        .map(|t| t.split("</table:table>").next().unwrap())
        .collect()
}

/// The properties of the cell style `name` in `content`.
fn cell_style<'a>(content: &'a str, name: &str) -> &'a str {
    let def = content
        .split(&format!(
            "<style:style style:name=\"{name}\" style:family=\"table-cell\">"
        ))
        .nth(1)
        .unwrap_or_else(|| panic!("no cell style {name}"));
    &def[..def.find("</style:style>").unwrap()]
}

/// The cell styles of the cells of `row`, in order.
fn row_cell_styles(row: &str) -> Vec<&str> {
    row.split("<table:table-cell table:style-name=\"")
        .skip(1)
        .map(|c| &c[..c.find('"').unwrap()])
        .collect()
}

/// LaTeX 2026-06-01's tabulars (kernel and array): set in text, centred
/// on the axis with `\vcenter@text`, not in mathematics. A shim for the
/// older LaTeX of the test systems.
const TABULAR_2026: &str = r"\makeatletter
\protected\def\vcenter@text{\check@mathfonts
  \afterassignment\vcenter@text@auxi\setbox0\vbox}
\protected\def\vcenter@text@auxi{\aftergroup\vcenter@text@auxii}
\protected\def\vcenter@text@auxii{\begingroup
  \dimen0\dimexpr\ht0+\dp0\relax
  \ht0\dimexpr\dimexpr\ifodd\dimen0 1sp + \fi\dimen0\relax/2
    +\Umathaxis\textstyle\relax
  \dp0\dimexpr\dimen0-\ht0\relax
  \box0 \endgroup}
\def\@tabular{\leavevmode\hbox\bgroup\let\vcenter\vcenter@text
  \let\@acol\@tabacol\let\@classz\@tabclassz\let\@classiv\@tabclassiv
  \let\\\@tabularcr\@tabarray}
\def\@tabarray{\@ifnextchar[\@array{\@array[c]}}
\def\endtabular{\crcr\egroup\egroup\egroup}
\expandafter\let\csname endtabular*\endcsname\endtabular
\makeatother
";

/// Issue #34: a tabular with `\hline` and an empty `\multicolumn` cell,
/// alone and in a `table` float with a caption, is a table: three
/// columns, five rows, the rules the borders of the first and last rows,
/// the caption a paragraph after it; with tabulars set in mathematics
/// (LaTeX before 2026-06-01) and in text (from 2026-06-01).
#[test]
fn issue_34_tabular_with_hline_and_multicolumn_in_and_out_of_a_float() {
    let body = r"\begin{tabular}{ccc}
\hline
\multicolumn{1}{c}{} & Bar & Baz \\
\hline
Foo & Bar & Baz \\
Foo & Bar & Baz \\
Foo & Bar & Baz \\
Foo & Bar & Baz \\
\hline
\end{tabular}";
    for (k, shim) in ["", TABULAR_2026].into_iter().enumerate() {
        let tex = format!(
            "\\documentclass{{article}}\n{shim}\\begin{{document}}\n{body}\n\n\\begin{{table}}[ht]\n\\centering\n{body}\n\\caption{{An interesting table}}\n\\label{{tab-passionnant}}\n\\end{{table}}\nSee Table~\\ref{{tab-passionnant}}.\n\\end{{document}}\n"
        );
        let content = odt_content(&format!("i34-{k}"), &tex);
        let tables = tables_of(&content);
        assert_eq!(tables.len(), 2, "{content}");
        for table in tables {
            assert_eq!(table.matches("<table:table-column ").count(), 3, "{table}");
            let rows: Vec<&str> = table.split("<table:table-row ").skip(1).collect();
            assert_eq!(rows.len(), 5, "{table}");
            for row in &rows {
                assert_eq!(row.matches("<table:table-cell ").count(), 3, "{row}");
            }
            assert!(rows[0].contains(">Bar<") && rows[0].contains(">Baz<"));
            assert!(!table.contains("<text:line-break/>"), "{table}");
            // \hline above the first row, below the first and the last.
            let border = |row: &str, side: &str| {
                row_cell_styles(row).iter().all(|s| {
                    cell_style(&content, s).contains(&format!("fo:border-{side}=\"0.4pt solid"))
                })
            };
            assert!(border(rows[0], "top"), "{content}");
            assert!(
                border(rows[1], "top") || border(rows[0], "bottom"),
                "{content}"
            );
            assert!(border(rows[4], "bottom"), "{content}");
            assert!(!border(rows[2], "top") && !border(rows[2], "bottom"));
        }
        // The caption follows the second table, numbered by a sequence, its
        // label a bookmark that the reference links to.
        let after = content.split("</table:table>").nth(2).unwrap();
        let caption = after.split("</text:p>").next().unwrap();
        assert!(caption.contains("text:name=\"Table\""), "{caption}");
        assert!(caption.contains("An interesting table"), "{caption}");
        assert!(caption.contains("<text:bookmark text:name=\"tab-passionnant\"/>"));
        assert!(
            content.contains("xlink:href=\"#tab-passionnant\""),
            "{content}"
        );
    }
}

/// The rows of `table`.
fn rows_of(table: &str) -> Vec<&str> {
    table
        .split("<table:table-row")
        .skip(1)
        .map(|r| r.split("</table:table-row>").next().unwrap())
        .collect()
}

/// The table of `content` that holds `text`, up to its end.
fn table_with<'a>(content: &'a str, text: &str) -> &'a str {
    let at = content
        .find(text)
        .unwrap_or_else(|| panic!("no {text}: {content}"));
    let start = content[..at].rfind("<table:table ").unwrap();
    let end = start + content[start..].find("</table:table>").unwrap();
    &content[start..end]
}

/// The tables of tabular's packages: empty cells keep single rules,
/// colortbl's colours are backgrounds, booktabs' rules their thickness,
/// paragraph columns their `\tabcolsep`, `\\[12pt]` a taller row,
/// longtable one table (its head header rows, its caption a paragraph),
/// tabularray's `\SetCell` a span and its `hlines` and `vlines` borders,
/// makecell's lines lines of the cell, a minipage's table one table.
#[test]
fn tables_of_tabular_packages() {
    let tex = r"\documentclass{article}
\usepackage{array,booktabs,longtable,tabularx,makecell,tabularray}
\usepackage[table]{xcolor}
\begin{document}
\begin{tabular}{|c|c|}
\hline
EmptyA & \\
\hline
\end{tabular}

\begin{tabular}{ll}
\rowcolor[rgb]{1,0,0} RedA & RedB \\
Plain & \cellcolor[rgb]{0,0,1}BlueC \\
\end{tabular}

\begin{tabular}{ll}
\toprule
BookA & B \\
\bottomrule
\end{tabular}

\begin{tabularx}{\linewidth}{|l|X|}
\hline
XA & An X column of text \\
\hline
\end{tabularx}

\begin{tabular}{ll}
SpaceA & b \\[12pt]
c & d \\
\end{tabular}

\begin{longtable}{|l|r|}
\caption{A long table}\\
\hline
LtHead & Value \\
\hline
\endfirsthead
\hline
LtCont & Value \\
\hline
\endhead
alpha & 1 \\
beta & 2 \\
\end{longtable}

\begin{tblr}{hlines, vlines, colspec={lcr}}
\SetCell[c=2]{c} TblrSpan & & Three \\
a & b & c \\
\end{tblr}

\begin{tabular}{|c|c|}
\hline
\makecell{MkTwo\\MkLines} & x \\
\hline
\end{tabular}

\begin{minipage}{5cm}
Above.\par
\begin{tabular}{|l|l|}
\hline
MiniA & b \\
\hline
\end{tabular}
\end{minipage}
\end{document}
";
    let content = odt_content("packages", tex);
    let props = |table: &str, text: &str| {
        let at = table
            .find(text)
            .unwrap_or_else(|| panic!("no {text}: {table}"));
        let cell = table[..at].rfind("<table:table-cell ").unwrap();
        let name = table[cell..].split('"').nth(1).unwrap().to_owned();
        cell_style(&content, &name).to_owned()
    };
    // An empty cell's rules: single ones.
    let empty = table_with(&content, ">EmptyA<");
    let second = rows_of(empty)[0]
        .split("<table:table-cell ")
        .nth(2)
        .unwrap();
    let style = cell_style(&content, second.split('"').nth(1).unwrap());
    assert!(!style.contains("double"), "{style}");
    assert!(style.contains("fo:border-right=\"0.4pt solid"), "{style}");
    // colortbl's colours.
    let colours = table_with(&content, ">RedA<");
    assert!(props(colours, ">RedA<").contains("fo:background-color=\"#ff0000\""));
    assert!(props(colours, ">RedB<").contains("fo:background-color=\"#ff0000\""));
    assert!(props(colours, ">BlueC<").contains("fo:background-color=\"#0000ff\""));
    assert!(!props(colours, ">Plain<").contains("fo:background-color"));
    // booktabs' rules: 0.8pt (\heavyrulewidth, 0.08em).
    let book = table_with(&content, ">BookA<");
    let top = props(book, ">BookA<");
    assert!(top.contains("fo:border-top=\"0.8pt solid"), "{top}");
    // A paragraph column: \tabcolsep (less 1pt) on each side.
    let x = props(table_with(&content, ">XA<"), "An X column");
    assert!(
        x.contains("fo:padding-left=\"4.978pt\" fo:padding-right=\"4.978pt\""),
        "{x}"
    );
    // \\[12pt]: the first row at least 11pt taller than the second.
    let space = table_with(&content, ">SpaceA<");
    let heights: Vec<f64> = rows_of(space)
        .iter()
        .map(|r| {
            let name = r.split('"').nth(1).unwrap();
            let def = content
                .split(&format!(
                    "<style:style style:name=\"{name}\" style:family=\"table-row\">"
                ))
                .nth(1)
                .unwrap_or_else(|| panic!("no row style {name}: {content}"));
            let h = def.split("style:min-row-height=\"").nth(1).unwrap();
            h[..h.find("pt").unwrap()].parse().unwrap()
        })
        .collect();
    assert!(heights[0] > heights[1] + 11.0, "{heights:?}");
    // longtable: one table, its first head a header row, the repeated
    // head left out, its caption a paragraph before it.
    let long = table_with(&content, ">alpha<");
    assert!(long.contains(">beta<"), "{long}");
    assert!(
        long.contains("<table:table-header-rows><table:table-row") && long.contains(">LtHead<"),
        "{long}"
    );
    assert!(!long.contains("A long table"), "{long}");
    assert_eq!(rows_of(long).len(), 3, "{long}");
    let before = &content[..content.find(long).unwrap()];
    let caption = before.rsplit("<text:p ").next().unwrap();
    assert!(caption.contains("A long table"), "{caption}");
    assert!(caption.contains("text:name=\"Table\""), "{caption}");
    // tabularray: the span, the rules.
    let tblr = table_with(&content, ">TblrSpan<");
    assert!(
        tblr.contains("table:number-columns-spanned=\"2\""),
        "{tblr}"
    );
    assert_eq!(rows_of(tblr).len(), 2, "{tblr}");
    let span = props(tblr, ">TblrSpan<");
    assert!(
        span.contains("fo:border-top=\"0.4pt solid")
            && span.contains("fo:border-left=\"0.4pt solid"),
        "{span}"
    );
    // Its cells' paddings: leftsep and rightsep (6pt, less 1pt).
    assert!(span.contains("fo:padding-left=\"4.978pt\""), "{span}");
    // makecell: the lines of a cell, not a table in it.
    let mk = table_with(&content, ">MkTwo<");
    assert!(mk.contains(">MkLines<"), "{mk}");
    assert_eq!(mk.matches("<table:table ").count(), 1, "{mk}");
    // A minipage's table: once.
    assert_eq!(content.matches(">MiniA<").count(), 1, "{content}");
}

/// Issue #35: with hyperref, the entries of the table of contents, the
/// pages of an index and `\pageref` are links, and every link has its
/// target: a bookmark at the heading, at the label, at the page's top.
#[test]
fn hyperref_links_and_their_targets() {
    let dir = std::env::temp_dir().join(format!("retex-odtlinks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("links.tex"),
        "\\documentclass{article}\n\\usepackage{makeidx}\\makeindex\n\\usepackage{hyperref}\n\
         \\begin{document}\n\\tableofcontents\n\\section{One}Text\\index{alpha}.\n\
         \\section*{Starred}\\addcontentsline{toc}{section}{Starred}\n\\newpage\n\
         \\section{Two}More\\index{alpha}. Page~\\pageref{two}.\\label{two}\n\
         \\printindex\n\\end{document}\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            "--output-format=odt",
            "links.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("links.odt")).expect("an ODT");
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let content = files.iter().find(|f| f.0 == "content.xml").unwrap();
    let content = String::from_utf8(content.1.clone()).unwrap();
    let values = |open: &str| -> Vec<String> {
        content
            .split(open)
            .skip(1)
            .map(|s| s.split('"').next().unwrap().to_owned())
            .collect()
    };
    let links: Vec<String> = values("xlink:href=\"#");
    let bookmarks = values("<text:bookmark text:name=\"");
    for want in [
        "section.1",
        "section*.2",
        "section.2",
        "two",
        "page.1",
        "page.2",
    ] {
        assert!(
            links.iter().any(|l| l == want),
            "no link to {want}: {links:?}"
        );
    }
    for l in &links {
        assert!(bookmarks.contains(l), "no bookmark {l}: {bookmarks:?}");
    }
    let mut unique = bookmarks.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), bookmarks.len(), "{bookmarks:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The properties of the text style `name` in `content`.
fn text_style<'a>(content: &'a str, name: &str) -> &'a str {
    let def = content
        .split(&format!(
            "<style:style style:name=\"{name}\" style:family=\"text\">"
        ))
        .nth(1)
        .unwrap_or_else(|| panic!("no text style {name}"));
    &def[..def.find("</style:style>").unwrap()]
}

/// The style of the first span whose text ends with `text` in `content`.
fn span_style<'a>(content: &'a str, text: &str) -> &'a str {
    let before = &content[..content
        .find(&format!("{text}</text:span>"))
        .unwrap_or_else(|| panic!("no span {text}: {content}"))];
    let name = &before[before.rfind("text:style-name=\"").unwrap() + 17..];
    &name[..name.find('"').unwrap()]
}

/// Issue #37: kpfonts's small capitals (OpenType `pcap` glyphs, whose
/// text is the lowercase letters) are lowercase letters in a style with
/// `fo:font-variant="small-caps"`; the lowercase letters of the text
/// around them are not.
#[test]
fn issue_37_kpfonts_small_caps() {
    let content = odt_content(
        "smallcaps",
        "\\documentclass{article}\n\\usepackage{kpfonts}\n\\begin{document}\n\
         Plain words.\n\n\\textsc{Small Capitals} and \\textbf{\\textsc{bold ones}}\n\\end{document}\n",
    );
    for plain in ["Plain words.", "and"] {
        let style = span_style(&content, plain);
        assert!(
            !text_style(&content, style).contains("small-caps"),
            "{plain}: {content}"
        );
    }
    for sc in ["Small Capitals", "bold ones"] {
        let style = span_style(&content, sc);
        assert!(
            text_style(&content, style).contains("fo:font-variant=\"small-caps\""),
            "{sc}: {content}"
        );
    }
}

/// Issue #38: with babel-french, whose footnotes set their number without
/// `\@makefnmark` (`1. Bar.`), the footnote is a note at its mark, its
/// text without the number; the page number in the foot of a page that
/// interrupts a paragraph is not in the paragraph, which goes on after
/// the page break.
#[test]
fn issue_38_babel_french_footnote_and_interrupted_quote() {
    let content = odt_content(
        "frenchfn",
        "\\documentclass[french]{article}\n\\usepackage{lipsum}\n\
         \\usepackage[paperheight=10cm]{geometry}\n\\usepackage{babel}\n\\begin{document}\n\
         Foo\\footnote{Bar.}.\n\\begin{quote}\n  \\lipsum[1-5]\n\\end{quote}\n\\end{document}\n",
    );
    assert_eq!(content.matches("<text:note ").count(), 1, "{content}");
    let note = content.split("<text:note ").nth(1).unwrap();
    let note = &note[..note.find("</text:note>").unwrap()];
    assert!(
        note.contains("<text:note-citation>1</text:note-citation>"),
        "{note}"
    );
    assert!(note.contains(">Bar.</text:span>"), "{note}");
    assert!(!content.contains("1. Bar."), "{content}");
    let para = content
        .split("<text:p ")
        .find(|p| p.contains("Pellentesque a"))
        .unwrap_or_else(|| panic!("no paragraph: {content}"));
    assert!(para.contains("nulla. Cum sociis"), "{para}");
    assert!(!para.contains(">1</text:span>"), "{para}");
}

/// The element `element` (`style:header`, `style:footer-left`, ...) of
/// the master page `Standard` in `styles`, if any.
fn master_part<'a>(styles: &'a str, element: &str) -> Option<&'a str> {
    let master = styles
        .split("<style:master-page style:name=\"Standard\"")
        .nth(1)?;
    let master = &master[..master.find("</style:master-page>")?];
    let part = master.split(&format!("<{element}>")).nth(1)?;
    Some(&part[..part.find(&format!("</{element}>"))?])
}

/// Issue #39: fancyhdr's head and foot (set as paragraphs, above and
/// below the text block) are the master page's header and footer: their
/// parts at the left, centre and right (tab stops), the page number a
/// field; they are not in the text.
#[test]
fn issue_39_fancyhdr_head_and_foot() {
    let (content, styles) = odt_xml(
        "fancyhdr",
        "\\documentclass{article}\n\\usepackage{lipsum}\n\\usepackage{fancyhdr}\n\
         \\pagestyle{fancy}\n\\fancyhead[L,C]{}\n\
         \\fancyhead[R]{\\textbf{The performance of new graduates}}\n\
         \\fancyfoot[L]{From: K. Grant}\n\\fancyfoot[C]{To: Dean A. Smith}\n\
         \\fancyfoot[R]{\\thepage}\n\\renewcommand{\\headrulewidth}{0.4pt}\n\
         \\renewcommand{\\footrulewidth}{2pt}\n\
         \\begin{document}\n\\lipsum[1-10]\n\\end{document}\n",
    );
    for t in ["The performance", "K. Grant", "Dean A. Smith"] {
        assert!(!content.contains(t), "{t} in the text: {content}");
    }
    let header = master_part(&styles, "style:header").unwrap_or_else(|| panic!("{styles}"));
    assert!(
        header.contains("The performance of new graduates"),
        "{header}"
    );
    let footer = master_part(&styles, "style:footer").unwrap_or_else(|| panic!("{styles}"));
    let grant = footer.find("From: K. Grant").expect(footer);
    let smith = footer.find("To: Dean A. Smith").expect(footer);
    let number = footer.find("<text:page-number").expect(footer);
    assert!(grant < smith && smith < number, "{footer}");
    assert_eq!(footer.matches("<text:tab/>").count(), 2, "{footer}");
    assert!(styles.contains("style:type=\"right\""), "{styles}");
}

/// Issue #40: titleps's page style (`\sethead`) is the master page's
/// header: its text at the left, the page number at the right.
#[test]
fn issue_40_titleps_head() {
    let (content, styles) = odt_xml(
        "titleps",
        "\\documentclass{article}\n\\usepackage{lipsum}\n\\usepackage{titleps}\n\
         \\newpagestyle{mystyle}[]{\n  \\sethead{Foo}{}{\\thepage}\n  \\headrule\n}\n\
         \\begin{document}\n\\pagestyle{mystyle}\n\\lipsum[1-10]\n\\end{document}\n",
    );
    assert!(!content.contains(">Foo"), "{content}");
    let header = master_part(&styles, "style:header").unwrap_or_else(|| panic!("{styles}"));
    let foo = header.find("Foo").expect(header);
    let number = header.find("<text:page-number").expect(header);
    assert!(foo < number, "{header}");
    assert!(header.contains("<text:tab/>"), "{header}");
    // titleps's style has no foot.
    assert!(master_part(&styles, "style:footer").is_none(), "{styles}");
}

/// The standard page styles: `headings` (the section's title, which
/// changes, and the page number: the number only), `myheadings` (a fixed
/// title), and a first page whose style differs (`\thispagestyle`).
#[test]
fn running_heads_of_standard_page_styles() {
    let (_, styles) = odt_xml(
        "headings",
        "\\documentclass{article}\n\\usepackage{lipsum}\n\\pagestyle{headings}\n\
         \\begin{document}\n\\section{Introduction}\\lipsum[1-6]\n\
         \\section{Method}\\lipsum[7-12]\n\\end{document}\n",
    );
    let header = master_part(&styles, "style:header").unwrap_or_else(|| panic!("{styles}"));
    assert!(header.contains("<text:page-number"), "{header}");
    assert!(
        !header.contains("METHOD") && !header.contains("INTRO"),
        "{header}"
    );
    let (_, styles) = odt_xml(
        "myheadings",
        "\\documentclass{article}\n\\usepackage{lipsum}\n\\pagestyle{myheadings}\n\
         \\markright{My Running Title}\n\\begin{document}\n\\thispagestyle{plain}\n\
         \\lipsum[1-12]\n\\end{document}\n",
    );
    let header = master_part(&styles, "style:header").unwrap_or_else(|| panic!("{styles}"));
    assert!(header.contains("My Running Title"), "{header}");
    assert!(header.contains("<text:page-number"), "{header}");
    // The first page: no head, its number in the foot.
    let first = master_part(&styles, "style:header-first").unwrap_or_else(|| panic!("{styles}"));
    assert!(!first.contains("My Running Title"), "{first}");
    let foot = master_part(&styles, "style:footer-first").unwrap_or_else(|| panic!("{styles}"));
    assert!(foot.contains("<text:page-number"), "{foot}");
}

/// A two-sided document whose odd and even pages differ (fancyhdr's `LE`
/// and `RO`): the even pages' head is the left pages' header.
#[test]
fn running_heads_of_two_sided_documents() {
    let (_, styles) = odt_xml(
        "twoside",
        "\\documentclass[twoside]{article}\n\\usepackage{lipsum}\n\\usepackage{fancyhdr}\n\
         \\pagestyle{fancy}\n\\fancyhf{}\n\\fancyhead[LE,RO]{\\thepage}\n\
         \\fancyhead[RE]{Even head}\n\\fancyhead[LO]{Odd head}\n\
         \\begin{document}\n\\lipsum[1-16]\n\\end{document}\n",
    );
    let right = master_part(&styles, "style:header").unwrap_or_else(|| panic!("{styles}"));
    let left = master_part(&styles, "style:header-left").unwrap_or_else(|| panic!("{styles}"));
    assert!(
        right.contains("Odd head") && !right.contains("Even head"),
        "{right}"
    );
    assert!(
        left.contains("Even head") && !left.contains("Odd head"),
        "{left}"
    );
    assert!(
        right.find("Odd head") < right.find("<text:page-number"),
        "{right}"
    );
    assert!(
        left.find("<text:page-number") < left.find("Even head"),
        "{left}"
    );
}

/// hyperref's `\hyperref[label]{text}`: the text is a link to the label's
/// bookmark; the four-argument form still typesets.
#[test]
fn hyperref_with_a_label_is_a_link() {
    let content = odt_content(
        "hyperreflabel",
        "\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n\
         \\section{Start}\\label{sec:start}\nSee \\hyperref[sec:start]{the start} and\n\
         \\hyperref{https://example.org}{}{}{the site}.\n\\end{document}\n",
    );
    let link = content
        .split("xlink:href=\"#sec:start\"")
        .nth(1)
        .unwrap_or_else(|| panic!("no link: {content}"));
    let link = &link[..link.find("</text:a>").unwrap()];
    assert!(link.contains("the start"), "{link}");
    assert!(
        content.contains("<text:bookmark text:name=\"sec:start\"/>"),
        "{content}"
    );
    assert!(content.contains("the site"), "{content}");
}

/// Verbatim text keeps its runs of spaces (a space per character width of
/// the typewriter font); a proportional font's wide spaces stay one.
#[test]
fn verbatim_keeps_its_spaces() {
    let content = odt_content(
        "verbspaces",
        "\\documentclass{article}\n\\begin{document}\n\\begin{verbatim}\n\
         return 0;   // three\nab      cd\n\\end{verbatim}\n\
         Some words\\hspace{2em}apart.\n\\end{document}\n",
    );
    assert!(
        content.contains("0;<text:s text:c=\"3\"/>// three"),
        "{content}"
    );
    assert!(content.contains("ab<text:s text:c=\"6\"/>cd"), "{content}");
    assert!(!content.contains("words<text:s"), "{content}");
}
