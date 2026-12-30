//! The PPTX front end: the slide model (`slides.rs`) as an Office Open
//! XML presentation (ECMA-376 Part 1, PresentationML and DrawingML,
//! transitional, as PowerPoint writes it).
//!
//! * The package has one slide master (a white background, a title and
//!   a body placeholder), three layouts (blank, title only, title slide),
//!   a theme whose fonts are the deck's main font, and a notes master
//!   with its own theme where a slide has notes. What most slides draw
//!   alike (`master.rs`) is a picture of the master; the slides' own
//!   pictures are without it, and slides drawn otherwise hide it.
//! * Each shape of the model is a shape of its slide, in the model's
//!   order: pictures (`p:pic`; PNG and JPEG images as they are, SVG
//!   pictures as `asvg:svgBlip` beside a PNG image drawn by resvg),
//!   tables (`p:graphicFrame` with an `a:tbl`), movies and sounds (`p:pic`
//!   with `a:videoFile` or `a:audioFile`, and Office 2010's `p14:media`
//!   for an embedded file), lines of text; then the text
//!   frames, as text boxes (`p:sp`) without insets or autofit, with TeX's
//!   line breaks, baselines, margins and alignment. Frame titles are
//!   title placeholders.
//! * What appears and disappears on a click (`Slide::clicks`) is an
//!   appear or disappear effect of the main sequence (`p:timing`), by
//!   shape or by paragraph (`p:txEl`, `p:pRg`).
//! * The fonts whose files retex has are embedded as Embedded OpenType
//!   font parts.
//!
//! PresentationML, like WordprocessingML, is a schema of sequences: the
//! elements below are written in the order of the transitional XSDs.

use std::collections::HashMap;
use std::fmt::Write as _;

use resvg::tiny_skia;
use retex_pdf_reader::PdfFile;

use crate::collect::Run;
use crate::master::Master;
use crate::opc::units::{centipoints, emu};
use crate::opc::{Package, XML_HEAD, ctype, rel};
use crate::para::{ListLevel, Numbering, Rule, Rules, Styles, media_type, numbering};
use crate::slides::{
    self, Align, Deck, Link, Media, Paragraph, Shape, Slide, Slot, SpanLine, Table, Target,
    TextFrame, TextLine, Transition, TransitionStyle,
};
use crate::styles::{escape, hex};
use crate::svgpng::{SVG_EXT, svg_png};
use crate::{Converted, Options};

/// Converts every page of `pdf`: a slide per beamer frame.
pub fn convert(pdf: &PdfFile, opts: &Options) -> Converted {
    let (data, warnings) = slides::convert(pdf, opts, write);
    Converted { data, warnings }
}

/// The namespaces of PresentationML's parts.
const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

const PRESENTATION: &str = "ppt/presentation.xml";
const MASTER: &str = "ppt/slideMasters/slideMaster1.xml";
const NOTES_MASTER: &str = "ppt/notesMasters/notesMaster1.xml";
const THEME: &str = "ppt/theme/theme1.xml";
const NOTES_THEME: &str = "ppt/theme/theme2.xml";

/// The layouts: part, `type`, name.
const LAYOUTS: [(&str, &str, &str); 4] = [
    ("ppt/slideLayouts/slideLayout1.xml", "blank", "Blank"),
    (
        "ppt/slideLayouts/slideLayout2.xml",
        "titleOnly",
        "Title Only",
    ),
    ("ppt/slideLayouts/slideLayout3.xml", "title", "Title Slide"),
    (
        "ppt/slideLayouts/slideLayout4.xml",
        "obj",
        "Title and Content",
    ),
];

/// The URI of Office 2010's media extension in a shape's `p:nvPr`
/// ([MS-PPTX] 2.2.4), and the namespace of its `p14:media`.
const MEDIA_EXT: &str = "{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}";
const P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";

/// PowerPoint's built-in table style without lines or fills ("No Style,
/// No Grid"): the cells' rules and fills are their own.
const NO_TABLE_STYLE: &str = "{2D5ABB26-0587-4C30-8999-92F81FD0307C}";

/// The size of the notes pages (portrait letter, as PowerPoint's).
const NOTES_SIZE: (i64, i64) = (6_858_000, 9_144_000);

/// What `p:spTree` starts with: the group's own properties.
const TREE_HEAD: &str = "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>";

/// Writes `deck` as a PPTX package.
pub fn write(deck: &Deck, styles: &mut Styles) -> Vec<u8> {
    let mut w = Pptx {
        pkg: Package::new(),
        part: String::new(),
        media: HashMap::new(),
        fallbacks: HashMap::new(),
        images: 0,
        movies: 0,
        slides: deck.slides.len(),
        fonts: Vec::new(),
    };
    let font = main_font(deck, styles);
    let link_color = link_color(deck);
    w.pkg.add_part(
        PRESENTATION,
        ctype::PRESENTATION,
        Vec::new(), // replaced below, once the ids are known
    );
    w.pkg.relate("", rel::OFFICE_DOCUMENT, PRESENTATION);
    let master_rel = w.pkg.relate(PRESENTATION, rel::SLIDE_MASTER, MASTER);
    // The master, its layouts and theme.
    let mut layout_ids = String::new();
    for (k, (part, kind, name)) in LAYOUTS.iter().enumerate() {
        w.pkg
            .add_part(part, ctype::SLIDE_LAYOUT, layout(kind, name).into_bytes());
        w.pkg.relate(part, rel::SLIDE_MASTER, MASTER);
        let id = w.pkg.relate(MASTER, rel::SLIDE_LAYOUT, part);
        let _ = write!(
            layout_ids,
            "<p:sldLayoutId id=\"{}\" r:id=\"{id}\"/>",
            2_147_483_649 + k as u64
        );
    }
    w.pkg.relate(MASTER, rel::THEME, THEME);
    // What most slides draw alike, drawn by the master.
    let shared = crate::master::master(deck);
    let mut decoration = String::new();
    if let Some(m) = &shared {
        w.part = MASTER.to_owned();
        let blip = w.svg_blip(&m.svg, m.width);
        decoration = pic(
            4,
            "Background 4",
            "",
            &blip,
            [0.0, 0.0, m.width, m.height],
            "",
            "",
        );
    }
    w.pkg.add_part(
        MASTER,
        ctype::SLIDE_MASTER,
        master(deck, &layout_ids, &decoration, styles).into_bytes(),
    );
    w.pkg.add_part(
        THEME,
        ctype::THEME,
        theme("retex", &font, &link_color).into_bytes(),
    );
    w.pkg.relate(PRESENTATION, rel::THEME, THEME);
    // The notes master, if a slide has notes.
    let notes = deck.slides.iter().any(|s| !s.notes.is_empty());
    let mut notes_master = String::new();
    if notes {
        let id = w.pkg.relate(PRESENTATION, rel::NOTES_MASTER, NOTES_MASTER);
        let _ = write!(
            notes_master,
            "<p:notesMasterIdLst><p:notesMasterId r:id=\"{id}\"/></p:notesMasterIdLst>"
        );
        w.pkg.add_part(
            NOTES_MASTER,
            ctype::NOTES_MASTER,
            notes_master_xml(deck).into_bytes(),
        );
        w.pkg.relate(NOTES_MASTER, rel::THEME, NOTES_THEME);
        w.pkg.add_part(
            NOTES_THEME,
            ctype::THEME,
            theme("retex notes", &font, &link_color).into_bytes(),
        );
    }
    // The slides.
    let mut slide_ids = String::new();
    for (k, slide) in deck.slides.iter().enumerate() {
        let n = k + 1;
        let part = slide_part(n);
        let id = w.pkg.relate(PRESENTATION, rel::SLIDE, &part);
        let _ = write!(slide_ids, "<p:sldId id=\"{}\" r:id=\"{id}\"/>", 255 + n);
        let xml = w.slide(n, slide, shared.as_ref().map(|m| (m, m.shown[k])), styles);
        w.pkg.add_part(&part, ctype::SLIDE, xml.into_bytes());
        if !slide.notes.is_empty() {
            let notes_part = format!("ppt/notesSlides/notesSlide{n}.xml");
            w.pkg.relate(&part, rel::NOTES_SLIDE, &notes_part);
            w.pkg.relate(&notes_part, rel::NOTES_MASTER, NOTES_MASTER);
            w.pkg.relate(&notes_part, rel::SLIDE, &part);
            w.pkg.add_part(
                &notes_part,
                ctype::NOTES_SLIDE,
                notes_slide(&slide.notes).into_bytes(),
            );
        }
    }
    // The presentation's other parts.
    for (part, kind, ct, xml) in [
        (
            "ppt/presProps.xml",
            rel::PRES_PROPS,
            ctype::PRES_PROPS,
            format!("{XML_HEAD}<p:presentationPr {NS}/>\n"),
        ),
        (
            "ppt/viewProps.xml",
            rel::VIEW_PROPS,
            ctype::VIEW_PROPS,
            format!(
                "{XML_HEAD}<p:viewPr {NS}><p:normalViewPr><p:restoredLeft sz=\"15620\"/><p:restoredTop sz=\"94660\"/></p:normalViewPr><p:gridSpacing cx=\"76200\" cy=\"76200\"/></p:viewPr>\n"
            ),
        ),
        (
            "ppt/tableStyles.xml",
            rel::TABLE_STYLES,
            ctype::TABLE_STYLES,
            format!(
                "{XML_HEAD}<a:tblStyleLst xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" def=\"{NO_TABLE_STYLE}\"/>\n"
            ),
        ),
    ] {
        w.pkg.relate(PRESENTATION, kind, part);
        w.pkg.add_part(part, ct, xml.into_bytes());
    }
    // The fonts of the text.
    let fonts = w.embedded_fonts(styles);
    let embed = if fonts.is_empty() {
        String::new()
    } else {
        " embedTrueTypeFonts=\"1\"".to_owned()
    };
    // CT_Presentation: sldMasterIdLst, notesMasterIdLst, sldIdLst, sldSz,
    // notesSz, embeddedFontLst, defaultTextStyle. In this order.
    let slide_list = if slide_ids.is_empty() {
        String::new()
    } else {
        format!("<p:sldIdLst>{slide_ids}</p:sldIdLst>")
    };
    let presentation = format!(
        "{XML_HEAD}<p:presentation {NS} saveSubsetFonts=\"1\"{embed}>\
         <p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"{master_rel}\"/></p:sldMasterIdLst>\
         {notes_master}{slide_list}\
         <p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"{}\" cy=\"{}\"/>{fonts}\
         <p:defaultTextStyle>{}</p:defaultTextStyle>\
         </p:presentation>\n",
        slide_size(deck.width),
        slide_size(deck.height),
        NOTES_SIZE.0,
        NOTES_SIZE.1,
        list_style("+mn-lt", 1800, "tx1")
    );
    w.pkg.replace_part(PRESENTATION, presentation.into_bytes());
    let title = deck.slides.first().and_then(|s| {
        s.frames
            .iter()
            .find(|f| f.class == Some("title"))
            .map(frame_text)
    });
    w.pkg.properties(&retex_flow::Metadata {
        title,
        ..retex_flow::Metadata::default()
    });
    w.pkg.finish()
}

struct Pptx {
    pkg: Package,
    /// The part being written (a slide).
    part: String,
    /// The media parts, by content.
    media: HashMap<Vec<u8>, String>,
    /// The PNG part drawn for each SVG picture (by its data), if one.
    fallbacks: HashMap<Vec<u8>, Option<String>>,
    /// The image and movie parts so far.
    images: usize,
    movies: usize,
    /// The number of slides (the targets of links).
    slides: usize,
    /// The fonts of the text and bullets, by PostScript name, in the
    /// order first used.
    fonts: Vec<String>,
}

/// The part of slide `n` (from 1).
fn slide_part(n: usize) -> String {
    format!("ppt/slides/slide{n}.xml")
}

/// A slide's side in EMU, within PresentationML's limits (1 to 56
/// inches).
fn slide_size(pt: f64) -> i64 {
    emu(pt).clamp(914_400, 51_206_400)
}

/// A frame's text, its lines joined by spaces.
fn frame_text(f: &TextFrame) -> String {
    let mut out = String::new();
    for p in &f.paras {
        for line in &p.lines {
            for s in &line.spans {
                for (t, _) in &s.pieces {
                    out.push_str(t);
                }
            }
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The family of the font most of the deck's text is in.
fn main_font(deck: &Deck, styles: &mut Styles) -> String {
    let mut count: HashMap<String, usize> = HashMap::new();
    for slide in &deck.slides {
        for f in &slide.frames {
            for p in &f.paras {
                for line in &p.lines {
                    for s in &line.spans {
                        let n: usize = s.pieces.iter().map(|(t, _)| t.len()).sum();
                        let family = styles.fonts.get(&s.run.font).family.clone();
                        *count.entry(family).or_default() += n;
                    }
                }
            }
        }
    }
    count
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map_or_else(|| "Latin Modern Sans".to_owned(), |(f, _)| f)
}

/// The colour of the deck's first link (the theme's colour of links,
/// which PowerPoint gives their text), blue if none.
fn link_color(deck: &Deck) -> String {
    for slide in &deck.slides {
        for f in &slide.frames {
            for p in &f.paras {
                for line in &p.lines {
                    for s in &line.spans {
                        if s.pieces.iter().any(|(_, l)| l.is_some()) {
                            return rgb(s.run.color);
                        }
                    }
                }
            }
        }
    }
    "0000FF".to_owned()
}

/// A colour as DrawingML writes it (`RRGGBB`).
fn rgb(c: [f64; 3]) -> String {
    hex(c).trim_start_matches('#').to_ascii_uppercase()
}

/// `<a:xfrm>` (or `p:xfrm`, `tag`) of a box in points.
fn xfrm(tag: &str, x: f64, y: f64, w: f64, h: f64) -> String {
    format!(
        "<{tag}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></{tag}>",
        emu(x),
        emu(y),
        emu(w).max(0),
        emu(h).max(0)
    )
}

/// The text properties of the levels of a list style (a master's
/// `p:titleStyle`, ...): no bullets, no spacing, size `size`
/// (hundredths of a point) in font `font` and scheme colour `color`.
fn list_style(font: &str, size: u32, color: &str) -> String {
    let mut s = String::new();
    for k in 1..=9 {
        // CT_TextParagraphProperties: lnSpc, spcBef, spcAft, bullet,
        // defRPr. CT_TextCharacterProperties: fill, latin, ea, cs.
        let _ = write!(
            s,
            "<a:lvl{k}pPr marL=\"0\" algn=\"l\" rtl=\"0\"><a:lnSpc><a:spcPct val=\"100000\"/></a:lnSpc><a:spcBef><a:spcPts val=\"0\"/></a:spcBef><a:spcAft><a:spcPts val=\"0\"/></a:spcAft><a:buNone/><a:defRPr sz=\"{size}\" kern=\"0\"><a:solidFill><a:schemeClr val=\"{color}\"/></a:solidFill><a:latin typeface=\"{font}\"/></a:defRPr></a:lvl{k}pPr>"
        );
    }
    s
}

/// The text of the frames of class `class` (titles, bodies): for each
/// list level (0 outside lists, then 1, 2, ...), the font family, size
/// (hundredths of a point) and colour of most of its characters.
fn text_of(deck: &Deck, class: &str, styles: &mut Styles) -> Vec<Option<(String, u32, String)>> {
    let mut count: Vec<HashMap<(String, u32, String), usize>> = Vec::new();
    for slide in &deck.slides {
        for f in slide.frames.iter().filter(|f| f.class == Some(class)) {
            for p in &f.paras {
                let level = p.level().min(8);
                while count.len() <= level {
                    count.push(HashMap::new());
                }
                for line in &p.lines {
                    for s in &line.spans {
                        let n: usize = s.pieces.iter().map(|(t, _)| t.trim().len()).sum();
                        let family = styles.fonts.get(&s.run.font).family.clone();
                        let size = (s.run.size * 100.0).round() as u32;
                        *count[level]
                            .entry((family, size, rgb(s.run.color)))
                            .or_default() += n;
                    }
                }
            }
        }
    }
    count
        .into_iter()
        .map(|c| {
            c.into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
                .map(|(k, _)| k)
        })
        .collect()
}

/// A master's text style (`p:titleStyle`, `p:bodyStyle`) from what most
/// of its placeholders' text has, level by level (level 1 the text
/// outside lists and in their first level), `size` where nothing is
/// known.
fn measured_style(levels: &[Option<(String, u32, String)>], size: u32) -> String {
    let at = |k: usize| {
        levels
            .get(k)
            .cloned()
            .flatten()
            .or_else(|| levels.iter().flatten().next().cloned())
    };
    let mut s = String::new();
    for k in 1..=9 {
        // Level 1: the text outside lists, or else the lists' first.
        let m = if k == 1 {
            at(0).or_else(|| at(1))
        } else {
            at(k)
        };
        let (font, size, color) = match m {
            Some((f, z, c)) => (escape(&f), z, format!("<a:srgbClr val=\"{c}\"/>")),
            None => (
                "+mn-lt".to_owned(),
                size,
                "<a:schemeClr val=\"tx1\"/>".to_owned(),
            ),
        };
        // CT_TextParagraphProperties: lnSpc, spcBef, spcAft, bullet,
        // defRPr. CT_TextCharacterProperties: fill, latin.
        let _ = write!(
            s,
            "<a:lvl{k}pPr marL=\"0\" algn=\"l\" rtl=\"0\"><a:lnSpc><a:spcPct val=\"100000\"/></a:lnSpc><a:spcBef><a:spcPts val=\"0\"/></a:spcBef><a:spcAft><a:spcPts val=\"0\"/></a:spcAft><a:buNone/><a:defRPr sz=\"{size}\" kern=\"0\"><a:solidFill>{color}</a:solidFill><a:latin typeface=\"{font}\"/></a:defRPr></a:lvl{k}pPr>"
        );
    }
    s
}

/// A placeholder shape of a master or layout: its type (and index), its
/// box.
fn placeholder(id: usize, name: &str, ph: &str, b: Option<[f64; 4]>) -> String {
    let sp_pr = match b {
        Some(b) => format!(
            "<p:spPr>{}</p:spPr>",
            xfrm("a:xfrm", b[0], b[1], b[2], b[3])
        ),
        None => "<p:spPr/>".to_owned(),
    };
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr>{ph}</p:nvPr></p:nvSpPr>{sp_pr}<p:txBody><a:bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"t\"><a:noAutofit/></a:bodyPr><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\"/></a:p></p:txBody></p:sp>"
    )
}

/// The slide master: a white background, a title and a body placeholder,
/// what the slides draw alike (`decoration`, a picture), its layouts
/// (`ids`) and the text styles.
fn master(deck: &Deck, ids: &str, decoration: &str, styles: &mut Styles) -> String {
    let (w, h) = (deck.width, deck.height);
    let title = placeholder(
        2,
        "Title Placeholder 1",
        "<p:ph type=\"title\"/>",
        Some([w * 0.05, h * 0.04, w * 0.9, h * 0.14]),
    );
    let body = placeholder(
        3,
        "Text Placeholder 2",
        "<p:ph type=\"body\" idx=\"1\"/>",
        Some([w * 0.05, h * 0.22, w * 0.9, h * 0.7]),
    );
    // CT_SlideMaster: cSld, clrMap, sldLayoutIdLst, txStyles.
    format!(
        "{XML_HEAD}<p:sldMaster {NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{TREE_HEAD}{decoration}{title}{body}</p:spTree></p:cSld>\
         <p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>\
         <p:sldLayoutIdLst>{ids}</p:sldLayoutIdLst>\
         <p:txStyles><p:titleStyle>{}</p:titleStyle><p:bodyStyle>{}</p:bodyStyle><p:otherStyle>{}</p:otherStyle></p:txStyles>\
         </p:sldMaster>\n",
        measured_style(&text_of(deck, "title", styles), 2000),
        measured_style(&text_of(deck, "outline", styles), 1400),
        list_style("+mn-lt", 1800, "tx1"),
    )
}

/// A layout: blank, title only (a title placeholder) or title slide (a
/// title and a subtitle), its placeholders where the master has them.
fn layout(kind: &str, name: &str) -> String {
    let shapes = match kind {
        "titleOnly" => placeholder(2, "Title 1", "<p:ph type=\"title\"/>", None),
        "obj" => format!(
            "{}{}",
            placeholder(2, "Title 1", "<p:ph type=\"title\"/>", None),
            placeholder(
                3,
                "Content Placeholder 2",
                "<p:ph type=\"body\" idx=\"1\"/>",
                None
            )
        ),
        "title" => format!(
            "{}{}",
            placeholder(2, "Title 1", "<p:ph type=\"ctrTitle\"/>", None),
            placeholder(3, "Subtitle 2", "<p:ph type=\"subTitle\" idx=\"1\"/>", None)
        ),
        _ => String::new(),
    };
    format!(
        "{XML_HEAD}<p:sldLayout {NS} type=\"{kind}\" preserve=\"1\"><p:cSld name=\"{name}\"><p:spTree>{TREE_HEAD}{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>\n"
    )
}

/// A theme: its colours (black on white, the links' colour), the fonts
/// (`font` for headings and text) and the formats, three of each list as
/// the schema has it.
fn theme(name: &str, font: &str, link: &str) -> String {
    let font = escape(font);
    let colors = [
        ("dk1", "000000"),
        ("lt1", "FFFFFF"),
        ("dk2", "1F1F1F"),
        ("lt2", "EEEEEE"),
        ("accent1", "3333B2"),
        ("accent2", "B23333"),
        ("accent3", "33B233"),
        ("accent4", "B2B233"),
        ("accent5", "33B2B2"),
        ("accent6", "B233B2"),
        ("hlink", link),
        ("folHlink", link),
    ];
    let mut clr = String::new();
    for (n, v) in colors {
        let _ = write!(clr, "<a:{n}><a:srgbClr val=\"{v}\"/></a:{n}>");
    }
    let fonts = format!("<a:latin typeface=\"{font}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>");
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let line = format!("<a:ln w=\"6350\">{fill}<a:prstDash val=\"solid\"/></a:ln>");
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    format!(
        "{XML_HEAD}<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"{name}\"><a:themeElements>\
         <a:clrScheme name=\"retex\">{clr}</a:clrScheme>\
         <a:fontScheme name=\"retex\"><a:majorFont>{fonts}</a:majorFont><a:minorFont>{fonts}</a:minorFont></a:fontScheme>\
         <a:fmtScheme name=\"retex\"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst><a:lnStyleLst>{line}{line}{line}</a:lnStyleLst><a:effectStyleLst>{effect}{effect}{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme>\
         </a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>\n"
    )
}

/// The notes master: the slide's picture above, the notes below.
fn notes_master_xml(deck: &Deck) -> String {
    let (nw, _) = NOTES_SIZE;
    let iw = 5_486_400;
    let ih = (iw as f64 * deck.height / deck.width.max(1.0)) as i64;
    let x = (nw - iw) / 2;
    format!(
        "{XML_HEAD}<p:notesMaster {NS}><p:cSld><p:spTree>{TREE_HEAD}\
         <p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\" idx=\"2\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"685800\"/><a:ext cx=\"{iw}\" cy=\"{ih}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr></p:sp>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" sz=\"quarter\" idx=\"3\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{}\"/><a:ext cx=\"{iw}\" cy=\"3600450\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\"/></a:p></p:txBody></p:sp>\
         </p:spTree></p:cSld>\
         <p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>\
         <p:notesStyle>{}</p:notesStyle></p:notesMaster>\n",
        685_800 + ih + 457_200,
        list_style("+mn-lt", 1200, "tx1")
    )
}

/// The notes page of a slide: its picture, and the notes, a paragraph
/// per line.
fn notes_slide(notes: &[String]) -> String {
    let mut paras = String::new();
    for n in notes {
        for line in n.lines() {
            if line.trim().is_empty() {
                paras.push_str("<a:p><a:endParaRPr lang=\"en-US\"/></a:p>");
            } else {
                let _ = write!(
                    paras,
                    "<a:p><a:r><a:rPr lang=\"en-US\"/><a:t>{}</a:t></a:r></a:p>",
                    escape(line)
                );
            }
        }
    }
    if paras.is_empty() {
        paras.push_str("<a:p><a:endParaRPr lang=\"en-US\"/></a:p>");
    }
    format!(
        "{XML_HEAD}<p:notes {NS}><p:cSld><p:spTree>{TREE_HEAD}\
         <p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\" idx=\"2\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"3\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp>\
         </p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>\n"
    )
}

/// What a click animates: a shape (by id), or a paragraph of it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Effect {
    spid: usize,
    para: Option<usize>,
    enter: bool,
}

/// What a slide's text shapes are, for the build list: by id, whether
/// their effects are by paragraph, and the deepest level animated.
#[derive(Default)]
struct Builds {
    text: HashMap<usize, (bool, usize)>,
}

/// A movie or sound of a slide, for its media node: the shape's id,
/// whether it is a sound, looped, muted.
struct MediaNode {
    spid: usize,
    audio: bool,
    looped: bool,
    muted: bool,
    /// Whether it plays when the slide is shown.
    autostart: bool,
}

impl Pptx {
    /// The XML of slide `n` (its relationships added to the package);
    /// `shared`: the master's picture of what the slides draw alike, and
    /// whether this slide shows it (its backgrounds without it).
    fn slide(
        &mut self,
        n: usize,
        slide: &Slide,
        shared: Option<(&Master, bool)>,
        styles: &mut Styles,
    ) -> String {
        self.part = slide_part(n);
        let pictures: HashMap<&str, &[u8]> = slide
            .pictures
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_slice()))
            .collect();
        // The layout: title slide (a subtitle), title only, or blank.
        let class = |c: &str| {
            slide.frames.iter().any(|f| f.class == Some(c))
                || slide
                    .shapes
                    .iter()
                    .any(|(s, _)| matches!(s, Shape::Line(l) if l.class == Some(c)))
        };
        let layout = if class("subtitle") {
            2
        } else if class("outline") {
            3
        } else if class("title") {
            1
        } else {
            0
        };
        self.pkg
            .relate(&self.part.clone(), rel::SLIDE_LAYOUT, LAYOUTS[layout].0);
        let mut ph = Placeholders {
            title: if layout == 2 { "ctrTitle" } else { "title" },
            title_used: false,
            subtitle_used: false,
            body_used: false,
        };
        let mut tree = String::new();
        let mut next = 1;
        let mut builds = Builds::default();
        let mut media = Vec::new();
        let mut shape_ids = Vec::new();
        // Backgrounds left out (all their elements are the master's).
        let mut absent = Vec::new();
        for (shape, _) in &slide.shapes {
            next += 1;
            let id = next;
            shape_ids.push(id);
            match shape {
                Shape::Background {
                    name,
                    width,
                    height,
                } => {
                    let svg = match shared {
                        Some((m, true)) => m.rest.get(name).and_then(|r| r.as_deref()),
                        _ => pictures.get(name.as_str()).copied(),
                    };
                    if let Some(svg) = svg {
                        let blip = self.svg_blip(svg, *width);
                        tree.push_str(&pic(
                            id,
                            &format!("Background {id}"),
                            "",
                            &blip,
                            [0.0, 0.0, *width, *height],
                            "",
                            "",
                        ));
                    } else {
                        absent.push(id);
                    }
                }
                Shape::Picture { name, rect: b, alt } => {
                    if let Some(svg) = pictures.get(name.as_str()) {
                        let blip = self.svg_blip(svg, b[2] - b[0]);
                        tree.push_str(&pic(
                            id,
                            &format!("Picture {id}"),
                            alt,
                            &blip,
                            [b[0], b[1], b[2] - b[0], b[3] - b[1]],
                            "",
                            "",
                        ));
                    }
                }
                Shape::Image(i) => {
                    let ct = if i.ext == "png" {
                        "image/png"
                    } else {
                        "image/jpeg"
                    };
                    let part = self.image(&i.data, i.ext, ct);
                    let rid = self.relate(rel::IMAGE, &part);
                    tree.push_str(&pic(
                        id,
                        &format!("Image {id}"),
                        "",
                        &format!("<a:blip r:embed=\"{rid}\"/>"),
                        [i.x, i.y, i.width, i.height],
                        "",
                        "",
                    ));
                }
                Shape::Table(t) => tree.push_str(&self.table(id, t, styles)),
                Shape::Media(m) => {
                    let (xml, audio) = self.media_shape(id, m, styles);
                    tree.push_str(&xml);
                    media.push(MediaNode {
                        spid: id,
                        audio,
                        looped: m.looped,
                        muted: m.muted,
                        autostart: m.autostart,
                    });
                }
                Shape::Line(l) => {
                    builds.text.insert(id, (false, 1));
                    tree.push_str(&self.line_box(id, l, &mut ph, styles));
                }
            }
        }
        let mut frame_ids = Vec::new();
        for frame in &slide.frames {
            next += 1;
            frame_ids.push(next);
            builds.text.insert(next, (false, 1));
            tree.push_str(&self.text_box(next, frame, &mut ph, &pictures, styles));
        }
        // The animations.
        let clicks: Vec<Vec<Effect>> = slide
            .clicks()
            .into_iter()
            .map(|c| {
                c.into_iter()
                    .map(|(t, enter)| match t {
                        Target::Shape(i) => Effect {
                            spid: shape_ids[i],
                            para: None,
                            enter,
                        },
                        Target::Frame(f) => Effect {
                            spid: frame_ids[f],
                            para: None,
                            enter,
                        },
                        Target::Para(f, k) => {
                            let spid = frame_ids[f];
                            let lvl = slide.frames[f].paras[k].level().max(1);
                            let b = builds.text.entry(spid).or_insert((true, 1));
                            *b = (true, b.1.max(lvl));
                            Effect {
                                spid,
                                para: Some(k),
                                enter,
                            }
                        }
                    })
                    .collect()
            })
            .map(|c: Vec<Effect>| {
                c.into_iter()
                    .filter(|e| !absent.contains(&e.spid))
                    .collect()
            })
            .collect();
        // A slide that does not show what the master draws alike hides
        // the master's shapes.
        let hide = if matches!(shared, Some((_, false))) {
            " showMasterSp=\"0\""
        } else {
            ""
        };
        // CT_Slide: cSld, clrMapOvr, transition, timing.
        format!(
            "{XML_HEAD}<p:sld {NS}{hide}><p:cSld><p:spTree>{TREE_HEAD}{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{}{}</p:sld>\n",
            transition(slide.transition.as_ref(), slide.advance),
            timing(&clicks, &builds, &media)
        )
    }

    /// Notes that the text uses font `ps` (a PostScript name).
    fn use_font(&mut self, ps: &str) {
        if !self.fonts.iter().any(|f| f == ps) {
            self.fonts.push(ps.to_owned());
        }
    }

    /// The fonts of the text embedded (ECMA-376 Part 1, 19.2.1.9), as
    /// PowerPoint and LibreOffice embed them: each face whose file
    /// retex has, as an Embedded OpenType font part ([`eot`]) related to
    /// the presentation, the regular, bold, italic or bold italic face of
    /// its family; the `p:embeddedFontLst` of the presentation, empty if
    /// none.
    fn embedded_fonts(&mut self, styles: &mut Styles) -> String {
        // The faces of each family: regular, bold, italic, bold italic.
        let mut families: Vec<(String, [Option<String>; 4])> = Vec::new();
        for ps in &self.fonts {
            let face = styles.fonts.get(ps);
            if face.file.is_none() {
                continue;
            }
            let slot = usize::from(face.bold) + 2 * usize::from(face.italic);
            match families.iter_mut().find(|f| f.0 == face.family) {
                Some(f) => {
                    f.1[slot].get_or_insert_with(|| ps.clone());
                }
                None => {
                    let mut faces = [None, None, None, None];
                    faces[slot] = Some(ps.clone());
                    families.push((face.family.clone(), faces));
                }
            }
        }
        let mut list = String::new();
        let mut n = 0;
        for (family, faces) in families {
            // CT_EmbeddedFontListEntry: font, regular, bold, italic,
            // boldItalic.
            let mut entry = String::new();
            for (tag, ps) in ["regular", "bold", "italic", "boldItalic"]
                .iter()
                .zip(faces)
            {
                let Some(ps) = ps else {
                    continue;
                };
                let Some(data) = styles.fonts.get(&ps).file.as_ref().and_then(|f| eot(&f.1)) else {
                    continue;
                };
                n += 1;
                let part = format!("ppt/fonts/font{n}.fntdata");
                self.pkg.add_media(&part, ctype::FONT_DATA, data);
                let id = self.pkg.relate(PRESENTATION, rel::FONT, &part);
                let _ = write!(entry, "<p:{tag} r:id=\"{id}\"/>");
            }
            if !entry.is_empty() {
                let _ = write!(
                    list,
                    "<p:embeddedFont><p:font typeface=\"{}\"/>{entry}</p:embeddedFont>",
                    escape(&family)
                );
            }
        }
        if list.is_empty() {
            list
        } else {
            format!("<p:embeddedFontLst>{list}</p:embeddedFontLst>")
        }
    }

    /// A relationship of the slide being written.
    fn relate(&mut self, kind: &str, target: &str) -> String {
        let part = self.part.clone();
        self.pkg.relate(&part, kind, target)
    }

    /// The part of an image (or another medium) with data `data`, added
    /// once.
    fn image(&mut self, data: &[u8], ext: &str, content_type: &str) -> String {
        if let Some(p) = self.media.get(data) {
            return p.clone();
        }
        self.images += 1;
        let part = format!("ppt/media/image{}.{ext}", self.images);
        self.pkg.add_media(&part, content_type, data.to_vec());
        self.media.insert(data.to_vec(), part.clone());
        part
    }

    /// The `a:blip` of an SVG picture shown `width` points wide: a PNG
    /// image drawn from it, the SVG in the blip's extension list; the SVG
    /// alone if it cannot be drawn.
    fn svg_blip(&mut self, svg: &[u8], width: f64) -> String {
        let svg_part = self.image(svg, "svg", "image/svg+xml");
        let png = match self.fallbacks.get(svg) {
            Some(p) => p.clone(),
            None => {
                let p = svg_png(svg, width).map(|png| self.image(&png, "png", "image/png"));
                self.fallbacks.insert(svg.to_vec(), p.clone());
                p
            }
        };
        let svg_id = self.relate(rel::IMAGE, &svg_part);
        match png {
            Some(png) => {
                let png_id = self.relate(rel::IMAGE, &png);
                format!(
                    "<a:blip r:embed=\"{png_id}\"><a:extLst><a:ext uri=\"{SVG_EXT}\"><asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" r:embed=\"{svg_id}\"/></a:ext></a:extLst></a:blip>"
                )
            }
            None => format!("<a:blip r:embed=\"{svg_id}\"/>"),
        }
    }

    /// The PNG image of an SVG picture shown `width` points wide (a list's
    /// image bullet), its relationship's id.
    fn png_blip(&mut self, svg: &[u8], width: f64) -> Option<String> {
        let png = match self.fallbacks.get(svg) {
            Some(p) => p.clone(),
            None => {
                let p = svg_png(svg, width).map(|png| self.image(&png, "png", "image/png"));
                self.fallbacks.insert(svg.to_vec(), p.clone());
                p
            }
        }?;
        Some(self.relate(rel::IMAGE, &png))
    }

    /// A movie or sound: a picture (a plain poster) with the file's
    /// relationship, and whether it is a sound.
    fn media_shape(&mut self, id: usize, m: &Media, styles: &mut Styles) -> (String, bool) {
        let ct = media_type(m.file).unwrap_or("application/octet-stream");
        let audio = ct.starts_with("audio/");
        let kind = if audio { rel::AUDIO } else { rel::VIDEO };
        let data = match m.embedded {
            Some(d) => Some(d.to_vec()),
            None => (styles.read_file)(m.file),
        };
        // Office 2010's media extension, for an embedded file: its media
        // relationship, and the time trimmed off its start and end.
        let mut extension = String::new();
        let rid = match data {
            Some(d) => {
                let length = media_length(&d);
                let part = match self.media.get(&d) {
                    Some(p) => p.clone(),
                    None => {
                        self.movies += 1;
                        let ext = m
                            .file
                            .rsplit_once('.')
                            .map(|(_, e)| e.to_ascii_lowercase())
                            .filter(|e| {
                                !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric())
                            })
                            .unwrap_or_else(|| "bin".to_owned());
                        let part = format!("ppt/media/media{}.{ext}", self.movies);
                        self.pkg.add_media(&part, ct, d.clone());
                        self.media.insert(d, part.clone());
                        part
                    }
                };
                let rid = self.relate(kind, &part);
                let media_id = self.relate(rel::MEDIA, &part);
                let trim = trim(m.start, m.stop, length);
                let media = if trim.is_empty() {
                    format!("<p14:media xmlns:p14=\"{P14}\" r:embed=\"{media_id}\"/>")
                } else {
                    format!(
                        "<p14:media xmlns:p14=\"{P14}\" r:embed=\"{media_id}\">{trim}</p14:media>"
                    )
                };
                let _ = write!(
                    extension,
                    "<p:extLst><p:ext uri=\"{MEDIA_EXT}\">{media}</p:ext></p:extLst>"
                );
                rid
            }
            None => {
                let part = self.part.clone();
                self.pkg.relate_external(&part, kind, m.file)
            }
        };
        let poster = self.image(&poster(), "png", "image/png");
        let poster_id = self.relate(rel::IMAGE, &poster);
        let b = m.rect;
        let element = if audio { "audioFile" } else { "videoFile" };
        let name = m.file.rsplit(['/', '\\']).next().unwrap_or(m.file);
        (
            pic(
                id,
                name,
                m.file,
                &format!("<a:blip r:embed=\"{poster_id}\"/>"),
                [b[0], b[1], (b[2] - b[0]).max(1.0), (b[3] - b[1]).max(1.0)],
                "<a:hlinkClick r:id=\"\" action=\"ppaction://media\"/>",
                &format!("<a:{element} r:link=\"{rid}\"/>{extension}"),
            ),
            audio,
        )
    }

    /// The runs of a line; `tabs`: the positions of its tabs, from `left`.
    fn runs(
        &mut self,
        line: &SpanLine,
        left: f64,
        tabs: &mut Vec<f64>,
        styles: &mut Styles,
    ) -> String {
        let mut out = String::new();
        // The size of the line's text that is not raised.
        let base = line
            .spans
            .iter()
            .filter(|s| s.raise.abs() < 0.01)
            .map(|s| s.run.size)
            .fold(0.0f64, f64::max);
        for s in &line.spans {
            self.use_font(&s.run.font);
            let r = s.run;
            let face = styles.fonts.get(&r.font);
            let (family, bold, italic) = (face.family.clone(), face.bold, face.italic);
            // Readers draw raised and lowered text smaller than its size
            // (as superscripts and subscripts): a script smaller than its
            // line has the line's size, which readers reduce to about
            // TeX's script size.
            let size = if s.raise.abs() >= 0.01 && r.size < base {
                base
            } else {
                r.size
            };
            let props = |link: &str| {
                let mut attrs = format!(
                    " lang=\"en-US\" sz=\"{}\"",
                    centipoints(size).clamp(100, 400_000)
                );
                if bold {
                    attrs.push_str(" b=\"1\"");
                }
                if italic {
                    attrs.push_str(" i=\"1\"");
                }
                if r.small_caps {
                    attrs.push_str(" cap=\"small\"");
                }
                let raise = (s.raise / size.max(1e-6) * 100_000.0).round() as i64;
                if raise != 0 {
                    let _ = write!(attrs, " baseline=\"{raise}\"");
                }
                let tracking = (s.tracking * 100.0).round() as i64;
                if tracking != 0 {
                    let _ = write!(attrs, " spc=\"{tracking}\"");
                }
                // CT_TextCharacterProperties: fill, latin, hlinkClick.
                format!(
                    "<a:rPr{attrs}><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:latin typeface=\"{}\"/>{link}</a:rPr>",
                    rgb(r.color),
                    escape(&family)
                )
            };
            if s.tab {
                tabs.push(r.x0 - left);
                let _ = write!(out, "<a:r>{}<a:t>\t</a:t></a:r>", props(""));
            }
            for (text, link) in &s.pieces {
                if text.is_empty() {
                    continue;
                }
                let hlink = match link {
                    None => String::new(),
                    Some(l) => self.hlink(l),
                };
                let _ = write!(
                    out,
                    "<a:r>{}<a:t>{}</a:t></a:r>",
                    props(&hlink),
                    escape(text)
                );
            }
        }
        out
    }

    /// `a:hlinkClick` to a URI or a slide.
    fn hlink(&mut self, link: &Link) -> String {
        match link {
            Link::Uri(u) => {
                let part = self.part.clone();
                let id = self.pkg.relate_external(&part, rel::HYPERLINK, u);
                format!("<a:hlinkClick r:id=\"{id}\"/>")
            }
            Link::Slide(n) if *n >= 1 && *n <= self.slides => {
                let id = self.relate(rel::SLIDE, &slide_part(*n));
                format!("<a:hlinkClick r:id=\"{id}\" action=\"ppaction://hlinksldjump\"/>")
            }
            Link::Slide(_) => String::new(),
        }
    }

    /// A text frame as a text box (or a placeholder for a title).
    fn text_box(
        &mut self,
        id: usize,
        f: &TextFrame,
        ph: &mut Placeholders,
        pictures: &HashMap<&str, &[u8]>,
        styles: &mut Styles,
    ) -> String {
        // A frame of text set flush left is not wrapped: its lines are
        // TeX's, which a reader's wider font would break again.
        let wrap = f.grow && f.paras.iter().all(|p| p.align == Align::Start);
        // (LibreOffice wraps placeholders all the same.)
        let room = f.room();
        let mut body = String::new();
        for p in &f.paras {
            body.push_str(&self.para(p, f, room, pictures, styles));
        }
        sp(
            id,
            ph.take(f.class),
            [f.x, f.y, f.width + room, f.height],
            wrap,
            &body,
        )
    }

    /// A line of text outside paragraphs, as a text box of its own.
    fn line_box(
        &mut self,
        id: usize,
        l: &TextLine,
        ph: &mut Placeholders,
        styles: &mut Styles,
    ) -> String {
        let mut tabs = Vec::new();
        let runs = self.runs(&l.spans, l.x, &mut tabs, styles);
        let body = format!(
            "<a:p><a:pPr marL=\"0\" algn=\"l\"><a:lnSpc><a:spcPct val=\"100000\"/></a:lnSpc><a:spcBef><a:spcPts val=\"0\"/></a:spcBef><a:buNone/>{}</a:pPr>{runs}</a:p>",
            tab_list(&tabs)
        );
        sp(
            id,
            ph.take(l.class),
            [l.x, l.y, l.width, l.height],
            true,
            &body,
        )
    }

    /// A paragraph of a text frame, `room` wider than TeX's box.
    fn para(
        &mut self,
        p: &Paragraph,
        f: &TextFrame,
        room: f64,
        pictures: &HashMap<&str, &[u8]>,
        styles: &mut Styles,
    ) -> String {
        let size = p
            .lines
            .iter()
            .flat_map(|l| l.spans.first())
            .map(|s| s.run.size)
            .next()
            .unwrap_or(10.0);
        // The margin and first line's indent, and the bullet.
        let level = f
            .lists
            .get(p.lists.last().copied().unwrap_or(usize::MAX))
            .and_then(Option::as_ref)
            .and_then(|levels| levels.get(p.level() - 1).or(levels.last()));
        let (mut mar_l, mut indent, bullet) = match level {
            None => (p.margin.max(0.0), p.indent, "<a:buNone/>".to_owned()),
            Some(ListLevel::Image {
                name,
                bullet: b,
                space_before,
                min_label_width,
            }) => {
                let bullet = match pictures.get(name.as_str()) {
                    Some(svg) if p.labelled => match self.png_blip(svg, b[2] - b[0]) {
                        // Without a size: LibreOffice leaves out a picture
                        // bullet whose size is in points.
                        Some(rid) => {
                            format!("<a:buBlip><a:blip r:embed=\"{rid}\"/></a:buBlip>")
                        }
                        None => "<a:buChar char=\"\u{2022}\"/>".to_owned(),
                    },
                    _ => "<a:buNone/>".to_owned(),
                };
                (space_before + min_label_width, -min_label_width, bullet)
            }
            Some(ListLevel::Label {
                label,
                indent,
                width,
                ..
            }) => {
                let bullet = if p.labelled {
                    let own = if p.label.is_empty() { label } else { &p.label };
                    self.label_bullet(own, styles)
                } else {
                    "<a:buNone/>".to_owned()
                };
                (indent.max(0.0) + width.max(0.0), -width.max(0.0), bullet)
            }
        };
        if level.is_some() && !p.labelled {
            indent = 0.0;
        }
        // The indent of a single line is a margin (see below).
        if level.is_none() && p.lines.len() == 1 && mar_l + indent >= 0.0 {
            mar_l += indent;
            indent = 0.0;
        }
        mar_l = mar_l.max(0.0);
        if mar_l + indent < 0.0 {
            indent = -mar_l;
        }
        let mut tabs = Vec::new();
        let mut runs = String::new();
        for (k, line) in p.lines.iter().enumerate() {
            if k > 0 {
                runs.push_str("<a:br/>");
            }
            runs.push_str(&self.runs(line, f.x + mar_l, &mut tabs, styles));
        }
        let lvl = if p.level() > 0 {
            format!(" lvl=\"{}\"", (p.level() - 1).min(8))
        } else {
            String::new()
        };
        // Only an indent that is not 0: LibreOffice leaves out the tab
        // stops of a paragraph that has one.
        let indent = match emu(indent) {
            0 => String::new(),
            i => format!(" indent=\"{i}\""),
        };
        let mar_r = match p.align {
            Align::Justify => match emu(p.margin_right + room) {
                0 => String::new(),
                m => format!(" marR=\"{m}\""),
            },
            _ => String::new(),
        };
        // CT_TextParagraphProperties: lnSpc, spcBef, bullet, tabLst.
        format!(
            "<a:p><a:pPr marL=\"{}\"{mar_r}{lvl}{indent} algn=\"{}\"><a:lnSpc><a:spcPts val=\"{}\"/></a:lnSpc><a:spcBef><a:spcPts val=\"{}\"/></a:spcBef>{bullet}{}</a:pPr>{runs}<a:endParaRPr lang=\"en-US\" sz=\"{}\"/></a:p>",
            emu(mar_l),
            align(p.align),
            centipoints(p.line_height).clamp(0, 158_400),
            centipoints(p.space_before).clamp(0, 158_400),
            tab_list(&tabs),
            centipoints(size).clamp(100, 400_000)
        )
    }

    /// The bullet of a label of text: a number (`a:buAutoNum`, starting
    /// at the label's number) or a character, in the label's font, colour
    /// and size.
    fn label_bullet(&mut self, label: &[&Run], styles: &mut Styles) -> String {
        let text: String = label.iter().map(|r| r.text.as_str()).collect();
        let text = text.trim();
        let Some(run) = label.first() else {
            return "<a:buChar char=\"\u{2022}\"/>".to_owned();
        };
        self.use_font(&run.font);
        let family = styles.fonts.get(&run.font).family.clone();
        // CT_TextParagraphProperties: buClr, buSzPts, buFont, bullet. The
        // size in points: the transitional schema has a bullet's size in
        // percent as a string (`56%`), where PowerPoint writes thousandths.
        let look = format!(
            "<a:buClr><a:srgbClr val=\"{}\"/></a:buClr><a:buSzPts val=\"{}\"/>",
            rgb(run.color),
            centipoints(run.size).clamp(100, 400_000)
        );
        match numbering(text) {
            Some(n) => format!(
                "{look}<a:buFont typeface=\"{}\"/><a:buAutoNum type=\"{}\" startAt=\"{}\"/>",
                escape(&family),
                autonum(&n),
                n.start.clamp(1, 32767)
            ),
            None => {
                let c = text.chars().next().unwrap_or('\u{2022}');
                format!(
                    "{look}<a:buFont typeface=\"{}\"/><a:buChar char=\"{}\"/>",
                    escape(&family),
                    escape(&c.to_string())
                )
            }
        }
    }

    /// A table: its grid, its rows' cells (spans as `gridSpan`,
    /// `rowSpan`, `hMerge`, `vMerge`), TeX's rules as the cells' lines.
    fn table(&mut self, id: usize, t: &Table, styles: &mut Styles) -> String {
        let columns = t.columns.len();
        // The slots that cells spanning columns (h) and rows (v) cover.
        let mut h = vec![vec![false; columns]; t.rows.len()];
        let mut v = vec![vec![false; columns]; t.rows.len()];
        for (r, row) in t.rows.iter().enumerate() {
            for (c, slot) in row.cells.iter().enumerate() {
                if let Slot::Cell(cell) = slot {
                    for rr in r..(r + cell.rows.max(1)).min(t.rows.len()) {
                        for cc in c..(c + cell.columns.max(1)).min(columns) {
                            if cc > c {
                                h[rr][cc] = true;
                            }
                            if rr > r {
                                v[rr][cc] = true;
                            }
                        }
                    }
                }
            }
        }
        let empty_para = format!(
            "<a:p><a:endParaRPr lang=\"en-US\" sz=\"{}\"/></a:p>",
            centipoints(t.text_size())
        );
        let mut grid = String::new();
        for w in &t.columns {
            let _ = write!(grid, "<a:gridCol w=\"{}\"/>", emu(*w).max(0));
        }
        let mut rows = String::new();
        for (r, row) in t.rows.iter().enumerate() {
            let _ = write!(rows, "<a:tr h=\"{}\">", emu(row.height).max(0));
            for c in 0..columns {
                let slot = row.cells.get(c).unwrap_or(&Slot::Empty);
                let mut attrs = String::new();
                let (body, props) = match slot {
                    Slot::Cell(cell) => {
                        if cell.columns > 1 {
                            let _ = write!(attrs, " gridSpan=\"{}\"", cell.columns);
                        }
                        if cell.rows > 1 {
                            let _ = write!(attrs, " rowSpan=\"{}\"", cell.rows);
                        }
                        let mut body = String::new();
                        for line in &cell.lines {
                            let mut tabs = Vec::new();
                            let runs = self.runs(&line.spans, 0.0, &mut tabs, styles);
                            let _ = write!(
                                body,
                                "<a:p><a:pPr marL=\"{}\" marR=\"{}\" algn=\"{}\">{}<a:buNone/></a:pPr>{runs}</a:p>",
                                emu(line.margin_left.max(0.0)),
                                emu(line.margin_right.max(0.0)),
                                align(line.align),
                                line.height.map_or(String::new(), |h| format!(
                                    "<a:lnSpc><a:spcPts val=\"{}\"/></a:lnSpc>",
                                    centipoints(h)
                                ))
                            );
                        }
                        if body.is_empty() {
                            body.clone_from(&empty_para);
                        }
                        (
                            body,
                            cell_props(&cell.rules, cell.middle, cell.background.as_deref()),
                        )
                    }
                    _ => {
                        if h[r][c] {
                            attrs.push_str(" hMerge=\"1\"");
                        }
                        if v[r][c] {
                            attrs.push_str(" vMerge=\"1\"");
                        }
                        let none = Rules {
                            top: Rule::None,
                            bottom: Rule::None,
                            left: Rule::None,
                            right: Rule::None,
                        };
                        (empty_para.clone(), cell_props(&none, false, None))
                    }
                };
                // CT_TableCell: txBody, tcPr.
                let _ = write!(
                    rows,
                    "<a:tc{attrs}><a:txBody><a:bodyPr/><a:lstStyle/>{body}</a:txBody>{props}</a:tc>"
                );
            }
            rows.push_str("</a:tr>");
        }
        let height: f64 = t.rows.iter().map(|r| r.height).sum();
        format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Table {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr><a:tableStyleId>{NO_TABLE_STYLE}</a:tableStyleId></a:tblPr><a:tblGrid>{grid}</a:tblGrid>{rows}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
            xfrm("p:xfrm", t.x, t.y, t.width, height)
        )
    }
}

/// Which placeholders a slide has used: its first title and subtitle
/// are placeholders, others text boxes.
struct Placeholders {
    /// The type of the title's placeholder (`ctrTitle` on a title slide).
    title: &'static str,
    title_used: bool,
    subtitle_used: bool,
    body_used: bool,
}

impl Placeholders {
    /// The `p:ph` of a frame of class `class`, if it is the first.
    fn take(&mut self, class: Option<&str>) -> Option<String> {
        match class {
            Some("title") if !self.title_used => {
                self.title_used = true;
                Some(format!("<p:ph type=\"{}\"/>", self.title))
            }
            Some("subtitle") if !self.subtitle_used => {
                self.subtitle_used = true;
                Some("<p:ph type=\"subTitle\" idx=\"1\"/>".to_owned())
            }
            Some("outline") if !self.body_used => {
                self.body_used = true;
                Some("<p:ph type=\"body\" idx=\"1\"/>".to_owned())
            }
            _ => None,
        }
    }
}

/// A shape of text: its placeholder (if one), its box, whether its lines
/// are left unwrapped, its paragraphs. No insets, fill or autofit.
fn sp(id: usize, ph: Option<String>, b: [f64; 4], unwrapped: bool, body: &str) -> String {
    let (name, nv) = match &ph {
        Some(ph) => (
            format!("Title {id}"),
            format!("<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr>{ph}</p:nvPr>"),
        ),
        None => (
            format!("TextBox {id}"),
            "<p:cNvSpPr txBox=\"1\"/><p:nvPr/>".to_owned(),
        ),
    };
    // CT_TextBodyProperties: prstTxWarp, autofit.
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/>{nv}</p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"{}\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" rtlCol=\"0\" anchor=\"t\"><a:noAutofit/></a:bodyPr><a:lstStyle/>{body}</p:txBody></p:sp>",
        xfrm("a:xfrm", b[0], b[1], b[2], b[3]),
        if unwrapped { "none" } else { "square" }
    )
}

/// A picture shape: its id and name, its alternative text, its `a:blip`,
/// its box (left, top, width, height); `click` and `media`: what
/// `p:cNvPr` and `p:nvPr` hold besides (a movie's).
fn pic(
    id: usize,
    name: &str,
    alt: &str,
    blip: &str,
    b: [f64; 4],
    click: &str,
    media: &str,
) -> String {
    let alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
    let descr = if alt.is_empty() {
        String::new()
    } else {
        format!(" descr=\"{}\"", escape(&alt))
    };
    let c_nv_pr = if click.is_empty() {
        format!("<p:cNvPr id=\"{id}\" name=\"{}\"{descr}/>", escape(name))
    } else {
        format!(
            "<p:cNvPr id=\"{id}\" name=\"{}\"{descr}>{click}</p:cNvPr>",
            escape(name)
        )
    };
    let nv_pr = if media.is_empty() {
        "<p:nvPr/>".to_owned()
    } else {
        format!("<p:nvPr>{media}</p:nvPr>")
    };
    // CT_Picture: nvPicPr, blipFill, spPr.
    format!(
        "<p:pic><p:nvPicPr>{c_nv_pr}<p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr>{nv_pr}</p:nvPicPr><p:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
        xfrm("a:xfrm", b[0], b[1], b[2], b[3])
    )
}

/// A table cell's properties: no margins, its vertical alignment, TeX's
/// rules as its lines (`lnL`, `lnR`, `lnT`, `lnB`, in this order), its
/// background (`#rrggbb`).
fn cell_props(rules: &Rules, middle: bool, background: Option<&str>) -> String {
    let fill = background.map_or("<a:noFill/>".to_owned(), |c| {
        format!(
            "<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>",
            c.trim_start_matches('#').to_ascii_uppercase()
        )
    });
    let line = |tag: &str, r: Rule| match r {
        Rule::None => format!("<a:{tag} w=\"0\"><a:noFill/></a:{tag}>"),
        Rule::Single(w) => format!(
            "<a:{tag} w=\"{}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill><a:prstDash val=\"solid\"/></a:{tag}>",
            emu(w).clamp(0, 20_116_800)
        ),
        // LaTeX's: two rules of 0.4pt, 2pt apart.
        Rule::Double => format!(
            "<a:{tag} w=\"{}\" cap=\"flat\" cmpd=\"dbl\" algn=\"ctr\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill><a:prstDash val=\"solid\"/></a:{tag}>",
            emu(2.8)
        ),
    };
    format!(
        "<a:tcPr marL=\"0\" marR=\"0\" marT=\"0\" marB=\"0\" anchor=\"{}\">{}{}{}{}{fill}</a:tcPr>",
        if middle { "ctr" } else { "b" },
        line("lnL", rules.left),
        line("lnR", rules.right),
        line("lnT", rules.top),
        line("lnB", rules.bottom)
    )
}

/// A tab stop list (`a:tabLst`), left tabs at `tabs`.
fn tab_list(tabs: &[f64]) -> String {
    let stops = crate::para::stops(tabs);
    let stops: Vec<f64> = stops.into_iter().filter(|t| *t >= 0.0).collect();
    if stops.is_empty() {
        return String::new();
    }
    let mut s = String::from("<a:tabLst>");
    for t in stops {
        let _ = write!(s, "<a:tab pos=\"{}\" algn=\"l\"/>", emu(t));
    }
    s.push_str("</a:tabLst>");
    s
}

/// `algn` of an alignment.
fn align(a: Align) -> &'static str {
    match a {
        Align::Start => "l",
        Align::Center => "ctr",
        Align::End => "r",
        Align::Justify => "just",
    }
}

/// The automatic numbering of a label: DrawingML's schemes have the
/// number formats of LaTeX's labels with a period, a parenthesis after,
/// or both around; other labels take the nearest.
fn autonum(n: &Numbering) -> String {
    let base = match n.format {
        "a" => "alphaLc",
        "A" => "alphaUc",
        "i" => "romanLc",
        "I" => "romanUc",
        _ => "arabic",
    };
    let form = match (n.prefix, n.suffix) {
        ("(" | "[", _) => "ParenBoth",
        (_, ")") => "ParenR",
        ("", "") if base == "arabic" => "Plain",
        _ => "Period",
    };
    format!("{base}{form}")
}

/// The transition to a slide, and how long it is shown (`p:transition`).
fn transition(t: Option<&Transition>, advance: Option<f64>) -> String {
    let adv = advance.map_or(String::new(), |d| {
        format!(" advTm=\"{}\"", (d.max(0.0) * 1000.0).round() as i64)
    });
    let Some(t) = t else {
        return if adv.is_empty() {
            String::new()
        } else {
            format!("<p:transition{adv}/>")
        };
    };
    // PDF's directions: 0 left to right, 90 bottom to top, 180 right to
    // left, 270 top to bottom; DrawingML's, the way the slide moves.
    let dir = match t.direction {
        90 => "u",
        180 => "l",
        270 => "d",
        _ => "r",
    };
    let orient = if t.horizontal { "horz" } else { "vert" };
    let inward = if t.inward { "in" } else { "out" };
    let effect = match t.style {
        TransitionStyle::Split => format!("<p:split orient=\"{orient}\" dir=\"{inward}\"/>"),
        TransitionStyle::Blinds => format!("<p:blinds dir=\"{orient}\"/>"),
        TransitionStyle::Box => format!("<p:zoom dir=\"{inward}\"/>"),
        TransitionStyle::Wipe => format!("<p:wipe dir=\"{dir}\"/>"),
        TransitionStyle::Dissolve | TransitionStyle::Glitter => "<p:dissolve/>".to_owned(),
        TransitionStyle::Fly | TransitionStyle::Cover => format!("<p:cover dir=\"{dir}\"/>"),
        TransitionStyle::Uncover => format!("<p:pull dir=\"{dir}\"/>"),
        TransitionStyle::Push => format!("<p:push dir=\"{dir}\"/>"),
        TransitionStyle::Fade => "<p:fade/>".to_owned(),
    };
    let speed = if t.duration < 0.75 {
        "fast"
    } else if t.duration < 1.5 {
        "med"
    } else {
        "slow"
    };
    format!("<p:transition spd=\"{speed}\"{adv}>{effect}</p:transition>")
}

/// The animations of a slide (`p:timing`): the main sequence, a click
/// group per click with an appear or disappear effect per target; the
/// media's nodes (their loop and sound); the build list of the text
/// shapes animated. Media that play when the slide is shown have a first
/// group, started with the main sequence, of `playFrom` commands
/// (`p:cmd`, ECMA-376 Part 1, 19.5.21).
fn timing(clicks: &[Vec<Effect>], builds: &Builds, media: &[MediaNode]) -> String {
    let clicks: Vec<&Vec<Effect>> = clicks.iter().filter(|c| !c.is_empty()).collect();
    if clicks.is_empty() && media.is_empty() {
        return String::new();
    }
    let mut id = 1;
    let mut next = || {
        id += 1;
        id
    };
    // The build groups: by shape, entrances 0 and exits 1.
    let mut groups: Vec<(usize, u32)> = Vec::new();
    let mut nodes = String::new();
    let autostart: Vec<usize> = media
        .iter()
        .filter(|m| m.autostart)
        .map(|m| m.spid)
        .collect();
    if !clicks.is_empty() || !autostart.is_empty() {
        let seq = next();
        let _ = write!(
            nodes,
            "<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"{seq}\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>"
        );
        if !autostart.is_empty() {
            // Begun with the main sequence, not on a click.
            let (outer, inner) = (next(), next());
            let _ = write!(
                nodes,
                "<p:par><p:cTn id=\"{outer}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/><p:cond evt=\"onBegin\" delay=\"0\"><p:tn val=\"{seq}\"/></p:cond></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"{inner}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>"
            );
            for (k, spid) in autostart.iter().enumerate() {
                let node = if k == 0 { "afterEffect" } else { "withEffect" };
                let (effect, cmd) = (next(), next());
                let _ = write!(
                    nodes,
                    "<p:par><p:cTn id=\"{effect}\" presetID=\"1\" presetClass=\"mediacall\" presetSubtype=\"0\" fill=\"hold\" nodeType=\"{node}\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst><p:cmd type=\"call\" cmd=\"playFrom(0.0)\"><p:cBhvr><p:cTn id=\"{cmd}\" dur=\"1\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"{spid}\"/></p:tgtEl></p:cBhvr></p:cmd></p:childTnLst></p:cTn></p:par>"
                );
            }
            nodes.push_str("</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>");
        }
        for effects in clicks {
            let (outer, inner) = (next(), next());
            let _ = write!(
                nodes,
                "<p:par><p:cTn id=\"{outer}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"{inner}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>"
            );
            for (k, e) in effects.iter().enumerate() {
                let (class, to, grp) = if e.enter {
                    ("entr", "visible", 0)
                } else {
                    ("exit", "hidden", 1)
                };
                if builds.text.contains_key(&e.spid) && !groups.contains(&(e.spid, grp)) {
                    groups.push((e.spid, grp));
                }
                let node = if k == 0 { "clickEffect" } else { "withEffect" };
                let target = match e.para {
                    Some(p) => format!(
                        "<p:spTgt spid=\"{}\"><p:txEl><p:pRg st=\"{p}\" end=\"{p}\"/></p:txEl></p:spTgt>",
                        e.spid
                    ),
                    None => format!("<p:spTgt spid=\"{}\"/>", e.spid),
                };
                let (effect, set) = (next(), next());
                let _ = write!(
                    nodes,
                    "<p:par><p:cTn id=\"{effect}\" presetID=\"1\" presetClass=\"{class}\" presetSubtype=\"0\" fill=\"hold\" grpId=\"{grp}\" nodeType=\"{node}\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id=\"{set}\" dur=\"1\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst></p:cTn><p:tgtEl>{target}</p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"{to}\"/></p:to></p:set></p:childTnLst></p:cTn></p:par>"
                );
            }
            nodes.push_str("</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>");
        }
        nodes.push_str(
            "</p:childTnLst></p:cTn><p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst><p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>",
        );
    }
    for m in media {
        let tag = if m.audio { "audio" } else { "video" };
        let n = next();
        let _ = write!(
            nodes,
            "<p:{tag}><p:cMediaNode vol=\"80000\"{}><p:cTn id=\"{n}\"{} fill=\"hold\" display=\"0\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid=\"{}\"/></p:tgtEl></p:cMediaNode></p:{tag}>",
            if m.muted { " mute=\"1\"" } else { "" },
            if m.looped {
                " repeatCount=\"indefinite\""
            } else {
                ""
            },
            m.spid
        );
    }
    let mut builds_xml = String::new();
    for (spid, grp) in &groups {
        let (by_para, lvl) = builds.text[spid];
        if by_para {
            let _ = write!(
                builds_xml,
                "<p:bldP spid=\"{spid}\" grpId=\"{grp}\" build=\"p\" bldLvl=\"{lvl}\"/>"
            );
        } else {
            let _ = write!(
                builds_xml,
                "<p:bldP spid=\"{spid}\" grpId=\"{grp}\" animBg=\"1\"/>"
            );
        }
    }
    let builds_xml = if builds_xml.is_empty() {
        String::new()
    } else {
        format!("<p:bldLst>{builds_xml}</p:bldLst>")
    };
    format!(
        "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>{nodes}</p:childTnLst></p:cTn></p:par></p:tnLst>{builds_xml}</p:timing>"
    )
}

/// `p14:trim` ([MS-PPTX] 2.3.3.18): the milliseconds removed from the
/// start of a file (`start`, in seconds) and from its end (after `stop`,
/// where its `length` is known); empty if none.
fn trim(start: Option<f64>, stop: Option<f64>, length: Option<f64>) -> String {
    let ms = |s: f64| (s * 1000.0).round() as i64;
    let st = start.map_or(0, ms).max(0);
    let end = match (stop, length) {
        (Some(stop), Some(len)) if stop < len => ms(len - stop),
        _ => 0,
    };
    // Each less than the length less the other.
    let fits = length.is_none_or(|len| st + end < ms(len));
    if (st == 0 && end == 0) || !fits {
        return String::new();
    }
    let mut attrs = String::new();
    if st > 0 {
        let _ = write!(attrs, " st=\"{st}\"");
    }
    if end > 0 {
        let _ = write!(attrs, " end=\"{end}\"");
    }
    format!("<p14:trim{attrs}/>")
}

/// The length in seconds of a movie or sound file: MPEG-4 and QuickTime
/// (the movie header, `moov`/`mvhd`, ISO/IEC 14496-12) and WAV (the
/// `data` chunk over the `fmt ` chunk's bytes per second).
fn media_length(d: &[u8]) -> Option<f64> {
    let u32_be = |b: &[u8], i: usize| -> Option<u64> {
        Some(u64::from(u32::from_be_bytes(
            b.get(i..i + 4)?.try_into().ok()?,
        )))
    };
    let u32_le = |b: &[u8], i: usize| -> Option<u64> {
        Some(u64::from(u32::from_le_bytes(
            b.get(i..i + 4)?.try_into().ok()?,
        )))
    };
    // The boxes of `b`: type and content.
    let boxes = |b: &[u8]| -> Vec<(Vec<u8>, std::ops::Range<usize>)> {
        let mut out = Vec::new();
        let mut i = 0;
        while let Some(size) = u32_be(b, i) {
            let Some(kind) = b.get(i + 4..i + 8) else {
                break;
            };
            let (head, size) = match size {
                1 => match (u32_be(b, i + 8), u32_be(b, i + 12)) {
                    (Some(hi), Some(lo)) => (16, (hi << 32) | lo),
                    _ => break,
                },
                0 => (8, (b.len() - i) as u64),
                s => (8, s),
            };
            let Ok(size) = usize::try_from(size) else {
                break;
            };
            if size < head || i + size > b.len() {
                break;
            }
            out.push((kind.to_vec(), i + head..i + size));
            i += size;
        }
        out
    };
    if d.get(0..4) == Some(b"RIFF") && d.get(8..12) == Some(b"WAVE") {
        let (mut rate, mut data) = (None, None);
        let mut i = 12;
        while let (Some(kind), Some(size)) = (d.get(i..i + 4), u32_le(d, i + 4)) {
            match kind {
                b"fmt " => rate = u32_le(d, i + 16),
                b"data" => data = Some(size),
                _ => {}
            }
            i += 8 + usize::try_from(size).ok()? + (size as usize & 1);
        }
        return match (rate, data) {
            (Some(r), Some(n)) if r > 0 => Some(n as f64 / r as f64),
            _ => None,
        };
    }
    let (_, moov) = boxes(d).into_iter().find(|(k, _)| k == b"moov")?;
    let moov = &d[moov];
    let (_, mvhd) = boxes(moov).into_iter().find(|(k, _)| k == b"mvhd")?;
    let h = &moov[mvhd];
    let (scale, duration) = match h.first()? {
        0 => (u32_be(h, 12)?, u32_be(h, 16)?),
        1 => (u32_be(h, 20)?, (u32_be(h, 24)? << 32) | u32_be(h, 28)?),
        _ => return None,
    };
    (scale > 0).then(|| duration as f64 / scale as f64)
}

/// An OpenType or TrueType font as an Embedded OpenType file (EOT,
/// version 0x00020001, W3C Member Submission of 2008), the font part
/// format of PresentationML's embedded fonts: a header of the font's
/// OS/2, `head` and `name` values, little-endian, then the font file as
/// it is (neither compressed nor XORed; CFF outlines are allowed). `None`
/// for a file it cannot read, or a font whose licence restricts
/// embedding (`fsType` 2).
fn eot(font: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |b: &[u8], i: usize| -> Option<u16> {
        Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?))
    };
    let u32_at = |b: &[u8], i: usize| -> Option<u32> {
        Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
    };
    // The table directory.
    let tables = u16_at(font, 4)?;
    let table = |tag: &[u8; 4]| -> Option<&[u8]> {
        (0..usize::from(tables)).find_map(|k| {
            let r = 12 + 16 * k;
            if font.get(r..r + 4)? != tag {
                return None;
            }
            let off = u32_at(font, r + 8)? as usize;
            let len = u32_at(font, r + 12)? as usize;
            font.get(off..off.checked_add(len)?)
        })
    };
    let os2 = table(b"OS/2")?;
    let head = table(b"head")?;
    let name = table(b"name")?;
    let fs_type = u16_at(os2, 8)?;
    if fs_type & 0x000f == 0x0002 {
        return None;
    }
    // The strings of the name table: Windows' (UTF-16BE, US English
    // first), else Macintosh Roman's ASCII.
    let string = |id: u16| -> Vec<u8> {
        let count = u16_at(name, 2).unwrap_or(0);
        let base = usize::from(u16_at(name, 4).unwrap_or(0));
        let mut best: Option<(u8, Vec<u8>)> = None;
        for k in 0..usize::from(count) {
            let r = 6 + 12 * k;
            let (Some(platform), Some(lang), Some(nid), Some(len), Some(off)) = (
                u16_at(name, r),
                u16_at(name, r + 4),
                u16_at(name, r + 6),
                u16_at(name, r + 8),
                u16_at(name, r + 10),
            ) else {
                break;
            };
            if nid != id {
                continue;
            }
            let start = base + usize::from(off);
            let Some(raw) = name.get(start..start + usize::from(len)) else {
                continue;
            };
            let (rank, utf16le) = match (platform, lang) {
                (3, 0x409) => (
                    0,
                    raw.chunks(2)
                        .flat_map(|c| c.iter().rev())
                        .copied()
                        .collect(),
                ),
                (3, _) => (
                    1,
                    raw.chunks(2)
                        .flat_map(|c| c.iter().rev())
                        .copied()
                        .collect(),
                ),
                (1, _) => (2, raw.iter().flat_map(|b| [*b & 0x7f, 0]).collect()),
                _ => continue,
            };
            if best.as_ref().is_none_or(|b| rank < b.0) {
                best = Some((rank, utf16le));
            }
        }
        best.map(|b| b.1).unwrap_or_default()
    };
    let mut out = Vec::with_capacity(font.len() + 256);
    out.extend_from_slice(&[0; 8]); // EOTSize, FontDataSize: below
    out.extend_from_slice(&0x0002_0001u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // Flags
    out.extend_from_slice(os2.get(32..42)?); // FontPANOSE
    out.push(1); // Charset: DEFAULT_CHARSET
    out.push(u8::from(u16_at(os2, 62)? & 1 == 1)); // Italic
    out.extend_from_slice(&u32::from(u16_at(os2, 4)?).to_le_bytes()); // Weight
    out.extend_from_slice(&fs_type.to_le_bytes());
    out.extend_from_slice(&0x504cu16.to_le_bytes()); // MagicNumber
    for k in 0..4 {
        out.extend_from_slice(&u32_at(os2, 42 + 4 * k)?.to_le_bytes()); // UnicodeRange
    }
    // CodePageRange, from version 1 of the table.
    for k in 0..2 {
        let v = if u16_at(os2, 0)? >= 1 {
            u32_at(os2, 78 + 4 * k).unwrap_or(0)
        } else {
            0
        };
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&u32_at(head, 8)?.to_le_bytes()); // CheckSumAdjustment
    out.extend_from_slice(&[0; 16]); // Reserved1 to 4
    for id in [1, 2, 5, 4] {
        // Padding, size, the family, style, version and full names.
        let s = string(id);
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&u16::try_from(s.len()).ok()?.to_le_bytes());
        out.extend_from_slice(&s);
    }
    out.extend_from_slice(&[0, 0, 0, 0]); // Padding5, RootStringSize
    let size = u32::try_from(out.len() + font.len()).ok()?;
    out[0..4].copy_from_slice(&size.to_le_bytes());
    out[4..8].copy_from_slice(&u32::try_from(font.len()).ok()?.to_le_bytes());
    out.extend_from_slice(font);
    Some(out)
}

/// The poster of a movie or sound: a dark grey pixel, stretched.
fn poster() -> Vec<u8> {
    tiny_skia::Pixmap::new(1, 1)
        .and_then(|mut p| {
            p.fill(tiny_skia::Color::from_rgba8(64, 64, 64, 255));
            p.encode_png().ok()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(xml: &str) {
        let wrapped = format!("<r {NS}>{xml}</r>");
        roxmltree::Document::parse(&wrapped).unwrap_or_else(|e| panic!("{e}: {xml}"));
    }

    #[test]
    fn automatic_numbers() {
        let scheme = |t: &str| autonum(&numbering(t).unwrap());
        assert_eq!(scheme("1."), "arabicPeriod");
        assert_eq!(scheme("2)"), "arabicParenR");
        assert_eq!(scheme("(iv)"), "romanLcParenBoth");
        assert_eq!(scheme("a)"), "alphaLcParenR");
        assert_eq!(scheme("B."), "alphaUcPeriod");
        assert_eq!(scheme("[3]"), "arabicParenBoth");
        assert_eq!(scheme("7"), "arabicPlain");
        assert_eq!(numbering("(iv)").unwrap().start, 4);
        assert!(numbering("\u{2022}").is_none());
    }

    #[test]
    fn transitions() {
        let t = |s, h, i, d| Transition {
            style: s,
            horizontal: h,
            inward: i,
            direction: d,
            duration: 2.0,
        };
        assert_eq!(
            transition(Some(&t(TransitionStyle::Split, true, true, 0)), Some(3.0)),
            "<p:transition spd=\"slow\" advTm=\"3000\"><p:split orient=\"horz\" dir=\"in\"/></p:transition>"
        );
        assert!(
            transition(Some(&t(TransitionStyle::Push, false, false, 90)), None)
                .contains("<p:push dir=\"u\"/>")
        );
        assert_eq!(
            transition(None, Some(1.5)),
            "<p:transition advTm=\"1500\"/>"
        );
        assert_eq!(transition(None, None), "");
    }

    #[test]
    fn timing_by_shape_and_paragraph() {
        let mut builds = Builds::default();
        builds.text.insert(3, (true, 2));
        let clicks = vec![
            vec![
                Effect {
                    spid: 2,
                    para: None,
                    enter: true,
                },
                Effect {
                    spid: 3,
                    para: Some(1),
                    enter: true,
                },
            ],
            vec![],
            vec![Effect {
                spid: 3,
                para: Some(1),
                enter: false,
            }],
        ];
        let media = [MediaNode {
            spid: 4,
            audio: false,
            looped: true,
            muted: false,
            autostart: false,
        }];
        let xml = timing(&clicks, &builds, &media);
        parse(&xml);
        // Two click groups (the empty click is left out), one effect with
        // the first.
        assert_eq!(
            xml.matches("delay=\"indefinite\"/></p:stCondLst><p:childTnLst>")
                .count(),
            2
        );
        assert_eq!(xml.matches("nodeType=\"clickEffect\"").count(), 2);
        assert_eq!(xml.matches("nodeType=\"withEffect\"").count(), 1);
        assert!(xml.contains("<p:txEl><p:pRg st=\"1\" end=\"1\"/></p:txEl>"));
        assert!(xml.contains("presetClass=\"exit\""));
        assert!(xml.contains("<p:bldP spid=\"3\" grpId=\"0\" build=\"p\" bldLvl=\"2\"/><p:bldP spid=\"3\" grpId=\"1\" build=\"p\" bldLvl=\"2\"/>"));
        // Shape 2 is not text: no build.
        assert!(!xml.contains("<p:bldP spid=\"2\""));
        assert!(xml.contains("repeatCount=\"indefinite\""));
        // The ids of the time nodes are unique.
        let wrapped = format!("<r {NS}>{xml}</r>");
        let doc = roxmltree::Document::parse(&wrapped).unwrap();
        let p = "http://schemas.openxmlformats.org/presentationml/2006/main";
        let mut ids: Vec<&str> = doc
            .descendants()
            .filter(|n| n.has_tag_name((p, "cTn")))
            .filter_map(|n| n.attribute("id"))
            .collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }

    #[test]
    fn media_that_plays_with_the_slide() {
        let media = [MediaNode {
            spid: 3,
            audio: true,
            looped: false,
            muted: false,
            autostart: true,
        }];
        let xml = timing(&[], &Builds::default(), &media);
        parse(&xml);
        // The main sequence's first group begins with it, not on a click.
        assert!(xml.contains("nodeType=\"mainSeq\""), "{xml}");
        assert!(xml.contains("<p:cond evt=\"onBegin\" delay=\"0\"><p:tn val=\"2\"/></p:cond>"));
        assert!(xml.contains("presetClass=\"mediacall\""));
        assert!(xml.contains("<p:cmd type=\"call\" cmd=\"playFrom(0.0)\">"));
        assert!(xml.contains("<p:spTgt spid=\"3\"/>"));
        assert!(!xml.contains("clickEffect"));
    }

    #[test]
    fn media_trimmed() {
        assert_eq!(trim(None, None, Some(3.0)), "");
        assert_eq!(trim(Some(1.0), None, Some(3.0)), "<p14:trim st=\"1000\"/>");
        assert_eq!(
            trim(Some(1.0), Some(2.5), Some(3.0)),
            "<p14:trim st=\"1000\" end=\"500\"/>"
        );
        // Without the length, the end cannot be trimmed.
        assert_eq!(trim(None, Some(2.0), None), "");
        // Nothing would be left.
        assert_eq!(trim(Some(4.0), None, Some(3.0)), "");
    }

    #[test]
    fn media_lengths() {
        // An MPEG-4 file: `ftyp`, then `moov` with a version 0 `mvhd` of
        // 3000 units at 1000 a second.
        let mut mp4 = Vec::new();
        mp4.extend_from_slice(&16u32.to_be_bytes());
        mp4.extend_from_slice(b"ftypisom\0\0\0\0");
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&3000u32.to_be_bytes());
        mp4.extend_from_slice(&(8 + 8 + 100u32).to_be_bytes());
        mp4.extend_from_slice(b"moov");
        mp4.extend_from_slice(&(8 + 100u32).to_be_bytes());
        mp4.extend_from_slice(b"mvhd");
        mp4.extend_from_slice(&mvhd);
        assert_eq!(media_length(&mp4), Some(3.0));
        // A WAV file of 8000 bytes at 16000 bytes a second.
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        wav.extend_from_slice(&16u32.to_le_bytes());
        let mut fmt = vec![0u8; 16];
        fmt[8..12].copy_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&fmt);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&[0; 8000]);
        assert_eq!(media_length(&wav), Some(0.5));
        assert_eq!(media_length(b"not a movie"), None);
    }

    #[test]
    fn fixed_parts_parse() {
        let deck = Deck {
            width: 364.0,
            height: 273.0,
            slides: Vec::new(),
        };
        let find = |_: &str| None;
        let read = |_: &str| None;
        let mut styles = Styles::new(crate::styles::Fonts::new(&find), &read);
        for xml in [
            master(&deck, "", "", &mut styles),
            layout("blank", "Blank"),
            layout("obj", "Title and Content"),
            layout("titleOnly", "Title Only"),
            layout("title", "Title Slide"),
            theme("t", "Latin Modern Sans", "0000FF"),
            notes_master_xml(&deck),
            notes_slide(&["One\n\nTwo & three".to_owned()]),
        ] {
            roxmltree::Document::parse(&xml).unwrap_or_else(|e| panic!("{e}: {xml}"));
        }
    }

    #[test]
    fn svg_fallback() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10pt" height="5pt" viewBox="0 0 10 5"><rect width="10" height="5"/></svg>"#;
        let png = svg_png(svg, 10.0).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert_eq!(&poster()[1..4], b"PNG");
    }

    /// A font file of three tables: OS/2 (version 1, weight 700, italic,
    /// `fsType` `fs_type`), head and name (family `Fam`, Windows).
    fn sfnt(fs_type: u16) -> Vec<u8> {
        let mut os2 = vec![0u8; 86];
        os2[0..2].copy_from_slice(&1u16.to_be_bytes());
        os2[4..6].copy_from_slice(&700u16.to_be_bytes());
        os2[8..10].copy_from_slice(&fs_type.to_be_bytes());
        os2[32..42].copy_from_slice(&[2, 11, 6, 3, 3, 5, 4, 2, 2, 4]);
        os2[42..46].copy_from_slice(&0x8000_0001u32.to_be_bytes());
        os2[62..64].copy_from_slice(&1u16.to_be_bytes());
        os2[78..82].copy_from_slice(&1u32.to_be_bytes());
        let mut head = vec![0u8; 54];
        head[8..12].copy_from_slice(&0x1234_5678u32.to_be_bytes());
        let fam: Vec<u8> = "Fam".encode_utf16().flat_map(u16::to_be_bytes).collect();
        let mut name = Vec::new();
        for v in [0u16, 1, 18, 3, 1, 0x409, 1, fam.len() as u16, 0] {
            name.extend_from_slice(&v.to_be_bytes());
        }
        name.extend_from_slice(&fam);
        let tables: [(&[u8; 4], Vec<u8>); 3] = [(b"OS/2", os2), (b"head", head), (b"name", name)];
        let mut font = b"OTTO\0\x03\0\0\0\0\0\0".to_vec();
        let mut offset = 12 + 16 * tables.len();
        let mut data = Vec::new();
        for (tag, t) in &tables {
            font.extend_from_slice(*tag);
            font.extend_from_slice(&[0; 4]);
            font.extend_from_slice(&(offset as u32).to_be_bytes());
            font.extend_from_slice(&(t.len() as u32).to_be_bytes());
            offset += t.len();
            data.extend_from_slice(t);
        }
        font.extend_from_slice(&data);
        font
    }

    #[test]
    fn embedded_opentype() {
        let font = sfnt(8);
        let e = eot(&font).unwrap();
        let le32 = |i: usize| u32::from_le_bytes(e[i..i + 4].try_into().unwrap());
        let le16 = |i: usize| u16::from_le_bytes(e[i..i + 2].try_into().unwrap());
        assert_eq!(le32(0) as usize, e.len());
        assert_eq!(le32(4) as usize, font.len());
        assert_eq!(le32(8), 0x0002_0001);
        assert_eq!(le32(12), 0);
        assert_eq!(&e[16..26], &[2, 11, 6, 3, 3, 5, 4, 2, 2, 4]);
        assert_eq!((e[26], e[27]), (1, 1));
        assert_eq!(le32(28), 700);
        assert_eq!(le16(32), 8);
        assert_eq!(le16(34), 0x504c);
        assert_eq!(le32(36), 0x8000_0001);
        assert_eq!(le32(52), 1);
        assert_eq!(le32(60), 0x1234_5678);
        // The family's name in UTF-16LE, after its padding and size.
        assert_eq!(le16(80), 0);
        assert_eq!(le16(82), 6);
        assert_eq!(&e[84..90], b"F\0a\0m\0");
        // The font as it is, at the end.
        assert!(e.ends_with(&font));
        // A font whose licence restricts embedding is not embedded.
        assert!(eot(&sfnt(2)).is_none());
        assert!(eot(b"not a font").is_none());
    }
}
