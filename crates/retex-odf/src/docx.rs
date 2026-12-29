//! The DOCX front end: the flowing document ([`retex_flow::Flow`]) as an Office Open
//! XML word-processing document (ECMA-376 Part 1, WordprocessingML,
//! transitional, as Word writes it).
//!
//! Headings are paragraphs of Word's built-in heading styles (`heading 1`
//! to `heading 9`, with their outline levels), the title page's parts
//! paragraphs of `Title`, `Subtitle` and styles of their own; lists are
//! numbered paragraphs (`numbering.xml`, one `w:num` per list, so that
//! each list counts from its own start); footnotes are notes
//! (`footnotes.xml`) with LaTeX's marks; tables have TeX's grid, spans
//! (`w:gridSpan`, `w:vMerge`), rules (their thickness, double rules) and
//! colours; pictures are inline drawings, an SVG picture with a PNG
//! image beside it for readers without SVG; links are hyperlinks, labels
//! bookmarks, caption numbers sequence fields. Text keeps the document's
//! fonts (embedded where the ODT embeds them), sizes and colours, and
//! paragraphs their alignment, indents, spaces, baselines and tab stops;
//! drop caps are framed paragraphs, picture labels picture bullets, and
//! right-hand page starts sections of the next odd page. The ODT's master
//! pages are the sections' headers and footers (`PAGE` and `STYLEREF`
//! fields), their page number formats and restarts.
//!
//! WordprocessingML is a schema of sequences: Word rejects a document
//! whose elements are out of the schema's order (in `w:pPr`, `w:rPr`,
//! `w:tblPr`, `w:tcPr`, `w:sectPr`, ...), where other readers accept it.
//! The writers below put each element where the transitional XSDs have
//! it; the comments say where the order is the schema's.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use crate::boxes::{Frames, ParaFrame, flat};
use crate::odtstyles::{Place, role_style};
use crate::opc::units::{color, eighths, emu, half_points, twips};
use crate::opc::{Package, XML_HEAD, ctype, rel};
use crate::roles::{self, Seen, para_props};
use crate::styles::escape;
use crate::svgpng::{SVG_EXT, svg_png};
use crate::wordnumbering::{Numbering, level_indent};
use crate::wordstyles::{self, WordStyles, heading};
use retex_flow::{
    Block, Case, Cell, ContentsKind, Drop, Field, Flow, Group, GroupKind, HeadFoot, Heading,
    HeadingPart, Inline, Label, Line, List, ListLevel, Master, Note, NumberFormat, PageStart, Para,
    ParaStyle, Picture, Position, Referred, Resource, Role, Row, Rule, Table, TextStyle,
    VerticalAlign,
};

mod math;
use math::{alone, joined_rows};

use crate::references::{field_of, without_custom_notes};

const DOCUMENT: &str = "word/document.xml";
const FOOTNOTES: &str = "word/footnotes.xml";
const ENDNOTES: &str = "word/endnotes.xml";
const NUMBERING: &str = "word/numbering.xml";

/// The namespaces of the document's and the footnotes' parts.
const NAMESPACES: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" \
xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"";

pub const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

/// An empty paragraph of a point's height (between two tables, or to end
/// a section after a table).
const SPACER: &str = "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/></w:pPr></w:p>";

/// Writes `flow` as a DOCX package.
pub fn write(mut flow: Flow) -> Vec<u8> {
    // (Word's own style gives the notes' marks theirs.)
    if flow.notes.style.take().is_some() {
        flow.number_styles();
    }
    without_custom_notes(&mut flow);
    let (flow, frames) = &flat(flow);
    // A first pass sees the paragraphs (their styles' roles, properties
    // and runs), from which the roles' styles are made; the second
    // writes the document.
    let mut probe = Docx::new(flow, frames, WordStyles::default());
    probe.collect = Some(Vec::new());
    let _ = probe.body(&flow.blocks);
    let seen = probe.collect.take().unwrap_or_default();
    let roles = WordStyles::new(&seen, main_family(flow).as_deref(), flow.text_size());
    let mut d = Docx::new(flow, frames, roles);
    let body = d.body(&flow.blocks);
    let document =
        format!("{XML_HEAD}<w:document {NAMESPACES}><w:body>{body}</w:body></w:document>\n");
    d.finish(document)
}

impl<'a> Docx<'a> {
    fn new(flow: &'a Flow, frames: &'a Frames, roles: WordStyles) -> Docx<'a> {
        Docx {
            flow,
            frames,
            pkg: Package::new(),
            part: DOCUMENT.to_owned(),
            media: HashMap::new(),
            drawings: 0,
            bookmarks: HashMap::new(),
            bookmark_names: HashSet::new(),
            bookmark_id: 0,
            notes: Default::default(),
            note_ids: [0; 2],
            numbering: Numbering::default(),
            pic_bullets: Vec::new(),
            head_feet: HashMap::new(),
            even_odd: false,
            collect: None,
            styles: roles,
            in_cell: false,
            contents: None,
            in_link: false,
            style: "Normal",
            next: Next::default(),
        }
    }
}

/// What the next paragraph has besides its own: a style (a table of
/// contents' heading), runs before and after its content (a field's
/// start and end).
#[derive(Default)]
struct Next {
    style: Option<&'static str>,
    lead: Option<String>,
    tail: Option<String>,
}

/// A footnote's mark.
struct Mark {
    /// The note's id.
    id: usize,
    /// LaTeX's label, where Word's own number would differ.
    custom: Option<String>,
}

struct Docx<'a> {
    flow: &'a Flow,
    /// The frames of the paragraphs of boxes.
    frames: &'a Frames,
    pkg: Package,
    /// The part being written: the document or the footnotes (their
    /// relationships are their own).
    part: String,
    /// The media part of each picture of the flow (and the PNG image of
    /// an SVG one).
    media: HashMap<String, (String, Option<String>)>,
    /// The drawings so far (their ids are the document's).
    drawings: usize,
    /// The bookmark of each anchor of the flow.
    bookmarks: HashMap<String, String>,
    bookmark_names: HashSet<String>,
    bookmark_id: usize,
    /// The XML of the footnotes and of the end notes so far, and the id of
    /// the last of each.
    notes: [String; 2],
    note_ids: [usize; 2],
    /// The definitions of the lists.
    numbering: Numbering,
    /// The pictures of picture bullets (`w:numPicBullet`), by file, and
    /// their XML.
    pic_bullets: Vec<(String, String)>,
    /// The relationship of each header and footer part, by master page,
    /// element and kind (see [`Docx::head_foot`]).
    head_feet: HashMap<(String, bool, Kind), String>,
    /// Whether left-hand pages have headers or footers of their own.
    even_odd: bool,
    /// The paragraphs seen in the first pass (`None` when writing).
    collect: Option<Vec<Seen>>,
    /// The roles' styles.
    styles: WordStyles,
    /// Whether the paragraphs being written are in a table's cell, the
    /// runs in a link to a URL; the style of the paragraph being written.
    in_cell: bool,
    /// The table of contents they are in.
    contents: Option<ContentsKind>,
    in_link: bool,
    style: &'static str,
    /// What the next paragraph has besides its own.
    next: Next,
}

/// What a header or footer part holds: a master page's header or footer
/// (for all pages, or the right-hand ones), the left-hand pages' one, or
/// nothing (a master page without one).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Main,
    Left,
    Empty,
}

/// A section of the body: its columns and the space between them, how it
/// starts, the master page its first page has (and its page number, if
/// it restarts), its blocks.
struct Sect<'b> {
    cols: usize,
    gap: f64,
    start: Start,
    master: Option<String>,
    number: Option<u32>,
    blocks: Vec<Entry<'b>>,
}

/// A block of the body, and what it is in a table of contents, if it is
/// in one.
#[derive(Clone, Copy)]
struct Entry<'b> {
    block: &'b Block,
    contents: Option<InContents<'b>>,
}

/// The place of a block in a table of contents: the group, whether it is
/// its title, its first or its last entry.
#[derive(Clone, Copy)]
struct InContents<'b> {
    kind: ContentsKind,
    group: &'b Group,
    title: bool,
    first: bool,
    last: bool,
}

/// `blocks` with those of the tables of contents in their places.
fn entries(blocks: &[Block]) -> Vec<Entry<'_>> {
    let mut out = Vec::with_capacity(blocks.len());
    for block in blocks {
        let Block::Group(
            group @ Group {
                kind: GroupKind::Contents(kind),
                blocks,
            },
        ) = block
        else {
            out.push(Entry {
                block,
                contents: None,
            });
            continue;
        };
        let from = usize::from(matches!(blocks.first(), Some(Block::Heading(_))));
        out.extend(blocks.iter().enumerate().map(|(k, block)| Entry {
            block,
            contents: Some(InContents {
                kind: *kind,
                group,
                title: k < from,
                first: k == from,
                last: k >= from && k + 1 == blocks.len(),
            }),
        }));
    }
    out
}

/// The page that starts with block `b`, if one.
fn start_of(b: &Block) -> Option<&PageStart> {
    match b {
        Block::Para(Para { start, .. }) | Block::Heading(Heading { start, .. }) => start.as_ref(),
        Block::Group(Group { blocks, .. }) => blocks.first().and_then(start_of),
        _ => None,
    }
}

/// What a paragraph has besides its style.
#[derive(Default)]
struct Extra<'s> {
    /// The page that starts with it, if one does.
    start: Option<&'s PageStart>,
    /// Its role, and its style if it is a heading.
    role: Role,
    style: Option<&'static str>,
    /// A list item's label: the list's number and the level.
    num: Option<(usize, usize)>,
    /// The left margin of the paragraphs of a list item, and its tab
    /// stops' origin.
    list_left: Option<f64>,
    /// The section that ends with the paragraph (`w:sectPr`).
    sect: Option<&'s str>,
    /// The runs that start it (a footnote's mark).
    lead: Option<String>,
    /// The lists it is in: whether the innermost is numbered, and how
    /// many.
    list: Option<(bool, usize)>,
}

impl Docx<'_> {
    /// The body: the blocks, in sections where the number of columns
    /// changes or a master page starts (a page of other heads and feet,
    /// a right-hand page, a restart of the page numbers), and the last
    /// section's properties.
    fn body(&mut self, blocks: &[Block]) -> String {
        let mut sections: Vec<Sect> = Vec::new();
        for entry in entries(blocks) {
            let b = entry.block;
            let page = self.page_start(b);
            // A right-hand page (LaTeX's `\cleardoublepage`) starts on the
            // next odd page.
            let right = match &page {
                Some((m, _)) => self.master(m).is_some_and(|m| m.right),
                None => self.flow.masters.is_empty() && start_of(b).is_some_and(|s| s.right),
            };
            let start = match (right, &page) {
                (true, _) => Start::OddPage,
                (false, Some(_)) => Start::NextPage,
                (false, None) => Start::Continuous,
            };
            let (master, number) = page.map_or((None, None), |(m, n)| (Some(m), n));
            match b {
                Block::Group(Group {
                    kind: GroupKind::Columns { count: n, gap, .. },
                    blocks: inner,
                }) => {
                    sections.push(Sect {
                        cols: *n,
                        gap: *gap,
                        start,
                        master,
                        number,
                        blocks: entries(inner),
                    });
                    sections.push(Sect {
                        cols: 1,
                        gap: 0.0,
                        start: Start::Continuous,
                        master: None,
                        number: None,
                        blocks: Vec::new(),
                    });
                }
                _ => {
                    let new = match sections.last() {
                        Some(s) if s.cols == 1 => {
                            start != Start::Continuous && !s.blocks.is_empty()
                        }
                        _ => true,
                    };
                    match sections.last_mut() {
                        Some(last) if !new => {
                            if last.blocks.is_empty() {
                                (last.start, last.master, last.number) = (start, master, number);
                            }
                            last.blocks.push(entry);
                        }
                        _ => sections.push(Sect {
                            cols: 1,
                            gap: 0.0,
                            start,
                            master,
                            number,
                            blocks: vec![entry],
                        }),
                    }
                }
            }
        }
        sections.retain(|s| !s.blocks.is_empty());
        if let Some(first) = sections.first_mut() {
            first.start = Start::First;
        }
        self.even_odd = self.flow.masters.iter().any(|m| {
            m.header.as_ref().is_some_and(|h| h.left.is_some())
                || m.footer.as_ref().is_some_and(|h| h.left.is_some())
        });
        // The master page the pages go on with (after a section's first).
        let mut cont = self
            .flow
            .masters
            .first()
            .map_or(String::new(), |m| m.name.clone());
        let mut out = String::new();
        let last = sections.len().saturating_sub(1);
        for (k, sect) in sections.iter().enumerate() {
            let (first, main) = match &sect.master {
                Some(m) => {
                    let next = self
                        .master(m)
                        .and_then(|x| x.next.clone())
                        .unwrap_or_else(|| m.clone());
                    (m.clone(), next)
                }
                None => (cont.clone(), cont.clone()),
            };
            cont = main.clone();
            let sect_xml = self.sect_pr(
                sect.cols,
                sect.gap,
                sect.start,
                (&first, &main),
                sect.number,
            );
            if k == last {
                self.blocks(&mut out, &sect.blocks, None);
                out.push_str(&sect_xml);
            } else {
                // A section's properties are in its last paragraph.
                self.blocks(&mut out, &sect.blocks, Some(&sect_xml));
            }
        }
        if sections.is_empty() {
            let xml = self.sect_pr(1, 0.0, Start::First, (&cont, &cont), None);
            out.push_str(&xml);
        }
        out
    }

    /// The master page of name `name`.
    fn master(&self, name: &str) -> Option<&Master> {
        self.flow.masters.iter().find(|m| m.name == name)
    }

    /// The master page block `b` starts, and the page number it restarts
    /// at.
    fn page_start(&self, b: &Block) -> Option<(String, Option<u32>)> {
        let start = start_of(b)?;
        Some((start.master.clone()?, start.number))
    }

    /// The relationship id of the header (`head`) or footer part of
    /// master page `master` of kind `kind`, made at its first use; `None`
    /// if the master page has none (and `kind` is not `Empty`).
    fn head_foot(&mut self, master: &str, head: bool, kind: Kind) -> Option<String> {
        let key = (master.to_owned(), head, kind);
        if let Some(id) = self.head_feet.get(&key) {
            return Some(id.clone());
        }
        let mut blocks: Vec<Block> = match kind {
            Kind::Empty => Vec::new(),
            _ => {
                let m = self.master(master)?;
                let e: &HeadFoot = if head {
                    m.header.as_ref()?
                } else {
                    m.footer.as_ref()?
                };
                match (kind, &e.left) {
                    (Kind::Left, Some(l)) => l.clone(),
                    _ => e.blocks.clone(),
                }
            }
        };
        let (element, rel_kind, ctype_name) = if head {
            ("hdr", rel::HEADER, ctype::HEADER)
        } else {
            ("ftr", rel::FOOTER, ctype::FOOTER)
        };
        let n = self.head_feet.keys().filter(|k| k.1 == head).count() + 1;
        let part = format!("word/{}{n}.xml", if head { "header" } else { "footer" });
        let saved = std::mem::replace(&mut self.part, part.clone());
        let mut xml = String::new();
        for b in &mut blocks {
            if let Block::Para(p) = b {
                label_in_title(&mut p.content);
            }
            self.block(&mut xml, b);
        }
        if !xml.ends_with("</w:p>") {
            xml.push_str("<w:p/>");
        }
        self.part = saved;
        self.pkg.add_part(
            &part,
            ctype_name,
            format!("{XML_HEAD}<w:{element} {NAMESPACES}>{xml}</w:{element}>\n"),
        );
        let id = self.pkg.relate(DOCUMENT, rel_kind, &part);
        self.head_feet.insert(key, id.clone());
        Some(id)
    }

    /// A section's properties: the headers and footers of its first
    /// page's master page and of the master page of the pages after it
    /// (`masters`), how it starts, the page, its margins, the page
    /// numbers' format and restart, the columns.
    fn sect_pr(
        &mut self,
        cols: usize,
        gap: f64,
        start: Start,
        (first, main): (&str, &str),
        number: Option<u32>,
    ) -> String {
        let f = self.flow;
        let right = (f.page.width - f.page.text_left - f.page.text_width).max(0.0);
        let orient = if f.page.width > f.page.height {
            " w:orient=\"landscape\""
        } else {
            ""
        };
        // CT_SectPr: headerReference and footerReference, type, pgSz,
        // pgMar, pgNumType, cols, titlePg, in this order.
        let mut s = String::from("<w:sectPr>");
        let mut title_page = false;
        let (mut header, mut footer) = (f.page.margin_top / 2.0, f.page.margin_bottom / 2.0);
        if let (Some(fm), Some(mm)) = (self.master(first).cloned(), self.master(main).cloned()) {
            // The first page has its own where its master page is not the
            // next pages'.
            title_page = fm.name != mm.name;
            for head in [true, false] {
                let element = if head { "header" } else { "footer" };
                let has = |m: &Master| {
                    if head {
                        m.header.is_some()
                    } else {
                        m.footer.is_some()
                    }
                };
                let main_kind = if has(&mm) { Kind::Main } else { Kind::Empty };
                let mut refs = vec![("default", main_kind)];
                if self.even_odd {
                    refs.push(("even", if has(&mm) { Kind::Left } else { Kind::Empty }));
                }
                if title_page {
                    refs.push(("first", if has(&fm) { Kind::Main } else { Kind::Empty }));
                }
                for (ty, kind) in refs {
                    let m = if ty == "first" { &fm.name } else { &mm.name };
                    if let Some(id) = self.head_foot(m, head, kind) {
                        let _ = write!(s, "<w:{element}Reference w:type=\"{ty}\" r:id=\"{id}\"/>");
                    }
                }
            }
            // The header's and footer's distances from the page's edge.
            let with = |m: &Master, head: bool| {
                if head {
                    m.header.as_ref().map(|_| m.margin_top)
                } else {
                    m.footer.as_ref().map(|_| m.margin_bottom)
                }
            };
            if let Some(h) = with(&mm, true).or_else(|| with(&fm, true)) {
                header = h;
            }
            if let Some(h) = with(&mm, false).or_else(|| with(&fm, false)) {
                footer = h;
            }
        }
        match start {
            Start::Continuous => s.push_str("<w:type w:val=\"continuous\"/>"),
            Start::OddPage => s.push_str("<w:type w:val=\"oddPage\"/>"),
            Start::NextPage | Start::First => {}
        }
        let _ = write!(
            s,
            "<w:pgSz w:w=\"{}\" w:h=\"{}\"{orient}/>\
             <w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/>",
            twips(f.page.width),
            twips(f.page.height),
            twips(f.page.margin_top),
            twips(right),
            twips(f.page.margin_bottom),
            twips(f.page.text_left),
            twips(header.max(0.0)),
            twips(footer.max(0.0)),
        );
        let roman = self
            .master(main)
            .is_some_and(|m| m.format == NumberFormat::LowerRoman);
        if roman || number.is_some() {
            s.push_str("<w:pgNumType");
            if roman {
                s.push_str(" w:fmt=\"lowerRoman\"");
            }
            if let Some(n) = number {
                let _ = write!(s, " w:start=\"{n}\"");
            }
            s.push_str("/>");
        }
        if cols > 1 {
            let _ = write!(s, "<w:cols w:num=\"{cols}\" w:space=\"{}\"/>", twips(gap));
        }
        if title_page {
            s.push_str("<w:titlePg/>");
        }
        s.push_str("</w:sectPr>");
        s
    }

    /// Blocks, the last paragraph ending section `sect` (an empty one
    /// where the last block is not a paragraph).
    fn blocks(&mut self, out: &mut String, blocks: &[Entry], sect: Option<&str>) {
        for (k, entry) in blocks.iter().enumerate() {
            let b = entry.block;
            let last = k + 1 == blocks.len();
            // A table of contents: a field (`TOC`) whose value is its
            // entries, the heading before them `TOC Heading`.
            self.contents = entry.contents.map(|c| c.kind);
            if let Some(c) = entry.contents
                && let Some(instruction) = contents_field(c.group)
            {
                if c.title {
                    self.next.style = Some("TOCHeading");
                }
                if c.first {
                    self.next.lead = Some(format!(
                        "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {} </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>",
                        escape(&instruction)
                    ));
                }
                if c.last {
                    self.next.tail =
                        Some("<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>".to_owned());
                }
            }
            match b {
                Block::Para(Para {
                    role,
                    style: s,
                    content: l,
                    start,
                    ..
                }) if last && sect.is_some() => self.para(
                    out,
                    *s,
                    l,
                    Extra {
                        role: role.clone(),
                        sect,
                        start: start.as_ref(),
                        ..Extra::default()
                    },
                ),
                Block::Heading(Heading {
                    level,
                    style: s,
                    content: l,
                    start,
                    ..
                }) if last && sect.is_some() => self.para(
                    out,
                    *s,
                    l,
                    Extra {
                        style: Some(heading(*level)),
                        sect,
                        start: start.as_ref(),
                        ..Extra::default()
                    },
                ),
                b => {
                    self.block(out, b);
                    if last && let Some(sect) = sect {
                        let _ = write!(
                            out,
                            "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>{sect}</w:pPr></w:p>"
                        );
                    }
                }
            }
        }
    }

    fn block(&mut self, out: &mut String, b: &Block) {
        match b {
            Block::Para(Para {
                role,
                style: s,
                content: l,
                start,
                ..
            }) => self.para(
                out,
                *s,
                l,
                Extra {
                    role: role.clone(),
                    start: start.as_ref(),
                    ..Extra::default()
                },
            ),
            Block::Heading(Heading {
                level,
                style: s,
                content: l,
                start,
                ..
            }) => self.para(
                out,
                *s,
                l,
                Extra {
                    style: Some(heading(*level)),
                    start: start.as_ref(),
                    ..Extra::default()
                },
            ),
            Block::List(l) => {
                let levels = self.flow.levels(l);
                let num = self.numbering(levels);
                self.list(out, num, 0, l, levels);
            }
            Block::Table(t) => {
                // Two tables in a row would be one.
                if out.ends_with("</w:tbl>") {
                    out.push_str(SPACER);
                }
                self.table(out, t);
            }
            // Columns in a cell or a list: their text in one column.
            Block::Group(Group { kind, blocks }) => {
                let saved = self.contents;
                if let GroupKind::Contents(kind) = kind {
                    self.contents = Some(*kind);
                }
                blocks.iter().for_each(|b| self.block(out, b));
                self.contents = saved;
            }
        }
    }

    /// The items of `list`, at `level` of numbering `num`, whose levels
    /// are `levels`.
    fn list(
        &mut self,
        out: &mut String,
        mut num: usize,
        level: usize,
        list: &List,
        levels: &[ListLevel],
    ) {
        let (left, _) = level_indent(levels.get(level), level);
        let numbered = matches!(
            levels.get(level),
            Some(ListLevel {
                label: Label::Number { .. },
                ..
            })
        );
        for item in &list.items {
            let mut labelled = false;
            if let Some(v) = item.value {
                // A list of the same levels that starts at the number.
                num = self.numbering.restarted(num, level.min(8), v);
            }
            for b in &item.blocks {
                match b {
                    Block::Para(Para {
                        style: s,
                        content: l,
                        start,
                        ..
                    })
                    | Block::Heading(Heading {
                        style: s,
                        content: l,
                        start,
                        ..
                    }) => {
                        let (role, style) = match b {
                            Block::Para(p) => (p.role.clone(), None),
                            Block::Heading(h) => (Role::Body, Some(heading(h.level))),
                            _ => (Role::Body, None),
                        };
                        let first = !labelled;
                        labelled = true;
                        self.para(
                            out,
                            *s,
                            l,
                            Extra {
                                role,
                                style,
                                num: first.then_some((num, level.min(8))),
                                list_left: Some(left),
                                list: Some((numbered, level + 1)),
                                start: start.as_ref(),
                                ..Extra::default()
                            },
                        );
                    }
                    Block::List(inner) if inner.style == list.style => {
                        self.list(out, num, level + 1, inner, levels);
                    }
                    // (Labelled otherwise: a numbering of its own.)
                    Block::List(inner) => {
                        let flow = self.flow;
                        let own = flow.list_styles.get(inner.style);
                        let own = own.map_or(levels, |s| &s.levels[..]);
                        let num = self.numbering(own);
                        self.list(out, num, level + 1, inner, own);
                    }
                    b => self.block(out, b),
                }
            }
        }
    }

    /// The number of a list with `levels`.
    fn numbering(&mut self, levels: &[ListLevel]) -> usize {
        let mut numbering = std::mem::take(&mut self.numbering);
        let id = numbering.list(levels, &mut |file, size| self.pic_bullet(file, size));
        self.numbering = numbering;
        id
    }

    /// The id of the picture bullet of picture `file` shown at `size`
    /// (`w:numPicBullet`, an inline drawing related to the numbering's
    /// part).
    fn pic_bullet(&mut self, file: &str, (w, h): (f64, f64)) -> Option<usize> {
        if let Some(k) = self.pic_bullets.iter().position(|(f, _)| f == file) {
            return Some(k);
        }
        let (w, h) = if w > 0.0 && h > 0.0 {
            (w, h)
        } else {
            (9.0, 9.0)
        };
        // A VML image (`w:pict`), as readers know picture bullets; its PNG
        // image for an SVG picture.
        let (part, png) = self.media_part(file, w)?;
        let id = self
            .pkg
            .relate(NUMBERING, rel::IMAGE, png.as_deref().unwrap_or(&part));
        let drawing = format!(
            "<w:pict><v:shape xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" \
             id=\"bullet{}\" style=\"width:{}pt;height:{}pt\" o:bullet=\"t\"><v:imagedata r:id=\"{id}\" o:title=\"\"/></v:shape></w:pict>",
            self.pic_bullets.len(),
            (w * 100.0).round() / 100.0,
            (h * 100.0).round() / 100.0
        );
        let k = self.pic_bullets.len();
        self.pic_bullets.push((
            file.to_owned(),
            format!("<w:numPicBullet w:numPicBulletId=\"{k}\">{drawing}</w:numPicBullet>"),
        ));
        Some(k)
    }

    /// A paragraph of style `s` with content `l`: of the Word style of
    /// its role, with what it has of its own against that style.
    fn para(&mut self, out: &mut String, s: usize, l: &[Inline], extra: Extra) {
        let st = &self.flow.para_styles[s];
        let next = std::mem::take(&mut self.next);
        let lead = extra.lead.or(next.lead);
        // Its role's style.
        let style = next.style.or(extra.style).unwrap_or_else(|| {
            wordstyles::word_style(role_style(
                &extra.role,
                &Place {
                    in_cell: self.in_cell,
                    list: extra.list,
                    contents: self.contents,
                    indented: st.indent > 0.5,
                },
            ))
        });
        // CT_PPrBase: pStyle, keepNext, pageBreakBefore, numPr, pBdr, shd,
        // tabs, bidi, spacing, ind, jc; then (CT_PPr) sectPr. In this order.
        let mut p = String::new();
        if style != "Normal" {
            let _ = write!(p, "<w:pStyle w:val=\"{style}\"/>");
        }
        if st.keep {
            p.push_str("<w:keepNext/>");
        }
        // A right-hand page's paragraph starts its section, which starts
        // the page.
        if extra
            .start
            .is_some_and(|p| !(p.right || p.master.is_some()) || self.part != DOCUMENT)
        {
            p.push_str("<w:pageBreakBefore/>");
        }
        if let Some((num, level)) = extra.num {
            let _ = write!(
                p,
                "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{num}\"/></w:numPr>"
            );
        }
        // A box's paragraph: its rules and background. Word draws a
        // border outside the text (the space between them its `w:space`):
        // the text is inset by the rule and that space.
        let (inset_left, inset_right) = match self.frames.get(&s) {
            Some(f) => {
                p.push_str(&box_borders(f));
                let w = |k: usize| f.rules[k].as_ref().map_or(0.0, |r| r.0);
                (w(2) + f.padding[2].min(31.0), w(3) + f.padding[3].min(31.0))
            }
            None => (0.0, 0.0),
        };
        // ODF measures tab stops from the paragraph's left margin, Word
        // from the page's.
        let left = extra.list_left.unwrap_or(st.margin_left) + inset_left;
        // A drop cap: its letters and the rest of the line. TeX's
        // paragraph starts its first line after the letters, where the
        // frame is.
        let drop = st.drop.and_then(|d| {
            (extra.num.is_none() && lead.is_none())
                .then(|| split_drop(l, d.characters))
                .flatten()
                .map(|(cap, rest)| (d, cap, rest))
        });
        let indent = if drop.is_some() { 0.0 } else { st.indent };
        // Its properties, and those it has of its own against its
        // style's (a list item's margins are its numbering's).
        let margins = extra
            .num
            .is_none()
            .then_some((left, st.margin_right + inset_right, indent));
        let props = para_props(st, margins, left);
        if let Some(seen) = self.collect.as_mut() {
            let mut runs = Vec::new();
            roles::runs(l, self.flow, &mut runs);
            seen.push(Seen {
                style,
                para: props.clone(),
                runs,
            });
        }
        let own = self.styles.roles.para_own(style, &props);
        let (tabs, rest) = self.styles.ppr(style, &own);
        p.push_str(&tabs);
        if st.rtl {
            p.push_str("<w:bidi/>");
        }
        p.push_str(&rest);
        if let Some(sect) = extra.sect {
            p.push_str(sect);
        }
        // A drop cap: its letters a paragraph of their own in a frame
        // (Part 1, 17.3.1.11), before the paragraph.
        let mut l = l;
        let rest;
        if let Some((drop, cap, after)) = drop {
            let st = st.clone();
            self.drop_cap(out, &st, drop, &cap);
            rest = after;
            l = &rest;
        }
        out.push_str("<w:p>");
        if !p.is_empty() {
            let _ = write!(out, "<w:pPr>{p}</w:pPr>");
        }
        if let Some(lead) = lead {
            out.push_str(&lead);
        }
        let saved = std::mem::replace(&mut self.style, style);
        let joined = joined_rows(l);
        let l = joined.as_deref().unwrap_or(l);
        match alone(l) {
            Some(f) => self.math_paragraph(out, st, l, f),
            None => self.inlines(out, l),
        }
        self.style = saved;
        if let Some(tail) = next.tail {
            out.push_str(&tail);
        }
        out.push_str("</w:p>");
    }

    /// The paragraph of drop cap `drop`, of text `cap`: the
    /// letters in the size that makes a capital as high as the lines
    /// (Word draws them in their run's size).
    fn drop_cap(&mut self, out: &mut String, st: &ParaStyle, drop: Drop, cap: &[Inline]) {
        let lines = drop.lines.max(2);
        let (text, size) = match cap.first() {
            Some(Inline::Text(t, s)) => (t.clone(), *s),
            _ => return,
        };
        let mut style = self.flow.text_styles[size].clone();
        let small = style.size.unwrap_or(10.0);
        let line = st.line.map(Line::value).filter(|l| *l > 0.0);
        let line = line.unwrap_or(1.2 * small);
        // The capitals' height from the first line's capitals to the
        // last line's baseline; a capital's height is about 0.7 of the
        // font's size.
        let big = ((lines - 1) as f64 * line + 0.7 * small) / 0.7;
        style.size = Some(big);
        style.raise = 0.0;
        let rpr = run_props(&style);
        // CT_PPrBase: keepNext, framePr, spacing, in this order.
        let _ = write!(
            out,
            "<w:p><w:pPr><w:keepNext/><w:framePr w:dropCap=\"drop\" w:lines=\"{lines}\" w:hSpace=\"{}\" \
             w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"text\"/>\
             <w:spacing w:before=\"{}\" w:after=\"0\" w:line=\"{}\" w:lineRule=\"exact\"/></w:pPr>\
             <w:r>{rpr}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            twips(drop.distance.max(0.0)),
            twips(st.margin_top.max(0.0)),
            twips(lines as f64 * line),
            escape(&text)
        );
    }

    /// Content of a paragraph.
    fn inlines(&mut self, out: &mut String, l: &[Inline]) {
        let joined = joined_rows(l);
        let l = joined.as_deref().unwrap_or(l);
        // Text of the same properties is one run.
        let mut run: Option<(String, String)> = None;
        let flush = |run: &mut Option<(String, String)>, out: &mut String| {
            if let Some((rpr, text)) = run.take() {
                let _ = write!(
                    out,
                    "<w:r>{rpr}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    escape(&text)
                );
            }
        };
        for i in l {
            if let Inline::Text(t, s) = i {
                for (t, bold, italic) in plain_math(t) {
                    let mut style = self.flow.text_styles[*s].clone();
                    style.bold |= bold;
                    style.italic |= italic;
                    let rpr = self
                        .styles
                        .rpr(self.style, &style, bold || italic, self.in_link);
                    match &mut run {
                        Some((r, text)) if *r == rpr => text.push_str(&t),
                        _ => {
                            flush(&mut run, out);
                            run = Some((rpr, t));
                        }
                    }
                }
                continue;
            }
            flush(&mut run, out);
            match field_of(i) {
                Inline::Text(..) => {}
                Inline::Field(Field::Number { name }, inner) => {
                    let mut text = String::new();
                    self.inlines(&mut text, inner);
                    out.push_str(&self.bookmarked(name, &text));
                }
                Inline::Link(to, inner) => {
                    if let Some(name) = to.anchor() {
                        let b = self.bookmark(name);
                        let _ = write!(out, "<w:hyperlink w:anchor=\"{}\">", escape(&b));
                    } else {
                        let id = self
                            .pkg
                            .relate_external(&self.part, rel::HYPERLINK, &to.href());
                        let _ = write!(out, "<w:hyperlink r:id=\"{id}\">");
                    }
                    // A link in a link: its text.
                    let flat: Vec<Inline> = inner
                        .iter()
                        .flat_map(|i| match i {
                            Inline::Link(_, l) => l.clone(),
                            i => vec![i.clone()],
                        })
                        .collect();
                    let saved = std::mem::replace(&mut self.in_link, to.anchor().is_none());
                    self.inlines(out, &flat);
                    self.in_link = saved;
                    out.push_str("</w:hyperlink>");
                }
                Inline::Picture(p) => self.picture(out, p),
                Inline::Note(n) => self.note(out, n),
                Inline::Anchor(name) => {
                    let b = self.bookmarked(name, "");
                    out.push_str(&b);
                }
                Inline::Formula(f) => self.formula(out, f, l),
                Inline::Page(_) => {}
                Inline::Break => out.push_str("<w:r><w:br/></w:r>"),
                Inline::Tab => out.push_str("<w:r><w:tab/></w:r>"),
                Inline::Field(field, inner) => {
                    // A complex field (Part 1, 17.16.18): its instruction,
                    // then its value as the reader last computed it.
                    let rpr = inner
                        .iter()
                        .find_map(|i| match i {
                            Inline::Text(_, s) => Some(self.styles.rpr(
                                self.style,
                                &self.flow.text_styles[*s],
                                false,
                                false,
                            )),
                            _ => None,
                        })
                        .unwrap_or_default();
                    let _ = write!(
                        out,
                        "<w:r>{rpr}<w:fldChar w:fldCharType=\"begin\"/></w:r>\
                         <w:r>{rpr}<w:instrText xml:space=\"preserve\"> {} </w:instrText></w:r>\
                         <w:r>{rpr}<w:fldChar w:fldCharType=\"separate\"/></w:r>",
                        escape(&self.instruction(field))
                    );
                    self.inlines(out, inner);
                    let _ = write!(out, "<w:r>{rpr}<w:fldChar w:fldCharType=\"end\"/></w:r>");
                }
            }
        }
        flush(&mut run, out);
    }

    /// `runs` in the bookmark of anchor `name`.
    fn bookmarked(&mut self, name: &str, runs: &str) -> String {
        let b = escape(&self.bookmark(name));
        self.bookmark_id += 1;
        let id = self.bookmark_id;
        format!(
            "<w:bookmarkStart w:id=\"{id}\" w:name=\"{b}\"/>{runs}<w:bookmarkEnd w:id=\"{id}\"/>"
        )
    }

    /// The instruction of field `f`; those of references go to their
    /// places (`\h`), a number keeps the format of the text around it.
    fn instruction(&mut self, f: &Field) -> String {
        let Field::Reference { to, what } = f else {
            return instruction(f);
        };
        let b = self.bookmark(to);
        match what {
            Referred::Item => format!("REF {b} \\r \\h"),
            Referred::Page | Referred::NotePage => format!("PAGEREF {b} \\h"),
            Referred::Number => format!("REF {b} \\h \\* MERGEFORMAT"),
            Referred::Note => format!("NOTEREF {b} \\h"),
        }
    }

    /// The bookmark of anchor `name`: Word's names are letters, digits
    /// and underscores, start with a letter (an underscore makes a
    /// hidden bookmark) and have at most 40 characters.
    fn bookmark(&mut self, name: &str) -> String {
        if let Some(b) = self.bookmarks.get(name) {
            return b.clone();
        }
        let mut b: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        if !b.starts_with(|c: char| c.is_ascii_alphabetic()) {
            b.insert_str(0, "b_");
        }
        b.truncate(40);
        let mut k = 1;
        let base = b.clone();
        while self.bookmark_names.contains(&b) {
            k += 1;
            let suffix = format!("_{k}");
            b = base.chars().take(40 - suffix.len()).collect::<String>() + &suffix;
        }
        self.bookmark_names.insert(b.clone());
        self.bookmarks.insert(name.to_owned(), b.clone());
        b
    }

    /// A note: its reference here, its text in the part of the footnotes or
    /// the end notes.
    fn note(&mut self, out: &mut String, note: &Note) {
        let blocks = &note.blocks;
        if self.part == FOOTNOTES || self.part == ENDNOTES {
            // A note in a note: its text where it is.
            for b in blocks {
                if let Block::Para(Para { content: l, .. }) = b {
                    self.inlines(out, l);
                }
            }
            return;
        }
        // The names of the elements and styles of the notes of its kind.
        let (part, el, name) = if note.endnote {
            (ENDNOTES, "endnote", "Endnote")
        } else {
            (FOOTNOTES, "footnote", "Footnote")
        };
        let kind = usize::from(note.endnote);
        self.note_ids[kind] += 1;
        // Word numbers notes 1, 2, ...: LaTeX's other marks (symbols, a
        // number that restarts) follow the reference.
        let custom = (!note.automatic).then(|| note.label.trim().to_owned());
        let mark = Mark {
            id: self.note_ids[kind],
            custom,
        };
        let reference = match &mark.custom {
            None => format!(
                "<w:r><w:rPr><w:rStyle w:val=\"{name}Reference\"/></w:rPr><w:{el}Reference w:id=\"{}\"/></w:r>",
                mark.id
            ),
            Some(c) => format!(
                "<w:r><w:rPr><w:rStyle w:val=\"{name}Reference\"/></w:rPr><w:{el}Reference w:customMarkFollows=\"1\" w:id=\"{}\"/><w:t>{}</w:t></w:r>",
                mark.id,
                escape(c)
            ),
        };
        match &note.name {
            Some(name) => out.push_str(&self.bookmarked(name, &reference)),
            None => out.push_str(&reference),
        }
        // The mark in the note's text, in the size of the text.
        let size = first_size(self.flow, blocks).map_or(String::new(), |s| {
            let hp = half_points(s).max(2);
            format!("<w:sz w:val=\"{hp}\"/><w:szCs w:val=\"{hp}\"/>")
        });
        // (Not raised, and followed by the configuration's suffix, where
        // the notes set their numbers in their text: babel-french's `1. `.)
        let raised = format!("<w:rStyle w:val=\"{name}Reference\"/>");
        let (style, after) = match &self.flow.notes.suffix {
            Some(s) if !note.endnote => ("<w:vertAlign w:val=\"baseline\"/>", s.as_str()),
            _ => (raised.as_str(), " "),
        };
        let own_mark = match &mark.custom {
            None => format!("<w:r><w:rPr>{style}{size}</w:rPr><w:{el}Ref/></w:r>"),
            Some(c) => format!(
                "<w:r><w:rPr>{style}{size}</w:rPr><w:t>{}</w:t></w:r>",
                escape(c)
            ),
        } + &format!(
            "<w:r>{}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
            if size.is_empty() {
                String::new()
            } else {
                format!("<w:rPr>{size}</w:rPr>")
            },
            escape(after)
        );
        let saved = std::mem::replace(&mut self.part, part.to_owned());
        let text_style = if note.endnote {
            "EndnoteText"
        } else {
            "FootnoteText"
        };
        let mut text = String::new();
        let mut lead = Some(own_mark);
        for b in blocks {
            match b {
                Block::Para(Para {
                    style: s,
                    content: l,
                    ..
                }) if lead.is_some() => self.para(
                    &mut text,
                    *s,
                    l,
                    Extra {
                        style: Some(text_style),
                        lead: lead.take(),
                        ..Extra::default()
                    },
                ),
                Block::Para(Para {
                    style: s,
                    content: l,
                    ..
                }) => self.para(
                    &mut text,
                    *s,
                    l,
                    Extra {
                        style: Some(text_style),
                        ..Extra::default()
                    },
                ),
                b => self.block(&mut text, b),
            }
        }
        if let Some(lead) = lead {
            let _ = write!(
                text,
                "<w:p><w:pPr><w:pStyle w:val=\"{text_style}\"/></w:pPr>{lead}</w:p>"
            );
        }
        self.part = saved;
        let _ = write!(
            self.notes[kind],
            "<w:{el} w:id=\"{}\">{text}</w:{el}>",
            mark.id
        );
    }

    /// A picture in the line, on the baseline (lowered by its depth).
    fn picture(&mut self, out: &mut String, p: &Picture) {
        let (file, alt) = (p.resource.as_str(), p.text());
        let (w, h, above) = (p.width, p.height, p.above);
        let Some((part, png)) = self.media_part(file, w) else {
            // A picture that is not there: its text.
            if !alt.is_empty() {
                let _ = write!(
                    out,
                    "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    escape(alt)
                );
            }
            return;
        };
        let blip = match &png {
            Some(png) => {
                let png_id = self.pkg.relate(&self.part, rel::IMAGE, png);
                let svg_id = self.pkg.relate(&self.part, rel::IMAGE, &part);
                format!(
                    "<a:blip r:embed=\"{png_id}\"><a:extLst><a:ext uri=\"{SVG_EXT}\">\
                     <asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" r:embed=\"{svg_id}\"/>\
                     </a:ext></a:extLst></a:blip>"
                )
            }
            None => {
                let id = self.pkg.relate(&self.part, rel::IMAGE, &part);
                format!("<a:blip r:embed=\"{id}\"/>")
            }
        };
        self.drawings += 1;
        let n = self.drawings;
        let alt = escape(&alt.split_whitespace().collect::<Vec<_>>().join(" "));
        let (cx, cy) = (emu(w.max(0.1)), emu(h.max(0.1)));
        // Raised or lowered: its bottom at the baseline less its depth.
        let position = half_points(above - h);
        let rpr = if position != 0 {
            format!("<w:rPr><w:position w:val=\"{position}\"/></w:rPr>")
        } else {
            String::new()
        };
        // CT_Inline: extent, effectExtent, docPr, cNvGraphicFramePr,
        // graphic; pic:pic: nvPicPr, blipFill, spPr. In this order.
        let _ = write!(
            out,
            "<w:r>{rpr}<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
             <wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>\
             <wp:docPr id=\"{n}\" name=\"Picture {n}\" descr=\"{alt}\"/>\
             <wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
             <pic:pic><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"Picture {n}\" descr=\"{alt}\"/><pic:cNvPicPr/></pic:nvPicPr>\
             <pic:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
             <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
             </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
        );
    }

    /// The media part of picture `file` (shown `width` points wide), and
    /// for an SVG picture its PNG image.
    fn media_part(&mut self, file: &str, width: f64) -> Option<(String, Option<String>)> {
        // (The first pass draws no pictures.)
        if self.collect.is_some() {
            return None;
        }
        if let Some(m) = self.media.get(file) {
            return Some(m.clone());
        }
        let Resource {
            media_type: mime,
            data,
        } = self.flow.resources.get(file)?;
        let n = self.media.len() + 1;
        let m = match *mime {
            "image/svg+xml" => {
                let png = svg_png(data, width)?;
                let (svg_part, png_part) = (
                    format!("word/media/image{n}.svg"),
                    format!("word/media/image{n}.png"),
                );
                self.pkg.add_media(&svg_part, mime, data.clone());
                self.pkg.add_media(&png_part, "image/png", png);
                (svg_part, Some(png_part))
            }
            "image/png" | "image/jpeg" | "image/gif" => {
                let ext = match *mime {
                    "image/png" => "png",
                    "image/jpeg" => "jpeg",
                    _ => "gif",
                };
                let part = format!("word/media/image{n}.{ext}");
                self.pkg.add_media(&part, mime, data.clone());
                (part, None)
            }
            _ => return None,
        };
        self.media.insert(file.to_owned(), m.clone());
        Some(m)
    }

    /// A table: its grid, its rows and cells, the cells a cell spans
    /// down continued (`w:vMerge`).
    fn table(&mut self, out: &mut String, table: &Table) {
        let rows = &table.rows;
        let columns = rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.columns.max(1)).sum::<usize>())
            .max()
            .unwrap_or(0)
            .max(table.columns.len())
            .max(1);
        let mut widths = table.columns.clone();
        widths.resize(columns, 36.0);
        let grid = place(rows, columns);
        // Columns of one line of text (no padding): a point more, for
        // readers whose words are wider than TeX's break a word that
        // just fits.
        for (c, w) in widths.iter_mut().enumerate() {
            let single = !grid
                .iter()
                .flatten()
                .any(|p| p.col == c && (p.cell.padding.0 > 0.0 || p.cell.padding.1 > 0.0));
            if single {
                *w += 1.0;
            }
        }
        let total: f64 = widths.iter().sum();
        // CT_TblPr: tblW, jc, tblInd, tblBorders, tblLayout, tblCellMar,
        // in this order.
        out.push_str("<w:tbl><w:tblPr>");
        let _ = write!(out, "<w:tblW w:w=\"{}\" w:type=\"dxa\"/>", twips(total));
        match table.position {
            Position::Centred => out.push_str("<w:jc w:val=\"center\"/>"),
            Position::Left(m) => {
                let _ = write!(out, "<w:tblInd w:w=\"{}\" w:type=\"dxa\"/>", twips(m));
            }
        }
        out.push_str(
            "<w:tblBorders><w:top w:val=\"nil\"/><w:left w:val=\"nil\"/><w:bottom w:val=\"nil\"/>\
             <w:right w:val=\"nil\"/><w:insideH w:val=\"nil\"/><w:insideV w:val=\"nil\"/></w:tblBorders>\
             <w:tblLayout w:type=\"fixed\"/>\
             <w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"0\" w:type=\"dxa\"/>\
             <w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar>\
             </w:tblPr><w:tblGrid>",
        );
        for w in &widths {
            let _ = write!(out, "<w:gridCol w:w=\"{}\"/>", twips(*w));
        }
        out.push_str("</w:tblGrid>");
        for (r, row) in grid.iter().enumerate() {
            out.push_str("<w:tr>");
            // CT_TrPr is a choice: any order.
            let mut trpr = String::new();
            if let Some(h) = rows[r].height {
                let _ = write!(
                    trpr,
                    "<w:trHeight w:val=\"{}\" w:hRule=\"atLeast\"/>",
                    twips(h)
                );
            }
            if r < table.header_rows {
                trpr.push_str("<w:tblHeader/>");
            }
            if !trpr.is_empty() {
                let _ = write!(out, "<w:trPr>{trpr}</w:trPr>");
            }
            for p in row {
                let end = (p.col + p.span).min(columns);
                self.cell(out, p, &widths[p.col.min(end)..end]);
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
    }

    /// A cell over the grid columns of `widths`.
    fn cell(&mut self, out: &mut String, p: &Placed, widths: &[f64]) {
        let cell = p.cell;
        let width: f64 = widths.iter().sum();
        // CT_TcPr: tcW, gridSpan, vMerge, tcBorders, shd, tcMar, in this
        // order.
        let _ = write!(
            out,
            "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>",
            twips(width)
        );
        if widths.len() > 1 {
            let _ = write!(out, "<w:gridSpan w:val=\"{}\"/>", widths.len());
        }
        match p.merge {
            Merge::Restart => out.push_str("<w:vMerge w:val=\"restart\"/>"),
            Merge::Continue => out.push_str("<w:vMerge/>"),
            Merge::None => {}
        }
        // CT_TcBorders: top, left, bottom, right.
        let mut borders = String::new();
        for (side, r) in [
            ("top", p.rules[0]),
            ("left", p.rules[2]),
            ("bottom", p.rules[1]),
            ("right", p.rules[3]),
        ] {
            if r == Rule::Double {
                let _ = write!(
                    borders,
                    "<w:{side} w:val=\"double\" w:sz=\"{}\" w:space=\"0\" w:color=\"000000\"/>",
                    eighths(0.4)
                );
            } else if let Rule::Single(w) = r {
                let _ = write!(
                    borders,
                    "<w:{side} w:val=\"single\" w:sz=\"{}\" w:space=\"0\" w:color=\"000000\"/>",
                    eighths(w)
                );
            } else {
                let _ = write!(borders, "<w:{side} w:val=\"nil\"/>");
            }
        }
        let _ = write!(out, "<w:tcBorders>{borders}</w:tcBorders>");
        if let Some(bg) = &cell.background {
            let _ = write!(
                out,
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>",
                color(bg)
            );
        }
        let (l, r) = cell.padding;
        if l > 0.0 || r > 0.0 {
            let _ = write!(
                out,
                "<w:tcMar><w:left w:w=\"{}\" w:type=\"dxa\"/><w:right w:w=\"{}\" w:type=\"dxa\"/></w:tcMar>",
                twips(l),
                twips(r)
            );
        }
        out.push_str("</w:tcPr>");
        let blocks = match p.merge {
            Merge::Continue => &[][..],
            _ => &cell.blocks[..],
        };
        let saved = std::mem::replace(&mut self.in_cell, true);
        for b in blocks {
            self.block(out, b);
        }
        self.in_cell = saved;
        // A cell ends with a paragraph.
        if !matches!(
            blocks.last(),
            Some(Block::Para(..) | Block::Heading(..) | Block::List(..))
        ) {
            out.push_str("<w:p><w:pPr><w:pStyle w:val=\"TableContents\"/></w:pPr></w:p>");
        }
        out.push_str("</w:tc>");
    }

    /// The package: the document, its styles, numbering, footnotes and
    /// settings, the properties.
    fn finish(mut self, document: String) -> Vec<u8> {
        let f = self.flow;
        self.pkg.add_part(DOCUMENT, ctype::DOCUMENT, document);
        self.pkg.relate("", rel::OFFICE_DOCUMENT, DOCUMENT);
        self.pkg
            .add_part("word/styles.xml", ctype::STYLES, styles(f, &self.styles));
        self.pkg.relate(DOCUMENT, rel::STYLES, "word/styles.xml");
        // CT_Numbering: the picture bullets first.
        let pics: String = self.pic_bullets.iter().map(|(_, x)| x.as_str()).collect();
        if let Some(n) = self.numbering.xml(&pics) {
            self.pkg.add_part(NUMBERING, ctype::NUMBERING, n);
            self.pkg.relate(DOCUMENT, rel::NUMBERING, NUMBERING);
        }
        for (kind, el, part, content, rel) in [
            (0, "footnote", FOOTNOTES, ctype::FOOTNOTES, rel::FOOTNOTES),
            (1, "endnote", ENDNOTES, ctype::ENDNOTES, rel::ENDNOTES),
        ] {
            if self.note_ids[kind] == 0 {
                continue;
            }
            let separator = |kind: &str, id: i32| {
                format!(
                    "<w:{el} w:type=\"{kind}\" w:id=\"{id}\"><w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:r><w:{kind}/></w:r></w:p></w:{el}>"
                )
            };
            let xml = format!(
                "{XML_HEAD}<w:{el}s {NAMESPACES}>{}{}{}</w:{el}s>\n",
                separator("separator", -1),
                separator("continuationSeparator", 0),
                self.notes[kind]
            );
            self.pkg.add_part(part, content, xml);
            self.pkg.relate(DOCUMENT, rel, part);
        }
        let embedded = self.fonts();
        // CT_Settings: embedTrueTypeFonts, mirrorMargins, defaultTabStop,
        // autoHyphenation, characterSpacingControl, footnotePr, endnotePr,
        // compat, in this order.
        let mut settings = format!("{XML_HEAD}<w:settings {NAMESPACES}>");
        if embedded {
            settings.push_str("<w:embedTrueTypeFonts/>");
        }
        // (Mirrored margins: w:left is the inner margin.)
        if self.flow.page.mirrored {
            settings.push_str("<w:mirrorMargins/>");
        }
        settings.push_str("<w:defaultTabStop w:val=\"720\"/><w:autoHyphenation/>");
        if self.even_odd {
            settings.push_str("<w:evenAndOddHeaders/>");
        }
        settings.push_str("<w:characterSpacingControl w:val=\"doNotCompress\"/>");
        if self.note_ids[0] > 0 {
            settings.push_str(
                "<w:footnotePr><w:footnote w:id=\"-1\"/><w:footnote w:id=\"0\"/></w:footnotePr>",
            );
        }
        if self.note_ids[1] > 0 {
            settings.push_str(
                "<w:endnotePr><w:numFmt w:val=\"decimal\"/><w:endnote w:id=\"-1\"/><w:endnote w:id=\"0\"/></w:endnotePr>",
            );
        }
        settings.push_str(
            "<w:compat><w:compatSetting w:name=\"compatibilityMode\" \
             w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat>\
             <m:mathPr><m:mathFont m:val=\"Cambria Math\"/></m:mathPr></w:settings>\n",
        );
        self.pkg
            .add_part("word/settings.xml", ctype::SETTINGS, settings);
        self.pkg
            .relate(DOCUMENT, rel::SETTINGS, "word/settings.xml");
        self.pkg.properties(&f.metadata);
        self.pkg.finish()
    }
}

impl Docx<'_> {
    /// The font table (`word/fontTable.xml`): the fonts of the text, and
    /// for those whose files the flow has, the files embedded (Part 1,
    /// 17.8.1: obfuscated with a key of their own) as regular, bold,
    /// italic or bold italic. Whether any is embedded.
    fn fonts(&mut self) -> bool {
        let f = self.flow;
        let mut families: Vec<&str> = f
            .text_styles
            .iter()
            .filter_map(|s| s.family.as_deref())
            .collect();
        families.sort_unstable();
        families.dedup();
        if families.is_empty() {
            return false;
        }
        let mut xml = format!("{XML_HEAD}<w:fonts {NAMESPACES}>");
        let mut embedded = false;
        let mut n = 0;
        for family in families {
            // CT_Font: altName, panose1, charset, family, notTrueType,
            // pitch, sig, embedRegular, embedBold, embedItalic,
            // embedBoldItalic, in this order.
            let _ = write!(xml, "<w:font w:name=\"{}\">", escape(family));
            let files: Vec<&retex_flow::Font> =
                f.fonts.iter().filter(|x| x.family == family).collect();
            let cff = files.iter().any(|x| {
                x.resource
                    .as_ref()
                    .and_then(|r| f.resources.get(r))
                    .is_some_and(|r| r.data.starts_with(b"OTTO"))
            });
            if cff {
                xml.push_str("<w:notTrueType/>");
            }
            for (element, bold, italic) in [
                ("embedRegular", false, false),
                ("embedBold", true, false),
                ("embedItalic", false, true),
                ("embedBoldItalic", true, true),
            ] {
                let Some(font) = files.iter().find(|x| x.bold == bold && x.italic == italic) else {
                    continue;
                };
                let Some(Resource { data, .. }) =
                    font.resource.as_ref().and_then(|r| f.resources.get(r))
                else {
                    continue;
                };
                n += 1;
                let key = font_key(&format!("{family}/{bold}/{italic}"), data);
                let part = format!("word/fonts/font{n}.odttf");
                self.pkg
                    .add_media(&part, ctype::OBFUSCATED_FONT, obfuscate(data, &key));
                let id = self.pkg.relate("word/fontTable.xml", rel::FONT, &part);
                let _ = write!(
                    xml,
                    "<w:{element} r:id=\"{id}\" w:fontKey=\"{}\"/>",
                    guid(&key)
                );
                embedded = true;
            }
            xml.push_str("</w:font>");
        }
        xml.push_str("</w:fonts>\n");
        self.pkg
            .add_part("word/fontTable.xml", ctype::FONT_TABLE, xml);
        self.pkg
            .relate(DOCUMENT, rel::FONT_TABLE, "word/fontTable.xml");
        embedded
    }
}

/// A font's key: 16 bytes made of its name and data (the same file gives
/// the same package).
fn font_key(name: &str, data: &[u8]) -> [u8; 16] {
    // FNV-1a, 64 bits, twice with different seeds.
    let hash = |seed: u64| {
        let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
        for b in name.as_bytes().iter().chain(data.iter().take(4096)) {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= data.len() as u64;
        h.wrapping_mul(0x0000_0100_0000_01b3)
    };
    let mut key = [0u8; 16];
    key[..8].copy_from_slice(&hash(0).to_be_bytes());
    key[8..].copy_from_slice(&hash(0x9e37_79b9_7f4a_7c15).to_be_bytes());
    key
}

/// The GUID of key `key` as the font table writes it:
/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`, its bytes in order.
fn guid(key: &[u8; 16]) -> String {
    let hex: String = key.iter().map(|b| format!("{b:02X}")).collect();
    format!(
        "{{{}-{}-{}-{}-{}}}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// Font data obfuscated with `key` (Part 1, 17.8.1): its first 32 bytes
/// XORed with the bytes of the key's GUID taken from the last to the
/// first.
fn obfuscate(data: &[u8], key: &[u8; 16]) -> Vec<u8> {
    let mut out = data.to_vec();
    for (k, b) in out.iter_mut().take(32).enumerate() {
        *b ^= key[15 - k % 16];
    }
    out
}

/// How a section starts.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    /// The document's first.
    First,
    /// On the same page.
    Continuous,
    /// On the next page.
    NextPage,
    /// On the next odd page.
    OddPage,
}

/// How a cell takes part in a cell spanning rows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Merge {
    None,
    /// The first row of such a cell.
    Restart,
    /// A row below it.
    Continue,
}

/// A cell in the table's grid: its first column and the columns it
/// spans, the cell (spanning rows, the one it continues), and its rules
/// (top, bottom, left, right).
struct Placed<'c> {
    col: usize,
    span: usize,
    cell: &'c Cell,
    merge: Merge,
    rules: [Rule; 4],
}

/// The rule of the two that shows more: a double one, or the thicker.
fn stronger(a: Rule, b: Rule) -> Rule {
    match (a, b) {
        (Rule::Double, _) | (_, Rule::None) => a,
        (Rule::Single(v), Rule::Single(w)) if v >= w => a,
        _ => b,
    }
}

/// The cells of `rows` in a grid of `columns`: their columns (after the
/// cells spanning down from the rows above, continued), and their rules,
/// on a side two cells share the stronger of theirs for both (readers
/// choose between them in different ways).
fn place(rows: &[Row], columns: usize) -> Vec<Vec<Placed<'_>>> {
    let mut grid: Vec<Vec<Placed>> = Vec::with_capacity(rows.len());
    // The cells spanning down into the rows below: their column, the
    // rows left (this one's included), the cell.
    let mut down: Vec<(usize, usize, &Cell)> = Vec::new();
    for row in rows {
        let mut placed = Vec::new();
        let mut col = 0;
        let mut cells = row.cells.iter();
        loop {
            if let Some(&(_, left, cell)) = down.iter().find(|d| d.0 == col) {
                let span = cell.columns.max(1);
                let mut rules = cell.rules;
                // Its top rule at its first row, its bottom one at its
                // last.
                rules[0] = Rule::None;
                if left > 1 {
                    rules[1] = Rule::None;
                }
                placed.push(Placed {
                    col,
                    span,
                    cell,
                    merge: Merge::Continue,
                    rules,
                });
                col += span;
                continue;
            }
            let Some(cell) = cells.next() else {
                if col < columns && down.iter().any(|d| d.0 > col) {
                    // A column left out before a cell from above.
                    placed.push(Placed {
                        col,
                        span: 1,
                        cell: &EMPTY_CELL,
                        merge: Merge::None,
                        rules: [Rule::None; 4],
                    });
                    col += 1;
                    continue;
                }
                break;
            };
            let span = cell.columns.max(1);
            let mut rules = cell.rules;
            let merge = if cell.rows > 1 {
                rules[1] = Rule::None;
                down.push((col, cell.rows, cell));
                Merge::Restart
            } else {
                Merge::None
            };
            placed.push(Placed {
                col,
                span,
                cell,
                merge,
                rules,
            });
            col += span;
        }
        // The last row of a cell spanning rows: the ODT has its bottom rule
        // on the covered cell, which `Flow` leaves out. Under a row whose
        // other cells all have one, it has one.
        let ends = |p: &Placed| {
            p.merge == Merge::Continue && down.iter().any(|d| d.0 == p.col && d.1 == 1)
        };
        let others: Vec<Rule> = placed
            .iter()
            .filter(|p| !ends(p))
            .map(|p| p.rules[1])
            .collect();
        if !others.is_empty() && others.iter().all(|r| *r != Rule::None) {
            let rule = others.iter().copied().fold(Rule::None, stronger);
            for p in placed.iter_mut() {
                if ends(p) && p.rules[1] == Rule::None {
                    p.rules[1] = rule;
                }
            }
        }
        for d in &mut down {
            d.1 -= 1;
        }
        down.retain(|d| d.1 > 0);
        grid.push(placed);
    }
    // Sides shared in a row.
    for row in &mut grid {
        for k in 1..row.len() {
            if row[k - 1].col + row[k - 1].span == row[k].col {
                let s = stronger(row[k - 1].rules[3], row[k].rules[2]);
                row[k - 1].rules[3] = s;
                row[k].rules[2] = s;
            }
        }
    }
    // Sides shared by a row and the next, by cells over the same columns.
    for r in 1..grid.len() {
        let (above, below) = grid.split_at_mut(r);
        for b in &mut below[0] {
            if let Some(a) = above[r - 1]
                .iter_mut()
                .find(|a| a.col == b.col && a.span == b.span)
            {
                let s = stronger(a.rules[1], b.rules[0]);
                a.rules[1] = s;
                b.rules[0] = s;
            }
        }
    }
    grid
}

static EMPTY_CELL: Cell = Cell {
    columns: 1,
    rows: 1,
    rules: [Rule::None; 4],
    background: None,
    padding: (0.0, 0.0),
    align: VerticalAlign::Top,
    blocks: Vec::new(),
};

/// Puts the label of a chapter in a running head, `line`, in the field of
/// its title: the headings of a DOCX document have their labels in their
/// text, which the field shows.
fn label_in_title(line: &mut Vec<Inline>) {
    let part = |i: &Inline| match i {
        Inline::Field(Field::Chapter { part, .. }, _) => Some(*part),
        _ => None,
    };
    let label = |i| matches!(part(i), Some(HeadingPart::Label | HeadingPart::Number));
    let Some(from) = line.iter().position(label) else {
        return;
    };
    let title = |i: &Inline| part(i) == Some(HeadingPart::Title);
    let Some(to) = line[from..].iter().position(title) else {
        return;
    };
    let removed: Vec<Inline> = line.drain(from..from + to).collect();
    if let (Some(Inline::Field(_, label)), Inline::Field(_, shown)) =
        (removed.into_iter().next(), &mut line[from])
    {
        let space = match label.first() {
            Some(Inline::Text(_, s)) => Some(Inline::Text(" ".to_owned(), *s)),
            _ => None,
        };
        shown.splice(0..0, label.into_iter().chain(space));
    }
}

/// A field's instruction (Part 1, 17.16.5): `SEQ Figure \\* ARABIC`.
fn instruction(field: &Field) -> String {
    match field {
        Field::Sequence { name, format } => {
            let format = match format {
                NumberFormat::UpperRoman => "ROMAN",
                NumberFormat::LowerRoman => "roman",
                NumberFormat::UpperAlpha => "ALPHABETIC",
                NumberFormat::LowerAlpha => "alphabetic",
                NumberFormat::Arabic => "ARABIC",
            };
            // A sequence's name is a bookmark's: letters, digits,
            // underscores.
            let name: String = name
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect();
            format!("SEQ {name} \\* {format}")
        }
        Field::PageNumber => "PAGE".to_owned(),
        // (A bookmark, and `Docx::instruction`.)
        Field::Number { .. } | Field::Reference { .. } => String::new(),
        Field::Chapter { level, .. } => format!("STYLEREF \"heading {}\"", (*level).clamp(1, 9)),
    }
}

/// The instruction of the field that makes the table of contents (or the
/// list of figures or tables) `group`, if Word has one.
fn contents_field(group: &Group) -> Option<String> {
    let GroupKind::Contents(kind) = group.kind else {
        return None;
    };
    Some(match kind {
        ContentsKind::Headings => {
            let level = |b: &Block| match b {
                Block::Para(Para {
                    role: Role::ContentsEntry(level),
                    ..
                }) => Some(*level),
                _ => None,
            };
            let depth = group.blocks.iter().filter_map(level).max().unwrap_or(1);
            format!("TOC \\o \"1-{}\" \\h \\z \\u", depth.min(9))
        }
        ContentsKind::Figures => "TOC \\h \\z \\c \"Figure\"".to_owned(),
        ContentsKind::Tables => "TOC \\h \\z \\c \"Table\"".to_owned(),
        ContentsKind::Other => return None,
    })
}

/// The borders and shading of a box's paragraph (`w:pBdr`, `w:shd`):
/// its rules, the sides without one in the background's colour (for the
/// space between the text and the box's edge); the spaces top and bottom
/// those at the left, the same for all of a box's paragraphs (Word puts
/// one border around paragraphs whose borders are alike).
fn box_borders(f: &ParaFrame) -> String {
    let back = f.background.as_deref().map(color);
    let side = |name: &str, k: usize, space: f64| -> String {
        let space = space.round().clamp(0.0, 31.0) as i64;
        match (&f.rules[k], &back) {
            (Some((w, c)), _) => format!(
                "<w:{name} w:val=\"single\" w:sz=\"{}\" w:space=\"{space}\" w:color=\"{}\"/>",
                eighths(*w).min(96),
                color(c)
            ),
            (None, Some(b)) => format!(
                "<w:{name} w:val=\"single\" w:sz=\"2\" w:space=\"{space}\" w:color=\"{b}\"/>"
            ),
            (None, None) => String::new(),
        }
    };
    let mut out = String::from("<w:pBdr>");
    out.push_str(&side("top", 0, f.padding[2]));
    out.push_str(&side("left", 2, f.padding[2]));
    out.push_str(&side("bottom", 1, f.padding[2]));
    out.push_str(&side("right", 3, f.padding[3]));
    out.push_str("</w:pBdr>");
    if out == "<w:pBdr></w:pBdr>" {
        out.clear();
    }
    if let Some(b) = back {
        let _ = write!(
            out,
            "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{b}\"/>"
        );
    }
    out
}

/// The properties of a run of text in style `s` (`w:rPr`, empty if
/// none).
fn run_props(s: &TextStyle) -> String {
    // EG_RPrBase: rFonts, b, i, smallCaps, color, position, sz, szCs, u,
    // bdr, in this order.
    let mut p = String::new();
    if let Some(f) = &s.family {
        let f = escape(f);
        let _ = write!(
            p,
            "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>"
        );
    }
    if s.bold {
        p.push_str("<w:b/>");
    }
    if s.italic {
        p.push_str("<w:i/>");
    }
    // (A running head's field in capitals: `w:caps`, before
    // `w:smallCaps`.)
    if s.case == Some(Case::Upper) {
        p.push_str("<w:caps/>");
    }
    if s.small_caps {
        p.push_str("<w:smallCaps/>");
    }
    if let Some(c) = &s.color {
        let c = color(c);
        if c != "000000" {
            let _ = write!(p, "<w:color w:val=\"{c}\"/>");
        }
    }
    if s.raise != 0.0 {
        let size = s.size.unwrap_or(10.0);
        let pos = half_points(s.raise * size);
        if pos != 0 {
            let _ = write!(p, "<w:position w:val=\"{pos}\"/>");
        }
    }
    if let Some(size) = s.size {
        let hp = half_points(size).max(2);
        let _ = write!(p, "<w:sz w:val=\"{hp}\"/><w:szCs w:val=\"{hp}\"/>");
    }
    if s.underline {
        p.push_str("<w:u w:val=\"single\"/>");
    }
    // An `\fbox`'s frame, a `\colorbox`'s ground: the run's border (eighths of a point thick, the
    // space in points).
    if let Some(b) = &s.border {
        if b.width > 0.0 {
            let _ = write!(
                p,
                "<w:bdr w:val=\"single\" w:sz=\"{}\" w:space=\"{}\" w:color=\"{}\"/>",
                ((b.width * 8.0).round() as i64).clamp(2, 96),
                (b.padding.round() as i64).clamp(0, 31),
                color(&b.color)
            );
        }
        if let Some(back) = &b.background {
            let back = color(back);
            let _ = write!(
                p,
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{back}\"/>"
            );
        }
    }
    if s.rtl {
        p.push_str("<w:rtl/>");
    }
    if p.is_empty() {
        p
    } else {
        format!("<w:rPr>{p}</w:rPr>")
    }
}

/// Text whose mathematical letters and digits (Unicode's Mathematical
/// Alphanumeric Symbols: bold, italic, bold italic) are the plain ones,
/// in pieces, each with whether it is bold and italic. The fonts are not
/// in the package: plain letters in bold or italic show in the fonts
/// readers have, where few have the mathematical ones.
fn plain_math(t: &str) -> Vec<(String, bool, bool)> {
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    for c in t.chars() {
        let (c, bold, italic) = math_letter(c).unwrap_or((c, false, false));
        match out.last_mut() {
            Some((s, b, i)) if *b == bold && *i == italic => s.push(c),
            _ => out.push((c.to_string(), bold, italic)),
        }
    }
    out
}

/// The plain letter or digit of a mathematical one, and whether it is
/// bold and italic.
fn math_letter(c: char) -> Option<(char, bool, bool)> {
    let u = c as u32;
    let latin = |base: u32, bold, italic| {
        let k = u - base;
        let ch = if k < 26 {
            'A' as u32 + k
        } else {
            'a' as u32 + k - 26
        };
        char::from_u32(ch).map(|ch| (ch, bold, italic))
    };
    // Greek: 25 capitals (the 18th Theta's symbol), nabla, 25 small
    // letters, the partial differential and six variants.
    let greek = |base: u32, bold, italic| {
        let k = u - base;
        let ch = match k {
            17 => 0x3F4,
            0..=24 => 0x391 + k,
            25 => 0x2207,
            26..=50 => 0x3B1 + k - 26,
            51 => 0x2202,
            52 => 0x3F5,
            53 => 0x3D1,
            54 => 0x3F0,
            55 => 0x3D5,
            56 => 0x3F1,
            _ => 0x3D6,
        };
        char::from_u32(ch).map(|ch| (ch, bold, italic))
    };
    match u {
        0x1D400..=0x1D433 => latin(0x1D400, true, false),
        0x1D434..=0x1D467 => latin(0x1D434, false, true),
        0x1D468..=0x1D49B => latin(0x1D468, true, true),
        // Italic h is Planck's constant.
        0x210E => Some(('h', false, true)),
        0x1D6A8..=0x1D6E1 => greek(0x1D6A8, true, false),
        0x1D6E2..=0x1D71B => greek(0x1D6E2, false, true),
        0x1D71C..=0x1D755 => greek(0x1D71C, true, true),
        0x1D7CE..=0x1D7D7 => char::from_u32(u - 0x1D7CE + '0' as u32).map(|d| (d, true, false)),
        _ => None,
    }
}

/// The first `length` characters of line `l` (in its first text) and the
/// rest of the line.
fn split_drop(l: &[Inline], length: usize) -> Option<(Vec<Inline>, Vec<Inline>)> {
    let k = l.iter().position(|i| matches!(i, Inline::Text(..)))?;
    // Only anchors before it.
    if !l[..k].iter().all(|i| matches!(i, Inline::Anchor(_))) {
        return None;
    }
    let Inline::Text(t, s) = &l[k] else {
        return None;
    };
    let cut = t
        .char_indices()
        .nth(length.max(1))
        .map_or(t.len(), |(i, _)| i);
    let (cap, after) = t.split_at(cut);
    if cap.trim().is_empty() {
        return None;
    }
    let mut rest: Vec<Inline> = l[..k].to_vec();
    if !after.is_empty() {
        rest.push(Inline::Text(after.to_owned(), *s));
    }
    rest.extend(l[k + 1..].iter().cloned());
    Some((vec![Inline::Text(cap.to_owned(), *s)], rest))
}

/// The size of the first text of `blocks`.
fn first_size(flow: &Flow, blocks: &[Block]) -> Option<f64> {
    blocks.iter().find_map(|b| match b {
        Block::Para(Para { content: l, .. }) | Block::Heading(Heading { content: l, .. }) => {
            l.iter().find_map(|i| match i {
                Inline::Text(_, s) => flow.text_styles[*s].size,
                _ => None,
            })
        }
        _ => None,
    })
}

/// The family of most of the text.
fn main_family(flow: &Flow) -> Option<String> {
    fn count(blocks: &[Block], f: &Flow, chars: &mut HashMap<String, usize>) {
        for b in blocks {
            match b {
                Block::Para(Para { content: l, .. })
                | Block::Heading(Heading { content: l, .. }) => line(l, f, chars),
                Block::List(List { items, .. }) => {
                    items.iter().for_each(|i| count(&i.blocks, f, chars))
                }
                Block::Table(t) => t
                    .rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .for_each(|c| count(&c.blocks, f, chars)),
                Block::Group(Group { blocks: b, .. }) => count(b, f, chars),
            }
        }
    }
    fn line(l: &[Inline], f: &Flow, chars: &mut HashMap<String, usize>) {
        for i in l {
            match i {
                Inline::Text(t, s) => {
                    if let Some(family) = &f.text_styles[*s].family {
                        *chars.entry(family.clone()).or_default() += t.chars().count();
                    }
                }
                Inline::Link(_, l) | Inline::Field(_, l) => line(l, f, chars),
                _ => {}
            }
        }
    }
    let mut chars = HashMap::new();
    count(&flow.blocks, flow, &mut chars);
    chars
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(f, _)| f)
}

/// `word/styles.xml`: the defaults (the main font, size and the
/// language), Word's built-in styles for the roles (by the names Word
/// knows them by) and styles of their own for the title page's other
/// parts, each with the formatting most of its paragraphs and runs have
/// (see `wordstyles.rs`).
fn styles(flow: &Flow, roles: &WordStyles) -> String {
    let mut s = format!("{XML_HEAD}<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr>");
    // EG_RPrBase: rFonts, sz, szCs, lang.
    if let Some(f) = main_family(flow) {
        let f = escape(&f);
        let _ = write!(
            s,
            "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>"
        );
    }
    let size = half_points(flow.text_size());
    let _ = write!(s, "<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>");
    if let Some(l) = &flow.metadata.language {
        let _ = write!(s, "<w:lang w:val=\"{}\"/>", escape(l));
    }
    s.push_str(
        "</w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>",
    );
    s.push_str(
        "<w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\"><w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/><w:semiHidden/><w:unhideWhenUsed/></w:style>\
         <w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/>\
         <w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>\
         <w:style w:type=\"numbering\" w:default=\"1\" w:styleId=\"NoList\"><w:name w:val=\"No List\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/></w:style>",
    );
    s.push_str(&roles.styles());
    s.push_str("</w:styles>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docx() -> Docx<'static> {
        let f: &'static Flow = Box::leak(Box::default());
        static NONE: std::sync::LazyLock<Frames> = std::sync::LazyLock::new(Frames::new);
        Docx::new(f, &NONE, WordStyles::default())
    }

    #[test]
    fn bookmark_names() {
        let mut d = docx();
        assert_eq!(d.bookmark("fig:one"), "fig_one");
        assert_eq!(d.bookmark("fig:one"), "fig_one");
        assert_eq!(d.bookmark("fig.one"), "fig_one_2");
        assert_eq!(d.bookmark("1st"), "b_1st");
        let long = "a".repeat(60);
        let b = d.bookmark(&long);
        assert_eq!(b.len(), 40);
        let b2 = d.bookmark(&format!("{long}x"));
        assert_eq!(b2.len(), 40);
        assert!(b2.ends_with("_2"));
        assert_ne!(b, b2);
    }

    #[test]
    fn mathematical_letters() {
        assert_eq!(math_letter('\u{1D714}'), Some(('ω', false, true)));
        assert_eq!(math_letter('\u{1D44E}'), Some(('a', false, true)));
        assert_eq!(math_letter('\u{1D400}'), Some(('A', true, false)));
        assert_eq!(math_letter('\u{1D6E4}'), Some(('Γ', false, true)));
        assert_eq!(math_letter('\u{1D6F3}'), Some(('ϴ', false, true)));
        assert_eq!(math_letter('\u{1D715}'), Some(('∂', false, true)));
        assert_eq!(math_letter('\u{1D7D0}'), Some(('2', true, false)));
        assert_eq!(math_letter('x'), None);
        assert_eq!(
            plain_math("\u{1D70E} < 1"),
            vec![
                ("σ".to_owned(), false, true),
                (" < 1".to_owned(), false, false)
            ]
        );
    }

    #[test]
    fn roles() {
        let role = |role: Role, indented| {
            let place = Place {
                indented,
                ..Place::default()
            };
            wordstyles::word_style(role_style(&role, &place))
        };
        assert_eq!(role(Role::Title, false), "Title");
        assert_eq!(role(Role::Note, false), "FootnoteText");
        assert_eq!(role(Role::Body, false), "BodyText");
        assert_eq!(role(Role::Body, true), "BodyTextFirstIndent");
        assert_eq!(heading(12), "Heading9");
    }
}
