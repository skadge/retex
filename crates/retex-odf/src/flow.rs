//! The flowing document of the text front end, read back from its ODT
//! content and styles, for the HTML and Markdown writers: headings,
//! paragraphs and their roles, lists, tables, sections of columns, and in
//! the lines text in its styles, links, pictures, footnotes and anchors.
//!
//! The ODT document is the structure the text front end found (see
//! `odt.rs`); writing it and reading it back keeps one analysis for the
//! three formats.

use std::collections::HashMap;

use roxmltree::Node;

use crate::odt::Built;

const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
const FO: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
const SVG: &str = "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0";
const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
const DRAW: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const LOEXT: &str = "urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0";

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
#[derive(Clone, Copy, Debug)]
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
#[derive(Clone, Debug, Default)]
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

/// Where a list level puts its labels: the space before the label and
/// the label's width (the item's text starts after both), in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Indent {
    pub before: f64,
    pub label: f64,
}

/// A rule beside a cell: its thickness in points, and whether it is
/// double (LaTeX's `\hline\hline`, two rules of `\arrayrulewidth`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rule {
    pub width: f64,
    pub double: bool,
}

/// A font file the document uses.
#[derive(Clone, Debug)]
pub struct Font {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// The file's name in the package.
    pub file: String,
}

/// Something in a line.
#[derive(Clone, Debug)]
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
    Anchor(String),
    Break,
    Tab,
    /// A field and its current value (the HTML and Markdown writers show
    /// the value; see [`plain`]).
    Field(Field, Vec<Inline>),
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
            Block::Para(_, l) | Block::Heading(_, _, l) => line(l),
            Block::List(_, items, _) => items.iter_mut().for_each(|i| strip_page_starts(i)),
            Block::Table { rows, .. } => rows
                .iter_mut()
                .flatten()
                .for_each(|c| strip_page_starts(&mut c.blocks)),
            Block::Columns(_, _, inner) => strip_page_starts(inner),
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

/// A cell of a table: the columns it spans, its rules (top, bottom,
/// left, right) and its content.
#[derive(Clone, Debug)]
pub struct Cell {
    pub span: usize,
    /// The rows it spans.
    pub rows: usize,
    pub rules: [bool; 4],
    /// The rules' thickness, in the same order (0 where there is none).
    pub rule_widths: [Rule; 4],
    /// Its background (`#rrggbb`, colortbl's), and its padding left and
    /// right in points.
    pub background: Option<String>,
    pub padding: (f64, f64),
    pub blocks: Vec<Block>,
}

/// The style of a table's cells, by name.
#[derive(Clone, Debug, Default)]
struct CellStyle {
    rules: [bool; 4],
    rule_widths: [Rule; 4],
    background: Option<String>,
    padding: (f64, f64),
}

/// A part of the document.
#[derive(Clone, Debug)]
pub enum Block {
    /// A paragraph: its style, its content.
    Para(usize, Vec<Inline>),
    /// A heading: its level (1 for the top), style and content.
    Heading(usize, usize, Vec<Inline>),
    /// A list: the labels of its levels (the first is its own), its
    /// items, and where each level puts its labels.
    List(Vec<Label>, Vec<Vec<Block>>, Vec<Indent>),
    /// A table: its columns' widths, where it is (centred, or its left
    /// margin) and its rows.
    Table {
        widths: Vec<f64>,
        margin: Option<f64>,
        keep: bool,
        /// The rows repeated at the top of each page (a longtable's head),
        /// the first ones of `rows`.
        header_rows: usize,
        /// Each row's least height in points (TeX's strut), if set.
        heights: Vec<Option<f64>>,
        rows: Vec<Vec<Cell>>,
    },
    /// Text in columns: their number, the space between them, the
    /// content.
    Columns(usize, f64, Vec<Block>),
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
        let title =
            |b: &Block| matches!(b, Block::Para(s, _) if self.para_styles[*s].parent == "Title");
        // The size of a paragraph's first text.
        let size = |b: &Block| match b {
            Block::Para(_, l) => l.iter().find_map(|i| match i {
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
                    || matches!(b, Block::Para(s, _) if self.para_styles[*s].parent == "Standard"
                        && self.para_styles[*s].align == "center")
                        && size(b).is_some()
                        && size(b) == size(prev)
            };
            if let Some(prev) = out.last_mut()
                && title(prev)
                && more(prev)
                && let (Block::Para(_, l), Block::Para(_, more)) = (prev, b)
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
                    Block::Para(_, l) | Block::Heading(_, _, l) => line(l, f, chars),
                    Block::List(_, items, _) => items.iter().for_each(|i| count(i, f, chars)),
                    Block::Table { rows, .. } => rows
                        .iter()
                        .flatten()
                        .for_each(|c| count(&c.blocks, f, chars)),
                    Block::Columns(_, _, b) => count(b, f, chars),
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

/// A length (`12pt`, `1.5cm`, ...) in points.
fn length(s: &str) -> Option<f64> {
    let s = s.trim();
    let unit = s.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    let v: f64 = s[..s.len() - unit.len()].parse().ok()?;
    Some(match unit {
        "pt" | "" => v,
        "in" => v * 72.0,
        "cm" => v * 72.0 / 2.54,
        "mm" => v * 72.0 / 25.4,
        "px" => v * 0.75,
        _ => return None,
    })
}

fn attr<'a>(n: Node<'a, '_>, ns: &str, name: &str) -> Option<&'a str> {
    n.attribute((ns, name))
}

fn is(n: Node, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(ns) && n.tag_name().name() == name
}

fn child<'a, 'i>(n: Node<'a, 'i>, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is(*c, ns, name))
}

/// What the styles of the document say, by name.
#[derive(Default)]
struct Styles {
    text: HashMap<String, TextStyle>,
    para: HashMap<String, ParaStyle>,
    lists: HashMap<String, (Vec<Label>, Vec<Indent>)>,
    cells: HashMap<String, CellStyle>,
    /// Rows' least heights.
    rows: HashMap<String, f64>,
    /// Tables: centred, or their left margin; whether kept with the
    /// next paragraph.
    tables: HashMap<String, (Option<f64>, bool)>,
    columns: HashMap<String, f64>,
    sections: HashMap<String, (usize, f64)>,
    /// The parent of each paragraph style.
    parents: HashMap<String, String>,
}

/// The start of the key of a paragraph style's text properties in
/// [`Styles::text`].
const PARA_TEXT: &str = "\u{b6}";

impl Styles {
    fn read(&mut self, root: Node) {
        for n in root.descendants() {
            if is(n, TEXT, "list-style") {
                let Some(name) = attr(n, STYLE, "name") else {
                    continue;
                };
                let mut levels = Vec::new();
                let mut indents = Vec::new();
                for l in n.children().filter(|c| c.is_element()) {
                    let label = match l.tag_name().name() {
                        "list-level-style-number" => Label::Number {
                            format: attr(l, STYLE, "num-format").unwrap_or("1").to_owned(),
                            prefix: attr(l, STYLE, "num-prefix").unwrap_or("").to_owned(),
                            suffix: attr(l, STYLE, "num-suffix").unwrap_or("").to_owned(),
                            start: attr(l, TEXT, "start-value")
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(1),
                        },
                        "list-level-style-bullet" => Label::Bullet(
                            attr(l, TEXT, "bullet-char")
                                .unwrap_or("\u{2022}")
                                .to_owned(),
                        ),
                        "list-level-style-image" => {
                            let size = |k: &str| {
                                child(l, STYLE, "list-level-properties")
                                    .and_then(|p| attr(p, FO, k))
                                    .and_then(length)
                                    .unwrap_or(0.0)
                            };
                            Label::Image(
                                attr(l, XLINK, "href").unwrap_or("").to_owned(),
                                (size("width"), size("height")),
                            )
                        }
                        _ => continue,
                    };
                    levels.push(label);
                    let props = child(l, STYLE, "list-level-properties");
                    let len = |k: &str| {
                        props
                            .and_then(|p| attr(p, TEXT, k))
                            .and_then(length)
                            .unwrap_or(0.0)
                    };
                    indents.push(Indent {
                        before: len("space-before"),
                        label: len("min-label-width"),
                    });
                }
                self.lists.insert(name.to_owned(), (levels, indents));
                continue;
            }
            if !is(n, STYLE, "style") {
                continue;
            }
            let Some(name) = attr(n, STYLE, "name") else {
                continue;
            };
            match attr(n, STYLE, "family").unwrap_or("") {
                "text" => {
                    if let Some(p) = child(n, STYLE, "text-properties") {
                        self.text.insert(name.to_owned(), text_style(p));
                    }
                }
                "paragraph" => {
                    let mut s = ParaStyle {
                        parent: attr(n, STYLE, "parent-style-name")
                            .unwrap_or("Standard")
                            .to_owned(),
                        align: "start".to_owned(),
                        ..ParaStyle::default()
                    };
                    s.right_page = attr(n, STYLE, "master-page-name") == Some("Right_20_Page");
                    // Its text's properties (a header's), for its text
                    // outside spans.
                    if let Some(t) = child(n, STYLE, "text-properties") {
                        self.text
                            .insert(format!("{PARA_TEXT}{name}"), text_style(t));
                    }
                    if let Some(p) = attr(n, STYLE, "parent-style-name") {
                        self.parents.insert(name.to_owned(), p.to_owned());
                    }
                    if let Some(p) = child(n, STYLE, "paragraph-properties") {
                        let len = |k: &str| attr(p, FO, k).and_then(length).unwrap_or(0.0);
                        s.align = attr(p, FO, "text-align").unwrap_or("start").to_owned();
                        s.margin_top = len("margin-top");
                        s.margin_left = len("margin-left");
                        s.margin_right = len("margin-right");
                        s.indent = len("text-indent");
                        if let Some(l) = attr(p, FO, "line-height").and_then(length) {
                            s.line = Some(l);
                        } else if let Some(l) =
                            attr(p, STYLE, "line-height-at-least").and_then(length)
                        {
                            (s.line, s.line_at_least) = (Some(l), true);
                        }
                        s.page_break = attr(p, FO, "break-before") == Some("page");
                        s.keep = attr(p, FO, "keep-with-next") == Some("always");
                        if let Some(t) = child(p, STYLE, "tab-stops") {
                            for t in t.children().filter(|t| is(*t, STYLE, "tab-stop")) {
                                s.tabs.push(TabStop {
                                    kind: match attr(t, STYLE, "type") {
                                        Some("right") => TabKind::Right,
                                        Some("center") => TabKind::Center,
                                        _ => TabKind::Left,
                                    },
                                    leader: attr(t, STYLE, "leader-style")
                                        .is_some_and(|l| l != "none"),
                                    solid: attr(t, STYLE, "leader-style") == Some("solid"),
                                    position: attr(t, STYLE, "position")
                                        .and_then(length)
                                        .unwrap_or(0.0),
                                });
                            }
                        }
                        let rule = |k: &str| {
                            let v = attr(p, FO, k)?;
                            let mut words = v.split_whitespace();
                            let w = words.next().and_then(length)?;
                            let color = words.find(|w| w.starts_with('#'))?;
                            (v != "none").then(|| (w, color.to_owned()))
                        };
                        let rules = [
                            rule("border-top"),
                            rule("border-bottom"),
                            rule("border-left"),
                            rule("border-right"),
                        ];
                        let background = attr(p, FO, "background-color")
                            .filter(|c| c.starts_with('#'))
                            .map(str::to_owned);
                        if rules.iter().any(Option::is_some) || background.is_some() {
                            s.frame = Some(Frame {
                                rules,
                                padding: [
                                    len("padding-top"),
                                    len("padding-bottom"),
                                    len("padding-left"),
                                    len("padding-right"),
                                ],
                                background,
                                last: attr(p, STYLE, "join-border") == Some("false"),
                            });
                        }
                        if let Some(d) = child(p, STYLE, "drop-cap") {
                            let n = |k: &str| {
                                attr(d, STYLE, k).and_then(|v| v.parse().ok()).unwrap_or(1)
                            };
                            s.drop = Some((n("lines"), n("length")));
                            s.drop_distance =
                                attr(d, STYLE, "distance").and_then(length).unwrap_or(0.0);
                        }
                    }
                    self.para.insert(name.to_owned(), s);
                }
                "table-cell" => {
                    if let Some(p) = child(n, STYLE, "table-cell-properties") {
                        let rule = |k: &str| attr(p, FO, k).is_some_and(|v| v != "none");
                        let len = |k: &str| attr(p, FO, k).and_then(length).unwrap_or(0.0);
                        // `0.4pt solid #000000`, `2.8pt double #000000`.
                        let width = |k: &str| {
                            let v = attr(p, FO, k).unwrap_or("none");
                            if v == "none" {
                                return Rule::default();
                            }
                            let mut words = v.split_whitespace();
                            let w = words.next().and_then(length).unwrap_or(0.4);
                            let double = words.next() == Some("double");
                            Rule {
                                // A double rule's lines (each of
                                // \arrayrulewidth).
                                width: if double { 0.4 } else { w },
                                double,
                            }
                        };
                        self.cells.insert(
                            name.to_owned(),
                            CellStyle {
                                rules: [
                                    rule("border-top"),
                                    rule("border-bottom"),
                                    rule("border-left"),
                                    rule("border-right"),
                                ],
                                rule_widths: [
                                    width("border-top"),
                                    width("border-bottom"),
                                    width("border-left"),
                                    width("border-right"),
                                ],
                                background: attr(p, FO, "background-color")
                                    .filter(|c| c.starts_with('#'))
                                    .map(str::to_owned),
                                padding: (len("padding-left"), len("padding-right")),
                            },
                        );
                    }
                }
                "table" => {
                    if let Some(p) = child(n, STYLE, "table-properties") {
                        let margin = (attr(p, TABLE, "align") != Some("center"))
                            .then(|| attr(p, FO, "margin-left").and_then(length).unwrap_or(0.0));
                        let keep = attr(p, FO, "keep-with-next") == Some("always");
                        self.tables.insert(name.to_owned(), (margin, keep));
                    }
                }
                "table-row" => {
                    if let Some(h) = child(n, STYLE, "table-row-properties")
                        .and_then(|p| attr(p, STYLE, "min-row-height"))
                        .and_then(length)
                    {
                        self.rows.insert(name.to_owned(), h);
                    }
                }
                "table-column" => {
                    if let Some(w) = child(n, STYLE, "table-column-properties")
                        .and_then(|p| attr(p, STYLE, "column-width"))
                        .and_then(length)
                    {
                        self.columns.insert(name.to_owned(), w);
                    }
                }
                "section" => {
                    if let Some(c) = n.descendants().find(|c| is(*c, STYLE, "columns")) {
                        let count = attr(c, FO, "column-count")
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(1);
                        let gap = attr(c, FO, "column-gap").and_then(length).unwrap_or(0.0);
                        self.sections.insert(name.to_owned(), (count, gap));
                    }
                }
                _ => {}
            }
        }
    }
}

fn text_style(p: Node) -> TextStyle {
    let size = attr(p, FO, "font-size").and_then(length);
    let raise = attr(p, STYLE, "text-position")
        .and_then(|v| {
            let first = v.split_whitespace().next()?;
            match first {
                "super" => Some(0.33),
                "sub" => Some(-0.33),
                f => f.strip_suffix('%')?.parse::<f64>().ok().map(|v| v / 100.0),
            }
        })
        .unwrap_or(0.0);
    TextStyle {
        family: attr(p, STYLE, "font-name").map(str::to_owned),
        size,
        color: attr(p, FO, "color").map(str::to_owned),
        bold: attr(p, FO, "font-weight") == Some("bold"),
        italic: attr(p, FO, "font-style") == Some("italic"),
        small_caps: attr(p, FO, "font-variant") == Some("small-caps"),
        underline: attr(p, STYLE, "text-underline-style").is_some_and(|u| u != "none"),
        raise,
        case: attr(p, FO, "text-transform")
            .filter(|c| *c == "uppercase" || *c == "lowercase")
            .map(str::to_owned),
        border: attr(p, LOEXT, "border").and_then(|v| {
            let mut words = v.split_whitespace();
            let w = words.next().and_then(length)?;
            let color = words.find(|w| w.starts_with('#'))?;
            let padding = attr(p, LOEXT, "padding").and_then(length).unwrap_or(0.0);
            Some((w, color.to_owned(), padding))
        }),
    }
}

/// Reads the flowing document back from the ODT document `built`.
pub fn read(built: Built) -> Flow {
    let mut flow = Flow {
        title: built.title,
        lang: None,
        page_width: 612.0,
        page_height: 792.0,
        text_left: 72.0,
        text_width: 468.0,
        margin_top: 72.0,
        margin_bottom: 72.0,
        blocks: Vec::new(),
        masters: Vec::new(),
        text_styles: Vec::new(),
        para_styles: Vec::new(),
        fonts: Vec::new(),
        note_suffix: None,
        mirrored: false,
        files: HashMap::new(),
        warnings: built.warnings,
    };
    let mut styles = Styles::default();
    let mut reader = Reader {
        text_index: HashMap::new(),
        para_index: HashMap::new(),
        notes: 0,
    };
    if let Ok(doc) = roxmltree::Document::parse(&built.styles) {
        styles.read(doc.root());
        for n in doc.descendants() {
            if is(n, STYLE, "page-layout-properties") {
                let len = |k: &str| attr(n, FO, k).and_then(length);
                if let Some(w) = len("page-width") {
                    let (l, r) = (
                        len("margin-left").unwrap_or(72.0),
                        len("margin-right").unwrap_or(72.0),
                    );
                    flow.page_width = w;
                    flow.text_left = l;
                    flow.text_width = (w - l - r).max(72.0);
                    flow.page_height = len("page-height").unwrap_or(flow.page_height);
                    flow.margin_top = len("margin-top").unwrap_or(flow.margin_top);
                    flow.margin_bottom = len("margin-bottom").unwrap_or(flow.margin_bottom);
                }
            }
            if is(n, STYLE, "page-layout") && attr(n, STYLE, "page-usage") == Some("mirrored") {
                flow.mirrored = true;
            }
            if is(n, TEXT, "notes-configuration") && attr(n, TEXT, "note-class") == Some("footnote")
            {
                flow.note_suffix = attr(n, STYLE, "num-suffix").map(str::to_owned);
            }
            if is(n, STYLE, "default-style")
                && attr(n, STYLE, "family") == Some("paragraph")
                && let Some(p) = child(n, STYLE, "text-properties")
                && let Some(l) = attr(p, FO, "language")
            {
                flow.lang = Some(match attr(p, FO, "country") {
                    Some(c) => format!("{l}-{c}"),
                    None => l.to_owned(),
                });
            }
        }
    }
    let Ok(doc) = roxmltree::Document::parse(&built.content) else {
        flow.warnings
            .push("the document's structure could not be read".to_owned());
        return flow;
    };
    styles.read(doc.root());
    for n in doc.descendants() {
        if is(n, STYLE, "font-face")
            && let Some(family) = attr(n, STYLE, "name")
            && let Some(uri) = n.descendants().find(|u| is(*u, SVG, "font-face-uri"))
            && let Some(file) = attr(uri, XLINK, "href")
        {
            let lower = file.to_ascii_lowercase();
            let style = lower.rsplit('/').next().unwrap_or("");
            flow.fonts.push(Font {
                family: family.to_owned(),
                bold: ["bold", "black", "heavy", "semibold"]
                    .iter()
                    .any(|w| style.contains(w)),
                italic: style.contains("italic") || style.contains("oblique"),
                file: file.to_owned(),
            });
        }
    }
    if let Some(body) = doc.descendants().find(|n| {
        is(
            *n,
            "urn:oasis:names:tc:opendocument:xmlns:office:1.0",
            "text",
        )
    }) {
        flow.blocks = reader.blocks(body, &styles, &mut flow);
    }
    // The master pages, after the body (their styles' indices after the
    // body's).
    if let Ok(doc) = roxmltree::Document::parse(&built.styles) {
        reader.masters(doc.root(), &styles, &mut flow);
    }
    for (name, mime, data) in built.files {
        flow.files.insert(name, (mime, data));
    }
    flow
}

struct Reader {
    /// The index of each style in the flow's styles, by name.
    text_index: HashMap<String, usize>,
    para_index: HashMap<String, usize>,
    notes: usize,
}

impl Reader {
    /// The master pages of the styles' document `root`, their headers and
    /// footers; the page's top and bottom margins those of the text of
    /// the first master page (`Standard`).
    fn masters(&mut self, root: Node, styles: &Styles, flow: &mut Flow) {
        // The page layouts: margins, the header's and footer's heights
        // (with their spaces), the number format, right-hand pages.
        let mut layouts: HashMap<&str, (f64, f64, f64, f64, String, bool)> = HashMap::new();
        for l in root.descendants().filter(|n| is(*n, STYLE, "page-layout")) {
            let Some(name) = attr(l, STYLE, "name") else {
                continue;
            };
            let Some(p) = child(l, STYLE, "page-layout-properties") else {
                continue;
            };
            let len = |n: Node, k: &str| attr(n, FO, k).and_then(length).unwrap_or(0.0);
            let height = |element: &str| {
                child(l, STYLE, element)
                    .and_then(|e| child(e, STYLE, "header-footer-properties"))
                    .map_or(0.0, |h| {
                        len(h, "min-height") + len(h, "margin-bottom") + len(h, "margin-top")
                    })
            };
            layouts.insert(
                name,
                (
                    len(p, "margin-top"),
                    len(p, "margin-bottom"),
                    height("header-style"),
                    height("footer-style"),
                    attr(p, STYLE, "num-format").unwrap_or("1").to_owned(),
                    attr(l, STYLE, "page-usage") == Some("right"),
                ),
            );
        }
        for m in root.descendants().filter(|n| is(*n, STYLE, "master-page")) {
            let Some(name) = attr(m, STYLE, "name") else {
                continue;
            };
            let layout = attr(m, STYLE, "page-layout-name")
                .and_then(|l| layouts.get(l))
                .cloned()
                .unwrap_or((72.0, 72.0, 0.0, 0.0, "1".to_owned(), false));
            let mut part = |element: &str, height: f64| -> Option<HeadFoot> {
                let main = child(m, STYLE, element)?;
                let left = child(m, STYLE, &format!("{element}-left"))
                    .map(|l| self.head_foot(l, styles, flow));
                Some(HeadFoot {
                    blocks: self.head_foot(main, styles, flow),
                    left,
                    height,
                })
            };
            let header = part("header", layout.2);
            let footer = part("footer", layout.3);
            flow.masters.push(Master {
                name: name.to_owned(),
                next: attr(m, STYLE, "next-style-name").map(str::to_owned),
                right: layout.5,
                format: layout.4,
                margin_top: layout.0,
                margin_bottom: layout.1,
                header,
                footer,
            });
        }
        if let Some(k) = flow.masters.iter().position(|m| m.name == "Standard") {
            let m = flow.masters.remove(k);
            flow.margin_top = m.margin_top + m.header.as_ref().map_or(0.0, |h| h.height);
            flow.margin_bottom = m.margin_bottom + m.footer.as_ref().map_or(0.0, |h| h.height);
            flow.masters.insert(0, m);
        }
    }

    /// The paragraphs of a header or footer: their text outside spans in
    /// their paragraph style's properties (or its parent's, `Header`).
    fn head_foot(&mut self, node: Node, styles: &Styles, flow: &mut Flow) -> Vec<Block> {
        let mut out = Vec::new();
        for p in node.children().filter(|n| is(*n, TEXT, "p")) {
            let name = attr(p, TEXT, "style-name");
            let s = self.para_style(name, styles, flow);
            let text = name.and_then(|n| {
                let own = format!("{PARA_TEXT}{n}");
                if styles.text.contains_key(&own) {
                    return Some(own);
                }
                let parent = format!("{PARA_TEXT}{}", styles.parents.get(n)?);
                styles.text.contains_key(&parent).then_some(parent)
            });
            let l = self.inlines(p, text.as_deref(), styles, flow);
            out.push(Block::Para(s, l));
        }
        out
    }

    fn text_style(&mut self, name: Option<&str>, styles: &Styles, flow: &mut Flow) -> usize {
        let name = name.unwrap_or("");
        if let Some(k) = self.text_index.get(name) {
            return *k;
        }
        flow.text_styles
            .push(styles.text.get(name).cloned().unwrap_or_default());
        let k = flow.text_styles.len() - 1;
        self.text_index.insert(name.to_owned(), k);
        k
    }

    fn para_style(&mut self, name: Option<&str>, styles: &Styles, flow: &mut Flow) -> usize {
        let name = name.unwrap_or("");
        if let Some(k) = self.para_index.get(name) {
            return *k;
        }
        flow.para_styles
            .push(styles.para.get(name).cloned().unwrap_or(ParaStyle {
                parent: if name.is_empty() { "Standard" } else { name }.to_owned(),
                align: "start".to_owned(),
                ..ParaStyle::default()
            }));
        let k = flow.para_styles.len() - 1;
        self.para_index.insert(name.to_owned(), k);
        k
    }

    /// The blocks in `node`.
    fn blocks(&mut self, node: Node, styles: &Styles, flow: &mut Flow) -> Vec<Block> {
        let mut out = Vec::new();
        for n in node.children().filter(|n| n.is_element()) {
            if is(n, TEXT, "p") {
                let s = self.para_style(attr(n, TEXT, "style-name"), styles, flow);
                let l = self.inlines(n, None, styles, flow);
                out.push(Block::Para(s, l));
            } else if is(n, TEXT, "h") {
                let s = self.para_style(attr(n, TEXT, "style-name"), styles, flow);
                let level = attr(n, TEXT, "outline-level")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
                let l = self.inlines(n, None, styles, flow);
                out.push(Block::Heading(level, s, l));
            } else if is(n, TEXT, "list") {
                let (labels, indents) = attr(n, TEXT, "style-name")
                    .and_then(|s| styles.lists.get(s))
                    .cloned()
                    .unwrap_or_default();
                out.push(self.list(n, (&labels, &indents), 0, styles, flow));
            } else if is(n, TABLE, "table") {
                out.push(self.table(n, styles, flow));
            } else if is(n, TEXT, "section") {
                let (count, gap) = attr(n, TEXT, "style-name")
                    .and_then(|s| styles.sections.get(s))
                    .copied()
                    .unwrap_or((1, 0.0));
                let inner = self.blocks(n, styles, flow);
                if count > 1 {
                    out.push(Block::Columns(count, gap, inner));
                } else {
                    out.extend(inner);
                }
            }
        }
        out
    }

    /// A list at depth `depth` of the list style with `labels` and
    /// `indents`.
    fn list(
        &mut self,
        node: Node,
        (labels, indents): (&[Label], &[Indent]),
        depth: usize,
        styles: &Styles,
        flow: &mut Flow,
    ) -> Block {
        let mut items = Vec::new();
        for item in node.children().filter(|n| is(*n, TEXT, "list-item")) {
            let mut blocks = Vec::new();
            for c in item.children().filter(|n| n.is_element()) {
                if is(c, TEXT, "list") {
                    blocks.push(self.list(c, (labels, indents), depth + 1, styles, flow));
                } else {
                    // A paragraph (or anything else), as in the body.
                    let mut one = self.blocks_of(c, styles, flow);
                    blocks.append(&mut one);
                }
            }
            items.push(blocks);
        }
        Block::List(
            labels.get(depth..).unwrap_or(&[]).to_vec(),
            items,
            indents.get(depth..).unwrap_or(&[]).to_vec(),
        )
    }

    /// The blocks of element `c` itself.
    fn blocks_of(&mut self, c: Node, styles: &Styles, flow: &mut Flow) -> Vec<Block> {
        // Its parent's other children are not wanted: a list of one.
        let mut out = Vec::new();
        if is(c, TEXT, "p") {
            let s = self.para_style(attr(c, TEXT, "style-name"), styles, flow);
            let l = self.inlines(c, None, styles, flow);
            out.push(Block::Para(s, l));
        } else if is(c, TEXT, "h") {
            let s = self.para_style(attr(c, TEXT, "style-name"), styles, flow);
            let level = attr(c, TEXT, "outline-level")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1);
            let l = self.inlines(c, None, styles, flow);
            out.push(Block::Heading(level, s, l));
        } else if is(c, TABLE, "table") {
            out.push(self.table(c, styles, flow));
        }
        out
    }

    fn table(&mut self, node: Node, styles: &Styles, flow: &mut Flow) -> Block {
        let widths = node
            .children()
            .filter(|c| is(*c, TABLE, "table-column"))
            .map(|c| {
                attr(c, TABLE, "style-name")
                    .and_then(|s| styles.columns.get(s))
                    .copied()
                    .unwrap_or(0.0)
            })
            .collect();
        let (margin, keep) = attr(node, TABLE, "style-name")
            .and_then(|s| styles.tables.get(s))
            .copied()
            .unwrap_or((None, false));
        let mut rows = Vec::new();
        let mut heights = Vec::new();
        let header_rows = child(node, TABLE, "table-header-rows").map_or(0, |h| {
            h.children().filter(|r| is(*r, TABLE, "table-row")).count()
        });
        // The table's own rows: among its children and in its groups of
        // rows, not those of a table in a cell.
        fn own_rows<'a, 'i>(n: Node<'a, 'i>, out: &mut Vec<Node<'a, 'i>>) {
            for c in n.children().filter(|c| c.is_element()) {
                if is(c, TABLE, "table-row") {
                    out.push(c);
                } else if is(c, TABLE, "table-header-rows")
                    || is(c, TABLE, "table-rows")
                    || is(c, TABLE, "table-row-group")
                {
                    own_rows(c, out);
                }
            }
        }
        let mut own = Vec::new();
        own_rows(node, &mut own);
        for r in own {
            heights.push(
                attr(r, TABLE, "style-name")
                    .and_then(|s| styles.rows.get(s))
                    .copied(),
            );
            let mut cells = Vec::new();
            for c in r.children().filter(|c| is(*c, TABLE, "table-cell")) {
                let span = attr(c, TABLE, "number-columns-spanned")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
                let rows = attr(c, TABLE, "number-rows-spanned")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
                let style = attr(c, TABLE, "style-name")
                    .and_then(|s| styles.cells.get(s))
                    .cloned()
                    .unwrap_or_default();
                let blocks = self.blocks(c, styles, flow);
                cells.push(Cell {
                    span,
                    rows,
                    rules: style.rules,
                    rule_widths: style.rule_widths,
                    background: style.background,
                    padding: style.padding,
                    blocks,
                });
            }
            rows.push(cells);
        }
        Block::Table {
            widths,
            margin,
            keep,
            header_rows,
            heights,
            rows,
        }
    }

    /// The content of `node` (in style `style`, a span's).
    fn inlines(
        &mut self,
        node: Node,
        style: Option<&str>,
        styles: &Styles,
        flow: &mut Flow,
    ) -> Vec<Inline> {
        let mut out = Vec::new();
        for n in node.children() {
            if n.is_text() {
                let t = n.text().unwrap_or("");
                if !t.is_empty() {
                    let s = self.text_style(style, styles, flow);
                    push_text(&mut out, t, s);
                }
                continue;
            }
            if !n.is_element() {
                continue;
            }
            let name = n.tag_name().name();
            match (n.tag_name().namespace(), name) {
                (Some(TEXT), "span") => {
                    let s = attr(n, TEXT, "style-name").or(style);
                    out.extend(self.inlines(n, s, styles, flow));
                }
                (Some(TEXT), "s") => {
                    let count = attr(n, TEXT, "c").and_then(|v| v.parse().ok()).unwrap_or(1);
                    let s = self.text_style(style, styles, flow);
                    push_text(&mut out, &" ".repeat(count), s);
                }
                (Some(TEXT), "tab") => out.push(Inline::Tab),
                (Some(TEXT), "line-break") => out.push(Inline::Break),
                (Some(TEXT), "a") => {
                    let href = attr(n, XLINK, "href").unwrap_or("").to_owned();
                    let inner = self.inlines(n, style, styles, flow);
                    out.push(Inline::Link(href, inner));
                }
                (Some(TEXT), "bookmark" | "bookmark-start") => {
                    let Some(k) = attr(n, TEXT, "name") else {
                        continue;
                    };
                    // `retex-page:N:Master:12`: a master page's start.
                    if let Some(rest) = k.strip_prefix(crate::odt::PAGE_START) {
                        let mut parts = rest.splitn(3, ':').skip(1);
                        let master = parts.next().unwrap_or("Standard").to_owned();
                        let number = parts.next().and_then(|v| v.parse().ok());
                        out.push(Inline::Field(
                            Field::PageStart { master, number },
                            Vec::new(),
                        ));
                        continue;
                    }
                    out.push(Inline::Anchor(k.to_owned()));
                }
                (Some(TEXT), "page-number") => {
                    let inner = self.inlines(n, style, styles, flow);
                    out.push(Inline::Field(Field::Page, inner));
                }
                (Some(TEXT), "chapter") => {
                    let level = attr(n, TEXT, "outline-level")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1);
                    let inner = self.inlines(n, style, styles, flow);
                    out.push(Inline::Field(Field::Chapter { level }, inner));
                }
                (Some(TEXT), "note") => {
                    self.notes += 1;
                    let label = child(n, TEXT, "note-citation")
                        .map(|c| {
                            attr(c, TEXT, "label")
                                .map(str::to_owned)
                                .unwrap_or_else(|| c.text().unwrap_or("").to_owned())
                        })
                        .unwrap_or_else(|| self.notes.to_string());
                    let body = child(n, TEXT, "note-body")
                        .map(|b| self.blocks(b, styles, flow))
                        .unwrap_or_default();
                    out.push(Inline::Note(label, body));
                }
                (Some(TEXT), "sequence") => {
                    let inner = self.inlines(n, style, styles, flow);
                    match attr(n, TEXT, "name") {
                        Some(name) => out.push(Inline::Field(
                            Field::Seq {
                                name: name.to_owned(),
                                format: attr(n, STYLE, "num-format").unwrap_or("1").to_owned(),
                            },
                            inner,
                        )),
                        None => out.extend(inner),
                    }
                }
                (Some(DRAW), "frame") => {
                    let len = |k: &str| attr(n, SVG, k).and_then(length).unwrap_or(0.0);
                    let Some(file) = child(n, DRAW, "image").and_then(|i| attr(i, XLINK, "href"))
                    else {
                        continue;
                    };
                    let alt = child(n, SVG, "title")
                        .and_then(|t| t.text())
                        .unwrap_or("")
                        .to_owned();
                    out.push(Inline::Picture {
                        file: file.to_owned(),
                        width: len("width"),
                        height: len("height"),
                        above: -len("y"),
                        alt,
                    });
                }
                _ => out.extend(self.inlines(n, style, styles, flow)),
            }
        }
        out
    }
}

/// Adds text `t` of style `s`, to the previous text if of the same style.
fn push_text(out: &mut Vec<Inline>, t: &str, s: usize) {
    if let Some(Inline::Text(prev, ps)) = out.last_mut()
        && *ps == s
    {
        prev.push_str(t);
        return;
    }
    out.push(Inline::Text(t.to_owned(), s));
}
