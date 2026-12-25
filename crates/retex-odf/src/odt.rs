//! The ODT writer: a [`Flow`] as an OpenDocument text document.
//!
//! The text's formatting is written as automatic styles, each paragraph's
//! and each run's in full; [`restyle`] then gives the roles their named
//! styles. The chapters' labels are the outline numbering's, tables of
//! contents and lists of floats are indexes, which Writer can update, and
//! the numbers of captions, notes and pages are fields.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;

use retex_flow::{
    Block, Cell, ContentsKind, Field, Flow, Frame, Group, GroupKind, HeadFoot, Heading,
    HeadingPart, Inline, List, Master, Note, PageStart, Para, ParaId, ParaStyle, Position, Purpose,
    TabKind, Table, TextId, TextStyle, VerticalAlign,
};

use crate::package::{NS, XML_HEAD, package};
use crate::para::{COVERED_CELL, Rules, borders_xml, level_xml};
use crate::restyle;
use crate::styles::{StyleSet, escape, font_decls, pt, text_content, text_xml};

const MIME: &str = "application/vnd.oasis.opendocument.text";

/// The package of `flow` as an ODT document.
pub fn write(flow: &Flow) -> Vec<u8> {
    let (content, styles) = document(flow);
    let (content, styles) = restyle::apply(&content, &styles);
    let files: Vec<_> = flow
        .resources
        .iter()
        .map(|(name, r)| (name.clone(), r.mime, r.data.clone()))
        .collect();
    package(MIME, &content, &styles, &files, flow.title.as_deref())
}

/// The common styles: what the paragraphs' styles derive from (the
/// paragraph and character styles of the roles, see [`restyle`]).
const STYLES: &str = "<style:default-style style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:default-style>\n\
<!--retex-common-styles-->\n\
<style:style style:name=\"Footnote_20_anchor\" style:display-name=\"Footnote Anchor\" style:family=\"text\"><style:text-properties style:text-position=\"super 58%\"/></style:style>\n";

/// The graphic style of pictures in the text, and of those in heads and
/// feet.
const PICTURE: &str = "grChar";
const HEAD_PICTURE: &str = "MGr1";

/// The definition of the graphic style `name` of pictures anchored as
/// characters.
fn picture_style(name: &str) -> String {
    format!(
        "<style:style style:name=\"{name}\" style:family=\"graphic\"><style:graphic-properties style:vertical-pos=\"from-top\" style:vertical-rel=\"baseline\" fo:padding=\"0pt\" fo:border=\"none\" draw:stroke=\"none\" draw:fill=\"none\"/></style:style>\n"
    )
}

/// The content and the styles of the document, with a style for each
/// different paragraph and run.
fn document(flow: &Flow) -> (String, String) {
    let labels = flow.blocks.iter().find_map(chapter_label);
    let mut w = Writer::new(flow, labels.is_some());
    let mut body = String::new();
    w.blocks(&mut body, &flow.blocks);
    let decls = font_decls(&flow.fonts);
    let content = format!(
        "{XML_HEAD}<office:document-content {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:automatic-styles>\n{}{}{}{}{}{}{}{}{}</office:automatic-styles>\n\
         <office:body><office:text>\n{}{body}</office:text></office:body>\n\
         </office:document-content>\n",
        picture_style(PICTURE),
        w.text.xml,
        w.para.xml,
        w.lists.xml,
        w.sections,
        w.tables.xml,
        w.columns.xml,
        w.rows.xml,
        w.cells.xml,
        sequence_decls(&w.sequences),
    );
    let heads = heads(flow);
    let styles = format!(
        "{XML_HEAD}<office:document-styles {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:styles>\n{}{STYLES}{}{}{}{}</office:styles>\n\
         <office:automatic-styles>\n{}</office:automatic-styles>\n\
         <office:master-styles>\n{}</office:master-styles>\n\
         </office:document-styles>\n",
        language(flow.lang.as_deref()),
        note_styles(flow),
        labels.map_or(String::new(), |l| label_style(flow, &l.content)),
        outline_style(labels.map(|l| l.words.as_str())),
        heads.common,
        heads.auto,
        heads.masters,
    );
    (content, styles)
}

/// The label of the first chapter that has one, in `b`.
fn chapter_label(b: &Block) -> Option<&retex_flow::HeadingLabel> {
    match b {
        Block::Heading(Heading {
            level: 1, label, ..
        }) => label.as_ref(),
        Block::Group(g) => g.blocks.iter().find_map(chapter_label),
        _ => None,
    }
}

/// The style of the first text of `line`.
fn first_style(line: &[Inline]) -> Option<TextId> {
    line.iter().find_map(|i| match i {
        Inline::Text(_, s) => Some(*s),
        Inline::Link(_, l) | Inline::Field(_, l) => first_style(l),
        Inline::Formula(f) => first_style(&f.shown),
        _ => None,
    })
}

/// The text of `line`, its fields' values and its formulas' text
/// included.
fn text_of(line: &[Inline], out: &mut String) {
    for i in line {
        match i {
            Inline::Text(t, _) => out.push_str(t),
            Inline::Link(_, l) | Inline::Field(_, l) => text_of(l, out),
            Inline::Formula(f) => text_of(&f.shown, out),
            Inline::Picture { alt, .. } => out.push_str(alt),
            Inline::Tab | Inline::Break => out.push(' '),
            Inline::Note(_) | Inline::Anchor(_) => {}
        }
    }
}

/// What writes the body or the heads and feet: the automatic styles so
/// far, and what is numbered.
struct Writer<'f> {
    flow: &'f Flow,
    text: StyleSet,
    para: StyleSet,
    lists: StyleSet,
    tables: StyleSet,
    columns: StyleSet,
    rows: StyleSet,
    cells: StyleSet,
    /// The styles of the sections of columns, by their number of columns,
    /// and the sections so far.
    sections: String,
    section_styles: BTreeSet<usize>,
    section_count: usize,
    table_count: usize,
    /// The indexes of each kind so far.
    index_count: HashMap<&'static str, usize>,
    /// The sequences of the captions' numbers, and the numbers so far.
    sequences: Vec<String>,
    numbers: usize,
    /// Whether the outline numbers the chapters.
    labels: bool,
    /// The graphic style of the pictures.
    picture: &'static str,
    /// The text style of the paragraphs' common style, whose text needs
    /// no span (a head's).
    base: Option<TextId>,
}

impl<'f> Writer<'f> {
    fn new(flow: &'f Flow, labels: bool) -> Writer<'f> {
        Writer {
            flow,
            text: StyleSet::new("text", "T"),
            para: StyleSet::new("paragraph", "P"),
            lists: StyleSet::new_list("L"),
            tables: StyleSet::new("table", "Tb"),
            columns: StyleSet::new("table-column", "TbC"),
            rows: StyleSet::new("table-row", "TbR"),
            cells: StyleSet::new("table-cell", "TbX"),
            sections: String::new(),
            section_styles: BTreeSet::new(),
            section_count: 0,
            table_count: 0,
            index_count: HashMap::new(),
            sequences: Vec::new(),
            numbers: 0,
            labels,
            picture: PICTURE,
            base: None,
        }
    }

    fn blocks(&mut self, out: &mut String, blocks: &[Block]) {
        for b in blocks {
            match b {
                Block::Para(p) => self.paragraph(out, p),
                Block::Heading(h) => self.heading(out, h),
                Block::List(l) => {
                    self.list(out, l);
                    out.push('\n');
                }
                Block::Table(t) => self.table(out, t),
                Block::Group(Group { kind, blocks }) => match kind {
                    GroupKind::Columns { count, gap } => self.section(out, *count, *gap, blocks),
                    GroupKind::Contents(kind) => self.index(out, *kind, blocks),
                },
            }
        }
    }

    /// The name of the style of a paragraph of style `id` that starts
    /// page `start`, derived from `parent` instead of the style's own
    /// parent if given.
    fn para_style(
        &mut self,
        id: ParaId,
        start: Option<&PageStart>,
        parent: Option<&str>,
    ) -> String {
        let Some(s) = self.flow.para_styles.get(id) else {
            return "Standard".to_owned();
        };
        self.para.get_child_on(
            parent.unwrap_or(&s.parent),
            start.map(|p| p.master.as_str()),
            para_xml(s, start.and_then(|p| p.number)),
        )
    }

    fn paragraph(&mut self, out: &mut String, p: &Para) {
        let style = self.para_style(p.style, p.start.as_ref(), None);
        let _ = write!(out, "<text:p text:style-name=\"{style}\">");
        self.line(out, &p.content);
        out.push_str("</text:p>\n");
    }

    fn heading(&mut self, out: &mut String, h: &Heading) {
        let style = self.para_style(h.style, h.start.as_ref(), None);
        let _ = write!(
            out,
            "<text:h text:style-name=\"{style}\" text:outline-level=\"{}\"{}>",
            h.level,
            // Without a number, where the outline numbers the others.
            if self.labels && h.level == 1 && h.label.is_none() {
                " text:is-list-header=\"true\""
            } else {
                ""
            }
        );
        // (A label is the outline numbering's.)
        self.line(out, &h.content);
        out.push_str("</text:h>\n");
    }

    fn list(&mut self, out: &mut String, l: &List) {
        out.push_str("<text:list");
        // (A list in an item has the style of the list around it.)
        if l.depth <= 1 {
            let xml = self
                .flow
                .list_styles
                .get(l.style)
                .iter()
                .flat_map(|s| s.levels.iter().enumerate())
                .map(|(k, l)| level_xml(k + 1, l))
                .collect();
            let _ = write!(out, " text:style-name=\"{}\"", self.lists.get(xml));
        }
        out.push('>');
        for i in &l.items {
            out.push_str("<text:list-item>");
            self.blocks(out, &i.blocks);
            out.push_str("</text:list-item>");
        }
        out.push_str("</text:list>");
    }

    /// The text of `blocks` in `count` columns.
    fn section(&mut self, out: &mut String, count: usize, gap: f64, blocks: &[Block]) {
        if self.section_styles.insert(count) {
            let _ = writeln!(
                self.sections,
                "<style:style style:name=\"Sect{count}\" style:family=\"section\"><style:section-properties text:dont-balance-text-columns=\"false\"><style:columns fo:column-count=\"{count}\" fo:column-gap=\"{}\"/></style:section-properties></style:style>",
                pt(gap)
            );
        }
        self.section_count += 1;
        let _ = writeln!(
            out,
            "<text:section text:style-name=\"Sect{count}\" text:name=\"Columns{}\">",
            self.section_count
        );
        self.blocks(out, blocks);
        out.push_str("</text:section>\n");
    }

    fn table(&mut self, out: &mut String, t: &Table) {
        let align = match t.position {
            Position::Centred => "table:align=\"center\"".to_owned(),
            Position::Left(x) => format!("table:align=\"left\" fo:margin-left=\"{}\"", pt(x)),
        };
        let style = self.tables.get(format!(
            "<style:table-properties style:width=\"{}\" {align} fo:margin-top=\"{}\" fo:margin-bottom=\"{}\"{}/>",
            pt(t.columns.iter().sum()),
            pt(t.above),
            pt(t.below),
            if t.keep {
                " fo:keep-with-next=\"always\""
            } else {
                ""
            }
        ));
        self.table_count += 1;
        let _ = write!(
            out,
            "<table:table table:name=\"Table{}\" table:style-name=\"{style}\">",
            self.table_count
        );
        for c in &t.columns {
            let style = self.columns.get(format!(
                "<style:table-column-properties style:column-width=\"{}\"/>",
                pt(*c)
            ));
            let _ = write!(out, "<table:table-column table:style-name=\"{style}\"/>");
        }
        out.push('\n');
        // The rows each column is still covered for by a cell above.
        let mut down = vec![0usize; t.columns.len()];
        for (k, row) in t.rows.iter().enumerate() {
            if k == 0 && t.header_rows > 0 {
                out.push_str("<table:table-header-rows>");
            }
            match row.height {
                Some(h) => {
                    let style = self.rows.get(format!(
                        "<style:table-row-properties style:min-row-height=\"{}\"/>",
                        pt(h)
                    ));
                    let _ = write!(out, "<table:table-row table:style-name=\"{style}\">");
                }
                None => out.push_str("<table:table-row>"),
            }
            let mut cells = row.cells.iter();
            let mut j = 0;
            while j < down.len() {
                if down[j] > 0 {
                    down[j] -= 1;
                    out.push_str(COVERED_CELL);
                    j += 1;
                    continue;
                }
                let Some(c) = cells.next() else {
                    break;
                };
                self.cell(out, c, t.purpose);
                for d in down.iter_mut().skip(j).take(c.columns) {
                    *d = c.rows.saturating_sub(1);
                }
                out.push_str(&COVERED_CELL.repeat(c.columns.saturating_sub(1)));
                j += c.columns.max(1);
            }
            out.push_str("</table:table-row>\n");
            if k + 1 == t.header_rows {
                out.push_str("</table:table-header-rows>\n");
            }
        }
        out.push_str("</table:table>\n");
    }

    fn cell(&mut self, out: &mut String, c: &Cell, purpose: Purpose) {
        let align = match (purpose, c.align) {
            (_, VerticalAlign::Middle) => " style:vertical-align=\"middle\"",
            (Purpose::Layout, VerticalAlign::Top) => " style:vertical-align=\"top\"",
            (Purpose::Data, VerticalAlign::Top) => "",
        };
        let style = match purpose {
            Purpose::Layout => format!(
                "<style:table-cell-properties fo:padding=\"0pt\" fo:border=\"none\"{align}/>"
            ),
            Purpose::Data => {
                let [top, bottom, left, right] = c.rules;
                format!(
                    "<style:table-cell-properties fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"{}\" fo:padding-right=\"{}\"{}{}{align}/>",
                    pt(c.padding.0),
                    pt(c.padding.1),
                    c.background
                        .as_ref()
                        .map_or(String::new(), |b| format!(" fo:background-color=\"{b}\"")),
                    borders_xml(&Rules {
                        top,
                        bottom,
                        left,
                        right
                    }),
                )
            }
        };
        let _ = write!(
            out,
            "<table:table-cell table:style-name=\"{}\"",
            self.cells.get(style)
        );
        if c.columns > 1 {
            let _ = write!(out, " table:number-columns-spanned=\"{}\"", c.columns);
        }
        if c.rows > 1 {
            let _ = write!(out, " table:number-rows-spanned=\"{}\"", c.rows);
        }
        out.push_str(" office:value-type=\"string\">");
        if c.blocks.is_empty() {
            out.push_str("<text:p/>");
        } else {
            self.blocks(out, &c.blocks);
        }
        out.push_str("</table:table-cell>");
    }

    /// A table of contents, or a list of figures or tables, as an index:
    /// its source (the title, the template of each level's entries: a
    /// link to the heading's text, a right tab stop, dotted where TeX's
    /// are, the page number), for Writer to update it, and its entries.
    fn index(&mut self, out: &mut String, kind: ContentsKind, blocks: &[Block]) {
        let (el, name, heading) = match kind {
            ContentsKind::Headings => (
                "table-of-content",
                "Table of Contents",
                "Contents_20_Heading",
            ),
            ContentsKind::Figures => (
                "illustration-index",
                "Illustration Index",
                "Figure_20_Index_20_Heading",
            ),
            ContentsKind::Tables => ("table-index", "Table Index", "Table_20_Index_20_Heading"),
        };
        let count = self.index_count.entry(el).or_default();
        *count += 1;
        let name = format!("{name}{count}");
        let (title, entries) = match blocks.split_first() {
            Some((Block::Heading(h), rest)) => (Some(h), rest),
            _ => (None, blocks),
        };
        let title_template = title.map_or(String::new(), |h| {
            let mut text = String::new();
            text_of(&h.content, &mut text);
            format!(
                "<text:index-title-template text:style-name=\"{heading}\">{}</text:index-title-template>",
                escape(text.trim())
            )
        });
        // The levels of the entries, and whether dots lead to their page
        // numbers.
        let mut levels: Vec<(usize, bool)> = Vec::new();
        self.entries(entries, &mut levels);
        let leader = |level: Option<usize>| {
            let dots = |e: &(usize, bool)| e.1 && level.is_none_or(|l| l == e.0);
            if levels.iter().any(dots) { "." } else { " " }
        };
        let open = |attrs: &str| {
            format!(
                "<text:{el} text:name=\"{name}\" text:protected=\"true\"><text:{el}-source {attrs}>{title_template}"
            )
        };
        if kind == ContentsKind::Headings {
            let max = levels.iter().map(|e| e.0).max().unwrap_or(1);
            out.push_str(&open(&format!("text:outline-level=\"{max}\"")));
            for level in 1..=max {
                let _ = write!(
                    out,
                    "<text:table-of-content-entry-template text:outline-level=\"{level}\" text:style-name=\"{}\"><text:index-entry-link-start/><text:index-entry-text/><text:index-entry-link-end/><text:index-entry-tab-stop style:type=\"right\" style:leader-char=\"{}\"/><text:index-entry-page-number/></text:table-of-content-entry-template>",
                    restyle::contents(level),
                    leader(Some(level))
                );
            }
        } else {
            let (sequence, style) = if kind == ContentsKind::Figures {
                ("Figure", "Figure_20_Index_20_1")
            } else {
                ("Table", "Table_20_Index_20_1")
            };
            out.push_str(&open(&format!(
                "text:caption-sequence-name=\"{sequence}\" text:caption-sequence-format=\"caption\""
            )));
            let _ = write!(
                out,
                "<text:{el}-entry-template text:style-name=\"{style}\"><text:index-entry-text/><text:index-entry-tab-stop style:type=\"right\" style:leader-char=\"{}\"/><text:index-entry-page-number/></text:{el}-entry-template>",
                leader(None)
            );
        }
        let _ = writeln!(out, "</text:{el}-source><text:index-body>");
        if let Some(h) = title {
            let style = self.para_style(h.style, h.start.as_ref(), Some(heading));
            let _ = write!(
                out,
                "<text:index-title text:name=\"{name}_Head\"><text:p text:style-name=\"{style}\">"
            );
            self.line(out, &h.content);
            out.push_str("</text:p></text:index-title>\n");
        }
        self.blocks(out, entries);
        let _ = writeln!(out, "</text:index-body></text:{el}>");
    }

    /// The entries of an index in `blocks`: the level of each and whether
    /// it has a tab stop with dots.
    fn entries(&self, blocks: &[Block], out: &mut Vec<(usize, bool)>) {
        for b in blocks {
            match b {
                Block::Para(p) => {
                    if let Some(s) = self.flow.para_styles.get(p.style) {
                        let level = s.parent.strip_prefix("Contents_20_");
                        out.push((
                            level.and_then(|l| l.parse().ok()).unwrap_or(1),
                            s.tabs.iter().any(|t| t.leader && !t.solid),
                        ));
                    }
                }
                Block::List(l) => l.items.iter().for_each(|i| self.entries(&i.blocks, out)),
                Block::Group(g) => self.entries(&g.blocks, out),
                Block::Heading(_) | Block::Table(_) => {}
            }
        }
    }

    /// `body` in a span of text style `style`.
    fn span(&mut self, out: &mut String, style: Option<TextId>, body: &str) {
        let props = style
            .filter(|s| self.base != Some(*s))
            .and_then(|s| self.flow.text_styles.get(s))
            .map(text_xml)
            .filter(|p| !p.is_empty());
        match props {
            Some(p) => {
                let _ = write!(
                    out,
                    "<text:span text:style-name=\"{}\">{body}</text:span>",
                    self.text.get(p)
                );
            }
            None => out.push_str(body),
        }
    }

    fn line(&mut self, out: &mut String, line: &[Inline]) {
        // The text since the last change of style.
        let mut open: Option<(Option<TextId>, String)> = None;
        for i in line {
            let piece = match i {
                Inline::Text(t, s) => Some((Some(*s), text_content(t))),
                Inline::Field(f, value) => Some((first_style(value), self.field(f, value))),
                // The text's style around the link: Writer gives links
                // to addresses a style of their own.
                Inline::Link(href, l) if !href.starts_with('#') => {
                    let mut text = String::new();
                    text_of(l, &mut text);
                    let a = format!(
                        "<text:a xlink:type=\"simple\" xlink:href=\"{}\">{}</text:a>",
                        escape(href),
                        text_content(&text)
                    );
                    Some((first_style(l), a))
                }
                _ => None,
            };
            if let (Some((style, body)), Some((s, text))) = (&mut open, &piece)
                && style == s
            {
                body.push_str(text);
                continue;
            }
            if let Some((style, body)) = std::mem::replace(&mut open, piece) {
                self.span(out, style, &body);
            }
            match i {
                Inline::Text(..) | Inline::Field(..) => {}
                Inline::Link(href, l) => {
                    if href.starts_with('#') {
                        let _ = write!(
                            out,
                            "<text:a xlink:type=\"simple\" xlink:href=\"{}\">",
                            escape(href)
                        );
                        self.line(out, l);
                        out.push_str("</text:a>");
                    }
                }
                Inline::Picture {
                    file,
                    width,
                    height,
                    above,
                    alt,
                } => {
                    let mime = self
                        .flow
                        .resources
                        .get(file)
                        .map(|r| r.mime)
                        // (Writer finds out what an image file is.)
                        .filter(|m| self.picture == HEAD_PICTURE || *m == "image/svg+xml")
                        .map_or(String::new(), |m| format!(" draw:mime-type=\"{m}\""));
                    let title = if alt.is_empty() {
                        String::new()
                    } else {
                        format!("<svg:title>{}</svg:title>", escape(alt))
                    };
                    let _ = write!(
                        out,
                        "<draw:frame draw:style-name=\"{}\" text:anchor-type=\"as-char\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\" draw:z-index=\"0\"><draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"{mime}/>{title}</draw:frame>",
                        self.picture,
                        pt(-above),
                        pt(*width),
                        pt(*height),
                        escape(file)
                    );
                }
                Inline::Note(n) => self.note(out, n),
                Inline::Formula(f) => self.line(out, &f.shown),
                Inline::Anchor(name) => {
                    let _ = write!(out, "<text:bookmark text:name=\"{}\"/>", escape(name));
                }
                Inline::Break => out.push_str("<text:line-break/>"),
                Inline::Tab => out.push_str("<text:tab/>"),
            }
        }
        if let Some((style, body)) = open {
            self.span(out, style, &body);
        }
    }

    fn note(&mut self, out: &mut String, n: &Note) {
        // (A label that is not a number is the note's own.)
        let label = if n.label.parse::<usize>().is_ok() {
            String::new()
        } else {
            format!(" text:label=\"{}\"", escape(&n.label))
        };
        let _ = write!(
            out,
            "<text:note text:id=\"ftn{}\" text:note-class=\"footnote\"><text:note-citation{label}>{}</text:note-citation><text:note-body>",
            n.number,
            escape(&n.label)
        );
        self.blocks(out, &n.blocks);
        out.truncate(out.trim_end().len());
        out.push_str("</text:note-body></text:note>");
    }

    /// A field of value `value`.
    fn field(&mut self, f: &Field, value: &[Inline]) -> String {
        let mut text = String::new();
        text_of(value, &mut text);
        let text = escape(&text);
        match f {
            Field::Seq { name, format } => {
                if !self.sequences.contains(name) {
                    self.sequences.push(name.clone());
                }
                self.numbers += 1;
                let name = escape(name);
                format!(
                    "<text:sequence text:ref-name=\"ref{name}{}\" text:name=\"{name}\" text:formula=\"ooow:{name}+1\" style:num-format=\"{format}\">{text}</text:sequence>",
                    self.numbers
                )
            }
            Field::Page => {
                format!("<text:page-number text:select-page=\"current\">{text}</text:page-number>")
            }
            Field::Chapter { level, part } => {
                let display = match part {
                    HeadingPart::Label => "number",
                    HeadingPart::Number => "plain-number",
                    HeadingPart::Title => "name",
                };
                format!(
                    "<text:chapter text:display=\"{display}\" text:outline-level=\"{level}\">{text}</text:chapter>"
                )
            }
        }
    }
}

/// The paragraph properties of style `s`, which restarts the page numbers
/// at `number` if given.
fn para_xml(s: &ParaStyle, number: Option<u32>) -> String {
    let mut attrs = format!(
        "fo:margin-top=\"{}\" fo:margin-bottom=\"0pt\" fo:margin-left=\"{}\" fo:margin-right=\"{}\" fo:text-indent=\"{}\" fo:text-align=\"{}\"",
        pt(s.margin_top),
        pt(s.margin_left),
        pt(s.margin_right),
        pt(s.indent),
        s.align,
    );
    // TeX's baselines, but for lines with pictures taller than them.
    if let Some(l) = s.line {
        let name = if s.line_at_least {
            "style:line-height-at-least"
        } else {
            "fo:line-height"
        };
        let _ = write!(attrs, " {name}=\"{}\"", pt(l));
    }
    if s.page_break {
        attrs.push_str(" fo:break-before=\"page\"");
    }
    if s.keep {
        attrs.push_str(" fo:keep-with-next=\"always\"");
    }
    if let Some(n) = number {
        let _ = write!(attrs, " style:page-number=\"{n}\"");
    }
    if let Some(f) = &s.frame {
        attrs.push_str(&frame_xml(f));
    }
    let drop = s.drop.map_or(String::new(), |(lines, length)| {
        format!(
            "<style:drop-cap style:lines=\"{lines}\" style:length=\"{length}\" style:distance=\"{}\"/>",
            pt(s.drop_distance)
        )
    });
    format!(
        "<style:paragraph-properties {attrs}>{}{drop}</style:paragraph-properties>",
        tabs_xml(s)
    )
}

/// The tab stops of style `s`.
fn tabs_xml(s: &ParaStyle) -> String {
    if s.tabs.is_empty() {
        return String::new();
    }
    let mut out = String::from("<style:tab-stops>");
    for t in &s.tabs {
        let kind = match t.kind {
            TabKind::Left => "",
            TabKind::Center => " style:type=\"center\"",
            TabKind::Right => " style:type=\"right\"",
        };
        let leader = match (t.leader, t.solid) {
            (false, _) => "",
            (true, false) => " style:leader-style=\"dotted\" style:leader-text=\".\"",
            (true, true) => " style:leader-style=\"solid\" style:leader-width=\"auto\"",
        };
        let _ = write!(
            out,
            "<style:tab-stop style:position=\"{}\"{kind}{leader}/>",
            pt(t.position)
        );
    }
    out.push_str("</style:tab-stops>");
    out
}

/// The properties of a paragraph in the box of frame `f`.
fn frame_xml(f: &Frame) -> String {
    let mut out = String::new();
    let sides = ["top", "bottom", "left", "right"];
    for (side, rule) in sides.iter().zip(&f.rules) {
        let rule = rule.as_ref().map_or("none".to_owned(), |(w, color)| {
            format!("{} solid {color}", pt(*w))
        });
        let _ = write!(out, " fo:border-{side}=\"{rule}\"");
    }
    for (side, p) in sides.iter().zip(f.padding) {
        let _ = write!(out, " fo:padding-{side}=\"{}\"", pt(p));
    }
    if let Some(b) = &f.background {
        let _ = write!(out, " fo:background-color=\"{b}\"");
    }
    if f.last {
        out.push_str(" style:join-border=\"false\"");
    }
    out
}

/// The parts of `styles.xml` for the heads and feet: the common styles of
/// their paragraphs, the automatic styles with the page layouts, the
/// master pages.
struct Heads {
    common: String,
    auto: String,
    masters: String,
}

/// The heads and feet, the page layouts and the master pages.
fn heads(flow: &Flow) -> Heads {
    let mut w = Writer {
        text: StyleSet::new("text", "MT"),
        para: StyleSet::new("paragraph", "MP"),
        picture: HEAD_PICTURE,
        ..Writer::new(flow, false)
    };
    // The style of the text of the first head and of the first foot is
    // that of their common paragraph styles.
    let mut common = String::new();
    let mut bases = [None, None];
    for (k, name) in ["Header", "Footer"].into_iter().enumerate() {
        let part = |m: &'_ Master| {
            if k == 0 {
                m.header.is_some()
            } else {
                m.footer.is_some()
            }
        };
        if !flow.masters.iter().any(part) {
            continue;
        }
        let base = flow
            .masters
            .iter()
            .filter_map(|m| {
                if k == 0 {
                    m.header.as_ref()
                } else {
                    m.footer.as_ref()
                }
            })
            .flat_map(|h| h.blocks.iter().chain(h.left.iter().flatten()))
            .find_map(|b| match b {
                Block::Para(p) => first_style(&p.content),
                _ => None,
            });
        // (Only its font: text without its capitals, rules or height could
        // not undo them.)
        let style = base.and_then(|s| flow.text_styles.get(s));
        let common_style = style.map(|s| TextStyle {
            family: s.family.clone(),
            size: s.size,
            color: s.color.clone(),
            bold: s.bold,
            italic: s.italic,
            ..TextStyle::default()
        });
        bases[k] = base.filter(|_| style == common_style.as_ref());
        let props = common_style.as_ref().map_or(String::new(), text_xml);
        let _ = writeln!(
            common,
            "<style:style style:name=\"{name}\" style:family=\"paragraph\" style:parent-style-name=\"Standard\" style:class=\"extra\">{props}</style:style>"
        );
    }
    let mut layouts: Vec<String> = Vec::new();
    let mut layouts_xml = String::new();
    let mut masters = String::new();
    for m in &flow.masters {
        let layout = layout_xml(flow, m);
        let k = match layouts.iter().position(|l| *l == layout) {
            Some(k) => k,
            None => {
                let _ = writeln!(
                    layouts_xml,
                    "<style:page-layout style:name=\"pm{}\"{layout}</style:page-layout>",
                    layouts.len() + 1
                );
                layouts.push(layout);
                layouts.len() - 1
            }
        };
        let display = m.name.replace("_20_", " ");
        let _ = write!(
            masters,
            "<style:master-page style:name=\"{0}\"{1} style:page-layout-name=\"pm{2}\"{3}>",
            escape(&m.name),
            if display == m.name {
                String::new()
            } else {
                format!(" style:display-name=\"{}\"", escape(&display))
            },
            k + 1,
            m.next.as_ref().map_or(String::new(), |n| format!(
                " style:next-style-name=\"{}\"",
                escape(n)
            )),
        );
        for (k, (part, element)) in [(&m.header, "header"), (&m.footer, "footer")]
            .into_iter()
            .enumerate()
        {
            if let Some(p) = part {
                w.base = bases[k];
                w.head_foot(&mut masters, p, element);
            }
        }
        masters.push_str("</style:master-page>\n");
    }
    let pictures = if masters.contains(HEAD_PICTURE) {
        picture_style(HEAD_PICTURE)
    } else {
        String::new()
    };
    Heads {
        common,
        auto: w.para.xml + &w.text.xml + &layouts_xml + &pictures,
        masters,
    }
}

impl Writer<'_> {
    /// The header or footer `part`, its left-hand pages' in an element of
    /// its own.
    fn head_foot(&mut self, out: &mut String, part: &HeadFoot, element: &str) {
        let sides = [
            (Some(&part.blocks), String::new()),
            (part.left.as_ref(), "-left".to_owned()),
        ];
        for (blocks, side) in sides {
            let Some(blocks) = blocks else { continue };
            let _ = write!(out, "<style:{element}{side}>");
            for b in blocks {
                let Block::Para(p) = b else { continue };
                let Some(s) = self.flow.para_styles.get(p.style) else {
                    continue;
                };
                // (Its alignment and tab stops; the rest is the common
                // style's.)
                let props = format!(
                    "<style:paragraph-properties fo:text-align=\"{}\">{}</style:paragraph-properties>",
                    s.align,
                    tabs_xml(s)
                );
                let style = self.para.get_child_on(&s.parent, None, props);
                let _ = write!(out, "<text:p text:style-name=\"{style}\">");
                self.line(out, &p.content);
                out.push_str("</text:p>");
            }
            let _ = write!(out, "</style:{element}{side}>");
        }
    }
}

/// The page layout of master page `m`, without its name.
fn layout_xml(flow: &Flow, m: &Master) -> String {
    // (Mirrored: the left margin is the inner one, the right on even
    // pages.)
    let usage = if m.right {
        " style:page-usage=\"right\""
    } else if flow.mirrored {
        " style:page-usage=\"mirrored\""
    } else {
        ""
    };
    let mut out = format!(
        "{usage}><style:page-layout-properties fo:page-width=\"{}\" fo:page-height=\"{}\" fo:margin-top=\"{}\" fo:margin-bottom=\"{}\" fo:margin-left=\"{}\" fo:margin-right=\"{}\"{} style:print-orientation=\"{}\"/>",
        pt(flow.page_width),
        pt(flow.page_height),
        pt(m.margin_top),
        pt(m.margin_bottom),
        pt(flow.text_left),
        pt((flow.page_width - flow.text_left - flow.text_width).max(0.0)),
        if m.format == "1" {
            String::new()
        } else {
            format!(" style:num-format=\"{}\"", m.format)
        },
        if flow.page_width > flow.page_height {
            "landscape"
        } else {
            "portrait"
        },
    );
    for (part, element, gap) in [
        (&m.header, "header", "fo:margin-bottom"),
        (&m.footer, "footer", "fo:margin-top"),
    ] {
        if let Some(p) = part {
            let _ = write!(
                out,
                "<style:{element}-style><style:header-footer-properties fo:min-height=\"{}\" {gap}=\"{}\"/></style:{element}-style>",
                pt(p.height - p.gap),
                pt(p.gap)
            );
        }
    }
    out
}

/// The style of the notes' numbers in the notes and their configuration:
/// raised, or, where the notes set their numbers in their text
/// (babel-french's `1. Text`), followed by a full stop and a space.
fn note_styles(flow: &Flow) -> String {
    let superior = crate::styles::superior();
    let props = text_xml(flow.notes.style.as_ref().unwrap_or(&superior));
    let suffix = flow.notes.suffix.as_ref().map_or(String::new(), |s| {
        format!(" style:num-suffix=\"{}\"", escape(s))
    });
    format!(
        "<style:style style:name=\"Footnote_20_Symbol\" style:display-name=\"Footnote Symbol\" style:family=\"text\">{props}</style:style>\n\
         <text:notes-configuration text:note-class=\"footnote\" text:citation-style-name=\"Footnote_20_Symbol\" text:citation-body-style-name=\"Footnote_20_anchor\" style:num-format=\"1\"{suffix} text:start-value=\"0\" text:footnotes-position=\"page\" text:start-numbering-at=\"document\"/>\n"
    )
}

/// The default paragraph style: hyphenated in language `lang`.
fn language(lang: Option<&str>) -> String {
    let props = lang.map_or(String::new(), |l| {
        let (l, country) = l.split_once('-').unwrap_or((l, "none"));
        format!(
            "<style:text-properties fo:language=\"{}\" fo:country=\"{}\" fo:hyphenate=\"true\" fo:hyphenation-remain-char-count=\"2\" fo:hyphenation-push-char-count=\"2\"/>",
            escape(l),
            escape(country)
        )
    });
    format!(
        "<style:default-style style:family=\"paragraph\"><style:paragraph-properties style:writing-mode=\"page\"/>{props}</style:default-style>\n"
    )
}

/// The sequences that number captions: Writer's and those of the
/// document's captions.
fn sequence_decls(used: &[String]) -> String {
    let own = ["Illustration", "Table", "Text", "Drawing", "Figure"];
    let mut s = String::from("<text:sequence-decls>");
    for n in own
        .into_iter()
        .chain(used.iter().map(String::as_str).filter(|u| !own.contains(u)))
    {
        let _ = write!(
            s,
            "<text:sequence-decl text:display-outline-level=\"0\" text:name=\"{}\"/>",
            escape(n)
        );
    }
    s.push_str("</text:sequence-decls>\n");
    s
}

/// The text style of the labels of chapter heads.
const LABEL_STYLE: &str = "Chapter_20_Label";

/// The definition of [`LABEL_STYLE`], for labels as `label`.
fn label_style(flow: &Flow, label: &[Inline]) -> String {
    let style: Option<&TextStyle> = first_style(label).and_then(|s| flow.text_styles.get(s));
    format!(
        "<style:style style:name=\"{LABEL_STYLE}\" style:display-name=\"Chapter Label\" style:family=\"text\">{}</style:style>\n",
        style.map_or(String::new(), text_xml)
    )
}

/// The outline: headings without numbers of Writer's (their numbers are
/// LaTeX's, in their text), but for chapters whose labels have the words
/// `label`: theirs (the words, the number, a new line).
fn outline_style(label: Option<&str>) -> String {
    let mut s = String::from("<text:outline-style style:name=\"Outline\">");
    if let Some(words) = label {
        // (Writer's line after the label: an extension of ODF.)
        let _ = write!(
            s,
            "<text:outline-level-style text:level=\"1\" style:num-format=\"1\" style:num-prefix=\"{} \" text:style-name=\"{LABEL_STYLE}\"><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\" text:label-followed-by=\"space\" loext:label-followed-by=\"newline\" fo:text-indent=\"0pt\" fo:margin-left=\"0pt\"/></style:list-level-properties></text:outline-level-style>",
            escape(words)
        );
    }
    let from = if label.is_some() { 2 } else { 1 };
    for l in from..=10 {
        let _ = write!(
            s,
            "<text:outline-level-style text:level=\"{l}\" style:num-format=\"\"/>"
        );
    }
    s.push_str("</text:outline-style>\n");
    s
}
