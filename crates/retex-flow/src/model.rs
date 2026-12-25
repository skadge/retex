//! The types of the model.

use std::collections::{BTreeMap, HashMap};

use crate::math::Math;

/// The style of a run of text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyle {
    /// The font's family (its declaration's name), size in points and
    /// colour (`#rrggbb`).
    pub family: Option<String>,
    pub size: Option<f64>,
    pub color: Option<String>,
    pub bold: bool,
    pub italic: bool,
    /// Whether lowercase letters are small capitals.
    pub small_caps: bool,
    /// Whether the text is underlined (`\underline`).
    pub underline: bool,
    /// Raised by this fraction of the size (lowered if negative).
    pub raise: f64,
    /// `uppercase` or `lowercase` (ODF's `fo:text-transform`: the running
    /// heads' chapter fields where TeX's heads change the case).
    pub case: Option<String>,
    /// The frame of an `\fbox` around the text: its rules' thickness in
    /// points and colour (`#rrggbb`), and the space between them and the
    /// text in points (LibreOffice's `loext:border`, `loext:padding`).
    pub border: Option<(f64, String, f64)>,
}

impl TextStyle {
    /// Whether the text is bold (in a bold font, or a family of one).
    pub fn strong(&self) -> bool {
        self.bold || self.family_has(&["bold", "black", "heavy", "semibold", "demi"])
    }

    /// Whether the text is italic (in an italic font, or a family of
    /// one).
    pub fn emphasis(&self) -> bool {
        self.italic || self.family_has(&["italic", "oblique"])
    }

    fn family_has(&self, words: &[&str]) -> bool {
        self.family.as_deref().is_some_and(|f| {
            let f = f.to_ascii_lowercase();
            words.iter().any(|w| f.contains(w))
        })
    }

    /// Whether the font is a typewriter's.
    pub fn mono(&self) -> bool {
        self.family.as_deref().is_some_and(|f| {
            let f = f.to_ascii_lowercase();
            [
                "mono",
                "typewriter",
                "courier",
                "consol",
                "inconsolata",
                "cmtt",
            ]
            .iter()
            .any(|m| f.contains(m))
        })
    }
}

/// A tab stop: whether it is right-aligned or centred, whether dots (or
/// a rule, `solid`) lead to it, and where it is (points from the
/// paragraph's left margin, as ODF measures them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStop {
    pub kind: TabKind,
    pub leader: bool,
    pub solid: bool,
    pub position: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabKind {
    Left,
    Center,
    Right,
}

/// The style of a paragraph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParaStyle {
    /// `start`, `center`, `end` or `justify`.
    pub align: String,
    pub margin_top: f64,
    pub margin_left: f64,
    pub margin_right: f64,
    pub indent: f64,
    /// TeX's baselines (at least, where a picture is taller).
    pub line: Option<f64>,
    pub line_at_least: bool,
    /// Kept with the next paragraph (a float's parts).
    pub keep: bool,
    pub tabs: Vec<TabStop>,
    /// A drop cap: its lines and characters, and the space after it
    /// in points.
    pub drop: Option<(usize, usize)>,
    pub drop_distance: f64,
}

/// The frame of a box of text (a tcolorbox's), its lengths in points and
/// its colours `#rrggbb`. The sides are in the order top, bottom, left,
/// right.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// The space between the edges of the text around the box and the box,
    /// at the left and at the right.
    pub margin: [f64; 2],
    /// The thickness of the rules (0: none).
    pub rules: [f64; 4],
    /// The space between the rules and the text.
    pub padding: [f64; 4],
    /// The same for the title.
    pub title_padding: [f64; 4],
    pub rule_color: Option<String>,
    pub background: Option<String>,
    pub title_background: Option<String>,
}

/// How a list level labels its items.
#[derive(Clone, Debug, PartialEq)]
pub enum Label {
    /// A number: its format (`1`, `a`, `A`, `i`, `I`), what comes before
    /// and after it, the first one.
    Number {
        format: String,
        prefix: String,
        suffix: String,
        start: u32,
    },
    Bullet(String),
    /// A picture: its file, its width and height in points.
    Image(String, (f64, f64)),
}

/// The style of a list: its levels, the outermost first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListStyle {
    pub levels: Vec<ListLevel>,
}

/// How a level of a list labels its items, and where: the space before
/// the label and the label's width (the item's text starts after both),
/// in points; the label's font, its colour (`#rrggbb`) and its size as a
/// fraction of the text's, where TeX set a label in text.
#[derive(Clone, Debug, PartialEq)]
pub struct ListLevel {
    pub label: Label,
    pub before: f64,
    pub width: f64,
    pub text: Option<LabelText>,
}

/// The text of a list's labels: its font's family, its colour
/// (`#rrggbb`), its size as a fraction of the items' text's.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelText {
    pub family: String,
    pub color: String,
    pub scale: f64,
}

/// A rule beside a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Rule {
    #[default]
    None,
    /// A rule of this thickness in points.
    Single(f64),
    /// LaTeX's double rules (`\hline\hline`): two of `\arrayrulewidth`,
    /// `\doublerulesep` apart.
    Double,
}

/// A font the document uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// The kind of font, for what replaces one without a file.
    pub generic: Generic,
    /// The resource that holds the font, if it is embedded.
    pub resource: Option<String>,
}

/// A kind of font.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Generic {
    #[default]
    Serif,
    SansSerif,
    /// A typewriter font, of a fixed pitch.
    Monospace,
}

/// A file that the document uses: its media type and data.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    pub mime: &'static str,
    pub data: Vec<u8>,
}

/// Something in a line.
#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String, TextId),
    /// A link to a URL or (`#name`) an anchor.
    Link(String, Vec<Inline>),
    /// A picture: its file, its width and height, how far its top is above
    /// the baseline, its text.
    Picture {
        file: String,
        width: f64,
        height: f64,
        above: f64,
        alt: String,
    },
    Note(Note),
    /// A formula whose structure is known.
    Formula(Box<Formula>),
    Anchor(String),
    Break,
    Tab,
    /// A field and its current value (the HTML and Markdown writers show
    /// the value; see [`plain`]).
    Field(Field, Vec<Inline>),
}

/// A footnote, where its mark is in the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    /// Its number in the document, from 0, which tells it from the
    /// others.
    pub number: usize,
    /// Its mark: a number, or a sign (`*`).
    pub label: String,
    pub blocks: Vec<Block>,
}

/// A formula: its structure, and what shows it without.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    /// Its number in the document, from 0, which tells it from the
    /// others.
    pub number: usize,
    pub math: Math,
    /// Whether TeX set it on a line of its own.
    pub block: bool,
    /// The size of its text in points, and its colour (`#rrggbb`) if it is
    /// in one, not black.
    pub size: f64,
    pub color: Option<String>,
    /// The formula as TeX set it: text in its styles, or a picture.
    pub shown: Vec<Inline>,
}

/// What a field computes.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    /// A sequence's next value (a caption's number): its name (`Figure`,
    /// `Table`) and number format (`1`, `I`, `i`).
    Seq { name: String, format: String },
    /// The page's number (in its section's format).
    Page,
    /// A part of the heading of outline level `level` in effect on the
    /// page (a running head's chapter or section title).
    Chapter { level: usize, part: HeadingPart },
}

/// The part of a heading that a running head shows (see
/// [`HeadingLabel`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeadingPart {
    /// Its label (`Chapter 1`).
    Label,
    /// The number of its label (`1`).
    Number,
    /// Its text, without the label.
    Title,
}

/// Where TeX started a page (without a field set: a forced break).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageStart {
    /// Whether the page is a right-hand one (LaTeX's `\cleardoublepage`).
    pub right: bool,
    /// The name of the master page (see [`Flow::masters`]), where it is not
    /// the one that follows.
    pub master: Option<String>,
    /// The page's number, where the numbers restart.
    pub number: Option<u32>,
}

/// The header or footer of a master page: its paragraphs, those of the
/// left-hand pages where they differ, its height with the space between
/// it and the text, and that space (`gap`), in points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeadFoot {
    pub blocks: Vec<Block>,
    pub left: Option<Vec<Block>>,
    pub height: f64,
    pub gap: f64,
}

/// A master page of the ODT document: a group of pages with the same
/// head and foot (the main pages of a page number format, the pages that
/// start chapters, the first page).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Master {
    /// Its style name (`Standard`, `Chapter`, `Roman_20_Pages`), the
    /// master page of the pages after its first, if another.
    pub name: String,
    pub next: Option<String>,
    /// Whether its first page is a right-hand page.
    pub right: bool,
    /// The page numbers' format: `1` or `i`.
    pub format: String,
    /// The page's margins above the header (or the text) and below the
    /// footer (or the text), in points.
    pub margin_top: f64,
    pub margin_bottom: f64,
    pub header: Option<HeadFoot>,
    pub footer: Option<HeadFoot>,
}

/// `blocks` with each formula as TeX set it, for the formats without a
/// notation for its structure.
fn show_formulas(blocks: &mut [Block]) {
    fn line(l: &mut Vec<Inline>) {
        for mut i in std::mem::take(l) {
            match &mut i {
                Inline::Formula(f) => {
                    line(&mut f.shown);
                    l.append(&mut f.shown);
                    continue;
                }
                Inline::Link(_, inner) | Inline::Field(_, inner) => line(inner),
                Inline::Note(n) => show_formulas(&mut n.blocks),
                _ => {}
            }
            l.push(i);
        }
    }
    for b in blocks {
        match b {
            Block::Para(Para { content: l, .. }) | Block::Heading(Heading { content: l, .. }) => {
                line(l)
            }
            Block::List(List { items, .. }) => {
                items.iter_mut().for_each(|i| show_formulas(&mut i.blocks))
            }
            Block::Table(t) => t
                .rows
                .iter_mut()
                .flat_map(|r| &mut r.cells)
                .for_each(|c| show_formulas(&mut c.blocks)),
            Block::Group(Group { blocks: inner, .. }) => show_formulas(inner),
        }
    }
}

/// Puts the labels of the headings of `blocks` in their text, after its
/// anchors.
fn show_labels(blocks: &mut [Block]) {
    for b in blocks {
        match b {
            Block::Heading(h) => {
                if let Some(label) = h.label.take() {
                    let anchor = |i: &Inline| matches!(i, Inline::Anchor(_));
                    let at = h.content.iter().take_while(|i| anchor(i)).count();
                    h.content.splice(at..at, label.content);
                }
            }
            Block::Group(g) => show_labels(&mut g.blocks),
            _ => {}
        }
    }
}

/// The line `l` with each field's value in place of the field.
pub fn plain(l: &[Inline]) -> Vec<Inline> {
    fn add(out: &mut Vec<Inline>, l: &[Inline]) {
        for i in l {
            match i {
                Inline::Field(_, inner) => add(out, inner),
                Inline::Link(href, inner) => out.push(Inline::Link(href.clone(), plain(inner))),
                i => out.push(i.clone()),
            }
        }
    }
    let mut out = Vec::with_capacity(l.len());
    add(&mut out, l);
    out
}

/// The index of a text style in [`Flow::text_styles`].
pub type TextId = usize;

/// The index of a paragraph's style in [`Flow::para_styles`].
pub type ParaId = usize;

/// The index of a list's style in [`Flow::list_styles`].
pub type ListId = usize;

/// A part of the document.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Para(Para),
    Heading(Heading),
    List(List),
    Table(Table),
    Group(Group),
}

/// What a paragraph is. Where it is (in a list, in a cell) says the rest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Role {
    #[default]
    Body,
    /// The parts of `\maketitle`.
    Title,
    Subtitle,
    Author,
    Date,
    /// The heading of the abstract, and its paragraphs.
    AbstractHeading,
    Abstract,
    /// A paragraph with margins on both sides.
    Quotation,
    /// A displayed formula, with its number if it has one.
    Equation,
    /// A caption, and the sequence that numbers it (`Figure`, `Table`), if
    /// one.
    Caption(Option<String>),
    /// A verbatim line.
    Code,
    /// A line of a table of contents or a list of floats, of a level (1 for
    /// the top).
    ContentsEntry(usize),
    /// A paragraph of a footnote.
    Note,
    /// A paragraph of a running head or foot.
    Head,
    Foot,
}

/// A paragraph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Para {
    pub role: Role,
    pub style: ParaId,
    /// The page that starts with it, if one does.
    pub start: Option<PageStart>,
    pub content: Vec<Inline>,
}

/// A heading.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heading {
    /// Its level in the outline, 1 for the top.
    pub level: usize,
    /// Its label, where it is apart from the text.
    pub label: Option<HeadingLabel>,
    pub style: ParaId,
    /// The page that starts with it, if one does.
    pub start: Option<PageStart>,
    pub content: Vec<Inline>,
}

/// The label of a heading (`Chapter 1`): its words, its number, and the
/// label as TeX printed it. The label's content and the heading's are the
/// line that TeX printed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeadingLabel {
    pub words: String,
    pub number: String,
    pub content: Vec<Inline>,
}

/// A list, or a list in an item of another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    pub style: ListId,
    /// The level of the style that labels its items: 1 for a list that is
    /// in no other.
    pub depth: usize,
    pub items: Vec<Item>,
}

/// An item of a list: its paragraphs and the lists in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub blocks: Vec<Block>,
}

/// A table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub purpose: Purpose,
    /// Its columns' widths in points.
    pub columns: Vec<f64>,
    pub position: Position,
    /// The space above and below it in points.
    pub above: f64,
    pub below: f64,
    /// Whether it is kept with the next paragraph (a float's part).
    pub keep: bool,
    /// The rows repeated at the top of each page (a longtable's head),
    /// the first ones of `rows`.
    pub header_rows: usize,
    pub rows: Vec<Row>,
}

/// What a table is for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Purpose {
    #[default]
    Data,
    /// Boxes side by side (minipages, subfigures), which TeX did not set
    /// as a table.
    Layout,
}

/// Where a table is in its column.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Position {
    #[default]
    Centred,
    /// At this distance from the column's left edge, in points.
    Left(f64),
}

/// A row of a table: its cells but those that a cell spanning columns or
/// rows covers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// Its least height in points (TeX's strut), if set.
    pub height: Option<f64>,
    pub cells: Vec<Cell>,
}

/// A cell of a table.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// The columns and the rows it spans.
    pub columns: usize,
    pub rows: usize,
    /// Its rules: top, bottom, left, right.
    pub rules: [Rule; 4],
    /// Its background (`#rrggbb`, colortbl's).
    pub background: Option<String>,
    /// The space between its edges and its content, left and right, in
    /// points.
    pub padding: (f64, f64),
    pub align: VerticalAlign,
    pub blocks: Vec<Block>,
}

/// Where the content of a cell is in its height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum VerticalAlign {
    #[default]
    Top,
    Middle,
}

impl Default for Cell {
    fn default() -> Cell {
        Cell {
            columns: 1,
            rows: 1,
            rules: [Rule::None; 4],
            background: None,
            padding: (0.0, 0.0),
            align: VerticalAlign::Top,
            blocks: Vec::new(),
        }
    }
}

/// Blocks that belong together. A writer without an equivalent for a kind
/// writes the blocks as if the group were absent.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub kind: GroupKind,
    pub blocks: Vec<Block>,
}

/// What the blocks of a [`Group`] are.
#[derive(Clone, Debug, PartialEq)]
pub enum GroupKind {
    /// Text in `count` columns, `gap` points apart.
    Columns { count: usize, gap: f64 },
    /// The parts of a float of a type (`figure`, `table`, a type of the
    /// document's own, `float` if it is not known), its captions included.
    Float(String),
    /// The text of a framed box, its title first (a [`GroupKind::BoxTitle`])
    /// if it has one. The margins of its paragraphs are from the box's
    /// text.
    Box(Frame),
    /// The title of a box, in it.
    BoxTitle,
    /// The abstract with its heading.
    Abstract,
    /// The paragraphs of a quotation.
    Quotation,
    /// Verbatim lines.
    Code,
    /// A table of contents or a list of floats: its heading, if it has
    /// one, and its entries.
    Contents(ContentsKind),
}

/// What a table of contents lists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContentsKind {
    Headings,
    Figures,
    Tables,
    /// The floats of a type of the document's own.
    Other,
}

/// How the notes show their numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteNumbers {
    /// The style of the numbers, if TeX's is known.
    pub style: Option<TextStyle>,
    /// What follows them, where they are not raised (babel-french's
    /// `1. `).
    pub suffix: Option<String>,
}

/// The flowing document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
    pub title: Option<String>,
    /// The document's language (`en-US`).
    pub lang: Option<String>,
    /// The page: its width and height, its text block's left margin and
    /// width, and its top and bottom margins.
    pub page_width: f64,
    pub page_height: f64,
    pub text_left: f64,
    pub text_width: f64,
    pub margin_top: f64,
    pub margin_bottom: f64,
    pub blocks: Vec<Block>,
    /// The master pages, `Standard` (the pages' at the start) first.
    pub masters: Vec<Master>,
    pub text_styles: Vec<TextStyle>,
    pub para_styles: Vec<ParaStyle>,
    pub list_styles: Vec<ListStyle>,
    pub fonts: Vec<Font>,
    pub notes: NoteNumbers,
    /// Whether the even pages' margins are the odd pages' mirrored
    /// (`style:page-usage="mirrored"`).
    pub mirrored: bool,
    /// The files the document uses, by name.
    pub resources: BTreeMap<String, Resource>,
    pub warnings: Vec<String>,
}

impl Flow {
    /// Numbers the text, paragraph and list styles in the order of their
    /// first use (the body, then the master pages' heads and feet, the
    /// left-hand pages' first), and leaves out those not used.
    pub fn number_styles(&mut self) {
        let mut n = Numbers::default();
        n.blocks(&mut self.blocks);
        for m in &mut self.masters {
            for part in [&mut m.header, &mut m.footer].into_iter().flatten() {
                if let Some(left) = &mut part.left {
                    n.blocks(left);
                }
                n.blocks(&mut part.blocks);
            }
        }
        fn pick<T: Clone + Default>(styles: &mut Vec<T>, order: &[usize]) {
            *styles = order
                .iter()
                .map(|&k| styles.get(k).cloned().unwrap_or_default())
                .collect();
        }
        pick(&mut self.text_styles, &n.text.order);
        pick(&mut self.para_styles, &n.para.order);
        pick(&mut self.list_styles, &n.list.order);
    }

    /// The levels of the style of `list` from its own on.
    pub fn levels(&self, list: &List) -> &[ListLevel] {
        self.list_styles
            .get(list.style)
            .and_then(|s| s.levels.get(list.depth.saturating_sub(1)..))
            .unwrap_or(&[])
    }

    /// The document with its formulas as TeX set them.
    pub fn with_shown_formulas(mut self) -> Flow {
        show_formulas(&mut self.blocks);
        self
    }

    /// The document with the labels of its headings in their text, for a
    /// format without an outline numbering.
    pub fn with_shown_labels(mut self) -> Flow {
        show_labels(&mut self.blocks);
        self
    }

    /// The size of most of the text.
    pub fn text_size(&self) -> f64 {
        let mut chars: HashMap<i64, usize> = HashMap::new();
        fn count(blocks: &[Block], f: &Flow, chars: &mut HashMap<i64, usize>) {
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
        fn line(l: &[Inline], f: &Flow, chars: &mut HashMap<i64, usize>) {
            for i in l {
                match i {
                    Inline::Text(t, s) => {
                        if let Some(size) = f.text_styles[*s].size {
                            *chars.entry((size * 100.0).round() as i64).or_default() +=
                                t.chars().count();
                        }
                    }
                    Inline::Link(_, l) | Inline::Field(_, l) => line(l, f, chars),
                    Inline::Formula(m) => line(&m.shown, f, chars),
                    _ => {}
                }
            }
        }
        count(&self.blocks, self, &mut chars);
        chars
            .into_iter()
            .max_by_key(|(size, n)| (*n, *size))
            .map_or(10.0, |(size, _)| size as f64 / 100.0)
    }
}

/// New numbers of styles, in the order of their first use.
#[derive(Default)]
struct Numbers {
    text: Order,
    para: Order,
    list: Order,
}

/// The old numbers in the new order, and the new number of each.
#[derive(Default)]
struct Order {
    order: Vec<usize>,
    new: HashMap<usize, usize>,
}

impl Order {
    fn number(&mut self, k: &mut usize) {
        let next = self.order.len();
        let old = *k;
        *k = *self.new.entry(old).or_insert(next);
        if *k == next {
            self.order.push(old);
        }
    }
}

impl Numbers {
    fn blocks(&mut self, blocks: &mut [Block]) {
        for b in blocks {
            match b {
                Block::Para(p) => {
                    self.para.number(&mut p.style);
                    self.line(&mut p.content);
                }
                Block::Heading(h) => {
                    self.para.number(&mut h.style);
                    if let Some(l) = &mut h.label {
                        self.line(&mut l.content);
                    }
                    self.line(&mut h.content);
                }
                Block::List(l) => {
                    self.list.number(&mut l.style);
                    for i in &mut l.items {
                        self.blocks(&mut i.blocks);
                    }
                }
                Block::Table(t) => {
                    for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                        self.blocks(&mut c.blocks);
                    }
                }
                Block::Group(g) => self.blocks(&mut g.blocks),
            }
        }
    }

    fn line(&mut self, l: &mut [Inline]) {
        for i in l {
            match i {
                Inline::Text(_, s) => self.text.number(s),
                Inline::Link(_, l) | Inline::Field(_, l) => self.line(l),
                Inline::Formula(f) => self.line(&mut f.shown),
                Inline::Note(n) => self.blocks(&mut n.blocks),
                _ => {}
            }
        }
    }
}
