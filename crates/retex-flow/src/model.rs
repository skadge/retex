//! The types of the model.

use std::borrow::Cow;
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
    /// The case the text is shown in, where a running head changes that of
    /// a heading.
    pub case: Option<Case>,
    /// The frame of an `\fbox` around the text.
    pub border: Option<Border>,
    /// Whether the text is written from right to left (Hebrew, Arabic).
    pub rtl: bool,
}

/// A case of letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Case {
    Upper,
    Lower,
}

/// A frame around text in a line: its rules' thickness (0: none), their
/// colour (`#rrggbb`), the space between them and the text, the colour
/// behind the text; lengths in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Border {
    pub width: f64,
    pub color: String,
    pub padding: f64,
    pub background: Option<String>,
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
}

/// Whether the letters of font family `name` all have one width, by its
/// name: a typewriter font.
pub fn fixed_pitch(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let words = ["mono", "typewriter", "courier", "consol", "cmtt"];
    // (`Source Code Pro`, `SourceCodePro`, but not `Junicode`.)
    name.contains("Code") || words.iter().any(|w| lower.contains(w))
}

/// A tab stop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStop {
    pub kind: TabKind,
    pub leader: Leader,
    /// Where it is, in points from the paragraph's left margin.
    pub position: f64,
}

/// What fills the space before a tab stop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Leader {
    #[default]
    None,
    /// Dots (a table of contents').
    Dots,
    /// A rule (`\hrulefill`).
    Line,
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
    pub align: Align,
    pub margin_top: f64,
    pub margin_left: f64,
    pub margin_right: f64,
    pub indent: f64,
    /// The distance of its baselines.
    pub line: Option<Line>,
    /// Kept with the next paragraph (a float's parts).
    pub keep: bool,
    pub tabs: Vec<TabStop>,
    pub drop: Option<Drop>,
    /// Whether its lines run from right to left. They start at the right
    /// then: `margin_left`, `indent` and the places of the tabs are from
    /// there.
    pub rtl: bool,
}

/// How the lines of a paragraph are aligned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Justify,
}

/// The distance of the baselines of a paragraph, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    /// TeX's.
    Exactly(f64),
    /// At least this, where a line has something taller.
    AtLeast(f64),
}

impl Line {
    /// The distance.
    pub fn value(self) -> f64 {
        match self {
            Line::Exactly(v) | Line::AtLeast(v) => v,
        }
    }
}

/// A drop cap: the lines it takes, its characters, and the space after it
/// in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    pub lines: usize,
    pub characters: usize,
    pub distance: f64,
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

/// How a number is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NumberFormat {
    #[default]
    Arabic,
    LowerRoman,
    UpperRoman,
    LowerAlpha,
    UpperAlpha,
}

impl NumberFormat {
    /// `n` in this format: `4`, `iv`, `IV`, `d`, `D` (after `z`, `aa`).
    pub fn text(self, n: u32) -> String {
        match self {
            NumberFormat::Arabic => n.to_string(),
            NumberFormat::LowerRoman => roman(n),
            NumberFormat::UpperRoman => roman(n).to_ascii_uppercase(),
            NumberFormat::LowerAlpha | NumberFormat::UpperAlpha => {
                let first = if self == NumberFormat::LowerAlpha {
                    b'a'
                } else {
                    b'A'
                };
                let mut letters = Vec::new();
                let mut n = n;
                while n > 0 {
                    n -= 1;
                    letters.push(char::from(first + (n % 26) as u8));
                    n /= 26;
                }
                letters.iter().rev().collect()
            }
        }
    }
}

/// `n` as a roman number in lower case; in digits where it has none.
fn roman(mut n: u32) -> String {
    if n == 0 || n > 9999 {
        return n.to_string();
    }
    let mut out = String::new();
    for (value, digits) in [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ] {
        while n >= value {
            out.push_str(digits);
            n -= value;
        }
    }
    out
}

/// How a list level labels its items.
#[derive(Clone, Debug, PartialEq)]
pub enum Label {
    /// A number: its format, what comes before and after it, the first one.
    Number {
        format: NumberFormat,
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
    /// Whether its characters all have one width (a typewriter font).
    pub fixed: bool,
    /// The resource that holds the font, if it is embedded.
    pub resource: Option<String>,
}

/// A kind of font.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Generic {
    #[default]
    Serif,
    SansSerif,
}

/// A file that the document uses: its media type and data.
#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    pub media_type: &'static str,
    pub data: Vec<u8>,
}

/// Something in a line.
#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String, TextId),
    Link(Target, Vec<Inline>),
    Picture(Picture),
    Note(Note),
    /// A formula whose structure is known.
    Formula(Box<Formula>),
    /// A place that links go to.
    Anchor(String),
    /// A page of the PDF starts here, of this printed number.
    Page(String),
    /// The end of a line that the document asked for.
    Break,
    Tab,
    /// A field and its current value (the HTML and Markdown writers show
    /// the value; see [`plain`]).
    Field(Field, Vec<Inline>),
}

/// Where a link goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A place of the document (see [`Inline::Anchor`]).
    Anchor(String),
    /// A URI.
    Uri(String),
}

impl Target {
    /// The target of the link `href`: an anchor after `#`, or a URI.
    pub fn new(href: &str) -> Target {
        match href.strip_prefix('#') {
            Some(name) => Target::Anchor(name.to_owned()),
            None => Target::Uri(href.to_owned()),
        }
    }

    /// The target as a reference: a URI, or `#` and the anchor's name.
    pub fn href(&self) -> Cow<'_, str> {
        match self {
            Target::Anchor(name) => format!("#{name}").into(),
            Target::Uri(uri) => uri.into(),
        }
    }

    /// The name of the anchor it goes to, if it is one.
    pub fn anchor(&self) -> Option<&str> {
        match self {
            Target::Anchor(name) => Some(name),
            Target::Uri(_) => None,
        }
    }
}

/// A picture in a line, its lengths in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// The name of its resource.
    pub resource: String,
    pub width: f64,
    pub height: f64,
    /// How far its top is above the baseline.
    pub above: f64,
    pub kind: PictureKind,
    /// Its alternative text: none if the document gives none, empty if it
    /// is a decoration.
    pub alt: Option<String>,
}

impl Picture {
    /// Its alternative text, empty without one.
    pub fn text(&self) -> &str {
        self.alt.as_deref().unwrap_or_default()
    }
}

/// What a picture shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PictureKind {
    /// An image that the document includes.
    Image,
    /// A drawing (TikZ, PGFPlots, PSTricks).
    Drawing,
    /// A formula, set on a line of its own (`display`) or not.
    Formula { display: bool },
    /// A rule: a decoration.
    Rule,
}

/// A footnote or an end note, where its mark is in the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    /// Its number in the document, from 0, which tells it from the
    /// others.
    pub number: usize,
    /// Its mark: a number, or a sign (`*`).
    pub label: String,
    /// Whether the mark is the number that counting the notes of its kind
    /// gives.
    pub automatic: bool,
    /// Whether it is an end note, not a footnote.
    pub endnote: bool,
    /// Its name, if references go to it (see [`Field::Reference`]).
    pub name: Option<String>,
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
    /// `Table`) and the number's format.
    Sequence { name: String, format: NumberFormat },
    /// The page's number (in its master page's format).
    PageNumber,
    /// A part of the heading of outline level `level` in effect on the
    /// page (a running head's chapter or section title).
    Chapter { level: usize, part: HeadingPart },
    /// Nothing: its value is a part of the text (the number of a heading,
    /// a caption, an equation) that references of this name repeat.
    Number { name: String },
    /// What a cross-reference says of the place `to`: an anchor for its
    /// page, the name of a [`Field::Number`] or of a [`Note`] for its
    /// number. In a link to the place, alone or after words (`section 1`).
    Reference { to: String, what: Referred },
}

/// What a [`Field::Reference`] repeats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Referred {
    /// The number of the page of an anchor.
    Page,
    /// The number of the page of a footnote.
    NotePage,
    /// The number of the list item of an anchor.
    Item,
    /// The text of a [`Field::Number`].
    Number,
    /// The mark of a footnote.
    Note,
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
    /// The page numbers' format.
    pub format: NumberFormat,
    /// The page's margins above the header (or the text) and below the
    /// footer (or the text), in points.
    pub margin_top: f64,
    pub margin_bottom: f64,
    pub header: Option<HeadFoot>,
    pub footer: Option<HeadFoot>,
}

/// Calls `f` for each line of `blocks` in reading order, those of the
/// notes after the lines that hold their marks.
pub fn each_line(blocks: &mut [Block], f: &mut dyn FnMut(&mut Vec<Inline>)) {
    fn notes(line: &mut [Inline], f: &mut dyn FnMut(&mut Vec<Inline>)) {
        for i in line {
            match i {
                Inline::Note(n) => each_line(&mut n.blocks, f),
                Inline::Link(_, l) | Inline::Field(_, l) => notes(l, f),
                Inline::Formula(m) => notes(&mut m.shown, f),
                _ => {}
            }
        }
    }
    for b in blocks {
        match b {
            Block::Para(Para { content, .. }) => {
                f(content);
                notes(content, f);
            }
            Block::Heading(Heading { label, content, .. }) => {
                if let Some(l) = label {
                    f(&mut l.content);
                    notes(&mut l.content, f);
                }
                f(content);
                notes(content, f);
            }
            Block::List(l) => l.items.iter_mut().for_each(|i| each_line(&mut i.blocks, f)),
            Block::Table(t) => t
                .rows
                .iter_mut()
                .flat_map(|r| &mut r.cells)
                .for_each(|c| each_line(&mut c.blocks, f)),
            Block::Group(Group { blocks, .. }) => each_line(blocks, f),
        }
    }
}

/// `blocks` with each formula as TeX set it, for the formats without a
/// notation for its structure.
fn show_formulas(blocks: &mut [Block], keep: &dyn Fn(&Formula) -> bool) {
    fn line(l: &mut Vec<Inline>, keep: &dyn Fn(&Formula) -> bool) {
        for mut i in std::mem::take(l) {
            match &mut i {
                Inline::Formula(f) => {
                    line(&mut f.shown, keep);
                    if !keep(f) {
                        l.append(&mut f.shown);
                        continue;
                    }
                }
                Inline::Link(_, inner) | Inline::Field(_, inner) => line(inner, keep),
                Inline::Note(n) => show_formulas(&mut n.blocks, keep),
                _ => {}
            }
            l.push(i);
        }
    }
    for b in blocks {
        match b {
            Block::Para(Para { content: l, .. }) | Block::Heading(Heading { content: l, .. }) => {
                line(l, keep)
            }
            Block::List(List { items, .. }) => items
                .iter_mut()
                .for_each(|i| show_formulas(&mut i.blocks, keep)),
            Block::Table(t) => t
                .rows
                .iter_mut()
                .flat_map(|r| &mut r.cells)
                .for_each(|c| show_formulas(&mut c.blocks, keep)),
            Block::Group(Group { blocks: inner, .. }) => show_formulas(inner, keep),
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
    /// A paragraph of an end note.
    Endnote,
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
    /// The number TeX printed, where it is not the one after the item's
    /// before (or the level's first).
    pub value: Option<u32>,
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
    Columns {
        count: usize,
        gap: f64,
        /// Whether the columns are of equal height where the group ends
        /// (`multicols`), not filled one after the other (`twocolumn`).
        balanced: bool,
    },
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
    pub style: Option<TextId>,
    /// What follows them, where they are not raised (babel-french's
    /// `1. `).
    pub suffix: Option<String>,
}

/// What is known of the document as a whole.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    pub title: Option<String>,
    pub authors: Vec<String>,
    /// Its date (`2026`, `2026-12`, `2026-12-25`), if it states one.
    pub date: Option<String>,
    /// Its language (`en-US`).
    pub language: Option<String>,
    pub subject: Option<String>,
    pub keywords: Vec<String>,
    /// A DOI, an ISBN.
    pub identifier: Option<String>,
}

/// The page, in points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    /// The left margin and the width of its block of text.
    pub text_left: f64,
    pub text_width: f64,
    /// From its edges to the text.
    pub margin_top: f64,
    pub margin_bottom: f64,
    /// Whether the even pages' margins are the odd pages' mirrored.
    pub mirrored: bool,
}

/// The flowing document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
    pub metadata: Metadata,
    pub page: Page,
    pub blocks: Vec<Block>,
    /// The master pages, `Standard` (the pages' at the start) first.
    pub masters: Vec<Master>,
    pub text_styles: Vec<TextStyle>,
    pub para_styles: Vec<ParaStyle>,
    pub list_styles: Vec<ListStyle>,
    pub fonts: Vec<Font>,
    pub notes: NoteNumbers,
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
        if let Some(s) = &mut self.notes.style {
            n.text.number(s);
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
    pub fn with_shown_formulas(self) -> Flow {
        self.with_formulas(&|_| false)
    }

    /// The document with the formulas that `keep` chooses, the others as
    /// TeX set them.
    pub fn with_formulas(mut self, keep: &dyn Fn(&Formula) -> bool) -> Flow {
        show_formulas(&mut self.blocks, keep);
        self
    }

    /// The document without the marks of its pages, for the formats that do
    /// not list them.
    pub fn without_pages(mut self) -> Flow {
        each_line(&mut self.blocks, &mut |l| {
            l.retain(|i| !matches!(i, Inline::Page(_)));
        });
        self
    }

    /// The document with the labels of its headings in their text, for a
    /// format without an outline numbering.
    pub fn with_shown_labels(mut self) -> Flow {
        show_labels(&mut self.blocks);
        self
    }

    /// Whether text of style `style` is in a font of a fixed pitch.
    pub fn fixed(&self, style: TextId) -> bool {
        let family = |s: &TextStyle| s.family.clone();
        let Some(family) = self.text_styles.get(style).and_then(family) else {
            return false;
        };
        self.fonts.iter().any(|f| f.fixed && f.family == family)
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
