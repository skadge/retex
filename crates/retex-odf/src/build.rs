//! The text front end: the pages of a PDF file as flowing text, a
//! [`Flow`].
//!
//! The paragraphs TeX set become paragraphs of the document in reading
//! order (the order of the content streams, which is TeX's: a column
//! after the other), their lines joined for the reader's program to
//! break again, the hyphens of hyphenations dropped. Headings (marked by
//! the support code at `\@startsection` and the chapter heads) are
//! headings with their levels; the title, authors and date of
//! `\maketitle` paragraphs of their styles. Formulas and pictures that
//! are not text become pictures in the lines, displayed ones paragraphs
//! of their own. What is outside LaTeX's text block (running heads and
//! feet) is the master page's header and footer, where most pages have it
//! (`running`). Two-column text is a group of two columns.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use retex_flow::{
    Align, Block, Border, Cell, ContentsKind, Drop, Field, Flow, Frame, Heading, HeadingLabel,
    Inline, Label, Leader, Line, ListId, ListStyle, Metadata, Note, NoteNumbers, Page, PageStart,
    ParaStyle, Picture, PictureKind, Position, Purpose, Resource, Row, Rule, TabKind, TabStop,
    Table, TextId, TextStyle, VerticalAlign, each_line,
};
use retex_pdf_reader::PdfFile;

use crate::Options;
use crate::collect::{CAPTURED, Collector, Node, PageData, Probe, Run, glyph_forms};
use crate::formulas::{formula_of, shown_formula};
use crate::groups::group;
use crate::headings::recover_headings;
use crate::inlines::{
    PLAIN, append, clean, count_notes, indent as indent_line, join_links, linked, pictures_only,
    prepend, push, push_text, resolve_links, sequence_of, spaces_outside, strip_label, trim_start,
    unique_anchors,
};
use crate::para::{
    Grid, GridSlot, Hole, Lists, Para, Part, TEXT_NESTED, alt, background, hundredth, item_value,
    lines, list_level, list_levels, padding, para_parts, rules,
};
use crate::picture::{cut_group, draws, float_picture, only_rules, region_picture};
use crate::references::{reference, references};
use crate::running::{
    HeadPicture, Outside, Pages, Start, heads_and_feet, is_page_number, picture_run,
};
use crate::store::Store;
use crate::styles::{Fonts, hex, number_format, superior, text_style, thousandth};
use crate::tree::{InBoxes, Tree};
use crate::{bidi, collect, para, running};

/// What a paragraph is.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Body,
    /// A table.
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
fn align_of(node: &Node) -> Align {
    match node.mark.prop("A").unwrap_or("j") {
        "c" => Align::Center,
        "r" => Align::End,
        "l" => Align::Start,
        _ => Align::Justify,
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
    align: Align,
    margin_left: f64,
    margin_right: f64,
    indent: f64,
    /// The space above it and its line height (0: Writer's).
    space: f64,
    line: f64,
    /// The space above it in TeX's page, not limited to a few lines (a
    /// `\vfill`'s), and the top of its first line (see [`Builder::space`]).
    stretch: f64,
    y0: Option<f64>,
    /// Its content (a table's is `table`), and its text.
    content: Vec<Inline>,
    table: Option<Table>,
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
    /// The number of the page of the PDF that starts with it.
    starts_page: Option<String>,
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
    /// The master page or page number that starts with it.
    start: Option<PageStart>,
    /// The box it is in ([`Builder::frames`]), and whether it is the box's
    /// title.
    frame: Option<(usize, bool)>,
}

/// The paragraph style of verbatim lines.
const PRE: &str = "Preformatted_20_Text";

/// The colour `key` (`RRGGBB`) of the mark of `n`, as `#rrggbb`.
fn mark_color(n: &Node, key: &str) -> Option<String> {
    n.mark
        .prop(key)
        .filter(|c| c.len() == 6 && c.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|c| format!("#{}", c.to_lowercase()))
}

/// The light text of a page drawn over a picture outside boxes (a frame
/// title on beamer's shaded bar), which would not be readable where the
/// picture is apart from it.
fn light_on_pictures(root: &Node, ctx: &Ctx) -> HashSet<*const Run> {
    fn find<'a>(n: &'a Node, ctx: &Ctx, runs: &mut Vec<&'a Run>, boxes: &mut Vec<[f64; 4]>) {
        for i in &n.items {
            match i {
                collect::Item::Run(r) if r.taken => runs.push(r),
                collect::Item::Node(n) if n.role == "picture" => {
                    boxes.extend(hole_box(&Hole::Region(n), ctx));
                }
                collect::Item::Node(n) if !matches!(n.role.as_str(), "box" | "fbox") => {
                    find(n, ctx, runs, boxes);
                }
                _ => {}
            }
        }
    }
    let (mut runs, mut boxes) = (Vec::new(), Vec::new());
    find(root, ctx, &mut runs, &mut boxes);
    let over = |r: &Run| {
        boxes.iter().any(|b| {
            b[0] < r.x0 + 1.0 && b[2] > r.x1 - 1.0 && b[1] < r.y - 0.5 * r.size && b[3] > r.y - 1.0
        })
    };
    runs.into_iter()
        .filter(|r| r.color.iter().all(|c| *c > 0.6) && over(r))
        .map(|r| r as *const Run)
        .collect()
}

/// The frame of an `\fbox` or the ground of a `\colorbox` (sequence `id`)
/// around text in a line: its rules' thickness, the space between them
/// and the text, their colour if it is known, the colour of the ground.
#[derive(Clone)]
struct Framed {
    id: usize,
    width: f64,
    space: f64,
    color: Option<String>,
    back: Option<String>,
}

impl Framed {
    fn of(n: &Node) -> Framed {
        Framed {
            id: n.id,
            width: n.num("W").unwrap_or(0.4),
            space: n.num("S").unwrap_or(3.0),
            color: mark_color(n, "Fr"),
            back: mark_color(n, "Bg"),
        }
    }
}

/// A box of text (tcolorbox's, or `\fbox`'s and `\colorbox`'s) its paragraphs are in: the space between
/// its edges and its column's (left, right), its rules' thickness and
/// the space between them and the text (top, bottom, left, right; the
/// title's), its colours (`#rrggbb`: the interior, the rules, the
/// title's background).
#[derive(Clone, Debug, Default)]
struct BoxFrame {
    /// The box it is in ([`Builder::frames`]).
    outer: Option<usize>,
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
        let color = |k: &str| mark_color(n, k);
        let x0 = n.start.0 + n.num("X").unwrap_or(0.0);
        BoxFrame {
            outer: None,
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

    /// Whether anything is drawn: a rule, a background.
    fn drawn(&self) -> bool {
        self.rules.iter().any(|w| *w > 0.0) || self.back.is_some() || self.title_back.is_some()
    }

    /// The frame in the document, `margin` from the text around it.
    fn frame(&self, margin: (f64, f64)) -> Frame {
        Frame {
            margin: [thousandth(margin.0), thousandth(margin.1)],
            rules: self.rules.map(thousandth),
            padding: self.padding.map(thousandth),
            title_padding: self.title_padding.map(thousandth),
            rule_color: self.rule_color.clone(),
            background: self.back.clone(),
            title_background: self.title_back.clone(),
        }
    }
}

/// The boxes among `frames` that `c` is in.
fn in_boxes(c: &Chunk, frames: &[BoxFrame]) -> InBoxes {
    let mut out = InBoxes::default();
    let Some((k, title)) = c.frame else {
        return out;
    };
    let chain: Vec<usize> = std::iter::successors(Some(k), |k| frames.get(*k)?.outer).collect();
    for k in chain.into_iter().rev() {
        let Some(f) = frames.get(k) else { continue };
        let margin = (out.margin.0 + f.margin.0, out.margin.1 + f.margin.1);
        if f.drawn() {
            out.drawn.push((k, f.frame(margin)));
            out.margin = (0.0, 0.0);
        } else {
            out.margin = margin;
        }
    }
    out.title = title && out.drawn.last().is_some_and(|b| b.0 == k);
    out
}

impl Chunk<'_> {
    /// Whether it shows nothing.
    fn blank(&self) -> bool {
        self.content.is_empty() && self.table.is_none()
    }

    fn new(left: f64, role: Role, content: Content, cols: usize) -> Self {
        Chunk {
            para: None,
            left,
            role,
            align: Align::Start,
            margin_left: 0.0,
            margin_right: 0.0,
            indent: 0.0,
            space: 0.0,
            line: 0.0,
            stretch: 0.0,
            y0: None,
            content: content.line,
            table: None,
            text: content.text,
            drop: content.drop,
            tall: content.tall,
            tabs: content.tabs,
            right: left,
            page_break: false,
            right_page: false,
            starts_page: None,
            keep: false,
            bbox: None,
            center_tab: None,
            cols,
            page: 0,
            start: None,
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
    /// Whether they are of equal height (`multicols`; not `twocolumn`).
    balanced: bool,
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
    /// The keys of the marks of the notes that are not LaTeX's footnotes
    /// (`end:1`).
    note_key: HashMap<usize, String>,
    in_note: bool,
    marks: Vec<String>,
    marks_before: usize,
    last_mark: Option<usize>,
    /// The box of the table cell being converted.
    cell: Option<(f64, f64)>,
    /// The runs of captions' numbers, the type of the float around
    /// (`figure`, `table`); the label each run of a reference is to.
    numbers: HashSet<*const Run>,
    float: Option<String>,
    refs: HashMap<*const Run, (String, bool)>,
    /// The runs that `\underline` underlines.
    underlined: HashSet<*const Run>,
    /// The formula of each of its runs (see [`formula_of`]).
    formulas: HashMap<*const Run, usize>,
    /// The runs in the frame of an `\fbox`, on the ground of a
    /// `\colorbox`.
    framed: HashMap<*const Run, Framed>,
    /// The light text over a picture (see [`light_on_pictures`]).
    light: HashSet<*const Run>,
    /// Where the text of the verbatim line being converted starts (its
    /// leading spaces are the space after it).
    code: Option<f64>,
    /// The size of the verbatim line before.
    code_size: f64,
    /// The width of the characters of the verbatim line being converted
    /// (0: another text).
    mono: f64,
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
    /// The table, without its rows, and the widths of its columns.
    table: Table,
    widths: Vec<f64>,
    /// Its rows: of the head (repeated on each page), the body, the foot;
    /// whether there are rows of the body.
    head: Vec<Row>,
    rows: Vec<Row>,
    foot: Vec<Row>,
    body: bool,
}

impl Longtable {
    /// The table.
    fn table(&self) -> Table {
        Table {
            columns: self.widths.iter().map(|w| thousandth(*w)).collect(),
            header_rows: self.head.len(),
            rows: [&self.head[..], &self.rows, &self.foot].concat(),
            ..self.table.clone()
        }
    }
}

/// The document being built.
struct Builder<'a> {
    chunks: Vec<Chunk<'a>>,
    columns: Columns,
    /// The paragraph a page break interrupted (its chunk), and its
    /// continuation on the next page.
    open: Option<usize>,
    rest: Vec<Part<'a>>,
    /// The last baseline on the page so far, and its column's left edge.
    last: Option<(f64, f64)>,
    /// Where the last float ends, its column's left edge and its page: the
    /// text after it may be under it.
    float_end: Option<(f64, f64, usize)>,
    /// Whether the previous page ended early, and the widest space
    /// between paragraphs on the page so far.
    page_break: bool,
    gap: f64,
    /// Bookmarks met before the first paragraph (the first page's,
    /// hyperref's page.1), for it.
    pending: Vec<Inline>,
    /// The names of hyperref's anchors, kept only where a link goes, and
    /// of the labels.
    anchors: HashSet<String>,
    labels: HashSet<String>,
    /// Whether the pages before were empty (nothing in the text block),
    /// and whether the page they lead to is a right-hand (odd) one.
    blank: bool,
    right_page: bool,
    /// The number of the page, until a paragraph has it.
    page_number: Option<String>,
    /// The footnotes' marks and texts.
    marks: Vec<String>,
    notes: HashMap<usize, Vec<Chunk<'a>>>,
    /// The mark of the last note, if it has one, and whether its text is
    /// still to come: a page break may split it.
    last_note: Option<usize>,
    /// The mark of the last text of each key (see [`note_key`]), and the
    /// texts of the page whose marks are not known yet.
    keyed: HashMap<String, usize>,
    early: Vec<(String, Vec<Chunk<'a>>)>,
    empty_note: bool,
    /// The style of the notes' numbers where the notes set
    /// them in their text (babel-french's `1. Text`), full size.
    own_numbers: Option<TextStyle>,
    /// The style of the raised marks in the notes: their font,
    /// size and raise in TeX's first note.
    raised_numbers: Option<TextStyle>,
    /// The longtable being converted (its rows are tables of their own).
    longtable: Option<Longtable>,
    /// The text above and below the pages' text blocks.
    outside: Vec<Outside<'a>>,
    /// The paragraphs converted (those in paragraphs are met again).
    done: HashSet<(usize, usize)>,
    /// The page being converted.
    page: usize,
    /// The space above the next paragraph in TeX's page and the top of
    /// its first line (see [`Builder::space`]).
    stretch: Option<f64>,
    y0: Option<f64>,
    /// The boxes of text.
    frames: Vec<BoxFrame>,
}

/// Converts every page of `pdf` to a document.
pub fn build(pdf: &PdfFile, opts: &Options) -> Flow {
    // Two passes: which formulas are pictures, then the pages.
    let mut probe = Probe::new(Fonts::new(opts.find_font));
    let _ = retex_svg::convert_pages(pdf, &mut probe);
    let mut c = Collector::new(probe.pictures, true);
    let (pages, mut warnings) = retex_svg::convert_pages(pdf, &mut c);
    warnings.extend(c.turned.iter().map(|(page, text)| {
        let short: String = text.chars().take(40).collect();
        let more = if short.len() < text.len() { "..." } else { "" };
        format!("page {page}: turned or mirrored text is set upright: {short}{more}")
    }));
    warnings.extend(c.unknown.iter().map(|font| {
        format!("symbols of the font {font} are left out: their characters are not known")
    }));
    c.finish_page();
    for (page, p) in c.pages.iter_mut().zip(&pages) {
        glyph_forms(&mut page.root, &mut probe.fonts);
        let block = page.text_block.unwrap_or([0.0, 0.0, p.width, p.height]);
        bidi::logical(&mut page.root, &mut probe.fonts, block);
    }
    let mut store = Store::new(probe.fonts);
    let empty = PageData::default();
    let block = |k: usize, p: &retex_svg::Page| {
        c.pages
            .get(k)
            .and_then(|d| d.text_block)
            .unwrap_or([0.0, 0.0, p.width, p.height])
    };
    let mut flow = Builder {
        chunks: Vec::new(),
        pending: Vec::new(),
        anchors: HashSet::new(),
        labels: HashSet::new(),
        columns: columns(&c.pages),
        open: None,
        rest: Vec::new(),
        last: None,
        float_end: None,
        page_break: false,
        gap: 0.0,
        blank: false,
        right_page: false,
        page_number: None,
        marks: Vec::new(),
        notes: HashMap::new(),
        last_note: None,
        keyed: HashMap::new(),
        early: Vec::new(),
        empty_note: false,
        own_numbers: None,
        raised_numbers: None,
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
        store.links = data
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
            note_key: HashMap::new(),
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
            light: HashSet::new(),
            code: None,
            code_size: 0.0,
            mono: 0.0,
        };
        tops.push((ctx.block[1], ctx.block[1] + ctx.block[3], None));
        data.root.each_node(&mut |n| {
            if n.role == "capnum" {
                ctx.numbers
                    .extend(n.runs().into_iter().map(|r| r as *const Run));
            }
            if matches!(n.role.as_str(), "ref" | "pageref")
                && let Some(k) = n.mark.prop("K")
            {
                for r in n.runs() {
                    ctx.refs
                        .insert(r as *const Run, (k.to_owned(), n.role == "pageref"));
                }
            }
            // (hyperref's own link, around or in the mark of a command, whose
            // label is the place to go to; pages that have their links.)
            if matches!(n.role.as_str(), "link" | "pagerefs")
                && let Some(k) = n.mark.prop("K")
            {
                for r in n.runs() {
                    let page = n.role == "pagerefs";
                    let new = || (String::new(), page);
                    let of = ctx.refs.entry(r as *const Run).or_insert_with(new);
                    if of.0.is_empty() {
                        k.clone_into(&mut of.0);
                    }
                }
            }
            if n.role == "fbox" {
                let frame = Framed::of(n);
                for r in n.runs() {
                    ctx.framed.insert(r as *const Run, frame.clone());
                }
            }
            if n.role == "math"
                && let Some(k) = formula_of(n, k + 1, &mut store)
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
            if let Some(k) = note_key(n)
                && matches!(n.role.as_str(), "fnmark" | "notemark")
            {
                ctx.note_key.insert(n.id, k.to_owned());
            }
        });
        ctx.light = light_on_pictures(&data.root, &ctx);
        flow.last = None;
        flow.gap = 0.0;
        flow.page = k + 1;
        flow.page_number = data.number.clone().or_else(|| Some((k + 1).to_string()));
        // An odd page after empty ones (`\cleardoublepage` in two-sided
        // documents) is a right-hand page.
        flow.right_page = std::mem::take(&mut flow.blank) && k % 2 == 0;
        let before = flow.chunks.len();
        let mut loose = Vec::new();
        flow.walk(&data.root, &mut ctx, &mut loose, &mut store);
        flow.loose(&mut loose, &mut ctx, &mut store);
        flow.end_rest(true, &mut ctx, &mut store);
        flow.marks.append(&mut ctx.marks);
        flow.late_notes();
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
        if c.blank() {
            let (page_break, right_page) = (c.page_break, c.right_page);
            flow.chunks[k].page_break |= page_break;
            flow.chunks[k].right_page |= right_page;
        }
    }
    let top = flow.top();
    let labels = if top == 0 {
        chapter_labels(&flow.chunks)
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
            height: h,
            block: b,
            headings: &starts.headings,
            openers: &starts.openers,
            starts: &starts.starts,
        },
        &mut store,
    );
    for (k, a) in starts.chunks.iter().zip(foot.assign) {
        if let Some(a) = a {
            let c = &mut flow.chunks[*k];
            c.start = Some(PageStart {
                right: c.right_page,
                ..a
            });
        }
    }
    let blocks = flow.body(&mut store, labels.as_ref());
    let blocks = recover_headings(join_title(blocks, &store));
    let blocks = group(blocks, &store.para.items, &store.text.items);
    let title = flow
        .chunks
        .iter()
        .filter(|c| c.role == Role::Class("Title"))
        .map(|c| c.text.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let mut resources = std::collections::BTreeMap::new();
    for (name, mime, data) in store.files.list.into_iter().chain(store.fonts.files()) {
        let media_type = match mime {
            _ if name.ends_with(".otf") => "font/otf",
            _ if name.ends_with(".ttf") => "font/ttf",
            m => m,
        };
        resources.insert(name, Resource { media_type, data });
    }
    let (w, h) = (thousandth(w), thousandth(h));
    let text_left = thousandth(b[0].max(0.0));
    let text_right = thousandth((pages.first().map_or(w, |p| p.width) - b[0] - b[2]).max(0.0));
    // From the page's edges to the text: with the first pages' head and
    // foot.
    let margin = |m: Option<f64>, part: Option<&retex_flow::HeadFoot>| {
        m.unwrap_or(72.0) + part.map_or(0.0, |p| p.height)
    };
    let main = foot.masters.first();
    let style = flow.own_numbers.clone().or(flow.raised_numbers.take());
    let note_numbers = style.map(|s| store.text.get(s));
    let mut metadata = crate::metadata::read(pdf);
    let mut out = Flow {
        metadata: Metadata {
            title: (!title.is_empty())
                .then_some(title)
                .or(metadata.title.take()),
            language: language(c.pages.iter().find_map(|p| p.language.as_deref()))
                .map(str::to_owned),
            ..metadata
        },
        page: Page {
            width: w,
            height: h,
            text_left,
            text_width: (w - text_left - text_right).max(72.0),
            margin_top: margin(
                main.map(|m| m.margin_top),
                main.and_then(|m| m.header.as_ref()),
            ),
            margin_bottom: margin(
                main.map(|m| m.margin_bottom),
                main.and_then(|m| m.footer.as_ref()),
            ),
            mirrored,
        },
        blocks,
        masters: foot.masters,
        text_styles: store.text.items,
        para_styles: store.para.items,
        list_styles: store.lists.items,
        fonts: store.fonts.declared(),
        notes: NoteNumbers {
            suffix: flow.own_numbers.is_some().then(|| ". ".to_owned()),
            style: note_numbers,
        },
        resources,
        warnings,
    };
    out.number_styles();
    if cfg!(debug_assertions) {
        inspect(&out);
    }
    out
}

/// For the tests: the document's JSON form in the file that
/// `RETEX_FLOW_JSON` names, and a panic if it breaks a rule of the model.
fn inspect(flow: &Flow) {
    if let Some(file) = std::env::var_os("RETEX_FLOW_JSON") {
        let written = std::fs::write(&file, flow.json());
        written.unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    }
    let errors = flow.check();
    assert!(errors.is_empty(), "the model is not valid: {errors:#?}");
}

/// `blocks`, the lines of the title (paragraphs of their own) one
/// paragraph.
fn join_title(blocks: Vec<Block>, store: &Store) -> Vec<Block> {
    use retex_flow::Role as R;
    // The size of a paragraph's first text.
    let size = |p: &retex_flow::Para| {
        p.content.iter().find_map(|i| match i {
            Inline::Text(_, s) => store.text.items[*s].size,
            _ => None,
        })
    };
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    for b in blocks {
        match (out.last_mut(), b) {
            // (A line of the title that is not marked as one: centred, in
            // its size.)
            (Some(Block::Para(title)), Block::Para(p))
                if title.role == R::Title
                    && (p.role == R::Title
                        || p.role == R::Body
                            && store.para.items[p.style].align == Align::Center
                            && size(&p).is_some()
                            && size(&p) == size(title)) =>
            {
                title.start = title.start.take().or(p.start);
                title.content.push(Inline::Break);
                title.content.extend(p.content);
            }
            (_, b) => out.push(b),
        }
    }
    out
}

/// A paragraph of rules only between two paragraphs of the same chapter
/// head, on its page, is part of the head: fncychap's styles draw a rule
/// between the label ("Chapter 1") and the title, and the head is then
/// one heading (#59), not two.
fn chapter_head_rules(chunks: &mut [Chunk]) {
    for k in 1..chunks.len().saturating_sub(1) {
        if let (Role::Heading(l, n), Role::Heading(m, o)) = (chunks[k - 1].role, chunks[k + 1].role)
            && (l, n) == (m, o)
            && !matches!(chunks[k].role, Role::Heading(..))
            && chunks[k - 1].page == chunks[k].page
            && chunks[k + 1].page == chunks[k].page
            && pictures_only(&chunks[k].content)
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
            balanced: !pages.iter().any(|p| p.two_column),
        }
    } else {
        Columns {
            count: 1,
            width: 0.0,
            gap: 0.0,
            balanced: true,
        }
    }
}

impl<'a> Builder<'a> {
    /// The paragraphs, pictures and loose text of `node`, in order;
    /// `loose`: the runs (and formulas) outside paragraphs so far.
    fn walk(
        &mut self,
        node: &'a Node,
        ctx: &mut Ctx,
        loose: &mut Vec<Part<'a>>,
        store: &mut Store,
    ) {
        for item in &node.items {
            match item {
                collect::Item::Run(r) if r.taken => {
                    // The rest of a paragraph a page break interrupted.
                    if self.open.is_some() && ctx.class.is_none() && ctx.in_block(r.y) {
                        self.rest.push(Part::Run(r));
                    } else {
                        loose.push(Part::Run(r));
                    }
                }
                collect::Item::Run(_) => {}
                collect::Item::Image(i) => {
                    if self.open.is_some() {
                        self.rest.push(Part::Hole(Hole::Image(i)));
                        continue;
                    }
                    if ctx.cell.is_some() {
                        loose.push(Part::Hole(Hole::Image(i)));
                        continue;
                    }
                    self.loose(loose, ctx, store);
                    let b = [i.x, i.y, i.x + i.width, i.y + i.height];
                    let picture = image_frame(i, i.y + i.height, store);
                    self.picture(b, picture, String::new(), ctx);
                }
                collect::Item::Node(n) if n.role == "p" => {
                    self.loose(loose, ctx, store);
                    // (Not a part of a head or foot, fancyhdr's, before the
                    // rest of a paragraph a page break interrupted.)
                    if n.start == (0.0, 0.0) || ctx.in_block(n.start.1) {
                        self.end_rest(false, ctx, store);
                    }
                    self.paragraph(n, ctx, store);
                }
                collect::Item::Node(n) if n.role == "fn" && !ctx.in_note => {
                    self.loose(loose, ctx, store);
                    self.footnote(n, ctx, store);
                }
                collect::Item::Node(n) if n.role == "float" => {
                    self.loose(loose, ctx, store);
                    self.float(n, ctx, store);
                }
                collect::Item::Node(n) if n.role == "table" => {
                    self.loose(loose, ctx, store);
                    self.end_rest(false, ctx, store);
                    self.table(n, ctx, store);
                }
                collect::Item::Node(n) if n.role == "bookmark" => {
                    // An equation's anchor, a line above it: in the line
                    // that has started (its number follows).
                    let anchor = n.mark.prop("R") == Some("anchor");
                    // (A label in a caption, before its text: in its line.)
                    let last = loose.last().and_then(baseline);
                    if ctx.float.is_some() && last.is_some_and(|y| (y - n.start.1).abs() < 0.01) {
                        if let Some(k) = n.mark.prop("K") {
                            let b = self.anchor(k, anchor);
                            self.pending.push(b);
                        }
                        continue;
                    }
                    let mut line = Vec::new();
                    if anchor {
                        let above = |p: &Part| baseline(p).is_none_or(|y| y <= n.start.1);
                        let k = loose.iter().rposition(above);
                        line = loose.split_off(k.map_or(0, |k| k + 1));
                    }
                    self.loose(loose, ctx, store);
                    loose.append(&mut line);
                    if let Some(k) = n.mark.prop("K") {
                        let b = self.anchor(k, anchor);
                        self.label(b, anchor);
                    }
                }
                collect::Item::Node(n) if n.role == "notemark" => {
                    if ctx.in_note {
                    } else if self.open.is_some() {
                        self.rest.push(Part::Mark(n));
                    } else {
                        let note = mark_of_note(n.id, ctx);
                        self.pending.push(note);
                    }
                }
                collect::Item::Node(n) if n.role == "box" => {
                    self.loose(loose, ctx, store);
                    self.end_rest(false, ctx, store);
                    self.text_box(n, ctx, store);
                }
                collect::Item::Node(n) if n.role == "boxtitle" => {
                    self.loose(loose, ctx, store);
                    let before = self.chunks.len();
                    self.walk(n, ctx, loose, store);
                    self.loose(loose, ctx, store);
                    for c in &mut self.chunks[before..] {
                        if c.frame.is_none() {
                            c.frame = Some((usize::MAX, true));
                        }
                    }
                }
                collect::Item::Node(n) if n.role == "code" => {
                    // A verbatim line: a paragraph of its own.
                    self.loose(loose, ctx, store);
                    let (class, code) = (ctx.class, ctx.code);
                    ctx.class = Some(PRE);
                    ctx.code = Some(n.start.0 + n.num("X").unwrap_or(0.0));
                    self.walk(n, ctx, loose, store);
                    self.loose(loose, ctx, store);
                    (ctx.class, ctx.code) = (class, code);
                }
                collect::Item::Node(n) if CAPTURED.contains(&n.role.as_str()) => {
                    // Formulas in the rest of an interrupted paragraph, in
                    // text outside paragraphs (a cell's, a displayed
                    // alignment's), pictures in cells: in its lines.
                    if matches!(n.role.as_str(), "math" | "mathc") {
                        // (An equation's label is in its number.)
                        self.wait_for_text(n);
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
                    // (The ground of an empty line of code.)
                    if ctx.class == Some(PRE) && ctx.code.is_some() && n.mark.prop("Rule").is_some()
                    {
                        continue;
                    }
                    self.loose(loose, ctx, store);
                    self.end_rest(false, ctx, store);
                    if n.role == "navigation" {
                        continue;
                    }
                    // What draws a box marked `/Skin` is wider than it.
                    if let Some(w) = node.num("Skin").and(node.num("W"))
                        && hole_box(&Hole::Region(n), ctx).is_some_and(|b| b[2] - b[0] > w - 1.5)
                    {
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
                    if let Some((picture, b)) = region_frame(n, base, ctx, store) {
                        self.picture(b, picture, alt(n), ctx);
                    }
                    // (The label of a displayed formula.)
                    let mut anchors = Vec::new();
                    self.anchors_of(n, &mut anchors);
                    anchors.into_iter().for_each(|a| self.label(a, false));
                }
                collect::Item::Node(n) => {
                    let class = ctx.class;
                    if let Some(c) = class_of(&n.role) {
                        self.loose(loose, ctx, store);
                        ctx.class = Some(c);
                    }
                    self.walk(n, ctx, loose, store);
                    if ctx.class != class {
                        self.loose(loose, ctx, store);
                        ctx.class = class;
                    }
                }
            }
        }
    }

    /// The paragraph of sequence `node`.
    fn paragraph(&mut self, node: &'a Node, ctx: &mut Ctx, store: &mut Store) {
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
            self.loose(&mut foot, ctx, store);
        }
        // A paragraph above or below the text block (fancyhdr's parts of
        // a head or foot): the head's or foot's text and pictures.
        let (top, bottom) = (ctx.block[1], ctx.block[1] + ctx.block[3]);
        let outside = |p: &Part| match p {
            Part::Run(r) => !ctx.in_block(r.y),
            Part::Hole(h) => {
                hole_box(h, ctx).is_some_and(|b| b[3] < top + 1.0 || b[1] > bottom - 1.0)
            }
            Part::Label(_) | Part::Mark(_) => false,
        };
        if ctx.cell.is_none()
            && !ctx.in_note
            && ctx.float.is_none()
            && !parts.is_empty()
            && parts.iter().all(outside)
        {
            parts.retain(|p| match p {
                Part::Hole(h) => {
                    self.head_picture(h, ctx, store);
                    false
                }
                _ => true,
            });
            self.loose(&mut parts, ctx, store);
            return;
        }
        let Some(p) = Para::new(node, &parts, None, &ctx.page.regions) else {
            self.wait_for_text(node);
            // Pictures only (a figure's): a paragraph of them.
            if parts.iter().any(|p| matches!(p, Part::Hole(_))) {
                let content = inline(&parts, None, false, ctx, store);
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
                if matches!(c.align, Align::Justify | Align::Start)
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
                && self.side_by_side(node, &inner, ctx, store)
            {
                return;
            }
            self.inner(inner, ctx, store);
            return;
        };
        let mut p = p;
        // A picture as the label: an image bullet.
        if let (Some((id, _)), true) = (p.label_pic, p.label.is_empty())
            && let Some((name, data, b)) = region_picture(&mut ctx.svg, ctx.page, ctx.num, id)
        {
            store.files.list.push((name.clone(), "image/svg+xml", data));
            p.bullet = Some((name, b));
        }
        // A line of LaTeX's verbatim or of a listing.
        let code = node.mark.prop("C").is_some();
        let mut content = if code {
            code_line(&parts, Some(&p), p.l, node.num("C"), ctx, store)
        } else {
            inline(&parts, Some(&p), false, ctx, store)
        };
        let mut anchors = Vec::new();
        self.anchors_of(node, &mut anchors);
        prepend(&mut content.line, anchors);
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
        // (Beside a drop capital, the paragraph starts after it.)
        let l = match content.drop {
            Some(_) => p.l.min(p.lines[0].x0()),
            None => p.l,
        };
        let left = l - p.margin;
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
        c.align = if code { Align::Start } else { align };
        c.margin_left = l - left;
        if matches!(align, Align::Justify | Align::Start) && !code {
            c.indent = p.lines[0].x0() - l;
        }
        // The right edge of the box: from the paragraph's end mark, or for
        // a justified paragraph a page break interrupts (no end mark on
        // this page), from its lines, all full ones (issue #20).
        let r = if node.end != (0.0, 0.0) {
            Some(p.r)
        } else if align == Align::Justify && p.lines.len() > 1 {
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
        self.inner(inner, ctx, store);
    }

    /// The boxes of paragraphs side by side in a line of paragraph
    /// `node` (minipages, subfigures: `inner`'s paragraphs, each box a
    /// vertical list of its own, `V`), as a table without borders of a
    /// row, a cell for each box and an empty one for each gap between
    /// them; whether they were.
    fn side_by_side(
        &mut self,
        node: &'a Node,
        inner: &[para::Block<'a>],
        ctx: &mut Ctx,
        store: &mut Store,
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
                para::Block::Para { node: n, .. } => {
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
                para::Block::Region(_) | para::Block::Image(_) => {}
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
        let align = if top {
            VerticalAlign::Top
        } else {
            VerticalAlign::Middle
        };
        let mut cells = Vec::new();
        for (k, b) in boxes.iter().enumerate() {
            if k > 0 {
                cells.push(Cell {
                    align,
                    ..Cell::default()
                });
            }
            let cell = ctx.cell.replace(b.x);
            for n in &b.paras {
                self.paragraph(n, ctx, store);
            }
            ctx.cell = cell;
            let mut chunks = std::mem::take(&mut self.chunks);
            if let Some(c) = chunks.first_mut() {
                c.space = 0.0;
            }
            for ch in &mut chunks {
                (ch.cols, ch.page_break, ch.right_page) = (1, false, false);
            }
            let blocks = render(&mut chunks, 1, store, None, &self.frames, (0.0, true));
            self.last = None;
            cells.push(Cell {
                align,
                blocks,
                ..Cell::default()
            });
        }
        (self.chunks, self.open, self.last, self.rest) = saved;
        let mut c = Chunk::new(
            left,
            Role::Table,
            Content::default(),
            self.cols_of(x0, x0 + width, ctx),
        );
        c.table = Some(Table {
            purpose: Purpose::Layout,
            columns: widths.iter().map(|w| thousandth(*w)).collect(),
            position: Position::Left(thousandth((x0 - left).max(0.0))),
            above: thousandth(space),
            keep: ctx.float.is_some(),
            rows: vec![Row {
                height: None,
                cells,
            }],
            ..Table::default()
        });
        c.right = left + col;
        self.push(c);
        let last = boxes.iter().map(|b| b.y.1).fold(f64::MIN, f64::max);
        self.last = Some((last, left));
        true
    }

    /// What is in a paragraph's lines that is not its text: paragraphs
    /// in boxes, what TeX put in it from elsewhere.
    fn inner(&mut self, inner: Vec<para::Block<'a>>, ctx: &mut Ctx, store: &mut Store) {
        for b in inner {
            match b {
                para::Block::Para { node, .. } => self.paragraph(node, ctx, store),
                para::Block::Nested(n) if n.role == "fn" => self.footnote(n, ctx, store),
                para::Block::Nested(n) if n.role == "float" => self.float(n, ctx, store),
                para::Block::Nested(n) if n.role == "table" => self.table(n, ctx, store),
                para::Block::Nested(n) if n.role == "box" => self.text_box(n, ctx, store),
                para::Block::Nested(n) => {
                    let mut loose = Vec::new();
                    self.walk(n, ctx, &mut loose, store);
                    self.loose(&mut loose, ctx, store);
                }
                _ => {}
            }
        }
    }

    /// A box of text (tcolorbox's, sequence `node`): its paragraphs, in
    /// its frame ([`BoxFrame`]), their margins from the box's text.
    fn text_box(&mut self, node: &'a Node, ctx: &mut Ctx, store: &mut Store) {
        let w = node.num("W").unwrap_or(0.0);
        // At least as wide as the text there (in a column of beamer's, a minipage):
        // from its edge, as the paragraphs around it.
        let (left, width) = match node.num("Hs") {
            Some(h) if h - w < 1.0 => (node.start.0, w),
            _ => self.column_of(node.start.0, node.start.0 + w, ctx),
        };
        let frame = BoxFrame::of(node, left, width);
        let (l, r) = frame.inner(left, width);
        // The space above: from the last baseline to the box's top.
        let prev = self.last;
        // (Without its height, a box between paragraphs, from top to foot.)
        let (top, foot) = match node.num("H") {
            Some(h) => {
                let foot = node.start.1 + node.num("D").unwrap_or(0.0);
                (foot - h, foot)
            }
            None => (node.start.1, node.end.1),
        };
        let before = self.chunks.len();
        let mut loose = Vec::new();
        self.walk(node, ctx, &mut loose, store);
        self.loose(&mut loose, ctx, store);
        let k = self.frames.len();
        let mut first = true;
        for c in &mut self.chunks[before..] {
            match c.frame {
                // A box in the box: its own frame, from the box's text.
                Some((f, _)) if f != usize::MAX => {
                    if let Some(inner) = self.frames.get_mut(f)
                        && inner.outer.is_none()
                    {
                        inner.outer = Some(k);
                        inner.margin.0 = (left + inner.margin.0 - l).max(0.0);
                        inner.margin.1 = (inner.margin.1 - (left + width - r)).max(0.0);
                    }
                    continue;
                }
                Some((_, title)) => c.frame = Some((k, title)),
                None => c.frame = Some((k, false)),
            }
            // Its margins from the box's text (a verbatim line's and a
            // paragraph's in a box of its own are from their column).
            let x0 = c.left + c.margin_left;
            let x1 = c.right - c.margin_right;
            // (In a box in a list's item, not in that list.)
            if let Some(p) = &mut c.para {
                p.margin = (p.margin - (l - c.left).max(0.0)).max(0.0);
            }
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
            self.last = Some((foot - 4.0, left));
        }
    }

    /// The text of a footnote: its paragraphs, apart.
    fn footnote(&mut self, node: &'a Node, ctx: &mut Ctx, store: &mut Store) {
        if node.mark.prop("K") == Some("list") {
            // What the list of the end notes prints beside them: nothing,
            // where these are notes.
            if !self.marks.iter().chain(&ctx.marks).any(|m| is_end(m)) {
                let mut loose = Vec::new();
                self.walk(node, ctx, &mut loose, store);
                self.loose(&mut loose, ctx, store);
            }
            return;
        }
        if let Some(key) = note_key(node)
            && self.keyed_note(node, key, ctx, store)
        {
            return;
        }
        // The rest of a text split between pages or columns.
        // (All of it, if the page ended before its first line.)
        let empty = alt(node).trim().is_empty();
        let rest = node.mark.prop("Rest").is_some() && !self.empty_note;
        self.empty_note = empty && (self.empty_note || !rest);
        if rest && let Some(mark) = self.last_note {
            let mut more = self.note(node, ctx, store).into_iter();
            let note = self.notes.entry(mark).or_default();
            // (In the middle of a paragraph, which goes on.)
            let goes_on = node.items.iter().find_map(|i| match i {
                collect::Item::Node(n) => Some(n.mark.prop("Rest").is_some()),
                _ => None,
            });
            if goes_on == Some(true)
                && let Some(last) = note.last_mut()
                && let Some(c) = more.next()
            {
                append(&mut last.content, c.content);
                join_links(&mut last.content);
                last.text.push_str(&c.text);
            }
            note.extend(more);
            return;
        }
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
        // (So do those of classes with a mark of their own in the note:
        // memoir.)
        let thanks = node.mark.prop("K") == Some("thanks");
        let raised = raised_start(node).filter(|_| !thanks);
        let thanks = thanks || raised.is_some();
        let mark = self
            .marks
            .iter()
            .chain(&ctx.marks)
            .enumerate()
            .position(|(k, m)| {
                !self.notes.contains_key(&k)
                    && match &label {
                        Some(l) => m == l,
                        None => {
                            !m.is_empty()
                                && text.strip_prefix(m.as_str()).is_some_and(|t| {
                                    thanks
                                        || t.starts_with(|c: char| {
                                            c == '.' || c == ')' || c.is_whitespace()
                                        })
                                })
                        }
                    }
            });
        self.last_note = mark.filter(|_| !rest);
        let Some(mark) = self.last_note else {
            // None: paragraphs where it is (after an interrupted
            // paragraph, which goes on after them).
            let (open, last) = (self.open.take(), self.last.take());
            let rest = std::mem::take(&mut self.rest);
            let mut loose = Vec::new();
            let class = ctx.class.replace("Footnote");
            ctx.in_note = true;
            self.walk(node, ctx, &mut loose, store);
            self.loose(&mut loose, ctx, store);
            (ctx.in_note, ctx.class) = (false, class);
            if open.is_some() {
                (self.open, self.last, self.rest) = (open, last, rest);
            }
            return;
        };
        let mut note = self.note(node, ctx, store);
        if !unlabelled && self.raised_numbers.is_none() {
            self.raised_numbers = raised_mark(node, store);
        }
        if unlabelled
            && let Some(c) = note.first_mut()
            && let Some(l) = self.marks.iter().chain(&ctx.marks).nth(mark)
        {
            // The number is the note's citation, full size and followed by
            // a full stop, where the text's number is (indented).
            strip_label(&mut c.content, l);
            if let Some((mark, base)) = raised.filter(|_| self.raised_numbers.is_none()) {
                let face = store.fonts.get(&mark.font);
                let raise = base.y - mark.y;
                let style = text_style(face, mark.size, mark.color, raise, false);
                self.raised_numbers = Some(style);
            }
            if !thanks
                && self.own_numbers.is_none()
                && let Some(r) = node.runs().into_iter().find(|r| r.taken)
            {
                let face = store.fonts.get(&r.font);
                self.own_numbers = Some(text_style(face, r.size, r.color, 0.0, false));
            }
        }
        self.notes.insert(mark, note);
    }

    /// The text `node` of a note that is not a footnote of LaTeX's, of key
    /// `key`: that of the first mark with this key without a text. Whether
    /// it is one: no end note without a mark, no note of a margin that is
    /// not all text (todonotes' boxes, figures).
    fn keyed_note(&mut self, node: &'a Node, key: &str, ctx: &mut Ctx, store: &mut Store) -> bool {
        if !is_end(key) && !only_text(node) {
            // (Where TeX set it: beside the lines of a paragraph, which
            // goes on after it.)
            let (open, last) = (self.open.take(), self.last.take());
            let rest = std::mem::take(&mut self.rest);
            let mut loose = Vec::new();
            self.walk(node, ctx, &mut loose, store);
            self.loose(&mut loose, ctx, store);
            if open.is_some() {
                (self.open, self.last, self.rest) = (open, last, rest);
            }
            return true;
        }
        let rest = node.mark.prop("Rest").is_some();
        if !rest {
            self.keyed.remove(key);
        }
        if only_text(node) && alt(node).trim().is_empty() {
            // (The page ended before its first line.)
            return true;
        }
        let begun = self.keyed.get(key).copied();
        let mark = begun.or_else(|| {
            let marks = self.marks.iter().chain(&ctx.marks);
            let mut marks = marks.enumerate();
            marks
                .find(|(k, m)| *m == key && !self.notes.contains_key(k))
                .map(|(k, _)| k)
        });
        if mark.is_none() && is_end(key) {
            return false;
        }
        // (What waits for the next paragraph of the text is not the
        // note's.)
        let waits = (self.page_break, self.right_page);
        let number = self.page_number.take();
        let pending = std::mem::take(&mut self.pending);
        let mut note = self.note(node, ctx, store);
        self.pending.splice(0..0, pending);
        self.page_number = number;
        (self.page_break, self.right_page) = waits;
        for c in &mut note {
            (c.page_break, c.right_page) = (false, false);
            if is_end(key) {
                c.role = Role::Class("Endnote");
            }
        }
        if let Some(mark) = begun {
            let blocks = self.notes.entry(mark).or_default();
            let mut more = note.into_iter();
            let goes_on = node.items.iter().find_map(|i| match i {
                collect::Item::Node(n) => Some(n.mark.prop("Rest").is_some()),
                _ => None,
            });
            if goes_on == Some(true)
                && let Some(last) = blocks.last_mut()
                && let Some(c) = more.next()
            {
                append(&mut last.content, c.content);
                join_links(&mut last.content);
                last.text.push_str(&c.text);
            }
            blocks.extend(more);
            return true;
        }
        // (The texts of parnotes do not start with their labels here.)
        if let Some((kind, label)) = key.split_once(':')
            && matches!(kind, "end" | "side")
            && !label.starts_with('[')
            && let Some(c) = note.first_mut()
        {
            strip_label(&mut c.content, &mark_label(label));
            trim_start(&mut c.content);
        }
        match mark {
            Some(mark) => {
                self.keyed.insert(key.to_owned(), mark);
                self.notes.insert(mark, note);
            }
            None => self.early.push((key.to_owned(), note)),
        }
        true
    }

    /// At the end of a page: the texts that came before their marks. Those
    /// without a mark are paragraphs.
    fn late_notes(&mut self) {
        for (key, note) in std::mem::take(&mut self.early) {
            let mut marks = self.marks.iter().enumerate();
            let mark = marks.find(|(k, m)| **m == key && !self.notes.contains_key(k));
            match mark.map(|(k, _)| k) {
                Some(k) => {
                    self.notes.insert(k, note);
                }
                None => self.chunks.extend(note),
            }
        }
    }

    /// The paragraphs of the footnote's text in `node`.
    fn note(&mut self, node: &'a Node, ctx: &mut Ctx, store: &mut Store) -> Vec<Chunk<'a>> {
        let chunks = std::mem::take(&mut self.chunks);
        let (open, last) = (self.open.take(), self.last.take());
        let rest = std::mem::take(&mut self.rest);
        ctx.in_note = true;
        let mut loose = Vec::new();
        self.walk(node, ctx, &mut loose, store);
        self.loose(&mut loose, ctx, store);
        ctx.in_note = false;
        let mut note = std::mem::replace(&mut self.chunks, chunks);
        (self.open, self.last, self.rest) = (open, last, rest);
        // (The paragraphs keep TeX's first lines' indents: the first's is
        // that of the mark, which is Writer's citation.)
        for c in &mut note {
            c.role = Role::Class("Footnote");
            (c.margin_left, c.space, c.cols) = (0.0, 0.0, 1);
        }
        note
    }

    /// A float: its paragraphs (what it draws outside pictures a picture
    /// first) in a frame of its own.
    fn float(&mut self, node: &'a Node, ctx: &mut Ctx, store: &mut Store) {
        let chunks = std::mem::take(&mut self.chunks);
        let (open, last) = (self.open.take(), self.last.take());
        let rest = std::mem::take(&mut self.rest);
        let kind = node.mark.prop("K").unwrap_or("figure");
        let float = ctx.float.replace(kind.to_owned());
        let mut loose = Vec::new();
        self.walk(node, ctx, &mut loose, store);
        self.loose(&mut loose, ctx, store);
        ctx.float = float;
        let mut inner = std::mem::replace(&mut self.chunks, chunks);
        self.float_end = (node.end != (0.0, 0.0)).then_some((node.end.1, node.start.0, self.page));
        (self.open, self.last, self.rest) = (open, last, rest);
        let bbox = ctx
            .page
            .regions
            .iter()
            .find(|r| r.0 == node.id && r.1[0] <= r.1[2])
            .map(|r| r.1);
        if let Some((name, data, b)) = float_picture(&mut ctx.svg, ctx.page, ctx.num, node.id)
            && draws(&String::from_utf8_lossy(&data))
        {
            let kind = kind_of(node, &data);
            let picture = Picture {
                // (Rules are decoration.)
                alt: (kind == PictureKind::Rule).then(String::new),
                ..picture_of(name.clone(), b, b[3], kind)
            };
            let picture = Inline::Picture(picture);
            store.files.list.push((name, "image/svg+xml", data));
            let mut c = Chunk::new(
                0.0,
                Role::Body,
                Content {
                    line: vec![picture],
                    ..Content::default()
                },
                1,
            );
            c.align = Align::Center;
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
            // Apart from the text before it, which is elsewhere in the PDF
            // file.
            if k == 0 && c.space == 0.0 && !self.chunks.is_empty() {
                c.space = FLOAT_SPACE;
            }
            self.push(c);
        }
    }

    /// A tabular: a table, its columns from its cells' boxes.
    fn table(&mut self, node: &'a Node, ctx: &mut Ctx, store: &mut Store) {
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
                    self.walk(c, ctx, &mut loose, store);
                    self.loose(&mut loose, ctx, store);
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
                            self.walk(c, ctx, &mut loose, store);
                            self.loose(&mut loose, ctx, store);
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
        let mut rows = Vec::new();
        for (slots, (r, _)) in grid.layout().into_iter().zip(&grid.rows) {
            let mut cells = Vec::new();
            for slot in slots {
                match slot {
                    GridSlot::Empty => cells.push(Cell::default()),
                    GridSlot::Covered => {}
                    GridSlot::Cell {
                        row,
                        cell,
                        right,
                        columns,
                        rows,
                    } => cells.push(Cell {
                        columns,
                        rows,
                        ..self.cell(row, cell, right, ctx, store)
                    }),
                }
            }
            // At least as tall as TeX's (its strut, `\\[2pt]`).
            let height = r.num("H").filter(|h| *h > 1.0).map(thousandth);
            rows.push(Row { height, cells });
        }
        (self.chunks, self.open, self.last, self.rest) = saved;
        let _ = cut_group(&mut ctx.svg, node.id);
        // A longtable's rows after its first: in its table.
        if let Some(id) = &lt
            && let Some(t) = self.longtable.as_mut()
            && &t.id == id
            && t.chunk < self.chunks.len()
        {
            if node.num("Hd").is_some() {
                t.head.append(&mut rows);
            } else if node.num("Ft").is_some() {
                t.foot.append(&mut rows);
            } else {
                // The foot of a page the table goes on after.
                t.foot.clear();
                t.body = true;
                t.rows.append(&mut rows);
            }
            let c = &mut self.chunks[t.chunk];
            c.table = Some(t.table());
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
        let position = if (l - r).abs() < 3.0 {
            Position::Centred
        } else {
            Position::Left(thousandth(l.max(0.0)))
        };
        let mut table = Longtable {
            id: lt.clone().unwrap_or_default(),
            chunk: self.chunks.len(),
            table: Table {
                position,
                above: 3.0,
                below: 3.0,
                keep: ctx.float.is_some(),
                ..Table::default()
            },
            widths,
            ..Longtable::default()
        };
        if node.num("Hd").is_some() {
            table.head = rows;
        } else if node.num("Ft").is_some() {
            table.foot = rows;
        } else {
            table.body = true;
            table.rows = rows;
        }
        let mut c = Chunk::new(
            left,
            Role::Table,
            Content::default(),
            self.cols_of(x0, x0 + width, ctx),
        );
        c.table = Some(table.table());
        c.right = left + col;
        self.push(c);
        self.last = Some((node.end.1.max(node.start.1), left));
        if lt.is_some() {
            self.longtable = Some(table);
        }
    }

    /// Cell `c` of row `row` of a table, its box's right edge from its
    /// columns `right`; the columns and rows it spans left to the caller.
    fn cell(
        &mut self,
        row: &Node,
        c: &'a Node,
        right: f64,
        ctx: &mut Ctx,
        store: &mut Store,
    ) -> Cell {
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
        self.walk(c, ctx, &mut loose, store);
        self.loose(&mut loose, ctx, store);
        ctx.cell = cell;
        let mut chunks = std::mem::take(&mut self.chunks);
        for ch in &mut chunks {
            (ch.space, ch.cols, ch.page_break, ch.right_page) = (0.0, 1, false, false);
        }
        let blocks = render(&mut chunks, 1, store, None, &self.frames, (0.0, true));
        self.last = None;
        let r = rules(row, c);
        Cell {
            rules: [r.top, r.bottom, r.left, r.right].map(|r| match r {
                Rule::Single(w) => Rule::Single(hundredth(w)),
                r => r,
            }),
            background: background(c),
            padding: (thousandth(pl), thousandth(pr)),
            // \multirow centres its content in the rows.
            align: if c.num("V").is_some_and(|v| v > 1.0) {
                VerticalAlign::Middle
            } else {
                VerticalAlign::Top
            },
            blocks,
            ..Cell::default()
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
        let last = match (self.last, self.float_end) {
            // The float is between the text before and this one, or at the
            // top of the column.
            (last, Some((end, l, page)))
                if page == self.page
                    && y > end
                    && (l - left).abs() < 1.0
                    && last.is_none_or(|(y, l)| (l - left).abs() >= 1.0 || y < end) =>
            {
                Some((end, l))
            }
            (last, _) => last,
        };
        match last {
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
    fn end_rest(&mut self, page_end: bool, ctx: &mut Ctx, store: &mut Store) {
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
        let content = inline(&rest, None, false, ctx, store);
        let c = &mut self.chunks[k];
        c.content
            .extend(self.page_number.take().map(|n| Inline::Page(clean(&n))));
        append(&mut c.content, content.line);
        c.text.push_str(&content.text);
        let last = lines(&rest).last().map(|l| l.y());
        if let Some(y) = last {
            self.last = Some((y, c.left));
        }
    }

    /// The runs outside paragraphs (and the formulas in their lines): a
    /// paragraph a line, those in the text block only (not running heads
    /// and feet).
    fn loose(&mut self, loose: &mut Vec<Part<'a>>, ctx: &mut Ctx, store: &mut Store) {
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
                Part::Label(_) | Part::Mark(_) => None,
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
            let (left, width) = self.column_of(x0, x1, ctx);
            // A verbatim line.
            if let (Some(PRE), Some(start)) = (ctx.class, ctx.code) {
                let content = code_line(&parts, None, start, None, ctx, store);
                let sizes = parts.iter().filter_map(|p| match p {
                    Part::Run(r) => Some(r.size),
                    _ => None,
                });
                let size = sizes.fold(0.0, f64::max);
                // (A number alone is on a line as tall as the others.)
                let size = match parts[..] {
                    [Part::Run(r)] if r.x1 < start => size.max(ctx.code_size),
                    _ => size,
                };
                ctx.code_size = size;
                let mut c = Chunk::new(left, Role::Class(PRE), content, self.cols_of(x0, x1, ctx));
                c.margin_left = (start - left).max(0.0);
                c.space = self.space(y, size * 1.2, left);
                c.right = left + width;
                self.last = Some((y, left));
                self.push(c);
                continue;
            }
            let content = inline(&parts, None, true, ctx, store);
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
                c.content.insert(0, Inline::Tab);
                c.content.push(Inline::Tab);
                append(&mut c.content, content.line);
                c.content.append(&mut self.pending);
                c.text.push(' ');
                c.text.push_str(&content.text);
                c.align = Align::Start;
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
                c.align = Align::Center;
            } else if r < l - 2.0 && (ctx.cell.is_some() || (r < 3.0 && c.tabs.is_empty())) {
                // (Not a row of an alignment, its number at the edge.)
                c.align = Align::End;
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
    fn head_picture(&mut self, h: &Hole, ctx: &mut Ctx, store: &mut Store) {
        let (name, mime, kind, data, b, text) = match h {
            Hole::Image(i) => (
                store.files.picture(&i.data, i.ext),
                if i.ext == "png" {
                    "image/png"
                } else {
                    "image/jpeg"
                },
                PictureKind::Image,
                None,
                [i.x, i.y, i.x + i.width, i.y + i.height],
                format!("{}", i.data.len()),
            ),
            // (The rules of running heads and feet stay out, and the grounds
            // of beamer's empty footlines.)
            Hole::Region(n) if n.mark.prop("Rule").is_some() => return,
            Hole::Math(n) | Hole::Region(n) => {
                let Some((name, data, b)) = region_picture(&mut ctx.svg, ctx.page, ctx.num, n.id)
                else {
                    return;
                };
                let kind = kind_of(n, &data);
                let text = n.alt.clone().unwrap_or_else(|| alt(n));
                (name, "image/svg+xml", kind, Some(data), b, text)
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
            kind,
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
    fn picture(&mut self, b: [f64; 4], picture: Inline, text: String, ctx: &Ctx) {
        let (left, width) = self.column_of(b[0], b[2], ctx);
        let mut c = Chunk::new(
            left,
            ctx.class.map_or(Role::Body, Role::Class),
            Content {
                line: vec![picture],
                text,
                ..Content::default()
            },
            self.cols_of(b[0], b[2], ctx),
        );
        let (l, r) = (b[0] - left, left + width - b[2]);
        if (l - r).abs() < 3.0 && l > 1.0 {
            c.align = Align::Center;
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
            prepend(&mut c.content, std::mem::take(&mut self.pending));
        }
        c.page = self.page;
        // (A float's paragraphs are added twice.)
        c.starts_page = self.page_number.take().or(c.starts_page);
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
    /// apart from their text.
    fn body(&mut self, store: &mut Store, labels: Option<&ChapterLabels>) -> Vec<Block> {
        let top = self.top();
        let columns = (thousandth(self.columns.gap), self.columns.balanced);
        let mut notes: Vec<_> = std::mem::take(&mut self.notes).into_iter().collect();
        notes.sort_unstable_by_key(|n| n.0);
        let mut notes: HashMap<usize, Vec<Block>> = notes
            .into_iter()
            .map(|(mark, mut n)| {
                let blocks = render(&mut n, 1, store, None, &self.frames, (0.0, true));
                (mark, blocks)
            })
            .collect();
        let mut out = render(&mut self.chunks, top, store, labels, &self.frames, columns);
        // The footnotes in their places; a mark without one: raised text.
        let raised = store.text.get(superior());
        each_line(&mut out, &mut |line| {
            for i in line.iter_mut() {
                if let Inline::Note(n) = i {
                    match notes.remove(&n.number) {
                        Some(blocks) => n.blocks = blocks,
                        None => *i = Inline::Text(std::mem::take(&mut n.label), raised),
                    }
                }
            }
            line.retain(|i| !matches!(i, Inline::Text(t, _) if t.is_empty()));
        });
        each_line(&mut out, &mut |line| {
            spaces_outside(line, &store.text.items);
        });
        resolve_links(&mut out);
        let optional = &self.anchors - &self.labels;
        unique_anchors(&mut out, &optional);
        let one_series = |k: usize| self.marks.get(k).is_some_and(|m| is_merged(m));
        count_notes(&mut out, &one_series);
        jumps(&mut out, &store.lists.items);
        references(&mut out, &store.lists.items);
        out
    }

    /// The anchor of name `k`: a label's, or one of hyperref's (`anchor`),
    /// kept only if a link goes there.
    fn anchor(&mut self, k: &str, anchor: bool) -> Inline {
        let name = clean(k);
        if anchor {
            &mut self.anchors
        } else {
            &mut self.labels
        }
        .insert(name.clone());
        Inline::Anchor(name)
    }

    /// Places anchor `a`, between paragraphs: a label ends what it labels,
    /// hyperref's anchors (a heading's) start what follows. Neither goes
    /// between paragraphs, after a table.
    fn label(&mut self, a: Inline, hyperref: bool) {
        match self.chunks.last_mut() {
            Some(c) if !hyperref && c.role != Role::Table => c.content.push(a),
            _ => self.pending.push(a),
        }
    }

    /// Puts the anchors of the labels in `node`, which is no paragraph of
    /// text, in the next one.
    fn wait_for_text(&mut self, node: &Node) {
        let mut anchors = Vec::new();
        self.anchors_of(node, &mut anchors);
        self.pending.append(&mut anchors);
    }

    /// The anchors of the labels in paragraph `node` (not in what TeX put
    /// in it from elsewhere).
    fn anchors_of(&mut self, node: &Node, out: &mut Vec<Inline>) {
        for i in &node.items {
            if let collect::Item::Node(n) = i {
                if n.role == "bookmark"
                    && let Some(k) = n.mark.prop("K")
                {
                    out.push(self.anchor(k, n.mark.prop("R") == Some("anchor")));
                } else if !TEXT_NESTED.contains(&n.role.as_str()) {
                    self.anchors_of(n, out);
                }
            }
        }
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

/// What separates two pieces of a paragraph's content.
enum Gap {
    None,
    Space,
    Tab,
    Break,
}

/// A paragraph's content being written.
#[derive(Default)]
struct Content {
    line: Vec<Inline>,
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
    fn separate(&mut self, line: Option<(usize, f64)>, x0: f64, size: f64, tabs: bool) -> Gap {
        let Some(p) = &self.prev else {
            return Gap::None;
        };
        if p.eol {
            return Gap::None;
        }
        // Another line (not runs far apart on a baseline).
        if let (Some(a), Some(b)) = (line, p.line)
            && a.0 != b.0
            && ((a.1 - b.1).abs() > 0.5 * size.max(p.size) || x0 < p.x1 - 0.5 * size.max(p.size))
        {
            return Gap::Break;
        }
        let gap = (x0 - p.x1) / size.max(p.size).max(1e-6);
        if gap > 2.0 || (tabs && gap > 1.0) {
            Gap::Tab
        } else if gap > 0.12 && !p.space {
            Gap::Space
        } else {
            Gap::None
        }
    }

    /// Run `r` on line `line` of baseline `y`.
    fn run(
        &mut self,
        r: &Run,
        line: Option<(usize, f64)>,
        tabs: bool,
        ctx: &Ctx,
        store: &mut Store,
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
                page_x: r.page_x.get(a..b).unwrap_or_default().to_vec(),
                x0: r.char_x[a],
                x1: r.char_x.get(b).copied().unwrap_or(r.x1),
                eol: r.eol && b == chars.len(),
                hyphen: r.hyphen && b == chars.len(),
                join: r.join && b == chars.len(),
                ..r.clone()
            };
            self.run(&part(0, i), line, tabs, ctx, store);
            self.run(&part(i + 1, chars.len()), line, tabs, ctx, store);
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
        let spaces = match &self.prev {
            Some(p) if ctx.mono > 0.0 => ((r.x0 - p.x1) / ctx.mono).round().clamp(0.0, 200.0),
            _ => 0.0,
        };
        match self.separate(line, r.x0, r.size, tabs) {
            // In a verbatim line, the spaces of the source.
            Gap::Space | Gap::Tab | Gap::None if spaces >= 1.0 => {
                text.insert_str(0, &"\u{a0}".repeat(spaces as usize - 1));
                text.insert(0, ' ');
                prefix = spaces as isize;
            }
            Gap::Space if !text.starts_with([' ', '\u{a0}']) => {
                text.insert(0, ' ');
                prefix = 1;
            }
            Gap::Space | Gap::None => {}
            Gap::Tab => {
                self.tabs
                    .push((r.x0, r.x1, std::mem::take(&mut self.leader)));
                self.line.push(Inline::Tab);
            }
            Gap::Break => self.line.push(Inline::Break),
        }
        if self.line.is_empty() {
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
        } else if r.eol && !r.join && !text.ends_with(' ') {
            text.push(' ');
        }
        let face = store.fonts.get(&r.font);
        let (size, raise) = match self.dropped {
            Some((d, size)) if std::ptr::eq(d, r) => (size, 0.0),
            _ => (r.size, line.map_or(0.0, |l| l.1 - r.y)),
        };
        let color = match ctx.light.contains(&(r as *const Run)) {
            true => [0.0; 3],
            false => r.color,
        };
        let mut style = text_style(face, size, color, raise, r.small_caps);
        style.rtl = r.rtl;
        style.underline = ctx.underlined.contains(&(r as *const Run));
        // An `\fbox`'s frame, a `\colorbox`'s ground: a border of the
        // text; its line at least TeX's baselines apart, which Writer then widens for the
        // frame, as TeX does.
        let frame = ctx.framed.get(&(r as *const Run)).cloned();
        if let Some(f) = &frame {
            let (w, s) = (f.width, f.space);
            self.tall = self.tall.max(size + 2.0 * (w + s));
            style.border = Some(Border {
                width: thousandth(w),
                color: f.color.clone().unwrap_or_else(|| hex(r.color)),
                padding: thousandth(s),
                background: f.back.clone(),
            });
        }
        let style = store.text.get(style);
        let link = ctx.refs.get(&(r as *const Run));
        // A reference's link, and an `\fbox`'s frame, start after the
        // space before it (not the spaces between the frame's words).
        let frame = frame.map(|f| f.id);
        let framed = frame.is_some();
        let opens = framed && self.prev.as_ref().is_none_or(|p| p.frame != frame);
        // (A space before right-to-left text is the text's around it.)
        if (link.is_some() || opens || r.rtl) && prefix > 0 && text.starts_with(' ') {
            push_text(&mut self.line, " ", PLAIN);
            self.text.push(' ');
            text.remove(0);
            prefix -= 1;
        }
        // (The space after a framed line's end is outside the frame.)
        let after =
            (framed || r.rtl) && r.eol && !r.hyphen && text.len() > 1 && text.ends_with(' ');
        if after {
            text.pop();
        }
        let mut shown = match ctx.float.as_deref() {
            // A caption's number: a sequence's value.
            Some(float) if ctx.numbers.contains(&(r as *const Run)) => {
                sequence(r, &text, prefix, float, style, &store.links)
            }
            _ => linked(r, &text, prefix, style, &store.links),
        };
        if let Some((k, page)) = link {
            shown = reference(k, *page, shown);
        }
        if let Some(&k) = ctx.formulas.get(&(r as *const Run)) {
            shown = vec![shown_formula(k, shown, store)];
        }
        // (A link has a run for each line, and for what follows a space
        // that is marked.)
        let broken = self.prev.as_ref().is_some_and(|p| p.eol || p.space);
        append(&mut self.line, shown);
        if broken {
            join_links(&mut self.line);
        }
        self.text.push_str(&text);
        if after {
            push_text(&mut self.line, " ", PLAIN);
            self.text.push(' ');
            text.push(' ');
        }
        self.prev = Some(Prev {
            line,
            x1: r.x1,
            size: r.size,
            eol: r.eol,
            space: text.ends_with([' ', '\u{a0}']),
            frame,
        });
    }

    /// The mark of footnote `id` (its sequence), ending at `x1`: where the
    /// footnote goes (nothing in a footnote's text).
    fn note(&mut self, id: usize, x1: f64, ctx: &mut Ctx) {
        if !ctx.in_note && ctx.last_mark != Some(id) {
            let note = mark_of_note(id, ctx);
            self.line.push(note);
        }
        ctx.last_mark = Some(id);
        if let Some(p) = &mut self.prev {
            p.x1 = p.x1.max(x1);
            // (A space before the mark is not one after it.)
            p.space = false;
        }
    }

    /// A picture (its frame) of box `b` on line `line`.
    fn picture(&mut self, picture: Inline, b: [f64; 4], line: Option<(usize, f64)>, eol: bool) {
        let size = (b[3] - b[1]).max(1.0);
        self.tall = self.tall.max(size);
        if self.prev.is_none() && self.line.is_empty() {
            self.first_x = Some(b[0]);
        }
        // The space before it measured in the text's sizes, not the
        // picture's (a stretched skip between pictures is a tab).
        let em = size.min(10.0);
        match self.separate(line, b[0], em, false) {
            Gap::None => {}
            Gap::Space => push_text(&mut self.line, " ", PLAIN),
            Gap::Tab => {
                self.tabs
                    .push((b[0], b[2], std::mem::take(&mut self.leader)));
                self.line.push(Inline::Tab);
            }
            Gap::Break => self.line.push(Inline::Break),
        }
        push(&mut self.line, picture);
        self.prev = Some(Prev {
            line,
            x1: b[2],
            size: em,
            eol,
            space: false,
            frame: None,
        });
        if eol {
            push_text(&mut self.line, " ", PLAIN);
        }
    }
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
/// are of, whose label is left out), and its text: lines joined,
/// the hyphens of hyphenations dropped, the lines of boxes in a line
/// broken, pictures in the lines; `tabs`: wide spaces are tabs (text
/// outside paragraphs).
fn inline(
    parts: &[Part],
    para: Option<&Para>,
    tabs: bool,
    ctx: &mut Ctx,
    store: &mut Store,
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
    for (k, part) in parts.iter().enumerate() {
        match part {
            Part::Run(r) if ctx.note_of_run.contains_key(&(*r as *const Run)) => {
                c.note(ctx.note_of_run[&(*r as *const Run)], r.x1, ctx);
            }
            Part::Run(r) if dots.contains(&(*r as *const Run)) => c.leader = Leader::Dots,
            Part::Run(r) if !label.contains(&(*r as *const Run)) => {
                c.run(
                    r,
                    line_of.get(&(*r as *const Run)).copied(),
                    tabs,
                    ctx,
                    store,
                );
            }
            Part::Run(_) => {}
            Part::Mark(n) => c.note(n.id, n.start.0, ctx),
            // A word as a label (description lists) is text.
            Part::Label(n) => {
                if para.is_some_and(|p| p.label.is_empty() && p.label_pic.is_none()) {
                    for r in n.runs().into_iter().filter(|r| r.taken) {
                        c.run(r, first, tabs, ctx, store);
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
                c.note(ctx.note_of_node[&n.id], x1, ctx);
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
                let (picture, b, eol, line) = match h {
                    Hole::Image(i) => {
                        let b = [i.x, i.y, i.x + i.width, i.y + i.height];
                        let line = line_at(b);
                        let base = line.map_or(b[3], |l| l.1);
                        (image_frame(i, base, store), b, false, line)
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
                        let base = line.map(|l| l.1).or_else(|| baseline(part));
                        let Some((picture, mut b)) = region_frame(n, base, ctx, store) else {
                            continue;
                        };
                        // The space between text and a formula is from where
                        // TeX starts and ends it, not from its ink.
                        if baseline(part).is_some() && n.end.0 > n.start.0 {
                            // (Not in one: `mathc` goes on after `&`.)
                            let before = k.checked_sub(1).map(|k| &parts[k]);
                            if n.role == "math" && matches!(before, Some(Part::Run(_))) {
                                b[0] = n.start.0;
                            }
                            if matches!(parts.get(k + 1), Some(Part::Run(_))) {
                                b[2] = n.end.0;
                            }
                        }
                        (picture, b, n.eol, line)
                    }
                };
                c.picture(picture, b, line, eol);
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
    style: TextId,
    links: &[([f64; 4], String)],
) -> Vec<Inline> {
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
        return linked(r, text, prefix, style, links);
    };
    // Numbers of chapters' floats (`2.1`) are left alone.
    if start > 0 && chars[start - 1] == '.' {
        return linked(r, text, prefix, style, links);
    }
    let mut name: String = float.chars().take(1).flat_map(char::to_uppercase).collect();
    name.extend(float.chars().skip(1));
    let before: String = chars[..start].iter().collect();
    let after: String = chars[end..].iter().collect();
    let mut out = linked(r, &before, prefix, style, links);
    let name = clean(&name);
    let format = number_format(format);
    out.push(Inline::Field(
        Field::Sequence { name, format },
        vec![Inline::Text(num, style)],
    ));
    push_text(&mut out, &after, style);
    out
}

/// The content of a verbatim line, whose text starts at `start`: its
/// number in the margin, if it has one, then its indent as spaces (of
/// characters `width` wide, if that is known).
fn code_line(
    parts: &[Part],
    para: Option<&Para>,
    start: f64,
    width: Option<f64>,
    ctx: &mut Ctx,
    store: &mut Store,
) -> Content {
    let (number, parts) = match parts {
        [Part::Run(r), rest @ ..] if r.x0 < r.x1 && r.x1 < start => (Some(*r), rest),
        _ => (None, parts),
    };
    let first = parts.iter().find_map(|p| match p {
        Part::Run(r) if !r.text.is_empty() => Some(*r),
        _ => None,
    });
    // (LaTeX's verbatim gives no width: `/C 1`.)
    let width = width.filter(|w| *w > 1.0).unwrap_or_else(|| {
        let runs = parts.iter().filter_map(|p| match p {
            Part::Run(r) => Some((r.x1 - r.x0, r.text.chars().count())),
            _ => None,
        });
        let longest = runs.max_by_key(|r| r.1).filter(|r| r.1 > 0);
        longest.map_or(5.0, |(w, n)| w / n as f64)
    });
    let width = width.max(0.1);
    ctx.mono = width;
    let mut content = inline(parts, para, false, ctx, store);
    ctx.mono = 0.0;
    let mut lead = String::new();
    if let Some(r) = first {
        let n = ((r.x0 - start) / width).round().clamp(0.0, 500.0) as usize;
        if n > 0 {
            lead = " ".repeat(n);
            indent_line(&mut content.line, n);
        }
    }
    if let Some(r) = number {
        let text = format!("{:>2}  ", r.text.trim());
        let face = store.fonts.get(&r.font);
        let style = text_style(face, r.size, r.color, 0.0, r.small_caps);
        let style = store.text.get(style);
        content.line.insert(0, Inline::Text(text.clone(), style));
        lead.insert_str(0, &text);
    }
    content.text.insert_str(0, &lead);
    content
}

/// The picture of resource `resource` and box `b`, which shows `kind`, in
/// a line of baseline `baseline`.
fn picture_of(resource: String, b: [f64; 4], baseline: f64, kind: PictureKind) -> Picture {
    Picture {
        resource,
        width: thousandth(b[2] - b[0]),
        height: thousandth(b[3] - b[1]),
        above: -thousandth(b[1] - baseline),
        kind,
        alt: None,
    }
}

/// The space above a float, that of LaTeX's classes for one in the text
/// (`\intextsep` at 10 points).
const FLOAT_SPACE: f64 = 12.0;

/// The baseline of a run, or of a formula, where TeX starts it.
fn baseline(p: &Part) -> Option<f64> {
    match p {
        Part::Run(r) => Some(r.y),
        Part::Hole(Hole::Math(n)) if n.start != (0.0, 0.0) => Some(n.start.1),
        _ => None,
    }
}

/// What sequence `n`, drawn as SVG picture `svg`, shows.
fn kind_of(n: &Node, svg: &[u8]) -> PictureKind {
    match n.role.as_str() {
        "math" | "mathc" => PictureKind::Formula { display: false },
        "mathd" => PictureKind::Formula { display: true },
        // (A page of a PDF file.)
        _ if n.mark.tag == "Included" => PictureKind::Image,
        _ if n.mark.prop("Rule").is_some() || only_rules(svg) => PictureKind::Rule,
        _ => PictureKind::Drawing,
    }
}

/// An image in a line of baseline `baseline`.
fn image_frame(i: &crate::collect::Picture, baseline: f64, store: &mut Store) -> Inline {
    let name = store.files.picture(&i.data, i.ext);
    let b = [i.x, i.y, i.x + i.width, i.y + i.height];
    Inline::Picture(Picture {
        alt: i.alt.as_deref().map(clean),
        ..picture_of(name, b, baseline, PictureKind::Image)
    })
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
    store: &mut Store,
) -> Option<(Inline, [f64; 4])> {
    let (name, data, b) = region_picture(&mut ctx.svg, ctx.page, ctx.num, n.id)?;
    // A rule keeps its place above or below its line's baseline (`\rule`
    // raised by its first argument).
    let rule = n.mark.prop("Rule").is_some();
    let base = baseline
        .filter(|y| rule || (*y > b[1] && *y <= b[3]))
        .unwrap_or(b[3]);
    let kind = kind_of(n, &data);
    let text = match kind {
        PictureKind::Rule if n.alt.is_none() => String::new(),
        _ => clean(&n.alt.clone().unwrap_or_else(|| alt(n))),
    };
    let mut picture = Inline::Picture(Picture {
        // (Without a text, a decoration only if it is a rule.)
        alt: (kind == PictureKind::Rule || n.alt.is_some() || !text.is_empty()).then_some(text),
        ..picture_of(name.clone(), b, base, kind)
    });
    if let Some(k) = formula_of(n, ctx.num, store) {
        picture = shown_formula(k, vec![picture], store);
    }
    store.files.list.push((name, "image/svg+xml", data));
    Some((picture, b))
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

/// The style of the text of a role in `node` (a title page's part).
fn class_in(node: &Node) -> Option<&'static str> {
    // Not the floats TeX put between the paragraph's lines (their
    // captions are not the paragraph's).
    if node.role == "float" {
        return None;
    }
    class_of(&node.role).or_else(|| {
        node.items.iter().find_map(|i| match i {
            collect::Item::Node(n) => class_in(n),
            _ => None,
        })
    })
}

/// The tag of the document's language, `name` LaTeX's name for it (English
/// if not given).
fn language(name: Option<&str>) -> Option<&'static str> {
    Some(match name.unwrap_or("english") {
        "english" | "american" | "USenglish" | "usenglish" | "nohyphenation" => "en-US",
        "british" | "UKenglish" | "ukenglish" | "australian" | "canadian" => "en-GB",
        "german" | "ngerman" => "de-DE",
        "austrian" | "naustrian" => "de-AT",
        "swissgerman" | "nswissgerman" => "de-CH",
        "french" | "francais" => "fr-FR",
        "spanish" => "es-ES",
        "italian" => "it-IT",
        "dutch" => "nl-NL",
        "portuguese" | "portuges" => "pt-PT",
        "brazil" | "brazilian" => "pt-BR",
        "russian" => "ru-RU",
        "polish" => "pl-PL",
        "swedish" => "sv-SE",
        "danish" => "da-DK",
        "finnish" => "fi-FI",
        "czech" => "cs-CZ",
        _ => return None,
    })
}

/// The chapter heads whose first paragraph is a label (`Chapter 1`,
/// book's and report's) that the outline numbering shows: the label's
/// words (`Chapter`), the heads (`n` of [`Role::Heading`]) and their
/// numbers.
struct ChapterLabels {
    prefix: String,
    heads: HashMap<i64, String>,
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
fn chapter_labels(chunks: &[Chunk]) -> Option<ChapterLabels> {
    let (mut prefix, mut heads) = (None::<String>, HashMap::new());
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
    }
    Some(ChapterLabels {
        prefix: prefix?,
        heads,
    })
}

/// What the master pages are chosen with: the headings (their pages,
/// levels and texts), the pages a chapter starts, the paragraphs that
/// start pages (and their chunks).
struct PageStarts {
    headings: Vec<running::Heading>,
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
        out.headings.push(running::Heading {
            page,
            level,
            name,
            title,
            label,
        });
    }
    let mut last_page = 0;
    for (k, c) in chunks.iter().enumerate() {
        if c.blank() || c.page == last_page {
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

/// The key of the mark or the text `n` of a note that is not a footnote
/// of LaTeX's: its kind and its label (`end:1`, `side:1`, `par:1`), or a
/// number of its own (`margin:3`).
fn note_key(n: &Node) -> Option<&str> {
    n.mark.prop("K").filter(|k| is_end(k) || is_merged(k))
}

/// Whether `mark` is the key of an end note.
fn is_end(mark: &str) -> bool {
    mark.starts_with("end:")
}

/// Whether `mark` is the key of a note that becomes a footnote.
fn is_merged(mark: &str) -> bool {
    ["side:", "par:", "margin:"]
        .iter()
        .any(|k| mark.starts_with(k))
}

/// Whether `node` has text only: no picture, table, box or note.
fn only_text(node: &Node) -> bool {
    node.items.iter().all(|i| match i {
        collect::Item::Run(_) => true,
        collect::Item::Image(_) => false,
        collect::Item::Node(n) => {
            !matches!(
                n.role.as_str(),
                "picture" | "float" | "caption" | "table" | "box" | "fbox" | "fn"
            ) && only_text(n)
        }
    })
}

/// The note of mark `id` (its sequence), the next of the document; its
/// text once the notes are known.
fn mark_of_note(id: usize, ctx: &mut Ctx) -> Inline {
    let label = ctx.note_label.get(&id).cloned().unwrap_or_default();
    let key = ctx.note_key.get(&id).cloned();
    let note = Note {
        number: ctx.marks_before + ctx.marks.len(),
        automatic: false,
        endnote: key.as_deref().is_some_and(is_end),
        name: None,
        label: clean(&label),
        blocks: Vec::new(),
    };
    ctx.marks.push(key.unwrap_or(label));
    Inline::Note(note)
}

/// The raised number that starts the text `node` of a note, and the run
/// after it.
fn raised_start(node: &Node) -> Option<(&Run, &Run)> {
    let mut runs = node.runs().into_iter().filter(|r| r.taken);
    let (mark, text) = (runs.next()?, runs.next()?);
    let raised = mark.size < text.size && mark.y < text.y - 0.5 && text.y - mark.y < text.size;
    raised.then_some((mark, text))
}

/// The style of the raised mark of footnote text `node` (of
/// LaTeX's `\@makefnmark`): its font, its size and its raise above the
/// baseline of the text after it.
fn raised_mark(node: &Node, store: &mut Store) -> Option<TextStyle> {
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
    let face = store.fonts.get(&m.font);
    Some(text_style(face, m.size, m.color, base.y - m.y, false))
}

/// A table of contents, or a list of figures or tables, in the chunks: its
/// kind, its title (the heading just before its entries, if one), its
/// first and last entries.
struct Index {
    kind: ContentsKind,
    title: Option<usize>,
    first: usize,
    last: usize,
}

/// The tables of contents and lists of figures and tables of `chunks`:
/// runs of their entries, each with the heading just before it (in the
/// same columns) as its title.
fn indexes(chunks: &[Chunk]) -> Vec<Index> {
    let kind_of = |c: &Chunk| match c.role {
        Role::Contents(LOF) => Some(ContentsKind::Figures),
        Role::Contents(LOT) => Some(ContentsKind::Tables),
        Role::Contents(LOX) => Some(ContentsKind::Other),
        Role::Contents(_) => Some(ContentsKind::Headings),
        _ => None,
    };
    let mut out: Vec<Index> = Vec::new();
    let mut k = 0;
    while k < chunks.len() {
        let Some(kind) = kind_of(&chunks[k]).filter(|_| !chunks[k].blank()) else {
            k += 1;
            continue;
        };
        let (first, mut last) = (k, k);
        for (j, c) in chunks.iter().enumerate().skip(k + 1) {
            if c.blank() {
                continue;
            }
            if kind_of(c) != Some(kind) || c.cols != chunks[first].cols {
                break;
            }
            last = j;
        }
        let title = (0..first).rev().find(|&t| !chunks[t].blank()).filter(|&t| {
            matches!(chunks[t].role, Role::Heading(..))
                && chunks[t].cols == chunks[first].cols
                && out.last().is_none_or(|i| i.last < t)
        });
        out.push(Index {
            kind,
            title,
            first,
            last,
        });
        k = last + 1;
    }
    out
}

/// Leaves the numbers of the list items of `blocks` only where they are
/// not the ones that counting gives: after a jump (`\setcounter`).
fn jumps(blocks: &mut [Block], styles: &[ListStyle]) {
    for b in blocks {
        match b {
            Block::List(l) => {
                let level = styles.get(l.style).and_then(|s| s.levels.get(l.depth - 1));
                let mut next = match level.map(|l| &l.label) {
                    Some(Label::Number { start, .. }) => *start,
                    _ => 1,
                };
                for i in &mut l.items {
                    i.value = i.value.filter(|v| *v != next);
                    next = i.value.unwrap_or(next).saturating_add(1);
                    jumps(&mut i.blocks, styles);
                }
            }
            Block::Table(t) => {
                let cells = t.rows.iter_mut().flat_map(|r| &mut r.cells);
                cells.for_each(|c| jumps(&mut c.blocks, styles));
            }
            Block::Group(g) => jumps(&mut g.blocks, styles),
            Block::Para(_) | Block::Heading(_) => {}
        }
    }
}

/// The depth in lists of each paragraph: the number of the items' margins
/// open up to its own (a paragraph in a margin without items, a quote's,
/// is not in a list).
/// (Each with the right margin of its item: a paragraph of another right
/// margin, a quote's after a list's item, is not in the item.)
fn list_depths(chunks: &mut [Chunk]) {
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
}

/// The tab stops of paragraph `c`, from its left margin `origin`.
fn tab_stops(c: &Chunk, origin: f64) -> Vec<TabStop> {
    if c.tabs.is_empty() {
        return Vec::new();
    }
    let stop = |kind, leader, position: f64| TabStop {
        kind,
        leader,
        position: thousandth((position - origin).max(0.0)),
    };
    let centre = c.center_tab.map(|x| stop(TabKind::Center, Leader::None, x));
    centre
        .into_iter()
        .chain(c.tabs.iter().map(|&(x0, x1, leader)| {
            if x1 > c.right - c.margin_right - 1.0 {
                stop(TabKind::Right, leader, x1)
            } else {
                stop(TabKind::Left, leader, x0)
            }
        }))
        .collect()
}

/// The style of paragraph `c`, in a list or not (`list`), with margins of
/// `outer` besides its own.
fn para_style(c: &Chunk, list: bool, outer: (f64, f64)) -> ParaStyle {
    let (margin, indent) = if list {
        (0.0, 0.0)
    } else {
        (c.margin_left, c.indent)
    };
    // As TeX sets it; without a mark (in a cell), as its text reads.
    let rtl = match &c.para {
        Some(p) => bidi::from_right(p.node) || p.node.role != "p" && bidi::reads_rtl(&c.text),
        None => bidi::reads_rtl(&c.text),
    };
    ParaStyle {
        rtl,
        align: c.align,
        margin_top: thousandth(c.space),
        margin_left: thousandth(margin + outer.0),
        margin_right: thousandth(c.margin_right + outer.1),
        indent: thousandth(indent),
        // TeX's baselines, but for lines with pictures taller than them.
        line: (c.line > 0.0).then(|| {
            let v = thousandth(c.line);
            if c.tall > 0.9 * c.line {
                Line::AtLeast(v)
            } else {
                Line::Exactly(v)
            }
        }),
        keep: c.keep,
        tabs: tab_stops(c, c.left + margin),
        drop: c.drop.map(|(lines, characters, distance)| Drop {
            lines,
            characters,
            distance: thousandth(distance),
        }),
    }
}

/// The role in the document of paragraph `c`, of style `style`, in a list
/// or not (`list`).
fn role_of(
    c: &Chunk,
    style: &ParaStyle,
    list: bool,
    outline: &dyn Fn(i64) -> usize,
) -> retex_flow::Role {
    use retex_flow::Role as R;
    match c.role {
        Role::Body if list => R::Body,
        // (A centred tab stop: the formula's; its number is at the right.)
        Role::Body if c.center_tab.is_some() && !c.tabs.is_empty() => R::Equation,
        Role::Body if style.margin_left > 1.0 && style.margin_right > 1.0 => R::Quotation,
        Role::Body | Role::Table | Role::Heading(..) => R::Body,
        Role::Contents(l) if l == LOF || l == LOT || l == LOX => R::ContentsEntry(1),
        Role::Contents(l) => R::ContentsEntry(outline(l)),
        Role::Class(class) => match class {
            "Title" => R::Title,
            "Subtitle" => R::Subtitle,
            "Author" => R::Author,
            "Date" => R::Date,
            "Abstract" => R::Abstract,
            "Caption" => R::Caption(sequence_of(&c.content).map(str::to_owned)),
            "Footnote" => R::Note,
            "Endnote" => R::Endnote,
            PRE => R::Code,
            _ => R::Body,
        },
    }
}

/// The paragraphs as blocks, in lists and in columns, `gap` apart and of
/// equal height (`balanced`); `top`:
/// the level of the top headings; `labels`: the chapter heads whose labels
/// are apart from their text.
fn render(
    chunks: &mut [Chunk],
    top: i64,
    store: &mut Store,
    labels: Option<&ChapterLabels>,
    frames: &[BoxFrame],
    (gap, balanced): (f64, bool),
) -> Vec<Block> {
    let outline = outline_levels(chunks, top);
    list_depths(chunks);
    let paras: Vec<_> = chunks
        .iter()
        .map(|c| c.para.as_ref().map(|p| (p, c.left)))
        .collect();
    // (The lists in lists get theirs from `Tree::item_style`.)
    let Lists {
        segment, levels, ..
    } = list_levels(&paras);
    let list_styles: Vec<Option<ListId>> = levels
        .iter()
        .take(segment.last().map_or(0, |s| s + 1))
        .map(|levels| {
            let levels = levels.as_ref()?;
            let levels = levels.iter().map(|l| list_level(l, &mut store.fonts));
            let levels = levels.collect();
            Some(store.lists.get(ListStyle { levels }))
        })
        .collect();
    let indexes = indexes(chunks);
    let mut out = Tree::default();
    out.balanced = balanced;
    // The page of the text before (the chunks' content is moved out).
    let mut before = None;
    let mut k = 0;
    while k < chunks.len() {
        if chunks[k].blank() {
            // The page it would start starts with the next.
            let (page_break, right_page) = (chunks[k].page_break, chunks[k].right_page);
            let starts_page = chunks[k].starts_page.take();
            if let Some(next) = chunks.get_mut(k + 1) {
                next.page_break |= page_break;
                next.right_page |= right_page;
                next.starts_page = starts_page.or(next.starts_page.take());
            }
            k += 1;
            continue;
        }
        out.columns(chunks[k].cols, gap);
        let boxes = in_boxes(&chunks[k], frames);
        out.boxes(&boxes);
        if let Some(ix) = indexes.iter().find(|i| i.title.unwrap_or(i.first) == k) {
            out.close_contents();
            out.contents = Some((ix.kind, Vec::new()));
        }
        if let Some(t) = chunks[k].table.take() {
            out.close_lists(0);
            out.push(Block::Table(t));
            before = Some(chunks[k].page);
            k += 1;
            continue;
        }
        let c = &chunks[k];
        let list = list_styles[segment[k]].filter(|_| c.para.as_ref().is_some_and(|p| p.depth > 0));
        // A chapter's heading starts a page when it is the first paragraph
        // of its TeX page: fncychap's styles set the chapter's head as
        // several paragraphs (rules, "Chapter 1", the title), which share
        // their page (#59).
        let chapter = matches!(c.role, Role::Heading(0, _)) && k > 0 && before != Some(c.page);
        before = Some(c.page);
        let style = para_style(c, list.is_some(), boxes.margin);
        let c = &mut chunks[k];
        let start = c.start.take().or_else(|| {
            (c.page_break || chapter).then(|| PageStart {
                right: c.right_page,
                ..PageStart::default()
            })
        });
        let role = role_of(c, &style, list.is_some(), &outline);
        let style = store.para.get(style);
        let page = chunks[k].starts_page.take();
        let page = page.map(|n| Inline::Page(clean(&n)));
        let mut line = std::mem::take(&mut chunks[k].content);
        if let Role::Heading(l, n) = chunks[k].role {
            out.close_lists(0);
            // A chapter's label apart from the text: its anchors stay.
            let labels = labels.filter(|_| l == top);
            let label = labels.and_then(|ls| {
                let number = ls.heads.get(&n)?.clone();
                let (anchors, mut content): (Vec<_>, Vec<_>) = std::mem::take(&mut line)
                    .into_iter()
                    .partition(|i| matches!(i, Inline::Anchor(_)));
                line = anchors;
                content.push(Inline::Break);
                Some(HeadingLabel {
                    words: ls.prefix.clone(),
                    number,
                    content,
                })
            });
            // The paragraphs of a chapter head make one heading.
            while let Some(next) = chunks.get_mut(k + 1)
                && next.role == Role::Heading(l, n)
            {
                if label.is_none() || line.iter().any(|i| !matches!(i, Inline::Anchor(_))) {
                    line.push(Inline::Break);
                }
                append(&mut line, std::mem::take(&mut next.content));
                k += 1;
            }
            line.splice(0..0, page);
            out.push(Block::Heading(Heading {
                level: outline(l),
                label,
                style,
                start,
                content: line,
            }));
        } else {
            let (depth, labelled) = match &chunks[k].para {
                Some(p) if list.is_some() => {
                    (p.depth, !p.label.is_empty() || p.label_pic.is_some())
                }
                _ => (0, false),
            };
            let list = match (&chunks[k].para, list) {
                (Some(p), Some(l)) if labelled => {
                    let level = list_level(&p.level(chunks[k].left), &mut store.fonts);
                    let label = (p.label.as_slice(), level);
                    Some(out.item_style(segment[k], l, depth, label, &mut store.lists))
                }
                _ => list,
            };
            let value = list.filter(|_| labelled).and_then(|l| {
                let level = store.lists.items.get(l)?.levels.get(depth - 1)?;
                item_value(&chunks[k].para.as_ref()?.label, level)
            });
            out.list(segment[k], list.unwrap_or(0), depth, labelled, value);
            line.splice(0..0, page);
            out.push(Block::Para(retex_flow::Para {
                role,
                style,
                start,
                content: line,
            }));
        }
        if indexes.iter().any(|i| i.last == k) {
            out.close_contents();
        }
        k += 1;
    }
    out.finish()
}
