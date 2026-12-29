//! The ODT writer: a [`Flow`] as an OpenDocument text document.
//!
//! The writer goes over the document twice: once to find the role of each
//! paragraph and the formatting that each role's paragraphs share
//! ([`Roles`]), which its named style has, and once to write it. What a
//! paragraph or a run has of its own (a centred paragraph, `\small` text,
//! a page break) is in automatic styles. A run that differs from its
//! paragraph by the italic shape, the bold weight or a typewriter font has
//! the character style `Emphasis`, `Strong Emphasis` or `Source Text`.
//!
//! The chapters' labels are the outline numbering's, tables of
//! contents and lists of floats are indexes, which Writer can update, and
//! the numbers of captions, notes and pages are fields.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use retex_flow::{
    Block, Cell, ContentsKind, Field, Flow, Font, Group, GroupKind, HeadFoot, Heading, HeadingPart,
    Inline, Label, Leader, List, ListId, ListStyle, Master, Note, NumberFormat, PageStart, Para,
    ParaId, ParaStyle, Position, Purpose, Referred, Role, Table, Target, TextId, TextStyle,
    VerticalAlign,
};

use crate::boxes::{Frames, ParaFrame, flat};
use crate::odtstyles::{self, Place, common_styles, list_kind, para_xml, role_style, tabs_xml};
use crate::package::{NS, XML_HEAD, package};
use crate::para::{COVERED_CELL, Rules, borders_xml, level_xml};
use crate::references::{field_of, is_endnote, note_name};
use crate::roles::{
    self, Key, Props, Roles, Seen, Value, margins, para_props, text_mode, text_props, typewriter,
};
use crate::styles::{
    StyleSet, align_name, escape, font_decls, format_code, pt, text_content, text_extras, text_xml,
};

const MIME: &str = "application/vnd.oasis.opendocument.text";

/// The package of `flow` as an ODT document.
pub fn write(flow: Flow) -> Vec<u8> {
    let (flow, frames) = &flat(flow);
    let (mut content, mut styles, objects) = document(flow, frames);
    // The fonts that no style names (those of formulas shown as pictures)
    // are left out.
    let (used, unused): (Vec<Font>, Vec<Font>) = flow.fonts.iter().cloned().partition(|f| {
        let name = format!("style:font-name=\"{}\"", escape(&f.family));
        content.contains(&name) || styles.contains(&name)
    });
    let decls = font_decls(&used);
    for part in [&mut content, &mut styles] {
        // (Before any text of the document.)
        if let Some(at) = part.find(FONTS_END) {
            part.insert_str(at, &decls);
        }
    }
    let mut files: Vec<_> = flow
        .resources
        .iter()
        .filter(|(name, _)| !unused.iter().any(|f| f.resource.as_ref() == Some(name)))
        .map(|(name, r)| {
            // (Writer's name for the type of fonts.)
            let media_type = match r.media_type {
                "font/otf" | "font/ttf" => "application/x-font-otf",
                m => m,
            };
            (name.clone(), media_type, r.data.clone())
        })
        .collect();
    for (k, (math, size)) in objects.iter().enumerate() {
        files.extend(formula_object(&object_name(k), math, *size));
    }
    package(MIME, &content, &styles, &files, &flow.metadata)
}

/// The end of the declarations of fonts, which `write` completes.
const FONTS_END: &str = "</office:font-face-decls>";

/// The default style of pictures, and the style of the marks of notes.
const GRAPHICS: &str = "<style:default-style style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:default-style>\n";
const NOTE_MARK: &str = "<style:style style:name=\"Footnote_20_anchor\" style:display-name=\"Footnote Anchor\" style:family=\"text\"><style:text-properties style:text-position=\"super 58%\"/></style:style>\n";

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

/// The content and the styles of the document, without its fonts, and its
/// formulas (their XML, their size).
fn document(flow: &Flow, frames: &Frames) -> (String, String, Vec<(String, f64)>) {
    let labels = flow.blocks.iter().find_map(chapter_label);
    let named = Named::new(flow);
    let mut w = Writer::new(flow, labels.is_some());
    w.named = Some(&named);
    w.frames = Some(frames);
    let mut body = String::new();
    w.blocks(&mut body, &flow.blocks);
    let content = format!(
        "{XML_HEAD}<office:document-content {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{FONTS_END}\n\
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
         <office:font-face-decls>\n{FONTS_END}\n\
         <office:styles>\n{}{GRAPHICS}{}{}{NOTE_MARK}{}{}{}{}</office:styles>\n\
         <office:automatic-styles>\n{}</office:automatic-styles>\n\
         <office:master-styles>\n{}</office:master-styles>\n\
         </office:document-styles>\n",
        language(flow.metadata.language.as_deref()),
        common_styles(&named.roles),
        named.list_styles(flow),
        note_styles(flow),
        labels.map_or(String::new(), |l| label_style(flow, &l.content)),
        outline_style(labels.map(|l| l.words.as_str())),
        heads.common,
        heads.auto,
        heads.masters,
    );
    (content, styles, w.objects)
}

/// The name of formula object `k` of the package.
fn object_name(k: usize) -> String {
    format!("Formula{}", k + 1)
}

/// The files of formula object `name`: a document of its own, whose
/// settings have the size of its text, in whole points.
fn formula_object(name: &str, math: &str, size: f64) -> [(String, &'static str, Vec<u8>); 3] {
    let settings = format!(
        "{XML_HEAD}<office:document-settings {NS} office:version=\"1.3\"><office:settings><config:config-item-set config:name=\"ooo:configuration-settings\"><config:config-item config:name=\"BaseFontHeight\" config:type=\"short\">{}</config:config-item></config:config-item-set></office:settings></office:document-settings>\n",
        size.round().clamp(4.0, 127.0)
    );
    [
        (
            format!("{name}/"),
            "application/vnd.oasis.opendocument.formula",
            Vec::new(),
        ),
        (
            format!("{name}/content.xml"),
            "text/xml",
            format!("{XML_HEAD}{math}\n").into_bytes(),
        ),
        (
            format!("{name}/settings.xml"),
            "text/xml",
            settings.into_bytes(),
        ),
    ]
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
            Inline::Picture(p) => out.push_str(p.text()),
            Inline::Tab | Inline::Break => out.push(' '),
            Inline::Note(_) | Inline::Anchor(_) | Inline::Page(_) => {}
        }
    }
}

/// The named styles of the document's body.
struct Named {
    roles: Roles,
    /// The paragraphs of the body in the order in which they are written,
    /// those of a note after the one with its mark: the style of the role
    /// of each, and its properties.
    paras: Vec<(&'static str, Props)>,
    /// The typewriter font of `Source Text`, if one.
    source: Option<Value>,
    /// The list styles that have names.
    lists: HashMap<ListId, &'static str>,
}

impl Named {
    fn new(flow: &Flow) -> Named {
        let mut c = Collector {
            flow,
            seen: Vec::new(),
            lists: HashMap::new(),
        };
        c.blocks(&flow.blocks, At::default());
        let seen = c.seen;
        // The body's font is Standard's, from which the others derive.
        let body = |p: &&Seen| ["Text_20_body", "First_20_line_20_indent"].contains(&p.style);
        let standard = if seen.iter().any(|p| body(&p)) {
            text_mode(seen.iter().filter(body))
        } else {
            text_mode(seen.iter())
        };
        let mut roles = Roles::new(
            &odtstyles::parents(),
            &seen,
            &[("Standard", standard)],
            Props::new(),
        );
        // Of the runs whose font is not their paragraph's.
        let own: Vec<(Props, usize)> = seen
            .iter()
            .flat_map(|p| p.runs.iter().map(|r| (roles.text_own(p.style, &r.0), r.1)))
            .collect();
        let source = typewriter(own.iter().map(|r| (&r.0, r.1))).map(Value::Word);
        let italic = Value::Word("italic".to_owned());
        let bold = Value::Word("bold".to_owned());
        roles.set_text("Emphasis", Props::from([(Key::Slant, italic)]));
        roles.set_text("Strong_20_Emphasis", Props::from([(Key::Weight, bold)]));
        if let Some(f) = &source {
            roles.set_text("Source_20_Text", Props::from([(Key::Font, f.clone())]));
        }
        // The list style most lists of a kind (bullets, numbers of a
        // format) have is a named one, the first of those used as often.
        let mut best: BTreeMap<&'static str, (ListId, usize)> = BTreeMap::new();
        for (id, s) in flow.list_styles.iter().enumerate() {
            let uses = c.lists.get(&id).copied().unwrap_or(0);
            if let Some(kind) = list_kind(s)
                && uses > best.get(kind).map_or(0, |b| b.1)
            {
                best.insert(kind, (id, uses));
            }
        }
        Named {
            roles,
            paras: seen.into_iter().map(|p| (p.style, p.para)).collect(),
            source,
            lists: best.into_iter().map(|(kind, (id, _))| (id, kind)).collect(),
        }
    }

    /// The definitions of the named list styles.
    fn list_styles(&self, flow: &Flow) -> String {
        let mut out = String::new();
        for (id, s) in flow.list_styles.iter().enumerate() {
            if let Some(name) = self.lists.get(&id) {
                let _ = writeln!(
                    out,
                    "<text:list-style style:name=\"{name}\" style:display-name=\"{}\">{}</text:list-style>",
                    name.replace("_20_", " "),
                    levels_xml(s)
                );
            }
        }
        out
    }

    /// The style of text of style `s` in a paragraph of style `para`: a
    /// character style for most of the difference, if one, and the
    /// properties of the rest.
    fn text(&self, para: &str, s: &TextStyle) -> (Option<&'static str>, String) {
        let props = text_props(s);
        let extras = text_extras(s);
        let mut own = self.roles.text_own(para, &props);
        // (What the paragraph has and the text does not say: a raised
        // number's weight and shape.)
        if s.family.is_none() && !extras.is_empty() {
            for k in [Key::Weight, Key::Slant] {
                if self.roles.resolve(Some(para), k).is_some() {
                    own.insert(k, Value::Word("normal".to_owned()));
                }
            }
        }
        let is = |k: Key, word: &str| own.get(&k).is_some_and(|v| v.word() == word);
        let character = if self.source.is_some() && own.get(&Key::Font) == self.source.as_ref() {
            Some(("Source_20_Text", Key::Font))
        } else if is(Key::Weight, "bold") {
            Some(("Strong_20_Emphasis", Key::Weight))
        } else if is(Key::Slant, "italic") {
            Some(("Emphasis", Key::Slant))
        } else {
            None
        };
        if let Some((_, k)) = character {
            own.remove(&k);
        }
        (character.map(|c| c.0), odtstyles::text_xml(&own, &extras))
    }
}

/// The levels of list style `s`.
fn levels_xml(s: &ListStyle) -> String {
    let levels = s.levels.iter().enumerate();
    levels.map(|(k, l)| level_xml(k + 1, l)).collect()
}

/// Where a paragraph is: whether in a cell, in a list, of a style and at
/// a depth, and in a table of contents.
#[derive(Clone, Copy, Default)]
struct At {
    in_cell: bool,
    list: Option<(ListId, usize)>,
    contents: Option<ContentsKind>,
}

/// What goes over the body in the order in which it is written.
struct Collector<'f> {
    flow: &'f Flow,
    seen: Vec<Seen>,
    /// How often each list style is used.
    lists: HashMap<ListId, usize>,
}

impl Collector<'_> {
    fn blocks(&mut self, blocks: &[Block], at: At) {
        for b in blocks {
            match b {
                Block::Para(p) => self.para(p, at),
                Block::Heading(h) => {
                    self.seen(h.style, &h.content, at, odtstyles::heading_style(h.level))
                }
                Block::List(l) => {
                    if l.depth <= 1 {
                        *self.lists.entry(l.style).or_default() += 1;
                    }
                    let style = at.list.map_or(l.style, |o| o.0);
                    let at = At {
                        list: Some((style, l.depth)),
                        ..at
                    };
                    l.items.iter().for_each(|i| self.blocks(&i.blocks, at));
                }
                Block::Table(t) => {
                    let at = At {
                        in_cell: true,
                        ..At::default()
                    };
                    for c in t.rows.iter().flat_map(|r| &r.cells) {
                        if c.blocks.is_empty() {
                            self.seen.push(Seen {
                                style: "Table_20_Contents",
                                para: Props::new(),
                                runs: Vec::new(),
                            });
                        }
                        self.blocks(&c.blocks, at);
                    }
                }
                Block::Group(Group { kind, blocks }) => {
                    let mut blocks = &blocks[..];
                    let mut at = at;
                    if let GroupKind::Contents(kind) = kind {
                        if let Some((Block::Heading(h), rest)) = blocks.split_first()
                            && let Some(style) = index_heading(*kind)
                        {
                            self.seen(h.style, &h.content, at, style);
                            blocks = rest;
                        }
                        at.contents = Some(*kind);
                    }
                    self.blocks(blocks, at);
                }
            }
        }
    }

    fn para(&mut self, p: &Para, at: At) {
        let numbered = |id: ListId, depth: usize| {
            let levels = self.flow.list_styles.get(id).map(|s| &s.levels[..]);
            let level = levels.and_then(|l| l.get(depth - 1).or(l.last()));
            level.is_some_and(|l| matches!(l.label, Label::Number { .. }))
        };
        let s = self.flow.para_styles.get(p.style);
        let place = Place {
            in_cell: at.in_cell,
            list: at.list.map(|(id, depth)| (numbered(id, depth), depth)),
            contents: at.contents,
            indented: s.is_some_and(|s| s.indent > 0.5),
        };
        self.seen(p.style, &p.content, at, role_style(&p.role, &place));
    }

    /// A paragraph of style `id` that has the named style `style`.
    fn seen(&mut self, id: ParaId, line: &[Inline], at: At, style: &'static str) {
        let default = ParaStyle::default();
        let s = self.flow.para_styles.get(id).unwrap_or(&default);
        let mut runs = Vec::new();
        roles::runs(line, self.flow, &mut runs);
        self.seen.push(Seen {
            style,
            para: para_props(s, Some(margins(s)), 0.0),
            runs,
        });
        self.notes(line, at);
    }

    /// The notes whose marks are in `line`.
    fn notes(&mut self, line: &[Inline], at: At) {
        for i in line {
            match i {
                Inline::Note(n) => self.blocks(&n.blocks, At { list: None, ..at }),
                Inline::Link(_, l) => self.notes(l, at),
                Inline::Formula(f) => self.notes(&f.shown, at),
                _ => {}
            }
        }
    }
}

/// The style of the title of an index (none: a list that ODF has no index
/// for).
fn index_heading(kind: ContentsKind) -> Option<&'static str> {
    Some(match kind {
        ContentsKind::Headings => "Contents_20_Heading",
        ContentsKind::Figures => "Figure_20_Index_20_Heading",
        ContentsKind::Tables => "Table_20_Index_20_Heading",
        ContentsKind::Other => return None,
    })
}

/// What writes the body or the heads and feet: the automatic styles so
/// far, and what is numbered.
struct Writer<'f> {
    flow: &'f Flow,
    text: StyleSet,
    para: StyleSet,
    lists: StyleSet,
    /// The style of the list being written.
    list_around: Option<ListId>,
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
    /// The named styles of the body (none: in heads and feet), the
    /// number of paragraphs written, and the style of the last.
    named: Option<&'f Named>,
    /// The frames of the paragraphs of boxes.
    frames: Option<&'f Frames>,
    /// The formulas of the body so far (their XML, their size), and that of
    /// the picture to be written.
    objects: Vec<(String, f64)>,
    object: Option<usize>,
    written: usize,
    role: &'static str,
}

impl<'f> Writer<'f> {
    fn new(flow: &'f Flow, labels: bool) -> Writer<'f> {
        Writer {
            flow,
            text: StyleSet::new("text", "T"),
            para: StyleSet::new("paragraph", "P"),
            lists: StyleSet::new_list("L"),
            objects: Vec::new(),
            object: None,
            list_around: None,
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
            named: None,
            frames: None,
            written: 0,
            role: "Standard",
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
                    GroupKind::Columns {
                        count,
                        gap,
                        balanced,
                    } => self.section(out, (*count, *balanced), *gap, blocks),
                    GroupKind::Contents(kind) => self.index(out, *kind, blocks),
                    // (The others are not in a flat document.)
                    _ => self.blocks(out, blocks),
                },
            }
        }
    }

    /// The name of the style of the next paragraph of the body, of style
    /// `id`, which starts page `start`.
    fn para_style(&mut self, id: Option<ParaId>, start: Option<&PageStart>) -> String {
        let Some(named) = self.named else {
            return "Standard".to_owned();
        };
        let Some((role, props)) = named.paras.get(self.written) else {
            return "Text_20_body".to_owned();
        };
        // (The document starts with its first paragraph.)
        let breaks = start.is_some() && self.written > 0;
        self.written += 1;
        self.role = role;
        let s = id.and_then(|id| self.flow.para_styles.get(id));
        let frame = id.and_then(|id| self.frames?.get(&id));
        let (attrs, drop) =
            s.map_or_else(Default::default, |s| para_extras(s, start, breaks, frame));
        let xml = para_xml(&named.roles.para_own(role, props), &attrs, &drop);
        let master = start.and_then(|p| p.master.as_deref());
        if xml.is_empty() && master.is_none() {
            return (*role).to_owned();
        }
        self.para.get_child_on(role, master, xml)
    }

    fn paragraph(&mut self, out: &mut String, p: &Para) {
        let style = self.para_style(Some(p.style), p.start.as_ref());
        let _ = write!(out, "<text:p text:style-name=\"{style}\">");
        self.line(out, &p.content);
        out.push_str("</text:p>\n");
    }

    fn heading(&mut self, out: &mut String, h: &Heading) {
        let style = self.para_style(Some(h.style), h.start.as_ref());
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
        // (A list in an item has the style of the list around it, unless
        // its items are labelled otherwise.)
        let around = self.list_around.replace(l.style);
        if l.depth <= 1 || around != Some(l.style) {
            let name = match self.named.and_then(|n| n.lists.get(&l.style)) {
                Some(name) => (*name).to_owned(),
                None => {
                    let s = self.flow.list_styles.get(l.style);
                    self.lists.get(s.map_or(String::new(), levels_xml))
                }
            };
            let _ = write!(out, " text:style-name=\"{name}\"");
        }
        out.push('>');
        for i in &l.items {
            match i.value {
                Some(v) => {
                    let _ = write!(out, "<text:list-item text:start-value=\"{v}\">");
                }
                None => out.push_str("<text:list-item>"),
            }
            self.blocks(out, &i.blocks);
            out.push_str("</text:list-item>");
        }
        out.push_str("</text:list>");
        self.list_around = around;
    }

    /// The text of `blocks` in `count` columns, of equal height if
    /// `balanced`.
    fn section(
        &mut self,
        out: &mut String,
        (count, balanced): (usize, bool),
        gap: f64,
        blocks: &[Block],
    ) {
        if self.section_styles.insert(count) {
            let _ = writeln!(
                self.sections,
                "<style:style style:name=\"Sect{count}\" style:family=\"section\"><style:section-properties text:dont-balance-text-columns=\"{}\"><style:columns fo:column-count=\"{count}\" fo:column-gap=\"{}\"/></style:section-properties></style:style>",
                !balanced,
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
            let style = self.para_style(None, None);
            let _ = write!(out, "<text:p text:style-name=\"{style}\"/>");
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
        let (el, name) = match kind {
            ContentsKind::Headings => ("table-of-content", "Table of Contents"),
            ContentsKind::Figures => ("illustration-index", "Illustration Index"),
            ContentsKind::Tables => ("table-index", "Table Index"),
            ContentsKind::Other => return self.blocks(out, blocks),
        };
        let heading = index_heading(kind).unwrap_or("Index");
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
                    odtstyles::contents(level),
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
            let style = self.para_style(Some(h.style), h.start.as_ref());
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
                    let Role::ContentsEntry(level) = p.role else {
                        continue;
                    };
                    let tabs = self.flow.para_styles.get(p.style).map(|s| &s.tabs);
                    let dots = tabs.is_some_and(|t| t.iter().any(|t| t.leader == Leader::Dots));
                    out.push((level, dots));
                }
                Block::List(l) => l.items.iter().for_each(|i| self.entries(&i.blocks, out)),
                Block::Group(g) => self.entries(&g.blocks, out),
                Block::Heading(_) | Block::Table(_) => {}
            }
        }
    }

    /// `body` in a span of text style `style`.
    fn span(&mut self, out: &mut String, style: Option<TextId>, body: &str) {
        let style = style.and_then(|s| self.flow.text_styles.get(s).map(|t| (s, t)));
        let name = style.and_then(|(id, s)| {
            let (character, xml) = match self.named {
                Some(n) => n.text(self.role, s),
                // (A head's text in its common style's needs no span.)
                None if self.base == Some(id) => (None, String::new()),
                None => (None, text_xml(s)),
            };
            match (character, xml.is_empty()) {
                (None, true) => None,
                (Some(c), true) => Some(c.to_owned()),
                (Some(c), false) => Some(self.text.get_child_on(c, None, xml)),
                (None, false) => Some(self.text.get(xml)),
            }
        });
        match name {
            Some(n) => {
                let _ = write!(out, "<text:span text:style-name=\"{n}\">{body}</text:span>");
            }
            None => out.push_str(body),
        }
    }

    fn line(&mut self, out: &mut String, line: &[Inline]) {
        // The text since the last change of style.
        let mut open: Option<(Option<TextId>, String)> = None;
        for i in line {
            let i = field_of(i);
            let piece = match i {
                Inline::Text(t, s) => Some((Some(*s), text_content(t))),
                Inline::Field(f, value) => Some((first_style(value), self.field(f, value))),
                // The text's style around the link: Writer gives links
                // to addresses a style of their own.
                Inline::Link(Target::Uri(uri), l) => {
                    let mut text = String::new();
                    text_of(l, &mut text);
                    let a = format!(
                        "<text:a{} xlink:type=\"simple\" xlink:href=\"{}\">{}</text:a>",
                        if self.named.is_some() {
                            " text:style-name=\"Internet_20_link\" text:visited-style-name=\"Visited_20_Internet_20_Link\""
                        } else {
                            ""
                        },
                        escape(uri),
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
                Inline::Link(Target::Uri(_), _) | Inline::Page(_) => {}
                Inline::Link(Target::Anchor(name), l) => {
                    let _ = write!(
                        out,
                        "<text:a xlink:type=\"simple\" xlink:href=\"#{}\">",
                        escape(name)
                    );
                    self.line(out, l);
                    out.push_str("</text:a>");
                }
                Inline::Picture(p) => {
                    let mime = self
                        .flow
                        .resources
                        .get(&p.resource)
                        .map(|r| r.media_type)
                        // (Writer finds out what an image file is.)
                        .filter(|m| self.picture == HEAD_PICTURE || *m == "image/svg+xml")
                        .map_or(String::new(), |m| format!(" draw:mime-type=\"{m}\""));
                    let title = if p.text().is_empty() {
                        String::new()
                    } else {
                        format!("<svg:title>{}</svg:title>", escape(p.text()))
                    };
                    let object = self.object.take().map_or(String::new(), |k| {
                        format!(
                            "<draw:object xlink:href=\"./{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>",
                            object_name(k)
                        )
                    });
                    let _ = write!(
                        out,
                        "<draw:frame draw:style-name=\"{}\" text:anchor-type=\"as-char\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\" draw:z-index=\"0\">{object}<draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"{mime}/>{title}</draw:frame>",
                        self.picture,
                        pt(-p.above),
                        pt(p.width),
                        pt(p.height),
                        escape(&p.resource)
                    );
                }
                Inline::Note(n) => self.note(out, n),
                // The formula, and the picture that shows it until it is
                // edited. (In heads and feet: the picture.)
                Inline::Formula(f) => {
                    if self.named.is_some() && crate::formulas::one_picture(f) {
                        self.object = Some(self.objects.len());
                        let size = crate::formulas::text_size(f, line, &self.flow.text_styles);
                        self.objects.push((f.math.formula_object(), size));
                    }
                    self.line(out, &f.shown);
                }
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
            "<text:note text:id=\"{}\" text:note-class=\"{}\"><text:note-citation{label}>{}</text:note-citation><text:note-body>",
            note_name(n),
            if n.endnote { "endnote" } else { "footnote" },
            escape(&n.label)
        );
        let role = self.role;
        self.blocks(out, &n.blocks);
        self.role = role;
        out.truncate(out.trim_end().len());
        out.push_str("</text:note-body></text:note>");
    }

    /// A field of value `value`.
    fn field(&mut self, f: &Field, value: &[Inline]) -> String {
        let mut text = String::new();
        text_of(value, &mut text);
        let text = escape(&text);
        match f {
            Field::Sequence { name, format } => {
                let format = format_code(*format);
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
            Field::Number { name } => {
                let text = match value {
                    [Inline::Field(f, value)] => self.field(f, value),
                    _ => text,
                };
                let name = escape(name);
                format!(
                    "<text:bookmark-start text:name=\"{name}\"/>{text}<text:bookmark-end text:name=\"{name}\"/>"
                )
            }
            Field::Reference { to, what } => {
                // (Without a format: the number of the page, in the
                // numerals of its style.)
                let format = match what {
                    Referred::Page | Referred::NotePage => "",
                    Referred::Item => " text:reference-format=\"number\"",
                    Referred::Number | Referred::Note => " text:reference-format=\"text\"",
                };
                let (element, class) = match what {
                    Referred::Note | Referred::NotePage if is_endnote(to) => {
                        ("note-ref", " text:note-class=\"endnote\"")
                    }
                    Referred::Note | Referred::NotePage => {
                        ("note-ref", " text:note-class=\"footnote\"")
                    }
                    _ => ("bookmark-ref", ""),
                };
                format!(
                    "<text:{element}{class}{format} text:ref-name=\"{}\">{text}</text:{element}>",
                    escape(to)
                )
            }
            Field::PageNumber => {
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

/// The paragraph properties of style `s` that no role's style has, as
/// attributes and an element (a drop cap); `start`: the page that starts
/// with it, `breaks`: whether it is not the document's first; `frame`: that
/// of the box it is in.
fn para_extras(
    s: &ParaStyle,
    start: Option<&PageStart>,
    breaks: bool,
    frame: Option<&ParaFrame>,
) -> (String, String) {
    let mut attrs = String::new();
    if breaks {
        attrs.push_str(" fo:break-before=\"page\"");
    }
    if s.keep {
        attrs.push_str(" fo:keep-with-next=\"always\"");
    }
    if let Some(n) = start.and_then(|p| p.number) {
        let _ = write!(attrs, " style:page-number=\"{n}\"");
    }
    if s.rtl {
        attrs.push_str(" style:writing-mode=\"rl-tb\"");
    }
    if let Some(f) = frame {
        attrs.push_str(&frame_xml(f));
    }
    let drop = s.drop.map_or(String::new(), |d| {
        format!(
            "<style:drop-cap style:lines=\"{}\" style:length=\"{}\" style:distance=\"{}\"/>",
            d.lines,
            d.characters,
            pt(d.distance)
        )
    });
    (attrs, drop)
}

/// The properties of a paragraph in the box of frame `f`.
fn frame_xml(f: &ParaFrame) -> String {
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
                    align_name(s.align),
                    if s.tabs.is_empty() {
                        String::new()
                    } else {
                        tabs_xml(&s.tabs)
                    }
                );
                let style =
                    self.para
                        .get_child_on(role_style(&p.role, &Place::default()), None, props);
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
    } else if flow.page.mirrored {
        " style:page-usage=\"mirrored\""
    } else {
        ""
    };
    let mut out = format!(
        "{usage}><style:page-layout-properties fo:page-width=\"{}\" fo:page-height=\"{}\" fo:margin-top=\"{}\" fo:margin-bottom=\"{}\" fo:margin-left=\"{}\" fo:margin-right=\"{}\"{} style:print-orientation=\"{}\"/>",
        pt(flow.page.width),
        pt(flow.page.height),
        pt(m.margin_top),
        pt(m.margin_bottom),
        pt(flow.page.text_left),
        pt((flow.page.width - flow.page.text_left - flow.page.text_width).max(0.0)),
        if m.format == NumberFormat::Arabic {
            String::new()
        } else {
            format!(" style:num-format=\"{}\"", format_code(m.format))
        },
        if flow.page.width > flow.page.height {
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
    let style = flow.notes.style.and_then(|s| flow.text_styles.get(s));
    let props = text_xml(style.unwrap_or(&superior));
    let endnote = text_xml(&superior);
    let suffix = flow.notes.suffix.as_ref().map_or(String::new(), |s| {
        format!(" style:num-suffix=\"{}\"", escape(s))
    });
    format!(
        "<style:style style:name=\"Footnote_20_Symbol\" style:display-name=\"Footnote Symbol\" style:family=\"text\">{props}</style:style>\n\
         <style:style style:name=\"Endnote_20_Symbol\" style:display-name=\"Endnote Symbol\" style:family=\"text\">{endnote}</style:style>\n\
         <style:style style:name=\"Endnote_20_anchor\" style:display-name=\"Endnote Anchor\" style:family=\"text\"><style:text-properties style:text-position=\"super 58%\"/></style:style>\n\
         <text:notes-configuration text:note-class=\"footnote\" text:citation-style-name=\"Footnote_20_Symbol\" text:citation-body-style-name=\"Footnote_20_anchor\" style:num-format=\"1\"{suffix} text:start-value=\"0\" text:footnotes-position=\"page\" text:start-numbering-at=\"document\"/>\n\
         <text:notes-configuration text:note-class=\"endnote\" text:citation-style-name=\"Endnote_20_Symbol\" text:citation-body-style-name=\"Endnote_20_anchor\" style:num-format=\"1\" text:start-value=\"0\"/>\n"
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

#[cfg(test)]
mod tests {
    use super::*;
    use retex_flow::{Align, Line};

    #[test]
    fn roles_have_the_measured_formatting_and_runs_character_styles() {
        let para = |indent, margin_top| ParaStyle {
            align: Align::Justify,
            line: Some(Line::Exactly(12.0)),
            indent,
            margin_top,
            ..ParaStyle::default()
        };
        let text = |family: &str, italic| TextStyle {
            family: Some(family.to_owned()),
            size: Some(10.0),
            italic,
            ..TextStyle::default()
        };
        let line = |style, line: &[(&str, TextId)]| {
            let text = line.iter().map(|(t, s)| Inline::Text((*t).to_owned(), *s));
            Block::Para(Para {
                style,
                content: text.collect(),
                ..Para::default()
            })
        };
        let flow = Flow {
            text_styles: vec![
                text("LM Roman 10", false),
                text("LM Roman 10", true),
                text("LM Mono 10", false),
            ],
            para_styles: vec![
                para(0.0, 0.0),
                para(15.0, 0.0),
                para(15.2, 0.5),
                para(15.0, 24.0),
            ],
            blocks: vec![
                line(0, &[("First", 0)]),
                line(1, &[("Second", 0), ("emph", 1)]),
                line(2, &[("Third", 0), ("code", 2)]),
                line(3, &[("Spaced", 0)]),
            ],
            ..Flow::default()
        };
        let (content, styles, _) = document(&flow, &Frames::new());
        let style = |name: &str| {
            let from = styles.find(&format!("style:name=\"{name}\"")).expect(name);
            let rest = &styles[from..];
            &rest[..rest.find("\n<style:style").unwrap_or(rest.len())]
        };
        // The first paragraph is Text body, the indented ones First line
        // indent, without automatic styles but for the one spaced apart.
        for p in [
            "<text:p text:style-name=\"Text_20_body\">First</text:p>",
            "<text:p text:style-name=\"First_20_line_20_indent\">Second<text:span text:style-name=\"Emphasis\">emph</text:span></text:p>",
            "<text:p text:style-name=\"First_20_line_20_indent\">Third<text:span text:style-name=\"Source_20_Text\">code</text:span></text:p>",
            "style:parent-style-name=\"First_20_line_20_indent\"><style:paragraph-properties fo:margin-top=\"24pt\"/>",
        ] {
            assert!(content.contains(p), "{p} in {content}");
        }
        // The styles: the body's font in Standard, the line height in Text
        // body, the indent only in First line indent.
        assert!(
            style("Standard").contains("style:font-name=\"LM Roman 10\" fo:font-size=\"10pt\"")
        );
        assert!(style("Text_20_body").contains("fo:line-height=\"12pt\""));
        assert!(
            style("First_20_line_20_indent")
                .contains("<style:paragraph-properties fo:text-indent=\"15pt\"/>")
        );
        assert!(style("Source_20_Text").contains("style:font-name=\"LM Mono 10\""));
    }
}
