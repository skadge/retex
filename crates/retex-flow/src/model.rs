//! The types of the model.

use std::collections::HashMap;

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
    /// The common style it derives from: its role (`Standard`, `Title`,
    /// `Heading_20_1`, `Caption`, ...).
    pub parent: String,
    /// `start`, `center`, `end` or `justify`.
    pub align: String,
    pub margin_top: f64,
    pub margin_left: f64,
    pub margin_right: f64,
    pub indent: f64,
    /// TeX's baselines (at least, where a picture is taller).
    pub line: Option<f64>,
    pub line_at_least: bool,
    pub page_break: bool,
    /// Kept with the next paragraph (a float's parts).
    pub keep: bool,
    pub tabs: Vec<TabStop>,
    /// A drop cap: its lines and characters, and the space after it
    /// in points.
    pub drop: Option<(usize, usize)>,
    pub drop_distance: f64,
    /// Whether the paragraph starts a right-hand page (LaTeX's
    /// `\cleardoublepage`).
    pub right_page: bool,
    /// The box it is in (a tcolorbox's), if one.
    pub frame: Option<Frame>,
}

/// The frame of a box of paragraphs, as each of its paragraphs' style
/// gives it: its rules (thickness in points, colour `#rrggbb`; top,
/// bottom, left, right), the space between them and the text in points
/// (in the same order; the box's first paragraph has the space above,
/// its last the space below), its background, and whether it ends the
/// box (`style:join-border="false"`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub rules: [Option<(f64, String)>; 4],
    pub padding: [f64; 4],
    pub background: Option<String>,
    pub last: bool,
}

impl Frame {
    /// Whether `other` is a paragraph of a box like this one's (its rules
    /// alike).
    pub fn same_box(&self, other: &Frame) -> bool {
        self.rules == other.rules
    }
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
/// in points.
#[derive(Clone, Debug, PartialEq)]
pub struct ListLevel {
    pub label: Label,
    pub before: f64,
    pub width: f64,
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

/// A font file the document uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// The file's name in the package.
    pub file: String,
}

/// Something in a line.
#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String, usize),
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
    /// A footnote: its label and text.
    Note(String, Vec<Block>),
    /// A formula whose structure is known.
    Formula(Box<Formula>),
    Anchor(String),
    Break,
    Tab,
    /// A field and its current value (the HTML and Markdown writers show
    /// the value; see [`plain`]).
    Field(Field, Vec<Inline>),
}

/// A formula: its structure, and what shows it without.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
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
    /// The text of the heading of outline level `level` in effect on the
    /// page (a running head's chapter or section title).
    Chapter { level: usize },
    /// The start of a page of master page `master` (see
    /// [`Flow::masters`]), its number restarting at `number`: in the
    /// paragraph that starts it, with no value. [`Flow::joined_blocks`]
    /// leaves these out.
    PageStart { master: String, number: Option<u32> },
}

/// The header or footer of a master page: its paragraphs, those of the
/// left-hand pages where they differ, and its height with the space
/// between it and the text, in points.
#[derive(Clone, Debug, Default)]
pub struct HeadFoot {
    pub blocks: Vec<Block>,
    pub left: Option<Vec<Block>>,
    pub height: f64,
}

/// A master page of the ODT document: a group of pages with the same
/// head and foot (the main pages of a page number format, the pages that
/// start chapters, the first page).
#[derive(Clone, Debug, Default)]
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

/// `blocks` without [`Field::PageStart`]s.
fn strip_page_starts(blocks: &mut [Block]) {
    fn line(l: &mut Vec<Inline>) {
        l.retain(|i| !matches!(i, Inline::Field(Field::PageStart { .. }, _)));
        for i in l.iter_mut() {
            if let Inline::Link(_, inner) = i {
                line(inner);
            }
        }
    }
    for b in blocks {
        match b {
            Block::Para(Para { content: l, .. }) | Block::Heading(Heading { content: l, .. }) => {
                line(l)
            }
            Block::List(List { items, .. }) => items
                .iter_mut()
                .for_each(|i| strip_page_starts(&mut i.blocks)),
            Block::Table(t) => t
                .rows
                .iter_mut()
                .flat_map(|r| &mut r.cells)
                .for_each(|c| strip_page_starts(&mut c.blocks)),
            Block::Group(Group { blocks: inner, .. }) => strip_page_starts(inner),
        }
    }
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
                Inline::Note(_, blocks) => show_formulas(blocks),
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

/// A paragraph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Para {
    pub style: ParaId,
    pub content: Vec<Inline>,
}

/// A heading.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heading {
    /// Its level in the outline, 1 for the top.
    pub level: usize,
    pub style: ParaId,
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
    /// Its columns' widths in points.
    pub columns: Vec<f64>,
    pub position: Position,
    /// Whether it is kept with the next paragraph (a float's part).
    pub keep: bool,
    /// The rows repeated at the top of each page (a longtable's head),
    /// the first ones of `rows`.
    pub header_rows: usize,
    pub rows: Vec<Row>,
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
    pub blocks: Vec<Block>,
}

impl Default for Cell {
    fn default() -> Cell {
        Cell {
            columns: 1,
            rows: 1,
            rules: [Rule::None; 4],
            background: None,
            padding: (0.0, 0.0),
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
}

/// The flowing document.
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
    /// What follows the footnotes' numbers in the notes, where they are
    /// not raised (babel-french's `1. `).
    pub note_suffix: Option<String>,
    /// Whether the even pages' margins are the odd pages' mirrored
    /// (`style:page-usage="mirrored"`).
    pub mirrored: bool,
    /// The files the document uses: media type and data, by name.
    pub files: HashMap<String, (&'static str, Vec<u8>)>,
    pub warnings: Vec<String>,
}

impl Flow {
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

    /// The blocks, the lines of the title (paragraphs of their own) one
    /// paragraph, without the starts of master pages.
    pub fn joined_blocks(&self) -> Vec<Block> {
        let mut blocks = self.joined_blocks_with_pages();
        strip_page_starts(&mut blocks);
        blocks
    }

    /// The blocks, the lines of the title one paragraph, with the starts
    /// of master pages ([`Field::PageStart`]).
    pub fn joined_blocks_with_pages(&self) -> Vec<Block> {
        let title = |b: &Block| matches!(b, Block::Para(Para { style: s, .. }) if self.para_styles[*s].parent == "Title");
        // The size of a paragraph's first text.
        let size = |b: &Block| match b {
            Block::Para(Para { content: l, .. }) => l.iter().find_map(|i| match i {
                Inline::Text(_, s) => self.text_styles[*s].size,
                _ => None,
            }),
            _ => None,
        };
        let mut out: Vec<Block> = Vec::with_capacity(self.blocks.len());
        for b in &self.blocks {
            // A line of the title (centred, in its size) that is not
            // marked as one.
            let more = |prev: &Block| {
                title(b)
                    || matches!(b, Block::Para(Para { style: s, .. }) if self.para_styles[*s].parent == "Standard"
                        && self.para_styles[*s].align == "center")
                        && size(b).is_some()
                        && size(b) == size(prev)
            };
            if let Some(prev) = out.last_mut()
                && title(prev)
                && more(prev)
                && let (
                    Block::Para(Para { content: l, .. }),
                    Block::Para(Para { content: more, .. }),
                ) = (prev, b)
            {
                l.push(Inline::Break);
                l.extend(more.iter().cloned());
                continue;
            }
            out.push(b.clone());
        }
        out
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
