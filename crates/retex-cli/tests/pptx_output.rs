//! `--output-format=pptx`: beamer decks as Office Open XML presentations.
//! Skipped when beamer is not installed.
//!
//! Every package is checked for consistency (each part parses and has a
//! content type, each relationship leads to a part, each relationship id
//! a part refers to is one of its own, the ids of the shapes and time
//! nodes of a slide are unique, each animation's target is a shape of
//! its slide) and for the order of the elements that PowerPoint reads as
//! sequences (ECMA-376 Part 1, transitional); then for what each deck
//! should have.

use std::collections::{HashMap, HashSet};
use std::process::Command;

const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn have(file: &str) -> bool {
    Command::new("kpsewhich")
        .arg(file)
        .output()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
}

const DECK: &str = r"\documentclass{beamer}
\title{The Title}
\subtitle{The Subtitle}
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
    \item Second
  \end{enumerate}
  \begin{itemize}
    \item[--] Dash
  \end{itemize}
  \[ \frac{a}{b} \]
\end{frame}
\begin{frame}[label=over]{Overlays}
  \begin{itemize}
    \item Shown
    \item<2-> Later
    \item<3-> Last
  \end{itemize}
  \only<2>{Only on two.}
  See \href{https://example.org/?a=1&b=2}{the site} and
  \hyperlink{over}{this slide}.
  \note{A note.}
\end{frame}
\begin{frame}{Image}
  \includegraphics[width=2cm]{example-image-a.png}
  \pause
  \includegraphics[width=2cm]{example-image-b.jpg}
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
\end{document}
";

/// The files of the PPTX package retex makes of deck `tex` (named
/// `name`), with the files `extra` beside it.
fn pptx(name: &str, tex: &str, extra: &[(&str, Vec<u8>)]) -> HashMap<String, Vec<u8>> {
    pptx_with(name, tex, extra, &[])
}

/// [`pptx`], with the options `args`.
fn pptx_with(
    name: &str,
    tex: &str,
    extra: &[(&str, Vec<u8>)],
    args: &[&str],
) -> HashMap<String, Vec<u8>> {
    let dir = std::env::temp_dir().join(format!("retex-pptx{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.tex")), tex).unwrap();
    for (f, data) in extra {
        std::fs::write(dir.join(f), data).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-interaction=nonstopmode", "--output-format=pptx"])
        .args(args)
        .arg(format!("{name}.tex"))
        .env("RETEX_CACHE", dir.join("cache"))
        .current_dir(&dir)
        .output()
        .unwrap();
    let data = std::fs::read(dir.join(format!("{name}.pptx"))).unwrap_or_else(|_| {
        panic!(
            "no PPTX:\n{}{}",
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

/// The relationships of part `source`: id, type, target part (or URL),
/// whether external.
fn rels(files: &HashMap<String, Vec<u8>>, source: &str) -> Vec<(String, String, String, bool)> {
    let name = match source.rsplit_once('/') {
        Some((d, f)) => format!("{d}/_rels/{f}.rels"),
        None => format!("_rels/{source}.rels"),
    };
    let Some(data) = files.get(&name) else {
        return Vec::new();
    };
    let s = String::from_utf8(data.clone()).unwrap();
    let doc = roxmltree::Document::parse(&s).unwrap();
    doc.descendants()
        .filter(|n| n.has_tag_name("Relationship"))
        .map(|r| {
            let external = r.attribute("TargetMode") == Some("External");
            let target = r.attribute("Target").unwrap();
            (
                r.attribute("Id").unwrap().to_owned(),
                r.attribute("Type")
                    .unwrap()
                    .rsplit('/')
                    .next()
                    .unwrap()
                    .to_owned(),
                if external {
                    target.to_owned()
                } else {
                    resolve(source, target)
                },
                external,
            )
        })
        .collect()
}

/// Every part has a content type and parses (XML), every relationship
/// leads to a part, every relationship id a part uses is its own, shape
/// and time node ids are unique on a slide, animations target shapes of
/// their slide, and the elements PowerPoint reads in order are in order.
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
    for name in files.keys().filter(|n| n.ends_with(".rels")) {
        let source = {
            let (dir, file) = name.rsplit_once("_rels/").unwrap();
            format!("{dir}{}", file.trim_end_matches(".rels"))
        };
        let list = rels(files, &source);
        let mut seen = HashSet::new();
        for (id, _, target, external) in &list {
            assert!(seen.insert(id.clone()), "{name}: {id} twice");
            if !external {
                assert!(files.contains_key(target), "{name}: {target} is not a part");
            }
        }
    }
    assert!(text(files, "_rels/.rels").contains("Target=\"ppt/presentation.xml\""));
    for part in files
        .keys()
        .filter(|n| n.starts_with("ppt/") && n.ends_with(".xml"))
    {
        let s = text(files, part);
        let doc = roxmltree::Document::parse(&s).unwrap();
        let own: Vec<String> = rels(files, part).into_iter().map(|r| r.0).collect();
        for n in doc.descendants().filter(|n| n.is_element()) {
            for a in n.attributes() {
                // `r:id=""` on a movie's click action names no part.
                if a.namespace() == Some(R) && !a.value().is_empty() {
                    assert!(own.contains(&a.value().to_owned()), "{part}: {}", a.value());
                }
            }
        }
        if part.starts_with("ppt/slides/") {
            check_slide(part, &doc);
        }
    }
}

/// A slide's shapes have unique ids, its time nodes too, and each
/// animation's target is one of its shapes (a paragraph of it: one it
/// has).
fn check_slide(part: &str, doc: &roxmltree::Document) {
    let mut shapes: HashMap<String, usize> = HashMap::new();
    for n in doc.descendants().filter(|n| n.has_tag_name((P, "cNvPr"))) {
        let id = n.attribute("id").unwrap().to_owned();
        // The paragraphs of the shape's text body.
        let shape = n.ancestors().nth(2).unwrap();
        let paras = shape
            .children()
            .find(|c| c.has_tag_name((P, "txBody")))
            .map_or(0, |b| {
                b.children().filter(|c| c.has_tag_name((A, "p"))).count()
            });
        assert!(
            shapes.insert(id.clone(), paras).is_none(),
            "{part}: shape {id} twice"
        );
    }
    let mut nodes = HashSet::new();
    for n in doc.descendants().filter(|n| n.has_tag_name((P, "cTn"))) {
        let id = n.attribute("id").unwrap();
        assert!(nodes.insert(id.to_owned()), "{part}: time node {id} twice");
    }
    for t in doc.descendants().filter(|n| n.has_tag_name((P, "spTgt"))) {
        let spid = t.attribute("spid").unwrap();
        let paras = *shapes
            .get(spid)
            .unwrap_or_else(|| panic!("{part}: no shape {spid}"));
        for r in t.descendants().filter(|n| n.has_tag_name((P, "pRg"))) {
            let end: usize = r.attribute("end").unwrap().parse().unwrap();
            assert!(end < paras, "{part}: shape {spid} has no paragraph {end}");
        }
    }
    for b in doc.descendants().filter(|n| n.has_tag_name((P, "bldP"))) {
        assert!(shapes.contains_key(b.attribute("spid").unwrap()));
    }
}

/// The children of the elements PowerPoint reads as sequences, in the
/// order of ECMA-376 Part 1 (transitional).
fn check_order(name: &str, doc: &roxmltree::Document) {
    const PPR: &[&str] = &[
        "lnSpc",
        "spcBef",
        "spcAft",
        "buClrTx",
        "buClr",
        "buSzTx",
        "buSzPct",
        "buSzPts",
        "buFontTx",
        "buFont",
        "buNone",
        "buAutoNum",
        "buChar",
        "buBlip",
        "tabLst",
        "defRPr",
        "extLst",
    ];
    const RPR: &[&str] = &[
        "ln",
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
        "effectLst",
        "effectDag",
        "highlight",
        "uLnTx",
        "uLn",
        "uFillTx",
        "uFill",
        "latin",
        "ea",
        "cs",
        "sym",
        "hlinkClick",
        "hlinkMouseOver",
        "rtl",
        "extLst",
    ];
    const SPPR: &[&str] = &[
        "xfrm",
        "custGeom",
        "prstGeom",
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
        "ln",
        "effectLst",
        "effectDag",
        "scene3d",
        "sp3d",
        "extLst",
    ];
    const TCPR: &[&str] = &[
        "lnL",
        "lnR",
        "lnT",
        "lnB",
        "lnTlToBr",
        "lnBlToTr",
        "cell3D",
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
        "headers",
        "extLst",
    ];
    const CTN: &[&str] = &[
        "stCondLst",
        "endCondLst",
        "endSync",
        "iterate",
        "childTnLst",
        "subTnLst",
    ];
    const SLD: &[&str] = &["cSld", "clrMapOvr", "transition", "timing", "extLst"];
    const P_: &[&str] = &["pPr", "r", "br", "fld", "endParaRPr"];
    let lists: &[(&str, &str, &[&str])] = &[
        (A, "pPr", PPR),
        (A, "rPr", RPR),
        (A, "endParaRPr", RPR),
        (P, "spPr", SPPR),
        (A, "tcPr", TCPR),
        (P, "cTn", CTN),
        (P, "sld", SLD),
        (A, "p", P_),
    ];
    for (ns, tag, order) in lists {
        for n in doc.descendants().filter(|n| n.has_tag_name((*ns, *tag))) {
            let mut last = 0;
            for c in n.children().filter(|c| c.is_element()) {
                let k = order
                    .iter()
                    .position(|t| *t == c.tag_name().name())
                    .unwrap_or_else(|| panic!("{name}: {} in {tag}", c.tag_name().name()));
                // Runs and breaks of a paragraph alternate.
                let k = if *tag == "p" && (k == 1 || k == 2) {
                    1
                } else {
                    k
                };
                assert!(
                    k >= last,
                    "{name}: {} out of order in {tag}",
                    c.tag_name().name()
                );
                last = k;
            }
        }
    }
}

/// The parsed XML of part `name`.
fn xml(files: &HashMap<String, Vec<u8>>, name: &str) -> String {
    text(files, name)
}

/// The number of `tag` elements (in namespace `ns`) of `s`.
fn count(s: &str, ns: &str, tag: &str) -> usize {
    roxmltree::Document::parse(s)
        .unwrap()
        .descendants()
        .filter(|n| n.has_tag_name((ns, tag)))
        .count()
}

#[test]
fn beamer_deck_as_a_presentation() {
    if !have("beamer.cls") {
        eprintln!("skipped: beamer is not installed");
        return;
    }
    let files = pptx("deck", DECK, &[]);
    let pres = xml(&files, "ppt/presentation.xml");
    // beamer's 128 mm by 96 mm.
    let doc = roxmltree::Document::parse(&pres).unwrap();
    let size = doc
        .descendants()
        .find(|n| n.has_tag_name((P, "sldSz")))
        .unwrap();
    let emu = |a: &str| size.attribute(a).unwrap().parse::<i64>().unwrap();
    assert!((emu("cx") - 4_608_000).abs() < 100, "{pres}");
    assert!((emu("cy") - 3_456_000).abs() < 100, "{pres}");
    assert!(pres.contains("<p:notesSz "));
    assert_eq!(count(&pres, P, "sldId"), 5);
    assert_eq!(count(&pres, P, "sldMasterId"), 1);
    assert_eq!(count(&pres, P, "notesMasterId"), 1);
    // The fonts embedded, as Embedded OpenType parts: the text's LM Sans
    // 10, its regular and bold faces at least.
    assert!(pres.contains(" embedTrueTypeFonts=\"1\""), "{pres}");
    assert!(
        pres.contains("<p:embeddedFont><p:font typeface=\"LM Sans 10\"/><p:regular r:id="),
        "{pres}"
    );
    let fonts: Vec<String> = rels(&files, "ppt/presentation.xml")
        .into_iter()
        .filter(|r| r.1 == "font")
        .map(|r| r.2)
        .collect();
    assert!(fonts.len() >= 2, "{fonts:?}");
    for f in &fonts {
        assert!(f.ends_with(".fntdata"));
        let data = &files[f];
        // EOT's size, version and magic number; the OpenType file after
        // the header.
        assert_eq!(
            u32::from_le_bytes(data[0..4].try_into().unwrap()) as usize,
            data.len()
        );
        assert_eq!(&data[8..12], &[1, 0, 2, 0]);
        assert_eq!(&data[34..36], b"LP");
        let size = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
        assert_eq!(&data[data.len() - size..][..4], b"OTTO");
    }
    // The master, its three layouts, and the theme with the deck's font.
    let master = xml(&files, "ppt/slideMasters/slideMaster1.xml");
    assert_eq!(count(&master, P, "sldLayoutId"), 4);
    let theme = xml(&files, "ppt/theme/theme1.xml");
    for tag in ["clrScheme", "fontScheme", "fmtScheme"] {
        assert_eq!(count(&theme, A, tag), 1, "{tag}");
    }
    assert!(
        theme.contains("<a:latin typeface=\"LM Sans 10\"/>"),
        "{theme}"
    );
    for part in [
        "ppt/presProps.xml",
        "ppt/viewProps.xml",
        "ppt/tableStyles.xml",
        "docProps/core.xml",
        "docProps/app.xml",
    ] {
        assert!(files.contains_key(part), "{part}");
    }
    // The title page: title and subtitle placeholders on the title
    // slide's layout.
    let s1 = xml(&files, "ppt/slides/slide1.xml");
    assert!(s1.contains("<p:ph type=\"ctrTitle\"/>"), "{s1}");
    assert!(s1.contains("<p:ph type=\"subTitle\" idx=\"1\"/>"));
    assert!(s1.contains("<a:t>The Title</a:t>"));
    let layout = |n: usize| {
        rels(&files, &format!("ppt/slides/slide{n}.xml"))
            .into_iter()
            .find(|r| r.1 == "slideLayout")
            .unwrap()
            .2
    };
    assert_eq!(layout(1), "ppt/slideLayouts/slideLayout3.xml");
    assert_eq!(layout(2), "ppt/slideLayouts/slideLayout4.xml");
    assert!(
        xml(&files, &layout(1)).contains("type=\"title\""),
        "the title slide's layout"
    );
    // Lists: bullets in the label's font and colour, numbers counted
    // from the labels; text boxes without insets or autofit, TeX's line
    // heights.
    let s2 = xml(&files, "ppt/slides/slide2.xml");
    assert!(s2.contains("<p:ph type=\"title\"/>"));
    assert!(s2.contains("<a:t>Frame Title</a:t>"));
    // The default theme's itemize labels are pictures.
    assert!(s2.contains("<a:buBlip><a:blip r:embed="), "{s2}");
    assert!(s2.contains("<a:buFont typeface=\"LM Sans 10\"/><a:buChar char=\"\u{2013}\"/>"));
    assert!(s2.contains("<a:buAutoNum type=\"arabicPeriod\" startAt=\"1\"/>"));
    assert!(s2.contains("<a:buAutoNum type=\"arabicPeriod\" startAt=\"2\"/>"));
    assert!(s2.contains("lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\""));
    assert!(s2.contains("<a:noAutofit/>"));
    assert!(s2.contains("<a:lnSpc><a:spcPts val="));
    // The formula: an SVG picture beside its PNG image.
    assert!(s2.contains("<asvg:svgBlip "), "{s2}");
    let images: Vec<String> = rels(&files, "ppt/slides/slide2.xml")
        .into_iter()
        .filter(|r| r.1 == "image")
        .map(|r| r.2)
        .collect();
    assert!(images.iter().any(|p| p.ends_with(".svg")));
    assert!(images.iter().any(|p| p.ends_with(".png")));
    // Overlays: the items appear on clicks, by paragraph; the line on
    // the second page appears, then disappears.
    let s3 = xml(&files, "ppt/slides/slide3.xml");
    assert!(s3.contains("<p:timing>"), "{s3}");
    assert!(count(&s3, P, "pRg") >= 2, "{s3}");
    assert!(s3.contains("presetClass=\"entr\""));
    assert!(s3.contains("presetClass=\"exit\""));
    assert!(s3.contains("build=\"p\""));
    assert!(s3.contains("<p:attrName>style.visibility</p:attrName>"));
    // Two clicks: two click groups in the main sequence.
    let doc = roxmltree::Document::parse(&s3).unwrap();
    let seq = doc
        .descendants()
        .find(|n| n.attribute("nodeType") == Some("mainSeq"))
        .unwrap();
    let groups = seq
        .children()
        .find(|c| c.has_tag_name((P, "childTnLst")))
        .unwrap()
        .children()
        .filter(|c| c.is_element())
        .count();
    assert_eq!(groups, 2);
    // Links: to a URL, and to a slide.
    let r3 = rels(&files, "ppt/slides/slide3.xml");
    assert!(
        r3.iter()
            .any(|r| r.1 == "hyperlink" && r.2 == "https://example.org/?a=1&b=2" && r.3)
    );
    assert!(
        r3.iter()
            .any(|r| r.1 == "slide" && r.2 == "ppt/slides/slide3.xml")
    );
    assert!(s3.contains("action=\"ppaction://hlinksldjump\""));
    // Notes.
    let notes = r3.iter().find(|r| r.1 == "notesSlide").unwrap().2.clone();
    let n3 = xml(&files, &notes);
    assert!(n3.contains("<a:t>A note.</a:t>"), "{n3}");
    assert!(rels(&files, &notes).iter().any(|r| r.1 == "notesMaster"));
    assert!(files.contains_key("ppt/notesMasters/notesMaster1.xml"));
    // Images as they are, the second appearing on a click.
    let s4 = xml(&files, "ppt/slides/slide4.xml");
    let r4 = rels(&files, "ppt/slides/slide4.xml");
    assert!(r4.iter().any(|r| r.2.ends_with(".png")));
    assert!(r4.iter().any(|r| r.2.ends_with(".jpg")));
    assert!(count(&s4, P, "pic") >= 2);
    assert!(s4.contains("presetClass=\"entr\""));
    // The table.
    let s5 = xml(&files, "ppt/slides/slide5.xml");
    assert_eq!(count(&s5, A, "tbl"), 1, "{s5}");
    assert_eq!(count(&s5, A, "tr"), 2);
    assert_eq!(count(&s5, A, "gridCol"), 2);
    assert!(s5.contains("<a:t>alpha</a:t>"));
}

#[test]
fn transitions_and_timed_slides() {
    if !have("beamer.cls") {
        eprintln!("skipped: beamer is not installed");
        return;
    }
    let files = pptx(
        "trans",
        r"\documentclass{beamer}
\begin{document}
\begin{frame}{Split}\transsplitverticalin Text.\end{frame}
\begin{frame}{Push}\transpush[direction=90] Text.\end{frame}
\begin{frame}{Dissolve}\transdissolve[duration=0.5] Text.\transduration{3}\end{frame}
\begin{frame}{Plain} Text.\end{frame}
\end{document}
",
        &[],
    );
    let s1 = xml(&files, "ppt/slides/slide1.xml");
    assert!(s1.contains("<p:split orient=\"vert\" dir=\"in\"/>"), "{s1}");
    let s2 = xml(&files, "ppt/slides/slide2.xml");
    assert!(s2.contains("<p:push dir=\"u\"/>"), "{s2}");
    let s3 = xml(&files, "ppt/slides/slide3.xml");
    assert!(
        s3.contains("<p:transition spd=\"fast\" advTm=\"3000\"><p:dissolve/></p:transition>"),
        "{s3}"
    );
    let s4 = xml(&files, "ppt/slides/slide4.xml");
    assert!(!s4.contains("<p:transition"));
}

#[test]
fn table_rules_spans_and_multirow() {
    if !have("beamer.cls") || !have("multirow.sty") {
        eprintln!("skipped: beamer or multirow is not installed");
        return;
    }
    let files = pptx(
        "rules",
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
        &[],
    );
    let s = xml(&files, "ppt/slides/slide1.xml");
    assert_eq!(count(&s, A, "gridCol"), 4, "{s}");
    assert_eq!(count(&s, A, "tr"), 3);
    // Every row has a cell for every column.
    assert_eq!(count(&s, A, "tc"), 12);
    assert!(s.contains("gridSpan=\"4\""));
    assert!(s.contains("gridSpan=\"2\""));
    assert!(s.contains("rowSpan=\"2\""));
    assert!(s.contains("hMerge=\"1\""));
    assert!(s.contains("vMerge=\"1\""));
    // Double rules, under the title and right of the first column.
    assert!(s.contains("cmpd=\"dbl\""));
    assert!(s.contains("<a:tableStyleId>{2D5ABB26-0587-4C30-8999-92F81FD0307C}</a:tableStyleId>"));
}

#[test]
fn movies_are_embedded_with_a_poster() {
    if !have("beamer.cls") || !have("multimedia.sty") {
        eprintln!("skipped: beamer or multimedia is not installed");
        return;
    }
    let video = b"the bytes of a video".to_vec();
    let files = pptx(
        "movie",
        r"\documentclass{beamer}
\usepackage{multimedia}
\begin{document}
\begin{frame}{Movie}
  \movie[width=4cm,height=3cm,loop,start=1s]{\rule{4cm}{3cm}}{clip.mp4}
\end{frame}
\begin{frame}{Sound}
  \href{run:clip.mp4?autostart&start=2}{\rule{2cm}{1cm}}
\end{frame}
\end{document}
",
        &[("clip.mp4", video.clone())],
    );
    let s = xml(&files, "ppt/slides/slide1.xml");
    assert!(s.contains("<a:videoFile r:link="), "{s}");
    assert!(s.contains("action=\"ppaction://media\""));
    let r = rels(&files, "ppt/slides/slide1.xml");
    let movie = r.iter().find(|r| r.1 == "video").unwrap();
    assert_eq!(files.get(&movie.2), Some(&video));
    assert!(r.iter().any(|r| r.1 == "image" && r.2.ends_with(".png")));
    // Its media node: looped.
    assert!(s.contains("<p:video><p:cMediaNode "));
    assert!(s.contains("repeatCount=\"indefinite\""));
    // Office 2010's media extension: the same part by a media
    // relationship, and the second trimmed off its start (the length of
    // these bytes is not known, so nothing off the end).
    let media = r.iter().find(|r| r.1 == "media").unwrap();
    assert_eq!(media.2, movie.2);
    assert!(
        s.contains(&format!(
            "<p:ext uri=\"{{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}}\"><p14:media xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" r:embed=\"{}\"><p14:trim st=\"1000\"/></p14:media></p:ext>",
            media.0
        )),
        "{s}"
    );
    // pdfpc's options: played from the second second when the slide is
    // shown, not on a click.
    let s2 = xml(&files, "ppt/slides/slide2.xml");
    assert!(s2.contains("<p14:trim st=\"2000\"/>"), "{s2}");
    assert!(s2.contains("presetClass=\"mediacall\""), "{s2}");
    assert!(s2.contains("<p:cmd type=\"call\" cmd=\"playFrom(0.0)\">"));
    assert!(!s2.contains("clickEffect"));
}

#[test]
fn what_slides_draw_alike_is_in_the_master() {
    if !have("beamer.cls") || !have("beamerthemeMadrid.sty") {
        eprintln!("skipped: beamer or its Madrid theme is not installed");
        return;
    }
    let files = pptx(
        "madrid",
        r"\documentclass{beamer}
\usetheme{Madrid}
\title{The Title}\subtitle{The Subtitle}\author{An Author}
\begin{document}
\begin{frame}\titlepage\end{frame}
\begin{frame}{One}Some text.\end{frame}
\begin{frame}{Two}\begin{block}{A block}Text in a block.\end{block}\end{frame}
\begin{frame}{Three}\begin{itemize}\item An item\end{itemize}\end{frame}
\end{document}
",
        &[],
    );
    // The master draws the theme's foot line and frame title bar: an SVG
    // picture beside its PNG image.
    let master = xml(&files, "ppt/slideMasters/slideMaster1.xml");
    assert_eq!(count(&master, P, "pic"), 1, "{master}");
    assert!(master.contains("<asvg:svgBlip "), "{master}");
    let images = |part: &str| -> Vec<String> {
        rels(&files, part)
            .into_iter()
            .filter(|r| r.1 == "image")
            .map(|r| r.2)
            .collect()
    };
    let decoration = images("ppt/slideMasters/slideMaster1.xml");
    let svg = decoration.iter().find(|p| p.ends_with(".svg")).unwrap();
    let svg = text(&files, svg);
    // The page, the foot line's three boxes, the title bar.
    assert!(svg.matches("<path d=\"M0 0H").count() >= 5, "{svg}");
    // The title page, which has no title bar, keeps its own picture and
    // hides the master's; the others show it, and their pictures are
    // not the master's.
    let s1 = xml(&files, "ppt/slides/slide1.xml");
    assert!(s1.contains(" showMasterSp=\"0\""), "{s1}");
    for n in 2..=4 {
        let part = format!("ppt/slides/slide{n}.xml");
        let s = xml(&files, &part);
        assert!(!s.contains("showMasterSp"), "{s}");
        for p in images(&part) {
            assert!(!decoration.contains(&p), "{part}: {p}");
        }
    }
    // What is left of the second slide's picture: the page number, which
    // differs from slide to slide.
    let left: Vec<String> = images("ppt/slides/slide2.xml")
        .into_iter()
        .filter(|p| p.ends_with(".svg"))
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    let rest = text(&files, &left[0]);
    assert!(!rest.contains("<path d=\"M0 0H"), "{rest}");
    assert!(rest.contains("<use "), "{rest}");
}

#[test]
fn overlays_as_slides() {
    if !have("beamer.cls") {
        eprintln!("skipped: beamer is not installed");
        return;
    }
    let files = pptx_with(
        "pages",
        r"\documentclass{beamer}
\begin{document}
\begin{frame}{Alternatives}
  \only<1>{First version.}\only<2>{Second version.}
  Text with \alert<2>{alerted} words.
\end{frame}
\begin{frame}{Plain}Text.\end{frame}
\end{document}
",
        &[],
        &["--overlays=slides"],
    );
    // A slide per page, without animations; each has one version.
    let pres = xml(&files, "ppt/presentation.xml");
    assert_eq!(count(&pres, P, "sldId"), 3, "{pres}");
    let s1 = xml(&files, "ppt/slides/slide1.xml");
    let s2 = xml(&files, "ppt/slides/slide2.xml");
    for s in [&s1, &s2] {
        assert!(!s.contains("<p:timing>"), "{s}");
    }
    assert!(s1.contains("First version") && !s1.contains("Second version"));
    assert!(s2.contains("Second version") && !s2.contains("First version"));
    assert!(s2.contains("<a:t>Alternatives</a:t>"));
}

#[test]
fn aligned_equations_are_text() {
    if !have("beamer.cls") {
        eprintln!("skipped: beamer is not installed");
        return;
    }
    let files = pptx(
        "align",
        r"\documentclass{beamer}
\begin{document}
\begin{frame}{Math}
  \begin{align}
    a &= b + c \\
    d &= e
  \end{align}
\end{frame}
\end{document}
",
        &[],
    );
    // Each line of the align environment, its cells as text, and the
    // equations' numbers.
    let s = xml(&files, "ppt/slides/slide1.xml");
    for t in ["a", " =", " b", " +", " c", "(1)", "d", " e", "(2)"] {
        assert!(s.contains(&format!("<a:t>{t}</a:t>")), "{t}: {s}");
    }
}

/// A slide with a title has its body in the body placeholder of the
/// layout `Title and Content`; the master's body text style has the size
/// of most body text.
#[test]
fn the_body_of_a_titled_slide_is_the_body_placeholder() {
    if !have("beamer.cls") {
        eprintln!("skipped: beamer is not installed");
        return;
    }
    let files = pptx("body", DECK, &[]);
    let slide = text(&files, "ppt/slides/slide2.xml");
    assert_eq!(
        slide.matches("<p:ph type=\"body\" idx=\"1\"/>").count(),
        1,
        "{slide}"
    );
    let rels = text(&files, "ppt/slides/_rels/slide2.xml.rels");
    assert!(rels.contains("slideLayout4.xml"), "{rels}");
    let layout = text(&files, "ppt/slideLayouts/slideLayout4.xml");
    assert!(layout.contains("type=\"obj\"") && layout.contains("<p:ph type=\"body\" idx=\"1\"/>"));
    let master = text(&files, "ppt/slideMasters/slideMaster1.xml");
    let body = master.split("<p:bodyStyle>").nth(1).unwrap();
    assert!(
        body.starts_with("<a:lvl1pPr") && body.contains("<a:defRPr sz=\"1"),
        "{body}"
    );
}
