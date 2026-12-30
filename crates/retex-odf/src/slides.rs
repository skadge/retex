//! The slides of a presentation, independent of the file format: what
//! the ODP writer (`odp.rs`) and the PPTX writer (`pptx.rs`) write.
//!
//! Each PDF page is a state of a slide; the pages of a beamer frame (its
//! overlays) are the states of one slide, and what differs between them
//! appears or disappears on a click. The analysis has three steps:
//!
//! * the elements of each page ([`page_elements`]): its paragraphs, and
//!   the shapes of what else it shows (pictures cut out of the page's SVG,
//!   images, tables, media, lines of text outside paragraphs, and one
//!   picture of whatever else is drawn, under the rest);
//! * the union of a frame's pages ([`compose`]): elements that look the
//!   same (equal keys, built from their data) are one element, shown in
//!   the states of the pages that have it;
//! * the paragraphs grouped into text frames, one per vertical list TeX
//!   set them in, laid out with TeX's baselines.
//!
//! The model keeps TeX's geometry in points, from the page's top left
//! corner, and the text as runs in the document's fonts; the writers
//! choose units, style names, ids and file names.

use std::collections::{HashMap, HashSet};

use retex_pdf_reader::PdfFile;
use retex_svg::{Annotation, Page};

use crate::Options;
use crate::collect::{Collector, Node, PageData, Picture, Probe, Run, glyph_forms};
use crate::para::{
    Block, Grid, GridSlot, Line, ListLevel, Lists, Para, Part, Rule, Rules, Styles, alt,
    background, blocks, lines, link_pieces, list_levels, media_type, rules, stops,
};
use crate::picture::{cut_group, draws, prune, region_picture, strip_marks};
use crate::styles::{Fonts, hex, pt};

/// A presentation.
pub struct Deck<'a> {
    /// The size of the slides, in points (the first page's).
    pub width: f64,
    pub height: f64,
    pub slides: Vec<Slide<'a>>,
}

/// A slide: the pages of a beamer frame, shown one after the other.
pub struct Slide<'a> {
    /// The number of states (PDF pages) the slide goes through, one more
    /// than its clicks.
    pub states: usize,
    /// The shapes, in the order drawn (under the text frames), and the
    /// states each is shown in.
    pub shapes: Vec<(Shape<'a>, Vec<bool>)>,
    /// The text frames, over the shapes.
    pub frames: Vec<TextFrame<'a>>,
    /// The SVG pictures that the shapes and the list bullets use: their
    /// names (unique in the document) and data, in the order first shown.
    pub pictures: Vec<(String, Vec<u8>)>,
    /// beamer's notes (`\note`), each once.
    pub notes: Vec<String>,
    /// The transition to the slide (its first page's `/Trans`).
    pub transition: Option<Transition>,
    /// How long the slide is shown before it advances by itself, in
    /// seconds (its last page's `/Dur`).
    pub advance: Option<f64>,
}

/// What a slide shows besides its text frames.
pub enum Shape<'a> {
    /// What the page draws besides the other shapes and the text (rules,
    /// backgrounds, the theme's head and foot lines), as one SVG picture
    /// of the page's size, at the page's origin.
    Background {
        name: String,
        width: f64,
        height: f64,
    },
    /// A marked sequence drawn as an SVG picture (a formula, a TikZ
    /// picture, an included PDF page): its box (left, top, right,
    /// bottom) and its text, the picture's alternative.
    Picture {
        name: String,
        rect: [f64; 4],
        alt: String,
    },
    /// A PNG or JPEG image, with its place and size.
    Image(&'a Picture),
    /// A tabular whose text can be text.
    Table(Table<'a>),
    /// A movie or sound.
    Media(Media<'a>),
    /// A line of text outside paragraphs, in a frame of its own.
    Line(TextLine<'a>),
}

/// The target of a link.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Uri(String),
    /// A slide, from 1.
    Slide(usize),
}

/// A run of text in a line: its style is the run's (font, size, colour,
/// small capitals), raised by `raise` points above the line's baseline.
pub struct Span<'a> {
    pub run: &'a Run,
    pub raise: f64,
    /// Whether a tab comes before the text: a skip wider than a space, or
    /// a picture before it. Its stop is at the run's start (`run.x0`).
    pub tab: bool,
    /// The space added between characters: less than 0 in lines whose
    /// spaces TeX shrank, which the reader sets as wide as the font's;
    /// in a monospaced font, what a listing's columns are wider.
    pub tracking: f64,
    /// The text (with the space before it, if one), in pieces in and out
    /// of links. Empty when the run is only a space after a tab.
    pub pieces: Vec<(String, Option<Link>)>,
}

/// A line of text: its spans, and its ascent and descent (the largest
/// of its fonts' at their sizes).
pub struct SpanLine<'a> {
    pub spans: Vec<Span<'a>>,
    pub ascent: f64,
    pub descent: f64,
}

/// The alignment of a paragraph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Start,
    Center,
    End,
    Justify,
}

/// A text frame: paragraphs set in one vertical list, one under the
/// other, in the box TeX set them in.
pub struct TextFrame<'a> {
    /// The presentation class of placeholders: `title`, `subtitle`, or
    /// `outline` for a titled slide's body.
    pub class: Option<&'static str>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Whether the text is set flush left or justified (the frame may
    /// grow wider rather than break a line that is wider in the reader
    /// than in TeX).
    pub grow: bool,
    /// The lists of the paragraphs ([`Paragraph::list`]): the levels of
    /// each, `None` for paragraphs outside lists.
    pub lists: Vec<Option<Vec<ListLevel<'a>>>>,
    pub paras: Vec<Paragraph<'a>>,
}

impl TextFrame<'_> {
    /// What a frame that keeps its width is made wider by, for the lines
    /// that are wider in the reader than in TeX: 0 for centred text (and
    /// text set flush right), which is placed by the frame's width.
    /// Justified paragraphs have it as their right margin.
    pub fn room(&self) -> f64 {
        if self.grow {
            2.0 + 0.03 * self.width
        } else {
            0.0
        }
    }

    /// Whether the paragraphs are shown in the same states (the frame
    /// appears and disappears as a whole).
    pub fn uniform(&self) -> bool {
        self.paras
            .iter()
            .all(|p| p.visible == self.paras[0].visible)
    }
}

/// A paragraph of a text frame.
pub struct Paragraph<'a> {
    /// Its lines, broken where TeX broke them.
    pub lines: Vec<SpanLine<'a>>,
    pub align: Align,
    /// The space above the paragraph's first line, after the previous
    /// paragraph's last.
    pub space_before: f64,
    /// The left margin, from the frame's left edge, and the first line's
    /// indent (0 in lists).
    pub margin: f64,
    pub indent: f64,
    /// The right margin of a justified paragraph (0 for others), from the
    /// frame's right edge.
    pub margin_right: f64,
    /// The height of each line (TeX's baselines apart).
    pub line_height: f64,
    /// The left edge tab stops are measured from.
    pub tab_origin: f64,
    /// The lists the paragraph is in, the outermost first (indexes into
    /// [`TextFrame::lists`]), and whether it starts an item.
    pub lists: Vec<usize>,
    pub labelled: bool,
    /// The item's label, as TeX set it (empty for a picture, or where the
    /// paragraph does not start an item).
    pub label: Vec<&'a Run>,
    /// The states the paragraph is shown in.
    pub visible: Vec<bool>,
}

/// A table: its columns' widths, its rows.
pub struct Table<'a> {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub columns: Vec<f64>,
    pub rows: Vec<TableRow<'a>>,
}

pub struct TableRow<'a> {
    pub height: f64,
    /// A slot per column.
    pub cells: Vec<Slot<'a>>,
}

/// A column of a table's row.
pub enum Slot<'a> {
    /// No cell.
    Empty,
    /// Covered by a cell that spans columns or rows.
    Covered,
    Cell(TableCell<'a>),
}

pub struct TableCell<'a> {
    /// The columns and rows the cell spans.
    pub columns: usize,
    pub rows: usize,
    /// Whether the content is centred vertically (\multirow's), not at
    /// the bottom.
    pub middle: bool,
    /// TeX's rules around the cell.
    pub rules: Rules,
    /// Its background (colortbl's), `#rrggbb`.
    pub background: Option<String>,
    /// Its lines, each a paragraph.
    pub lines: Vec<CellLine<'a>>,
}

/// A line of a table's cell, and its place in the cell.
pub struct CellLine<'a> {
    pub spans: SpanLine<'a>,
    /// Start, centre or end.
    pub align: Align,
    pub margin_left: f64,
    pub margin_right: f64,
    /// The height of the line, where the row would otherwise be higher
    /// than TeX's (the lines of a font are often higher than a row).
    pub height: Option<f64>,
}

/// A movie or sound, played in place.
pub struct Media<'a> {
    /// Its box: left, top, right, bottom.
    pub rect: [f64; 4],
    /// The file's name (without a launched file's player options), and
    /// its data if the PDF embeds it.
    pub file: &'a str,
    pub embedded: Option<&'a [u8]>,
    pub looped: bool,
    pub muted: bool,
    /// Where it starts and stops playing, in seconds from the file's
    /// start (pdfpc's `start=` and `stop=`, a movie's `/Start` and
    /// `/Duration`); whether it plays when the slide is shown (pdfpc's
    /// `autostart`, media9's `autoPlay=true`).
    pub start: Option<f64>,
    pub stop: Option<f64>,
    pub autostart: bool,
}

/// A line of text outside paragraphs, in a frame of its own (its tab
/// stops from its left edge).
pub struct TextLine<'a> {
    pub class: Option<&'static str>,
    pub spans: SpanLine<'a>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A transition, as PDF describes it (ISO 32000, 12.4.4.1).
pub struct Transition {
    pub style: TransitionStyle,
    /// `/Dm /H`: horizontal (else vertical), for `Split` and `Blinds`.
    pub horizontal: bool,
    /// `/M /I`: inward (else outward), for `Split` and `Box`.
    pub inward: bool,
    /// `/Di`: the direction in degrees (0 left to right, 90 bottom to
    /// top, 180 right to left, 270 top to bottom).
    pub direction: i64,
    /// `/D`: the duration in seconds.
    pub duration: f64,
}

/// The transition styles of PDF besides `R` (replace, none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransitionStyle {
    Split,
    Blinds,
    Box,
    Wipe,
    Dissolve,
    Glitter,
    Fly,
    Cover,
    Uncover,
    Push,
    Fade,
}

impl Transition {
    /// The transition of a page's `/Trans` dictionary, if not `R`.
    pub fn of(trans: &[(String, String)]) -> Option<Transition> {
        let get = |k: &str| trans.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let style = match get("S").unwrap_or("R") {
            "Split" => TransitionStyle::Split,
            "Blinds" => TransitionStyle::Blinds,
            "Box" => TransitionStyle::Box,
            "Wipe" => TransitionStyle::Wipe,
            "Dissolve" => TransitionStyle::Dissolve,
            "Glitter" => TransitionStyle::Glitter,
            "Fly" => TransitionStyle::Fly,
            "Cover" => TransitionStyle::Cover,
            "Uncover" => TransitionStyle::Uncover,
            "Push" => TransitionStyle::Push,
            "Fade" => TransitionStyle::Fade,
            _ => return None,
        };
        Some(Transition {
            style,
            horizontal: get("Dm") == Some("H"),
            inward: get("M") == Some("I"),
            direction: get("Di").and_then(|d| d.parse::<f64>().ok()).unwrap_or(0.0) as i64,
            duration: get("D").and_then(|d| d.parse::<f64>().ok()).unwrap_or(1.0),
        })
    }
}

/// What a click shows or hides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// A shape, by index.
    Shape(usize),
    /// A text frame as a whole.
    Frame(usize),
    /// A paragraph of a frame (when the frame's paragraphs are not shown
    /// in the same states).
    Para(usize, usize),
}

impl Paragraph<'_> {
    /// The paragraph's level in lists (0: outside lists).
    pub fn level(&self) -> usize {
        self.lists.len()
    }
}

impl Table<'_> {
    /// The size of the text of empty cells, whose lines are otherwise as
    /// high as the reader's default text: that of the table's, or less for
    /// a line to fit in its lowest row.
    pub fn text_size(&self) -> f64 {
        let rows = self.rows.iter().map(|r| r.height / 1.4);
        let cells = self.rows.iter().flat_map(|r| &r.cells);
        let spans = cells.filter_map(|s| match s {
            Slot::Cell(c) => Some(&c.lines),
            _ => None,
        });
        spans
            .flatten()
            .flat_map(|l| &l.spans.spans)
            .map(|s| s.run.size)
            .chain(rows)
            .fold(10.0, f64::min)
            .max(1.0)
    }
}

impl Slide<'_> {
    /// For each click, what appears (`true`) and disappears: the shapes
    /// first, then the text frames, or their paragraphs.
    pub fn clicks(&self) -> Vec<Vec<(Target, bool)>> {
        let mut clicks = vec![Vec::new(); self.states.saturating_sub(1)];
        let mut animate = |t: Target, vis: &[bool]| {
            for c in 1..vis.len() {
                if vis[c] != vis[c - 1] {
                    clicks[c - 1].push((t, vis[c]));
                }
            }
        };
        for (i, (_, vis)) in self.shapes.iter().enumerate() {
            animate(Target::Shape(i), vis);
        }
        for (f, frame) in self.frames.iter().enumerate() {
            if frame.uniform() {
                animate(Target::Frame(f), &frame.paras[0].visible);
            } else {
                for (k, p) in frame.paras.iter().enumerate() {
                    if p.visible.iter().any(|v| !v) {
                        animate(Target::Para(f, k), &p.visible);
                    }
                }
            }
        }
        clicks
    }
}

/// The slides of every page of `pdf`, written by `write` (with the
/// fonts, and the files the document refers to, in `Styles`): what it
/// writes, and the warnings of the conversion.
pub fn convert<R>(
    pdf: &PdfFile,
    opts: &Options,
    write: impl FnOnce(&Deck, &mut Styles) -> R,
) -> (R, Vec<String>) {
    // Two passes: which formulas are pictures, then the pages.
    let mut probe = Probe::new(crate::styles::Fonts::new(opts.find_font));
    let _ = retex_svg::convert_pages(pdf, &mut probe);
    let mut c = Collector::new(probe.pictures, false);
    let (pages, warnings) = retex_svg::convert_pages(pdf, &mut c);
    c.finish_page();
    for page in &mut c.pages {
        glyph_forms(&mut page.root, &mut probe.fonts);
    }
    while c.pages.len() < pages.len() {
        c.pages.push(PageData::default());
    }
    let mut styles = Styles::new(probe.fonts, opts.read_file);
    let deck = build(&pages, &c.pages, &mut styles.fonts, opts.slide_per_page);
    (write(&deck, &mut styles), warnings)
}

/// The slides of the pages of a PDF file: `pages` as `retex-svg` drew
/// them, `data` their marks (as many); a slide per page with
/// `per_page`.
pub fn build<'a>(
    pages: &[Page],
    data: &'a [PageData],
    fonts: &mut Fonts,
    per_page: bool,
) -> Deck<'a> {
    // The slides: the pages of a beamer frame make one, unless each page
    // is a slide.
    let frame_of = |k: usize| data.get(k).and_then(|d| d.frame);
    let continues = |k: usize| {
        !per_page && k > 0 && matches!((frame_of(k - 1), frame_of(k)), (Some(a), Some(b)) if a == b)
    };
    let mut slide_of_page: Vec<usize> = Vec::new();
    for k in 0..pages.len() {
        let last = slide_of_page.last().copied().unwrap_or(0);
        slide_of_page.push(if continues(k) { last } else { last + 1 });
    }
    let mut slides = Vec::new();
    let mut k = 0;
    while k < pages.len() {
        let mut end = k + 1;
        while end < pages.len() && continues(end) {
            end += 1;
        }
        let mut elems = Vec::new();
        // The links of the slide's last page, for its text frames.
        let mut links = Vec::new();
        for (j, page) in pages.iter().enumerate().take(end).skip(k) {
            let Some(d) = data.get(j) else {
                continue;
            };
            if std::env::var_os("RETEX_ODF_DEBUG").is_some() {
                let mut s = String::new();
                d.root.dump(0, &mut s);
                eprintln!("--- page {} {:?}\n{s}", j + 1, d.frame);
                for a in &d.annotations {
                    eprintln!("annotation {a:?}");
                }
            }
            let (e, l) = page_elements(j + 1, d, page, fonts, &slide_of_page);
            elems.push(e);
            links = l;
        }
        let mut slide = compose(elems, &links, fonts);
        mark_body(&mut slide);
        for d in data.iter().take(end).skip(k) {
            for n in &d.notes {
                if !slide.notes.contains(n) {
                    slide.notes.push(n.clone());
                }
            }
        }
        slide.transition = Transition::of(&pages[k].transition);
        slide.advance = pages[end - 1].duration;
        slides.push(slide);
        k = end;
    }
    let (width, height) = pages
        .first()
        .map_or((364.19, 273.14), |p| (p.width, p.height));
    Deck {
        width,
        height,
        slides,
    }
}

/// The body of a slide with a title: its text frame (outside the title
/// and subtitle) of the most characters, the `outline` placeholder
/// (PowerPoint's `body`), whose text styles are the master's.
fn mark_body(slide: &mut Slide) {
    let titled = slide.frames.iter().any(|f| f.class == Some("title"))
        || slide
            .shapes
            .iter()
            .any(|(s, _)| matches!(s, Shape::Line(l) if l.class == Some("title")));
    if !titled {
        return;
    }
    let chars = |f: &TextFrame| -> usize {
        f.paras
            .iter()
            .flat_map(|p| &p.lines)
            .flat_map(|l| &l.spans)
            .flat_map(|s| &s.pieces)
            .map(|(t, _)| t.trim().chars().count())
            .sum()
    };
    if let Some(body) = slide
        .frames
        .iter_mut()
        .filter(|f| f.class.is_none())
        .max_by_key(|f| chars(f))
        .filter(|f| chars(f) > 0)
    {
        body.class = Some("outline");
    }
}

/// What a page shows, before the pages of a frame are merged: a shape or
/// a paragraph, its key (equal for what looks the same), and the
/// pictures it uses.
enum Elem<'a> {
    Shape {
        key: Vec<u8>,
        shape: Shape<'a>,
        files: Vec<(String, Vec<u8>)>,
    },
    Para {
        key: Vec<u8>,
        para: Box<Para<'a>>,
        files: Vec<(String, Vec<u8>)>,
    },
}

impl Elem<'_> {
    fn key(&self) -> &[u8] {
        match self {
            Elem::Shape { key, .. } | Elem::Para { key, .. } => key,
        }
    }
}

/// The link of an annotation, if one: a URI or a slide.
fn link(a: &Annotation, slide_of_page: &[usize]) -> Option<Link> {
    if let Some(u) = &a.uri {
        return Some(Link::Uri(u.clone()));
    }
    let p = a.page?;
    let slide = slide_of_page.get(p.checked_sub(1)?)?;
    Some(Link::Slide(*slide))
}

/// The elements of page `num` (from 1), in the order shown, and the
/// page's links.
fn page_elements<'a>(
    num: usize,
    data: &'a PageData,
    page: &Page,
    fonts: &mut Fonts,
    slide_of_page: &[usize],
) -> (Vec<Elem<'a>>, Vec<([f64; 4], Link)>) {
    let mut bs = Vec::new();
    blocks(&data.root, None, &mut bs);
    let bs = loose_math(bs);
    let mut svg = page.svg.clone();
    let mut out = Vec::new();
    let links: Vec<([f64; 4], Link)> = data
        .annotations
        .iter()
        .filter_map(|a| Some((a.rect, link(a, slide_of_page)?)))
        .collect();
    let mut paras: Vec<Option<Para>> = bs
        .iter()
        .map(|b| match b {
            Block::Para { node, parts, class } => {
                let mut p = Para::new(node, parts, *class, &page.regions)?;
                join_lines(&mut p.lines);
                Some(p)
            }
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
            && let Some((_, data, b)) = region_picture(&mut svg, page, num, id)
        {
            let name = format!("s{num}-{id}");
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
                    && let Some(t) = table(n, page, fonts, &links)
                {
                    let _ = cut_group(&mut svg, n.id);
                    let shape = Shape::Table(t);
                    out.push(Elem::Shape {
                        key: key_of(&shape, fonts),
                        shape,
                        files: Vec::new(),
                    });
                    continue;
                }
                let Some((_, data, rect)) = region_picture(&mut svg, page, num, n.id) else {
                    continue;
                };
                let name = format!("s{num}-{}", n.id);
                out.push(Elem::Shape {
                    // What the picture draws.
                    key: data.clone(),
                    shape: Shape::Picture {
                        name: name.clone(),
                        rect,
                        alt: alt(n),
                    },
                    files: vec![(name, data)],
                });
            }
            Block::Image(i) => {
                let shape = Shape::Image(i);
                out.push(Elem::Shape {
                    key: key_of(&shape, fonts),
                    shape,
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
                    key: para_key(&p).into_bytes(),
                    para: Box::new(p),
                    files,
                });
            }
            Block::Nested(_) => {}
            Block::Loose { runs, class } => {
                let parts: Vec<Part> = runs.iter().map(|r| Part::Run(r)).collect();
                for line in lines(&parts) {
                    let spans = span_line(&line, fonts, &links);
                    let width = (line.x1() - line.x0()) * 1.02 + 1.0;
                    let shape = Shape::Line(TextLine {
                        class: *class,
                        x: line.x0(),
                        y: line.y() - spans.ascent,
                        width,
                        height: spans.ascent + spans.descent,
                        spans,
                    });
                    out.push(Elem::Shape {
                        key: key_of(&shape, fonts),
                        shape,
                        files: Vec::new(),
                    });
                }
            }
        }
    }
    // Movies and sounds, over the rest.
    for a in &data.annotations {
        if let Some(m) = media(a) {
            let shape = Shape::Media(m);
            out.push(Elem::Shape {
                key: key_of(&shape, fonts),
                shape,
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
        let name = format!("s{num}");
        out.insert(
            0,
            Elem::Shape {
                key: svg.clone().into_bytes(),
                shape: Shape::Background {
                    name: name.clone(),
                    width: page.width,
                    height: page.height,
                },
                files: vec![(name, svg.into_bytes())],
            },
        );
    }
    (out, links)
}

/// `bs` with the formulas outside paragraphs whose text is all text (the
/// cells of `align`'s lines, each a formula of its own) as text outside
/// paragraphs, with the text around them (the equations' numbers): they
/// were pictures, of nothing, as their glyphs are not drawn.
fn loose_math(bs: Vec<Block>) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::with_capacity(bs.len());
    for b in bs {
        let runs = match &b {
            Block::Region(n) if n.role == "math" => {
                let runs = n.runs();
                (!runs.is_empty() && runs.iter().all(|r| r.taken)).then_some(runs)
            }
            Block::Loose { runs, class: None } => Some(runs.clone()),
            _ => None,
        };
        match (runs, out.last_mut()) {
            (
                Some(runs),
                Some(Block::Loose {
                    runs: prev,
                    class: None,
                }),
            ) => prev.extend(runs),
            (Some(runs), _) => out.push(Block::Loose { runs, class: None }),
            (None, _) => out.push(b),
        }
    }
    out
}

/// Joins the parts of a paragraph's line that are far apart (a listing's
/// code and the comment after it): text on the same baseline, to the
/// right, is on the same line, after a tab.
fn join_lines(lines: &mut Vec<Line>) {
    let mut k = 1;
    while k < lines.len() {
        let (a, b) = (&lines[k - 1], &lines[k]);
        if (a.y() - b.y()).abs() < 0.1 && b.x0() > a.x1() {
            let mut runs = std::mem::take(&mut lines[k].runs);
            runs[0].1 = true;
            lines[k - 1].runs.extend(runs);
            lines.remove(k);
        } else {
            k += 1;
        }
    }
}

/// The spans of a line, with the links of `links` (boxes and targets).
pub fn span_line<'a>(
    line: &Line<'a>,
    fonts: &mut Fonts,
    links: &[([f64; 4], Link)],
) -> SpanLine<'a> {
    let y = line.y();
    let mut spans: Vec<Span> = Vec::new();
    let (mut ascent, mut descent) = (0.0f64, 0.0f64);
    let mut prev: Option<&Run> = None;
    for &(r, tab) in &line.runs {
        let face = fonts.get(&r.font);
        ascent = ascent.max(face.ascent * r.size);
        descent = descent.max(face.descent * r.size);
        let space = face.space.map(|w| w * r.size);
        let mut text = r.text.clone();
        let gap = prev.map_or(0.0, |p| (r.x0 - p.x1) / r.size.max(p.size));
        // A space between words; a wider skip is a tab to the run.
        let tab = tab || gap > 0.6;
        // (In typewriter type, listings move the characters in their
        // columns: a space is at least half a character wide.)
        let fixed = |font: &str, fonts: &mut Fonts| {
            let face = fonts.get(font);
            let fixed = retex_flow::fixed_pitch(&face.family);
            face.space.filter(|_| fixed)
        };
        let least = match (prev, fixed(&r.font, fonts)) {
            (Some(p), Some(w)) if fixed(&p.font, fonts).is_some() => (w / 2.0).max(0.15),
            _ => 0.15,
        };
        if let Some(p) = prev
            && !tab
            && gap > least
            && !p.text.ends_with(' ')
            && !text.starts_with(' ')
        {
            // In the font whose space is nearest to TeX's: not in that of a
            // word in typewriter type after it.
            let gap = r.x0 - p.x1;
            let before = fonts.get(&p.font).space.map(|w| w * p.size);
            let nearer = before
                .zip(space)
                .is_some_and(|(b, s)| (b - gap).abs() + 0.01 < (s - gap).abs());
            match spans.last_mut().filter(|_| nearer) {
                Some(s) => match s.pieces.last_mut() {
                    Some((t, None)) => t.push(' '),
                    _ => s.pieces.push((" ".to_owned(), None)),
                },
                None => text.insert(0, ' '),
            }
        }
        if tab {
            text = text.trim_start().to_owned();
        }
        let prefix = text.chars().count() as isize - r.text.chars().count() as isize;
        let pieces = link_pieces(r, &text, prefix, links)
            .into_iter()
            .map(|(t, l)| (t, l.cloned()))
            .collect();
        spans.push(Span {
            run: r,
            raise: y - r.y,
            tab,
            tracking: 0.0,
            pieces,
        });
        prev = Some(r);
    }
    squeeze(&mut spans, None, fonts);
    SpanLine {
        spans,
        ascent,
        descent,
    }
}

/// The least change of the space between characters that readers keep: a
/// hundredth of a millimetre, in points.
const TRACKING: f64 = 72.0 / 2540.0;

/// Moves the characters of a line closer where its spaces are narrower
/// than their fonts' (TeX shrinks them in justified lines), so that the
/// line, or its part up to a tab, is no wider in the reader than in TeX.
/// `right`: the right edge of a justified line, which it stays clear of by
/// a hundredth of its width (readers round the characters' widths, and
/// break a line that they find too wide).
fn squeeze(spans: &mut [Span], right: Option<f64>, fonts: &mut Fonts) {
    let mut start = 0;
    while start < spans.len() {
        let end = (start + 1..spans.len())
            .find(|&k| spans[k].tab)
            .unwrap_or(spans.len());
        let right = right.filter(|_| end == spans.len());
        let part = &mut spans[start..end];
        start = end;
        // The spaces of the text, less what is between TeX's words.
        let mut excess = 0.0;
        let mut chars = 0usize;
        let mut known = true;
        for (k, s) in part.iter().enumerate() {
            let r = s.run;
            let text = || s.pieces.iter().flat_map(|(t, _)| t.chars());
            chars += text().count();
            let spaces = text().filter(|c| *c == ' ').count();
            match fonts.get(&r.font).space {
                Some(w) => excess += spaces as f64 * w * r.size,
                None => known &= spaces == 0,
            }
            if k > 0 {
                excess -= r.x0 - part[k - 1].run.x1;
            }
            for (i, _) in r.text.chars().enumerate().filter(|(_, c)| *c == ' ') {
                if let Some(x) = r.char_x.get(i) {
                    excess -= r.char_x.get(i + 1).unwrap_or(&r.x1) - x;
                }
            }
        }
        if !known {
            continue;
        }
        let (x0, x1) = (part[0].run.x0, part[part.len() - 1].run.x1);
        if let Some(right) = right {
            excess += x1 + 0.01 * (x1 - x0) - right;
        }
        if excess > 0.25 && chars > 0 {
            let steps = (excess / chars as f64 / TRACKING).ceil();
            for s in part.iter_mut() {
                s.tracking = -steps * TRACKING;
            }
        }
        for s in part {
            if let Some(t) = column_tracking(s.run, fonts) {
                s.tracking = t;
            }
        }
    }
}

/// The space between the characters of a run in a monospaced font whose
/// columns are not as wide as the font's characters (listings' are 0.6em).
fn column_tracking(r: &Run, fonts: &mut Fonts) -> Option<f64> {
    let face = fonts.get(&r.font);
    let width = face
        .space
        .filter(|_| retex_flow::fixed_pitch(&face.family))?
        * r.size;
    let columns = r.text.chars().count().checked_sub(1).filter(|n| *n > 1)?;
    let last = *r.char_x.get(columns)?;
    let steps = (((last - r.x0) / columns as f64 - width) / TRACKING).round();
    // (More than a third of a character is not a listing's column.)
    (steps != 0.0 && (steps * TRACKING).abs() < width / 3.0).then_some(steps * TRACKING)
}

/// Whether the first line of paragraph `next`, of several lines, is too
/// close to `prev` for a frame (its line height would need a negative
/// space above it): it then gets a frame of its own.
fn too_close(prev: &Para, next: &Para, fonts: &mut Fonts) -> bool {
    let n = next.lines.len();
    if n < 2 {
        return false;
    }
    let mut descent = |line: &Line| {
        line.runs
            .iter()
            .map(|(r, _)| fonts.get(&r.font).descent * r.size)
            .fold(0.0f64, f64::max)
    };
    let h = (next.last_y() - next.first_y()) / (n - 1) as f64;
    let d_prev = prev.lines.last().map_or(0.0, &mut descent);
    let d_next = descent(&next.lines[0]);
    next.first_y() - (h - d_next) < prev.last_y() + d_prev - 0.5
}

/// The movie or sound of an annotation: a media player where the PDF has
/// one, or a link that launches a media file.
fn media(a: &Annotation) -> Option<Media<'_>> {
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
    let opt = |k: &str| {
        a.activation
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    let value = |k: &str| {
        query
            .split('&')
            .find_map(|o| o.strip_prefix(k)?.strip_prefix('='))
            .and_then(|v| v.parse::<f64>().ok())
    };
    let seconds = |v: Option<f64>| v.filter(|s| s.is_finite() && *s > 0.0);
    // pdfpc's `start=` and `stop=`; a movie's `/Start` and `/Duration`.
    let start = seconds(value("start").or_else(|| opt("Start")?.parse().ok()));
    let stop = seconds(value("stop")).or_else(|| {
        let d = seconds(opt("Duration")?.parse().ok())?;
        Some(start.unwrap_or(0.0) + d)
    });
    Some(Media {
        rect: a.rect,
        file,
        embedded: a.embedded.as_deref(),
        looped: matches!(opt("Mode"), Some("Repeat" | "Palindrome")) || flag("loop"),
        muted: flag("noaudio") || flag("mute"),
        start,
        stop,
        autostart: flag("autostart"),
    })
}

/// A tabular as a table, if its text can be text: in fonts that can be
/// embedded, without built formulas or pictures.
fn table<'a>(
    n: &'a Node,
    page: &Page,
    fonts: &mut Fonts,
    links: &[([f64; 4], Link)],
) -> Option<Table<'a>> {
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
    if !text || n.runs().iter().any(|r| fonts.get(&r.font).file.is_none()) {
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
    let mut rows = Vec::new();
    for (k, slots) in grid.layout().into_iter().enumerate() {
        let height = edges
            .get(k + 1)
            .zip(edges.get(k))
            .map_or(10.0, |(a, b)| a - b)
            .max(1.0);
        let cells = slots
            .into_iter()
            .map(|s| match s {
                GridSlot::Empty => Slot::Empty,
                GridSlot::Covered => Slot::Covered,
                GridSlot::Cell {
                    row,
                    cell: c,
                    right,
                    columns,
                    rows,
                } => {
                    let parts: Vec<Part> = c.runs().into_iter().map(Part::Run).collect();
                    let mut lines: Vec<CellLine> = lines(&parts)
                        .iter()
                        .map(|line| {
                            let spans = span_line(line, fonts, links);
                            let (l, r) = (line.x0() - c.start.0, right - line.x1());
                            let align = if (l - r).abs() < 2.0 {
                                Align::Center
                            } else if r < l {
                                Align::End
                            } else {
                                Align::Start
                            };
                            CellLine {
                                spans,
                                align,
                                margin_left: if align == Align::Start {
                                    l.max(0.0)
                                } else {
                                    0.0
                                },
                                margin_right: if align == Align::End { r.max(0.0) } else { 0.0 },
                                height: None,
                            }
                        })
                        .collect();
                    // (`k + rows` is at most the number of rows.)
                    let room = edges.get(k + rows).map_or(height, |e| e - edges[k]);
                    let natural: f64 = lines.iter().map(|l| l.spans.ascent + l.spans.descent).sum();
                    if natural > room && room > 1.0 {
                        let each = room / lines.len() as f64;
                        lines.iter_mut().for_each(|l| l.height = Some(each));
                    }
                    Slot::Cell(TableCell {
                        columns,
                        rows,
                        // \multirow centres its content in the rows.
                        middle: c.num("V").is_some_and(|v| v > 1.0),
                        rules: rules(row, c),
                        background: background(c),
                        lines,
                    })
                }
            })
            .collect();
        rows.push(TableRow { height, cells });
    }
    Some(Table {
        x: n.start.0,
        y: b[1],
        width: grid.widths.iter().sum(),
        height: b[3] - b[1],
        columns: grid.widths.clone(),
        rows,
    })
}

/// What identifies a paragraph's look: its place, label and text.
fn para_key(p: &Para) -> String {
    use std::fmt::Write as _;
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

/// The key of a shape: what it shows and where, lengths to a thousandth
/// of a point, colours to eight bits (what the writers keep). Pictures
/// are keyed by what they draw, their SVG files (see [`page_elements`]).
fn key_of(shape: &Shape, fonts: &mut Fonts) -> Vec<u8> {
    let mut k = Key::default();
    match shape {
        Shape::Background { .. } | Shape::Picture { .. } => {}
        Shape::Image(i) => {
            k.text("image")
                .bytes(&i.data)
                .num(i.x)
                .num(i.y)
                .num(i.width)
                .num(i.height);
        }
        Shape::Media(m) => {
            let b = m.rect;
            k.text("media")
                .text(m.file)
                .flag(m.looped)
                .flag(m.muted)
                .flag(m.autostart)
                .num(m.start.unwrap_or(-1.0))
                .num(m.stop.unwrap_or(-1.0))
                .num(b[0])
                .num(b[1])
                .num((b[2] - b[0]).max(1.0))
                .num((b[3] - b[1]).max(1.0));
        }
        Shape::Line(l) => {
            k.text("line")
                .text(l.class.unwrap_or(""))
                .num(l.x)
                .num(l.y)
                .num(l.width)
                .num(l.height);
            let tabs: Vec<f64> = l
                .spans
                .spans
                .iter()
                .filter(|s| s.tab)
                .map(|s| s.run.x0 - l.x)
                .collect();
            for t in stops(&tabs) {
                k.text("stop").num(t);
            }
            k.spans(&l.spans, fonts);
        }
        Shape::Table(t) => {
            k.text("table").num(t.x).num(t.y).num(t.width).num(t.height);
            for w in &t.columns {
                k.text("column").num(*w);
            }
            for row in &t.rows {
                k.text("row").num(row.height);
                for s in &row.cells {
                    let c = match s {
                        Slot::Empty => {
                            k.text("empty");
                            continue;
                        }
                        Slot::Covered => {
                            k.text("covered");
                            continue;
                        }
                        Slot::Cell(c) => c,
                    };
                    k.text("cell")
                        .num(c.columns as f64)
                        .num(c.rows as f64)
                        .flag(c.middle)
                        .text(c.background.as_deref().unwrap_or(""));
                    for r in [c.rules.top, c.rules.bottom, c.rules.left, c.rules.right] {
                        match r {
                            Rule::None => k.text("none"),
                            // To a hundredth of a point.
                            Rule::Single(w) => k.text("single").num((w * 100.0).round()),
                            Rule::Double => k.text("double"),
                        };
                    }
                    for line in &c.lines {
                        k.text("p")
                            .text(&format!("{:?}", line.align))
                            .num(line.margin_left)
                            .num(line.margin_right)
                            .num(line.height.unwrap_or(0.0));
                        k.spans(&line.spans, fonts);
                    }
                }
            }
        }
    }
    k.0
}

/// A key being built: its parts, each with its length.
#[derive(Default)]
struct Key(Vec<u8>);

impl Key {
    fn bytes(&mut self, b: &[u8]) -> &mut Key {
        self.0.extend_from_slice(&(b.len() as u64).to_le_bytes());
        self.0.extend_from_slice(b);
        self
    }

    fn text(&mut self, s: &str) -> &mut Key {
        self.bytes(s.as_bytes())
    }

    /// A length, to a thousandth of a point.
    fn num(&mut self, v: f64) -> &mut Key {
        self.text(&pt(v))
    }

    fn flag(&mut self, f: bool) -> &mut Key {
        self.0.push(u8::from(f));
        self
    }

    /// What a line shows: its tabs and pieces of text, each in its font
    /// (family, weight, style), size, colour, raise (a percentage of the
    /// size) and small capitals, with its link.
    fn spans(&mut self, line: &SpanLine, fonts: &mut Fonts) {
        for s in &line.spans {
            if s.tab {
                self.text("tab");
            }
            let r = s.run;
            let face = fonts.get(&r.font);
            let raise = (s.raise / r.size.max(1e-6) * 100.0).round();
            let raise = if raise != 0.0 {
                format!("{raise}")
            } else {
                String::new()
            };
            let (decl, bold, italic) = (face.decl.clone(), face.bold, face.italic);
            for (text, link) in &s.pieces {
                self.text("span")
                    .text(&decl)
                    .flag(bold)
                    .flag(italic)
                    .num(r.size)
                    .text(&hex(r.color))
                    .text(&raise)
                    .flag(r.small_caps)
                    .text(text);
                match link {
                    None => self.text(""),
                    Some(Link::Uri(u)) => self.text("uri").text(u),
                    Some(Link::Slide(n)) => self.text("slide").num(*n as f64),
                };
            }
        }
    }
}

/// The slide of pages shown one after the other (the pages of a beamer
/// frame): the union of their elements, each shown on the pages that
/// have it, and the paragraphs in text frames (their links `links`, the
/// last page's).
fn compose<'a>(
    pages: Vec<Vec<Elem<'a>>>,
    links: &[([f64; 4], Link)],
    fonts: &mut Fonts,
) -> Slide<'a> {
    let n = pages.len();
    // The elements of all the pages, and on which pages they show.
    let mut union: Vec<(Elem, Vec<bool>)> = Vec::new();
    let mut index: HashMap<Vec<u8>, usize> = HashMap::new();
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
    let mut pictures = Vec::new();
    let mut shapes = Vec::new();
    let mut paras: Vec<(Para, Vec<bool>)> = Vec::new();
    for (e, vis) in union {
        match e {
            Elem::Shape { shape, files, .. } => {
                pictures.extend(files);
                shapes.push((shape, vis));
            }
            Elem::Para { para, files, .. } => {
                pictures.extend(files);
                paras.push((*para, vis));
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
        let p = &paras[i].0;
        match groups
            .iter_mut()
            .filter(|g| {
                let last = &paras[*g.last().expect("not empty")].0;
                // Nor across text in between (the eyebrow and the list
                // around a row of columns, in one list).
                let between = placed.iter().any(|&q: &usize| {
                    let q = &paras[q].0;
                    q.first_y() > last.last_y() + 0.1 && q.first_y() < p.first_y() && q.overlaps(p)
                });
                last.continued_by(p) && !between && !too_close(last, p, fonts)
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
    let mut paras: Vec<Option<(Para, Vec<bool>)>> = paras.into_iter().map(Some).collect();
    let frames = groups
        .into_iter()
        .map(|g| {
            let members = g.iter().filter_map(|&i| paras[i].take()).collect();
            text_frame(members, links, fonts)
        })
        .collect();
    Slide {
        states: n,
        shapes,
        frames,
        pictures,
        notes: Vec::new(),
        transition: None,
        advance: None,
    }
}

/// Paragraphs as one text frame: each in the box TeX set it in, its
/// lines broken where TeX broke them, list items as lists.
fn text_frame<'a>(
    mut members: Vec<(Para<'a>, Vec<bool>)>,
    links: &[([f64; 4], Link)],
    fonts: &mut Fonts,
) -> TextFrame<'a> {
    let left = members.iter().map(|p| p.0.left()).fold(f64::MAX, f64::min);
    let right = members.iter().map(|p| p.0.r).fold(f64::MIN, f64::max);
    let labelled = |p: &Para| !p.label.is_empty() || p.label_pic.is_some();
    let lists = |members: &[(Para<'a>, Vec<bool>)]| {
        let paras: Vec<_> = members.iter().map(|p| Some((&p.0, left))).collect();
        list_levels(&paras)
    };
    // A paragraph in a list without items (a quote's, which has the margin
    // of a list elsewhere on the page) is not in a list.
    let first = lists(&members);
    let with_items: HashSet<usize> = first
        .path
        .iter()
        .zip(&members)
        .filter(|(_, m)| labelled(&m.0))
        .filter_map(|(path, _)| path.last().copied())
        .collect();
    let mut changed = false;
    for (path, (p, _)) in first.path.iter().zip(&mut members) {
        if path.last().is_some_and(|l| !with_items.contains(l)) {
            p.depth = 0;
            changed = true;
        }
    }
    let Lists {
        levels, mut path, ..
    } = if changed { lists(&members) } else { first };
    let mut cursor: Option<f64> = None;
    let mut top = 0.0;
    let mut bottom = 0.0;
    let mut out = Vec::new();
    let class = members.first().and_then(|p| p.0.class);
    let grow = members
        .iter()
        .all(|p| matches!(p.0.node.mark.prop("A").unwrap_or("j"), "j" | "l"));
    for (k, (p, visible)) in members.into_iter().enumerate() {
        let n = p.lines.len();
        let mut h = if n > 1 {
            (p.last_y() - p.first_y()) / (n - 1) as f64
        } else {
            p.node
                .num("B")
                .filter(|b| *b > 0.0)
                .unwrap_or(p.lines[0].runs[0].0.size * 1.2)
        };
        let list = p.depth > 0;
        let tab_origin = if list { p.l } else { left };
        let mut spans: Vec<SpanLine> = p
            .lines
            .iter()
            .map(|line| span_line(line, fonts, links))
            .collect();
        let a = p.node.mark.prop("A").unwrap_or("j");
        let align = match a {
            "c" => Align::Center,
            "r" => Align::End,
            "l" => Align::Start,
            // (The last line of a paragraph is not justified: where it is
            // the only one, it has the room up to the frame's edge.)
            _ if n == 1 => Align::Start,
            _ => Align::Justify,
        };
        // A picture before a line's text: a tab to the text. (The first
        // line's indent does it outside lists.)
        if matches!(a, "j" | "l") {
            for (k, line) in spans.iter_mut().enumerate() {
                if let Some(first) = line.spans.first_mut()
                    && (k > 0 || list)
                    && first.run.x0 > p.l + 1.0
                {
                    first.tab = true;
                }
            }
        }
        if align == Align::Justify {
            for line in &mut spans {
                squeeze(&mut line.spans, Some(p.r), fonts);
            }
        }
        // Where the paragraph's first baseline is in its line.
        let d0 = spans[0].descent;
        let mut a0 = h - d0;
        let mut line_h = h;
        let (margin, indent) = if list {
            (0.0, 0.0)
        } else if matches!(a, "j" | "l") {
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
        let labelled = labelled(&p);
        let label = p.label.clone();
        out.push(Paragraph {
            lines: spans,
            align,
            space_before: space,
            margin,
            indent,
            margin_right: if align == Align::Justify {
                (right - p.r).max(0.0)
            } else {
                0.0
            },
            line_height: h,
            tab_origin,
            lists: std::mem::take(&mut path[k]),
            labelled,
            label,
            visible,
        });
    }
    TextFrame {
        class,
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
        grow,
        lists: levels,
        paras: out,
    }
}
