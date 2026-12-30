//! `--output-format=odp`: a beamer deck as an OpenDocument presentation.
//! Skipped when beamer is not installed.

use crate::common::have;

use std::process::Command;

const DECK: &str = r"\documentclass{beamer}
\title{The Title}
\author{An Author}
\begin{document}
\begin{frame}
  \titlepage
\end{frame}
\begin{frame}{Frame Title}
  Some text.
  \begin{itemize}
    \item One
    \item Two
  \end{itemize}
  \begin{enumerate}
    \item First
  \end{enumerate}
  \[ \frac{a}{b} \]
\end{frame}
\begin{frame}{Overlays}
  \begin{itemize}
    \item Shown
    \item<2-> Later
  \end{itemize}
  See \href{https://example.org}{the site}.
  \href{run:clip.mp4?start=2&noaudio}{\rule{2cm}{1cm}}
  \note{A note.}
\end{frame}
\begin{frame}{Figure}
  \includegraphics{fig.pdf}
\end{frame}
\begin{frame}{Table}
  \begin{tabular}{lr}
    \hline
    Name & Value \\
    \hline
    alpha & 1.5 \\
    \hline
  \end{tabular}
\end{frame}
\begin{frame}{Columns}
  Above the columns.
  \begin{columns}[T]
    \begin{column}{0.45\textwidth}
      Left text.
    \end{column}
    \begin{column}{0.45\textwidth}
      Right text.
    \end{column}
  \end{columns}
  \begin{itemize}
    \item Below one
    \item Below two
  \end{itemize}
\end{frame}
\end{document}
";

#[test]
fn beamer_slides_titles_lists_and_formulas() {
    if !have("beamer.cls") {
        eprintln!("skipped: beamer is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-odpout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("deck.tex"), DECK).unwrap();
    std::fs::write(dir.join("clip.mp4"), b"not really a video").unwrap();
    // A figure with text, as a PDF file to include.
    std::fs::write(
        dir.join("fig.tex"),
        "\\documentclass{article}\\pagestyle{empty}\\begin{document}Figure label\\end{document}\n",
    )
    .unwrap();
    let fig = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "fig.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(dir.join("fig.pdf").exists(), "{fig:?}");
    // A PDF of an earlier build stays as it is.
    std::fs::write(dir.join("deck.pdf"), b"an earlier PDF").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args([
            "-interaction=nonstopmode",
            "--output-format=odp",
            "deck.tex",
        ])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("deck.odp")).unwrap_or_else(|_| {
        panic!(
            "no ODP:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    assert_eq!(
        std::fs::read(dir.join("deck.pdf")).unwrap(),
        b"an earlier PDF"
    );
    assert!(!dir.join("deck.pdf.convert").exists());
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    assert_eq!(files[0].0, "mimetype");
    assert_eq!(
        files[0].1,
        b"application/vnd.oasis.opendocument.presentation"
    );
    let file = |name: &str| {
        let f = files.iter().find(|f| f.0 == name);
        String::from_utf8(f.unwrap_or_else(|| panic!("no {name}")).1.clone()).unwrap()
    };
    let manifest = file("META-INF/manifest.xml");
    let content = file("content.xml");
    // Each xml:id once in the document, not once per slide.
    let mut ids: Vec<&str> = content
        .split("xml:id=\"")
        .skip(1)
        .filter_map(|r| r.split('"').next())
        .collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n, "repeated xml:id");
    // Six frames, six slides (the overlays of the third merged).
    assert_eq!(content.matches("<draw:page ").count(), 6);
    // The title page's title and the frame's title are titles.
    let titles: Vec<&str> = content
        .split("presentation:class=\"title\"")
        .skip(1)
        .collect();
    assert_eq!(titles.len(), 6, "{content}");
    assert!(titles[0].contains(">The Title<") && titles[1].contains(">Frame Title<"));
    // The paragraph and the lists in one text frame, the lists as lists:
    // bullets, then numbers.
    let body = content
        .split("Some text.")
        .nth(1)
        .unwrap()
        .split("</draw:frame>")
        .next()
        .unwrap();
    assert_eq!(body.matches("<text:list-item>").count(), 3, "{body}");
    // beamer's bullets (AMS symbols, drawn) are image bullets.
    assert!(
        content.contains("<text:list-level-style-bullet text:level=\"1\"")
            || content.contains("<text:list-level-style-image text:level=\"1\"")
    );
    assert!(
        content.contains("<text:list-level-style-number text:level=\"1\" style:num-format=\"1\"")
    );
    // The fraction is a picture of its own, its text the alternative.
    assert!(content.contains("<svg:title>ab</svg:title>"), "{content}");
    // The second item appears on a click: a paragraph of the list, by id.
    let last = content
        .split("<draw:page ")
        .nth(3)
        .unwrap()
        .split("</draw:page>")
        .next()
        .unwrap();
    let id = last
        .split("xml:id=\"")
        .find_map(|p| {
            let (id, rest) = p.split_once('"')?;
            (id.starts_with('p') && rest.trim_start_matches('>').contains("Later")).then_some(id)
        })
        .unwrap_or_else(|| panic!("no paragraph id: {last}"));
    assert!(last.contains("presentation:node-type=\"on-click\""));
    assert!(last.contains(&format!("smil:targetElement=\"{id}\"")));
    assert!(last.contains("smil:to=\"visible\""));
    // The link, and the note in the notes view.
    assert!(last.contains(
        "<text:a xlink:type=\"simple\" xlink:href=\"https://example.org\">the site</text:a>"
    ));
    assert!(
        last.contains("presentation:class=\"notes\"><draw:text-box><text:p>A note.</text:p>"),
        "{last}"
    );
    // The video that the link launches plays in place, embedded, without
    // the player options of the link.
    assert!(
        last.contains("<draw:plugin xlink:href=\"Media/1-clip.mp4\""),
        "{last}"
    );
    assert!(last.contains("<draw:param draw:name=\"Mute\" draw:value=\"true\"/>"));
    assert!(manifest.contains("manifest:full-path=\"Media/1-clip.mp4\""));
    // The included PDF page is a picture, its text drawn in it.
    let figure = content.split("<draw:page ").nth(4).unwrap();
    assert!(
        figure.contains("<svg:title>Figure label</svg:title>"),
        "{figure}"
    );
    assert!(!figure.contains(">Figure label</text:span>"), "{figure}");
    // The tabular is a table, its rules the cells' borders.
    let table = content.split("<draw:page ").nth(5).unwrap();
    assert!(
        table.contains("<table:table><table:table-column "),
        "{table}"
    );
    assert_eq!(table.matches("<table:table-row ").count(), 2, "{table}");
    assert!(table.contains(">alpha</text:span>") && table.contains(">1.5</text:span>"));
    assert!(content.contains("fo:border-top=\"0.4pt solid #000000\""));
    // A text frame for each vertical list TeX set paragraphs in: the
    // columns apart, and the text above and below them apart too.
    let columns = content.split("<draw:page ").nth(6).unwrap();
    let frames: Vec<&str> = columns
        .split("<draw:text-box>")
        .skip(1)
        .map(|f| f.split("</draw:text-box>").next().unwrap())
        .collect();
    let frame_of = |t: &str| frames.iter().position(|f| f.contains(t)).unwrap();
    let k = [
        frame_of("Above the columns."),
        frame_of("Left text."),
        frame_of("Right text."),
        frame_of("Below one"),
    ];
    assert!(
        k.iter()
            .enumerate()
            .all(|(i, a)| k[i + 1..].iter().all(|b| a != b)),
        "{columns}"
    );
    assert_eq!(frame_of("Below one"), frame_of("Below two"));
    // The body of a slide with a title is the outline placeholder.
    let second = content.split("<draw:page ").nth(2).unwrap();
    assert_eq!(
        second.matches("presentation:class=\"outline\"").count(),
        1,
        "{second}"
    );
    // The pictures are in the package and its manifest.
    for f in files.iter().filter(|f| f.0.starts_with("Pictures/")) {
        assert!(manifest.contains(&format!("manifest:full-path=\"{}\"", f.0)));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// media9's RichMedia annotation, a Flash player with the video among its
/// assets: the video, taken from the PDF, plays in place, looped as the
/// player's `loop=true` asks.
#[test]
fn media9_video_plays_in_place() {
    if !have("beamer.cls") || !have("media9.sty") {
        eprintln!("skipped: beamer or media9 is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-odp-media9-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let video = b"the bytes of a video, embedded by media9".to_vec();
    std::fs::write(dir.join("clip.mp4"), &video).unwrap();
    std::fs::write(
        dir.join("m9.tex"),
        r"\documentclass{beamer}
\usepackage{media9}
\begin{document}
\begin{frame}{Video}
\includemedia[width=4cm,height=3cm,activate=pageopen,addresource=clip.mp4,
  flashvars={source=clip.mp4&loop=true}]{\fbox{poster}}{VPlayer.swf}
\end{frame}
\end{document}
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=odp", "m9.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("m9.odp"))
        .unwrap_or_else(|_| panic!("no ODP: {}", String::from_utf8_lossy(&out.stderr)));
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let file = |name: &str| files.iter().find(|f| f.0 == name).map(|f| f.1.clone());
    // The video embedded in the ODP, with its bytes.
    assert_eq!(file("Media/1-clip.mp4").as_deref(), Some(&video[..]));
    let content = String::from_utf8(file("content.xml").unwrap()).unwrap();
    assert!(
        content.contains("<draw:plugin xlink:href=\"Media/1-clip.mp4\""),
        "{content}"
    );
    assert!(content.contains("<draw:param draw:name=\"Loop\" draw:value=\"true\"/>"));
    let _ = std::fs::remove_dir_all(&dir);
}

// Issue #18: a tabular's rules as the cells' borders: vertical rules on
// both sides of each cell (\multicolumn's own too), double rules as
// double borders, \cline's rules over its columns only (not a row of
// its own), and \multirow's cell spanning its rows.
#[test]
fn tabular_rules_spans_and_multirow() {
    if !have("beamer.cls") || !have("multirow.sty") {
        eprintln!("skipped: beamer or multirow is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-odp-vrules-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r"\documentclass{beamer}
\usepackage{multirow}
\begin{document}
\begin{frame}{Table}
  \begin{tabular}{|l||c|c|r|}
    \hline
    \multicolumn{4}{|c|}{Title} \\
    \hline\hline
    \multirow{2}{*}{Group} & a1 & a2 & 1 \\
    \cline{2-4}
     & \multicolumn{2}{c|}{b12} & 2 \\
    \hline
  \end{tabular}
\end{frame}
\end{document}
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=odp", "t.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("t.odp"))
        .unwrap_or_else(|_| panic!("no ODP: {}", String::from_utf8_lossy(&out.stderr)));
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let content = files.iter().find(|f| f.0 == "content.xml").unwrap();
    let content = String::from_utf8(content.1.clone()).unwrap();
    // A cell's borders, from its style, by its text.
    let borders = |text: &str| -> String {
        let at = content.find(&format!(">{text}</text:span>")).unwrap();
        let open = content[..at].rfind("<table:table-cell ").unwrap();
        let tag = &content[open..at];
        let style = tag.split("table:style-name=\"").nth(1).unwrap();
        let style = &style[..style.find('"').unwrap()];
        let def = content
            .split(&format!("style:name=\"{style}\""))
            .nth(1)
            .unwrap();
        let def = &def[..def.find("</style:style>").unwrap()];
        let side = |s: &str| {
            let v = def.split(&format!("fo:border-{s}=\"")).nth(1).unwrap();
            match &v[..v.find('"').unwrap()] {
                "none" => '-',
                v if v.contains("double") => 'D',
                _ => 'S',
            }
        };
        let spans: String = ["columns", "rows"]
            .iter()
            .filter_map(|k| {
                let v = tag.split(&format!("table:number-{k}-spanned=\"")).nth(1)?;
                Some(format!(" {k}={}", &v[..v.find('"').unwrap()]))
            })
            .collect();
        format!(
            "{}{}{}{}{spans}",
            side("top"),
            side("bottom"),
            side("left"),
            side("right")
        )
    };
    // Top, bottom, left, right; then the spans.
    assert_eq!(borders("Title"), "S-SS columns=4", "{content}");
    assert_eq!(borders("Group"), "D-SD rows=2");
    assert_eq!(borders("a2"), "D--S");
    assert_eq!(borders("b12"), "SS-S columns=2");
    assert_eq!(borders("2"), "SS-S");
    assert!(content.contains("style:border-line-width-right=\"0.4pt 2pt 0.4pt\""));
    // No row for \cline: three rows.
    assert_eq!(content.matches("<table:table-row ").count(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lines, pictures in lines and cells keep their place (#126).
#[test]
fn slides_keep_lines_formulas_and_frames() {
    if !have("beamer.cls") || !have("listings.sty") {
        eprintln!("skipped: beamer or listings is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-odp-lines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // A package that typesets frames when the document begins.
    std::fs::write(
        dir.join("course.sty"),
        r"\AtBeginDocument{\begin{frame}\titlepage\end{frame}
\begin{frame}{Outline}Contents\end{frame}}
",
    )
    .unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r"\documentclass{beamer}
\usepackage{course,array,listings}
\title{The Title}
\lstset{basicstyle=\ttfamily\tiny,columns=fixed,language=C,commentstyle=\sffamily}
\begin{document}
\begin{frame}{Arrows}
  \begin{itemize}
    \item one \\ $\Rightarrow$ leading
    \item before $\Rightarrow$ after
  \end{itemize}
\end{frame}
\begin{frame}[fragile]{Code}
\begin{lstlisting}
int ticks ;                              /* remark */
\end{lstlisting}
\end{frame}
\begin{frame}{Cells}
  \begin{tabular}{lm{2cm}}
    left & cell text \\
    lower & \\
  \end{tabular}
\end{frame}
\begin{frame}{Justified}
  \rightskip=0pt \setbox0=\hbox{Several words on a line that TeX shrinks a little}%
  \parbox{\dimexpr\wd0-4pt}{Several words on a line that TeX shrinks a little
  and one more line}
\end{frame}
\end{document}
",
    )
    .unwrap();
    let convert = |format: &str| {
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
        let data = std::fs::read(dir.join(format!("t.{format}")))
            .unwrap_or_else(|_| panic!("no file: {}", String::from_utf8_lossy(&out.stderr)));
        retex_odf::unzip(&data).expect("a ZIP package")
    };
    let odp = convert("odp");
    let content = odp.iter().find(|f| f.0 == "content.xml").unwrap();
    let content = String::from_utf8(content.1.clone()).unwrap();
    let slides: Vec<&str> = content.split("<draw:page ").skip(1).collect();
    // The title page and the outline are slides of their own.
    assert_eq!(slides.len(), 6);
    assert!(slides[0].contains("The Title") && !slides[0].contains("Outline"));
    // The text after a picture starts at a tab, in the text's style.
    let tabbed = |slide: &str, text: &str| {
        let before = &slide[..slide
            .find(&format!(">{text}"))
            .unwrap_or_else(|| panic!("no {text}: {slide}"))];
        let span = before.rfind("<text:span ").unwrap();
        let style = &before[span..];
        before[..span].ends_with(&format!("{style}><text:tab/></text:span>"))
    };
    assert!(tabbed(slides[2], "leading"), "{}", slides[2]);
    assert!(tabbed(slides[2], "after"), "{}", slides[2]);
    // Code and what follows it far to the right are one line.
    assert!(tabbed(slides[3], "/"), "{}", slides[3]);
    assert!(!slides[3].contains("<text:line-break/>"), "{}", slides[3]);
    assert!(!content.contains("fo:line-height=\"0pt\""));
    // The cells of a table with paragraphs are not one paragraph.
    let cell = slides[4].find("cell text").unwrap();
    let left = slides[4].find("left").unwrap();
    let (a, b) = (left.min(cell), left.max(cell));
    assert!(slides[4][a..b].contains("</draw:frame>"), "{}", slides[4]);
    // A line whose spaces TeX shrank has its characters closer.
    let line = slides[5].find("Several").unwrap();
    let style = slides[5][..line].rsplit("text:style-name=\"").next();
    let style = style.unwrap().split('"').next().unwrap();
    let def = content
        .split(&format!("style:name=\"{style}\""))
        .nth(1)
        .unwrap();
    let def = &def[..def.find("</style:style>").unwrap()];
    assert!(def.contains("fo:letter-spacing=\"-"), "{def}");

    let pptx = convert("pptx");
    let slide = |n: usize| {
        let name = format!("ppt/slides/slide{n}.xml");
        let f = pptx.iter().find(|f| f.0 == name).unwrap();
        String::from_utf8(f.1.clone()).unwrap()
    };
    assert!(!pptx.iter().any(|f| f.0 == "ppt/slides/slide7.xml"));
    assert!(slide(6).contains(" spc=\"-"), "{}", slide(6));
    assert!(slide(4).contains("<a:tab "), "{}", slide(4));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lists of one depth with their own labels, a quote without one, the
/// colours of tables and the height of their empty cells, the tab stops of
/// an indented line (#128).
#[test]
fn slides_keep_labels_colours_and_empty_cells() {
    if !have("beamer.cls") || !have("listings.sty") || !have("colortbl.sty") {
        eprintln!("skipped: beamer, listings or colortbl is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-odp-labels-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r"\documentclass[xcolor=table]{beamer}
\usepackage{listings}
\lstset{basicstyle=\ttfamily\scriptsize,numbers=left,numberstyle=\tiny,columns=fixed}
\begin{document}
\begin{frame}{Lists}
  \begin{itemize}
    \item a \begin{itemize}\item bullet\end{itemize}
    \item b \begin{enumerate}\item number\end{enumerate}
  \end{itemize}
  \begin{quote}quoted\end{quote}
\end{frame}
\begin{frame}{Table}
  \begin{tabular}{cc}
    \rowcolor[rgb]{1,0,0}red & \\
    & plain
  \end{tabular}
\end{frame}
\begin{frame}[fragile]{Code}
\begin{lstlisting}
code ;
\end{lstlisting}
\end{frame}
\end{document}
",
    )
    .unwrap();
    let convert = |format: &str, part: &str| {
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
        let data = std::fs::read(dir.join(format!("t.{format}")))
            .unwrap_or_else(|_| panic!("no file: {}", String::from_utf8_lossy(&out.stderr)));
        let files = retex_odf::unzip(&data).expect("a ZIP package");
        let file = files.iter().find(|f| f.0 == part).unwrap();
        String::from_utf8(file.1.clone()).unwrap()
    };
    let content = convert("odp", "content.xml");
    let style = |name: &str| {
        let def = content
            .split(&format!("style:name=\"{name}\""))
            .nth(1)
            .unwrap();
        // (A list's style ends with its own element.)
        let end = def.find("</style:style>").unwrap();
        def[..def.find("</text:list-style>").map_or(end, |e| e.min(end))].to_owned()
    };
    // The value of the last `attr` before `text`.
    let last = |attr: &str, text: &str| {
        let before = &content[..content.find(&format!(">{text}")).unwrap()];
        let v = before.rsplit(&format!("{attr}=\"")).next().unwrap();
        v[..v.find('"').unwrap()].to_owned()
    };
    // The second level of the list of `number`, whose style is its own.
    let list = style(&last("<text:list text:style-name", "number"));
    let level = list.split("text:level=\"2\"").nth(1).unwrap();
    assert!(level.starts_with(" style:num-format=\"1\""), "{list}");
    let list = style(&last("<text:list text:style-name", "bullet"));
    let level = list.split("text:level=\"2\"").nth(1).unwrap();
    assert!(!level.starts_with(" style:num-format"), "{list}");
    // The quote is in no list.
    let quoted = &content[..content.find(">quoted").unwrap()];
    let frame = &quoted[quoted.rfind("<draw:text-box>").unwrap()..];
    assert_eq!(
        frame.matches("<text:list-item>").count(),
        frame.matches("</text:list-item>").count(),
        "{frame}"
    );
    // The row's colour, also of its empty cell, which has the size of the
    // table's text and no paragraph.
    assert!(content.contains("draw:fill=\"solid\" draw:fill-color=\"#ff0000\""));
    let table = content.split("<table:table>").nth(1).unwrap();
    let empty = &table[..table.find("\"string\"></table:table-cell>").unwrap()];
    let name = empty.rsplit("table:style-name=\"").next().unwrap();
    let def = style(&name[..name.find('"').unwrap()]);
    assert!(
        def.contains("#ff0000") && def.contains("fo:font-size="),
        "{def}"
    );
    // The code starts at the paragraph's margin, which tabs are from.
    let para = style(&last("<text:p text:style-name", "code"));
    let stop = para.split("style:position=\"").nth(1).unwrap();
    let stop: f64 = stop[..stop.find("pt").unwrap()].parse().unwrap();
    assert!(stop.abs() < 2.0, "{para}");
    assert!(para.contains("fo:text-align=\"start\""), "{para}");

    let slide = convert("pptx", "ppt/slides/slide2.xml");
    let cells = slide.matches("<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:tcPr>");
    assert_eq!(cells.count(), 2, "{slide}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The text after a formula in a list item: the paragraph has the whole
/// margin and the list's levels no indent, as versions of LibreOffice
/// differ in whether tab stops are measured from the latter (#128).
#[test]
fn tab_stops_in_lists_are_from_the_paragraph_margin() {
    if !have("beamer.cls") {
        eprintln!("skipped: beamer is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retex-odp-tabs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r"\documentclass{beamer}
\begin{document}
\begin{frame}{Arrows}
  \begin{itemize}
    \item one $\Rightarrow$ first
    \begin{enumerate}
      \item two $\Rightarrow$ second
    \end{enumerate}
  \end{itemize}
\end{frame}
\end{document}
",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=odp", "t.tex"])
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join("t.odp"))
        .unwrap_or_else(|_| panic!("no file: {}", String::from_utf8_lossy(&out.stderr)));
    let files = retex_odf::unzip(&data).expect("a ZIP package");
    let file = files.iter().find(|f| f.0 == "content.xml").unwrap();
    let content = String::from_utf8(file.1.clone()).unwrap();
    // The lengths `attr` of `xml`, in points.
    let lengths = |xml: &str, attr: &str| -> Vec<f64> {
        xml.split(&format!("{attr}=\""))
            .skip(1)
            .map(|v| v[..v.find("pt\"").unwrap()].parse().unwrap())
            .collect()
    };
    // Each level's label hangs to the left of the margin by its width.
    let before = lengths(&content, "text:space-before");
    let width = lengths(&content, "text:min-label-width");
    assert!(before.len() >= 2 && before.len() == width.len());
    for (b, w) in before.iter().zip(&width) {
        assert!((b + w).abs() < 0.01, "{before:?} {width:?}");
    }
    // The margins of the two items, and a tab stop to the text after each
    // formula.
    let margin = |text: &str| {
        let head = &content[..content.find(&format!(">{text}<")).unwrap()];
        let name = head.rsplit("<text:p text:style-name=\"").next().unwrap();
        let name = &name[..name.find('"').unwrap()];
        let def = content
            .split(&format!("style:name=\"{name}\""))
            .nth(1)
            .unwrap();
        let def = &def[..def.find("</style:style>").unwrap()];
        assert_eq!(lengths(def, "style:position").len(), 1, "{def}");
        lengths(def, "fo:margin-left")[0]
    };
    let (outer, inner) = (margin("first"), margin("second"));
    assert!(outer > 5.0 && inner > outer + 5.0, "{outer} {inner}");
    let _ = std::fs::remove_dir_all(&dir);
}
