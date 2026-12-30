//! The presentation front end: the pages of a PDF file as the slides of
//! an ODP presentation.
//!
//! The slides are analysed by `slides.rs` (the pages of a beamer frame
//! one slide, their differences on clicks); this module writes them:
//!
//! * each slide is a `draw:page` of the page's size;
//! * the text frames are text boxes (`draw:frame` with `draw:text-box`),
//!   in the document's fonts (embedded in the package when their files
//!   are found), so that the text can be edited;
//! * everything else that is drawn (rules, backgrounds, mathematics drawn
//!   by glyphs that are not text) is one SVG picture per slide, under the
//!   rest; pictures, images, tables and media are shapes of their own;
//! * what appears and disappears on a click is animated
//!   (`ooo-entrance-appear`, `ooo-exit-disappear`).

use std::fmt::Write as _;

use retex_pdf_reader::PdfFile;

use crate::package::{NS, XML_HEAD, package};
use crate::para::{
    COVERED_CELL, ListLevel, Nesting, Styles, borders_xml, cell_xml, level_xml, list_level,
    piece_xml, tab_stops,
};
use crate::slides::{
    self, Align, Link, Media, Paragraph, Shape, Slide, Slot, SpanLine, Table, Target, TextFrame,
    TextLine, Transition, TransitionStyle,
};
use crate::styles::{StyleSet, escape, pt, text_props};
use crate::{Converted, Options};

/// Converts every page of `pdf`.
pub fn convert(pdf: &PdfFile, opts: &Options) -> Converted {
    let (data, warnings) = slides::convert(pdf, opts, write);
    Converted { data, warnings }
}

const MIME: &str = "application/vnd.oasis.opendocument.presentation";

/// The package of a presentation.
fn write(deck: &slides::Deck, styles: &mut Styles) -> Vec<u8> {
    let mut files: Vec<(String, &'static str, Vec<u8>)> = Vec::new();
    let mut body = String::new();
    let mut page_styles = StyleSet::new("drawing-page", "dp");
    for (k, slide) in deck.slides.iter().enumerate() {
        let num = k + 1;
        let page_style = page_styles.get(drawing_page(slide.transition.as_ref(), slide.advance));
        let _ = writeln!(
            body,
            "<draw:page draw:name=\"page{num}\" draw:style-name=\"{page_style}\" draw:master-page-name=\"Default\">"
        );
        body.push_str(&slide_xml(slide, styles));
        body.push_str(&notes_page(&slide.notes));
        for (name, data) in &slide.pictures {
            let name = picture_name(name);
            if !files.iter().any(|f| f.0 == name) {
                files.push((name, "image/svg+xml", data.clone()));
            }
        }
        body.push_str("</draw:page>\n");
    }
    files.append(&mut styles.files.list);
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
        pt(deck.width),
        pt(deck.height)
    );
    package(
        MIME,
        &content,
        &styles_xml,
        &files,
        &retex_flow::Metadata::default(),
    )
}

/// The name in the package of an SVG picture of the model.
fn picture_name(name: &str) -> String {
    format!("Pictures/{name}.svg")
}

/// The properties of a slide: the transition to it, and how long it is
/// shown.
fn drawing_page(trans: Option<&Transition>, duration: Option<f64>) -> String {
    let mut props = String::new();
    if let Some(t) = trans {
        // PDF directions: 0 left to right, 90 bottom to top, 180 right to
        // left, 270 top to bottom.
        let from = match t.direction {
            90 => "fromBottom",
            180 => "fromRight",
            270 => "fromTop",
            _ => "fromLeft",
        };
        let wipe = match t.direction {
            90 => ("topToBottom", true),
            180 => ("leftToRight", true),
            270 => ("topToBottom", false),
            _ => ("leftToRight", false),
        };
        let orient = if t.horizontal {
            "horizontal"
        } else {
            "vertical"
        };
        let (ty, sub, reverse) = match t.style {
            TransitionStyle::Split => ("barnDoorWipe", orient, !t.inward),
            TransitionStyle::Blinds => ("blindsWipe", orient, false),
            TransitionStyle::Box => ("irisWipe", "rectangle", !t.inward),
            TransitionStyle::Wipe => ("barWipe", wipe.0, wipe.1),
            TransitionStyle::Dissolve | TransitionStyle::Glitter => ("dissolve", "", false),
            TransitionStyle::Fly | TransitionStyle::Cover => ("slideWipe", from, false),
            TransitionStyle::Uncover => ("slideWipe", from, true),
            TransitionStyle::Push => ("pushWipe", from, false),
            TransitionStyle::Fade => ("fade", "crossfade", false),
        };
        let _ = write!(props, " smil:type=\"{ty}\"");
        if !sub.is_empty() {
            let _ = write!(props, " smil:subtype=\"{sub}\"");
        }
        if reverse {
            props.push_str(" smil:direction=\"reverse\"");
        }
        let d = t.duration;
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
fn notes_page(notes: &[String]) -> String {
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

/// The shapes and text frames of a slide, and its animations.
fn slide_xml(slide: &Slide, styles: &mut Styles) -> String {
    let mut xml = String::new();
    // Numbered for the whole document: `xml:id`s are unique in the file.
    let mut next_id = styles.last_id;
    let mut id = |prefix: &str| {
        next_id += 1;
        format!("{prefix}{next_id}")
    };
    // Shapes first (pictures under the text), in order.
    let mut shape_ids = Vec::new();
    for (shape, _) in &slide.shapes {
        let sid = id("s");
        let attrs = format!("draw:id=\"{sid}\" xml:id=\"{sid}\"");
        xml.push_str(&shape_xml(shape, &attrs, styles));
        shape_ids.push(sid);
    }
    let mut frame_ids = Vec::new();
    let mut para_ids = Vec::new();
    for frame in &slide.frames {
        let fid = id("t");
        let uniform = frame.uniform();
        let ids: Vec<Option<String>> = frame
            .paras
            .iter()
            .map(|p| (!uniform && p.visible.iter().any(|v| !v)).then(|| id("p")))
            .collect();
        xml.push_str(&text_frame(frame, &ids, &fid, styles));
        frame_ids.push(fid);
        para_ids.push(ids);
    }
    styles.last_id = next_id;
    let clicks: Vec<Vec<(String, bool)>> = slide
        .clicks()
        .into_iter()
        .map(|c| {
            c.into_iter()
                .map(|(t, enter)| {
                    let id = match t {
                        Target::Shape(i) => shape_ids[i].clone(),
                        Target::Frame(f) => frame_ids[f].clone(),
                        Target::Para(f, k) => para_ids[f][k].clone().unwrap_or_default(),
                    };
                    (id, enter)
                })
                .collect()
        })
        .collect();
    xml.push_str(&timing(&clicks));
    xml
}

/// A shape as a `draw:frame` with the attributes `attrs` (its ids).
fn shape_xml(shape: &Shape, attrs: &str, styles: &mut Styles) -> String {
    match shape {
        Shape::Background {
            name,
            width,
            height,
        } => format!(
            "<draw:frame {attrs} draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"0pt\" svg:y=\"0pt\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"image/svg+xml\"/></draw:frame>\n",
            pt(*width),
            pt(*height),
            picture_name(name)
        ),
        Shape::Picture { name, rect: b, alt } => format!(
            "<draw:frame {attrs} draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"image/svg+xml\"/><svg:title>{}</svg:title></draw:frame>\n",
            pt(b[0]),
            pt(b[1]),
            pt(b[2] - b[0]),
            pt(b[3] - b[1]),
            picture_name(name),
            escape(alt)
        ),
        Shape::Image(i) => {
            let name = styles.files.picture(&i.data, i.ext);
            format!(
                "<draw:frame {attrs} draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>\n",
                pt(i.x),
                pt(i.y),
                pt(i.width),
                pt(i.height)
            )
        }
        Shape::Table(t) => table_xml(t, attrs, styles),
        Shape::Media(m) => media_xml(m, attrs, styles),
        Shape::Line(l) => line_xml(l, attrs, styles),
    }
}

/// A link's target in the package: a URI, or a slide by name.
fn href(link: &Link) -> String {
    match link {
        Link::Uri(u) => u.clone(),
        Link::Slide(n) => format!("#page{n}"),
    }
}

/// The spans of a line as `text:span`s; tabs are at their runs'
/// positions from `left`, added to `tabs`.
fn spans_xml(line: &SpanLine, left: f64, styles: &mut Styles, tabs: &mut Vec<f64>) -> String {
    let mut out = String::new();
    for s in &line.spans {
        let r = s.run;
        let props = text_props(
            styles.fonts.get(&r.font),
            r.size,
            r.color,
            s.raise,
            r.small_caps,
            s.tracking,
        );
        let style = styles.text.get(props);
        if s.tab {
            tabs.push(r.x0 - left);
            // (In the run's style: a tab in the reader's default size would
            // move the baseline of a line of a fixed height.)
            let _ = write!(
                out,
                "<text:span text:style-name=\"{style}\"><text:tab/></text:span>"
            );
        }
        for (piece, link) in &s.pieces {
            piece_xml(&mut out, piece, link.as_ref().map(href).as_deref(), &style);
        }
    }
    out
}

/// A movie or sound as a media player, its file embedded.
fn media_xml(m: &Media, attrs: &str, styles: &mut Styles) -> String {
    let href = match m.embedded {
        Some(data) => styles.media_data(m.file, data),
        None => styles.media_file(m.file),
    };
    let b = m.rect;
    format!(
        "<draw:frame {attrs} draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:plugin xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"application/vnd.sun.star.media\"><draw:param draw:name=\"Loop\" draw:value=\"{}\"/><draw:param draw:name=\"Mute\" draw:value=\"{}\"/><draw:param draw:name=\"VolumeDB\" draw:value=\"0\"/><draw:param draw:name=\"Zoom\" draw:value=\"fit\"/></draw:plugin><svg:title>{}</svg:title></draw:frame>\n",
        pt(b[0]),
        pt(b[1]),
        pt((b[2] - b[0]).max(1.0)),
        pt((b[3] - b[1]).max(1.0)),
        escape(&href),
        m.looped,
        m.muted,
        escape(m.file)
    )
}

/// A table shape: its cells' paragraphs, its rules the cells' borders.
fn table_xml(t: &Table, attrs: &str, styles: &mut Styles) -> String {
    // The cells first, then the rows' styles (their heights), then the
    // columns'.
    let mut cells = Vec::new();
    // LibreOffice takes the height of an empty cell from the text size of
    // the cell's style, and only if the cell has no paragraph.
    let size = pt(t.text_size());
    let empty = format!(
        "<style:text-properties fo:font-size=\"{size}\" style:font-size-asian=\"{size}\" style:font-size-complex=\"{size}\"/>"
    );
    for row in &t.rows {
        let mut xml = String::new();
        for slot in &row.cells {
            let c = match slot {
                Slot::Empty => {
                    let style = styles.cells.get(empty.clone());
                    xml.push_str(&cell_xml(&style, 1, 1, ""));
                    continue;
                }
                Slot::Covered => {
                    xml.push_str(COVERED_CELL);
                    continue;
                }
                Slot::Cell(c) => c,
            };
            let mut body = String::new();
            for line in &c.lines {
                let mut tabs = Vec::new();
                let spans = spans_xml(&line.spans, 0.0, styles, &mut tabs);
                let style = styles.para.get(format!(
                    "<style:paragraph-properties fo:margin-left=\"{}\" fo:margin-right=\"{}\" fo:text-align=\"{}\"{}/>",
                    pt(line.margin_left),
                    pt(line.margin_right),
                    align_name(line.align),
                    line.height.map_or(String::new(), |h| format!(
                        " fo:line-height=\"{}\"",
                        pt(h)
                    ))
                ));
                let _ = write!(body, "<text:p text:style-name=\"{style}\">{spans}</text:p>");
            }
            let fill = match &c.background {
                Some(color) => format!("draw:fill=\"solid\" draw:fill-color=\"{color}\""),
                None => "draw:fill=\"none\"".to_owned(),
            };
            let style = styles.cells.get(format!(
                "<style:graphic-properties {fill} draw:textarea-vertical-align=\"{}\" fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"0pt\" fo:padding-right=\"0pt\"/><style:paragraph-properties{}/>{}",
                if c.middle { "middle" } else { "bottom" },
                borders_xml(&c.rules),
                if body.is_empty() { empty.as_str() } else { "" }
            ));
            xml.push_str(&cell_xml(&style, c.columns, c.rows, &body));
        }
        xml.push_str("</table:table-row>\n");
        cells.push(xml);
    }
    let mut rows = String::new();
    for (row, xml) in t.rows.iter().zip(cells) {
        let style = styles.rows.get(format!(
            "<style:table-row-properties style:row-height=\"{}\"/>",
            pt(row.height)
        ));
        let _ = write!(rows, "<table:table-row table:style-name=\"{style}\">{xml}");
    }
    let mut columns = String::new();
    for w in &t.columns {
        let style = styles.columns.get(format!(
            "<style:table-column-properties style:column-width=\"{}\"/>",
            pt(*w)
        ));
        let _ = write!(
            columns,
            "<table:table-column table:style-name=\"{style}\"/>"
        );
    }
    format!(
        "<draw:frame {attrs} draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><table:table>{columns}{rows}</table:table></draw:frame>\n",
        pt(t.x),
        pt(t.y),
        pt(t.width),
        pt(t.height)
    )
}

/// The value of `fo:text-align`.
fn align_name(a: Align) -> &'static str {
    match a {
        Align::Start => "start",
        Align::Center => "center",
        Align::End => "end",
        Align::Justify => "justify",
    }
}

/// The animations of a slide: on each click, what appears and what
/// disappears (beamer's overlays), by id.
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

/// A list's style: its image bullets are the slide's pictures. The labels
/// hang to the left of the paragraphs' margins, and the levels have no
/// indent of their own: LibreOffice measures tab stops from the margin and
/// the level's indent up to version 24.2, from the margin alone in 26.8.
fn list_style(levels: &[ListLevel], styles: &mut Styles) -> String {
    let levels: Vec<ListLevel> = levels
        .iter()
        .map(|l| match l {
            ListLevel::Image {
                name,
                bullet,
                space_before,
                min_label_width,
            } => ListLevel::Image {
                name: picture_name(name),
                bullet: *bullet,
                space_before: *space_before,
                min_label_width: *min_label_width,
            },
            l => l.clone(),
        })
        .collect();
    let xml = levels
        .iter()
        .enumerate()
        .map(|(k, l)| {
            let mut level = list_level(l, &mut styles.fonts);
            level.before = -level.width;
            level_xml(k + 1, &level)
        })
        .collect();
    styles.lists.get(xml)
}

/// A text frame: each paragraph in the box TeX set it in, its lines
/// broken where TeX broke them, list items as lists. `ids`: the
/// paragraphs' ids (those animated on their own); `id`: the frame's.
fn text_frame(frame: &TextFrame, ids: &[Option<String>], id: &str, styles: &mut Styles) -> String {
    let list_styles: Vec<Option<String>> = frame
        .lists
        .iter()
        .map(|l| l.as_ref().map(|l| list_style(l, styles)))
        .collect();
    // (Frames that are not placeholders grow with their lines.)
    let room = frame.class.map_or(0.0, |_| frame.room());
    let mut nesting = Nesting::default();
    let mut out = String::new();
    for (k, p) in frame.paras.iter().enumerate() {
        out.push_str(&para_xml(
            p,
            ids[k].as_deref(),
            frame.x,
            room,
            &list_styles,
            &mut nesting,
            styles,
        ));
    }
    nesting.close(&mut out);
    format!(
        "<draw:frame draw:id=\"{id}\" xml:id=\"{id}\" {} draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:text-box>{out}</draw:text-box></draw:frame>\n",
        frame_style(frame.class, frame.width, frame.grow, styles),
        pt(frame.x),
        pt(frame.y),
        pt(frame.width + room),
        pt(frame.height)
    )
}

/// A paragraph of a text frame, and the lists opened and closed before
/// it; `id` its id, if it is animated; `left` the frame's left edge;
/// `room` what the frame is wider than TeX's box.
fn para_xml(
    p: &Paragraph,
    id: Option<&str>,
    left: f64,
    room: f64,
    list_styles: &[Option<String>],
    nesting: &mut Nesting,
    styles: &mut Styles,
) -> String {
    let mut tabs = Vec::new();
    let mut text = String::new();
    for (k, line) in p.lines.iter().enumerate() {
        if k > 0 {
            text.push_str("<text:line-break/>");
        }
        // (LibreOffice's tab stops are from the paragraph's margin.)
        text.push_str(&spans_xml(line, left + p.margin, styles, &mut tabs));
    }
    let pstyle = styles.para.get(format!(
        "<style:paragraph-properties fo:margin-top=\"{}\" fo:margin-bottom=\"0pt\" fo:margin-left=\"{}\" fo:margin-right=\"{}\" fo:text-indent=\"{}\" fo:line-height=\"{}\" fo:text-align=\"{}\">{}</style:paragraph-properties>",
        pt(p.space_before),
        pt(p.margin),
        pt(if p.align == Align::Justify {
            p.margin_right + room
        } else {
            0.0
        }),
        pt(p.indent),
        pt(p.line_height),
        align_name(p.align),
        tab_stops(&tabs)
    ));
    let pid = match id {
        Some(i) => format!(" xml:id=\"{i}\""),
        None => String::new(),
    };
    let mut out = String::new();
    nesting.to(&mut out, &p.lists, p.labelled, list_styles);
    let _ = write!(
        out,
        "<text:p text:style-name=\"{pstyle}\"{pid}>{text}</text:p>"
    );
    out
}

/// A line of text outside paragraphs, in a frame of its own.
fn line_xml(l: &TextLine, attrs: &str, styles: &mut Styles) -> String {
    let mut tabs = Vec::new();
    let s = spans_xml(&l.spans, l.x, styles, &mut tabs);
    let pstyle = styles.para.get(format!(
        "<style:paragraph-properties fo:margin-top=\"0pt\" fo:margin-bottom=\"0pt\" fo:margin-left=\"0pt\" fo:margin-right=\"0pt\" fo:text-indent=\"0pt\" fo:line-height=\"100%\">{}</style:paragraph-properties>",
        tab_stops(&tabs)
    ));
    format!(
        "<draw:frame {attrs} {} draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:text-box><text:p text:style-name=\"{pstyle}\">{s}</text:p></draw:text-box></draw:frame>\n",
        frame_style(l.class, l.width, true, styles),
        pt(l.x),
        pt(l.y),
        pt(l.width),
        pt(l.height)
    )
}
