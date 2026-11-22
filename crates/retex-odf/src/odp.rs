//! The presentation front end: the pages of a PDF file as the slides of
//! an ODP presentation.
//!
//! Each page becomes a slide (`draw:page`) of the page's size, the pages
//! of a beamer frame one slide, their differences animations. The PDF
//! content streams are interpreted by `retex-svg`:
//!
//! * the text becomes text boxes (`draw:frame` with `draw:text-box`), one
//!   per vertical list TeX set paragraphs in, in the document's fonts
//!   (embedded in the package when their files are found), so that it can
//!   be edited;
//! * everything else (rules, backgrounds, pictures, mathematics drawn by
//!   glyphs that are not text) is drawn by one SVG picture per slide,
//!   under the text.

use std::collections::HashMap;
use std::fmt::Write as _;

use retex_image::pdf::PdfFile;

use crate::collect::{Collector, Node, PageData, Probe, small_caps};
use crate::package::{NS, XML_HEAD, package};
use crate::para::{
    Block, Grid, Line, Nesting, Para, Part, Styles, alt, blocks, borders, lines, lists, media_type,
    spans, tab_stops,
};
use crate::picture::{cut_group, draws, prune, region_picture, strip_marks};
use crate::styles::{Fonts, StyleSet, escape, pt};
use crate::{Converted, Options};

/// Converts every page of `pdf`.
pub fn convert(pdf: &PdfFile, opts: &Options) -> Converted {
    // Two passes: which formulas are pictures, then the pages.
    let mut probe = Probe::new(Fonts::new(opts.find_font));
    let _ = retex_svg::convert_pages(pdf, &mut probe);
    let mut c = Collector::new(probe.pictures, false);
    let (pages, warnings) = retex_svg::convert_pages(pdf, &mut c);
    c.finish_page();
    for page in &mut c.pages {
        small_caps(&mut page.root, &mut probe.fonts);
    }
    let mut files: Vec<(String, &'static str, Vec<u8>)> = Vec::new();
    let mut styles = Styles::new(probe.fonts, opts.read_file);
    // The slides: the pages of a beamer frame make one.
    let frame_of = |k: usize| c.pages.get(k).and_then(|d| d.frame);
    let continues =
        |k: usize| k > 0 && matches!((frame_of(k - 1), frame_of(k)), (Some(a), Some(b)) if a == b);
    for k in 0..pages.len() {
        let same = continues(k);
        let last = styles.slide_of_page.last().copied().unwrap_or(0);
        styles
            .slide_of_page
            .push(if same { last } else { last + 1 });
    }
    let mut body = String::new();
    let mut page_styles = StyleSet::new("drawing-page", "dp");
    // The pages of a beamer frame make one slide.
    let empty = PageData::default();
    let mut k = 0;
    let mut num = 0;
    while k < pages.len() {
        let mut end = k + 1;
        while end < pages.len() && continues(end) {
            end += 1;
        }
        num += 1;
        // The transition to the frame's first slide, the time its last
        // one is shown.
        let page_style =
            page_styles.get(drawing_page(&pages[k].transition, pages[end - 1].duration));
        let _ = writeln!(
            body,
            "<draw:page draw:name=\"page{num}\" draw:style-name=\"{page_style}\" draw:master-page-name=\"Default\">"
        );
        let mut elems = Vec::new();
        for (j, page) in pages.iter().enumerate().take(end).skip(k) {
            let data = c.pages.get(j).unwrap_or(&empty);
            if std::env::var_os("RETEX_ODF_DEBUG").is_some() {
                let mut d = String::new();
                data.root.dump(0, &mut d);
                eprintln!("--- page {} {:?}\n{d}", j + 1, data.frame);
                for a in &data.annotations {
                    eprintln!("annotation {a:?}");
                }
            }
            elems.push(page_elements(j + 1, data, page, &mut styles));
        }
        let s = compose(elems, &mut styles);
        body.push_str(&s.xml);
        let mut notes: Vec<&str> = Vec::new();
        for j in k..end {
            for n in c
                .pages
                .get(j)
                .map(|d| d.notes.as_slice())
                .unwrap_or_default()
            {
                if !notes.contains(&n.as_str()) {
                    notes.push(n);
                }
            }
        }
        body.push_str(&notes_page(&notes));
        for (name, data) in s.pictures {
            if !files.iter().any(|f| f.0 == name) {
                files.push((name, "image/svg+xml", data));
            }
        }
        body.push_str("</draw:page>\n");
        k = end;
    }
    files.append(&mut styles.files);
    files.extend(styles.fonts.files());
    let decls = styles.fonts.decls();
    let auto_styles = format!(
        "{}{}{}{}{}",
        styles.graphic.xml,
        styles.text.xml,
        styles.para.xml,
        styles.lists.xml,
        styles.table_styles()
    );
    let content = format!(
        "{XML_HEAD}<office:document-content {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:automatic-styles>\n\
         <style:style style:name=\"dpNotes\" style:family=\"drawing-page\"/>\n\
         {}\
         <style:style style:name=\"grPic\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:style>\n\
         <style:style style:name=\"grText\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:auto-grow-height=\"false\" draw:auto-grow-width=\"false\" fo:wrap-option=\"no-wrap\" draw:textarea-vertical-align=\"top\" fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"0pt\" fo:padding-right=\"0pt\"/></style:style>\n\
         <style:style style:name=\"prNotes\" style:family=\"presentation\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:style>\n\
         <style:style style:name=\"prText\" style:family=\"presentation\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:auto-grow-height=\"false\" draw:auto-grow-width=\"false\" fo:wrap-option=\"no-wrap\" draw:textarea-vertical-align=\"top\" draw:fit-to-size=\"false\" style:shrink-to-fit=\"false\" fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"0pt\" fo:padding-right=\"0pt\"/></style:style>\n\
         {}</office:automatic-styles>\n\
         <office:body><office:presentation>\n{body}</office:presentation></office:body>\n\
         </office:document-content>\n",
        page_styles.xml, auto_styles
    );
    let (w, h) = pages
        .first()
        .map_or((364.19, 273.14), |p| (p.width, p.height));
    let styles_xml = format!(
        "{XML_HEAD}<office:document-styles {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:styles>\n\
         <style:default-style style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:default-style>\n\
         </office:styles>\n\
         <office:automatic-styles>\n\
         <style:page-layout style:name=\"PM1\"><style:page-layout-properties fo:margin-top=\"0pt\" fo:margin-bottom=\"0pt\" fo:margin-left=\"0pt\" fo:margin-right=\"0pt\" fo:page-width=\"{}\" fo:page-height=\"{}\" style:print-orientation=\"landscape\"/></style:page-layout>\n\
         <style:style style:name=\"Mdp1\" style:family=\"drawing-page\"><style:drawing-page-properties draw:fill=\"solid\" draw:fill-color=\"#ffffff\" draw:background-size=\"full\"/></style:style>\n\
         </office:automatic-styles>\n\
         <office:master-styles>\n\
         <style:master-page style:name=\"Default\" style:page-layout-name=\"PM1\" draw:style-name=\"Mdp1\"/>\n\
         </office:master-styles>\n\
         </office:document-styles>\n",
        pt(w),
        pt(h)
    );
    Converted {
        data: package(MIME, &content, &styles_xml, &files, None),
        warnings,
    }
}

/// The properties of a slide: the transition to it (from a PDF page's
/// `/Trans`), and how long it is shown (`/Dur`).
fn drawing_page(trans: &[(String, String)], duration: Option<f64>) -> String {
    let get = |k: &str| trans.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let mut props = String::new();
    let horizontal = get("Dm") == Some("H");
    let inward = get("M") == Some("I");
    let dir = get("Di").and_then(|d| d.parse::<f64>().ok()).unwrap_or(0.0) as i64;
    // PDF directions: 0 left to right, 90 bottom to top, 180 right to left,
    // 270 top to bottom.
    let from = match dir {
        90 => "fromBottom",
        180 => "fromRight",
        270 => "fromTop",
        _ => "fromLeft",
    };
    let wipe = match dir {
        90 => ("topToBottom", true),
        180 => ("leftToRight", true),
        270 => ("topToBottom", false),
        _ => ("leftToRight", false),
    };
    let t = match get("S").unwrap_or("R") {
        "Split" => Some((
            "barnDoorWipe",
            if horizontal { "horizontal" } else { "vertical" },
            !inward,
        )),
        "Blinds" => Some((
            "blindsWipe",
            if horizontal { "horizontal" } else { "vertical" },
            false,
        )),
        "Box" => Some(("irisWipe", "rectangle", !inward)),
        "Wipe" => Some(("barWipe", wipe.0, wipe.1)),
        "Dissolve" | "Glitter" => Some(("dissolve", "", false)),
        "Fly" | "Cover" => Some(("slideWipe", from, false)),
        "Uncover" => Some(("slideWipe", from, true)),
        "Push" => Some(("pushWipe", from, false)),
        "Fade" => Some(("fade", "crossfade", false)),
        _ => None,
    };
    if let Some((ty, sub, reverse)) = t {
        let _ = write!(props, " smil:type=\"{ty}\"");
        if !sub.is_empty() {
            let _ = write!(props, " smil:subtype=\"{sub}\"");
        }
        if reverse {
            props.push_str(" smil:direction=\"reverse\"");
        }
        let d = get("D").and_then(|d| d.parse::<f64>().ok()).unwrap_or(1.0);
        let _ = write!(
            props,
            " presentation:transition-speed=\"{}\"",
            if d < 0.75 {
                "fast"
            } else if d < 1.5 {
                "medium"
            } else {
                "slow"
            }
        );
    }
    if let Some(d) = duration {
        let _ = write!(
            props,
            " presentation:transition-type=\"automatic\" presentation:duration=\"PT{:.0}S\"",
            d.max(0.0)
        );
    }
    format!("<style:drawing-page-properties{props}/>")
}

/// The notes of a slide (beamer's `\note`s), a paragraph per line.
fn notes_page(notes: &[&str]) -> String {
    if notes.is_empty() {
        return String::new();
    }
    let mut paras = String::new();
    for n in notes {
        for line in n.lines() {
            let _ = write!(paras, "<text:p>{}</text:p>", escape(line));
        }
    }
    format!(
        "<presentation:notes draw:style-name=\"dpNotes\"><draw:page-thumbnail draw:layer=\"layout\" svg:x=\"2.2cm\" svg:y=\"2.6cm\" svg:width=\"16.6cm\" svg:height=\"12.5cm\" presentation:class=\"page\"/><draw:frame presentation:style-name=\"prNotes\" draw:layer=\"layout\" svg:x=\"2cm\" svg:y=\"16cm\" svg:width=\"17cm\" svg:height=\"11cm\" presentation:class=\"notes\"><draw:text-box>{paras}</draw:text-box></draw:frame></presentation:notes>\n"
    )
}

const MIME: &str = "application/vnd.oasis.opendocument.presentation";

/// The shapes of a slide, as XML, and the files they use.
pub struct Slide {
    pub xml: String,
    pub pictures: Vec<(String, Vec<u8>)>,
}

/// What a page shows, before it becomes the shapes of a slide (the pages
/// of a beamer frame are merged).
pub enum Elem<'a> {
    /// A shape's XML (without its id), the files it uses, and its key
    /// (equal for what looks the same).
    Shape {
        key: String,
        xml: String,
        files: Vec<(String, Vec<u8>)>,
    },
    /// A paragraph, the files it uses, and its key.
    Para {
        key: String,
        para: Box<Para<'a>>,
        files: Vec<(String, Vec<u8>)>,
    },
}

impl Elem<'_> {
    fn key(&self) -> &str {
        match self {
            Elem::Shape { key, .. } | Elem::Para { key, .. } => key,
        }
    }
}

/// The elements of a page, in the order shown.
pub fn page_elements<'a>(
    num: usize,
    data: &'a PageData,
    page: &retex_svg::Page,
    styles: &mut Styles,
) -> Vec<Elem<'a>> {
    let mut bs = Vec::new();
    blocks(&data.root, None, &mut bs);
    let mut svg = page.svg.clone();
    let mut out = Vec::new();
    styles.links = data
        .annotations
        .iter()
        .filter_map(|a| Some((a.rect, styles.href(a)?)))
        .collect();
    let mut paras: Vec<Option<Para>> = bs
        .iter()
        .map(|b| match b {
            Block::Para { node, parts, class } => Para::new(node, parts, *class, &page.regions),
            _ => None,
        })
        .collect();
    // List depths: the number of item margins up to a paragraph's (the
    // depth LaTeX gives is off by one around the paragraphs that end
    // when a list starts or ends).
    let mut margins: Vec<f64> = paras
        .iter()
        .flatten()
        .filter(|p| !p.label.is_empty() || p.label_pic.is_some())
        .map(|p| p.margin)
        .collect();
    margins.sort_by(f64::total_cmp);
    margins.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    let mut bullet_files: HashMap<usize, (String, Vec<u8>)> = HashMap::new();
    for p in paras.iter_mut().flatten() {
        if p.margin > 0.5 {
            p.depth = margins.iter().filter(|m| **m <= p.margin + 0.5).count();
        }
        // Pictures as labels: list bullets.
        if let (Some((id, _)), true) = (p.label_pic, p.label.is_empty())
            && let Some((name, data, b)) = region_picture(&mut svg, page, num, id)
        {
            bullet_files.insert(id, (name.clone(), data));
            p.bullet = Some((name, b));
        }
        // What else a label draws goes with it (a ball behind a number).
        if let Some(n) = p.label_node {
            let _ = cut_group(&mut svg, n.id);
        }
    }
    for (k, b) in bs.iter().enumerate() {
        match b {
            Block::Region(n) => {
                if n.role == "navigation" {
                    let _ = cut_group(&mut svg, n.id);
                    continue;
                }
                // A tabular: a table, its rules the cells' borders.
                if n.mark.prop("Table").is_some()
                    && let Some(xml) = table_shape(n, page, styles)
                {
                    let _ = cut_group(&mut svg, n.id);
                    out.push(Elem::Shape {
                        key: xml.clone(),
                        xml,
                        files: Vec::new(),
                    });
                    continue;
                }
                let Some((name, data, b)) = region_picture(&mut svg, page, num, n.id) else {
                    continue;
                };
                let alt = alt(n);
                let xml = format!(
                    "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"image/svg+xml\"/><svg:title>{}</svg:title></draw:frame>\n",
                    pt(b[0]),
                    pt(b[1]),
                    pt(b[2] - b[0]),
                    pt(b[3] - b[1]),
                    escape(&alt)
                );
                out.push(Elem::Shape {
                    key: String::from_utf8_lossy(&data).into_owned(),
                    xml,
                    files: vec![(name, data)],
                });
            }
            Block::Image(i) => {
                let name = styles.picture(&i.data, i.ext);
                let xml = format!(
                    "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>\n",
                    pt(i.x),
                    pt(i.y),
                    pt(i.width),
                    pt(i.height)
                );
                out.push(Elem::Shape {
                    key: xml.clone(),
                    xml,
                    files: Vec::new(),
                });
            }
            Block::Para { .. } => {
                let Some(p) = paras[k].take() else {
                    continue;
                };
                let files = p
                    .label_pic
                    .and_then(|(id, _)| bullet_files.remove(&id))
                    .into_iter()
                    .collect();
                out.push(Elem::Para {
                    key: para_key(&p),
                    para: Box::new(p),
                    files,
                });
            }
            Block::Nested(_) => {}
            Block::Loose { runs, class } => {
                let parts: Vec<Part> = runs.iter().map(|r| Part::Run(r)).collect();
                for line in lines(&parts) {
                    let xml = loose_line(&line, *class, styles);
                    out.push(Elem::Shape {
                        key: xml.clone(),
                        xml,
                        files: Vec::new(),
                    });
                }
            }
        }
    }
    // Movies and sounds, over the rest.
    for a in &data.annotations {
        if let Some(xml) = media_shape(a, styles) {
            out.push(Elem::Shape {
                key: xml.clone(),
                xml,
                files: Vec::new(),
            });
        }
    }
    // What is drawn off the page is hidden (beamer's covered overlays).
    for &(id, b) in &page.regions {
        if b[0] > b[2] || b[2] < 0.0 || b[0] > page.width || b[3] < 0.0 || b[1] > page.height {
            let _ = cut_group(&mut svg, id);
        }
    }
    // The groups left (their ids differ from page to page).
    let svg = prune(&svg).replace("<g id=\"mark", "<g data-mark=\"");
    let svg = strip_marks(&svg);
    if draws(&svg) {
        let name = format!("Pictures/s{num}.svg");
        let xml = format!(
            "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"0pt\" svg:y=\"0pt\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"image/svg+xml\"/></draw:frame>\n",
            pt(page.width),
            pt(page.height)
        );
        out.insert(
            0,
            Elem::Shape {
                key: svg.clone(),
                xml,
                files: vec![(name, svg.into_bytes())],
            },
        );
    }
    out
}

/// Whether the first line of paragraph `next`, of several lines, is too
/// close to `prev` for a frame (its line height would need a negative
/// space above it): it then gets a frame of its own.
fn too_close(prev: &Para, next: &Para, styles: &mut Styles) -> bool {
    let n = next.lines.len();
    if n < 2 {
        return false;
    }
    let mut descent = |line: &Line| {
        line.runs
            .iter()
            .map(|(r, _)| styles.fonts.get(&r.font).descent * r.size)
            .fold(0.0f64, f64::max)
    };
    let h = (next.last_y() - next.first_y()) / (n - 1) as f64;
    let d_prev = prev.lines.last().map_or(0.0, &mut descent);
    let d_next = descent(&next.lines[0]);
    next.first_y() - (h - d_next) < prev.last_y() + d_prev - 0.5
}

/// The shape of a movie or sound of an annotation: a media player where
/// the PDF has it, its file embedded.
fn media_shape(a: &retex_svg::Annotation, styles: &mut Styles) -> Option<String> {
    // A launched file can carry player options (`clip.mp4?start=22&noaudio`).
    let (file, query) = a
        .file
        .as_deref()?
        .split_once('?')
        .unwrap_or((a.file.as_deref()?, ""));
    let flag = |k: &str| query.split('&').any(|o| o == k);
    let media = matches!(
        a.subtype.as_str(),
        "Movie" | "Sound" | "Screen" | "RichMedia"
    );
    if !media && media_type(file).is_none() {
        return None;
    }
    let href = match &a.embedded {
        Some(data) => styles.media_data(file, data),
        None => styles.media_file(file),
    };
    let opt = |k: &str| {
        a.activation
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    let looped = matches!(opt("Mode"), Some("Repeat" | "Palindrome")) || flag("loop");
    let muted = flag("noaudio") || flag("mute");
    let b = a.rect;
    Some(format!(
        "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:plugin xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"application/vnd.sun.star.media\"><draw:param draw:name=\"Loop\" draw:value=\"{looped}\"/><draw:param draw:name=\"Mute\" draw:value=\"{muted}\"/><draw:param draw:name=\"VolumeDB\" draw:value=\"0\"/><draw:param draw:name=\"Zoom\" draw:value=\"fit\"/></draw:plugin><svg:title>{}</svg:title></draw:frame>\n",
        pt(b[0]),
        pt(b[1]),
        pt((b[2] - b[0]).max(1.0)),
        pt((b[3] - b[1]).max(1.0)),
        escape(&href),
        escape(file)
    ))
}

/// A tabular as a table shape, if its text can be text: in fonts that
/// can be embedded, without built formulas or pictures.
fn table_shape(n: &Node, page: &retex_svg::Page, styles: &mut Styles) -> Option<String> {
    let b = page
        .regions
        .iter()
        .find(|r| r.0 == n.id && r.1[0] <= r.1[2])?
        .1;
    // Not off the page (beamer's covered overlays).
    if b[2] < 0.0 || b[0] > page.width || b[3] < 0.0 || b[1] > page.height {
        return None;
    }
    let mut text = true;
    n.each_node(&mut |m| {
        if m.id != n.id && matches!(m.role.as_str(), "mathc" | "mathd" | "picture" | "p") {
            text = false;
        }
    });
    if !text
        || n.runs()
            .iter()
            .any(|r| styles.fonts.get(&r.font).file.is_none())
    {
        return None;
    }
    let grid = Grid::new(n)?;
    // The rows' heights: from the table's top to the first baseline and
    // its descent, between baselines.
    let ys: Vec<f64> = grid.rows.iter().map(|(r, _)| r.start.1).collect();
    let mut edges = vec![b[1]];
    for w in ys.windows(2) {
        edges.push(w[0] + (w[1] - w[0]) * 0.3);
    }
    edges.push(b[3]);
    let xml = grid.rows_xml(|row, c, right| {
        let parts: Vec<Part> = c.runs().into_iter().map(Part::Run).collect();
        let mut body = String::new();
        for line in lines(&parts) {
            let mut tabs = Vec::new();
            let (spans, _, _) = spans(&line, line.x0(), styles, &mut tabs);
            let (l, r) = (line.x0() - c.start.0, right - line.x1());
            let align = if (l - r).abs() < 2.0 {
                "center"
            } else if r < l {
                "end"
            } else {
                "start"
            };
            let style = styles.para.get(format!(
                "<style:paragraph-properties fo:margin-left=\"{}\" fo:margin-right=\"{}\" fo:text-align=\"{align}\"/>",
                pt(if align == "start" { l.max(0.0) } else { 0.0 }),
                pt(if align == "end" { r.max(0.0) } else { 0.0 }),
            ));
            let _ = write!(body, "<text:p text:style-name=\"{style}\">{spans}</text:p>");
        }
        let style = styles.cells.get(format!(
            "<style:graphic-properties draw:fill=\"none\" draw:textarea-vertical-align=\"{}\" fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"0pt\" fo:padding-right=\"0pt\"/><style:paragraph-properties{}/>",
            // \multirow centres its content in the rows.
            if c.num("V").is_some_and(|v| v > 1.0) {
                "middle"
            } else {
                "bottom"
            },
            borders(row, c)
        ));
        (style, body)
    });
    // The rows' styles: their heights.
    let mut rows = String::new();
    for (k, part) in xml.split("<table:table-row>").enumerate() {
        if k > 0 {
            let h = edges
                .get(k)
                .zip(edges.get(k - 1))
                .map_or(10.0, |(a, b)| a - b);
            let style = styles.rows.get(format!(
                "<style:table-row-properties style:row-height=\"{}\"/>",
                pt(h.max(1.0))
            ));
            let _ = write!(rows, "<table:table-row table:style-name=\"{style}\">");
        }
        rows.push_str(part);
    }
    let mut columns = String::new();
    for w in &grid.widths {
        let style = styles.columns.get(format!(
            "<style:table-column-properties style:column-width=\"{}\"/>",
            pt(*w)
        ));
        let _ = write!(
            columns,
            "<table:table-column table:style-name=\"{style}\"/>"
        );
    }
    let width: f64 = grid.widths.iter().sum();
    Some(format!(
        "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><table:table>{columns}{rows}</table:table></draw:frame>\n",
        pt(n.start.0),
        pt(b[1]),
        pt(width),
        pt(b[3] - b[1])
    ))
}

/// What identifies a paragraph's look: its place, label and text.
fn para_key(p: &Para) -> String {
    let mut k = format!(
        "{:.1} {:.1} {} {}|",
        p.l,
        p.first_y(),
        p.depth,
        p.bullet.is_some()
    );
    for r in &p.label {
        let _ = write!(k, "{}{:?}", r.text, r.color);
    }
    k.push('|');
    for line in &p.lines {
        for (r, tab) in &line.runs {
            let _ = write!(
                k,
                "{}/{}/{:.2}/{:?}/{:.1}/{tab};",
                r.text, r.font, r.size, r.color, r.x0
            );
        }
        k.push('\n');
    }
    k
}

/// The slide of pages shown one after the other (the slides of a beamer
/// frame): what they show, what appears and disappears on each click.
pub fn compose(pages: Vec<Vec<Elem>>, styles: &mut Styles) -> Slide {
    let n = pages.len();
    // The elements of all the pages, and on which pages they show.
    let mut union: Vec<(Elem, Vec<bool>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (k, elems) in pages.into_iter().enumerate() {
        for e in elems {
            match index.get(e.key()) {
                Some(&i) => union[i].1[k] = true,
                None => {
                    index.insert(e.key().to_owned(), union.len());
                    let mut vis = vec![false; n];
                    vis[k] = true;
                    union.push((e, vis));
                }
            }
        }
    }
    let mut xml = String::new();
    let mut pictures = Vec::new();
    // Per click: (id, entrance) of what changes.
    let mut clicks: Vec<Vec<(String, bool)>> = vec![Vec::new(); n.saturating_sub(1)];
    let animate = |id: &str, vis: &[bool], clicks: &mut Vec<Vec<(String, bool)>>| {
        for c in 1..vis.len() {
            if vis[c] != vis[c - 1] {
                clicks[c - 1].push((id.to_owned(), vis[c]));
            }
        }
    };
    // Numbered for the whole document: `xml:id`s are unique in the file.
    let mut next_id = styles.last_id;
    let mut id = |prefix: &str| {
        next_id += 1;
        format!("{prefix}{next_id}")
    };
    // Shapes first (pictures under the text), in order.
    let mut paras: Vec<(&Para, &Vec<bool>)> = Vec::new();
    for (e, vis) in &union {
        match e {
            Elem::Shape { xml: x, files, .. } => {
                let sid = id("s");
                let _ = write!(
                    xml,
                    "{}",
                    x.replacen(
                        "<draw:frame ",
                        &format!("<draw:frame draw:id=\"{sid}\" xml:id=\"{sid}\" "),
                        1
                    )
                );
                pictures.extend(files.iter().cloned());
                animate(&sid, vis, &mut clicks);
            }
            Elem::Para { para, files, .. } => {
                pictures.extend(files.iter().cloned());
                paras.push((para, vis));
            }
        }
    }
    // Paragraphs in text frames: each continues the frame of the paragraph
    // it is under (columns side by side make frames of their own).
    let mut order: Vec<usize> = (0..paras.len()).collect();
    order.sort_by(|&a, &b| {
        paras[a]
            .0
            .first_y()
            .total_cmp(&paras[b].0.first_y())
            .then(paras[a].0.l.total_cmp(&paras[b].0.l))
    });
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut placed: Vec<usize> = Vec::new();
    for i in order {
        let p = paras[i].0;
        match groups
            .iter_mut()
            .filter(|g| {
                let last = paras[*g.last().expect("not empty")].0;
                // Nor across text in between (the eyebrow and the list
                // around a row of columns, in one list).
                let between = placed.iter().any(|&q: &usize| {
                    let q = paras[q].0;
                    q.first_y() > last.last_y() + 0.1 && q.first_y() < p.first_y() && q.overlaps(p)
                });
                last.continued_by(p) && !between && !too_close(last, p, styles)
            })
            .max_by(|a, b| {
                let y = |g: &Vec<usize>| paras[*g.last().expect("not empty")].0.last_y();
                y(a).total_cmp(&y(b))
            }) {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
        placed.push(i);
    }
    for g in groups {
        let members: Vec<&Para> = g.iter().map(|&i| paras[i].0).collect();
        let fid = id("t");
        let same = g.iter().all(|&i| paras[i].1 == paras[g[0]].1);
        let ids: Vec<Option<String>> = g
            .iter()
            .map(|&i| (!same && paras[i].1.iter().any(|v| !v)).then(|| id("p")))
            .collect();
        xml.push_str(&text_frame(&members, &ids, &fid, styles));
        if same {
            animate(&fid, paras[g[0]].1, &mut clicks);
        } else {
            for (k, &i) in g.iter().enumerate() {
                if let Some(pid) = &ids[k] {
                    animate(pid, paras[i].1, &mut clicks);
                }
            }
        }
    }
    xml.push_str(&timing(&clicks));
    styles.last_id = next_id;
    Slide { xml, pictures }
}

/// The animations of a slide: on each click, what appears and what
/// disappears (beamer's overlays).
fn timing(clicks: &[Vec<(String, bool)>]) -> String {
    if clicks.iter().all(Vec::is_empty) {
        return String::new();
    }
    let mut s = String::from(
        "<anim:par presentation:node-type=\"timing-root\"><anim:seq presentation:node-type=\"main-sequence\">",
    );
    for effects in clicks.iter().filter(|c| !c.is_empty()) {
        s.push_str("<anim:par smil:begin=\"next\"><anim:par smil:begin=\"0s\">");
        for (k, (target, enter)) in effects.iter().enumerate() {
            let (class, preset, to) = if *enter {
                ("entrance", "ooo-entrance-appear", "visible")
            } else {
                ("exit", "ooo-exit-disappear", "hidden")
            };
            let node = if k == 0 { "on-click" } else { "with-previous" };
            let _ = write!(
                s,
                "<anim:par smil:begin=\"0s\" smil:fill=\"hold\" presentation:node-type=\"{node}\" presentation:preset-class=\"{class}\" presentation:preset-id=\"{preset}\"><anim:set smil:begin=\"0s\" smil:dur=\"0.001s\" smil:fill=\"hold\" smil:targetElement=\"{target}\" smil:attributeName=\"visibility\" smil:to=\"{to}\"/></anim:par>"
            );
        }
        s.push_str("</anim:par></anim:par>");
    }
    s.push_str("</anim:seq></anim:par>\n");
    s
}

/// The attributes that give a text frame its style (and class).
/// A frame of text set flush left (`grow`) grows wider rather than wrap
/// a line that is wider in LibreOffice than in TeX (it is at least
/// `width` wide; others keep their width, for centring).
fn frame_style(class: Option<&str>, width: f64, grow: bool, styles: &mut Styles) -> String {
    if !grow && class.is_none() {
        return "draw:style-name=\"grText\"".into();
    }
    let props = format!(
        "<style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:auto-grow-height=\"false\" draw:auto-grow-width=\"true\" fo:min-width=\"{}\" draw:textarea-vertical-align=\"top\" draw:textarea-horizontal-align=\"left\" draw:fit-to-size=\"false\" style:shrink-to-fit=\"false\" fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"0pt\" fo:padding-right=\"0pt\"/>",
        pt(width)
    );
    match class {
        // Placeholders keep their width (Impress lays out growing ones
        // differently).
        Some(c) => format!("presentation:style-name=\"prText\" presentation:class=\"{c}\""),
        None => format!("draw:style-name=\"{}\"", styles.graphic.get(props)),
    }
}

/// Paragraphs as one text frame: each in the box TeX set it in, its
/// lines broken where TeX broke them, list items as lists.
/// `ids`: the paragraphs' ids (those animated on their own); `id`: the
/// frame's.
fn text_frame(paras: &[&Para], ids: &[Option<String>], id: &str, styles: &mut Styles) -> String {
    let Some(p0) = paras.first() else {
        return String::new();
    };
    let left = paras.iter().map(|p| p.left()).fold(f64::MAX, f64::min);
    let right = paras.iter().map(|p| p.r).fold(f64::MIN, f64::max);
    let (segment, list_styles) = lists(
        &paras.iter().map(|p| Some((*p, left))).collect::<Vec<_>>(),
        styles,
    );
    let mut nesting = Nesting::default();
    let mut out = String::new();
    let mut cursor: Option<f64> = None;
    let mut top = 0.0;
    let mut bottom = 0.0;
    for (k, p) in paras.iter().enumerate() {
        let list_style = &list_styles[segment[k]];
        let n = p.lines.len();
        let mut h = if n > 1 {
            (p.last_y() - p.first_y()) / (n - 1) as f64
        } else {
            p.node
                .num("B")
                .filter(|b| *b > 0.0)
                .unwrap_or(p.lines[0].runs[0].0.size * 1.2)
        };
        let list = p.depth > 0 && list_styles[segment[k]].is_some();
        let tab_origin = if list { p.l } else { left };
        let mut tabs = Vec::new();
        let mut text = String::new();
        let (mut a0, mut line_h, mut d0) = (0.0f64, h, 0.0);
        for (k, line) in p.lines.iter().enumerate() {
            let (s, _, desc) = spans(line, tab_origin, styles, &mut tabs);
            if k == 0 {
                // Where the paragraph's first baseline is in its line.
                a0 = h - desc;
                line_h = h;
                d0 = desc;
            }
            if k > 0 {
                text.push_str("<text:line-break/>");
            }
            text.push_str(&s);
        }
        let align = p.node.mark.prop("A").unwrap_or("j");
        let text_align = match align {
            "c" => "center",
            "r" => "end",
            "l" => "start",
            _ => "justify",
        };
        let (margin, indent) = if list {
            (0.0, 0.0)
        } else if matches!(align, "j" | "l") {
            (p.l - left, p.lines[0].x0() - p.l)
        } else {
            (p.l - left, 0.0)
        };
        // A line closer to the previous paragraph than its line height
        // (boxes stacked tightly): a smaller line height.
        if n == 1
            && let Some(c) = cursor
            && p.first_y() - a0 < c
        {
            h = (p.first_y() + d0 - c).max(d0 + 0.5);
            a0 = h - d0;
            line_h = h;
        }
        let line_top = p.first_y() - a0;
        let space = match cursor {
            None => {
                top = line_top;
                0.0
            }
            Some(c) => (line_top - c).max(0.0),
        };
        let end = line_top + n as f64 * line_h;
        cursor = Some(end);
        bottom = end;
        let pstyle = styles.para.get(format!(
            "<style:paragraph-properties fo:margin-top=\"{}\" fo:margin-bottom=\"0pt\" fo:margin-left=\"{}\" fo:margin-right=\"0pt\" fo:text-indent=\"{}\" fo:line-height=\"{}\" fo:text-align=\"{text_align}\">{}</style:paragraph-properties>",
            pt(space),
            pt(margin),
            pt(indent),
            pt(h),
            tab_stops(&tabs)
        ));
        let pid = match &ids[k] {
            Some(i) => format!(" xml:id=\"{i}\""),
            None => String::new(),
        };
        let para_xml = format!("<text:p text:style-name=\"{pstyle}\"{pid}>{text}</text:p>");
        let d = if list { p.depth } else { 0 };
        let labelled = !p.label.is_empty() || p.label_pic.is_some();
        nesting.to(&mut out, segment[k], d, labelled, list_style.as_deref());
        out.push_str(&para_xml);
    }
    nesting.close(&mut out);
    format!(
        "<draw:frame draw:id=\"{id}\" xml:id=\"{id}\" {} draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:text-box>{out}</draw:text-box></draw:frame>\n",
        frame_style(
            p0.class,
            right - left,
            paras
                .iter()
                .all(|p| matches!(p.node.mark.prop("A").unwrap_or("j"), "j" | "l")),
            styles
        ),
        pt(left),
        pt(top),
        pt(right - left),
        pt(bottom - top)
    )
}

/// A line of text outside paragraphs, in a frame of its own.
fn loose_line(line: &Line, class: Option<&str>, styles: &mut Styles) -> String {
    let mut tabs = Vec::new();
    let (s, ascent, descent) = spans(line, line.x0(), styles, &mut tabs);
    let pstyle = styles.para.get(format!(
        "<style:paragraph-properties fo:margin-top=\"0pt\" fo:margin-bottom=\"0pt\" fo:margin-left=\"0pt\" fo:margin-right=\"0pt\" fo:text-indent=\"0pt\" fo:line-height=\"100%\">{}</style:paragraph-properties>",
        tab_stops(&tabs)
    ));
    let width = (line.x1() - line.x0()) * 1.02 + 1.0;
    format!(
        "<draw:frame {} draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:text-box><text:p text:style-name=\"{pstyle}\">{s}</text:p></draw:text-box></draw:frame>\n",
        frame_style(class, width, true, styles),
        pt(line.x0()),
        pt(line.y() - ascent),
        pt(width),
        pt(ascent + descent)
    )
}
