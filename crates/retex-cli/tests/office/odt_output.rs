//! `--output-format=odt`: an article as an OpenDocument text document.

use std::collections::HashMap;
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
    let content = resolved(&file("content.xml"), &file("styles.xml"));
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
    // Headings with outline levels, of the headings' styles.
    assert!(content.contains("<text:h text:style-name=\"Heading_20_1\" text:outline-level=\"1\">"));
    assert!(content.contains(">1 Introduction</text:h>"));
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
    // It is a formula object, which the picture shows until it is edited.
    assert!(
        para.contains("<draw:object xlink:href=\"./Formula1\"")
            && para.contains("<draw:image xlink:href=\"Pictures/"),
        "{para}"
    );
    let formula = file("Formula1/content.xml");
    assert!(
        formula.contains("<mfrac><mi>a</mi><mi>b</mi></mfrac>"),
        "{formula}"
    );
    assert!(
        formula.contains("<annotation encoding=\"StarMath 5.0\">{{a} over {b}}</annotation>"),
        "{formula}"
    );
    assert!(file("Formula1/settings.xml").contains(">10</config:config-item>"));
    assert!(file("META-INF/manifest.xml").contains(
        "manifest:full-path=\"Formula1/\" manifest:media-type=\"application/vnd.oasis.opendocument.formula\""
    ));
    assert!(para.contains(
        "<text:a text:style-name=\"Internet_20_link\" text:visited-style-name=\"Visited_20_Internet_20_Link\" xlink:type=\"simple\" xlink:href=\"https://example.org\">the site</text:a>"
    ), "{para}");
    // The footnote is a note where its mark is, its text in it.
    assert!(
        para.contains("footnote<text:note text:id=\"ftn0\" text:note-class=\"footnote\"><text:note-citation>1</text:note-citation><text:note-body><text:p text:style-name=\"Footnote\">"),
        "{para}"
    );
    assert!(para.contains(">The footnote text.</text:p></text:note-body></text:note>"));
    assert_eq!(content.matches("The footnote text.").count(), 1);
    // The list is a list, of the named list style of bullets.
    assert_eq!(content.matches("<text:list-item>").count(), 2, "{content}");
    assert!(
        content.contains("<text:list text:style-name=\"List_20_Bullet\">"),
        "{content}"
    );
    assert!(file("styles.xml").contains("<text:list-style style:name=\"List_20_Bullet\" style:display-name=\"List Bullet\"><text:list-level-style-bullet text:level=\"1\""));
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
    assert!(styled("A black box.").contains("style:parent-style-name=\"Figure\""));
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
        content.contains("text:ref-name=\"fig:number\">1</text:bookmark-ref>"),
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
    assert!(table.contains(">Name<") && table.contains(">Value<"));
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
    let file = |n: &str| {
        let f = files.iter().find(|f| f.0 == n).unwrap();
        String::from_utf8(f.1.clone()).unwrap()
    };
    let content = resolved(&file("content.xml"), &file("styles.xml"));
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
/// Inter (TeX Live's `inter`) has 2048 units per em and CFF outlines:
/// LuaTeX writes its `Tf` size as 1000/2048 of the font's size, the
/// font's own matrix making up the rest. The text keeps TeX's size.
#[test]
fn a_cff_font_of_2048_units_per_em_keeps_its_size() {
    let (content, styles) = odt_xml(
        "inter",
        r"\documentclass[10pt]{article}
\usepackage{fontspec}
\setmainfont{Inter}
\begin{document}
Some text in Inter, long enough to fill a line or two of the page, so
that the paragraph has a size of its own in the document's styles.
\end{document}
",
    );
    let sizes: Vec<f64> = format!("{content}{styles}")
        .split("fo:font-size=\"")
        .skip(1)
        .filter_map(|s| s.split("pt\"").next()?.parse().ok())
        .collect();
    assert!(sizes.iter().any(|s| (s - 10.0).abs() < 0.05), "{sizes:?}");
    assert!(sizes.iter().all(|&s| s > 6.0), "{sizes:?}");
}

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
/// directory of its own named after `name`, its styles resolved (see
/// [`resolved`]).
pub fn odt_content(name: &str, tex: &str) -> String {
    odt_xml(name, tex).0
}

/// A style of the document: the style it derives from, its paragraph
/// and text properties (qualified names), the elements in its
/// paragraph properties (tab stops), whether it is automatic.
#[derive(Clone, Default)]
struct Def {
    parent: Option<String>,
    master: Option<String>,
    para: Vec<(String, String)>,
    children: String,
    text: Vec<(String, String)>,
    automatic: bool,
}

fn defs(xml: &str, automatic: bool, out: &mut HashMap<(String, String), Def>) {
    let doc = roxmltree::Document::parse(xml).expect("XML");
    let qname = |n: roxmltree::Node, a: &roxmltree::Attribute| match a
        .namespace()
        .and_then(|ns| n.lookup_prefix(ns))
    {
        Some(p) => format!("{p}:{}", a.name()),
        None => a.name().to_owned(),
    };
    for st in doc.descendants().filter(|n| n.tag_name().name() == "style") {
        let attr = |k: &str| {
            st.attributes()
                .find(|a| a.name() == k)
                .map(|a| a.value().to_owned())
        };
        let (Some(name), Some(family)) = (attr("name"), attr("family")) else {
            continue;
        };
        let in_auto = st
            .ancestors()
            .any(|a| a.tag_name().name() == "automatic-styles");
        let mut d = Def {
            parent: attr("parent-style-name"),
            master: attr("master-page-name"),
            automatic: automatic && in_auto,
            ..Def::default()
        };
        for c in st.children().filter(|c| c.is_element()) {
            let attrs = c.attributes().map(|a| (qname(c, &a), a.value().to_owned()));
            match c.tag_name().name() {
                "paragraph-properties" => {
                    d.para = attrs.collect();
                    for e in c.children().filter(|e| e.is_element()) {
                        d.children.push_str(&xml[e.range()]);
                    }
                }
                "text-properties" => d.text = attrs.collect(),
                _ => {}
            }
        }
        out.insert((family, name), d);
    }
}

/// `content` with its automatic paragraph and text styles, and the named
/// ones its paragraphs and spans use, resolved: each defined (in place of
/// the automatic styles) with all the properties it has through the
/// styles it derives from, its parent the named style of its role. The
/// tests read the properties a paragraph or a run has wherever its
/// styles put them.
fn resolved(content: &str, styles: &str) -> String {
    let mut all = HashMap::new();
    defs(styles, false, &mut all);
    defs(content, true, &mut all);
    let resolve = |family: &str, name: &str| -> Def {
        let mut chain = Vec::new();
        let mut n = Some(name.to_owned());
        while let Some(k) = n {
            let Some(d) = all.get(&(family.to_owned(), k.clone())) else {
                break;
            };
            chain.push((k, d.clone()));
            n = d.parent.clone();
        }
        // The role: the first named style of the chain.
        let mut out = Def {
            parent: chain
                .iter()
                .find(|(_, d)| !d.automatic)
                .map(|(k, _)| k.clone()),
            master: chain.first().and_then(|(_, d)| d.master.clone()),
            ..Def::default()
        };
        for (_, d) in chain.iter().rev() {
            for (k, v) in &d.para {
                out.para.retain(|(a, _)| a != k);
                out.para.push((k.clone(), v.clone()));
            }
            for (k, v) in &d.text {
                out.text.retain(|(a, _)| a != k);
                out.text.push((k.clone(), v.clone()));
            }
            if !d.children.is_empty() {
                out.children = d.children.clone();
            }
        }
        out
    };
    let used = |attr: &str| -> Vec<String> {
        let mut v: Vec<String> = content
            .match_indices(attr)
            .map(|(i, m)| {
                let r = &content[i + m.len()..];
                r[..r.find('"').unwrap()].to_owned()
            })
            .collect();
        v.sort();
        v.dedup();
        v
    };
    let mut defs_xml = String::new();
    let names: Vec<String> = used("text:style-name=\"");
    for name in names {
        for family in ["paragraph", "text"] {
            if !all.contains_key(&(family.to_owned(), name.clone())) {
                continue;
            }
            let d = resolve(family, &name);
            let mut x = format!("<style:style style:name=\"{name}\" style:family=\"{family}\"");
            if let Some(p) = &d.parent {
                x.push_str(&format!(" style:parent-style-name=\"{p}\""));
            }
            if let Some(m) = &d.master {
                x.push_str(&format!(" style:master-page-name=\"{m}\""));
            }
            x.push('>');
            if family == "paragraph" {
                x.push_str("<style:paragraph-properties");
                for (k, v) in &d.para {
                    x.push_str(&format!(" {k}=\"{v}\""));
                }
                x.push_str(&format!(">{}</style:paragraph-properties>", d.children));
            }
            x.push_str("<style:text-properties");
            for (k, v) in &d.text {
                x.push_str(&format!(" {k}=\"{v}\""));
            }
            x.push_str("/></style:style>\n");
            defs_xml.push_str(&x);
        }
    }
    // The other automatic styles (lists, tables, sections, pictures) as
    // they are.
    let start = content.find("<office:automatic-styles>").unwrap() + 25;
    let end = content.find("</office:automatic-styles>").unwrap();
    let doc = roxmltree::Document::parse(content).unwrap();
    let mut others = String::new();
    if let Some(a) = doc
        .descendants()
        .find(|n| n.tag_name().name() == "automatic-styles")
    {
        for c in a.children().filter(|c| c.is_element()) {
            let family = c
                .attributes()
                .find(|a| a.name() == "family")
                .map(|a| a.value());
            if !matches!(family, Some("paragraph" | "text")) {
                others.push_str(&content[c.range()]);
                others.push('\n');
            }
        }
    }
    format!(
        "{}\n{others}{defs_xml}{}",
        &content[..start],
        &content[end..]
    )
}

/// The content and the styles of the ODT that retex makes of document
/// `tex`, in a directory of its own named after `name`.
pub fn odt_xml(name: &str, tex: &str) -> (String, String) {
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
    let styles = file("styles.xml");
    (resolved(&file("content.xml"), &styles), styles)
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
        // label a bookmark, the number one that the reference repeats.
        let after = content.split("</table:table>").nth(2).unwrap();
        let caption = after.split("</text:p>").next().unwrap();
        assert!(caption.contains("text:name=\"Table\""), "{caption}");
        assert!(caption.contains("An interesting table"), "{caption}");
        assert!(caption.contains("<text:bookmark text:name=\"tab-passionnant\"/>"));
        assert!(
            content.contains("text:ref-name=\"tab-passionnant:number\""),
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
    for want in ["section.1", "section*.2", "section.2", "page.1", "page.2"] {
        assert!(
            links.iter().any(|l| l == want),
            "no link to {want}: {links:?}"
        );
    }
    assert!(content.contains("text:ref-name=\"two\""), "{content}");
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
            "<style:style style:name=\"{name}\" style:family=\"text\""
        ))
        .nth(1)
        .or_else(|| {
            content
                .split(&format!(
                    "<style:style style:name=\"{name}\" style:family=\"paragraph\""
                ))
                .nth(1)
        })
        .unwrap_or_else(|| panic!("no text style {name}"));
    &def[..def.find("</style:style>").unwrap()]
}

/// The style of the run whose text ends with `text` in `content`: of the
/// span that holds it, or of its paragraph (text outside spans).
fn span_style<'a>(content: &'a str, text: &str) -> &'a str {
    let at = content
        .find(&format!("{text}<"))
        .unwrap_or_else(|| panic!("no run {text}: {content}"));
    let before = &content[..at];
    let para = before
        .rfind("<text:p ")
        .max(before.rfind("<text:h "))
        .unwrap();
    let open = before.rfind("<text:span ").filter(|&o| o > para);
    let close = before.rfind("</text:span>");
    let start = match open {
        Some(o) if close.is_none_or(|c| c < o) => o,
        _ => para,
    };
    let name = &content[start..];
    let name = &name[name.find("text:style-name=\"").unwrap() + 17..];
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
    for plain in ["Plain words.", "and "] {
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
    assert!(note.contains(">Bar.</text:p>"), "{note}");
    assert!(!content.contains("1. Bar."), "{content}");
    let para = content
        .split("<text:p ")
        .find(|p| p.contains("Pellentesque a"))
        .unwrap_or_else(|| panic!("no paragraph: {content}"));
    assert!(para.contains("nulla. Cum sociis"), "{para}");
    assert!(
        !para.contains(">1</text:span>") && !para.contains(" 1 "),
        "{para}"
    );
}

/// The element `element` (`style:header`, `style:footer-left`, ...) of
/// the master page `Standard` in `styles`, if any.
fn master_part<'a>(styles: &'a str, element: &str) -> Option<&'a str> {
    master_part_of(styles, "Standard", element)
}

/// The element `element` of the master page `master` in `styles`, if
/// any.
fn master_part_of<'a>(styles: &'a str, master: &str, element: &str) -> Option<&'a str> {
    let master = master_of(styles, master)?;
    let part = master.split(&format!("<{element}>")).nth(1)?;
    Some(&part[..part.find(&format!("</{element}>"))?])
}

/// The master page `name` in `styles` (its attributes and content), if
/// any.
fn master_of<'a>(styles: &'a str, name: &str) -> Option<&'a str> {
    let master = styles
        .split(&format!("<style:master-page style:name=\"{name}\""))
        .nth(1)?;
    Some(&master[..master.find("</style:master-page>")?])
}

/// The definition of the paragraph style of the heading or paragraph
/// whose text starts with `text` in `content`.
fn style_of_text<'a>(content: &'a str, text: &str) -> &'a str {
    let at = content
        .find(text)
        .unwrap_or_else(|| panic!("no {text}: {content}"));
    let p = content[..at]
        .rfind("<text:h ")
        .max(content[..at].rfind("<text:p "))
        .unwrap();
    let name = content[p..].split('"').nth(1).unwrap();
    let def = content
        .split(&format!("<style:style style:name=\"{name}\""))
        .nth(1)
        .unwrap();
    &def[..def.find("</style:style>").unwrap()]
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

/// The standard page styles: `headings` (the section's number and title,
/// which change: a chapter field, and the page number), `myheadings` (a
/// fixed title), and a first page whose style differs (`\thispagestyle`).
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
    assert!(
        header.contains("<text:chapter text:display=\"name\" text:outline-level=\"1\">"),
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
    // The first page (a master page of its own, followed by the
    // standard pages): no head, its number in the foot.
    let first = master_of(&styles, "First_20_Page").unwrap_or_else(|| panic!("{styles}"));
    assert!(
        first.contains("style:next-style-name=\"Standard\""),
        "{first}"
    );
    assert!(!first.contains("<style:header>"), "{first}");
    let foot = master_part_of(&styles, "First_20_Page", "style:footer").expect(first);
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
    // The even pages' margins are the odd pages' mirrored.
    assert!(styles.contains("style:page-usage=\"mirrored\""), "{styles}");
    // One-sided: the same margins on every page.
    let (_, styles) = odt_xml(
        "oneside",
        "\\documentclass{article}\n\\usepackage{lipsum}\n\
         \\begin{document}\n\\lipsum[1-16]\n\\end{document}\n",
    );
    assert!(!styles.contains("mirrored"), "{styles}");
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

/// Issue #42: a chapter's first page has `plain`'s foot (the page
/// number) and not titleps's head: a master page `Chapter` of its own,
/// followed by the standard pages, that the chapter's heading starts.
#[test]
fn issue_42_chapter_pages_have_their_own_page_style() {
    let (content, styles) = odt_xml(
        "chapterpage",
        "\\documentclass{book}\n\\usepackage{lipsum}\n\\usepackage{titleps}\n\
         \\newpagestyle{mystyle}{\\sethead{}{Foo}{\\thepage}\\headrule}\n\
         \\pagestyle{mystyle}\n\\begin{document}\n\\chapter{A chapter}\n\\lipsum[1-30]\n\
         \\chapter{Another chapter}\n\\lipsum[1-30]\n\\end{document}\n",
    );
    let header = master_part(&styles, "style:header").unwrap_or_else(|| panic!("{styles}"));
    assert!(header.contains("Foo"), "{header}");
    assert!(master_part(&styles, "style:footer").is_none(), "{styles}");
    let chapter = master_of(&styles, "Chapter").unwrap_or_else(|| panic!("{styles}"));
    assert!(!chapter.contains("<style:header>"), "{chapter}");
    assert!(
        chapter.contains("style:next-style-name=\"Standard\""),
        "{chapter}"
    );
    let foot = master_part_of(&styles, "Chapter", "style:footer").expect(chapter);
    assert!(foot.contains("<text:page-number"), "{foot}");
    for title in ["A chapter", "Another chapter"] {
        let style = style_of_text(&content, title);
        assert!(
            style.contains("style:master-page-name=\"Chapter\""),
            "{title}: {style}"
        );
    }
}

/// Issue #43: book's running heads that change (`CHAPTER 1. A CHAPTER`
/// on the left pages, `1.1. A SECTION` on the right ones) are chapter
/// fields in capitals; the chapter's label (`Chapter 1`) is the outline
/// numbering's, so that the fields show its number and its title apart.
#[test]
fn issue_43_book_heads_are_chapter_fields() {
    let (content, styles) = odt_xml(
        "bookheads",
        "\\documentclass{book}\n\\usepackage{lipsum}\n\\begin{document}\n\
         \\chapter{A chapter}\n\\section{A section}\n\\lipsum[1-20]\n\
         \\section{Another section}\n\\lipsum[21-40]\n\
         \\chapter{Second chapter}\n\\section{Third section}\n\\lipsum[1-20]\n\\end{document}\n",
    );
    let left = master_part(&styles, "style:header-left").unwrap_or_else(|| panic!("{styles}"));
    let number = "<text:chapter text:display=\"number\" text:outline-level=\"1\">Chapter ";
    let name = "</text:chapter>. <text:chapter text:display=\"name\" text:outline-level=\"1\">";
    assert!(left.contains(number) && left.contains(name), "{left}");
    assert!(left.find("<text:page-number") < left.find(number), "{left}");
    let right = master_part(&styles, "style:header").unwrap_or_else(|| panic!("{styles}"));
    assert!(
        right.contains("<text:chapter text:display=\"name\" text:outline-level=\"2\">"),
        "{right}"
    );
    // In capitals: the spans' style.
    for part in [left, right] {
        let span = part
            .split("<text:chapter")
            .next()
            .and_then(|s| s.rsplit("<text:span text:style-name=\"").next())
            .and_then(|s| s.split('"').next())
            .unwrap();
        let def = styles
            .split(&format!("<style:style style:name=\"{span}\""))
            .nth(1)
            .unwrap_or_else(|| panic!("{span}: {styles}"));
        let def = &def[..def.find("</style:style>").unwrap()];
        assert!(def.contains("fo:text-transform=\"uppercase\""), "{def}");
    }
    // The label is the outline numbering's, the heading's text the title.
    assert!(
        styles.contains("style:num-format=\"1\" style:num-prefix=\"Chapter \""),
        "{styles}"
    );
    assert!(!content.contains(">Chapter 1<"), "{content}");
    let h = content.find(">A chapter<").unwrap();
    let h = &content[content[..h].rfind("<text:h ").unwrap()..h];
    assert!(!h.contains("text:is-list-header"), "{h}");
    // The chapters' first pages: their own master page.
    assert!(master_of(&styles, "Chapter").is_some(), "{styles}");
}

/// Issue #44: `\frontmatter`'s pages are numbered in roman numerals (a
/// master page of the format, the chapter's as well), `\mainmatter`'s
/// in arabic numerals from 1 (the chapter's heading starts the number);
/// book's heads are chapter fields in both, the unnumbered chapter
/// without a number of the outline.
#[test]
fn issue_44_frontmatter_and_mainmatter_page_numbers() {
    let (content, styles) = odt_xml(
        "frontmatter",
        "\\documentclass{book}\n\\usepackage{lipsum}\n\\begin{document}\n\\frontmatter\n\
         \\chapter{Preface}\n\\lipsum[1-20]\n\\mainmatter\n\\chapter{A chapter}\n\
         \\section{A section}\n\\lipsum[1-20]\n\\end{document}\n",
    );
    // The roman pages' layouts.
    for name in ["Roman_20_Pages", "Roman_20_Chapter"] {
        let master = master_of(&styles, name).unwrap_or_else(|| panic!("{name}: {styles}"));
        let layout = master
            .split("style:page-layout-name=\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap();
        let def = styles
            .split(&format!("<style:page-layout style:name=\"{layout}\""))
            .nth(1)
            .unwrap();
        let def = &def[..def.find("</style:page-layout>").unwrap()];
        assert!(def.contains("style:num-format=\"i\""), "{def}");
    }
    let roman = master_of(&styles, "Roman_20_Chapter").unwrap();
    assert!(
        roman.contains("style:next-style-name=\"Roman_20_Pages\""),
        "{roman}"
    );
    // The preface starts the roman pages; the chapter the arabic ones,
    // from 1.
    let preface = style_of_text(&content, "Preface");
    assert!(
        preface.contains("style:master-page-name=\"Roman_20_Chapter\""),
        "{preface}"
    );
    let chapter = style_of_text(&content, "A chapter");
    assert!(
        chapter.contains("style:master-page-name=\"Chapter\"")
            && chapter.contains("style:page-number=\"1\""),
        "{chapter}"
    );
    // The preface: no number; its heads its title.
    let h = content.find(">Preface<").unwrap();
    let h = &content[content[..h].rfind("<text:h ").unwrap()..h];
    assert!(h.contains("text:is-list-header=\"true\""), "{h}");
    let left = master_part_of(&styles, "Roman_20_Pages", "style:header-left")
        .unwrap_or_else(|| panic!("{styles}"));
    assert!(
        left.contains("<text:chapter text:display=\"name\" text:outline-level=\"1\">Preface"),
        "{left}"
    );
    let left = master_part(&styles, "style:header-left").unwrap_or_else(|| panic!("{styles}"));
    assert!(left.contains("text:display=\"number\""), "{left}");
}

/// Issue #48: babel-french's notes show their number full size, followed
/// by a full stop, at the indent of the text (the notes' configuration and
/// its citation style); kpfonts' marks (superior figures, `¹`) are the
/// marks of their notes, which are notes and not body text.
#[test]
fn issue_48_french_footnotes() {
    for (name, fonts) in [("frenchnum", ""), ("frenchkp", "\\usepackage{kpfonts}\n")] {
        let (content, styles) = odt_xml(
            name,
            &format!(
                "\\documentclass[french]{{article}}\n{fonts}\\usepackage{{babel}}\n\
                 \\begin{{document}}\nFoo\\footnote{{Bar.}}.\n\\end{{document}}\n"
            ),
        );
        assert_eq!(
            content.matches("<text:note ").count(),
            1,
            "{name}: {content}"
        );
        let note = content.split("<text:note ").nth(1).unwrap();
        let note = &note[..note.find("</text:note>").unwrap()];
        assert!(
            note.contains("<text:note-citation>1</text:note-citation>"),
            "{name}: {note}"
        );
        assert!(!content.contains("1. Bar."), "{name}: {content}");
        assert!(!content.contains('¹'), "{name}: {content}");
        let config = styles
            .split("<text:notes-configuration ")
            .nth(1)
            .unwrap_or_else(|| panic!("{styles}"));
        assert!(
            config[..config.find("/>").unwrap()].contains("style:num-suffix=\". \""),
            "{name}: {config}"
        );
        let symbol = styles
            .split("style:name=\"Footnote_20_Symbol\"")
            .nth(1)
            .unwrap();
        let symbol = &symbol[..symbol.find("</style:style>").unwrap()];
        assert!(!symbol.contains("super"), "{name}: {symbol}");
        assert!(symbol.contains("fo:font-size=\"7.97"), "{name}: {symbol}");
        // The note's paragraph indented.
        let p = note.split("<text:p text:style-name=\"").nth(1).unwrap();
        let p = &p[..p.find('"').unwrap()];
        let def = content
            .split(&format!("<style:style style:name=\"{p}\""))
            .nth(1)
            .unwrap();
        let def = &def[..def.find("</style:style>").unwrap()];
        assert!(!def.contains("fo:text-indent=\"0pt\""), "{name}: {def}");
    }
}

/// The paragraph style named `name`'s definition in `content`.
fn para_style<'a>(content: &'a str, name: &str) -> &'a str {
    let def = content
        .split(&format!("<style:style style:name=\"{name}\""))
        .nth(1)
        .unwrap_or_else(|| panic!("no style {name}: {content}"));
    &def[..def.find("</style:style>").unwrap()]
}

/// Issue #46: stretched skips between pictures (`\hspace*{\stretch{1}}`)
/// are tabs to where TeX put the pictures, the first picture indented;
/// geometry's `showframe`, which widens the page's box, does not move
/// the text block.
#[test]
fn issue_46_stretched_skips_between_pictures() {
    let (content, styles) = odt_xml(
        "hstretch",
        "\\documentclass{article}\n\\usepackage{graphicx}\n\
         \\usepackage[showframe]{geometry}\n\\begin{document}\n\
         \\hspace*{\\stretch{1}}\\includegraphics[height=1.5cm]{example-image-a}%\n\
         \\hspace*{\\stretch{1}}\\includegraphics[height=1.5cm]{example-image-b}%\n\
         \\hspace*{\\stretch{1}}\\includegraphics[height=1.5cm]{example-image-c}%\n\
         \\hspace*{\\stretch{1}}\n\\end{document}\n",
    );
    let p = content
        .split("<text:p text:style-name=\"")
        .find(|p| p.contains("<svg:title>C</svg:title>"))
        .unwrap_or_else(|| panic!("{content}"));
    assert_eq!(p.matches("<text:tab/>").count(), 2, "{p}");
    let def = para_style(&content, &p[..p.find('"').unwrap()]);
    assert_eq!(def.matches("<style:tab-stop ").count(), 2, "{def}");
    let indent = def.split("fo:text-indent=\"").nth(1).unwrap();
    let indent: f64 = indent[..indent.find("pt").unwrap()].parse().unwrap();
    assert!(indent > 50.0, "{def}");
    // geometry's left margin: 0.15 of the paper's width (91.8pt).
    assert!(styles.contains("fo:margin-left=\"91.8"), "{styles}");
}

/// Issue #45: a picture in fancyhdr's head is the header's, a picture
/// anchored as a character, its file in the package; it is not in the
/// text, and the header is as high as the picture. The head's parts, which
/// come first on each page, do not end the paragraph that the page break
/// interrupted.
#[test]
fn issue_45_picture_in_a_fancyhdr_head() {
    let (content, styles) = odt_xml(
        "headpic",
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\usepackage{lipsum}\n\
         \\usepackage{fancyhdr}\n\\setlength{\\headheight}{35pt}\n\\pagestyle{fancy}\n\
         \\fancyhead[C]{\\includegraphics[height=1cm]{example-image}}\n\
         \\begin{document}\n\\lipsum[1-12]\n\\end{document}\n",
    );
    assert!(!content.contains("<draw:frame"), "{content}");
    let header = master_part(&styles, "style:header").unwrap_or_else(|| panic!("{styles}"));
    assert!(
        header.contains("<draw:frame draw:style-name=\"MGr1\" text:anchor-type=\"as-char\""),
        "{header}"
    );
    assert!(header.contains("<svg:title>Image</svg:title>"), "{header}");
    assert!(
        styles.contains("<style:style style:name=\"MGr1\" style:family=\"graphic\">"),
        "{styles}"
    );
    let height = styles
        .split("<style:header-style><style:header-footer-properties fo:min-height=\"")
        .nth(1)
        .unwrap_or_else(|| panic!("{styles}"));
    let height: f64 = height[..height.find("pt").unwrap()].parse().unwrap();
    assert!(height > 28.0, "{styles}");
    // Each paragraph one, across the page breaks (lipsum's paragraphs are
    // 12 here).
    assert_eq!(content.matches("<text:p ").count(), 12, "{content}");
}

/// The space above the paragraph whose text starts with `text`.
fn space_above(content: &str, text: &str) -> f64 {
    let style = style_of_text(content, text);
    let top = style
        .split("fo:margin-top=\"")
        .nth(1)
        .unwrap_or_else(|| panic!("{text}: {style}"));
    top[..top.find("pt").unwrap()].parse().unwrap()
}

/// A `\thanks` note, which `\maketitle` sets with a mark and a note text
/// of its own, is a note of the author's mark; the text's notes keep
/// theirs (the same symbols, the counter restarting after the title).
#[test]
fn thanks_is_a_note_of_the_authors_mark() {
    let content = odt_content(
        "thanks",
        "\\documentclass{article}\n\\renewcommand{\\thefootnote}{\\fnsymbol{footnote}}\n\
         \\title{A Title}\n\\author{An Author\\thanks{An address.}}\n\\date{}\n\
         \\begin{document}\n\\maketitle\nText\\footnote{A note.} and more.\n\\end{document}\n",
    );
    let notes: Vec<&str> = content.split("<text:note ").skip(1).collect();
    assert_eq!(notes.len(), 2, "{content}");
    let author = content.find("An Author").unwrap();
    let first = content.find("<text:note ").unwrap();
    assert!(
        author < first && first < content.find(">Text<").unwrap(),
        "{content}"
    );
    assert!(
        notes[0].contains("An address.") && notes[0].contains("text:label=\"∗\""),
        "{content}"
    );
    assert!(!notes[0].contains("∗</text:span>"), "{content}");
    assert!(
        notes[1].contains("A note.") && notes[1].contains("text:label=\"∗\""),
        "{content}"
    );
}

/// The numbers of the notes in the notes are TeX's marks: their font and
/// size, raised as TeX raises them; the note's first line keeps the
/// mark's indent.
#[test]
fn footnote_marks_in_the_notes_are_texs() {
    let (content, styles) = odt_xml(
        "marks",
        "\\documentclass{article}\n\\begin{document}\nA claim\\footnote{The first note.} and \
         another.\\footnote{The second note, which is a little longer so that it takes more \
         than one line at the foot of the page, as notes often do.}\n\\end{document}\n",
    );
    let symbol = styles
        .split("style:name=\"Footnote_20_Symbol\"")
        .nth(1)
        .and_then(|s| s.split("</style:style>").next())
        .unwrap_or_else(|| panic!("{styles}"));
    assert!(symbol.contains("fo:font-size=\"5.97"), "{symbol}");
    assert!(
        symbol.contains("style:font-name=\"LM Roman 6\""),
        "{symbol}"
    );
    assert!(symbol.contains("% 100%\""), "{symbol}");
    let note = content.split("<text:note-body>").nth(2).unwrap();
    let style = note.split("text:style-name=\"").nth(1).unwrap();
    let style = &style[..style.find('"').unwrap()];
    let props = content
        .split(&format!("style:name=\"{style}\""))
        .nth(1)
        .unwrap();
    let indent = props.split("fo:text-indent=\"").nth(1).unwrap();
    let indent: f64 = indent[..indent.find("pt").unwrap()].parse().unwrap();
    assert!(indent > 5.0 && indent < 15.0, "{indent}: {props}");
}

/// A description's items, and enumitem's `leftmargin=*` items whose
/// labels are words, after a list are no items of its last item: they are
/// paragraphs at the margin, their lines after the first indented.
#[test]
fn description_items_after_a_list_are_at_the_margin() {
    let content = odt_content(
        "descr",
        "\\documentclass{article}\n\\usepackage{enumitem}\n\\begin{document}\n\
         \\begin{enumerate}\n\\item One\n\\item Two\n\\end{enumerate}\n\
         \\begin{description}\n\\item[Term] Its description, long enough to run onto a \
         second line of the page so that the hanging indentation shows.\n\\end{description}\n\
         \\begin{enumerate}[label=\\textbf{Step \\arabic*.}, leftmargin=*]\n\
         \\item Bold labels\n\\end{enumerate}\n\\end{document}\n",
    );
    let body = &content[content.find("<office:body>").unwrap()..];
    for text in ["Term", "Step 1."] {
        let at = body
            .find(&format!(">{text}<"))
            .unwrap_or_else(|| panic!("{text}: {body}"));
        let before = &body[..at];
        assert!(
            before.matches("<text:list ").count() == before.matches("</text:list>").count(),
            "{text} in a list: {content}"
        );
    }
    let style = style_of_text(&content, "Term");
    let indent = style.split("fo:text-indent=\"").nth(1).unwrap();
    let indent: f64 = indent[..indent.find("pt").unwrap()].parse().unwrap();
    assert!(indent < -20.0, "{indent}: {style}");
}

/// `\underline` (a formula of a box over a rule) is underlined text, not
/// a picture; `\underline` of a fraction stays a picture.
#[test]
fn underline_is_underlined_text() {
    let content = odt_content(
        "uline",
        "\\documentclass{article}\n\\begin{document}\nSome \\underline{underlined} text, \
         $\\underline{\\frac{a}{b}}$.\n\\end{document}\n",
    );
    let style = text_style(&content, span_style(&content, "underlined"));
    assert!(
        style.contains("style:text-underline-style=\"solid\""),
        "{style}: {content}"
    );
    assert_eq!(content.matches("<draw:frame").count(), 1, "{content}");
}

/// Minipages side by side are the cells of a table without borders (a
/// cell for the gap between them too); a `\bigskip` between lines of
/// pictures is the space above the second.
#[test]
fn minipages_side_by_side_are_a_table() {
    let content = odt_content(
        "sidebyside",
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\setlength{\\parindent}{0pt}\n\
         \\begin{document}\n\\includegraphics[width=0.2\\linewidth]{example-image-a}\n\n\
         \\bigskip\n\\includegraphics[width=0.2\\linewidth]{example-image-b}\n\n\\bigskip\n\
         \\begin{minipage}[t]{0.45\\linewidth}\nLeft text\n\\end{minipage}\\hfill\n\
         \\begin{minipage}[t]{0.45\\linewidth}\nRight text\n\\end{minipage}\n\\end{document}\n",
    );
    let tables = tables_of(&content);
    assert_eq!(tables.len(), 1, "{content}");
    let table = tables[0];
    assert_eq!(table.matches("<table:table-column ").count(), 3, "{table}");
    assert_eq!(table.matches("<table:table-row").count(), 1, "{table}");
    assert!(
        table.contains("Left text") && table.contains("Right text"),
        "{table}"
    );
    let left = table.find("Left text").unwrap();
    assert!(
        table[left..].matches("<table:table-cell").count() == 2,
        "{table}"
    );
    let images: Vec<&str> = content.split("<draw:frame").skip(1).collect();
    assert_eq!(images.len(), 2, "{content}");
    let second = &content[..content.find(images[1]).unwrap()];
    let p = &second[second.rfind("<text:p text:style-name=\"").unwrap() + 25..];
    let name = &p[..p.find('"').unwrap()];
    let style = content
        .split(&format!("style:name=\"{name}\""))
        .nth(1)
        .unwrap();
    let top = style.split("fo:margin-top=\"").nth(1).unwrap();
    let top: f64 = top[..top.find("pt").unwrap()].parse().unwrap();
    assert!(top > 8.0 && top < 16.0, "{top}: {content}");
}

/// Issue #47: on a page that is a page in Writer too (it starts the
/// document or follows one TeX ended early, and ends early), stretched
/// spaces are TeX's whole, at the top of the page too: text that
/// `\vspace*{\stretch{1}}` centres, a title page's parts. On pages that
/// flow, the spaces stay at most a few lines.
#[test]
fn issue_47_stretched_vertical_spaces() {
    let content = odt_content(
        "vstretch",
        "\\documentclass{article}\n\\usepackage[showframe]{geometry}\n\\begin{document}\n\
         \\vspace*{\\stretch{1}}%\nFoo%\n\\vspace*{\\stretch{1}}%\n\\end{document}\n",
    );
    let foo = space_above(&content, "Foo");
    assert!(foo > 250.0 && foo < 300.0, "{foo}: {content}");
    let content = odt_content(
        "titlepage",
        "\\documentclass{article}\n\\usepackage{lipsum}\n\\begin{document}\n\
         \\vspace*{\\fill}\n\\begin{center}\n{\\Huge The Title}\n\\end{center}\n\\vfill\n\
         \\begin{center}\nThe University\n\\end{center}\n\\newpage\n\\lipsum[1-6]\n\n\
         \\vfill\nThe end.\n\\newpage\n\\lipsum[7-12]\n\\end{document}\n",
    );
    let title = space_above(&content, "The Title");
    assert!(title > 200.0, "{title}: {content}");
    let university = space_above(&content, "The University");
    assert!(university > 200.0, "{university}: {content}");
    // (A page that does not start a page in Writer.)
    let end = space_above(&content, "The end.");
    assert!(end < 60.0, "{end}: {content}");
    // A page that the spaces fill to its last line: they leave room for
    // Writer's taller lines, and the last line stays on the page (TeX's
    // text block is 550pt high, the lines 12pt).
    let content = odt_content(
        "vthirds",
        "\\documentclass{article}\n\\begin{document}\nTop.\n\\vspace{\\stretch{1}}\n\n\
         One third.\n\\vspace{\\stretch{2}}\n\nBottom.\n\\end{document}\n",
    );
    let (third, bottom) = (
        space_above(&content, "One third."),
        space_above(&content, "Bottom."),
    );
    assert!(
        third > 150.0 && bottom > 300.0,
        "{third} {bottom}: {content}"
    );
    assert!(third + bottom < 550.0 - 36.0 - 15.0, "{third} {bottom}");
}

/// A tcolorbox of text (with a title, a verbatim line, LaTeX's
/// verbatim): paragraphs with the box's rules, padding and background,
/// the last of each box ending its border; verbatim lines preformatted,
/// their indent spaces. A box of a fixed height stays a picture.
#[test]
fn a_box_of_text_is_paragraphs_with_borders() {
    let tex = r"\documentclass{article}
\usepackage{tcolorbox,fancyvrb}
\begin{document}
Before.
\begin{tcolorbox}[colback=yellow!10, colframe=red, title=Note]
Inside the box.

A second paragraph.
\end{tcolorbox}
\begin{tcolorbox}
\begin{Verbatim}
$ retex doc.tex
  indented
\end{Verbatim}
\end{tcolorbox}
\begin{verbatim}
plain
   three
\end{verbatim}
\begin{tcolorbox}[height=3cm]
A picture.
\end{tcolorbox}
\end{document}
";
    let (content, styles) = odt_xml("textbox", tex);
    let style_of = |text: &str| {
        let at = content
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {content}"));
        let open = content[..at].rfind("<text:p text:style-name=\"").unwrap();
        let name = content[open + 25..].split('"').next().unwrap();
        let def = content
            .find(&format!("<style:style style:name=\"{name}\""))
            .unwrap();
        content[def..]
            .split("</style:style>")
            .next()
            .unwrap()
            .to_owned()
    };
    let inside = style_of(">Inside the box.<");
    assert!(
        inside.contains("fo:border-left=\"1.417pt solid #ff0000\""),
        "{inside}"
    );
    assert!(
        inside.contains("fo:background-color=\"#ffffe5\""),
        "{inside}"
    );
    assert!(inside.contains("fo:padding-left=\"14.173pt\""), "{inside}");
    assert!(!inside.contains("join-border"), "{inside}");
    let second = style_of(">A second paragraph.<");
    assert!(second.contains("style:join-border=\"false\""), "{second}");
    // The title on its background (tcolorbox's grey).
    assert!(style_of(">Note<").contains("fo:background-color=\"#808080\""));
    // Verbatim lines: preformatted, in their boxes, indented by spaces.
    let line = style_of(">$ retex doc.tex<");
    assert!(
        line.contains("Preformatted_20_Text") && line.contains("fo:border-top"),
        "{line}"
    );
    assert!(
        content.contains("<text:s text:c=\"2\"/>indented"),
        "{content}"
    );
    assert!(style_of(">plain<").contains("Preformatted_20_Text"));
    assert!(content.contains("<text:s text:c=\"3\"/>three"), "{content}");
    assert!(styles.contains("style:name=\"Preformatted_20_Text\""));
    // The box of a fixed height: a picture (its text the picture's).
    assert!(
        content.contains("<svg:title>A picture.</svg:title>"),
        "{content}"
    );
}

/// titlesec's headings are headings: a part's number and title one, the
/// outline levels without the gap of an article's missing chapters; a
/// run-in heading's paragraph is not one.
#[test]
fn titlesec_headings_are_headings() {
    let tex = r"\documentclass{article}
\usepackage{titlesec}
\usepackage{hyperref}
\titleformat{\part}[display]{\centering\sffamily}{\large PART~\thepart}{1ex}{\Huge\bfseries}
\titleformat{\section}{\sffamily\Large\bfseries}{\llap{\thesection\hskip 0.8em}}{0pt}{}
\titleformat{\paragraph}[runin]{\bfseries}{}{0pt}{}
\begin{document}
\part{Using it}
\section{First section}
Text of the first section.
\subsection{A subsection}
Text of the subsection.
\paragraph{Run in.} The paragraph after a run-in heading.
\end{document}
";
    let content = odt_content("titlesec", tex);
    let heading = |text: &str| {
        let at = content
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {content}"));
        let h = content[..at].rfind("<text:h ").unwrap();
        let p = content[..at].rfind("<text:p ").unwrap_or(0);
        (h > p)
            .then(|| {
                content[h..]
                    .split("text:outline-level=\"")
                    .nth(1)
                    .and_then(|r| r.split('"').next())
                    .unwrap()
                    .to_owned()
            })
            .ok_or(())
    };
    assert_eq!(heading("Using it<"), Ok("1".to_owned()));
    assert_eq!(heading("First section<"), Ok("2".to_owned()));
    assert_eq!(heading("A subsection<"), Ok("3".to_owned()));
    assert!(heading("The paragraph after a run-in heading.<").is_err());
    // The part's number and title: one heading.
    let part = content.find("Using it<").unwrap();
    let h = content[..part].rfind("<text:h ").unwrap();
    assert!(content[h..part].contains("PART"), "{content}");
}

/// Issue #51: the first item of a list in `center`, `flushright` or
/// `flushleft` (which carries the empty label of the environment's
/// `\item` before its own) is an item of the list, numbered from 1; the
/// first item of a description has the hanging indent of the others.
#[test]
fn issue_51_lists_in_center_and_flush_environments() {
    let (content, styles) = odt_xml(
        "listcenter",
        "\\documentclass{article}\n\\begin{document}\n\
         \\begin{center}\n\\begin{itemize}\n\\item Foo\n\\item Bar\n\\end{itemize}\n\\end{center}\n\
         \\begin{flushright}\n\\begin{enumerate}\n\\item Eins\n\\item Zwei\n\\end{enumerate}\n\
         \\end{flushright}\n\\begin{flushleft}\n\\begin{description}\n\\item[Term:] One\n\
         \\item[Word] Two\n\\end{description}\n\\end{flushleft}\n\\end{document}\n",
    );
    let body = &content[content.find("<office:body>").unwrap()..];
    for text in [">Foo<", ">Eins<"] {
        let at = body.find(text).unwrap_or_else(|| panic!("{text}: {body}"));
        let before = &body[..at];
        assert!(
            before.matches("<text:list ").count() > before.matches("</text:list>").count(),
            "{text} in a list: {body}"
        );
    }
    assert!(!body.contains(">•<") && !body.contains(">1.<"), "{body}");
    let lists = format!("{content}{styles}");
    assert!(lists.contains("text:start-value=\"1\""), "{lists}");
    assert!(!lists.contains("text:start-value=\"2\""), "{lists}");
    for text in [">Term:<", ">Word<"] {
        let style = style_of_text(&content, text);
        assert!(style.contains("fo:text-indent=\"-"), "{text}: {style}");
    }
}

/// Issue #52: the text of `\fbox` and `\framebox` has a character border
/// of TeX's rule and space; an `\fbox` around a picture is a picture with
/// the frame (wider than the image by the space and the rules).
#[test]
fn issue_52_fbox_frames() {
    let content = odt_content(
        "fbox",
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\
         Before \\fbox{Foo} and \\framebox{Bar} after.\n\n\
         \\fbox{\\includegraphics[width=2cm]{example-image.png}}\n\\end{document}\n",
    );
    for text in ["Foo", "Bar"] {
        let style = text_style(&content, span_style(&content, text));
        assert!(
            style.contains("loext:border=\"0.398pt solid #000000\" loext:padding=\"2.989pt\""),
            "{text}: {style}"
        );
    }
    assert!(
        !text_style(&content, span_style(&content, "Before")).contains("border"),
        "{content}"
    );
    // The line with the frames is taller than TeX's baselines.
    assert!(
        style_of_text(&content, ">Before<").contains("style:line-height-at-least="),
        "{content}"
    );
    assert!(
        content.contains(
            "xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\""
        ),
        "{content}"
    );
    let width = content
        .split("<draw:frame ")
        .nth(1)
        .and_then(|f| f.split("svg:width=\"").nth(1))
        .unwrap_or_else(|| panic!("{content}"));
    let width: f64 = width[..width.find("pt").unwrap()].parse().unwrap();
    // 2cm (56.9pt) and twice 3.4pt (the image alone is 57.7pt wide).
    assert!(width > 62.5 && width < 67.0, "{width}");
}

/// Issue #53: `\textsuperscript` is raised text of a smaller size, with
/// kpfonts (whose superior glyphs TeX sets on the baseline) as with Latin
/// Modern (which TeX raises); the text before it is on the baseline.
#[test]
fn issue_53_superscripts_with_superior_glyphs() {
    for (name, preamble) in [("supkp", "\\usepackage{kpfonts}\n"), ("suplm", "")] {
        let content = odt_content(
            name,
            &format!(
                "\\documentclass{{article}}\n{preamble}\\begin{{document}}\n\
                 Some words of text before the first 1\\textsuperscript{{st}}\n\\end{{document}}\n"
            ),
        );
        let one = text_style(&content, span_style(&content, "the first 1"));
        assert!(!one.contains("text-position"), "{name}: {content}");
        let st = text_style(&content, span_style(&content, ">st"));
        let raise = st
            .split("style:text-position=\"")
            .nth(1)
            .unwrap_or_else(|| panic!("{name}: {st}"));
        let raise: f64 = raise[..raise.find('%').unwrap()].parse().unwrap();
        assert!(raise > 30.0 && raise < 70.0, "{name}: {st}");
        assert!(st.contains("fo:font-size=\"6.97"), "{name}: {st}");
    }
}

/// Issue #54: epigraph's `\epigraphhead`, which the page's head draws
/// before the chapter head, comes after the chapter head, on its page
/// (no page break after it), at TeX's place across the page.
#[test]
fn issue_54_epigraphhead_on_the_chapters_page() {
    let content = odt_content(
        "epihead",
        "\\documentclass{book}\n\\usepackage{epigraph}\n\\begin{document}\n\
         \\chapter{Bar}\n\\epigraphhead{Foo}\nText.\n\\chapter{Baz}\nMore.\n\\end{document}\n",
    );
    let body = &content[content.find("<office:body>").unwrap()..];
    let bar = body.find(">Bar<").unwrap_or_else(|| panic!("{body}"));
    let foo = body.find(">Foo<").unwrap_or_else(|| panic!("{body}"));
    assert!(bar < foo, "{body}");
    let style = style_of_text(&content, ">Foo<");
    assert!(!style.contains("break-before"), "{style}");
    let margin = style.split("fo:margin-left=\"").nth(1).unwrap();
    let margin: f64 = margin[..margin.find("pt").unwrap()].parse().unwrap();
    assert!(margin > 150.0, "{style}");
    // The second chapter starts its page.
    assert!(
        style_of_text(&content, ">Baz<").contains("fo:break-before=\"page\""),
        "{content}"
    );
}

const ISSUE_56: &str = "\\documentclass{article}\n\\begin{document}\n\
    Foo\\vspace*{\\stretch{1}}\\par\nFoo\\vspace*{\\stretch{1}}\\par\n\
    Foo\\vspace*{\\stretch{1}}\\par\nFoo\\vspace*{\\stretch{1}}\\par\n\
    \\newpage\nBar (should be on a new page).\n\\end{document}\n";

/// Issue #56: a page that `\newpage` ended, whose stretched spaces put
/// its last line near the bottom of the text block, ends early: the
/// next paragraph starts a page, and the spaces above the lines are
/// TeX's.
#[test]
fn issue_56_newpage_after_stretched_spaces() {
    let content = odt_content("newpage56", ISSUE_56);
    assert!(
        style_of_text(&content, ">Bar").contains("fo:break-before=\"page\""),
        "{content}"
    );
    assert_eq!(
        content.matches("fo:break-before=\"page\"").count(),
        1,
        "{content}"
    );
    // The lines are a quarter of the text block apart.
    let tops: Vec<f64> = content
        .split("fo:margin-top=\"")
        .skip(1)
        .filter_map(|t| t[..t.find("pt")?].parse().ok())
        .collect();
    assert!(tops.iter().any(|&t| t > 100.0), "{content}");
}

/// Issue #57: the lines of a table of contents end in a right tab stop
/// at the text width, with a dotted leader where LaTeX sets leaders of
/// dots (each dot a formula of its own in `\@dottedtocline`), which are
/// not text.
#[test]
fn issue_57_contents_page_numbers_at_the_right() {
    let content = odt_content(
        "toc57",
        "\\documentclass{article}\n\\begin{document}\n\\tableofcontents\n\
         \\section{Foo}\n\\subsection{Bar}\n\\subsection{Baz}\n\\end{document}\n",
    );
    let section = style_of_text(&content, ">1 Foo<");
    assert!(
        section.contains("<style:tab-stop style:position=\"343.711pt\" style:type=\"right\"/>"),
        "{section}"
    );
    let line = content[content.find("1.1 Bar<").unwrap() + 7..]
        .split("</text:p>")
        .next()
        .unwrap();
    assert_eq!(line.matches("<text:tab/>").count(), 1, "{line}");
    assert!(!line.contains('.'), "{line}");
    for entry in [">1.1 Bar<", ">1.2 Baz<"] {
        let style = style_of_text(&content, entry);
        assert!(
            style.contains(
                "<style:tab-stop style:position=\"343.711pt\" style:type=\"right\" \
                 style:leader-style=\"dotted\" style:leader-text=\".\"/>"
            ),
            "{style}"
        );
    }
}

/// #59: fncychap's chapter heads (a rule between "Chapter 1" and the
/// title) are one heading on one page, not a page for the title.
#[test]
fn issue_59_fncychap_chapter_head_on_one_page() {
    for style in ["PetersLenny", "Sonny", "Rejne", "Bjarne"] {
        let content = odt_content(
            &format!("fncy59{style}"),
            &format!(
                "\\documentclass{{report}}\n\\usepackage[{style}]{{fncychap}}\n\
                 \\begin{{document}}\n\\chapter{{Foo}}\nSome text.\n\\chapter{{Bar}}\nMore.\n\
                 \\end{{document}}\n"
            ),
        );
        let body = &content[content.find("<office:text").unwrap()..];
        assert_eq!(body.matches("<text:h ").count(), 2, "{style}: {body}");
        // One page per chapter: the second chapter's start only.
        let breaks = content
            .split("<style:style ")
            .filter(|s| {
                s.contains("fo:break-before=\"page\"") || s.contains("style:master-page-name=")
            })
            .filter_map(|s| s.split('"').nth(1))
            .filter(|name| body.contains(&format!("text:style-name=\"{name}\"")))
            .map(|name| body.matches(&format!("text:style-name=\"{name}\"")).count())
            .sum::<usize>();
        assert!(breaks <= 2, "{style}: {breaks} page starts: {body}");
        let foo = body.find(">Foo<").or_else(|| body.find(">FOO<")).unwrap();
        let bar = body.find(">Bar<").or_else(|| body.find(">BAR<")).unwrap();
        let first = &body[..foo];
        assert_eq!(first.matches("<text:h ").count(), 1, "{style}: {first}");
        assert!(bar > foo);
    }
}

/// The frames (`draw:frame`, as characters) of `content`: their `svg:y`,
/// width and height, in points.
fn frames(content: &str) -> Vec<[f64; 3]> {
    content
        .split("<draw:frame ")
        .skip(1)
        .map(|f| {
            let v = |k: &str| -> f64 {
                let v = f.split(&format!("{k}=\"")).nth(1).unwrap_or("0pt\"");
                v[..v.find("pt").unwrap_or(0)].parse().unwrap_or(0.0)
            };
            [v("svg:y"), v("svg:width"), v("svg:height")]
        })
        .collect()
}

/// Issue #52 (a comment): TeX's rules are pictures of their size, in
/// their lines (raised and lowered as TeX put them) or paragraphs of
/// their own; a table's rules stay its borders, an `\fbox`'s frame a
/// border; the footnotes' rule, struts and the rules of ulem's
/// underlines are not pictures.
#[test]
fn issue_52_rules_are_pictures() {
    let content = odt_content(
        "rules",
        "\\documentclass{article}\n\\usepackage[normalem]{ulem}\n\\begin{document}\n\
         Foo \\rule{5cm}{0.4pt} Bar\\rule{0pt}{3ex}\n\n\
         Raised \\rule[0.5ex]{2cm}{1pt} and lowered \\rule[-1ex]{3mm}{2ex}.\n\n\
         \\noindent\\rule{\\linewidth}{0.4pt}\n\n\
         A line \\hrulefill\\ filled.\n\n\\hrule\nAfter the rule\\footnote{A note.}, \
         \\uline{underlined}, \\fbox{framed} and\n\
         \\begin{tabular}{|l|}\\hline a\\\\\\hline\\end{tabular}.\n\\end{document}\n",
    );
    let body = &content[content.find("<office:body>").unwrap()..];
    let all = frames(body);
    // In the lines: the rule of 5cm (141.7pt; its picture a little
    // larger), the raised and the lowered rule.
    let foo = body[..body.find(">Bar").unwrap()]
        .rsplit("<text:p ")
        .next()
        .unwrap();
    let [y, w, h] = frames(foo)[0];
    assert!(
        w > 141.0 && w < 144.0 && h < 2.0 && y > -1.5 && y < 0.0,
        "{foo}"
    );
    let raised = &body[body.find(">Raised").unwrap()..];
    let raised = &raised[..raised.find("</text:p>").unwrap()];
    let r = frames(raised);
    assert_eq!(r.len(), 2, "{raised}");
    // 0.5ex (2.15pt) above the baseline, 1pt high.
    assert!(r[0][0] + r[0][2] < -1.0 && r[0][0] > -4.5, "{raised}");
    // 1ex below the baseline, 2ex high: across it.
    assert!(r[1][0] < -3.5 && r[1][0] + r[1][2] > 3.5, "{raised}");
    // \hrulefill before text: a tab with a rule as its leader.
    let filled = &body[body.find(">A line").unwrap()..];
    assert!(
        filled[..filled.find("</text:p>").unwrap()].contains("<text:tab/>"),
        "{body}"
    );
    assert!(
        style_of_text(&content, ">A line").contains("style:leader-style=\"solid\""),
        "{content}"
    );
    // \rule{\linewidth} and \hrule: the text width (345pt).
    assert_eq!(
        all.iter().filter(|f| f[1] > 344.0 && f[1] < 347.0).count(),
        2,
        "{all:?}"
    );
    // Nothing else: the strut, the footnotes' rule, the underline, the
    // frame and the table's rules are not pictures.
    assert_eq!(all.len(), 5, "{all:?}");
    assert!(body.contains("<table:table "), "{body}");
}

/// A document with a paragraph of each role, for the named styles of the
/// ODT and DOCX outputs.
pub const STYLED: &str = r"\documentclass{article}
\title{A Small Article}
\author{Ann Author}
\date{1 January 2026}
\begin{document}
\maketitle
\begin{abstract}
This is the abstract, a few words long enough to fill a line or two of
text in the abstract environment of the article class.
\end{abstract}
\tableofcontents
\section{Introduction}
First paragraph of the introduction, with \emph{emphasis}, \textbf{bold}
and \texttt{code} text. It goes on for a while so that the line breaks.\footnote{A footnote.}

Second paragraph with an indent. Lorem ipsum dolor sit amet, consectetur
adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore.

Third paragraph with an indent. Lorem ipsum dolor sit amet, consectetur
adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore.
\subsection{Lists}
Before the lists.
\begin{itemize}
\item One item.
\item Two items.
\end{itemize}
\begin{enumerate}
\item First.
\item Second.
\end{enumerate}
\begin{quote}
A quotation that is long enough to fill more than one line of text in the
quote environment of LaTeX, after a list.
\end{quote}
\section{Results}
Text before the figure.
\begin{figure}[h]
\centering
\rule{3cm}{1cm}
\caption{A figure.}
\end{figure}
More text after the figure, long enough for a line or two of the page.
\subsection{Discussion}
More text. More text. More text. More text. More text. More text.
\end{document}
";

/// The named styles of the roles: each paragraph has the style of its
/// role (`Heading 1`, `Text body`, `First line indent`, `List 1`,
/// `Numbering 1`, `Quotations`, `Figure`, `Contents 1`, `Footnote`, ...),
/// which carries the formatting most of the role's paragraphs have; the
/// runs in italics, bold and the typewriter font have the character
/// styles `Emphasis`, `Strong Emphasis` and `Source Text`; the lists
/// named list styles; the table of contents is an index. What
/// automatic styles remain differ from their role's.
#[test]
fn paragraphs_and_runs_have_the_named_styles_of_their_roles() {
    let dir = std::env::temp_dir().join(format!("retex-odtroles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("roles.tex"), STYLED).unwrap();
    Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            "--output-format=odt",
            "roles.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("roles.odt")).expect("an ODT");
    let _ = std::fs::remove_dir_all(&dir);
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let file = |n: &str| {
        let f = files.iter().find(|f| f.0 == n).unwrap();
        String::from_utf8(f.1.clone()).unwrap()
    };
    let (content, styles) = (file("content.xml"), file("styles.xml"));
    let body = &content[content.find("<office:body>").unwrap()..];
    // The common style of the paragraph holding `text`.
    let role = |text: &str| {
        let at = body
            .rfind(text)
            .unwrap_or_else(|| panic!("no {text}: {body}"));
        let p = body[..at]
            .rfind("<text:p ")
            .max(body[..at].rfind("<text:h "))
            .unwrap();
        let name = body[p..].split('"').nth(1).unwrap().to_owned();
        let auto = format!(
            "<style:style style:name=\"{name}\" style:family=\"paragraph\" style:parent-style-name=\""
        );
        match content.split(&auto).nth(1) {
            Some(rest) => rest.split('"').next().unwrap().to_owned(),
            None => name,
        }
    };
    for (text, style) in [
        ("A Small Article", "Title"),
        ("Ann Author", "Author"),
        ("1 January 2026", "Date"),
        ("This is the abstract", "Abstract"),
        (">1 Introduction<", "Heading_20_1"),
        (">1.1 Lists<", "Heading_20_2"),
        ("First paragraph", "Text_20_body"),
        ("Second paragraph", "First_20_line_20_indent"),
        ("One item.", "List_20_1"),
        ("First.", "Numbering_20_1"),
        ("A quotation", "Quotations"),
        ("A figure.", "Figure"),
        ("A footnote.", "Footnote"),
    ] {
        assert_eq!(role(text), style, "{text}: {body}");
    }
    // Paragraphs like their role's have no automatic style of their own.
    assert!(
        body.contains("<text:p text:style-name=\"First_20_line_20_indent\">Third paragraph"),
        "{body}"
    );
    assert!(
        body.contains("<text:h text:style-name=\"Heading_20_"),
        "{body}"
    );
    // The roles' styles carry the measured formatting: Standard the
    // body's font, Heading 1 its size and weight, First line indent the
    // indent.
    let common = |name: &str| {
        let s = styles
            .split(&format!("<style:style style:name=\"{name}\""))
            .nth(1)
            .unwrap_or_else(|| panic!("no {name}: {styles}"));
        s[..s.find("</style:style>").or(s.find("/>")).unwrap()].to_owned()
    };
    assert!(
        common("Standard").contains("style:font-name=\"LM Roman 10\""),
        "{styles}"
    );
    let h1 = common("Heading_20_1");
    assert!(
        h1.contains("fo:font-weight=\"bold\"") && h1.contains("fo:font-size=\"14.346pt\""),
        "{h1}"
    );
    assert!(
        common("First_20_line_20_indent").contains("fo:text-indent=\"14.944pt\""),
        "{styles}"
    );
    // Character styles.
    assert!(
        body.contains("<text:span text:style-name=\"Emphasis\">emphasis</text:span>"),
        "{body}"
    );
    assert!(
        body.contains("<text:span text:style-name=\"Strong_20_Emphasis\">bold</text:span>"),
        "{body}"
    );
    assert!(
        body.contains("<text:span text:style-name=\"Source_20_Text\">code</text:span>"),
        "{body}"
    );
    assert!(
        common("Source_20_Text").contains("style:font-name=\"LM Mono 10\""),
        "{styles}"
    );
    // Named list styles.
    assert!(
        body.contains("<text:list text:style-name=\"List_20_Bullet\">"),
        "{body}"
    );
    assert!(
        body.contains("<text:list text:style-name=\"Numbering_20_123\">"),
        "{body}"
    );
    assert!(styles.contains(
        "<text:list-style style:name=\"Numbering_20_123\" style:display-name=\"Numbering 123\">"
    ));
    // The quote after the list is not in it.
    let quote = body.find("A quotation").unwrap();
    assert_eq!(
        body[..quote].matches("<text:list ").count(),
        body[..quote].matches("</text:list>").count(),
        "{body}"
    );
    // The table of contents is an index, its heading the index's title.
    assert!(body.contains("<text:table-of-content text:name=\"Table of Contents1\" text:protected=\"true\"><text:table-of-content-source text:outline-level=\"2\"><text:index-title-template text:style-name=\"Contents_20_Heading\">Contents</text:index-title-template>"), "{body}");
    assert!(body.contains("<text:index-title text:name=\"Table of Contents1_Head\"><text:p text:style-name=\"Contents_20_Heading\">Contents</text:p></text:index-title>"), "{body}");
    assert_eq!(role("1 Introduction<text:tab/>"), "Contents_20_1");
    assert_eq!(role("1.1 Lists<text:tab/>"), "Contents_20_2");
    assert!(body.contains("</text:index-body></text:table-of-content>"));
    // What automatic paragraph styles there are differ from their
    // role's in each property they set.
    let doc = roxmltree::Document::parse(&content).unwrap();
    let sdoc = roxmltree::Document::parse(&styles).unwrap();
    let mut automatic = 0;
    for st in doc.descendants().filter(|n| n.tag_name().name() == "style") {
        let attr = |n: roxmltree::Node, k: &str| {
            n.attributes()
                .find(|a| a.name() == k)
                .map(|a| a.value().to_owned())
        };
        if attr(st, "family").as_deref() != Some("paragraph") {
            continue;
        }
        automatic += 1;
        let parent = attr(st, "parent-style-name").unwrap();
        let Some(def) = sdoc.descendants().find(|n| {
            n.tag_name().name() == "style" && attr(*n, "name").as_deref() == Some(parent.as_str())
        }) else {
            continue;
        };
        for props in st
            .children()
            .filter(|c| c.tag_name().name() == "paragraph-properties")
        {
            for a in props.attributes() {
                let theirs = def
                    .children()
                    .filter(|c| c.tag_name().name() == "paragraph-properties")
                    .find_map(|c| {
                        c.attributes()
                            .find(|b| b.name() == a.name())
                            .map(|b| b.value())
                    });
                assert_ne!(
                    theirs,
                    Some(a.value()),
                    "{} in {parent}: {content}",
                    a.name()
                );
            }
        }
    }
    let paragraphs = body.matches("<text:p ").count() + body.matches("<text:h ").count();
    assert!(
        automatic * 4 < paragraphs,
        "{automatic} of {paragraphs}: {content}"
    );
}
