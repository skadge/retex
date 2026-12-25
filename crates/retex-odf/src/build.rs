//! The text front end: the pages of a PDF file as the flowing text of an
//! ODT document.
//!
//! The paragraphs TeX set become paragraphs of the document in reading
//! order (the order of the content streams, which is TeX's: a column
//! after the other), their lines joined for Writer to break again, the
//! hyphens of hyphenations dropped. Headings (marked by the support code
//! at `\@startsection` and the chapter heads) become `text:h` with
//! outline levels; the title, authors and date of `\maketitle`
//! paragraphs of their styles. Formulas and pictures that are not text
//! become pictures in the lines (anchored as characters), displayed ones
//! paragraphs of their own. What is outside LaTeX's text block (running
//! heads and feet) is the master page's header and footer, where most
//! pages have it (`running`). Two-column text is a section of two
//! columns.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use retex_flow::Formula;
use retex_pdf_reader::PdfFile;

use crate::collect::{CAPTURED, Collector, Item, Node, PageData, Probe, Run, glyph_forms};
use crate::formulas::{FORMULA, formula_of};
use crate::package::{NS, XML_HEAD, package};
use crate::para::{
    Block, Grid, Hole, Nesting, Para, Part, Styles, TEXT_NESTED, alt, background, borders, lines,
    linked, lists, padding, para_parts,
};
use crate::picture::{cut_group, draws, region_picture};
use crate::restyle;
use crate::running::{
    HeadPicture, Heading, Outside, Pages, Start, heads_and_feet, is_page_number, picture_run,
};
use crate::styles::{Fonts, escape, pt, text_content, text_props};
use crate::{Converted, Options};

const MIME: &str = "application/vnd.oasis.opendocument.text";

/// What a paragraph is.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Body,
    /// A table (its XML).
    Table,
    /// A heading: its LaTeX level (0 for chapters) and its number (the
    /// paragraphs of a chapter head share it).
    Heading(i64, i64),
    /// A paragraph of a named style (`Title`, `Author`, ...).
    Class(&'static str),
    /// An entry of a table of contents of a LaTeX level (0 for
    /// chapters), or of a list of figures ([`LOF`]), of tables ([`LOT`])
    /// or of other floats ([`LOX`]).
    Contents(i64),
}

/// The levels of the entries of lists of figures, tables and other
/// floats.
const LOF: i64 = 100;
const LOT: i64 = 101;
const LOX: i64 = 102;

/// The level of an entry of a table of contents of type `ty`
/// (`\contentsline`'s first argument).
fn contents_level(ty: &str) -> i64 {
    match ty {
        "part" => -1,
        "chapter" => 0,
        "section" => 1,
        "subsection" => 2,
        "subsubsection" => 3,
        "paragraph" => 4,
        "subparagraph" => 5,
        "figure" => LOF,
        "table" => LOT,
        _ => LOX,
    }
}

/// The `fo:text-align` of a paragraph.
fn align_of(node: &Node) -> &'static str {
    match node.mark.prop("A").unwrap_or("j") {
        "c" => "center",
        "r" => "end",
        "l" => "start",
        _ => "justify",
    }
}

/// The paragraph style of the text of a role of the support code.
fn class_of(role: &str) -> Option<&'static str> {
    Some(match role {
        "doctitle" => "Title",
        "subtitle" => "Subtitle",
        "author" => "Author",
        "date" => "Date",
        "caption" => "Caption",
        _ => return None,
    })
}

/// A paragraph of the document.
struct Chunk<'a> {
    /// The paragraph TeX set, if one (lists come from it).
    para: Option<Para<'a>>,
    /// The left edge of its column (the lists' indents are from it).
    left: f64,
    role: Role,
    /// `fo:text-align`, the margins and the first line's indent.
    align: &'static str,
    margin_left: f64,
    margin_right: f64,
    indent: f64,
    /// The space above it and its line height (0: Writer's).
    space: f64,
    line: f64,
    /// The space above it in TeX's page, not limited to a few lines (a
    /// `\vfill`'s), and the top of its first line (see [`Flow::space`]).
    stretch: f64,
    y0: Option<f64>,
    /// Its content, and its text.
    xml: String,
    text: String,
    /// Its drop cap (see [`Content`]).
    drop: Option<(usize, usize, f64)>,
    /// The height of its tallest picture.
    tall: f64,
    /// Its tabs (see [`Content`]), the right edge of its column, whether
    /// a page starts with it, whether that page is a right-hand one (after
    /// TeX's empty pages: `\cleardoublepage`) and whether it is kept with
    /// the next (a float's parts).
    tabs: Vec<(f64, f64, Leader)>,
    right: f64,
    page_break: bool,
    right_page: bool,
    keep: bool,
    /// The box of a picture between paragraphs, and a centred tab stop
    /// (where a displayed formula with a number is).
    bbox: Option<[f64; 4]>,
    center_tab: Option<f64>,
    /// The columns of the section it is in.
    cols: usize,
    /// The page it is on; the master page and the page number it starts,
    /// if it starts one.
    page: usize,
    master: Option<String>,
    page_number: Option<u32>,
    /// The box it is in ([`Flow::frames`]), and whether it is the box's
    /// title.
    frame: Option<(usize, bool)>,
}

/// The paragraph style of verbatim lines.
const PRE: &str = "Preformatted_20_Text";

/// A box of text (tcolorbox's) its paragraphs are in: the space between
/// its edges and its column's (left, right), its rules' thickness and
/// the space between them and the text (top, bottom, left, right; the
/// title's), its colours (`RRGGBB`: the interior, the rules, the
/// title's background).
#[derive(Clone, Debug, Default)]
struct BoxFrame {
    margin: (f64, f64),
    rules: [f64; 4],
    padding: [f64; 4],
    title_padding: [f64; 4],
    back: Option<String>,
    rule_color: Option<String>,
    title_back: Option<String>,
}

impl BoxFrame {
    /// The box of sequence `n` (role `box`) in the column from `left`,
    /// `width` wide.
    fn of(n: &Node, left: f64, width: f64) -> BoxFrame {
        let v = |k: &str| n.num(k).unwrap_or(0.0).max(0.0);
        let color = |k: &str| {
            n.mark
                .prop(k)
                .filter(|c| c.len() == 6 && c.chars().all(|c| c.is_ascii_hexdigit()))
                .map(str::to_owned)
        };
        let x0 = n.start.0;
        BoxFrame {
            margin: ((x0 - left).max(0.0), (left + width - x0 - v("W")).max(0.0)),
            rules: [v("Rt"), v("Rb"), v("Rl"), v("Rr")],
            padding: [v("Pt"), v("Pb"), v("Pl"), v("Pr")],
            title_padding: [v("Tt"), v("Tb"), v("Tl"), v("Tr")],
            back: color("Bg"),
            rule_color: color("Fr"),
            title_back: color("Tg"),
        }
    }

    /// The left edge of its text, and the right edge, in the column from
    /// `left`, `width` wide.
    fn inner(&self, left: f64, width: f64) -> (f64, f64) {
        (
            left + self.margin.0 + self.rules[2] + self.padding[2],
            left + width - self.margin.1 - self.rules[3] - self.padding[3],
        )
    }

    /// The paragraph properties of a paragraph in it (`title`: of its
    /// title; `first`, `last`: whether it starts or ends the box): its
    /// rules, the space between them and the text, its background.
    fn props(&self, title: bool, first: bool, last: bool) -> String {
        let pad = if title {
            &self.title_padding
        } else {
            &self.padding
        };
        let color = self.rule_color.as_deref().unwrap_or("000000");
        let rule = |w: f64| {
            if w > 0.0 {
                format!("{} solid #{color}", pt(w))
            } else {
                "none".to_owned()
            }
        };
        let back = if title { &self.title_back } else { &self.back };
        let mut out = format!(
            " fo:border-top=\"{}\" fo:border-bottom=\"{}\" fo:border-left=\"{}\" fo:border-right=\"{}\" fo:padding-top=\"{}\" fo:padding-bottom=\"{}\" fo:padding-left=\"{}\" fo:padding-right=\"{}\"",
            rule(self.rules[0]),
            rule(self.rules[1]),
            rule(self.rules[2]),
            rule(self.rules[3]),
            pt(if first || title { pad[0] } else { 0.0 }),
            pt(if last || title { pad[1] } else { 0.0 }),
            pt(pad[2]),
            pt(pad[3]),
        );
        if let Some(b) = back {
            let _ = write!(out, " fo:background-color=\"#{b}\"");
        }
        if last {
            out.push_str(" style:join-border=\"false\"");
        }
        out
    }
}

impl Chunk<'_> {
    fn new(left: f64, role: Role, content: Content, cols: usize) -> Self {
        Chunk {
            para: None,
            left,
            role,
            align: "start",
            margin_left: 0.0,
            margin_right: 0.0,
            indent: 0.0,
            space: 0.0,
            line: 0.0,
            stretch: 0.0,
            y0: None,
            xml: content.xml,
            text: content.text,
            drop: content.drop,
            tall: content.tall,
            tabs: content.tabs,
            right: left,
            page_break: false,
            right_page: false,
            keep: false,
            bbox: None,
            center_tab: None,
            cols,
            page: 0,
            master: None,
            page_number: None,
            frame: None,
        }
    }
}

/// The columns of the document's text.
struct Columns {
    /// Their number, width and the space between them.
    count: usize,
    width: f64,
    gap: f64,
}

/// A footnote's mark in the text: its label, and its XML if it has no
/// text.
struct NoteMark {
    label: String,
    xml: String,
}

/// XML `xml` without label `label` at the start of its text, and the
/// punctuation and spaces after it (`1. `, `1) `).
fn strip_label(xml: &str, label: &str) -> String {
    let mut i = 0;
    while i < xml.len() {
        if xml[i..].starts_with('<') {
            match xml[i..].find('>') {
                Some(e) => i += e + 1,
                None => break,
            }
            continue;
        }
        let Some(after) = xml[i..].strip_prefix(label) else {
            break;
        };
        let after = after.trim_start_matches(['.', ')']);
        let after = after.trim_start_matches(|c: char| c.is_whitespace());
        let after = after
            .strip_prefix("<text:s/>")
            .or_else(|| {
                after
                    .strip_prefix("<text:s text:c=\"")
                    .and_then(|a| a.split_once("\"/>").map(|x| x.1))
            })
            .unwrap_or(after);
        return format!("{}{after}", &xml[..i]);
    }
    xml.to_owned()
}

/// The label of a footnote's mark of text `text`: its superior figures
/// (kpfonts' marks, `¹`) as digits, which the note's citation raises.
fn mark_label(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| match c {
            '\u{2070}' => '0',
            '\u{b9}' => '1',
            '\u{b2}' => '2',
            '\u{b3}' => '3',
            '\u{2074}'..='\u{2079}' => char::from(b'4' + (c as u32 - 0x2074) as u8),
            _ => c,
        })
        .collect()
}

/// Where footnote `k` goes, until the footnotes are known.
fn note_mark(k: usize) -> String {
    format!("\u{1}{k}\u{1}")
}

/// What the conversion of a page knows.
struct Ctx<'p> {
    num: usize,
    page: &'p retex_svg::Page,
    /// The page's SVG, pictures cut out of it.
    svg: String,
    /// LaTeX's text block.
    block: [f64; 4],
    /// The style of the text in the role around (title page parts).
    class: Option<&'static str>,
    /// The footnote marks of the page: the mark (its sequence) of each of
    /// their runs and sequences; whether a footnote's text is being
    /// converted; the marks met (after `marks_before` on earlier pages).
    note_of_run: HashMap<*const Run, usize>,
    note_of_node: HashMap<usize, usize>,
    note_label: HashMap<usize, String>,
    in_note: bool,
    marks: Vec<NoteMark>,
    marks_before: usize,
    last_mark: Option<usize>,
    /// The box of the table cell being converted.
    cell: Option<(f64, f64)>,
    /// The runs of captions' numbers, the type of the float around
    /// (`figure`, `table`); the label each run of a reference is to.
    numbers: HashSet<*const Run>,
    float: Option<String>,
    refs: HashMap<*const Run, String>,
    /// The runs that `\underline` underlines.
    underlined: HashSet<*const Run>,
    /// The formula of each of its runs (see [`formula_of`]).
    formulas: HashMap<*const Run, usize>,
    /// The runs in the frame of an `\fbox`: its rules' thickness and the
    /// space between them and the text.
    framed: HashMap<*const Run, (f64, f64, usize)>,
    /// Where the text of the verbatim line being converted starts (its
    /// leading spaces are the space after it).
    code: Option<f64>,
}

impl Ctx<'_> {
    /// Whether text at baseline `y` is in the text block (not a running
    /// head or foot).
    fn in_block(&self, y: f64) -> bool {
        y > self.block[1] - 2.0 && y < self.block[1] + self.block[3] + 12.0
    }
}

/// A table built of parts: a longtable's head, rows and foot.
#[derive(Default)]
struct Longtable {
    /// The longtable's number, and the chunk of its table.
    id: String,
    chunk: usize,
    /// Its start tag, the widths of its columns.
    open: String,
    widths: Vec<f64>,
    /// Its rows: of the head (repeated on each page by Writer), the body,
    /// the foot; whether there are rows of the body.
    head: String,
    rows: String,
    foot: String,
    body: bool,
}

impl Longtable {
    /// The table.
    fn xml(&self, styles: &mut Styles) -> String {
        let mut xml = self.open.clone();
        for w in &self.widths {
            let style = styles.columns.get(format!(
                "<style:table-column-properties style:column-width=\"{}\"/>",
                pt(*w)
            ));
            let _ = write!(xml, "<table:table-column table:style-name=\"{style}\"/>");
        }
        xml.push('\n');
        if !self.head.is_empty() {
            let _ = writeln!(
                xml,
                "<table:table-header-rows>{}</table:table-header-rows>",
                self.head.trim_end()
            );
        }
        xml.push_str(&self.rows);
        xml.push_str(&self.foot);
        xml.push_str("</table:table>");
        xml
    }
}

/// The document being built.
struct Flow<'a> {
    chunks: Vec<Chunk<'a>>,
    columns: Columns,
    /// The paragraph a page break interrupted (its chunk), and its
    /// continuation on the next page.
    open: Option<usize>,
    rest: Vec<Part<'a>>,
    /// The last baseline on the page so far, and its column's left edge.
    last: Option<(f64, f64)>,
    /// Whether the previous page ended early, and the widest space
    /// between paragraphs on the page so far.
    page_break: bool,
    gap: f64,
    /// Bookmarks met before the first paragraph (the first page's,
    /// hyperref's page.1), for it.
    pending: String,
    /// Whether the pages before were empty (nothing in the text block),
    /// and whether the page they lead to is a right-hand (odd) one.
    blank: bool,
    right_page: bool,
    /// The footnotes' marks and texts.
    marks: Vec<NoteMark>,
    notes: HashMap<usize, String>,
    /// The text properties of the notes' numbers where the notes set
    /// them in their text (babel-french's `1. Text`), full size.
    own_numbers: Option<String>,
    /// The text properties of the raised marks in the notes: their font,
    /// size and raise in TeX's first note.
    raised_numbers: Option<String>,
    /// The names of the sequences of floats' captions' numbers.
    sequences: Vec<String>,
    /// The tables so far.
    tables: usize,
    /// The longtable being converted (its rows are tables of their own).
    longtable: Option<Longtable>,
    /// The text above and below the pages' text blocks.
    outside: Vec<Outside<'a>>,
    /// The paragraphs converted (those in paragraphs are met again).
    done: HashSet<(usize, usize)>,
    /// The page being converted.
    page: usize,
    /// The space above the next paragraph in TeX's page and the top of
    /// its first line (see [`Flow::space`]).
    stretch: Option<f64>,
    y0: Option<f64>,
    /// The boxes of text.
    frames: Vec<BoxFrame>,
}

/// An ODT document before it is packaged: its content and styles, the
/// files they use (name, media type and data), its title.
pub struct Built {
    pub content: String,
    pub styles: String,
    pub files: Vec<(String, &'static str, Vec<u8>)>,
    pub title: Option<String>,
    pub warnings: Vec<String>,
    /// The formulas that the content refers to by [`crate::formulas::FORMULA`].
    pub formulas: Vec<Formula>,
}

/// Converts every page of `pdf`.
pub fn convert(pdf: &PdfFile, opts: &Options) -> Converted {
    let b = build_doc(pdf, opts, true);
    Converted {
        data: package(MIME, &b.content, &b.styles, &b.files, b.title.as_deref()),
        warnings: b.warnings,
    }
}

/// Converts every page of `pdf`, without packaging the document, for
/// the readers of [`crate::flow`]: chapter heads keep their labels
/// (`Chapter 1`) as text.
pub fn build(pdf: &PdfFile, opts: &Options) -> Built {
    build_doc(pdf, opts, false)
}

/// Converts every page of `pdf`, without packaging the document; with
/// `numbered`, the labels of chapter heads are the outline numbering's.
fn build_doc(pdf: &PdfFile, opts: &Options, numbered: bool) -> Built {
    // Two passes: which formulas are pictures, then the pages.
    let mut probe = Probe::new(Fonts::new(opts.find_font));
    let _ = retex_svg::convert_pages(pdf, &mut probe);
    let mut c = Collector::new(probe.pictures, true);
    let (pages, warnings) = retex_svg::convert_pages(pdf, &mut c);
    c.finish_page();
    for page in &mut c.pages {
        glyph_forms(&mut page.root, &mut probe.fonts);
    }
    let mut styles = Styles::new(probe.fonts, opts.read_file);
    styles.indexes = numbered;
    let empty = PageData::default();
    let block = |k: usize, p: &retex_svg::Page| {
        c.pages
            .get(k)
            .and_then(|d| d.text_block)
            .unwrap_or([0.0, 0.0, p.width, p.height])
    };
    let mut flow = Flow {
        chunks: Vec::new(),
        pending: String::new(),
        columns: columns(&c.pages),
        open: None,
        rest: Vec::new(),
        last: None,
        page_break: false,
        gap: 0.0,
        blank: false,
        right_page: false,
        marks: Vec::new(),
        notes: HashMap::new(),
        own_numbers: None,
        raised_numbers: None,
        sequences: Vec::new(),
        tables: 0,
        longtable: None,
        done: HashSet::new(),
        outside: Vec::new(),
        page: 0,
        stretch: None,
        y0: None,
        frames: Vec::new(),
    };
    let mut tops = Vec::new();
    for (k, page) in pages.iter().enumerate() {
        let data = c.pages.get(k).unwrap_or(&empty);
        if std::env::var_os("RETEX_ODF_DEBUG").is_some() {
            let mut d = String::new();
            data.root.dump(0, &mut d);
            eprintln!("--- page {} {:?}\n{d}", k + 1, data.text_block);
        }
        styles.links = data
            .annotations
            .iter()
            .filter_map(|a| Some((a.rect, a.uri.clone()?)))
            .collect();
        let mut ctx = Ctx {
            num: k + 1,
            page,
            svg: page.svg.clone(),
            block: block(k, page),
            class: None,
            note_of_run: HashMap::new(),
            note_of_node: HashMap::new(),
            note_label: HashMap::new(),
            in_note: false,
            marks: Vec::new(),
            marks_before: flow.marks.len(),
            last_mark: None,
            numbers: HashSet::new(),
            cell: None,
            float: None,
            refs: HashMap::new(),
            underlined: HashSet::new(),
            formulas: HashMap::new(),
            framed: HashMap::new(),
            code: None,
        };
        tops.push((ctx.block[1], ctx.block[1] + ctx.block[3], None));
        data.root.each_node(&mut |n| {
            if n.role == "capnum" {
                ctx.numbers
                    .extend(n.runs().into_iter().map(|r| r as *const Run));
            }
            if n.role == "ref"
                && let Some(k) = n.mark.prop("K")
            {
                for r in n.runs() {
                    ctx.refs.insert(r as *const Run, k.to_owned());
                }
            }
            if n.role == "fbox" {
                let frame = (n.num("W").unwrap_or(0.4), n.num("S").unwrap_or(3.0), n.id);
                for r in n.runs() {
                    ctx.framed.insert(r as *const Run, frame);
                }
            }
            if n.role == "math"
                && let Some(k) = formula_of(n, k + 1, &mut styles)
            {
                for r in n.runs() {
                    ctx.formulas.insert(r as *const Run, k);
                }
            }
            if n.role == "uline" {
                ctx.underlined
                    .extend(n.runs().into_iter().map(|r| r as *const Run));
            }
            if n.role == "fnmark" {
                n.each_node(&mut |m| {
                    ctx.note_of_node.insert(m.id, n.id);
                });
                for r in n.runs() {
                    ctx.note_of_run.insert(r as *const Run, n.id);
                }
                ctx.note_label.insert(n.id, mark_label(&alt(n)));
            }
        });
        flow.last = None;
        flow.gap = 0.0;
        flow.page = k + 1;
        // An odd page after empty ones (`\cleardoublepage` in two-sided
        // documents) is a right-hand page.
        flow.right_page = std::mem::take(&mut flow.blank) && k % 2 == 0;
        let before = flow.chunks.len();
        let mut loose = Vec::new();
        flow.walk(&data.root, &mut ctx, &mut loose, &mut styles);
        flow.loose(&mut loose, &mut ctx, &mut styles);
        flow.end_rest(true, &mut ctx, &mut styles);
        flow.marks.append(&mut ctx.marks);
        flow.right_page = false;
        if let Some(t) = tops.last_mut() {
            t.2 = flow.last.map(|l| l.0);
        }
        if flow.chunks.len() == before && flow.open.is_none() && flow.last.is_none() {
            // An empty page (but for its head and foot): what follows
            // starts a page.
            if before > 0 {
                flow.page_break = true;
                flow.blank = true;
            }
            continue;
        }
        // A page TeX ended early (less than two thirds full) or spread
        // (a title page). Where a forced break (`\newpage`) ended it, how
        // full it is is its material's natural height: stretched glue
        // (`\vspace*{\stretch{1}}`) can put its last line at the bottom
        // and spread its lines evenly.
        let b = ctx.block;
        let forced = data.forced.is_some_and(|h| h < b[3] * 0.66);
        flow.page_break = flow.open.is_none()
            && flow.columns.count == 1
            && flow
                .last
                .is_some_and(|(y, _)| forced || y < b[1] + b[3] * 0.66 || flow.gap > b[3] * 0.3);
    }
    chapter_head_rules(&mut flow.chunks);
    chapter_heads_first(&mut flow.chunks);
    stretch_pages(&mut flow.chunks, &tops, flow.columns.count);
    // The page an empty paragraph would start starts with the next.
    for k in 1..flow.chunks.len() {
        let c = &flow.chunks[k - 1];
        if c.xml.trim().is_empty() {
            let (page_break, right_page) = (c.page_break, c.right_page);
            flow.chunks[k].page_break |= page_break;
            flow.chunks[k].right_page |= right_page;
        }
    }
    let top = flow.top();
    let labels = if numbered && top == 0 {
        chapter_labels(&flow.chunks, &mut styles)
    } else {
        None
    };
    let (w, h) = pages
        .first()
        .map_or((612.0, 792.0), |p| (p.width, p.height));
    let b = pages
        .first()
        .map_or([72.0, 72.0, w - 144.0, h - 144.0], |p| block(0, p));
    // Two-sided: an even page's text block is the odd pages' mirrored,
    // or nearer that than the odd pages' (the standard classes compute
    // `\evensidemargin` for letter paper, which on A4 is 16pt off).
    let mirrored = pages.iter().enumerate().skip(1).step_by(2).any(|(k, p)| {
        let e = block(k, p);
        let off = (e[0] - (w - b[0] - b[2])).abs();
        (e[0] - b[0]).abs() > 1.0 && off < (e[0] - b[0]).abs() / 2.0
    });
    let starts = page_starts(&flow.chunks, top, labels.as_ref());
    let foot = heads_and_feet(
        &Pages {
            outside: &flow.outside,
            count: pages.len(),
            size: (w, h),
            block: b,
            mirrored,
            headings: &starts.headings,
            openers: &starts.openers,
            starts: &starts.starts,
        },
        &mut styles,
    );
    if numbered {
        for (k, a) in starts.chunks.iter().zip(foot.assign) {
            if let Some((master, number)) = a {
                flow.chunks[*k].master = Some(master);
                flow.chunks[*k].page_number = number;
            }
        }
    } else {
        // For the readers of `flow`: the right-hand pages only (DOCX's
        // sections that start on odd pages).
        for c in flow.chunks.iter_mut().filter(|c| c.right_page) {
            c.master = Some("Right_20_Page".to_owned());
        }
        // The master pages and page numbers the paragraphs start, as
        // bookmarks that `flow` reads (DOCX's sections; the paragraphs'
        // styles stay those of the HTML and Markdown output).
        for (n, (k, a)) in starts.chunks.iter().zip(foot.assign).enumerate() {
            if let Some((master, number)) = a
                && flow.chunks[*k].role != Role::Table
            {
                let mark = format!(
                    "{PAGE_START}{n}:{master}:{}",
                    number.map_or(String::new(), |v| v.to_string())
                );
                flow.chunks[*k].xml.insert_str(0, &bookmark(&mark, false));
            }
        }
    }
    let body = unique_bookmarks(&flow.body(&mut styles, labels.as_ref()));
    let title = flow
        .chunks
        .iter()
        .filter(|c| c.role == Role::Class("Title"))
        .map(|c| c.text.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let mut files = std::mem::take(&mut styles.files);
    files.extend(styles.fonts.files());
    let decls = styles.fonts.decls();
    let content = format!(
        "{XML_HEAD}<office:document-content {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:automatic-styles>\n\
         <style:style style:name=\"grChar\" style:family=\"graphic\"><style:graphic-properties style:vertical-pos=\"from-top\" style:vertical-rel=\"baseline\" fo:padding=\"0pt\" fo:border=\"none\" draw:stroke=\"none\" draw:fill=\"none\"/></style:style>\n\
         {}{}{}{}{}{}</office:automatic-styles>\n\
         <office:body><office:text>\n{}{body}</office:text></office:body>\n\
         </office:document-content>\n",
        styles.graphic.xml,
        styles.text.xml,
        styles.para.xml,
        styles.lists.xml,
        flow.section_styles(),
        styles.table_styles(),
        sequence_decls(&flow.sequences),
    );
    let styles_xml = format!(
        "{XML_HEAD}<office:document-styles {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:styles>\n{}{STYLES}{}{}{}{}</office:styles>\n\
         <office:automatic-styles>\n{}</office:automatic-styles>\n\
         <office:master-styles>\n{}</office:master-styles>\n\
         </office:document-styles>\n",
        language(c.pages.iter().find_map(|p| p.language.as_deref())),
        note_styles(flow.own_numbers.as_deref(), flow.raised_numbers.as_deref()),
        labels.as_ref().map_or("", |l| l.style.as_str()),
        outline_style(labels.as_ref()),
        foot.style,
        foot.auto,
        foot.masters,
    );
    // The ODT: the roles' named styles, with the formatting most of
    // their paragraphs and runs share (the readers of `flow` get the
    // paragraphs' own styles).
    let (content, styles_xml) = if numbered {
        restyle::apply(&content, &styles_xml)
    } else {
        let common = restyle::common_styles(&HashMap::new());
        (content, styles_xml.replace(restyle::COMMON, &common))
    };
    Built {
        content,
        styles: styles_xml,
        files,
        formulas: std::mem::take(&mut styles.formulas),
        title: (!title.is_empty()).then_some(title),
        warnings,
    }
}

/// A paragraph of rules only between two paragraphs of the same chapter
/// head, on its page, is part of the head: fncychap's styles draw a rule
/// between the label ("Chapter 1") and the title, and the head is then
/// one heading (#59), not two.
fn chapter_head_rules(chunks: &mut [Chunk]) {
    // Between the rules: only tabs and spaces.
    let blank = |s: &str| {
        let mut s = s.trim();
        while let Some(t) = s.strip_prefix('<') {
            let Some(end) = t.find("/>") else {
                return false;
            };
            if !(t.starts_with("text:tab") || t.starts_with("text:s ") || t.starts_with("text:s/"))
            {
                return false;
            }
            s = t[end + 2..].trim_start();
        }
        s.is_empty()
    };
    let rules_only = |c: &Chunk| {
        let mut rest = c.xml.as_str();
        let mut any = false;
        while let Some(i) = rest.find("<draw:frame") {
            if !blank(&rest[..i]) {
                return false;
            }
            let Some(j) = rest[i..].find("</draw:frame>") else {
                return false;
            };
            rest = &rest[i + j + "</draw:frame>".len()..];
            any = true;
        }
        any && blank(rest)
    };
    for k in 1..chunks.len().saturating_sub(1) {
        if let (Role::Heading(l, n), Role::Heading(m, o)) = (chunks[k - 1].role, chunks[k + 1].role)
            && (l, n) == (m, o)
            && !matches!(chunks[k].role, Role::Heading(..))
            && chunks[k - 1].page == chunks[k].page
            && chunks[k + 1].page == chunks[k].page
            && rules_only(&chunks[k])
        {
            chunks[k].role = Role::Heading(l, n);
        }
    }
}

/// The paragraphs of a page that come before its chapter head in TeX's
/// content stream but lie below the head's top come after the head: the
/// page's head draws them first (epigraph's `\epigraphhead`, in a picture
/// of `\@oddhead` that reaches into the text block), and the chapter head
/// starts a page in Writer, which would leave them on the page before.
/// (Text above the head's top, of a chapter head that does not start a
/// page, stays where it is.)
fn chapter_heads_first(chunks: &mut [Chunk]) {
    let mut k = 0;
    while k < chunks.len() {
        let page = chunks[k].page;
        let end = k + chunks[k..].iter().take_while(|c| c.page == page).count();
        let head = (k + 1..end).find(|&j| matches!(chunks[j].role, Role::Heading(0, _)));
        if let Some(h) = head
            && let Role::Heading(_, n) = chunks[h].role
            && let Some(top) = chunks[h].para.as_ref().map(|p| {
                let first = &p.lines[0];
                let size = first.runs.iter().map(|r| r.0.size).fold(0.0, f64::max);
                p.first_y() - size
            })
            && chunks[k..h].iter().all(|c| {
                !matches!(c.role, Role::Heading(..))
                    && c.para.as_ref().is_some_and(|p| p.first_y() > top)
            })
        {
            let group = h + chunks[h..end]
                .iter()
                .take_while(|c| c.role == Role::Heading(0, n))
                .count();
            let (page_break, right_page) = (chunks[k].page_break, chunks[k].right_page);
            let (left, right) = (chunks[h].left, chunks[h].right);
            chunks[k..group].rotate_left(h - k);
            chunks[k].page_break = page_break;
            chunks[k].right_page = right_page;
            for c in &mut chunks[k + group - h..group] {
                c.page_break = false;
                c.right_page = false;
                c.space = 0.0;
                c.stretch = 0.0;
                // At TeX's place across the chapter head's column (the
                // margins of epigraph's minipage, set in the head).
                if c.left >= left - 0.5 && c.right <= right + 0.5 {
                    c.margin_left += c.left - left;
                    c.margin_right += right - c.right;
                    (c.left, c.right) = (left, right);
                }
            }
        }
        k = end;
    }
}

/// The pages that are pages in Writer too, those that start a page (the
/// first, or after one TeX ended early) and end early (`\newpage`, the
/// last page): their spaces are TeX's whole, `\vfill`'s and
/// `\vspace*{\fill}`'s at the top included (`tops`: the pages' text
/// blocks' tops and bottoms, and their last baselines). A title page's
/// parts are where TeX put them, and so is text that
/// `\vspace*{\stretch{1}}` centres on its page.
///
/// Writer's page has less room than TeX's (its lines can be taller, its
/// foot takes a little more): the spaces added to a page whose last line
/// is less than [`STRETCH_ROOM`] of its height from the bottom are
/// shortened, in proportion, to leave that room.
fn stretch_pages(chunks: &mut [Chunk], tops: &[(f64, f64, Option<f64>)], columns: usize) {
    let mut k = 0;
    while k < chunks.len() {
        let page = chunks[k].page;
        let end = k + chunks[k..].iter().take_while(|c| c.page == page).count();
        let starts =
            k == 0 || chunks[k].page_break || matches!(chunks[k].role, Role::Heading(0, _));
        let ends = end == chunks.len()
            || chunks[end].page_break
            || matches!(chunks[end].role, Role::Heading(0, _));
        if columns == 1 && starts && ends {
            let before: Vec<f64> = chunks[k..end].iter().map(|c| c.space).collect();
            // (Not the notes that stay paragraphs, which TeX sets at the
            // foot.)
            for c in &mut chunks[k..end] {
                if c.role != Role::Class("Footnote") {
                    c.space = c.space.max(c.stretch);
                }
            }
            let t = page.checked_sub(1).and_then(|p| tops.get(p));
            if let Some(&(top, _, _)) = t
                && let Some(y) = chunks[k].y0
            {
                chunks[k].space = (y - top).max(0.0);
            }
            let added: f64 = chunks[k..end]
                .iter()
                .zip(&before)
                .map(|(c, b)| (c.space - b).max(0.0))
                .sum();
            if let Some(&(top, bottom, Some(last))) = t
                && added > 0.0
            {
                let room = STRETCH_ROOM * (bottom - top);
                let short = (room - (bottom - last)).clamp(0.0, added);
                let keep = 1.0 - short / added;
                for (c, b) in chunks[k..end].iter_mut().zip(&before) {
                    if c.space > *b {
                        c.space = b + (c.space - b) * keep;
                    }
                }
            }
        }
        k = end;
    }
}

/// The share of the text block's height that a page of stretched spaces
/// leaves below its last line (see [`stretch_pages`]).
const STRETCH_ROOM: f64 = 0.04;

/// The columns of the text: two where most paragraphs are about half
/// the text block wide.
fn columns(pages: &[PageData]) -> Columns {
    let (mut half, mut full) = (0usize, 0usize);
    let mut widths = Vec::new();
    let mut text_width = 0.0;
    for page in pages {
        let Some(b) = page.text_block else {
            continue;
        };
        text_width = b[2];
        page.root.each_node(&mut |n| {
            if n.role != "p" {
                return;
            }
            let Some(w) = n.num("W") else {
                return;
            };
            let chars: usize = n.runs().iter().map(|r| r.text.len()).sum();
            if w > 0.4 * b[2] && w < 0.55 * b[2] {
                half += chars;
                widths.push(w);
            } else if w > 0.9 * b[2] {
                full += chars;
            }
        });
    }
    if half > full {
        widths.sort_by(f64::total_cmp);
        let width = widths[widths.len() / 2];
        Columns {
            count: 2,
            width,
            gap: (text_width - 2.0 * width).max(0.0),
        }
    } else {
        Columns {
            count: 1,
            width: 0.0,
            gap: 0.0,
        }
    }
}

impl<'a> Flow<'a> {
    /// The paragraphs, pictures and loose text of `node`, in order;
    /// `loose`: the runs (and formulas) outside paragraphs so far.
    fn walk(
        &mut self,
        node: &'a Node,
        ctx: &mut Ctx,
        loose: &mut Vec<Part<'a>>,
        styles: &mut Styles,
    ) {
        for item in &node.items {
            match item {
                Item::Run(r) if r.taken => {
                    // The rest of a paragraph a page break interrupted.
                    if self.open.is_some() && ctx.class.is_none() && ctx.in_block(r.y) {
                        self.rest.push(Part::Run(r));
                    } else {
                        loose.push(Part::Run(r));
                    }
                }
                Item::Run(_) => {}
                Item::Image(i) => {
                    if self.open.is_some() {
                        self.rest.push(Part::Hole(Hole::Image(i)));
                        continue;
                    }
                    if ctx.cell.is_some() {
                        loose.push(Part::Hole(Hole::Image(i)));
                        continue;
                    }
                    self.loose(loose, ctx, styles);
                    let b = [i.x, i.y, i.x + i.width, i.y + i.height];
                    let xml = image_frame(i, i.y + i.height, styles);
                    self.picture(b, xml, String::new(), ctx);
                }
                Item::Node(n) if n.role == "p" => {
                    self.loose(loose, ctx, styles);
                    // (Not a part of a head or foot, fancyhdr's, before the
                    // rest of a paragraph a page break interrupted.)
                    if n.start == (0.0, 0.0) || ctx.in_block(n.start.1) {
                        self.end_rest(false, ctx, styles);
                    }
                    self.paragraph(n, ctx, styles);
                }
                Item::Node(n) if n.role == "fn" && !ctx.in_note => {
                    self.loose(loose, ctx, styles);
                    self.footnote(n, ctx, styles);
                }
                Item::Node(n) if n.role == "float" => {
                    self.loose(loose, ctx, styles);
                    self.float(n, ctx, styles);
                }
                Item::Node(n) if n.role == "table" => {
                    self.loose(loose, ctx, styles);
                    self.end_rest(false, ctx, styles);
                    self.table(n, ctx, styles);
                }
                Item::Node(n) if n.role == "bookmark" => {
                    self.loose(loose, ctx, styles);
                    if let Some(k) = n.mark.prop("K") {
                        // A label ends what it labels; hyperref's anchors
                        // (a heading's) start what follows. Neither goes
                        // between paragraphs, after a table.
                        let anchor = n.mark.prop("R") == Some("anchor");
                        let b = bookmark(k, anchor);
                        match self.chunks.last_mut() {
                            Some(c) if !anchor && c.role != Role::Table => c.xml.push_str(&b),
                            _ => self.pending.push_str(&b),
                        }
                    }
                }
                Item::Node(n) if n.role == "box" => {
                    self.loose(loose, ctx, styles);
                    self.end_rest(false, ctx, styles);
                    self.text_box(n, ctx, styles);
                }
                Item::Node(n) if n.role == "boxtitle" => {
                    self.loose(loose, ctx, styles);
                    let before = self.chunks.len();
                    self.walk(n, ctx, loose, styles);
                    self.loose(loose, ctx, styles);
                    for c in &mut self.chunks[before..] {
                        if c.frame.is_none() {
                            c.frame = Some((usize::MAX, true));
                        }
                    }
                }
                Item::Node(n) if n.role == "code" => {
                    // A verbatim line: a paragraph of its own.
                    self.loose(loose, ctx, styles);
                    let (class, code) = (ctx.class, ctx.code);
                    ctx.class = Some(PRE);
                    ctx.code = Some(n.start.0 + n.num("X").unwrap_or(0.0));
                    self.walk(n, ctx, loose, styles);
                    self.loose(loose, ctx, styles);
                    (ctx.class, ctx.code) = (class, code);
                }
                Item::Node(n) if CAPTURED.contains(&n.role.as_str()) => {
                    // Formulas in the rest of an interrupted paragraph, in
                    // text outside paragraphs (a cell's, a displayed
                    // alignment's), pictures in cells: in its lines.
                    if matches!(n.role.as_str(), "math" | "mathc") {
                        let to = if self.open.is_some() {
                            &mut self.rest
                        } else {
                            &mut *loose
                        };
                        formula(n, to);
                        continue;
                    }
                    if ctx.cell.is_some() && n.role == "picture" {
                        loose.push(Part::Hole(Hole::Region(n)));
                        continue;
                    }
                    self.loose(loose, ctx, styles);
                    self.end_rest(false, ctx, styles);
                    if n.role == "navigation" {
                        continue;
                    }
                    // The rules of running heads and feet stay out.
                    if n.mark.prop("Rule").is_some()
                        && hole_box(&Hole::Region(n), ctx).is_none_or(|b| {
                            b[3] < ctx.block[1] + 1.0 || b[1] > ctx.block[1] + ctx.block[3] - 1.0
                        })
                    {
                        continue;
                    }
                    // On the formula's baseline (a number on it after it).
                    let base = (n.start != (0.0, 0.0)).then_some(n.start.1);
                    if let Some((xml, b)) = region_frame(n, base, ctx, styles) {
                        self.picture(b, xml, alt(n), ctx);
                    }
                }
                Item::Node(n) => {
                    let class = ctx.class;
                    if let Some(c) = class_of(&n.role) {
                        self.loose(loose, ctx, styles);
                        ctx.class = Some(c);
                    }
                    self.walk(n, ctx, loose, styles);
                    if ctx.class != class {
                        self.loose(loose, ctx, styles);
                        ctx.class = class;
                    }
                }
            }
        }
    }

    /// The paragraph of sequence `node`.
    fn paragraph(&mut self, node: &'a Node, ctx: &mut Ctx, styles: &mut Styles) {
        if !self.done.insert((ctx.num, node.id)) {
            return;
        }
        let mut parts = Vec::new();
        let mut inner = Vec::new();
        let mut class = None;
        para_parts(node, &mut parts, &mut inner, &mut class, TEXT_NESTED);
        // A paragraph a page break interrupts (its sequence is closed at
        // the end of the page) holds the page's foot: its runs below the
        // text block are not the paragraph's (a page number is the foot's).
        if node.end == (0.0, 0.0) {
            let mut foot = Vec::new();
            parts.retain(|p| match p {
                Part::Run(r) if !ctx.in_block(r.y) => {
                    foot.push(Part::Run(r));
                    false
                }
                _ => true,
            });
            self.loose(&mut foot, ctx, styles);
        }
        // A paragraph above or below the text block (fancyhdr's parts of
        // a head or foot): the head's or foot's text and pictures.
        let (top, bottom) = (ctx.block[1], ctx.block[1] + ctx.block[3]);
        let outside = |p: &Part| match p {
            Part::Run(r) => !ctx.in_block(r.y),
            Part::Hole(h) => {
                hole_box(h, ctx).is_some_and(|b| b[3] < top + 1.0 || b[1] > bottom - 1.0)
            }
            Part::Label(_) => false,
        };
        if ctx.cell.is_none()
            && !ctx.in_note
            && ctx.float.is_none()
            && !parts.is_empty()
            && parts.iter().all(outside)
        {
            parts.retain(|p| match p {
                Part::Hole(h) => {
                    self.head_picture(h, ctx, styles);
                    false
                }
                _ => true,
            });
            self.loose(&mut parts, ctx, styles);
            return;
        }
        let Some(p) = Para::new(node, &parts, None, &ctx.page.regions) else {
            // Pictures only (a figure's): a paragraph of them.
            if parts.iter().any(|p| matches!(p, Part::Hole(_))) {
                let content = inline(&parts, None, false, ctx, styles);
                let width = node.num("W").unwrap_or(ctx.block[2]);
                let left = node.start.0 - node.num("M").unwrap_or(0.0);
                let first = content.first_x;
                let mut c = Chunk::new(
                    left,
                    Role::Body,
                    content,
                    self.cols_of(left, left + width, ctx),
                );
                c.align = align_of(node);
                // Where the first picture starts (after the indent, or a
                // stretched skip).
                if matches!(c.align, "justify" | "start")
                    && let Some(x) = first
                {
                    c.indent = (x - node.start.0).max(0.0);
                    c.margin_left = node.start.0 - left;
                }
                // The space above: from the last baseline to the pictures'
                // tops (a \bigskip between lines of pictures).
                if node.start != (0.0, 0.0) && c.tall > 0.0 {
                    c.space = self.space(node.start.1, c.tall, left);
                    self.last = Some((node.start.1, left));
                }
                c.right = left + width;
                self.push(c);
            }
            // Boxes of paragraphs side by side (minipages, subfigures): a
            // table.
            if !parts
                .iter()
                .any(|p| matches!(p, Part::Run(_) | Part::Hole(_)))
                && self.side_by_side(node, &inner, ctx, styles)
            {
                return;
            }
            self.inner(inner, ctx, styles);
            return;
        };
        let mut p = p;
        // A picture as the label: an image bullet.
        if let (Some((id, _)), true) = (p.label_pic, p.label.is_empty())
            && let Some((name, data, b)) = region_picture(&mut ctx.svg, ctx.page, ctx.num, id)
        {
            styles.files.push((name.clone(), "image/svg+xml", data));
            p.bullet = Some((name, b));
        }
        let mut content = inline(&parts, Some(&p), false, ctx, styles);
        // A line of LaTeX's verbatim: its indent as spaces.
        let code = node.mark.prop("C").is_some();
        if code {
            lead_spaces(&mut content, &parts, p.lines[0].x0() - p.l);
        }
        content.xml.insert_str(0, &bookmarks(node));
        let role = match (node.num("H"), node.num("N")) {
            (Some(h), Some(n)) => Role::Heading(h as i64, n as i64),
            _ if code => Role::Class(PRE),
            _ => match ctx.class.or_else(|| class_in(node)) {
                Some(c) => Role::Class(c),
                None if node.mark.prop("E") == Some("abstract") => Role::Class("Abstract"),
                None => match node.mark.prop("T") {
                    Some(t) => Role::Contents(contents_level(t)),
                    None => Role::Body,
                },
            },
        };
        let width = node.num("W").unwrap_or(ctx.block[2]);
        let left = p.l - p.margin;
        let b = node.num("B").unwrap_or(0.0);
        let align = align_of(node);
        let mut c = Chunk::new(
            left,
            role,
            content,
            if self.columns.count > 1 && width < 0.6 * ctx.block[2] {
                self.columns.count
            } else {
                1
            },
        );
        c.align = if code { "start" } else { align };
        c.margin_left = p.l - left;
        if matches!(align, "justify" | "start") && !code {
            c.indent = p.lines[0].x0() - p.l;
        }
        // The right edge of the box: from the paragraph's end mark, or for
        // a justified paragraph a page break interrupts (no end mark on
        // this page), from its lines, all full ones (issue #20).
        let r = if node.end != (0.0, 0.0) {
            Some(p.r)
        } else if align == "justify" && p.lines.len() > 1 {
            p.lines.iter().map(|l| l.x1()).reduce(f64::max)
        } else {
            None
        };
        if let Some(r) = r
            && r <= left + width + 1.0
        {
            c.margin_right = (left + width - r).max(0.0);
        }
        c.line = b;
        c.space = self.space(p.first_y(), b, left);
        self.last = Some((p.last_y(), left));
        // A page break interrupts the paragraph: the support code's
        // sequence is closed at the end of the page.
        let open = node.end == (0.0, 0.0);
        c.para = Some(p);
        c.right = left + width;
        self.push(c);
        if open {
            self.open = Some(self.chunks.len() - 1);
        }
        self.inner(inner, ctx, styles);
    }

    /// The boxes of paragraphs side by side in a line of paragraph
    /// `node` (minipages, subfigures: `inner`'s paragraphs, each box a
    /// vertical list of its own, `V`), as a table without borders of a
    /// row, a cell for each box and an empty one for each gap between
    /// them; whether they were.
    fn side_by_side(
        &mut self,
        node: &'a Node,
        inner: &[Block<'a>],
        ctx: &mut Ctx,
        styles: &mut Styles,
    ) -> bool {
        // The boxes: their paragraphs (of a vertical list, or within its
        // edges: a caption's), left and right edges, first and last
        // baselines.
        struct SideBox<'n> {
            list: f64,
            paras: Vec<&'n Node>,
            x: (f64, f64),
            y: (f64, f64),
        }
        let mut boxes: Vec<SideBox> = Vec::new();
        for b in inner {
            match b {
                Block::Para { node: n, .. } => {
                    let (Some(v), Some(w)) = (n.num("V"), n.num("W")) else {
                        return false;
                    };
                    let (x0, y) = n.start;
                    let y1 = n.end.1.max(y);
                    let within =
                        |b: &SideBox| b.list == v || (x0 > b.x.0 - 1.0 && x0 + w < b.x.1 + 1.0);
                    match boxes.iter_mut().find(|b| within(b)) {
                        Some(b) => {
                            b.paras.push(n);
                            b.x = (b.x.0.min(x0), b.x.1.max(x0 + w));
                            b.y = (b.y.0.min(y), b.y.1.max(y1));
                        }
                        None => boxes.push(SideBox {
                            list: v,
                            paras: vec![n],
                            x: (x0, x0 + w),
                            y: (y, y1),
                        }),
                    }
                }
                Block::Region(_) | Block::Image(_) => {}
                _ => return false,
            }
        }
        if boxes.len() < 2
            || ctx.cell.is_some()
            || boxes.windows(2).any(|w| w[1].x.0 < w[0].x.1 - 1.0)
            || boxes
                .iter()
                .any(|b| b.y.0 > boxes[0].y.1 || b.y.1 < boxes[0].y.0)
        {
            return false;
        }
        // The columns: a box's width, then the gap to the next.
        let mut widths = Vec::new();
        for (k, b) in boxes.iter().enumerate() {
            if k > 0 {
                widths.push((b.x.0 - boxes[k - 1].x.1).max(0.0));
            }
            widths.push(b.x.1 - b.x.0);
        }
        let x0 = boxes[0].x.0;
        let width: f64 = widths.iter().sum();
        let (left, col) = self.column_of(x0, x0 + width, ctx);
        // Above it, the space from the last baseline to the boxes' first
        // line (its height: the tallest first line's, a picture's).
        let first = boxes.iter().map(|b| b.y.0).fold(f64::MAX, f64::min);
        let mut line = node.num("B").unwrap_or(12.0);
        for r in &ctx.page.regions {
            if r.1[0] <= r.1[2]
                && (r.1[3] - first).abs() < 1.5
                && r.1[0] >= x0 - 1.0
                && r.1[2] <= x0 + width + 1.0
            {
                line = line.max(r.1[3] - r.1[1]);
            }
        }
        let space = self.space(first, line, left);
        let saved = (
            std::mem::take(&mut self.chunks),
            self.open.take(),
            self.last.take(),
            std::mem::take(&mut self.rest),
        );
        let top = boxes.iter().all(|b| (b.y.0 - first).abs() < 1.0);
        let cell_style = styles.cells.get(format!(
            "<style:table-cell-properties fo:padding=\"0pt\" fo:border=\"none\" style:vertical-align=\"{}\"/>",
            if top { "top" } else { "middle" }
        ));
        let mut row = String::from("<table:table-row>");
        for (k, b) in boxes.iter().enumerate() {
            if k > 0 {
                let _ = write!(
                    row,
                    "<table:table-cell table:style-name=\"{cell_style}\" office:value-type=\"string\"><text:p/></table:table-cell>"
                );
            }
            let cell = ctx.cell.replace(b.x);
            for n in &b.paras {
                self.paragraph(n, ctx, styles);
            }
            ctx.cell = cell;
            let mut chunks = std::mem::take(&mut self.chunks);
            if let Some(c) = chunks.first_mut() {
                c.space = 0.0;
            }
            for ch in &mut chunks {
                (ch.cols, ch.page_break, ch.right_page) = (1, false, false);
            }
            let body = render(&mut chunks, 1, styles, None, &self.frames);
            self.last = None;
            let _ = write!(
                row,
                "<table:table-cell table:style-name=\"{cell_style}\" office:value-type=\"string\">{}</table:table-cell>",
                if body.trim().is_empty() {
                    "<text:p/>"
                } else {
                    body.trim_end()
                }
            );
        }
        row.push_str("</table:table-row>");
        (self.chunks, self.open, self.last, self.rest) = saved;
        let style = styles.tables.get(format!(
            "<style:table-properties style:width=\"{}\" table:align=\"left\" fo:margin-left=\"{}\" fo:margin-top=\"{}\" fo:margin-bottom=\"0pt\"{}/>",
            pt(width),
            pt((x0 - left).max(0.0)),
            pt(space),
            if ctx.float.is_some() {
                " fo:keep-with-next=\"always\""
            } else {
                ""
            }
        ));
        self.tables += 1;
        let mut xml = format!(
            "<table:table table:name=\"Table{}\" table:style-name=\"{style}\">",
            self.tables
        );
        for w in &widths {
            let style = styles.columns.get(format!(
                "<style:table-column-properties style:column-width=\"{}\"/>",
                pt(*w)
            ));
            let _ = write!(xml, "<table:table-column table:style-name=\"{style}\"/>");
        }
        xml.push_str(&row);
        xml.push_str("</table:table>");
        let mut c = Chunk::new(
            left,
            Role::Table,
            Content {
                xml,
                ..Content::default()
            },
            self.cols_of(x0, x0 + width, ctx),
        );
        c.right = left + col;
        self.push(c);
        let last = boxes.iter().map(|b| b.y.1).fold(f64::MIN, f64::max);
        self.last = Some((last, left));
        true
    }

    /// What is in a paragraph's lines that is not its text: paragraphs
    /// in boxes, what TeX put in it from elsewhere.
    fn inner(&mut self, inner: Vec<Block<'a>>, ctx: &mut Ctx, styles: &mut Styles) {
        for b in inner {
            match b {
                Block::Para { node, .. } => self.paragraph(node, ctx, styles),
                Block::Nested(n) if n.role == "fn" => self.footnote(n, ctx, styles),
                Block::Nested(n) if n.role == "float" => self.float(n, ctx, styles),
                Block::Nested(n) if n.role == "table" => self.table(n, ctx, styles),
                Block::Nested(n) if n.role == "box" => self.text_box(n, ctx, styles),
                Block::Nested(n) => {
                    let mut loose = Vec::new();
                    self.walk(n, ctx, &mut loose, styles);
                    self.loose(&mut loose, ctx, styles);
                }
                _ => {}
            }
        }
    }

    /// A box of text (tcolorbox's, sequence `node`): its paragraphs, in
    /// its frame ([`BoxFrame`]), their margins from the box's text.
    fn text_box(&mut self, node: &'a Node, ctx: &mut Ctx, styles: &mut Styles) {
        let (left, width) = self.column_of(
            node.start.0,
            node.start.0 + node.num("W").unwrap_or(0.0),
            ctx,
        );
        let frame = BoxFrame::of(node, left, width);
        let (l, r) = frame.inner(left, width);
        // The space above: from the last baseline to the box's top.
        let prev = self.last;
        let top = node.start.1 - node.num("H").unwrap_or(0.0);
        let before = self.chunks.len();
        let mut loose = Vec::new();
        self.walk(node, ctx, &mut loose, styles);
        self.loose(&mut loose, ctx, styles);
        let k = self.frames.len();
        let mut first = true;
        for c in &mut self.chunks[before..] {
            match c.frame {
                // A box in the box: its own frame.
                Some((f, _)) if f != usize::MAX => continue,
                Some((_, title)) => c.frame = Some((k, title)),
                None => c.frame = Some((k, false)),
            }
            // Its margins from the box's text (a verbatim line's and a
            // paragraph's in a box of its own are from their column).
            let x0 = c.left + c.margin_left;
            let x1 = c.right - c.margin_right;
            c.left = l;
            c.right = r;
            c.margin_left = (x0 - l).max(0.0);
            c.margin_right = (r - x1).max(0.0);
            if first {
                let size = c.line.max(10.0);
                c.space = match prev {
                    Some((y, _)) if top > y => (top - y - 0.3 * size).clamp(0.0, 2.0 * size),
                    // At the top of a page, the box's space above (TeX
                    // dropped it).
                    _ => 0.5 * size,
                };
                first = false;
            }
        }
        self.frames.push(frame);
        // What follows is spaced from the box's foot (as from a baseline
        // a line's ascent above it, which the next line's spacing counts).
        if node.start != (0.0, 0.0) && self.chunks.len() > before {
            self.last = Some((node.start.1 - 4.0, left));
        }
    }

    /// The text of a footnote: its paragraphs, apart.
    fn footnote(&mut self, node: &'a Node, ctx: &mut Ctx, styles: &mut Styles) {
        // Its mark: the first in the text with the label of the mark in
        // it, not taken yet.
        let mut label = None;
        node.each_node(&mut |n| {
            if label.is_none() && n.role == "fnmark" {
                label = Some(mark_label(&alt(n)));
            }
        });
        // A text that sets its label without LaTeX's `\@makefnmark`
        // (babel-french's `1. Text`): the first mark not taken yet whose
        // label starts the text, which loses it.
        let text = alt(node);
        let text = text.trim_start();
        let unlabelled = label.is_none();
        // (`\thanks`'s notes, of `\maketitle`'s own `\@makefntext`,
        // start with their label, raised, without a space after it.)
        let thanks = node.mark.prop("K") == Some("thanks");
        let mark = self
            .marks
            .iter()
            .chain(&ctx.marks)
            .enumerate()
            .position(|(k, m)| {
                !self.notes.contains_key(&k)
                    && match &label {
                        Some(l) => m.label == *l,
                        None => {
                            !m.label.is_empty()
                                && text.strip_prefix(m.label.as_str()).is_some_and(|t| {
                                    thanks
                                        || t.starts_with(|c: char| {
                                            c == '.' || c == ')' || c.is_whitespace()
                                        })
                                })
                        }
                    }
            });
        let Some(mark) = mark else {
            // None: paragraphs where it is (after an interrupted
            // paragraph, which goes on after them).
            let (open, last) = (self.open.take(), self.last.take());
            let rest = std::mem::take(&mut self.rest);
            let mut loose = Vec::new();
            let class = ctx.class.replace("Footnote");
            ctx.in_note = true;
            self.walk(node, ctx, &mut loose, styles);
            self.loose(&mut loose, ctx, styles);
            (ctx.in_note, ctx.class) = (false, class);
            if open.is_some() {
                (self.open, self.last, self.rest) = (open, last, rest);
            }
            return;
        };
        let chunks = std::mem::take(&mut self.chunks);
        let (open, last) = (self.open.take(), self.last.take());
        let rest = std::mem::take(&mut self.rest);
        ctx.in_note = true;
        let mut loose = Vec::new();
        self.walk(node, ctx, &mut loose, styles);
        self.loose(&mut loose, ctx, styles);
        ctx.in_note = false;
        let mut note = std::mem::replace(&mut self.chunks, chunks);
        (self.open, self.last, self.rest) = (open, last, rest);
        // (The paragraphs keep TeX's first lines' indents: the first's is
        // that of the mark, which is Writer's citation.)
        for c in &mut note {
            c.role = Role::Class("Footnote");
            (c.margin_left, c.space, c.cols) = (0.0, 0.0, 1);
        }
        if !unlabelled && self.raised_numbers.is_none() {
            self.raised_numbers = raised_mark(node, styles);
        }
        if unlabelled
            && let Some(c) = note.first_mut()
            && let Some(l) = self.marks.iter().chain(&ctx.marks).nth(mark)
        {
            // The number is the note's citation, full size and followed by
            // a full stop, where the text's number is (indented).
            c.xml = strip_label(&c.xml, &l.label);
            if !thanks
                && self.own_numbers.is_none()
                && let Some(r) = node.runs().into_iter().find(|r| r.taken)
            {
                let face = styles.fonts.get(&r.font);
                self.own_numbers = Some(text_props(face, r.size, r.color, 0.0, false));
            }
        }
        let xml = render(&mut note, 1, styles, None, &self.frames);
        self.notes.insert(mark, xml.trim_end().to_owned());
    }

    /// A float: its paragraphs (what it draws outside pictures a picture
    /// first) in a frame of its own.
    fn float(&mut self, node: &'a Node, ctx: &mut Ctx, styles: &mut Styles) {
        let chunks = std::mem::take(&mut self.chunks);
        let (open, last) = (self.open.take(), self.last.take());
        let rest = std::mem::take(&mut self.rest);
        let kind = node.mark.prop("K").unwrap_or("figure");
        let mut name: String = kind.chars().take(1).flat_map(char::to_uppercase).collect();
        name.extend(kind.chars().skip(1));
        if !self.sequences.contains(&name) {
            self.sequences.push(name);
        }
        let float = ctx.float.replace(kind.to_owned());
        let mut loose = Vec::new();
        self.walk(node, ctx, &mut loose, styles);
        self.loose(&mut loose, ctx, styles);
        ctx.float = float;
        let mut inner = std::mem::replace(&mut self.chunks, chunks);
        (self.open, self.last, self.rest) = (open, last, rest);
        let bbox = ctx
            .page
            .regions
            .iter()
            .find(|r| r.0 == node.id && r.1[0] <= r.1[2])
            .map(|r| r.1);
        if let Some((name, data, b)) = region_picture(&mut ctx.svg, ctx.page, ctx.num, node.id)
            && draws(&String::from_utf8_lossy(&data))
        {
            let xml = char_frame(&name, Some("image/svg+xml"), b, b[3], "");
            styles.files.push((name, "image/svg+xml", data));
            let mut c = Chunk::new(
                0.0,
                Role::Body,
                Content {
                    xml,
                    ..Content::default()
                },
                1,
            );
            c.align = "center";
            c.space = 6.0;
            inner.insert(0, c);
        }
        // As wide as its paragraphs (a column, or the text for `figure*`).
        let mut width = 0.0f64;
        node.each_node(&mut |n| {
            if n.role == "p" {
                width = width.max(n.num("W").unwrap_or(0.0));
            }
        });
        if width <= 0.0 {
            width = bbox.map_or(ctx.block[2], |b| b[2] - b[0]);
        }
        let left = node.start.0;
        let cols = self.cols_of(left, left + width, ctx);
        let n = inner.len();
        for (k, mut c) in inner.into_iter().enumerate() {
            if c.para.is_none() {
                (c.left, c.right) = (left, left + width);
            }
            c.cols = cols;
            c.keep = k + 1 < n;
            self.push(c);
        }
    }

    /// A tabular: a table, its columns from its cells' boxes.
    fn table(&mut self, node: &'a Node, ctx: &mut Ctx, styles: &mut Styles) {
        // Its rules are its cells' borders: what it draws outside pictures
        // is left out (not in a float's picture). A table in a box in a
        // paragraph's line (a minipage) is met twice: converted once.
        if !self.done.insert((ctx.num, node.id)) {
            return;
        }
        let Some(grid) = Grid::new(node) else {
            return;
        };
        // A tabular of one column without rules in a cell (makecell's
        // \makecell, \thead): lines of the cell.
        let ruled = |n: &Node| {
            ["T", "B", "L", "Rr"]
                .iter()
                .any(|k| n.num(k).unwrap_or(0.0) > 0.0)
        };
        if ctx.cell.is_some()
            && grid.widths.len() == 1
            && !grid
                .rows
                .iter()
                .any(|(r, cells)| ruled(r) || cells.iter().any(|c| ruled(c)))
        {
            for (_, cells) in &grid.rows {
                for c in cells {
                    let mut loose = Vec::new();
                    self.walk(c, ctx, &mut loose, styles);
                    self.loose(&mut loose, ctx, styles);
                }
            }
            let _ = cut_group(&mut ctx.svg, node.id);
            return;
        }
        // longtable's rows (each a table of its own): its caption, a
        // paragraph before the table; a head repeated on later pages left
        // out; a foot kept only where the table ends.
        let lt = node.mark.prop("LT").map(str::to_owned);
        let mut grid = grid;
        if let Some(id) = &lt {
            let mut caption = false;
            node.each_node(&mut |n| caption |= n.role == "caption");
            let same = self
                .longtable
                .as_ref()
                .is_some_and(|t| &t.id == id && t.chunk < self.chunks.len());
            if caption {
                if !same {
                    let float = ctx.float.replace("table".to_owned());
                    for (_, cells) in &grid.rows {
                        for c in cells {
                            let mut loose = Vec::new();
                            self.walk(c, ctx, &mut loose, styles);
                            self.loose(&mut loose, ctx, styles);
                        }
                    }
                    ctx.float = float;
                    if let Some(c) = self.chunks.last_mut() {
                        c.keep = true;
                    }
                }
                let _ = cut_group(&mut ctx.svg, node.id);
                return;
            }
            if let Some(t) = self.longtable.as_mut().filter(|_| same) {
                if node.num("Hd").is_some() && t.body {
                    let _ = cut_group(&mut ctx.svg, node.id);
                    return;
                }
                if t.widths.len() == grid.widths.len() {
                    for (a, b) in t.widths.iter_mut().zip(&grid.widths) {
                        *a = a.max(*b);
                    }
                    grid.widths.clone_from(&t.widths);
                }
            }
        }
        let widths = grid.widths.clone();
        let width: f64 = widths.iter().sum();
        let saved = (
            std::mem::take(&mut self.chunks),
            self.open.take(),
            self.last.take(),
            std::mem::take(&mut self.rest),
        );
        let xml = grid.rows_xml(|row, c, right| {
            // Paragraphs (p, m, b, X columns) between the cell's paddings
            // (\tabcolsep), as wide as TeX's. Text that is not in
            // paragraphs keeps the cell's width, placed by its alignment
            // and margins (Writer's words may be a little wider than
            // TeX's, and would be broken).
            let mut para = false;
            c.each_node(&mut |n| para |= n.role == "p");
            let (pl, pr) = if para {
                padding(c, right - c.start.0)
            } else {
                (0.0, 0.0)
            };
            // (tabularray's cells start at their content, `XL` after the
            // column's edge.)
            let xl = c.num("XL").unwrap_or(0.0).max(0.0);
            let cell = ctx.cell.replace((c.start.0 - xl + pl, right - xl - pr));
            let mut loose = Vec::new();
            self.walk(c, ctx, &mut loose, styles);
            self.loose(&mut loose, ctx, styles);
            ctx.cell = cell;
            let mut chunks = std::mem::take(&mut self.chunks);
            for ch in &mut chunks {
                (ch.space, ch.cols, ch.page_break, ch.right_page) = (0.0, 1, false, false);
            }
            let body = render(&mut chunks, 1, styles, None, &self.frames);
            self.last = None;
            let style = styles.cells.get(format!(
                "<style:table-cell-properties fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"{}\" fo:padding-right=\"{}\"{}{}{}/>",
                pt(pl),
                pt(pr),
                background(c),
                borders(row, c),
                // \multirow centres its content in the rows.
                if c.num("V").is_some_and(|v| v > 1.0) {
                    " style:vertical-align=\"middle\""
                } else {
                    ""
                }
            ));
            (style, body)
        });
        (self.chunks, self.open, self.last, self.rest) = saved;
        let _ = cut_group(&mut ctx.svg, node.id);
        // The rows at least as tall as TeX's (its strut, `\\[2pt]`).
        let mut rows = String::new();
        for (k, part) in xml.split("<table:table-row>").enumerate() {
            if k > 0 {
                match grid.rows.get(k - 1).and_then(|(r, _)| r.num("H")) {
                    Some(h) if h > 1.0 => {
                        let style = styles.rows.get(format!(
                            "<style:table-row-properties style:min-row-height=\"{}\"/>",
                            pt(h)
                        ));
                        let _ = write!(rows, "<table:table-row table:style-name=\"{style}\">");
                    }
                    _ => rows.push_str("<table:table-row>"),
                }
            }
            rows.push_str(part);
        }
        let xml = rows;
        // A longtable's rows after its first: in its table.
        if let Some(id) = &lt
            && let Some(t) = self.longtable.as_mut()
            && &t.id == id
            && t.chunk < self.chunks.len()
        {
            if node.num("Hd").is_some() {
                t.head.push_str(&xml);
            } else if node.num("Ft").is_some() {
                t.foot.push_str(&xml);
            } else {
                // The foot of a page the table goes on after.
                t.foot.clear();
                t.body = true;
                t.rows.push_str(&xml);
            }
            let xml = t.xml(styles);
            let c = &mut self.chunks[t.chunk];
            c.xml = xml;
            self.last = Some((node.end.1.max(node.start.1), c.left));
            return;
        }
        // Where it is: centred in its column, or from its left edge.
        // (Its first column's edge: a longtable's row is as wide as the
        // line, longtblr's box holds its caption.)
        let x0 = grid
            .rows
            .iter()
            .filter_map(|(_, cells)| cells.first())
            .map(|c| c.start.0 - c.num("XL").unwrap_or(0.0).max(0.0))
            .reduce(f64::min)
            .unwrap_or(node.start.0);
        let (left, col) = self.column_of(x0, x0 + width, ctx);
        let (l, r) = (x0 - left, left + col - x0 - width);
        let align = if (l - r).abs() < 3.0 {
            "table:align=\"center\"".to_owned()
        } else {
            format!("table:align=\"left\" fo:margin-left=\"{}\"", pt(l.max(0.0)))
        };
        let style = styles.tables.get(format!(
            "<style:table-properties style:width=\"{}\" {align} fo:margin-top=\"3pt\" fo:margin-bottom=\"3pt\"{}/>",
            pt(width),
            if ctx.float.is_some() {
                " fo:keep-with-next=\"always\""
            } else {
                ""
            }
        ));
        self.tables += 1;
        let mut table = Longtable {
            id: lt.clone().unwrap_or_default(),
            chunk: self.chunks.len(),
            open: format!(
                "<table:table table:name=\"Table{}\" table:style-name=\"{style}\">",
                self.tables
            ),
            widths,
            ..Longtable::default()
        };
        if node.num("Hd").is_some() {
            table.head = xml;
        } else if node.num("Ft").is_some() {
            table.foot = xml;
        } else {
            table.body = true;
            table.rows = xml;
        }
        let mut c = Chunk::new(
            left,
            Role::Table,
            Content {
                xml: table.xml(styles),
                ..Content::default()
            },
            self.cols_of(x0, x0 + width, ctx),
        );
        c.right = left + col;
        self.push(c);
        self.last = Some((node.end.1.max(node.start.1), left));
        if lt.is_some() {
            self.longtable = Some(table);
        }
    }

    /// The space above a paragraph whose first baseline is `y`, of line
    /// height `b`, in the column at `left`.
    /// The whole space, and the top of the first line (`y` less `b`), are
    /// kept for the paragraph (see [`stretch_pages`]).
    fn space(&mut self, y: f64, b: f64, left: f64) -> f64 {
        if let Some((last, _)) = self.last {
            self.gap = self.gap.max(y - last);
        }
        self.y0 = Some(y - b);
        match self.last {
            // At most a few lines (not `\vfill`'s).
            Some((last, l)) if (l - left).abs() < 1.0 && y > last => {
                let space = (y - last - b).max(0.0);
                self.stretch = Some(space);
                space.min(4.0 * b.max(10.0))
            }
            _ => 0.0,
        }
    }

    /// Ends the continuation of an interrupted paragraph; at the end of a
    /// page (`page_end`), it goes on if its last line does not end it.
    fn end_rest(&mut self, page_end: bool, ctx: &mut Ctx, styles: &mut Styles) {
        let Some(k) = self.open.take() else {
            return;
        };
        let rest = std::mem::take(&mut self.rest);
        let goes_on = rest.iter().rev().find_map(|p| match p {
            Part::Run(r) => Some(r.eol),
            _ => None,
        });
        if page_end && goes_on != Some(false) {
            self.open = Some(k);
        }
        if rest.is_empty() {
            return;
        }
        let content = inline(&rest, None, false, ctx, styles);
        let c = &mut self.chunks[k];
        c.xml.push_str(&content.xml);
        c.text.push_str(&content.text);
        let last = lines(&rest).last().map(|l| l.y());
        if let Some(y) = last {
            self.last = Some((y, c.left));
        }
    }

    /// The runs outside paragraphs (and the formulas in their lines): a
    /// paragraph a line, those in the text block only (not running heads
    /// and feet).
    fn loose(&mut self, loose: &mut Vec<Part<'a>>, ctx: &mut Ctx, styles: &mut Styles) {
        let boxes: Vec<Option<[f64; 4]>> = loose
            .iter()
            .map(|p| match p {
                Part::Run(r) => Some([r.x0, r.y - r.size * 0.7, r.x1, r.y]),
                Part::Hole(Hole::Image(i)) => Some([i.x, i.y, i.x + i.width, i.y + i.height]),
                Part::Hole(Hole::Math(n) | Hole::Region(n)) => ctx
                    .page
                    .regions
                    .iter()
                    .find(|r| r.0 == n.id && r.1[0] <= r.1[2])
                    .map(|r| r.1),
                Part::Label(_) => None,
            })
            .collect();
        // The text of the head and the foot (a page number just below
        // the block too), for the master page.
        let (top, bottom) = (ctx.block[1], ctx.block[1] + ctx.block[3]);
        for (p, b) in loose.iter().zip(&boxes) {
            if let (Part::Run(r), Some(b)) = (p, b)
                && ctx.cell.is_none()
                && (!ctx.in_block(r.y) || (b[3] > bottom + 2.0 && is_page_number(&r.text)))
            {
                self.outside.push(Outside {
                    page: ctx.num,
                    head: r.y < top,
                    run: Cow::Borrowed(r),
                    picture: None,
                    block: ctx.block,
                });
            }
        }
        let parts: Vec<(Part, [f64; 4])> = loose
            .drain(..)
            .zip(boxes)
            .filter_map(|(p, b)| Some((p, b?)))
            .filter(|(_, b)| ctx.in_block(b[3]))
            .collect();
        // The lines: the parts on a baseline (a formula's is where its
        // sequence starts), scripts with their line.
        let mut ys: Vec<f64> = Vec::new();
        let mut by_line: Vec<Vec<(Part, [f64; 4])>> = Vec::new();
        for (p, b) in parts {
            let (y, size) = match &p {
                Part::Run(r) => (r.y, r.size),
                Part::Hole(Hole::Math(n)) if n.start != (0.0, 0.0) => (n.start.1, 10.0),
                _ => (b[3], 10.0),
            };
            let near = |l: &f64| (l - y).abs() < 0.6 * size.max(6.0);
            match ys.iter().rposition(near) {
                Some(k) => by_line[k].push((p, b)),
                None => {
                    ys.push(y);
                    by_line.push(vec![(p, b)]);
                }
            }
        }
        for (k, line) in by_line.into_iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let x0 = line.iter().map(|(_, b)| b[0]).fold(f64::MAX, f64::min);
            let x1 = line.iter().map(|(_, b)| b[2]).fold(f64::MIN, f64::max);
            let y = ys[k];
            let size = line
                .iter()
                .find_map(|(p, _)| match p {
                    Part::Run(r) => Some(r.size),
                    _ => None,
                })
                .unwrap_or(10.0);
            let parts: Vec<Part> = line.into_iter().map(|(p, _)| p).collect();
            let mut content = inline(&parts, None, true, ctx, styles);
            let (left, width) = self.column_of(x0, x1, ctx);
            // A verbatim line: its indent as spaces, from where its text
            // starts.
            if let (Some(PRE), Some(start)) = (ctx.class, ctx.code) {
                lead_spaces(&mut content, &parts, x0 - start);
                let mut c = Chunk::new(left, Role::Class(PRE), content, self.cols_of(x0, x1, ctx));
                c.margin_left = (start - left).max(0.0);
                c.space = self.space(y, size * 1.2, left);
                c.right = left + width;
                self.last = Some((y, left));
                self.push(c);
                continue;
            }
            // A displayed formula's number: after it, at the column's right
            // edge, the formula centred.
            if self.last.is_some()
                && content.text.trim().chars().count() <= 8
                && let Some(c) = self.chunks.last_mut()
                && let Some(b) = c.bbox
                && y > b[1] - 2.0
                && y < b[3] + 4.0
                && x0 > b[2]
                && ctx.cell.is_none()
            {
                c.xml = format!("<text:tab/>{}<text:tab/>{}", c.xml, content.xml);
                c.text.push(' ');
                c.text.push_str(&content.text);
                c.align = "start";
                c.margin_left = 0.0;
                c.center_tab = Some((c.left + c.right) / 2.0);
                c.tabs.push((x0, x1, Leader::None));
                c.bbox = None;
                continue;
            }
            let mut c = Chunk::new(
                left,
                ctx.class.map_or(Role::Body, Role::Class),
                content,
                self.cols_of(x0, x1, ctx),
            );
            let (l, r) = (x0 - left, left + width - x1);
            if (l - r).abs() < 2.0 && l > 3.0 {
                c.align = "center";
            } else if r < l - 2.0 && (ctx.cell.is_some() || r < 3.0) {
                c.align = "end";
                c.margin_right = r.max(0.0);
            } else {
                c.margin_left = l.max(0.0);
            }
            c.space = self.space(y, size * 1.2, left);
            c.right = left + width;
            self.last = Some((y, left));
            self.push(c);
        }
    }

    /// A picture above or below the text block (fancyhdr's
    /// `\includegraphics`): a picture of the head or foot.
    fn head_picture(&mut self, h: &Hole, ctx: &mut Ctx, styles: &mut Styles) {
        let (name, mime, data, b, text) = match h {
            Hole::Image(i) => (
                styles.picture(&i.data, i.ext),
                if i.ext == "png" {
                    "image/png"
                } else {
                    "image/jpeg"
                },
                None,
                [i.x, i.y, i.x + i.width, i.y + i.height],
                format!("{}", i.data.len()),
            ),
            Hole::Math(n) | Hole::Region(n) => {
                let Some((name, data, b)) = region_picture(&mut ctx.svg, ctx.page, ctx.num, n.id)
                else {
                    return;
                };
                (name, "image/svg+xml", Some(data), b, alt(n))
            }
        };
        // The same picture on all pages: of the same size and text.
        let key = format!(
            "{:.0}x{:.0}:{}",
            b[2] - b[0],
            b[3] - b[1],
            text.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
        );
        let picture = HeadPicture {
            name,
            mime,
            data,
            b,
            alt: if matches!(h, Hole::Image(_)) {
                String::new()
            } else {
                text
            },
        };
        self.outside.push(Outside {
            page: ctx.num,
            head: b[3] < ctx.block[1] + 1.0,
            run: Cow::Owned(picture_run(&picture, &key)),
            picture: Some(picture),
            block: ctx.block,
        });
    }

    /// A picture of box `b` (an image, a displayed formula, a TikZ
    /// picture) in a paragraph of its own.
    fn picture(&mut self, b: [f64; 4], xml: String, text: String, ctx: &Ctx) {
        let (left, width) = self.column_of(b[0], b[2], ctx);
        let mut c = Chunk::new(
            left,
            ctx.class.map_or(Role::Body, Role::Class),
            Content {
                xml,
                text,
                ..Content::default()
            },
            self.cols_of(b[0], b[2], ctx),
        );
        let (l, r) = (b[0] - left, left + width - b[2]);
        if (l - r).abs() < 3.0 && l > 1.0 {
            c.align = "center";
        } else {
            c.margin_left = l.max(0.0);
        }
        c.space = self.space(b[3], b[3] - b[1], left);
        c.right = left + width;
        c.bbox = Some(b);
        self.last = Some((b[3], left));
        self.push(c);
    }

    /// Adds a paragraph, the first of a page after one TeX ended early
    /// (`\newpage`, a title page, a chapter's end) or after empty pages.
    fn push(&mut self, mut c: Chunk<'a>) {
        c.page_break = std::mem::take(&mut self.page_break) && !self.chunks.is_empty();
        c.right_page = std::mem::take(&mut self.right_page) && c.page_break;
        // The bookmarks waiting: in the next paragraph, not a table.
        if c.role != Role::Table {
            c.xml.insert_str(0, &std::mem::take(&mut self.pending));
        }
        c.page = self.page;
        c.stretch = self.stretch.take().unwrap_or(0.0);
        c.y0 = self.y0.take();
        self.chunks.push(c);
    }

    /// The column what spans `x0` to `x1` is in: its left edge and width
    /// (in a table, the cell's).
    fn column_of(&self, x0: f64, x1: f64, ctx: &Ctx) -> (f64, f64) {
        if let Some((l, r)) = ctx.cell {
            return (l, r - l);
        }
        let b = ctx.block;
        if self.cols_of(x0, x1, ctx) > 1 && (x0 + x1) / 2.0 > b[0] + b[2] / 2.0 {
            (b[0] + b[2] - self.columns.width, self.columns.width)
        } else if self.cols_of(x0, x1, ctx) > 1 {
            (b[0], self.columns.width)
        } else {
            (b[0], b[2])
        }
    }

    /// The columns of the section of what spans `x0` to `x1`: those of
    /// the text if it fits a column.
    fn cols_of(&self, x0: f64, x1: f64, ctx: &Ctx) -> usize {
        if ctx.cell.is_some() {
            return 1;
        }
        let b = ctx.block;
        let w = self.columns.width;
        let fits = |l: f64| x0 > l - 2.0 && x1 < l + w + 2.0;
        if self.columns.count > 1 && (fits(b[0]) || fits(b[0] + b[2] - w)) {
            self.columns.count
        } else {
            1
        }
    }

    /// The LaTeX level of the top headings.
    fn top(&self) -> i64 {
        self.chunks
            .iter()
            .filter_map(|c| match c.role {
                Role::Heading(l, _) => Some(l),
                _ => None,
            })
            .min()
            .unwrap_or(1)
    }

    /// The document's body; `labels`: the chapter heads whose labels are
    /// the outline numbering's.
    fn body(&mut self, styles: &mut Styles, labels: Option<&ChapterLabels>) -> String {
        let top = self.top();
        let mut out = render(&mut self.chunks, top, styles, labels, &self.frames);
        // The footnotes in their places.
        for (k, mark) in self.marks.iter().enumerate() {
            let note = match self.notes.get(&k) {
                Some(body) => {
                    let label = if mark.label.parse::<usize>().is_ok() {
                        String::new()
                    } else {
                        format!(" text:label=\"{}\"", escape(&mark.label))
                    };
                    format!(
                        "<text:note text:id=\"ftn{k}\" text:note-class=\"footnote\"><text:note-citation{label}>{}</text:note-citation><text:note-body>{body}</text:note-body></text:note>",
                        escape(&mark.label)
                    )
                }
                None => mark.xml.clone(),
            };
            out = out.replacen(&note_mark(k), &note, 1);
        }
        out
    }

    /// The styles of the sections of columns.
    fn section_styles(&self) -> String {
        if self.columns.count < 2 {
            return String::new();
        }
        let n = self.columns.count;
        format!(
            "<style:style style:name=\"Sect{n}\" style:family=\"section\"><style:section-properties text:dont-balance-text-columns=\"false\"><style:columns fo:column-count=\"{n}\" fo:column-gap=\"{}\"/></style:section-properties></style:style>\n",
            pt(self.columns.gap)
        )
    }
}

/// The previous piece of a paragraph's content.
struct Prev {
    /// Its line (see [`inline`]) and the line's baseline, its right edge
    /// and size.
    line: Option<(usize, f64)>,
    x1: f64,
    size: f64,
    /// Whether a line of the paragraph ends after it, and whether a space
    /// does.
    eol: bool,
    space: bool,
    /// The `\fbox` it is in (its sequence).
    frame: Option<usize>,
}

/// A paragraph's content being written.
#[derive(Default)]
struct Content {
    xml: String,
    text: String,
    prev: Option<Prev>,
    /// A drop cap: its lines, characters and the space after it, and its
    /// run and the size of the text.
    drop: Option<(usize, usize, f64)>,
    dropped: Option<(*const Run, f64)>,
    /// The height of the tallest picture.
    tall: f64,
    /// The tabs: where the text after them starts and ends, and the
    /// leaders that lead to them; the leaders that come next.
    tabs: Vec<(f64, f64, Leader)>,
    leader: Leader,
    /// Where its first piece starts, if a picture.
    first_x: Option<f64>,
}

impl Content {
    /// What separates a piece on line `line` starting at `x0` (of size
    /// `size`) from the previous one: nothing, a space, a tab (`tabs`,
    /// for wide spaces) or a line break (a box's lines in a line).
    fn separate(
        &mut self,
        line: Option<(usize, f64)>,
        x0: f64,
        size: f64,
        tabs: bool,
    ) -> &'static str {
        let Some(p) = &self.prev else {
            return "";
        };
        if p.eol {
            return "";
        }
        // Another line (not runs far apart on a baseline).
        if let (Some(a), Some(b)) = (line, p.line)
            && a.0 != b.0
            && ((a.1 - b.1).abs() > 0.5 * size.max(p.size) || x0 < p.x1 - 0.5 * size.max(p.size))
        {
            return "<text:line-break/>";
        }
        let gap = (x0 - p.x1) / size.max(p.size).max(1e-6);
        if gap > 2.0 || (tabs && gap > 1.0) {
            "<text:tab/>"
        } else if gap > 0.15 && !p.space {
            " "
        } else {
            ""
        }
    }

    /// Run `r` on line `line` of baseline `y`.
    fn run(
        &mut self,
        r: &Run,
        line: Option<(usize, f64)>,
        tabs: bool,
        ctx: &Ctx,
        styles: &mut Styles,
    ) {
        // A space for a wide skip in the run: the parts apart.
        let chars: Vec<char> = r.text.chars().collect();
        if let Some(i) = (1..chars.len().saturating_sub(1)).find(|&i| {
            chars[i] == ' '
                && r.char_x.len() == chars.len()
                && r.char_x[i + 1] - r.char_x[i] > 2.0 * r.size
        }) {
            let part = |a: usize, b: usize| Run {
                text: chars[a..b].iter().collect(),
                char_x: r.char_x[a..b].to_vec(),
                x0: r.char_x[a],
                x1: r.char_x.get(b).copied().unwrap_or(r.x1),
                eol: r.eol && b == chars.len(),
                hyphen: r.hyphen && b == chars.len(),
                ..r.clone()
            };
            self.run(&part(0, i), line, tabs, ctx, styles);
            self.run(&part(i + 1, chars.len()), line, tabs, ctx, styles);
            return;
        }
        // Leaders of dots (a table of contents'): a tab's.
        let t = r.text.trim();
        if t.len() > 4 && t.chars().all(|c| c == '.' || c == ' ') {
            self.leader = Leader::Dots;
            return;
        }
        let mut text = r.text.clone();
        // The characters added before the run's (a space), or taken.
        let mut prefix = 0isize;
        match self.separate(line, r.x0, r.size, tabs) {
            " " if !text.starts_with(' ') => {
                text.insert(0, ' ');
                prefix = 1;
            }
            " " => {}
            s => {
                if s == "<text:tab/>" {
                    self.tabs
                        .push((r.x0, r.x1, std::mem::take(&mut self.leader)));
                }
                self.xml.push_str(s);
            }
        }
        if self.xml.is_empty() {
            let t = text.trim_start();
            prefix -= (text.len() - t.len()) as isize;
            text = t.to_owned();
        }
        if r.hyphen {
            let t = text.trim_end();
            text = t
                .strip_suffix(['-', '\u{2010}', '\u{ad}'])
                .unwrap_or(t)
                .to_owned();
        } else if r.eol && !text.ends_with(' ') {
            text.push(' ');
        }
        let face = styles.fonts.get(&r.font);
        let (size, raise) = match self.dropped {
            Some((d, size)) if std::ptr::eq(d, r) => (size, 0.0),
            _ => (r.size, line.map_or(0.0, |l| l.1 - r.y)),
        };
        let mut props = text_props(face, size, r.color, raise, r.small_caps);
        if ctx.underlined.contains(&(r as *const Run)) {
            props.insert_str(
                props.len() - 2,
                " style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"",
            );
        }
        // An `\fbox`'s frame: a character border (LibreOffice's extension
        // of ODF's text properties), in the text's colour; its line at
        // least TeX's baselines apart, which Writer then widens for the
        // frame, as TeX does.
        if let Some(&(w, s, _)) = ctx.framed.get(&(r as *const Run)) {
            self.tall = self.tall.max(size + 2.0 * (w + s));
            props.insert_str(
                props.len() - 2,
                &format!(
                    " loext:border=\"{} solid {}\" loext:padding=\"{}\"",
                    pt(w),
                    crate::styles::hex(r.color),
                    pt(s)
                ),
            );
        }
        let style = styles.text.get(props);
        let link = ctx.refs.get(&(r as *const Run));
        // A reference's link, and an `\fbox`'s frame, start after the
        // space before it (not the spaces between the frame's words).
        let frame = ctx.framed.get(&(r as *const Run)).map(|f| f.2);
        let framed = frame.is_some();
        let opens = framed && self.prev.as_ref().is_none_or(|p| p.frame != frame);
        if (link.is_some() || opens) && prefix > 0 && text.starts_with(' ') {
            self.xml.push_str("<text:s/>");
            self.text.push(' ');
            text.remove(0);
            prefix -= 1;
        }
        // (The space after a framed line's end is outside the frame.)
        let after = framed && r.eol && !r.hyphen && text.len() > 1 && text.ends_with(' ');
        if after {
            text.pop();
        }
        let mut xml = match ctx.float.as_deref() {
            // A caption's number: a sequence's value.
            Some(float) if ctx.numbers.contains(&(r as *const Run)) => {
                sequence(r, &text, prefix, float, &style, ctx, styles)
            }
            _ => linked(r, &text, prefix, &style, &styles.links),
        };
        if let Some(k) = link {
            xml = format!(
                "<text:a xlink:type=\"simple\" xlink:href=\"#{}\">{xml}</text:a>",
                escape(k)
            );
        }
        if let Some(k) = ctx.formulas.get(&(r as *const Run)) {
            xml = format!("<text:span {FORMULA}=\"{k}\">{xml}</text:span>");
        }
        self.xml.push_str(&xml);
        self.text.push_str(&text);
        if after {
            self.xml.push_str("<text:s/>");
            self.text.push(' ');
            text.push(' ');
        }
        self.prev = Some(Prev {
            line,
            x1: r.x1,
            size: r.size,
            eol: r.eol,
            space: text.ends_with(' '),
            frame,
        });
    }

    /// The mark of footnote `id` (its sequence), ending at `x1`: where the
    /// footnote goes (nothing in a footnote's text).
    fn note(&mut self, id: usize, x1: f64, ctx: &mut Ctx, styles: &mut Styles) {
        if !ctx.in_note && ctx.last_mark != Some(id) {
            let k = ctx.marks_before + ctx.marks.len();
            self.xml.push_str(&note_mark(k));
            let label = ctx.note_label.get(&id).cloned().unwrap_or_default();
            let style = styles
                .text
                .get("<style:text-properties style:text-position=\"super 58%\"/>".into());
            let xml = format!(
                "<text:span text:style-name=\"{style}\">{}</text:span>",
                escape(&label)
            );
            ctx.marks.push(NoteMark { label, xml });
        }
        ctx.last_mark = Some(id);
        if let Some(p) = &mut self.prev {
            p.x1 = p.x1.max(x1);
        }
    }

    /// A picture (its frame) of box `b` on line `line`.
    fn picture(&mut self, xml: &str, b: [f64; 4], line: Option<(usize, f64)>, eol: bool) {
        let size = (b[3] - b[1]).max(1.0);
        self.tall = self.tall.max(size);
        if self.prev.is_none() && self.xml.is_empty() {
            self.first_x = Some(b[0]);
        }
        // The space before it measured in the text's sizes, not the
        // picture's (a stretched skip between pictures is a tab).
        let em = size.min(10.0);
        match self.separate(line, b[0], em, false) {
            " " => self.xml.push_str("<text:s/>"),
            "<text:tab/>" => {
                self.tabs
                    .push((b[0], b[2], std::mem::take(&mut self.leader)));
                self.xml.push_str("<text:tab/>");
            }
            s => self.xml.push_str(s),
        }
        self.xml.push_str(xml);
        self.prev = Some(Prev {
            line,
            x1: b[2],
            size: em,
            eol,
            space: false,
            frame: None,
        });
        if eol {
            self.xml.push_str("<text:s/>");
        }
    }
}

/// What leads to a tab stop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Leader {
    #[default]
    None,
    /// Dots (a table of contents').
    Dots,
    /// A rule (`\hrulefill`).
    Line,
}

/// The rules of leaders in `parts` (`\hrulefill`) that text follows on
/// their line: a tab's leader, which keeps the text at the line's end
/// where Writer's words are wider than TeX's.
fn leader_rules(parts: &[Part]) -> HashSet<usize> {
    let mut out = HashSet::new();
    for (k, p) in parts.iter().enumerate() {
        if let Part::Hole(Hole::Region(n)) = p
            && n.mark.prop("Leader").is_some()
            && parts[k + 1..].iter().any(
                |q| matches!(q, Part::Run(r) if (r.y - n.start.1).abs() < 1.0 && r.x0 > n.start.0),
            )
        {
            out.insert(n.id);
        }
    }
    out
}

/// The runs of `parts` that are leaders of dots, each dot a run of its
/// own (LaTeX's `\@dottedtocline` sets each in a formula): three or more
/// runs of one dot in a row, on one baseline, evenly spaced.
fn leader_dots(parts: &[Part]) -> HashSet<*const Run> {
    let mut out = HashSet::new();
    let mut row: Vec<&Run> = Vec::new();
    let mut flush = |row: &mut Vec<&Run>| {
        if row.len() >= 3 {
            out.extend(row.iter().map(|r| *r as *const Run));
        }
        row.clear();
    };
    for p in parts {
        let Part::Run(r) = p else {
            flush(&mut row);
            continue;
        };
        if r.text.trim() != "." {
            flush(&mut row);
            continue;
        }
        let even = match row[..] {
            [] => true,
            [a] => (r.y - a.y).abs() < 0.5 && r.x0 > a.x1,
            [.., a, b] => (r.y - b.y).abs() < 0.5 && ((r.x0 - b.x0) - (b.x0 - a.x0)).abs() < 0.5,
        };
        if !even {
            flush(&mut row);
        }
        row.push(r);
    }
    flush(&mut row);
    out
}

/// The rules of `parts` (marked `/Rule`) drawn across text of their
/// line, under it, through it or behind it (ulem's `\uline` and `\sout`,
/// `\colorbox`'s ground): not pictures of their own, which would move
/// the text.
fn rules_on_text(parts: &[Part], ctx: &Ctx) -> HashSet<usize> {
    let runs: Vec<&Run> = parts
        .iter()
        .filter_map(|p| match p {
            Part::Run(r) => Some(*r),
            _ => None,
        })
        .collect();
    parts
        .iter()
        .filter_map(|p| match p {
            Part::Hole(Hole::Region(n)) if n.mark.prop("Rule").is_some() => Some(*n),
            _ => None,
        })
        .filter(|n| {
            let Some(b) = hole_box(&Hole::Region(n), ctx) else {
                return false;
            };
            // Across a run, under it or behind it (`\colorbox`'s ground).
            let across = runs.iter().any(|r| {
                r.x0 < b[2] - 1.0
                    && r.x1 > b[0] + 1.0
                    && b[1] < r.y + 0.5 * r.size
                    && b[3] > r.y - r.size
            });
            // A thin rule from the end of a run to the start of the next
            // (under the space between two words).
            let near: Vec<&&Run> = runs
                .iter()
                .filter(|r| {
                    b[1] > r.y - r.size && b[3] < r.y + 0.5 * r.size && b[3] - b[1] < 0.3 * r.size
                })
                .collect();
            across
                || near.iter().any(|r| (r.x1 - b[0]).abs() < 1.5)
                    && near.iter().any(|r| (r.x0 - b[2]).abs() < 1.5)
        })
        .map(|n| n.id)
        .collect()
}

/// The content of the parts of a paragraph (`para`: the paragraph they
/// are of, whose label is left out), as XML and as text: lines joined,
/// the hyphens of hyphenations dropped, the lines of boxes in a line
/// broken, pictures in the lines; `tabs`: wide spaces are tabs (text
/// outside paragraphs).
fn inline(
    parts: &[Part],
    para: Option<&Para>,
    tabs: bool,
    ctx: &mut Ctx,
    styles: &mut Styles,
) -> Content {
    let ls = lines(parts);
    let mut line_of: HashMap<*const Run, (usize, f64)> = HashMap::new();
    for (k, l) in ls.iter().enumerate() {
        let y = l.y();
        for (r, _) in &l.runs {
            line_of.insert(*r as *const Run, (k, y));
        }
    }
    // The line of a picture: the one whose baseline is in it, nearest
    // to its middle.
    let line_at = |b: [f64; 4]| -> Option<(usize, f64)> {
        let mid = (b[1] + b[3]) / 2.0;
        ls.iter()
            .enumerate()
            .map(|(k, l)| (k, l.y()))
            .filter(|(_, y)| *y > b[1] - 1.0 && *y < b[3] + 1.0)
            .min_by(|a, b| (a.1 - mid).abs().total_cmp(&(b.1 - mid).abs()))
    };
    let label: HashSet<*const Run> = para
        .map(|p| p.label.iter().map(|r| *r as *const Run).collect())
        .unwrap_or_default();
    let label_pic = para.and_then(|p| p.label_pic.map(|l| l.0));
    let first = ls.first().map(|l| (0, l.y()));
    let dots = leader_dots(parts);
    let decorations = rules_on_text(parts, ctx);
    let lines_to_tabs = leader_rules(parts);
    let mut c = Content::default();
    // A drop cap: a first run of a letter or two much larger than the
    // next, lowered by some lines.
    let runs: Vec<&Run> = parts
        .iter()
        .filter_map(|p| match p {
            Part::Run(r) => Some(*r),
            _ => None,
        })
        .take(2)
        .collect();
    if let [r0, r1] = runs[..]
        && r0.size > 1.8 * r1.size
        && r0.text.trim().chars().count() <= 2
        && r0.y > r1.y + r1.size
    {
        let lines = ((r0.y - r1.y) / (r1.size * 1.2)).round() as usize + 1;
        c.drop = Some((
            lines,
            r0.text.trim().chars().count(),
            (r1.x0 - r0.x1).max(0.0),
        ));
        c.dropped = Some((r0 as *const Run, r1.size));
    }
    for part in parts {
        match part {
            Part::Run(r) if ctx.note_of_run.contains_key(&(*r as *const Run)) => {
                c.note(ctx.note_of_run[&(*r as *const Run)], r.x1, ctx, styles);
            }
            Part::Run(r) if dots.contains(&(*r as *const Run)) => c.leader = Leader::Dots,
            Part::Run(r) if !label.contains(&(*r as *const Run)) => {
                c.run(
                    r,
                    line_of.get(&(*r as *const Run)).copied(),
                    tabs,
                    ctx,
                    styles,
                );
            }
            Part::Run(_) => {}
            // A word as a label (description lists) is text.
            Part::Label(n) => {
                if para.is_some_and(|p| p.label.is_empty() && p.label_pic.is_none()) {
                    for r in n.runs().into_iter().filter(|r| r.taken) {
                        c.run(r, first, tabs, ctx, styles);
                    }
                }
            }
            Part::Hole(Hole::Math(n) | Hole::Region(n)) if ctx.note_of_node.contains_key(&n.id) => {
                let x1 = ctx
                    .page
                    .regions
                    .iter()
                    .find(|r| r.0 == n.id)
                    .map_or(0.0, |r| r.1[2]);
                c.note(ctx.note_of_node[&n.id], x1, ctx, styles);
            }
            Part::Hole(h) => {
                if label_pic.is_some() && h.region() == label_pic
                    || matches!(h, Hole::Region(n) if decorations.contains(&n.id))
                {
                    continue;
                }
                if let Hole::Region(n) = h
                    && lines_to_tabs.contains(&n.id)
                {
                    c.leader = Leader::Line;
                    continue;
                }
                let (xml, b, eol, line) = match h {
                    Hole::Image(i) => {
                        let b = [i.x, i.y, i.x + i.width, i.y + i.height];
                        let line = line_at(b);
                        let base = line.map_or(b[3], |l| l.1);
                        (image_frame(i, base, styles), b, false, line)
                    }
                    Hole::Math(n) | Hole::Region(n) => {
                        let Some(b) = ctx
                            .page
                            .regions
                            .iter()
                            .find(|r| r.0 == n.id && r.1[0] <= r.1[2])
                            .map(|r| r.1)
                        else {
                            continue;
                        };
                        // A formula's line: that of the baseline it starts
                        // on.
                        let line = ls
                            .iter()
                            .enumerate()
                            .map(|(k, l)| (k, l.y()))
                            .filter(|(_, y)| n.start != (0.0, 0.0) && (y - n.start.1).abs() < 2.0)
                            .min_by(|a, c| {
                                (a.1 - n.start.1).abs().total_cmp(&(c.1 - n.start.1).abs())
                            })
                            .or_else(|| line_at(b));
                        let Some((xml, b)) = region_frame(n, line.map(|l| l.1), ctx, styles) else {
                            continue;
                        };
                        (xml, b, n.eol, line)
                    }
                };
                c.picture(&xml, b, line, eol);
                c.text.push_str(&match h {
                    Hole::Math(n) | Hole::Region(n) => alt(n),
                    Hole::Image(_) => String::new(),
                });
            }
        }
    }
    c
}

/// Text `text` of run `r` (see [`linked`]), a caption's number in a
/// float of type `float`: the number a sequence's value (`Figure 1`,
/// `TABLE I`), for Writer to number the floats.
fn sequence(
    r: &Run,
    text: &str,
    prefix: isize,
    float: &str,
    style: &str,
    ctx: &Ctx,
    styles: &mut Styles,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    // The last word: arabic or roman.
    let end = chars
        .iter()
        .rposition(|c| c.is_alphanumeric())
        .map_or(0, |e| e + 1);
    let start = chars[..end]
        .iter()
        .rposition(|c| !c.is_alphanumeric())
        .map_or(0, |s| s + 1);
    let num: String = chars[start..end].iter().collect();
    let format = if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
        "1"
    } else if !num.is_empty() && num.chars().all(|c| "IVXLC".contains(c)) {
        "I"
    } else if !num.is_empty() && num.chars().all(|c| "ivxlc".contains(c)) {
        "i"
    } else {
        return linked(r, text, prefix, style, &styles.links);
    };
    // Numbers of chapters' floats (`2.1`) are left alone.
    if start > 0 && chars[start - 1] == '.' {
        return linked(r, text, prefix, style, &styles.links);
    }
    let mut name: String = float.chars().take(1).flat_map(char::to_uppercase).collect();
    name.extend(float.chars().skip(1));
    let before: String = chars[..start].iter().collect();
    let after: String = chars[end..].iter().collect();
    let mut out = String::new();
    if !before.is_empty() {
        out.push_str(&linked(r, &before, prefix, style, &styles.links));
    }
    let _ = write!(
        out,
        "<text:span text:style-name=\"{style}\"><text:sequence text:ref-name=\"ref{name}{}_{}\" text:name=\"{name}\" text:formula=\"ooow:{name}+1\" style:num-format=\"{format}\">{num}</text:sequence></text:span>",
        ctx.num,
        r.x0.round() as i64
    );
    if !after.is_empty() {
        let _ = write!(
            out,
            "<text:span text:style-name=\"{style}\">{}</text:span>",
            text_content(&after)
        );
    }
    out
}

/// A picture anchored as a character: file `name` (of media type `mime`
/// if not an image file's), its box `b` and the baseline of its line.
/// Spaces at the start of `content` (a verbatim line's) for the space
/// `indent` before its text, in characters of the line's first run.
fn lead_spaces(content: &mut Content, parts: &[Part], indent: f64) {
    let Some(width) = parts.iter().find_map(|p| match p {
        Part::Run(r) if !r.text.is_empty() => Some((r.x1 - r.x0) / r.text.chars().count() as f64),
        _ => None,
    }) else {
        return;
    };
    let n = (indent / width.max(0.1)).round();
    if n >= 1.0 {
        let n = n as usize;
        // In the first span (the line's font).
        let at = if content.xml.starts_with("<text:span ") {
            content.xml.find('>').map_or(0, |e| e + 1)
        } else {
            0
        };
        content
            .xml
            .insert_str(at, &format!("<text:s text:c=\"{n}\"/>"));
        content.text.insert_str(0, &" ".repeat(n));
    }
}

fn char_frame(name: &str, mime: Option<&str>, b: [f64; 4], baseline: f64, alt: &str) -> String {
    let mime = mime.map_or(String::new(), |m| format!(" draw:mime-type=\"{m}\""));
    let title = if alt.is_empty() {
        String::new()
    } else {
        format!("<svg:title>{}</svg:title>", escape(alt))
    };
    format!(
        "<draw:frame draw:style-name=\"grChar\" text:anchor-type=\"as-char\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\" draw:z-index=\"0\"><draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"{mime}/>{title}</draw:frame>",
        pt(b[1] - baseline),
        pt(b[2] - b[0]),
        pt(b[3] - b[1]),
        escape(name)
    )
}

/// An image in a line of baseline `baseline`.
fn image_frame(i: &crate::collect::Picture, baseline: f64, styles: &mut Styles) -> String {
    let name = styles.picture(&i.data, i.ext);
    char_frame(
        &name,
        None,
        [i.x, i.y, i.x + i.width, i.y + i.height],
        baseline,
        "",
    )
}

/// The box of a picture in a line.
fn hole_box(h: &Hole, ctx: &Ctx) -> Option<[f64; 4]> {
    match h {
        Hole::Image(i) => Some([i.x, i.y, i.x + i.width, i.y + i.height]),
        Hole::Math(n) | Hole::Region(n) => ctx
            .page
            .regions
            .iter()
            .find(|r| r.0 == n.id && r.1[0] <= r.1[2])
            .map(|r| r.1),
    }
}

/// The sequence `n` drawn as a picture of its own, in a line of baseline
/// `baseline` (or on its own): the frame and its box.
fn region_frame(
    n: &Node,
    baseline: Option<f64>,
    ctx: &mut Ctx,
    styles: &mut Styles,
) -> Option<(String, [f64; 4])> {
    let (name, data, b) = region_picture(&mut ctx.svg, ctx.page, ctx.num, n.id)?;
    // A rule keeps its place above or below its line's baseline (`\rule`
    // raised by its first argument).
    let rule = n.mark.prop("Rule").is_some();
    let base = baseline
        .filter(|y| rule || (*y > b[1] && *y <= b[3]))
        .unwrap_or(b[3]);
    let mut xml = char_frame(&name, Some("image/svg+xml"), b, base, &alt(n));
    if let Some(k) = formula_of(n, ctx.num, styles) {
        xml.insert_str("<draw:frame".len(), &format!(" {FORMULA}=\"{k}\""));
    }
    styles.files.push((name, "image/svg+xml", data));
    Some((xml, b))
}

/// A formula in text outside paragraphs: its text, and its picture if not
/// all of it is text.
fn formula<'a>(n: &'a Node, to: &mut Vec<Part<'a>>) {
    let runs = n.runs();
    if n.role == "math" {
        to.extend(runs.iter().filter(|r| r.taken).map(|r| Part::Run(r)));
        if runs.iter().all(|r| r.taken) {
            return;
        }
    }
    to.push(Part::Hole(Hole::Math(n)));
}

/// Bookmarks for the labels in paragraph `node` (not in what TeX put in
/// it from elsewhere).
/// The bookmark of name `k`: a label's, or an anchor of hyperref's
/// (marked for [`unique_bookmarks`], which keeps it only if a link goes
/// there).
fn bookmark(k: &str, anchor: bool) -> String {
    let mark = if anchor { ANCHOR } else { "" };
    format!("<text:bookmark text:name=\"{}\"{mark}/>", escape(k))
}

/// The bookmarks in `xml`.
fn bookmarks_in(xml: &str) -> String {
    let mut out = String::new();
    for (i, _) in xml.match_indices("<text:bookmark ") {
        if let Some(e) = xml[i..].find("/>") {
            out.push_str(&xml[i..i + e + 2]);
        }
    }
    out
}

/// The start of the name of a bookmark that tells [`crate::flow`] the
/// master page and page number a paragraph starts (`retex-page:N:Master:12`).
pub const PAGE_START: &str = "retex-page:";

/// The mark of an anchor's bookmark until [`unique_bookmarks`].
const ANCHOR: &str = " retex-anchor";

/// `body` with each bookmark name once, at its first place (hyperref may
/// set an anchor twice, and a name that is not unique is not a valid
/// target), and hyperref's anchors only where a link goes: a list item,
/// a page and an equation have one each.
fn unique_bookmarks(body: &str) -> String {
    const OPEN: &str = "<text:bookmark text:name=\"";
    let targets: HashSet<&str> = body
        .split("xlink:href=\"#")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .collect();
    let mut seen = HashSet::new();
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(i) = rest.find(OPEN) {
        let after = &rest[i + OPEN.len()..];
        let Some(end) = after.find('"') else {
            break;
        };
        let name = &after[..end];
        let tail = &after[end + 1..];
        let (anchor, close) = match tail.strip_prefix(ANCHOR) {
            Some(t) => (true, t),
            None => (false, tail),
        };
        let Some(close) = close.strip_prefix("/>") else {
            break;
        };
        out.push_str(&rest[..i]);
        if (!anchor || targets.contains(name)) && seen.insert(name) {
            let _ = write!(out, "{OPEN}{name}\"/>");
        }
        rest = close;
    }
    out.push_str(rest);
    out
}

fn bookmarks(node: &Node) -> String {
    let mut out = String::new();
    for i in &node.items {
        if let Item::Node(n) = i {
            if n.role == "bookmark"
                && let Some(k) = n.mark.prop("K")
            {
                out.push_str(&bookmark(k, n.mark.prop("R") == Some("anchor")));
            } else if !TEXT_NESTED.contains(&n.role.as_str()) {
                out.push_str(&bookmarks(n));
            }
        }
    }
    out
}

/// The style of the text of a role in `node` (a title page's part).
fn class_in(node: &Node) -> Option<&'static str> {
    // Not the floats TeX put between the paragraph's lines (their
    // captions are not the paragraph's).
    if node.role == "float" {
        return None;
    }
    class_of(&node.role).or_else(|| {
        node.items.iter().find_map(|i| match i {
            Item::Node(n) => class_in(n),
            _ => None,
        })
    })
}

/// The default paragraph style: hyphenated in the document's language
/// (LaTeX's, English if not given).
fn language(name: Option<&str>) -> String {
    let lang = match name.unwrap_or("english") {
        "english" | "american" | "USenglish" | "usenglish" | "nohyphenation" => Some(("en", "US")),
        "british" | "UKenglish" | "ukenglish" | "australian" | "canadian" => Some(("en", "GB")),
        "german" | "ngerman" => Some(("de", "DE")),
        "austrian" | "naustrian" => Some(("de", "AT")),
        "swissgerman" | "nswissgerman" => Some(("de", "CH")),
        "french" | "francais" => Some(("fr", "FR")),
        "spanish" => Some(("es", "ES")),
        "italian" => Some(("it", "IT")),
        "dutch" => Some(("nl", "NL")),
        "portuguese" | "portuges" => Some(("pt", "PT")),
        "brazil" | "brazilian" => Some(("pt", "BR")),
        "russian" => Some(("ru", "RU")),
        "polish" => Some(("pl", "PL")),
        "swedish" => Some(("sv", "SE")),
        "danish" => Some(("da", "DK")),
        "finnish" => Some(("fi", "FI")),
        "czech" => Some(("cs", "CZ")),
        _ => None,
    };
    let props = match lang {
        Some((l, c)) => format!(
            "<style:text-properties fo:language=\"{l}\" fo:country=\"{c}\" fo:hyphenate=\"true\" fo:hyphenation-remain-char-count=\"2\" fo:hyphenation-push-char-count=\"2\"/>"
        ),
        None => String::new(),
    };
    format!(
        "<style:default-style style:family=\"paragraph\"><style:paragraph-properties style:writing-mode=\"page\"/>{props}</style:default-style>\n"
    )
}

/// The sequences that number captions: Writer's and those of the
/// document's floats.
fn sequence_decls(floats: &[String]) -> String {
    let mut names: Vec<String> = ["Illustration", "Table", "Text", "Drawing", "Figure"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    for f in floats {
        if !names.contains(f) {
            names.push(f.clone());
        }
    }
    let mut s = String::from("<text:sequence-decls>");
    for n in names {
        let _ = write!(
            s,
            "<text:sequence-decl text:display-outline-level=\"0\" text:name=\"{}\"/>",
            escape(&n)
        );
    }
    s.push_str("</text:sequence-decls>\n");
    s
}

/// The outline: headings without numbers of Writer's (their numbers are
/// LaTeX's, in their text), but for chapters with `labels`: theirs (the
/// label's words, the number, a new line).
fn outline_style(labels: Option<&ChapterLabels>) -> String {
    let mut s = String::from("<text:outline-style style:name=\"Outline\">");
    if let Some(l) = labels {
        // (Writer's line after the label: an extension of ODF.)
        let _ = write!(
            s,
            "<text:outline-level-style text:level=\"1\" style:num-format=\"1\" style:num-prefix=\"{} \" text:style-name=\"{LABEL_STYLE}\"><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\" text:label-followed-by=\"space\" loext:label-followed-by=\"newline\" fo:text-indent=\"0pt\" fo:margin-left=\"0pt\"/></style:list-level-properties></text:outline-level-style>",
            escape(&l.prefix)
        );
    }
    let from = if labels.is_some() { 2 } else { 1 };
    for l in from..=10 {
        let _ = write!(
            s,
            "<text:outline-level-style text:level=\"{l}\" style:num-format=\"\"/>"
        );
    }
    s.push_str("</text:outline-style>\n");
    s
}

/// The text style of the labels of chapter heads.
const LABEL_STYLE: &str = "Chapter_20_Label";

/// The chapter heads whose first paragraph is a label (`Chapter 1`,
/// book's and report's) that the outline numbering shows: the label's
/// words (`Chapter`), the heads (`n` of [`Role::Heading`]) and their
/// numbers, the label's text style.
struct ChapterLabels {
    prefix: String,
    heads: HashMap<i64, String>,
    style: String,
}

/// The paragraphs of the headings: the chunks of each (the paragraphs of
/// a chapter head make one).
fn heading_groups(chunks: &[Chunk]) -> Vec<(i64, i64, Vec<usize>)> {
    let mut groups: Vec<(i64, i64, Vec<usize>)> = Vec::new();
    for (k, c) in chunks.iter().enumerate() {
        if let Role::Heading(l, n) = c.role {
            match groups.last_mut() {
                Some((m, o, ks)) if (*m, *o) == (l, n) && ks.last() == Some(&(k - 1)) => {
                    ks.push(k);
                }
                _ => groups.push((l, n, vec![k])),
            }
        }
    }
    groups
}

/// The labels of the chapter heads, if the numbered ones have the same
/// words and are numbered from 1 (not appendices: their heads keep their
/// labels as text).
fn chapter_labels(chunks: &[Chunk], styles: &mut Styles) -> Option<ChapterLabels> {
    let (mut prefix, mut heads, mut style) = (None::<String>, HashMap::new(), None);
    for (l, n, ks) in heading_groups(chunks) {
        if l != 0 || ks.len() < 2 {
            continue;
        }
        let first = &chunks[ks[0]];
        let text = first.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let Some((words, number)) = text.rsplit_once(' ') else {
            continue;
        };
        if !number.chars().all(|c| c.is_ascii_digit())
            || words.chars().any(|c| c.is_ascii_digit())
            || prefix.as_ref().is_some_and(|p| p != words)
        {
            continue;
        }
        if number.parse::<usize>() != Ok(heads.len() + 1) {
            return None;
        }
        prefix = Some(words.to_owned());
        heads.insert(n, number.to_owned());
        if style.is_none()
            && let Some(r) = first
                .para
                .as_ref()
                .and_then(|p| p.lines.first())
                .and_then(|l| l.runs.first())
        {
            let face = styles.fonts.get(&r.0.font);
            style = Some(text_props(face, r.0.size, r.0.color, 0.0, r.0.small_caps));
        }
    }
    Some(ChapterLabels {
        prefix: prefix?,
        heads,
        style: format!(
            "<style:style style:name=\"{LABEL_STYLE}\" style:display-name=\"Chapter Label\" style:family=\"text\">{}</style:style>\n",
            style.unwrap_or_default()
        ),
    })
}

/// What the master pages are chosen with: the headings (their pages,
/// levels and texts), the pages a chapter starts, the paragraphs that
/// start pages (and their chunks).
struct PageStarts {
    headings: Vec<Heading>,
    openers: HashSet<usize>,
    starts: Vec<Start>,
    chunks: Vec<usize>,
}

/// The outline level of the headings of LaTeX level `l` in `chunks`
/// (`top`: the top headings' level): 1 for the top level, and the levels
/// in use after it (an article's parts, -1, and sections, 1).
fn outline_levels(chunks: &[Chunk], top: i64) -> impl Fn(i64) -> usize + use<> {
    let mut used: Vec<i64> = chunks
        .iter()
        .filter_map(|c| match c.role {
            Role::Heading(l, _) => Some(l),
            _ => None,
        })
        .collect();
    used.sort_unstable();
    used.dedup();
    move |l: i64| {
        let rank = used.iter().filter(|&&u| u < l).count() as i64;
        // A level not in use (none): from the top.
        let level = if used.contains(&l) {
            rank + 1
        } else {
            l - top + 1
        };
        level.clamp(1, 10) as usize
    }
}

/// The headings and the pages' starts of `chunks`; `top`: the LaTeX
/// level of the top headings.
fn page_starts(chunks: &[Chunk], top: i64, labels: Option<&ChapterLabels>) -> PageStarts {
    let mut out = PageStarts {
        headings: Vec::new(),
        openers: HashSet::new(),
        starts: Vec::new(),
        chunks: Vec::new(),
    };
    let text = |ks: &[usize]| {
        ks.iter()
            .map(|&k| {
                chunks[k]
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let outline = outline_levels(chunks, top);
    for (l, n, ks) in heading_groups(chunks) {
        let level = outline(l);
        let page = chunks[ks[0]].page;
        let label = labels.and_then(|ls| ls.heads.get(&n)).filter(|_| l == 0);
        let (name, label) = match label {
            Some(number) => (text(&ks[1..]), Some((text(&ks[..1]), number.clone()))),
            None => (text(&ks), None),
        };
        // The title: without a number at its start (`1.1`, `A.2`), or a
        // chapter's label paragraph (`Appendix A`).
        let title = match name.split_once(' ') {
            _ if label.is_none() && l == 0 && ks.len() > 1 => text(&ks[1..]),
            Some((number, rest))
                if label.is_none()
                    && number.chars().any(|c| c.is_ascii_digit())
                    && number.chars().all(|c| c.is_alphanumeric() || c == '.') =>
            {
                rest.to_owned()
            }
            _ => name.clone(),
        };
        out.headings.push(Heading {
            page,
            level,
            name,
            title,
            label,
        });
    }
    let mut last_page = 0;
    for (k, c) in chunks.iter().enumerate() {
        if c.xml.trim().is_empty() || c.page == last_page {
            continue;
        }
        let chapter = matches!(c.role, Role::Heading(0, _));
        if chapter {
            out.openers.insert(c.page);
        }
        if k == 0 || c.page_break || chapter {
            out.starts.push(Start {
                page: c.page,
                right: c.right_page,
            });
            out.chunks.push(k);
        }
        last_page = c.page;
    }
    out
}

/// The common styles: what the paragraphs' styles derive from (the
/// paragraph and character styles of the roles, see [`restyle`]).
const STYLES: &str = "<style:default-style style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:default-style>\n\
<!--retex-common-styles-->\n\
<style:style style:name=\"Footnote_20_anchor\" style:display-name=\"Footnote Anchor\" style:family=\"text\"><style:text-properties style:text-position=\"super 58%\"/></style:style>\n";

/// The text properties of the raised mark of footnote text `node` (of
/// LaTeX's `\@makefnmark`): its font, its size and its raise above the
/// baseline of the text after it.
fn raised_mark(node: &Node, styles: &mut Styles) -> Option<String> {
    let mut mark = None;
    node.each_node(&mut |n| {
        if mark.is_none() && n.role == "fnmark" {
            mark = n.runs().into_iter().find(|r| r.taken);
        }
    });
    let m = mark?;
    let base = node
        .runs()
        .into_iter()
        .filter(|r| r.taken && r.size > m.size && r.x0 >= m.x0 && (r.y - m.y).abs() < r.size)
        .min_by(|a, b| a.x0.total_cmp(&b.x0))?;
    let face = styles.fonts.get(&m.font);
    Some(text_props(face, m.size, m.color, base.y - m.y, false))
}

/// The style of the notes' numbers in the notes and their configuration:
/// raised (`raised`: the font, size and raise of TeX's marks), or, where
/// the notes set their numbers in their text (babel-french's `1. Text`),
/// of text properties `own` and followed by a full stop and a space.
fn note_styles(own: Option<&str>, raised: Option<&str>) -> String {
    let (props, suffix) = match (own, raised) {
        (Some(p), _) => (p, " style:num-suffix=\". \""),
        (None, Some(p)) => (p, ""),
        (None, None) => (
            "<style:text-properties style:text-position=\"super 58%\"/>",
            "",
        ),
    };
    format!(
        "<style:style style:name=\"Footnote_20_Symbol\" style:display-name=\"Footnote Symbol\" style:family=\"text\">{props}</style:style>\n\
         <text:notes-configuration text:note-class=\"footnote\" text:citation-style-name=\"Footnote_20_Symbol\" text:citation-body-style-name=\"Footnote_20_anchor\" style:num-format=\"1\"{suffix} text:start-value=\"0\" text:footnotes-position=\"page\" text:start-numbering-at=\"document\"/>\n"
    )
}

/// A table of contents, or a list of figures or tables, as an index
/// (`text:table-of-content`, `text:illustration-index`,
/// `text:table-index`): its kind (0, [`LOF`] or [`LOT`]), its title (the
/// heading just before its entries, if one), its first and last entries
/// (chunks), its name.
struct Index {
    kind: i64,
    title: Option<usize>,
    first: usize,
    last: usize,
    name: String,
}

impl Index {
    fn element(&self) -> &'static str {
        match self.kind {
            LOF => "illustration-index",
            LOT => "table-index",
            _ => "table-of-content",
        }
    }

    /// The paragraph style of its title.
    fn heading(&self) -> &'static str {
        match self.kind {
            LOF => "Figure_20_Index_20_Heading",
            LOT => "Table_20_Index_20_Heading",
            _ => "Contents_20_Heading",
        }
    }

    /// Its start, up to its body's: the source (the title, the template
    /// of each level's entries: a link to the heading's text, a right tab
    /// stop, dotted where TeX's are, the page number), for Writer to
    /// update it.
    fn open(&self, chunks: &[Chunk], outline: &dyn Fn(i64) -> usize) -> String {
        let title = self.title.map_or(String::new(), |t| {
            format!(
                "<text:index-title-template text:style-name=\"{}\">{}</text:index-title-template>",
                self.heading(),
                escape(chunks[t].text.trim())
            )
        });
        let entries = &chunks[self.first..=self.last];
        let dots = |level: Option<usize>| {
            entries.iter().any(|c| {
                let at = match c.role {
                    Role::Contents(l) => level.is_none_or(|v| v == outline(l)),
                    _ => false,
                };
                at && c.tabs.iter().any(|t| t.2 == Leader::Dots)
            })
        };
        let leader = |d: bool| if d { "." } else { " " };
        let el = self.element();
        let name = escape(&self.name);
        if self.kind != 0 {
            let seq = if self.kind == LOF { "Figure" } else { "Table" };
            let style = if self.kind == LOF {
                "Figure_20_Index_20_1"
            } else {
                "Table_20_Index_20_1"
            };
            return format!(
                "<text:{el} text:name=\"{name}\" text:protected=\"true\"><text:{el}-source text:caption-sequence-name=\"{seq}\" text:caption-sequence-format=\"caption\">{title}<text:{el}-entry-template text:style-name=\"{style}\"><text:index-entry-text/><text:index-entry-tab-stop style:type=\"right\" style:leader-char=\"{}\"/><text:index-entry-page-number/></text:{el}-entry-template></text:{el}-source><text:index-body>\n",
                leader(dots(None))
            );
        }
        let max = entries
            .iter()
            .filter_map(|c| match c.role {
                Role::Contents(l) => Some(outline(l)),
                _ => None,
            })
            .max()
            .unwrap_or(1);
        let mut templates = String::new();
        for level in 1..=max {
            let _ = write!(
                templates,
                "<text:table-of-content-entry-template text:outline-level=\"{level}\" text:style-name=\"{}\"><text:index-entry-link-start/><text:index-entry-text/><text:index-entry-link-end/><text:index-entry-tab-stop style:type=\"right\" style:leader-char=\"{}\"/><text:index-entry-page-number/></text:table-of-content-entry-template>",
                restyle::contents(level),
                leader(dots(Some(level)))
            );
        }
        format!(
            "<text:{el} text:name=\"{name}\" text:protected=\"true\"><text:{el}-source text:outline-level=\"{max}\">{title}{templates}</text:{el}-source><text:index-body>\n"
        )
    }
}

/// The tables of contents and lists of figures and tables of `chunks`:
/// runs of their entries, each with the heading just before it (in the
/// same columns) as its title.
fn indexes(chunks: &[Chunk]) -> Vec<Index> {
    let kind_of = |c: &Chunk| match c.role {
        Role::Contents(l) if l == LOF || l == LOT => Some(l),
        Role::Contents(LOX) => None,
        Role::Contents(_) => Some(0),
        _ => None,
    };
    let mut out: Vec<Index> = Vec::new();
    let mut k = 0;
    while k < chunks.len() {
        let Some(kind) = kind_of(&chunks[k]).filter(|_| !chunks[k].xml.trim().is_empty()) else {
            k += 1;
            continue;
        };
        let (first, mut last) = (k, k);
        let mut j = k + 1;
        while j < chunks.len() {
            let c = &chunks[j];
            if kind_of(c) == Some(kind) && c.cols == chunks[first].cols {
                if !c.xml.trim().is_empty() {
                    last = j;
                }
            } else if !c.xml.trim().is_empty() {
                break;
            }
            j += 1;
        }
        let title = (0..first)
            .rev()
            .find(|&t| !chunks[t].xml.trim().is_empty())
            .filter(|&t| {
                matches!(chunks[t].role, Role::Heading(..))
                    && chunks[t].cols == chunks[first].cols
                    && out.last().is_none_or(|i| i.last < t)
            });
        let n = out.iter().filter(|i| i.kind == kind).count() + 1;
        let name = match kind {
            LOF => format!("Illustration Index{n}"),
            LOT => format!("Table Index{n}"),
            _ => format!("Table of Contents{n}"),
        };
        out.push(Index {
            kind,
            title,
            first,
            last,
            name,
        });
        k = last + 1;
    }
    out
}

/// Paragraphs as XML, in lists and in sections of columns; `top`: the
/// level of the top headings; `labels`: the chapter heads whose labels
/// are the outline numbering's.
fn render(
    chunks: &mut [Chunk],
    top: i64,
    styles: &mut Styles,
    labels: Option<&ChapterLabels>,
    frames: &[BoxFrame],
) -> String {
    let outline = outline_levels(chunks, top);
    // List depths: the number of the items' margins open up to a
    // paragraph's (a paragraph in a margin without items, a quote's,
    // is not in a list).
    // (Each with the right margin of its item: a paragraph of another
    // right margin, a quote's after a list's item, is not in the item.)
    let mut open: Vec<(f64, f64)> = Vec::new();
    for c in chunks.iter_mut() {
        if matches!(c.role, Role::Heading(..)) {
            open.clear();
        }
        let right = c.margin_right;
        let Some(p) = c.para.as_mut() else {
            continue;
        };
        let labelled = !p.label.is_empty() || p.label_pic.is_some();
        // A description's item (its label a word, text of the line, as
        // enumitem's `leftmargin=*` labels) is no list's item: a
        // paragraph with a hanging indent, in the lists whose margins are
        // left of its label only.
        if p.label_node.is_some() && !labelled {
            let label = p.lines[0].x0() - (p.l - p.margin);
            open.retain(|m| m.0 < label + 0.5);
        }
        open.retain(|m| m.0 < p.margin + 0.5 && (!labelled || m.0 < p.margin - 0.5));
        if !labelled && let Some(k) = open.iter().position(|m| (m.1 - right).abs() > 1.0) {
            open.truncate(k);
        }
        if labelled && p.margin > 0.5 {
            open.push((p.margin, right));
        }
        p.depth = open.len();
    }
    let (segment, list_styles) = lists(
        &chunks
            .iter()
            .map(|c| c.para.as_ref().map(|p| (p, c.left)))
            .collect::<Vec<_>>(),
        styles,
    );
    let indexes = if styles.indexes {
        indexes(chunks)
    } else {
        Vec::new()
    };
    let mut out = String::new();
    let mut nesting = Nesting::default();
    let mut cols = 1;
    let mut sections = 0;
    let mut k = 0;
    while k < chunks.len() {
        if let Some(ix) = indexes.iter().find(|i| i.first == k || i.title == Some(k))
            && (ix.title == Some(k) || ix.title.is_none())
        {
            nesting.close(&mut out);
            out.push_str(&ix.open(chunks, &outline));
        }
        let c = &chunks[k];
        if c.xml.trim().is_empty() {
            // The page it would start starts with the next.
            let (page_break, right_page) = (c.page_break, c.right_page);
            let (master, number) = (c.master.clone(), c.page_number);
            if let Some(next) = chunks.get_mut(k + 1) {
                next.page_break |= page_break;
                next.right_page |= right_page;
                next.master = next.master.take().or(master);
                next.page_number = next.page_number.or(number);
            }
            k += 1;
            continue;
        }
        if c.cols != cols {
            nesting.close(&mut out);
            if cols > 1 {
                out.push_str("</text:section>\n");
            }
            cols = c.cols;
            if cols > 1 {
                sections += 1;
                let _ = writeln!(
                    out,
                    "<text:section text:style-name=\"Sect{cols}\" text:name=\"Columns{sections}\">"
                );
            }
        }
        if c.role == Role::Table {
            nesting.close(&mut out);
            out.push_str(&c.xml);
            out.push('\n');
            k += 1;
            continue;
        }
        let list =
            c.para.as_ref().is_some_and(|p| p.depth > 0) && list_styles[segment[k]].is_some();
        let (margin, indent) = if list {
            (0.0, 0.0)
        } else {
            (c.margin_left, c.indent)
        };
        let parent = match c.role {
            Role::Heading(..) if indexes.iter().any(|i| i.title == Some(k)) => indexes
                .iter()
                .find(|i| i.title == Some(k))
                .map_or("", |i| i.heading())
                .to_owned(),
            Role::Heading(l, _) => format!("Heading_20_{}", outline(l)),
            Role::Class(c) => c.to_owned(),
            Role::Contents(LOF) => "Figure_20_Index_20_1".to_owned(),
            Role::Contents(LOT) => "Table_20_Index_20_1".to_owned(),
            Role::Contents(LOX) => "Index".to_owned(),
            Role::Contents(l) => restyle::contents(outline(l)).to_owned(),
            Role::Body | Role::Table => "Standard".to_owned(),
        };
        // TeX's baselines, but for lines with pictures taller than
        // them.
        let line = if c.line <= 0.0 {
            String::new()
        } else if c.tall > 0.9 * c.line {
            format!(" style:line-height-at-least=\"{}\"", pt(c.line))
        } else {
            format!(" fo:line-height=\"{}\"", pt(c.line))
        };
        let mut tabs = String::new();
        if !c.tabs.is_empty() {
            let origin = c.left + margin;
            tabs.push_str("<style:tab-stops>");
            if let Some(x) = c.center_tab {
                let _ = write!(
                    tabs,
                    "<style:tab-stop style:position=\"{}\" style:type=\"center\"/>",
                    pt((x - origin).max(0.0))
                );
            }
            for &(x0, x1, leader) in &c.tabs {
                let (pos, ty) = if x1 > c.right - c.margin_right - 1.0 {
                    (x1 - origin, " style:type=\"right\"")
                } else {
                    (x0 - origin, "")
                };
                let leader = match leader {
                    Leader::None => "",
                    Leader::Dots => " style:leader-style=\"dotted\" style:leader-text=\".\"",
                    Leader::Line => " style:leader-style=\"solid\" style:leader-width=\"auto\"",
                };
                let _ = write!(
                    tabs,
                    "<style:tab-stop style:position=\"{}\"{ty}{leader}/>",
                    pt(pos.max(0.0))
                );
            }
            tabs.push_str("</style:tab-stops>");
        }
        // A chapter's heading starts a page when it is the first
        // paragraph of its TeX page: fncychap's styles set the chapter's
        // head as several paragraphs (rules, "Chapter 1", the title),
        // which share their page (#59).
        let first_on_page = chunks[..k]
            .iter()
            .rev()
            .find(|p| !p.xml.trim().is_empty())
            .is_none_or(|p| p.page != c.page);
        let chapter = matches!(c.role, Role::Heading(0, _)) && k > 0 && first_on_page;
        let mut page = if c.page_break || chapter {
            " fo:break-before=\"page\""
        } else {
            ""
        }
        .to_owned();
        if c.keep {
            page.push_str(" fo:keep-with-next=\"always\"");
        }
        if let Some(n) = c.page_number {
            let _ = write!(page, " style:page-number=\"{n}\"");
        }
        // A box's paragraph: its rules, padding and background.
        let frame_of = |k: usize| {
            chunks
                .get(k)
                .and_then(|c: &Chunk| c.frame)
                .filter(|f| f.0 < frames.len())
                .map(|f| f.0)
        };
        let boxed = match c.frame {
            Some((f, title)) if f < frames.len() => frames[f].props(
                title,
                k == 0 || frame_of(k - 1) != Some(f),
                frame_of(k + 1) != Some(f),
            ),
            _ => String::new(),
        };
        let drop = c.drop.map_or(String::new(), |(lines, length, distance)| {
            format!(
                "<style:drop-cap style:lines=\"{lines}\" style:length=\"{length}\" style:distance=\"{}\"/>",
                pt(distance)
            )
        });
        // The master page it starts (for a right-hand page, Writer adds an
        // empty page before it where needed).
        let style = styles.para.get_child_on(
            &parent,
            c.master.as_deref(),
            format!(
                "<style:paragraph-properties fo:margin-top=\"{}\" fo:margin-bottom=\"0pt\" fo:margin-left=\"{}\" fo:margin-right=\"{}\" fo:text-indent=\"{}\" fo:text-align=\"{}\"{line}{page}{boxed}>{tabs}{drop}</style:paragraph-properties>",
                pt(c.space),
                pt(margin + c.frame.and_then(|f| frames.get(f.0)).map_or(0.0, |f| f.margin.0)),
                pt(c.margin_right + c.frame.and_then(|f| frames.get(f.0)).map_or(0.0, |f| f.margin.1)),
                pt(indent),
                c.align,
            ),
        );
        match c.role {
            Role::Heading(l, n) => {
                nesting.close(&mut out);
                let mut xml = c.xml.trim_end().to_owned();
                // A chapter's label that the outline numbering shows: its
                // bookmarks only; a chapter without one: no number.
                let label = labels
                    .filter(|_| l == top)
                    .map(|ls| ls.heads.contains_key(&n));
                if label == Some(true) {
                    xml = bookmarks_in(&xml);
                }
                // The paragraphs of a chapter head make one heading.
                while let Some(next) = chunks.get(k + 1)
                    && next.role == Role::Heading(l, n)
                {
                    if !xml.is_empty() && !xml.ends_with("/>") || label != Some(true) {
                        xml.push_str("<text:line-break/>");
                    }
                    xml.push_str(next.xml.trim_end());
                    k += 1;
                }
                if indexes.iter().any(|i| i.title == Some(k)) {
                    // A table of contents' heading: its index's title.
                    let _ = writeln!(
                        out,
                        "<text:index-title text:name=\"{}_Head\"><text:p text:style-name=\"{style}\">{xml}</text:p></text:index-title>",
                        indexes
                            .iter()
                            .find(|i| i.title == Some(k))
                            .map_or("", |i| i.name.as_str())
                    );
                    k += 1;
                    continue;
                }
                let _ = writeln!(
                    out,
                    "<text:h text:style-name=\"{style}\" text:outline-level=\"{}\"{}>{xml}</text:h>",
                    outline(l),
                    if label == Some(false) {
                        " text:is-list-header=\"true\""
                    } else {
                        ""
                    }
                );
            }
            _ => {
                let (d, labelled) = match &c.para {
                    Some(p) if list => (p.depth, !p.label.is_empty() || p.label_pic.is_some()),
                    _ => (0, false),
                };
                nesting.to(
                    &mut out,
                    segment[k],
                    d,
                    labelled,
                    list_styles[segment[k]].as_deref(),
                );
                let _ = write!(
                    out,
                    "<text:p text:style-name=\"{style}\">{}</text:p>",
                    c.xml.trim_end()
                );
                if d == 0 {
                    out.push('\n');
                }
                if let Some(ix) = indexes.iter().find(|i| i.last == k) {
                    nesting.close(&mut out);
                    let _ = writeln!(out, "</text:index-body></text:{}>", ix.element());
                }
            }
        }
        k += 1;
    }
    nesting.close(&mut out);
    if cols > 1 {
        out.push_str("</text:section>\n");
    }
    out
}
