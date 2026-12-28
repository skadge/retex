//! What the formats of flowing text have in common: the document found in
//! the PDF.

use std::process::Command;

use crate::docx_output::docx;
use crate::html_output::{fresh_dir, html_of, text_of};
use crate::odt_output::{odt_content, odt_xml};

/// A table of contents where the number of columns changes: the section of
/// columns and the index are one in the other (the elements overlapped,
/// and the document could not be opened).
#[test]
fn contents_where_the_columns_change() {
    let entries = "\\tableofcontents\n\\section{One}\nText.\n\\section{Two}\nText.\n";
    for (name, tex) in [
        (
            "tocincolumns",
            format!(
                "\\documentclass[twocolumn]{{article}}\n\\title{{T}}\\author{{A}}\n\
                 \\begin{{document}}\n\\maketitle\n{entries}\\end{{document}}\n"
            ),
        ),
        (
            "tocaftercolumns",
            format!(
                "\\documentclass{{article}}\n\\usepackage{{multicol}}\n\\begin{{document}}\n\
                 \\begin{{multicols}}{{2}}\nSome text in two columns, before the contents. \
                 Some text in two columns, before the contents.\n\\end{{multicols}}\n\
                 {entries}\\end{{document}}\n"
            ),
        ),
    ] {
        let content = odt_content(name, &tex);
        let doc = roxmltree::Document::parse(&content).expect(name);
        let index = doc
            .descendants()
            .find(|n| n.tag_name().name() == "table-of-content")
            .expect(name);
        let in_section = index.ancestors().any(|a| a.tag_name().name() == "section");
        assert_eq!(in_section, name == "tocincolumns", "{content}");
    }
}

/// The bold and italic fonts of a family whose files are not named after
/// their styles (`utmb8a.pfb`) are declared as such: the browser made
/// them from the regular one.
#[test]
fn fonts_are_bold_and_italic_by_their_names() {
    let html = html_of(
        "fontstyles",
        "\\documentclass{article}\n\\usepackage[T1]{fontenc}\n\\usepackage{mathptmx}\n\
         \\begin{document}\nRoman, \\textit{italic}, \\textbf{bold}, \
         \\textbf{\\textit{both}}.\n\\end{document}\n",
    );
    let mut styles: Vec<&str> = html
        .split("@font-face{")
        .skip(1)
        .filter_map(|f| Some(f.split_once("font-weight:")?.1.split_once(";src:")?.0))
        .collect();
    styles.sort_unstable();
    assert_eq!(
        styles,
        [
            "bold;font-style:italic",
            "bold;font-style:normal",
            "normal;font-style:italic",
            "normal;font-style:normal"
        ]
    );
}

/// Verbatim lines are one block of code with their indentation, and
/// quotations are quotations, in a list too.
#[test]
fn markdown_code_and_quotations() {
    let md = text_of(
        "mdcode",
        "\\documentclass{article}\n\\begin{document}\nBefore.\n\\begin{quote}\nQuoted.\n\
         \\end{quote}\n\\begin{verbatim}\nif x:\n    print(```)\n\\end{verbatim}\n\
         After.\n\\end{document}\n",
        "markdown",
        "md",
    );
    assert!(md.contains("Before.\n\n> Quoted.\n\n"), "{md}");
    let code = "````\nif x:\n    print(```)\n````\n\nAfter.";
    assert!(md.contains(code), "{md}");
}

/// Headings that a package sets itself are found by the table of contents
/// in all formats (only HTML had them).
#[test]
fn headings_of_a_package_in_all_formats() {
    let tex = "\\documentclass{article}\n\\usepackage{titlesec}\n\\usepackage{hyperref}\n\
               \\titleformat{\\section}{\\sffamily\\Large\\bfseries}{\\thesection}{1em}{}\n\
               \\begin{document}\n\\tableofcontents\n\\section{One}\nFirst.\n\
               \\section{Two}\nSecond.\n\\end{document}\n";
    let md = text_of("headingsmd", tex, "markdown", "md");
    let headings = md.lines().filter(|l| l.starts_with("# ")).count();
    assert!(headings >= 2, "{md}");
    let content = odt_content("headingsodt", tex);
    let doc = roxmltree::Document::parse(&content).expect("XML");
    let headings: Vec<String> = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "h")
        .map(|n| n.descendants().filter_map(|t| t.text()).collect())
        .collect();
    for title in ["One", "Two"] {
        assert!(headings.iter().any(|h| h.ends_with(title)), "{headings:?}");
    }
}

/// A box in a box is in it in the page, and its margins are from the text
/// of the box around it.
#[test]
fn html_box_in_a_box() {
    let html = html_of(
        "boxinbox",
        "\\documentclass{article}\n\\usepackage{tcolorbox}\n\\begin{document}\n\
         \\begin{tcolorbox}[title=Outer]\nBefore the inner box.\n\
         \\begin{tcolorbox}\nInner text.\n\\end{tcolorbox}\nAfter the inner box.\n\
         \\end{tcolorbox}\nOutside.\n\\end{document}\n",
    );
    let body = &html[html.find("<body").expect("a body")..];
    let boxes: Vec<usize> = body
        .match_indices("<div class=\"box\"")
        .map(|m| m.0)
        .collect();
    let at = |t: &str| body.find(t).unwrap_or_else(|| panic!("no {t}: {body}"));
    assert_eq!(boxes.len(), 2, "{body}");
    assert_eq!(body.matches("class=\"box-title\"").count(), 1, "{body}");
    assert!(boxes[0] < at("Before") && at("Before") < boxes[1]);
    assert!(boxes[1] < at("Inner") && at("Inner") < at("After"));
    // The outer box ends after its last paragraph.
    let open = |text: &str| {
        let before = &body[..at(text)];
        before.matches("<div").count() - before.matches("</div>").count()
    };
    assert_eq!(open("After"), open("Before"));
    assert!(open("Inner") > open("After") && open("After") > open("Outside"));
}

/// The model of LaTeX document `tex`, as JSON.
fn model(name: &str, tex: &str) -> String {
    let dir = fresh_dir(&format!("flowjson-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.tex"), tex).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=md", "a.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .env("RETEX_FLOW_JSON", dir.join("a.json"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let json = std::fs::read_to_string(dir.join("a.json"));
    let json = json.unwrap_or_else(|_| {
        panic!("{name}: {}", String::from_utf8_lossy(&out.stderr));
    });
    let _ = std::fs::remove_dir_all(&dir);
    json
}

/// The models of documents with each kind of element conform to the
/// schema of the JSON form (a model that is not valid is a panic in the
/// builds for tests).
#[test]
fn models_conform_to_the_schema() {
    let tests = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/odt");
    let documents = [
        "boxes/tcolorbox",
        "floats/figure-table",
        "footnotes/symbols",
        "heads/fancyhdr-twoside",
        "heads/report-chapters",
        "lists/enumitem",
        "math/math",
        "text/styles",
    ];
    let model = |document: &str| {
        let tex = std::fs::read_to_string(format!("{tests}/{document}.tex")).unwrap();
        model(&document.replace('/', "-"), &tex)
    };
    std::thread::scope(|s| {
        let runs = documents.map(|d| (d, s.spawn(move || model(d))));
        for (document, run) in runs {
            let errors = crate::schema::errors(&run.join().unwrap());
            assert_eq!(errors, [""; 0], "{document}");
        }
    });
}

/// The labels of numbered equations are places that links go to: those of
/// amsmath's displays, and one alone in its paragraph. A reference to a
/// label that is not there is text.
#[test]
fn labels_of_equations() {
    let html = html_of(
        "eqlabels",
        "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\nText.\n\
         \\begin{equation}\\label{one} a=b \\end{equation}\n\
         \\begin{align} c&=d \\label{two}\\\\ e&=f \\label{three} \\end{align}\n\
         \\begin{subequations}\\label{all}\n\
         \\begin{multline} g\\\\ h \\label{four} \\end{multline}\n\\end{subequations}\n\
         See \\eqref{one}, \\eqref{two}, \\eqref{three}, \\eqref{four}, \\ref{all}, \
         \\ref{none}.\n\\end{document}\n",
    );
    for name in ["one", "two", "three", "four", "all"] {
        assert_eq!(
            html.matches(&format!("<a id=\"{name}\">")).count(),
            1,
            "{name}"
        );
        assert!(html.contains(&format!("href=\"#{name}\"")), "{name}");
    }
    assert!(!html.contains("#none"));
}

/// The numbers of list items after a jump are TeX's.
#[test]
fn items_after_a_jump() {
    let tex = "\\documentclass{article}\n\\begin{document}\n\\begin{enumerate}\n\\item One\n\
               \\setcounter{enumi}{6}\n\\item Seven\n\\begin{enumerate}\n\\item In it\n\
               \\setcounter{enumii}{4}\n\\item Five\n\\end{enumerate}\n\\item Eight\n\
               \\end{enumerate}\n\\end{document}\n";
    let html = html_of("jumphtml", tex);
    assert_eq!(html.matches("<li value=\"7\">").count(), 1);
    assert_eq!(html.matches("<li value=\"5\">").count(), 1);
    assert_eq!(html.matches("<li value=").count(), 2);
    let odt = odt_content("jumpodt", tex);
    assert_eq!(
        odt.matches("<text:list-item text:start-value=\"7\">")
            .count(),
        1
    );
    assert_eq!(odt.matches("text:start-value").count(), 2, "{odt}");
    let md = text_of("jumpmd", tex, "markdown", "md");
    assert!(
        md.contains("1. One\n7. Seven\n   1. In it\n   5. Five\n8. Eight\n"),
        "{md}"
    );
    let files = docx("jumpdocx", tex, &[]);
    let numbering = crate::text(&files, "word/numbering.xml");
    for (level, value) in [(0, 7), (1, 5)] {
        let start = format!(
            "<w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"{level}\">\
             <w:startOverride w:val=\"{value}\"/></w:lvlOverride>"
        );
        assert!(numbering.contains(&start), "{numbering}");
    }
}

/// The authors, the subject and the keywords of the PDF, and the texts
/// that the document gives for its images.
#[test]
fn metadata_and_alternative_texts() {
    let tex = "\\documentclass{article}\n\\usepackage{graphicx}\n\
               \\usepackage[pdftitle={A title},pdfauthor={Ada B. and C. D.},\
               pdfsubject={A subject},pdfkeywords={one, two}]{hyperref}\n\
               \\begin{document}\n\
               \\includegraphics[width=2cm,alt={A caf\\'e \\& a (tree)}]{example-image-a.png}\n\
               \\includegraphics[width=2cm]{example-image-a.png}\n\
               \\includegraphics[width=2cm,alt={A page}]{example-image-b.pdf}\n\
               \\fbox{\\includegraphics[width=2cm,alt={In a frame}]{example-image-a.png}}\n\
               \\end{document}\n";
    let html = html_of("metahtml", tex);
    for meta in [
        "<title>A title</title>",
        "<meta name=\"author\" content=\"Ada B.\">\n<meta name=\"author\" content=\"C. D.\">",
        "<meta name=\"description\" content=\"A subject\">",
        "<meta name=\"keywords\" content=\"one, two\">",
        "alt=\"A caf\u{e9} &amp; a (tree)\"",
        "aria-label=\"A page\"",
        "aria-label=\"In a frame\"",
    ] {
        assert!(html.contains(meta), "{meta}");
    }
    let files = docx("metadocx", tex, &[]);
    let core = crate::text(&files, "docProps/core.xml");
    for meta in [
        "<dc:title>A title</dc:title>",
        "<dc:subject>A subject</dc:subject>",
        "<dc:creator>Ada B.; C. D.</dc:creator>",
        "<cp:keywords>one, two</cp:keywords>",
    ] {
        assert!(core.contains(meta), "{core}");
    }
    let json = model("meta", tex);
    assert!(json.contains("\"kind\":{\"type\":\"image\"},\"alt\":\"A page\"}"));
}

/// The pages of the PDF, by their printed numbers, where they start: with
/// a paragraph, and in one.
#[test]
fn pages_where_they_start() {
    let words = "Some words of a long paragraph over the end of the page. ".repeat(80);
    let json = model(
        "pages",
        &format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\\pagenumbering{{roman}}\n\
             First.\\newpage\nSecond.\\newpage\n\\pagenumbering{{arabic}}\n{words}\n\
             \\end{{document}}\n"
        ),
    );
    let marks: Vec<(&str, bool)> = json
        .split("{\"type\":\"page\",\"number\":\"")
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| (w[1].split('"').next().unwrap(), w[0].ends_with('[')))
        .collect();
    assert_eq!(
        marks,
        [("i", true), ("ii", true), ("1", true), ("2", false)]
    );
}

/// Matrices, `cases` and aligned equations as MathML, with the number of
/// the equation outside them; a formula in the fonts of `newtxmath`.
#[test]
fn matrices_in_mathml() {
    let tex = "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\n\
               \\[ \\begin{pmatrix} a & b \\\\ c & \\ddots \\end{pmatrix} \\]\n\
               \\[ x = \\begin{cases} 1 & \\text{if } y\\\\ 0 & z\\end{cases} \\]\n\
               \\begin{equation}\\begin{split} a &= b\\\\ &= c\\end{split}\\end{equation}\n\
               $\\notin$ \\[ \\begin{array}{c|c} q & r\\end{array} \\]\n\\end{document}\n";
    let html = html_of("matrices", tex);
    let row = |a: &str, b: &str| format!("<mtr><mtd>{a}</mtd><mtd>{b}</mtd></mtr>");
    let dots = "<mo lspace=\"0\" rspace=\"0\" stretchy=\"false\">⋱</mo>";
    let rows = row("<mi>a</mi>", "<mi>b</mi>") + &row("<mi>c</mi>", dots);
    assert!(html.contains(&format!("<mtable>{rows}</mtable>")), "{html}");
    assert!(html.contains("<mtext>if\u{a0}</mtext><mi>y</mi></mtd>"));
    assert!(html.contains("<mo>∉</mo>"));
    let split = html.find("<mtable displaystyle=\"true\">").unwrap();
    let end = split + html[split..].find("</math>").unwrap();
    assert_eq!(html[split..end].matches("<mtr>").count(), 2);
    assert!(!html[split..end].contains("(1)") && html[end..].contains(">(1)</span>"));
    // A rule between columns: a picture.
    assert_eq!(html.matches("</mtable>").count(), 3);
    let tex = "\\documentclass{article}\n\\usepackage{newtxtext,newtxmath}\n\
               \\begin{document}\n$(a+\\Gamma)=\\sqrt{2}\\ne\\sum x$\n\\end{document}\n";
    let html = html_of("newtx", tex);
    let math = html.split("<math ").nth(1).unwrap();
    for part in [
        "<mo>+</mo>",
        "Γ</mi>",
        "<mo>=</mo>",
        "<msqrt><mn>2</mn></msqrt>",
        "<mo>≠</mo>",
        "<mo>∑</mo>",
    ] {
        assert!(math.contains(part), "{part}: {math}");
    }
}

/// Two columns: `twocolumn`'s are filled one after the other, `multicols`'
/// are of equal height. A tight space before a formula stays, the rows of
/// an alignment are one line each with their numbers, and the text after a
/// float is apart from it.
#[test]
fn columns_floats_and_alignments() {
    let two = r"\documentclass[twocolumn]{article}
\usepackage{amsmath,hyperref}
\begin{document}
\begin{figure}[t]\centering\rule{3cm}{1cm}\caption{A rule}\end{figure}
\section{Head}
The picture has\hskip 1.7pt$n$-fold symmetry.
\begin{align}
a &= b+c+d \label{eq:one}\\
a+b+c &= d\\
r &= \frac12
\end{align}
See \ref{eq:one}.
\end{document}
";
    let json = model("flowtwo", two);
    assert!(json.contains("\"balanced\":false"), "{json}");
    let html = html_of("htmltwo", two);
    let html = html.split_once("<main>").unwrap().1;
    let md = text_of("mdtwo", two, "md", "md");
    assert!(md.contains("picture has *n*-fold"), "{md}");
    let row = |n: &str| {
        let end = html.find(n).unwrap_or_else(|| panic!("{n}: {html}"));
        let start = html[..end].rfind("<p").unwrap();
        html[start..end].matches("<math").count()
    };
    assert_eq!((row("(1)"), row("(2)"), row("(3)")), (2, 2, 2), "{html}");
    let multi = r"\documentclass{article}
\usepackage{multicol}
\begin{document}
\begin{multicols}{2}
Some words of the first column, which go on for several lines so that the
text is in both columns, of the same height at the end of the page, where
the text ends with these words.
\end{multicols}
\end{document}
";
    let json = model("flowmulti", multi);
    assert!(json.contains("\"balanced\":true"), "{json}");
}

/// hyperref's internal links that are not `\ref`'s (`\autoref`, `\nameref`,
/// LaTeX's own `\cite`) are links, those to numbered equations too, and
/// each has its target; `\url` is text with its link, not a formula, and
/// has no space where a line breaks in it.
#[test]
fn internal_links_and_urls() {
    let tex = r"\documentclass{article}
\usepackage{amsmath}
\usepackage[colorlinks]{hyperref}
\begin{document}
\section{One}\label{s}
\begin{equation}a=1\label{e1}\end{equation}
\begin{align}b&=1\label{e2}\\c&=2\label{e3}\end{align}
See \autoref{s}, \autoref{e1}, \autoref{e3}, \nameref{s}, \ref{e2},
\cite{k} and \url{https://example.org/a-b}.
\begin{thebibliography}{9}\bibitem{k} Book.\end{thebibliography}
\end{document}
";
    let html = text_of("internallinks", tex, "html", "html");
    let main = &html[html.find("<main>").unwrap()..];
    // (hyperref's names of equations depend on its version.)
    let links: Vec<&str> = main
        .split("href=\"#")
        .skip(1)
        .map(|s| s.split('"').next().unwrap())
        .collect();
    assert_eq!(links.len(), 6, "{links:?}");
    assert!(links[1].starts_with("equation."), "{links:?}");
    for to in &links {
        assert!(main.contains(&format!("id=\"{to}\"")), "{to}: {main}");
    }
    assert!(main.contains("href=\"https://example.org/a-b\""), "{main}");
    let link = &main[main.find("<a href=\"https:").unwrap()..];
    let link = &link[..link.find(". ").or(link.find("</p>")).unwrap()];
    let shown: String = link
        .split('<')
        .map(|s| s.split_once('>').map_or("", |s| s.1))
        .collect();
    assert_eq!(
        shown.trim_end_matches('.'),
        "https://example.org/a-b",
        "{link}"
    );
}

/// A document of Hebrew, Arabic and Hindi with fonts of TeX Live.
fn scripts(main: &str, body: &str) -> String {
    format!(
        "\\documentclass{{article}}\n\\usepackage[bidi=basic]{{babel}}\n\
         \\babelprovide[import]{{english}}\n\\babelprovide[import]{{hebrew}}\n\
         \\babelprovide[import]{{arabic}}\n\\babelprovide[import]{{hindi}}\n\
         \\babelprovide[main]{{{main}}}\n\
         \\babelfont{{rm}}{{FreeSerif.otf}}\n\
         \\babelfont[arabic]{{rm}}[Renderer=HarfBuzz]{{DejaVuSans.ttf}}\n\
         \\babelfont[hindi]{{rm}}[Renderer=HarfBuzz]{{FreeSerif.otf}}\n\
         \\begin{{document}}\n{body}\n\\end{{document}}\n"
    )
}

/// Right-to-left words in a left-to-right paragraph are in the order in
/// which they are read, apart from the words around them, and marked in
/// each format.
#[test]
fn right_to_left_words() {
    let tex = scripts(
        "english",
        "Before \\foreignlanguage{hebrew}{שלום עולם 12 טוב}, and \
         \\foreignlanguage{arabic}{السلام عليكم} after.",
    );
    let text = "Before שלום עולם 12 טוב, and السلام عليكم after.";
    let md = text_of("rtlwords", &tex, "markdown", "md");
    assert!(md.contains(text), "{md}");
    let html = html_of("rtlwordsh", &tex);
    assert!(html.contains("<span dir=\"rtl\">"), "{html}");
    assert!(!html.contains(" dir=\"rtl\"><span dir="), "{html}");
    let docx = docx("rtlwordsd", &tex, &[]);
    let docx = String::from_utf8_lossy(&docx["word/document.xml"]).into_owned();
    assert!(
        docx.contains("<w:rtl/>") && !docx.contains("<w:bidi/>"),
        "{docx}"
    );
    let odt = odt_content("rtlwordso", &tex);
    assert!(
        odt.contains("style:font-name-complex=\"FreeSerif\""),
        "{odt}"
    );
    assert!(!odt.contains("rl-tb"), "{odt}");
}

/// A right-to-left paragraph: its direction, the order of what is in it,
/// and the labels of a list.
#[test]
fn right_to_left_paragraphs() {
    let tex = scripts(
        "hebrew",
        "פסקה עם מילה אחרת וגם \\foreignlanguage{english}{two words} \
         ומספר 42 (בסוף).\n\n\
         \\begin{enumerate}\\item ראשון\\item שני\\end{enumerate}",
    );
    let md = text_of("rtlpara", &tex, "markdown", "md");
    let line = "פסקה עם מילה אחרת וגם two words ומספר 42 (בסוף).";
    assert!(md.contains(line), "{md}");
    assert!(md.contains("1. ראשון\n2. שני"), "{md}");
    let html = html_of("rtlparah", &tex);
    assert!(html.contains(" dir=\"rtl\">פסקה"), "{html}");
    assert!(
        html.contains("<ol ") && html.contains(" dir=\"rtl\">\n<li>"),
        "{html}"
    );
    let docx = docx("rtlparad", &tex, &[]);
    let docx = String::from_utf8_lossy(&docx["word/document.xml"]).into_owned();
    assert!(docx.contains("<w:bidi/>"), "{docx}");
    let odt = odt_content("rtlparao", &tex);
    assert!(odt.contains("style:writing-mode=\"rl-tb\""), "{odt}");
}

/// Syllables whose glyphs are not in the order of their letters have the
/// letters of the source.
#[test]
fn indic_text() {
    let words = "नमस्ते दुनिया, क्षत्रिय, हिन्दी, र्क्ष, कृष्ण, प्रार्थना";
    let tex = scripts("english", &format!("\\foreignlanguage{{hindi}}{{{words}}}"));
    let md = text_of("indic", &tex, "markdown", "md");
    assert!(md.contains(words), "{md}");
}

/// Turned, mirrored and transparent text is kept.
#[test]
fn turned_text_is_kept() {
    let md = text_of(
        "turned",
        "\\documentclass{article}\\usepackage{graphicx,transparent}\\begin{document}\n\
         Before \\rotatebox{90}{turned words} and \\reflectbox{mirrored} and \
         {\\transparent{0.5}pale words} after.\n\\end{document}\n",
        "markdown",
        "md",
    );
    let text = "Before turned words and mirrored and pale words after.";
    assert!(md.contains(text), "{md}");
}

/// `\colorbox` and `\fcolorbox` have their ground and frame, in a line and
/// around paragraphs.
#[test]
fn grounds_of_boxes() {
    let tex = "\\documentclass{article}\\usepackage{xcolor}\\begin{document}\n\
               A \\colorbox{black}{\\textcolor{white}{light words}} and\n\
               \\fcolorbox{red}{yellow}{framed words} here.\n\n\
               \\noindent\\colorbox{blue}{\\parbox{5cm}{A paragraph on blue, of two\n\
               lines or so.}}\n\n\
               \\noindent\\fcolorbox{green}{yellow}{\\parbox{5cm}{In a frame.}}\n\
               \\end{document}\n";
    let html = html_of("groundsh", tex);
    for s in [
        "background-color:#000000",
        "border:0.075rem solid #ff0000;",
        "background-color:#ffff00",
        "background:#0000ff",
    ] {
        assert!(html.contains(s), "{s}: {html}");
    }
    let green = html.matches("solid #00ff00").count();
    assert_eq!(green, 4, "{html}");
    assert!(!html.contains("<svg"), "{html}");
    let odt = odt_content("groundso", tex);
    assert!(odt.contains("fo:background-color=\"#000000\""), "{odt}");
    let docx = docx("groundsd", tex, &[]);
    let docx = String::from_utf8_lossy(&docx["word/document.xml"]).into_owned();
    assert!(docx.contains("w:fill=\"000000\""), "{docx}");
}

/// The title of a beamer frame and that of a block are on their grounds.
#[test]
fn grounds_of_beamer() {
    let html = html_of(
        "beamergrounds",
        "\\documentclass{beamer}\\usetheme{Madrid}\\begin{document}\n\
         \\begin{frame}{Frame title}\\begin{block}{Block title}Its text.\\end{block}\n\
         \\end{frame}\\end{document}\n",
    );
    for ground in ["#3333b3", "#e9e9f3", "#262686"] {
        assert!(html.contains(&format!("background:{ground}")), "{html}");
    }
    assert!(!html.contains("<svg"), "{html}");
}

/// A listing is a block of code, its frame and background those of a box,
/// its numbers and blank lines in the text.
#[test]
fn listings() {
    let tex = "\\documentclass{article}\\usepackage{listings,xcolor}\\begin{document}\n\
               \\begin{lstlisting}[basicstyle=\\ttfamily,numbers=left,frame=single,\
               rulecolor=\\color{red},backgroundcolor=\\color{yellow}]\n\
               def f(x):  # f\n    if x:\n\n        return\n\
               \\end{lstlisting}\n\
               \\begin{lstlisting}[basicstyle=\\ttfamily]\n\
               first\n\n  third\n\\end{lstlisting}\n\\end{document}\n";
    let md = text_of("listings", tex, "markdown", "md");
    let numbered = "```\n 1  def f(x):  # f\n 2      if x:\n 3\n 4          return\n```\n";
    assert!(md.contains(numbered), "{md}");
    assert!(md.contains("```\nfirst\n\n  third\n```"), "{md}");
    let html = html_of("listingsh", tex);
    assert!(!html.contains("<svg"), "{html}");
    assert!(html.contains("solid #ff0000") && html.contains("background:#ffff00"));
}

/// Drawings of LaTeX's own are one picture each.
#[test]
fn drawings_as_wholes() {
    let tex = "\\documentclass{article}\\usepackage{amsthm}\\begin{document}\n\
               \\setlength{\\unitlength}{1cm}\\noindent\n\
               \\begin{picture}(4,2)\\put(0,0){\\framebox(4,2){In it}}\
               \\put(0,0){\\line(2,1){4}}\\put(3,1){\\circle{0.5}}\\end{picture}\n\n\
               \\begin{proof}So it is.\\end{proof}\n\
               A \\frame{framed} word.\n\\end{document}\n";
    let html = html_of("drawings", tex);
    assert_eq!(html.matches("<svg").count(), 2, "{html}");
    assert!(html.contains("aria-label=\"□\""), "{html}");
    assert!(html.contains("solid"), "{html}");
    let md = text_of("drawingsm", tex, "markdown", "md");
    assert!(md.contains("So it is. □"), "{md}");
    assert!(md.contains("A framed word."), "{md}");
}

/// Symbols of fonts whose characters the PDF does not say.
#[test]
fn symbols_of_fonts() {
    let tex = "\\documentclass{article}\\usepackage{amssymb,pifont}\\begin{document}\n\
               A $\\Box$ and $\\blacksquare$, \\ding{51} and \\ding{172}.\n\n\
               \\[ \\sum_{k\\in K} k \\leq 1 \\]\n\\end{document}\n";
    let md = text_of("symbols", tex, "markdown", "md");
    assert!(md.contains("A □ and ■, ✓ and ①."), "{md}");
    assert!(
        md.contains("∑") && md.contains("∈") && md.contains("≤"),
        "{md}"
    );
}

/// A link broken over lines is one, and an address has no spaces.
#[test]
fn links_over_lines() {
    let tex = "\\documentclass[twocolumn]{article}\\usepackage{microtype,hyperref}\n\
               \\Urlmuskip=0mu plus 2mu\\relax\\begin{document}\n\
               Some text \\url{https://example.org/some/project-with/a-long/name.html}, and\n\
               \\href{https://example.org/other}{a link of several words over the lines}.\n\
               \\end{document}\n";
    let md = text_of("links", tex, "markdown", "md");
    let (a, b) = (
        "https://example.org/some/project-with/a-long/name.html",
        "https://example.org/other",
    );
    assert!(md.contains(&format!("[`{a}`]({a})")), "{md}");
    let words = format!("[a link of several words over the lines]({b}).");
    assert!(md.contains(&words), "{md}");
}

/// The part of an address past the end of its line, outside the box of the
/// link in the PDF, is in the link.
#[test]
fn links_past_the_end_of_a_line() {
    let url = "https://example.org/a/very/long/path/that/does/not/fit/in/a/narrow/page.html";
    let tex = format!(
        "\\documentclass[11pt]{{article}}\\usepackage{{hyperref}}\\setlength\\textwidth{{285pt}}\n\
         \\begin{{document}}\\noindent\\url{{{url}}}\n\\end{{document}}\n"
    );
    let md = text_of("linkspast", &tex, "markdown", "md");
    assert!(md.contains(&format!("[`{url}`]({url})")), "{md}");
}

/// A box as wide as its column (beamer's blocks in columns) starts at the
/// column's edge, as the text there.
#[test]
fn boxes_in_columns() {
    for theme in ["default", "Warsaw"] {
        let tex = format!(
            "\\documentclass{{beamer}}\\usetheme{{{theme}}}\n\
             \\setbeamercolor{{block title}}{{bg=blue,fg=white}}\n\
             \\begin{{document}}\\begin{{frame}}{{F}}\\begin{{columns}}\n\
             \\begin{{column}}{{.45\\textwidth}}Some text.\\end{{column}}\n\
             \\begin{{column}}{{.45\\textwidth}}\\begin{{block}}{{A title}}Text.\\end{{block}}\n\
             \\end{{column}}\\end{{columns}}\\end{{frame}}\\end{{document}}\n"
        );
        let html = html_of(&format!("boxcols{theme}"), &tex);
        assert!(html.contains("class=\"box\""), "{html}");
        for b in html.split("class=\"box\"").skip(1) {
            let style = &b[..b.find('>').unwrap()];
            assert!(!style.contains("margin-left"), "{theme}: {style}");
        }
    }
}

/// The grounds of a footline without text (no author, no title) are not
/// pictures in the page's foot: they were black bars.
#[test]
fn grounds_of_empty_footlines() {
    let tex = "\\documentclass{beamer}\\usetheme{Warsaw}\\begin{document}\n\
               \\begin{frame}{F}Text.\\end{frame}\\end{document}\n";
    let (_, styles) = odt_xml("footlines", tex);
    let foot = styles.split("<style:footer>").nth(1).unwrap_or_default();
    let foot = foot.split("</style:footer>").next().unwrap_or_default();
    assert!(!foot.contains("draw:image"), "{foot}");
}

/// The spaces of a font whose spaces are narrow, and those where no line
/// may break: they are TeX's, not wide gaps of the page.
#[test]
fn spaces_of_tex() {
    let tex = "\\documentclass{article}\\usepackage[french]{babel}\n\
               \\spaceskip=.1em plus .05em minus .02em\n\
               \\begin{document}La nuit tombe : voil\u{e0} ! M.~Dupont dit oui, 10\\,km,\n\
               \\textbf{en gras} et \\verb|a  b|.\n\\end{document}\n";
    let html = html_of("texspaces", tex);
    let body = &html[html.find("<body").unwrap()..];
    let mut text = String::new();
    let mut tag = false;
    for c in body.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => text.push(c),
            _ => {}
        }
    }
    let want =
        "La nuit tombe\u{a0}: voil\u{e0}\u{a0}! M.\u{a0}Dupont dit oui, 10\u{a0}km, en gras et a";
    assert!(text.contains(want), "{text}");
}

/// The rules around a listing in a float are pictures of their own height,
/// not of the float's.
#[test]
fn rules_of_a_listing_in_a_float() {
    let tex = "\\documentclass{article}\\usepackage{fancyvrb}\\begin{document}\n\
               Before.\\begin{figure}\n\\begin{Verbatim}[frame=lines]\n\
               one\ntwo\nthree\nfour\n\\end{Verbatim}\n\
               \\caption{Code.}\\end{figure}\\end{document}\n";
    let html = html_of("floatrules", tex);
    let heights: Vec<f64> = html
        .split("viewBox=\"")
        .skip(1)
        .filter_map(|v| v.split('"').next()?.split(' ').nth(3)?.parse().ok())
        .collect();
    assert!(
        heights.len() == 2 && heights.iter().all(|h| *h < 5.0),
        "{heights:?}"
    );
}

/// The thin space that French has before the mark of a footnote is not
/// the space after it.
#[test]
fn space_after_a_footnote_mark() {
    let tex = "\\documentclass{article}\\usepackage[french]{babel}\\begin{document}\n\
               Une note\\footnote{Texte.} et la suite.\\end{document}\n";
    let html = html_of("notespace", tex);
    let after = html.split("</a></sup>").nth(1).unwrap_or_default();
    let text = after
        .split('>')
        .find(|t| !t.starts_with('<'))
        .unwrap_or_default();
    assert!(text.starts_with(" et la suite"), "{after}");
}

/// The headings of memoir and KOMA-Script, whose sectioning commands are
/// not LaTeX's, at every level.
#[test]
fn headings_of_other_classes() {
    for class in ["memoir", "scrbook", "scrartcl"] {
        let tex = format!(
            "\\documentclass{{{class}}}\\begin{{document}}\n\
             \\section{{One}}Text.\\subsection{{Two}}Text.\\section*{{Three}}Text.\n\
             \\paragraph{{Four}}Text.\\end{{document}}\n"
        );
        let md = text_of(&format!("heads{class}"), &tex, "markdown", "md");
        let heads: Vec<&str> = md.lines().filter(|l| l.starts_with('#')).collect();
        assert_eq!(heads.len(), 3, "{class}: {md}");
        for (head, name) in heads.iter().zip(["One", "Two", "Three"]) {
            assert!(head.ends_with(name), "{class}: {head}");
        }
    }
}

/// Small capitals are marked as such whether they are a font of their own
/// (Latin Modern) or a feature, also one that Libertinus writes as
/// sequences of one glyph.
#[test]
fn small_capitals_of_fonts() {
    for package in ["", "\\usepackage{libertinus}"] {
        let tex = format!(
            "\\documentclass{{article}}{package}\\begin{{document}}\n\
             Text \\textsc{{Small Capitals}} text.\\end{{document}}\n"
        );
        let html = html_of(&format!("smallcaps{}", package.len()), &tex);
        // (With a font of its own, a class of its own.)
        let (_, caps) = html
            .split_once("Text <span class=\"small-caps")
            .expect(&html);
        assert!(caps.contains("\">Small Capitals</span> text."), "{html}");
        assert!(html.contains("font-variant:small-caps}"), "{html}");
    }
}

/// The Markdown of `tex`.
pub fn markdown(name: &str, tex: &str) -> String {
    let dir = fresh_dir(&format!("flowmd-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.tex"), tex).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=md", "a.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let md = std::fs::read_to_string(dir.join("a.md"));
    let md = md.unwrap_or_else(|_| panic!("{name}: {}", String::from_utf8_lossy(&out.stderr)));
    let _ = std::fs::remove_dir_all(&dir);
    md
}

/// `word1 word2 ...`, up to `n`.
fn words(word: &str, n: usize) -> String {
    let words: Vec<String> = (1..=n).map(|k| format!("{word}{k}")).collect();
    words.join(" ")
}

/// A footnote that TeX splits between pages, or between the columns of a
/// page, is one note (its rest was in the middle of the text).
#[test]
fn footnotes_split_between_pages() {
    for (name, options) in [("notepages", ""), ("notecolumns", "twocolumn")] {
        let (a, b, t) = (words("a", 150), words("b", 90), words("t", 150));
        let md = markdown(
            name,
            &format!(
                "\\documentclass[{options}]{{article}}\n\
                 \\usepackage[paperwidth=90mm,paperheight=80mm,margin=10mm]{{geometry}}\n\
                 \\begin{{document}}\nText\\footnote{{{a}\n\n{b}}} goes on {t}.\n\n\
                 Another\\footnote{{Short.}} end.\n\\end{{document}}\n"
            ),
        );
        let paragraphs: Vec<&str> = md.split("\n\n").map(str::trim).collect();
        assert_eq!(
            paragraphs,
            [
                format!("Text[^1] goes on {t}."),
                "Another[^2] end.".to_owned(),
                format!("[^1]: {a}"),
                b,
                "[^2]: Short.".to_owned(),
            ],
            "{name}"
        );
    }
}

/// A line that ends after the hyphen of a compound word, or where the
/// document allows a break, adds no space to the word; a dash and a forced
/// break do.
#[test]
fn compound_words_at_line_ends() {
    let text = "Royaume-Uni and\\slash or mid -- way ".repeat(20);
    let md = markdown(
        "compounds",
        &format!(
            "\\documentclass{{article}}\n\
             \\usepackage[paperwidth=60mm,paperheight=200mm,margin=10mm]{{geometry}}\n\
             \\begin{{document}}\n\\raggedright {text}one\\linebreak two\n\\end{{document}}\n"
        ),
    );
    let want = "Royaume-Uni and/or mid – way ".repeat(20) + "one two";
    assert_eq!(md.trim(), want);
}

/// The spaces around emphasised words are not emphasised (they stood in
/// italics out of the margin where such a word starts a line).
#[test]
fn spaces_around_emphasis() {
    let tex = "\\documentclass{article}\n\\begin{document}\n\
               One \\emph{two} three \\textbf{four} five \\textsc{six} seven \
               \\emph{eight \\textbf{nine} ten} end.\n\\end{document}\n";
    let content = odt_content("emphasisspaces", tex);
    let doc = roxmltree::Document::parse(&content).unwrap();
    // (An element stands for a space at the start of a text.)
    let shown = |n: roxmltree::Node| -> String {
        n.descendants()
            .filter_map(|n| match n.tag_name().name() {
                "s" => Some("+"),
                _ => n.text().filter(|_| n.is_text()),
            })
            .collect()
    };
    let spans: Vec<String> = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "span")
        .map(shown)
        .collect();
    assert_eq!(spans, ["two", "four", "six", "eight ", "nine", "+ten"]);
}
