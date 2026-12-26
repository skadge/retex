//! The blocks of a document as the markup of the web formats: what HTML and
//! EPUB have in common. The pages around it and the style sheets are in
//! `html`, `epub` and `webstyle`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use crate::groups::blank_lines;
use crate::headings::{is_part, line_text, unit_level};
use crate::webtext::{first_style, main_style};
use retex_flow::{
    Align, Block, Flow, Formula, Frame, Group, GroupKind, Heading, Inline, Label, Leader, List,
    NumberFormat, PageStart, Para, ParaStyle, Picture, PictureKind, Position, Purpose, Resource,
    Role, Rule, TabKind, Table, Target, TextId, plain,
};

/// The size of most of the text, in CSS pixels.
pub const TEXT_PX: f64 = 18.0;

/// Pictures drawn as images have this many pixels per CSS pixel.
const RASTER_SCALE: f64 = 2.0;

/// With the files beside the pages, SVG pictures larger than this (in
/// bytes) are files of their own; smaller ones (formulas) stay in the
/// page.
const SVG_INLINE_MAX: usize = 16 * 1024;

/// Where the document is split into pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Split {
    /// One page.
    #[default]
    None,
    /// A page per heading of the top level (chapters, or the sections of
    /// a document without chapters).
    Chapter,
    /// A page per heading of the two top levels.
    Section,
}

/// The pages of `blocks`: what comes before the first heading where the
/// document is split, then a page from each such heading.
pub fn split(h: &Markup, blocks: Vec<Block>, how: Split) -> Vec<Vec<Block>> {
    // The top level of the headings but parts (which start pages too).
    fn least(blocks: &[Block]) -> Option<usize> {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Heading(Heading {
                    level, content: l, ..
                }) if !is_part(l) => Some(*level),
                Block::Group(Group { blocks: inner, .. }) => least(inner),
                _ => None,
            })
            .min()
    }
    let below = match how {
        Split::None => return vec![blocks],
        Split::Chapter => 0,
        Split::Section => 1,
    };
    let Some(first) = least(&blocks) else {
        return vec![blocks];
    };
    let at =
        |b: &Block| matches!(b, Block::Heading(Heading { level, .. }) if *level <= first + below);
    // Text in columns is cut at those headings too.
    let columns = |kind: &GroupKind, blocks| {
        Block::Group(Group {
            kind: kind.clone(),
            blocks,
        })
    };
    let mut flat: Vec<Block> = Vec::with_capacity(blocks.len());
    for b in blocks {
        match b {
            Block::Group(Group {
                kind: kind @ GroupKind::Columns { .. },
                blocks: inner,
            }) if inner.iter().any(at) => {
                let mut part: Vec<Block> = Vec::new();
                for b in inner {
                    if at(&b) && !part.is_empty() {
                        flat.push(columns(&kind, std::mem::take(&mut part)));
                    }
                    part.push(b);
                }
                if !part.is_empty() {
                    flat.push(columns(&kind, part));
                }
            }
            b => flat.push(b),
        }
    }
    let starts = |b: &Block| match b {
        Block::Group(Group { blocks: inner, .. }) => inner.first().is_some_and(at),
        b => at(b),
    };
    let is_contents = |b: &Block| {
        matches!(
            b,
            Block::Group(Group {
                kind: GroupKind::Contents(_),
                ..
            })
        )
    };
    // A line of a table of contents: a link to a sectioning unit's
    // anchor first.
    let contents_line = |b: &Block| match b {
        Block::Para(Para { content: l, .. }) => matches!(
            l.iter().find(|i| !matches!(i, Inline::Anchor(_))),
            Some(Inline::Link(to, _)) if to.anchor().and_then(unit_level).is_some()
        ),
        _ => false,
    };
    let mut pages: Vec<Vec<Block>> = vec![Vec::new()];
    let mut flat = flat.into_iter().peekable();
    while let Some(b) = flat.next() {
        // The table of contents' heading stays on the first page, with
        // the title page.
        let contents =
            pages.len() == 1 && (is_contents(&b) || flat.peek().is_some_and(contents_line));
        if starts(&b) && !contents {
            // Anchors alone just before the heading (hyperref's
            // \phantomsection) go with it.
            let mut moved = Vec::new();
            while let Some(last) = pages.last_mut()
                && last.last().is_some_and(|p| h.only_anchors(p))
            {
                moved.insert(0, last.pop().expect("a block"));
            }
            if pages.last().is_some_and(|p| !p.is_empty()) {
                pages.push(Vec::new());
            }
            pages.last_mut().expect("a page").append(&mut moved);
        }
        pages.last_mut().expect("a page").push(b);
    }
    pages
}

/// Clears the page start of the first of `blocks`: the document starts with
/// it.
pub fn no_start(blocks: &mut [Block]) {
    match blocks.first_mut() {
        Some(Block::Para(Para { start, .. }) | Block::Heading(Heading { start, .. })) => {
            *start = None;
        }
        Some(Block::Group(g)) => no_start(&mut g.blocks),
        _ => {}
    }
}

/// `blocks`, the space above the
/// paragraphs at their tops (which TeX drops) that of paragraphs of the
/// same style elsewhere: a paragraph style without space above, used
/// only at the tops of pages or much less than the same style with
/// space above (a table of contents' line at the top of a page),
/// becomes that style.
pub fn page_tops(flow: &Flow, mut blocks: Vec<Block>) -> Vec<Block> {
    /// What has a style: a paragraph's role or a heading's level.
    #[derive(Clone, PartialEq, Eq, Hash)]
    enum Of {
        Para(Role),
        Heading(usize),
    }
    fn walk(blocks: &mut [Block], f: &mut dyn FnMut(Of, &mut usize, bool)) {
        for b in blocks {
            match b {
                Block::Para(p) => f(Of::Para(p.role.clone()), &mut p.style, p.start.is_some()),
                Block::Heading(h) => f(Of::Heading(h.level), &mut h.style, h.start.is_some()),
                Block::List(List { items, .. }) => {
                    items.iter_mut().for_each(|i| walk(&mut i.blocks, f))
                }
                Block::Table(t) => t
                    .rows
                    .iter_mut()
                    .flat_map(|r| &mut r.cells)
                    .for_each(|c| walk(&mut c.blocks, f)),
                Block::Group(Group { blocks: inner, .. }) => walk(inner, f),
            }
        }
    }
    // How often each style is used for what, and how often at the top of
    // a page, in the order of the styles.
    let mut uses: BTreeMap<usize, Vec<(Of, usize, usize)>> = BTreeMap::new();
    walk(&mut blocks, &mut |of, s, starts| {
        let of_style = uses.entry(*s).or_default();
        let k = of_style.iter().position(|u| u.0 == of).unwrap_or_else(|| {
            of_style.push((of, 0, 0));
            of_style.len() - 1
        });
        of_style[k].1 += 1;
        of_style[k].2 += usize::from(starts);
    });
    let same = |a: &ParaStyle, b: &ParaStyle| {
        a.align == b.align
            && a.margin_left == b.margin_left
            && a.margin_right == b.margin_right
            && a.indent == b.indent
            && a.line == b.line
            && a.keep == b.keep
            && a.drop == b.drop
            && a.tabs.len() == b.tabs.len()
            && a.tabs
                .iter()
                .zip(&b.tabs)
                .all(|(x, y)| x.kind == y.kind && x.leader == y.leader && x.position == y.position)
    };
    let mut to: HashMap<(Of, usize), usize> = HashMap::new();
    for (&s, of_style) in &uses {
        let st = &flow.para_styles[s];
        if st.margin_top != 0.0 {
            continue;
        }
        for (of, n, tops) in of_style {
            let other = uses
                .iter()
                .filter(|&(&t, _)| t != s && flow.para_styles[t].margin_top > 0.0)
                .filter(|&(&t, _)| same(st, &flow.para_styles[t]))
                .filter_map(|(&t, us)| {
                    let u = us.iter().find(|u| u.0 == *of && u.1 > u.2)?;
                    Some((t, u.1))
                })
                .max_by_key(|u| u.1);
            // Used only at the tops of pages, or much less than the
            // style with space above.
            if let Some((t, m)) = other
                && (tops == n || m >= 3 * n)
            {
                to.insert((of.clone(), s), t);
            }
        }
    }
    walk(&mut blocks, &mut |of, s, _| {
        if let Some(&t) = to.get(&(of, *s)) {
            *s = t;
        }
    });
    blocks
}

/// The line `l` without the page number of a table of contents' line:
/// a link to a heading, then dots or a tab, and a number.
fn without_page_number(l: &[Inline]) -> Option<Vec<Inline>> {
    let last = l
        .iter()
        .rposition(|i| matches!(i, Inline::Link(Target::Anchor(_), _)))?;
    let mut tail = String::new();
    for i in &l[last + 1..] {
        match i {
            Inline::Text(t, _) => tail.push_str(t),
            Inline::Tab => {}
            _ => return None,
        }
    }
    let number: String = tail
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .collect();
    let page = !number.is_empty()
        && (number.chars().all(|c| c.is_ascii_digit())
            || number.chars().all(|c| "ivxlcdm".contains(c))
            || number.chars().all(|c| "IVXLCDM".contains(c)));
    page.then(|| l[..=last].to_vec())
}

/// The page of each id in `bodies`, for the links between pages.
pub fn owners(bodies: &[String]) -> HashMap<String, usize> {
    let mut owner = HashMap::new();
    for (k, b) in bodies.iter().enumerate() {
        for id in ids(b) {
            owner.entry(id.to_owned()).or_insert(k);
        }
    }
    owner
}

/// The id of anchor `name` in an EPUB publication, without white space.
pub fn id_of(name: &str) -> String {
    let id = |c: char| {
        if c.is_whitespace() || c == '%' {
            '_'
        } else {
            c
        }
    };
    name.chars().map(id).collect()
}

/// Whether `uri` has a scheme (`https:`): it is not a file beside the
/// document.
fn has_scheme(uri: &str) -> bool {
    uri.trim().split_once(':').is_some_and(|(scheme, rest)| {
        !rest.is_empty()
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && !scheme.eq_ignore_ascii_case("file")
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}

/// The ids in `html`.
fn ids(html: &str) -> impl Iterator<Item = &str> {
    html.split(" id=\"")
        .skip(1)
        .filter_map(|r| r.split_once('"').map(|(id, _)| id))
}

/// Page `k`'s links to anchors of the other pages, made links to them.
pub fn link_pages(
    body: &str,
    k: usize,
    owner: &HashMap<String, usize>,
    names: &[String],
) -> String {
    let mut out = String::with_capacity(body.len() + body.len() / 64);
    let mut rest = body;
    while let Some(at) = rest.find(" href=\"#") {
        let (before, after) = rest.split_at(at + 7);
        out.push_str(before);
        let id = after[1..].split('"').next().unwrap_or("");
        if let Some(&p) = owner.get(id)
            && p != k
        {
            out.push_str(&names[p]);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A heading: its level, id and text (in HTML and plain).
pub struct PageHeading {
    pub level: usize,
    pub id: String,
    pub html: String,
    pub text: String,
}

/// The files of the document (fonts, images, pictures, the style
/// sheet): in the page or beside it.
pub struct Assets {
    /// The directory of the files, relative to the pages; `None`: data
    /// URLs.
    pub dir: Option<String>,
    pub files: Vec<(String, Vec<u8>)>,
    /// The URL of each file, by its name in the flow.
    pub urls: HashMap<String, String>,
}

impl Assets {
    /// The URL of file `name` (in the flow) with `data`, a file named
    /// after it.
    pub fn url(&mut self, name: &str, mime: &str, data: &[u8]) -> String {
        if let Some(u) = self.urls.get(name) {
            return u.clone();
        }
        let url = match &self.dir {
            None => format!("data:{mime};base64,{}", base64(data)),
            Some(dir) => {
                let base = name.rsplit('/').next().unwrap_or(name);
                let mut file = format!("{dir}/{base}");
                let mut n = 1;
                while self.files.iter().any(|(f, _)| *f == file) {
                    n += 1;
                    file = format!("{dir}/{n}-{base}");
                }
                self.files.push((file.clone(), data.to_vec()));
                file
            }
        };
        self.urls.insert(name.to_owned(), url.clone());
        url
    }
}

/// A document being converted.
pub struct Markup<'a> {
    pub flow: &'a Flow,
    pub syntax: Syntax,
    pub layout: Layout,
    /// The style of the main text, which has no element; the style of the
    /// element being written, if another.
    pub main: Option<TextId>,
    pub around: Option<TextId>,
    /// The size that lengths are relative to, in points.
    pub em: f64,
    /// Simple layout: whether paragraphs start with an indent (otherwise
    /// they have a space between them).
    pub indented: bool,
    /// Whether the blocks being written are in a list, a cell, a note...
    inner: bool,
    /// The classes of the runs and of the paragraphs written, the latter
    /// by name, style and style of their text; how often each name is used.
    pub text_classes: BTreeMap<TextId, String>,
    pub para_classes: BTreeMap<(usize, Option<TextId>, String), String>,
    names: HashMap<String, usize>,
    /// EPUB: the names of the anchors of the text (a link to another is
    /// text), and the ids written, which are unique.
    pub anchors: HashSet<String>,
    ids: HashSet<String>,
    /// The pages of the printed document: the id and the number of each.
    pub printed: Vec<(String, String)>,
    /// Whether a picture that is no decoration has no alternative text.
    pub alt_missing: bool,
    /// The size of most of the text, in points: the unit of lengths.
    pub base: f64,
    /// The footnotes: label and text.
    pub notes: Vec<(String, String)>,
    pub pictures: usize,
    /// Whether the blocks of a table's cell are being written.
    cell: bool,
    /// The label of the item being written, until a paragraph has it.
    item_label: Option<String>,
    /// Whether the paragraph being written runs from right to left.
    right_to_left: bool,
    /// The styles of the text written.
    pub shown_text: Vec<bool>,
    /// Whether a formula is MathML.
    pub used_math: bool,
    pub assets: Assets,
    /// SVG pictures larger than this are drawn as images.
    pub raster_above: usize,
    /// Whether headings get ids (for the contents beside the pages).
    pub heading_ids: bool,
    /// The headings written so far.
    pub heading_no: usize,
    /// The headings of the page being written.
    pub headings: Vec<PageHeading>,
    /// The characters of the text written, by font family (`""`: all).
    pub chars: HashMap<String, BTreeSet<char>>,
}

/// How much of the document's look the web formats keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The structure, with a short style sheet: the reader's fonts and
    /// sizes, few classes, named after what they are for.
    Simple,
    /// The document's fonts, sizes, spaces and colours.
    Accurate,
}

/// The syntax of the elements, and what the format has of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    /// HTML in a browser.
    Html,
    /// The XML syntax of HTML, in an EPUB publication.
    Epub,
}

/// The rules for the labels of lists: those of items that are text are at the start of the
/// items' first paragraphs, in the lists' margin (of 2em).
pub const LIST_CSS: &str = "ul{list-style-type:disc}\n\
    ol{list-style-type:decimal}\n\
    .lower-alpha{list-style-type:lower-alpha}\n\
    .upper-alpha{list-style-type:upper-alpha}\n\
    .lower-roman{list-style-type:lower-roman}\n\
    .upper-roman{list-style-type:upper-roman}\n\
    .labelled{list-style-type:none}\n\
    li>p.li{text-indent:-2em}\n\
    .lb{display:inline-block;min-width:1.5em;padding-right:0.5em;text-indent:0;text-align:right;white-space:nowrap;font-weight:normal;font-style:normal}\n\
    ul[dir=rtl],ol[dir=rtl]{padding-left:0;padding-right:2em}\n\
    [dir=rtl]>.lb{padding-right:0;padding-left:0.5em;text-align:left}\n";

/// The label of number `n` of a list labelled `label` as text, where not
/// every reader draws it as the label of a list: a number with other marks
/// than a full stop after it (`(a)`, `[1]`), a bullet that is no disc. The
/// reading systems without `::marker` or a string as `list-style-type`
/// would show another.
fn text_label(label: &Label, n: u32) -> Option<String> {
    match label {
        Label::Number { prefix, suffix, .. } if prefix.is_empty() && suffix == "." => None,
        Label::Number {
            format,
            prefix,
            suffix,
            ..
        } => Some(format!("{prefix}{}{suffix}", format.text(n))),
        Label::Bullet(b) if b == "\u{2022}" => None,
        Label::Bullet(b) => Some(b.clone()),
        Label::Image(..) => None,
    }
}

/// The mathematical italic letter for letter `c`, Latin or Greek.
fn italic(c: char) -> Option<char> {
    let n = u32::from(c);
    let at = match c {
        'h' => 0x210e,
        'A'..='Z' => 0x1d434 + n - u32::from('A'),
        'a'..='z' => 0x1d44e + n - u32::from('a'),
        '\u{391}'..='\u{3a9}' => 0x1d6e2 + n - 0x391,
        '\u{3b1}'..='\u{3c9}' => 0x1d6fc + n - 0x3b1,
        _ => return None,
    };
    char::from_u32(at)
}

/// The first number of a list with `label`s.
fn start_of(label: &Label) -> u32 {
    match label {
        Label::Number { start, .. } => *start,
        _ => 1,
    }
}

impl<'a> Markup<'a> {
    /// To write `flow`, its files in directory `dir` (in the page without
    /// one), its SVG pictures of more than `raster_above` bytes as images.
    pub fn new(
        flow: &'a Flow,
        syntax: Syntax,
        layout: Layout,
        dir: Option<String>,
        raster_above: usize,
    ) -> Markup<'a> {
        let base = flow.text_size().max(1.0);
        let mut h = Markup {
            flow,
            syntax,
            layout,
            main: main_style(flow),
            around: None,
            em: base,
            indented: indented(&flow.blocks, &flow.para_styles),
            inner: false,
            text_classes: BTreeMap::new(),
            para_classes: BTreeMap::new(),
            // (Those of the writer.)
            names: [
                "small-caps",
                "box",
                "tab",
                "row",
                "wide",
                "framed",
                "footnote",
            ]
            .map(|n| (n.to_owned(), 1))
            .into(),
            anchors: HashSet::new(),
            ids: HashSet::new(),
            printed: Vec::new(),
            alt_missing: false,
            base,
            notes: Vec::new(),
            pictures: 0,
            cell: false,
            item_label: None,
            right_to_left: false,
            shown_text: vec![false; flow.text_styles.len()],
            used_math: false,
            assets: Assets {
                dir,
                files: Vec::new(),
                urls: HashMap::new(),
            },
            raster_above,
            heading_ids: false,
            heading_no: 0,
            headings: Vec::new(),
            chars: HashMap::new(),
        };
        // (Main text that would need a rule of its own has a class.)
        if h.main
            .is_some_and(|m| !h.text_props(&flow.text_styles[m]).is_empty())
        {
            h.main = None;
        }
        h
    }
}

/// Whether the document's paragraphs start with an indent: most of those
/// after another paragraph.
fn indented(blocks: &[Block], styles: &[ParaStyle]) -> bool {
    fn count(blocks: &[Block], styles: &[ParaStyle], n: &mut (usize, usize)) {
        let body = |b: &Block| match b {
            Block::Para(p) if p.role == Role::Body => Some(&styles[p.style]),
            _ => None,
        };
        for pair in blocks.windows(2) {
            if let (Some(_), Some(s)) = (body(&pair[0]), body(&pair[1]))
                && matches!(s.align, Align::Start | Align::Justify)
            {
                n.0 += usize::from(s.indent > 0.0);
                n.1 += 1;
            }
        }
        for b in blocks {
            if let Block::Group(Group {
                kind: GroupKind::Columns { .. },
                blocks,
            }) = b
            {
                count(blocks, styles, n);
            }
        }
    }
    let mut n = (0, 0);
    count(blocks, styles, &mut n);
    n.0 * 2 >= n.1
}

/// The class attribute for `class`, if it is not empty.
fn class_attr(class: &str) -> String {
    match class.is_empty() {
        true => String::new(),
        false => format!(" class=\"{class}\""),
    }
}

/// `html` with `value` first in attribute `name` of its first element.
fn with_attr(html: &str, name: &str, value: &str) -> String {
    let end = html.find('>').unwrap_or(html.len());
    let key = format!(" {name}=\"");
    match html[..end].find(&key) {
        Some(at) => {
            let (before, after) = html.split_at(at + key.len());
            format!("{before}{value}{after}")
        }
        None => {
            let tag = html[..end].find(' ').unwrap_or(end);
            let (before, after) = html.split_at(tag);
            format!(
                "{before}{key}{}\"{after}",
                value.trim_end_matches([' ', ';'])
            )
        }
    }
}

/// The one paragraph that `html` is: its class and its content.
fn one_paragraph(html: &str) -> Option<(&str, &str)> {
    let rest = html.trim_end().strip_prefix("<p")?.strip_suffix("</p>")?;
    let (attrs, content) = rest.split_once('>')?;
    let class = match attrs {
        "" => "",
        a => a.strip_prefix(" class=\"")?.strip_suffix('"')?,
    };
    (!content.contains("</p>") && !class.contains('"')).then_some((class, content))
}

impl Markup<'_> {
    /// A class named `name`, with a number if there is one already.
    pub fn new_class(&mut self, name: &str) -> String {
        let n = self.names.entry(name.to_owned()).or_default();
        *n += 1;
        match *n {
            1 => name.to_owned(),
            n => format!("{name}-{n}"),
        }
    }

    /// Blocks in a list, a cell, a note or a box.
    fn inner_blocks(&mut self, blocks: &[Block]) -> String {
        let saved = std::mem::replace(&mut self.inner, true);
        let out = self.within(None, |h| h.blocks(blocks, false));
        self.inner = saved;
        out
    }

    /// What ends the tag of an element without content.
    fn void(&self) -> &'static str {
        match self.syntax {
            Syntax::Html => "",
            Syntax::Epub => "/",
        }
    }

    /// The place `name` of the text that links lead to.
    fn anchor(&mut self, name: &str) -> String {
        match self.syntax {
            Syntax::Html => format!("<a id=\"{}\"></a>", esc(name)),
            Syntax::Epub if self.ids.insert(name.to_owned()) => {
                format!("<span id=\"{}\"></span>", esc(&id_of(name)))
            }
            Syntax::Epub => String::new(),
        }
    }

    /// The reference to `to`, if the format can have it: an EPUB
    /// publication has no link to a place or a file that it lacks.
    fn reference(&self, to: &Target) -> Option<String> {
        if self.syntax == Syntax::Html {
            return Some(to.href().into_owned());
        }
        match to {
            Target::Anchor(name) => self
                .anchors
                .contains(name)
                .then(|| format!("#{}", id_of(name))),
            Target::Uri(uri) => has_scheme(uri).then(|| uri.trim().replace(' ', "%20")),
        }
    }

    /// The start of page `number` of the printed document.
    fn printed_page(&mut self, number: &str) -> String {
        if self.syntax == Syntax::Html {
            return String::new();
        }
        let id = format!("retex-page-{}", self.printed.len() + 1);
        let mark = format!(
            "<span epub:type=\"pagebreak\" role=\"doc-pagebreak\" id=\"{id}\" aria-label=\"{}\"></span>",
            esc(number)
        );
        self.printed.push((id, number.to_owned()));
        mark
    }

    /// The footnotes from the `first`, at the end of a page.
    pub fn notes_html(&self, first: usize) -> String {
        let mut notes = String::new();
        if self.notes.len() <= first {
            return notes;
        }
        let (epub, void) = (self.syntax == Syntax::Epub, self.void());
        let _ = write!(notes, "<section class=\"footnotes\">\n<hr{void}>\n");
        let (tag, back_role) = if epub {
            (
                "aside epub:type=\"footnote\" role=\"doc-footnote\"",
                " role=\"doc-backlink\"",
            )
        } else {
            ("div", "")
        };
        let end = tag.split(' ').next().unwrap_or(tag);
        for (k, (label, body)) in self.notes.iter().enumerate().skip(first) {
            let back = format!(
                "<a class=\"back\"{back_role} href=\"#fnref{}\">{}</a> ",
                k + 1,
                esc(label)
            );
            // The label in the note's first paragraph.
            let body = match body
                .find("<p")
                .and_then(|p| body[p..].find('>').map(|e| p + e + 1))
            {
                Some(at) => format!("{}{back}{}", &body[..at], &body[at..]),
                None => format!("<p>{back}</p>{body}"),
            };
            let _ = writeln!(
                notes,
                "<{tag} class=\"footnote\" id=\"fn{}\">{body}</{end}>",
                k + 1
            );
        }
        notes.push_str("</section>\n");
        notes
    }

    /// The text of a line, for a page's title: the raised and lowered
    /// letters of the TeX and LaTeX logos letters of the word.
    fn text_of(&self, l: &[Inline]) -> String {
        let pieces: Vec<(&str, f64)> = l
            .iter()
            .flat_map(|i| match i {
                Inline::Formula(f) => f.shown.as_slice(),
                i => std::slice::from_ref(i),
            })
            .filter_map(|i| match i {
                Inline::Text(t, s) => Some((t.as_str(), self.flow.text_styles[*s].raise)),
                _ => None,
            })
            .collect();
        let mut out = String::new();
        for (k, &(t, raise)) in pieces.iter().enumerate() {
            let prev = k.checked_sub(1).map(|p| pieces[p].0);
            let next = pieces.get(k + 1).map(|p| p.0);
            let logo = |before: char, after: char| {
                prev.is_some_and(|p| p.ends_with(before))
                    && next.is_some_and(|n| n.starts_with(after))
            };
            match t {
                "E" if raise < -0.01 && logo('T', 'X') => out.push('e'),
                "A" if raise > 0.01 && logo('L', 'T') => out.push('a'),
                t => out.push_str(t),
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Whether a block is a paragraph of one picture as wide as most of
    /// the text (with anchors).
    fn picture_alone(&self, b: &Block) -> bool {
        let l = match b {
            Block::Para(p) => &p.content,
            // (After a float: its last part.)
            Block::Group(Group {
                kind: GroupKind::Float(_),
                blocks,
            }) => return blocks.last().is_some_and(|b| self.picture_alone(b)),
            _ => return false,
        };
        let mut pictures = l.iter().filter(|i| !matches!(i, Inline::Anchor(_)));
        matches!(
            (pictures.next(), pictures.next()),
            (Some(Inline::Picture(p)), None) if p.width > 0.5 * self.flow.page.text_width
        )
    }

    /// Whether block `rules` is a paragraph of one picture of rules only
    /// (unfilled paths) around the pictures, and nothing else, of block
    /// `b`: a frame.
    fn frames(&self, rules: &Block, b: &Block) -> bool {
        let (Block::Para(rules), Block::Para(b)) = (rules, b) else {
            return false;
        };
        let mut l = rules
            .content
            .iter()
            .filter(|i| !matches!(i, Inline::Anchor(_)));
        let (Some(Inline::Picture(frame)), None) = (l.next(), l.next()) else {
            return false;
        };
        // (Wider and taller by their space from the pictures.)
        let around = |p: &Picture| {
            let (w, h) = (frame.width - p.width, frame.height - p.height);
            w > -0.5 && h > -0.5 && h < 3.0 * self.base
        };
        frame.kind == PictureKind::Rule
            && b.content.iter().any(|i| matches!(i, Inline::Picture(_)))
            && b.content.iter().all(|i| match i {
                Inline::Picture(p) => around(p),
                Inline::Anchor(_) | Inline::Tab => true,
                Inline::Text(t, _) => t.trim().is_empty(),
                _ => false,
            })
    }

    /// Whether a block is a paragraph of anchors only.
    fn only_anchors(&self, b: &Block) -> bool {
        matches!(b, Block::Para(Para { content: l, .. }) if !l.is_empty()
            && l.iter().all(|i| matches!(i, Inline::Anchor(_))))
    }

    /// A length in points, relative to the text's size.
    pub fn rem(&self, v: f64) -> String {
        let r = v / self.em;
        let s = format!("{r:.3}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "0" || s == "-0" {
            "0".to_owned()
        } else {
            // (Some reading systems set the size of the text on `body`,
            // which `rem` does not follow.)
            let unit = match self.syntax {
                Syntax::Epub => "em",
                _ => "rem",
            };
            format!("{s}{unit}")
        }
    }

    /// The role of a paragraph.
    fn role<'b>(&self, b: &'b Block) -> Option<&'b Role> {
        match b {
            Block::Para(p) => Some(&p.role),
            _ => None,
        }
    }

    /// Blocks; `top`: of the document (its header).
    pub fn blocks(&mut self, blocks: &[Block], top: bool) -> String {
        let mut out = String::new();
        let mut k = 0;
        // The title, authors and date first: the header.
        if top {
            let n = blocks
                .iter()
                .take_while(|b| {
                    matches!(
                        self.role(b),
                        Some(Role::Title | Role::Subtitle | Role::Author | Role::Date)
                    )
                })
                .count();
            if n > 0 {
                out.push_str("<header>\n");
                out.push_str(&self.blocks(&blocks[..n], false));
                out.push_str("</header>\n");
                k = n;
            }
        }
        while k < blocks.len() {
            // Frames (`\fbox`) drawn around pictures: a picture of rules
            // only before a paragraph of pictures, which the conversion
            // cut out of it. The pictures get a border instead.
            if k + 1 < blocks.len() && self.frames(&blocks[k], &blocks[k + 1]) {
                let html = self.block(&blocks[k + 1]);
                out.push_str(&with_attr(&html, "class", "framed "));
                k += 2;
                continue;
            }
            let mut html = self.block(&blocks[k]);
            if self.layout == Layout::Simple
                && let Some(class) =
                    self.place_class(k.checked_sub(1).map(|p| &blocks[p]), &blocks[k])
                && html.starts_with("<p")
            {
                html = with_attr(&html, "class", &format!("{class} "));
            }
            // After a picture alone in its paragraph (a box), the space
            // TeX left below it: the paragraph's baseline is not at the
            // picture's foot, and the space above the next paragraph
            // counts part of the picture again.
            if self.layout == Layout::Accurate
                && k > 0
                && self.picture_alone(&blocks[k - 1])
                && let Block::Para(Para { style: s, .. }) = &blocks[k]
                && self.flow.para_styles[*s].margin_top > 0.8 * self.base
            {
                let top = format!("margin-top:{};", self.rem(0.8 * self.base));
                html = with_attr(&html, "style", &top);
            }
            out.push_str(&html);
            k += 1;
        }
        out
    }

    /// The parts of a float, its captions as such.
    fn float(&mut self, blocks: &[Block]) -> String {
        let mut out = String::from("<figure>\n");
        // (A figure has one caption, first or last in it.)
        let caption = |b: &Block| matches!(b, Block::Para(p) if matches!(p.role, Role::Caption(_)));
        let ends = [blocks.first(), blocks.last()];
        let one = blocks.iter().filter(|b| caption(b)).count() == 1
            && ends.into_iter().flatten().any(caption);
        let tag = match self.syntax {
            Syntax::Epub if !one => "p",
            _ => "figcaption",
        };
        let mut framed = false;
        for (j, b) in blocks.iter().enumerate() {
            // Frames around the pictures of the next paragraph.
            if blocks.get(j + 1).is_some_and(|n| self.frames(b, n)) {
                framed = true;
                continue;
            }
            if std::mem::take(&mut framed) {
                let html = self.block(b);
                out.push_str(&with_attr(&html, "class", "framed "));
                continue;
            }
            if let Block::Para(Para {
                style: s,
                content: l,
                start,
                role: Role::Caption(_),
            }) = b
            {
                let name = if tag == "p" || self.layout == Layout::Accurate {
                    "caption"
                } else {
                    ""
                };
                let (class, text) = self.para_class(name, *s, start.as_ref(), l);
                let (class, dir) = (class_attr(&class), self.dir(*s));
                let content = self.within(text, |h| h.inlines(l));
                let _ = writeln!(out, "<{tag}{class}{dir}>{content}</{tag}>");
            } else {
                out.push_str(&self.block(b));
            }
        }
        out.push_str("</figure>\n");
        out
    }

    /// A table of contents: its heading, and its entries in a `nav`.
    fn contents(&mut self, blocks: &[Block]) -> String {
        let title = usize::from(matches!(blocks.first(), Some(Block::Heading(_))));
        let (title, entries) = blocks.split_at(title);
        let mut out: String = title.iter().map(|b| self.block(b)).collect();
        out.push_str("<nav class=\"toc\">\n");
        entries.iter().for_each(|b| out.push_str(&self.block(b)));
        out.push_str("</nav>\n");
        out
    }

    /// Verbatim lines: preformatted text.
    fn code(&mut self, blocks: &[Block]) -> String {
        let mut lines = Vec::with_capacity(blocks.len());
        // Its style, and its text's.
        let all: Vec<Inline> = blocks
            .iter()
            .filter_map(|b| match b {
                Block::Para(p) => Some(p.content.iter().cloned()),
                _ => None,
            })
            .flatten()
            .collect();
        let first = blocks.iter().find_map(|b| match b {
            Block::Para(p) => Some(p),
            _ => None,
        });
        let (class, text) = match first {
            Some(p) => self.para_class("listing", p.style, p.start.as_ref(), &all),
            None => Default::default(),
        };
        let class = class_attr(&class);
        // The size of most of the text (not that of the lines' numbers).
        let mut sizes: Vec<(f64, usize)> = Vec::new();
        let blank = blank_lines(blocks, &self.flow.para_styles, &self.flow.text_styles);
        for (b, blank) in blocks.iter().zip(blank) {
            let Block::Para(p) = b else { continue };
            for i in &p.content {
                if let Inline::Text(t, s) = i {
                    let size = self.flow.text_styles[*s].size.unwrap_or(self.base);
                    let n = t.chars().filter(|c| !c.is_whitespace()).count();
                    match sizes.iter_mut().find(|s| s.0 == size) {
                        Some(s) => s.1 += n,
                        None => sizes.push((size, n)),
                    }
                }
            }
            lines.extend(std::iter::repeat_n(String::new(), blank.unwrap_or(0)));
            lines.push(self.within(text, |h| h.inlines(&p.content)));
        }
        // The lines' spacing from their text's size.
        let size = sizes.into_iter().max_by_key(|s| s.1);
        let style = size.map_or(String::new(), |(v, _)| {
            match self.syntax {
                _ if self.layout == Layout::Simple => String::new(),
                // (The class has the size.)
                _ if text.is_some() => " style=\"line-height:1.3\"".to_owned(),
                // (Sizes in `em` would be parts of it.)
                Syntax::Epub => format!(" style=\"line-height:{:.2}\"", 1.3 * v / self.base),
                _ => format!(" style=\"font-size:{};line-height:1.3\"", self.rem(v)),
            }
        });
        format!("<pre{class}{style}>{}</pre>\n", lines.join("\n"))
    }

    /// The blocks of a box of frame `f`: its title and its body.
    fn boxed(&mut self, f: &Frame, blocks: &[Block]) -> String {
        let (title, body) = match blocks.split_first() {
            Some((
                Block::Group(Group {
                    kind: GroupKind::BoxTitle,
                    blocks: title,
                }),
                body,
            )) => (title.as_slice(), body),
            _ => (&[][..], blocks),
        };
        if self.layout == Layout::Simple {
            let mut out = String::from("<div class=\"box\">\n");
            if !title.is_empty() {
                let inner = self.inner_blocks(title);
                let _ = write!(out, "<div class=\"box-title\">\n{inner}</div>\n");
            }
            out.push_str(&self.inner_blocks(body));
            out.push_str("</div>\n");
            return out;
        }
        let mut style = String::new();
        let color = f.rule_color.as_deref().unwrap_or("#000000");
        for (side, w) in ["top", "bottom", "left", "right"].iter().zip(f.rules) {
            if w > 0.0 {
                let _ = write!(style, "border-{side}:{} solid {color};", self.rem(w));
            }
        }
        if let Some(b) = &f.background {
            let _ = write!(style, "background:{b};");
        }
        // The space above the box: its first paragraph's.
        let mut first = title.first().or(body.first());
        while let Some(Block::Group(g)) = first {
            first = g.blocks.first();
        }
        if let Some(Block::Para(Para { style: s, .. }) | Block::Heading(Heading { style: s, .. })) =
            first
        {
            let top = self.flow.para_styles[*s].margin_top.min(2.4 * self.base);
            if top > 0.0 {
                let _ = write!(style, "margin-top:{};", self.rem(top));
            }
        }
        for (side, m) in ["left", "right"].iter().zip(f.margin) {
            if m > 0.0 {
                let _ = write!(style, "margin-{side}:{};", self.rem(m));
            }
        }
        let padding = |h: &Self, p: &[f64; 4]| {
            format!(
                "padding:{} {} {} {}",
                h.rem(p[0]),
                h.rem(p[3]),
                h.rem(p[1]),
                h.rem(p[2])
            )
        };
        let mut out = format!("<div class=\"box\" style=\"{style}\">\n");
        if !title.is_empty() {
            let mut style = padding(self, &f.title_padding);
            if let Some(b) = &f.title_background {
                let _ = write!(style, ";background:{b}");
            }
            let inner = self.blocks(title, false);
            let _ = write!(
                out,
                "<div class=\"box-title\" style=\"{style}\">\n{inner}</div>\n"
            );
        }
        let style = padding(self, &f.padding);
        let inner = self.blocks(body, false);
        let _ = write!(
            out,
            "<div class=\"box-body\" style=\"{style}\">\n{inner}</div>\n</div>\n"
        );
        out
    }

    /// The classes of a paragraph of style `s` with content `l`, which
    /// starts page `start`, for what it is (`name`); and the style its
    /// class gives the text.
    fn para_class(
        &mut self,
        name: &str,
        s: usize,
        start: Option<&PageStart>,
        l: &[Inline],
    ) -> (String, Option<TextId>) {
        if self.layout == Layout::Simple {
            let own = matches!(name, "title" | "heading" | "listing");
            let text = if own { first_style(l) } else { None };
            // (Headings and listings are elements of their own.)
            let class = match name {
                "heading" | "listing" | "body" => "",
                name => name,
            };
            return (class.to_owned(), text);
        }
        let text = self.line_style(l);
        let key = (s, text, name.to_owned());
        let mut class = match self.para_classes.get(&key) {
            Some(c) => c.clone(),
            None => {
                let c = self.new_class(name);
                self.para_classes.insert(key, c.clone());
                c
            }
        };
        if start.is_some() {
            class.push_str(" pb");
        }
        (class, text)
    }

    /// Simple layout: the class of paragraph `b` of the main text after
    /// block `prev`, where it is not as most are.
    fn place_class(&self, prev: Option<&Block>, b: &Block) -> Option<&'static str> {
        let Block::Para(Para {
            role: Role::Body,
            style,
            ..
        }) = b
        else {
            return None;
        };
        let style = &self.flow.para_styles[*style];
        match style.align {
            Align::Center => {
                // The space around centred lines is not between them.
                let of = |b: &Block| match b {
                    Block::Para(p) => self.flow.para_styles[p.style].align,
                    _ => Align::Start,
                };
                return Some(match prev.map(of) {
                    Some(Align::Center) if !self.inner => "center next",
                    _ => "center",
                });
            }
            Align::End => return Some("right"),
            _ => {}
        }
        if self.inner || !self.indented {
            return None;
        }
        // (A centred line has a space around it.)
        let after_text = matches!(prev, Some(Block::Para(p)) if p.role == Role::Body
            && self.flow.para_styles[p.style].align != Align::Center);
        if after_text && style.margin_top > 0.8 * self.base {
            return Some("space-above");
        }
        // (A paragraph that hangs has an indent well below zero; that of a
        // first letter that protrudes into the margin is a little.)
        let none = -0.2 * self.base..0.05 * self.base;
        none.contains(&style.indent).then_some(match prev {
            None | Some(Block::Heading(_)) => "first",
            _ if after_text => "first",
            _ => "continued",
        })
    }

    fn block(&mut self, b: &Block) -> String {
        match b {
            Block::Para(Para {
                role,
                style: s,
                content: l,
                start,
                ..
            }) => {
                // A page that starts here is not a part of the line.
                let pages = l.iter().take_while(|i| matches!(i, Inline::Page(_)));
                let (pages, l) = l.split_at(pages.count());
                let pages = self.inlines(pages);
                if l.is_empty() {
                    return pages;
                }
                let st = &self.flow.para_styles[*s];
                let tag = match role {
                    Role::Title => "h1",
                    _ => "p",
                };
                let simple = self.layout == Layout::Simple;
                let toc;
                let name = match role {
                    Role::Title => "title",
                    Role::Subtitle => "subtitle",
                    Role::Author => "author",
                    Role::Date => "date",
                    Role::AbstractHeading => "abstract-title",
                    Role::Abstract if !simple => "abstract-text",
                    // (In the simple layout, a quotation's element has the margins.)
                    Role::Quotation if simple && self.inner => "body",
                    Role::Quotation => "quotation",
                    Role::Equation => "equation",
                    Role::Caption(_) => "caption",
                    Role::ContentsEntry(n) => {
                        toc = format!("toc-{n}");
                        &toc
                    }
                    Role::Note if !simple => "note",
                    _ => "body",
                };
                let dir = self.dir(*s);
                // A line of a table of contents without its page number.
                let stripped = without_page_number(l);
                let l = stripped.as_deref().unwrap_or(l);
                let (mut class, text) = self.para_class(name, *s, start.as_ref(), l);
                let tabbed = l.iter().any(|i| matches!(i, Inline::Tab)) && !st.tabs.is_empty();
                if !simple
                    && self.picture_alone(b)
                    && l.iter()
                        .any(|i| matches!(i, Inline::Picture(p) if p.width > 2.5 * p.height))
                {
                    class.push_str(" wide");
                }
                let mut style = match st.margin_left {
                    // The cell has a padding of its own.
                    m if self.cell && m > 0.0 && !st.rtl && !simple => {
                        format!(" style=\"margin-left:{}\"", self.rem((m - 6.0).max(0.0)))
                    }
                    _ => String::new(),
                };
                let label = self.item_label.take();
                let content = self.within(text, |h| {
                    if tabbed && let Some(row) = h.equation_row(*s, l) {
                        // (The first cell has the margin.)
                        class.push_str(" eq row");
                        if !simple {
                            " style=\"margin-left:0\"".clone_into(&mut style);
                        }
                        row
                    } else if tabbed {
                        let (extra, content) = h.tabbed(*s, l);
                        class.push_str(extra);
                        content
                    } else {
                        h.inlines(l)
                    }
                });
                match label {
                    // (The parts of a line with tabs are boxes in it.)
                    Some(label) if tabbed => format!(
                        "<p class=\"li\"{dir}>{label}</p>\n<{tag}{}{dir}{style}>{pages}{content}</{tag}>\n",
                        class_attr(class.trim_start())
                    ),
                    Some(label) => format!(
                        "<{tag}{}{dir}{style}>{pages}{label}{content}</{tag}>\n",
                        class_attr(format!("{class} li").trim_start())
                    ),
                    None => {
                        let class = class_attr(class.trim_start());
                        format!("<{tag}{class}{dir}{style}>{pages}{content}</{tag}>\n")
                    }
                }
            }
            Block::Heading(Heading {
                level,
                style: s,
                content: l,
                start,
                ..
            }) => {
                let (class, text) = match self.layout {
                    Layout::Simple => self.para_class("heading", *s, None, l),
                    _ => self.para_class(&format!("heading-{level}"), *s, start.as_ref(), l),
                };
                let (class, dir) = (class_attr(&class), self.dir(*s));
                let content = self.within(text, |h| h.inlines(l));
                let mut id = String::new();
                if self.heading_ids {
                    // The heading's anchor, or an id of its own.
                    let anchor = l.iter().find_map(|i| match i {
                        Inline::Anchor(a) => Some(a.clone()),
                        _ => None,
                    });
                    self.heading_no += 1;
                    let name = match anchor {
                        Some(a) => a,
                        None => {
                            let name = format!("h{}", self.heading_no);
                            id = format!(" id=\"{name}\"");
                            name
                        }
                    };
                    // The heading in the contents: its text, without
                    // anchors, links or notes, on one line.
                    let style = l
                        .iter()
                        .find_map(|i| match i {
                            Inline::Text(_, s) => Some(*s),
                            _ => None,
                        })
                        .unwrap_or(0);
                    let bare: Vec<Inline> = plain(l)
                        .into_iter()
                        .flat_map(|i| match i {
                            Inline::Link(_, inner) => inner,
                            Inline::Break => vec![Inline::Text(" ".to_owned(), style)],
                            i => vec![i],
                        })
                        .filter(|i| {
                            matches!(
                                i,
                                Inline::Text(..) | Inline::Picture(_) | Inline::Formula(_)
                            )
                        })
                        .collect();
                    let html = self.within(first_style(&bare), |h| h.inlines(&bare));
                    self.headings.push(PageHeading {
                        level: *level,
                        id: name,
                        html,
                        text: self.text_of(&bare),
                    });
                }
                // The document's title is the first level of a page of HTML;
                // the files of an EPUB publication start with a chapter.
                let level = match self.syntax {
                    Syntax::Html => (*level + 1).min(6),
                    Syntax::Epub => (*level).clamp(1, 6),
                };
                format!("<h{level}{id}{class}{dir}>{content}</h{level}>\n")
            }
            Block::List(l) => self.list(l),
            Block::Table(t) => self.table(t),
            Block::Group(Group { kind, blocks }) => match kind {
                GroupKind::Columns { .. } if self.layout == Layout::Simple => {
                    self.blocks(blocks, false)
                }
                GroupKind::Columns { count, gap, .. } => {
                    let inner = self.blocks(blocks, false);
                    format!(
                        "<div class=\"cols\" style=\"column-count:{count};column-gap:{}\">\n{inner}</div>\n",
                        self.rem(*gap)
                    )
                }
                GroupKind::Float(_) => self.float(blocks),
                GroupKind::Box(frame) => self.boxed(frame, blocks),
                GroupKind::BoxTitle => self.blocks(blocks, false),
                GroupKind::Contents(_) => self.contents(blocks),
                GroupKind::Abstract => {
                    let inner = self.blocks(blocks, false);
                    format!("<section class=\"abstract\">\n{inner}</section>\n")
                }
                GroupKind::Quotation => {
                    let inner = self.inner_blocks(blocks);
                    format!("<blockquote>\n{inner}</blockquote>\n")
                }
                GroupKind::Code => self.code(blocks),
            },
        }
    }

    /// EPUB and the simple layout: a line of formulas and its number at the
    /// right edge (a row of `align`), of paragraph style `s`: three cells,
    /// the first as wide as the line's margin, a part of the page's width.
    fn equation_row(&mut self, s: usize, l: &[Inline]) -> Option<String> {
        let style = &self.flow.para_styles[s];
        if (self.syntax, self.layout) == (Syntax::Html, Layout::Accurate) {
            return None;
        }
        let [stop] = style.tabs.as_slice() else {
            return None;
        };
        let at = l.iter().position(|i| matches!(i, Inline::Tab))?;
        let (row, number) = (&l[..at], &l[at + 1..]);
        let formulas = row.iter().any(|i| matches!(i, Inline::Formula(_)))
            && row.iter().all(|i| match i {
                Inline::Formula(_) | Inline::Anchor(_) => true,
                Inline::Text(t, _) => t.trim().is_empty(),
                _ => false,
            });
        if stop.kind != TabKind::Right || !formulas || number.contains(&Inline::Tab) {
            return None;
        }
        let width = match self.layout {
            Layout::Simple => String::new(),
            _ => format!(
                " style=\"width:{}\"",
                self.percent(style.margin_left.max(0.0))
            ),
        };
        let row = self.inlines(row);
        let number = self.inlines(number);
        Some(format!(
            "<span{width}></span><span>{row}</span><span>{number}</span>"
        ))
    }

    /// A length in points in a text of size `size`.
    pub fn inside(&self, v: f64, size: f64) -> String {
        match self.syntax {
            Syntax::Epub => self.rem(v * self.base / size.max(1.0)),
            _ => self.rem(v),
        }
    }

    /// A margin of `v` points: a wide one as a part of the page's width,
    /// which may be narrow.
    pub fn place(&self, v: f64) -> String {
        match v > 4.0 * self.base {
            true => self.percent(v),
            false => self.rem(v),
        }
    }

    /// A length in points as a part of the width of the text.
    pub fn percent(&self, v: f64) -> String {
        let r = 100.0 * v / self.flow.page.text_width.max(1.0);
        format!("{:.1}%", r.min(100.0))
    }

    /// A paragraph with tabs: a displayed formula and its number, a
    /// table of contents' line; its extra classes and content.
    fn tabbed(&mut self, s: usize, l: &[Inline]) -> (&'static str, String) {
        let mut segments: Vec<&[Inline]> = Vec::new();
        let mut start = 0;
        for (k, i) in l.iter().enumerate() {
            if matches!(i, Inline::Tab) {
                segments.push(&l[start..k]);
                start = k + 1;
            }
        }
        segments.push(&l[start..]);
        let tabs = self.flow.para_styles[s].tabs.clone();
        // A formula centred, its number at the right edge.
        if segments.len() == 3
            && segments[0].is_empty()
            && tabs.first().is_some_and(|t| t.kind == TabKind::Center)
        {
            let c = self.inlines(segments[1]);
            let r = self.inlines(segments[2]);
            return (
                " eq",
                format!("<span></span><span>{c}</span><span>{r}</span>"),
            );
        }
        let mut out = String::new();
        for (k, seg) in segments.iter().enumerate() {
            if k > 0 {
                let stop = tabs.get(k - 1);
                match stop {
                    Some(t) if t.kind == TabKind::Right => {
                        let leader = match t.leader {
                            Leader::Line => " leader line",
                            Leader::Dots => " leader",
                            Leader::None => "",
                        };
                        let _ = write!(out, "<span class=\"fill{leader}\"></span>");
                    }
                    _ => out.push_str("<span class=\"tab\"></span>"),
                }
            }
            let _ = write!(out, "<span>{}</span>", self.inlines(seg));
        }
        (" tabs", out)
    }

    fn inlines(&mut self, l: &[Inline]) -> String {
        let mut out = String::new();
        let mut l = plain(l);
        // A word of typewriter text broken at its hyphen at the end of a
        // line (`hyphen-base`): no space after the hyphen.
        for k in 1..l.len() {
            if let [Inline::Text(a, sa), Inline::Text(b, sb)] = &mut l[k - 1..=k]
                && self.flow.fixed(*sa)
                && self.flow.fixed(*sb)
                && b.starts_with(|c: char| c.is_alphanumeric())
                && let Some(word) = a.strip_suffix("- ")
                && word.ends_with(|c: char| c.is_alphanumeric())
            {
                a.pop();
            }
        }
        // The size of the text around the formulas.
        let size = l.iter().find_map(|i| match i {
            Inline::Text(t, s) if !t.trim().is_empty() => self.flow.text_styles[*s].size,
            _ => None,
        });
        // Text from right to left in a paragraph that does not run so: one
        // sequence for all that follows each other, which keeps its order.
        let rtl = |i: &Inline| match i {
            Inline::Text(t, s) if !t.trim().is_empty() => Some(self.flow.text_styles[*s].rtl),
            Inline::Text(..) | Inline::Anchor(_) | Inline::Page(_) => None,
            Inline::Link(_, l) => l.iter().find_map(|i| match i {
                Inline::Text(_, s) => Some(self.flow.text_styles[*s].rtl),
                _ => None,
            }),
            _ => Some(false),
        };
        let kinds: Vec<Option<bool>> = match self.right_to_left {
            true => vec![Some(false); l.len()],
            false => l.iter().map(rtl).collect(),
        };
        // Up to where the open sequence goes.
        let mut open: Option<usize> = None;
        for (k, i) in l.iter().enumerate() {
            if open.is_none() && kinds[k] == Some(true) {
                let rest = kinds[k..].iter().take_while(|k| **k != Some(false));
                let run = &kinds[k..k + rest.count()];
                open = run.iter().rposition(|r| *r == Some(true)).map(|n| k + n);
                out.push_str("<span dir=\"rtl\">");
            }
            match i {
                Inline::Text(t, s) => {
                    out.push_str(&self.text(t, *s));
                }
                Inline::Link(to, inner) => {
                    // (The sequence is around the link.)
                    let saved = std::mem::replace(&mut self.right_to_left, true);
                    let inner = self.inlines(inner);
                    self.right_to_left = saved;
                    match self.reference(to) {
                        Some(to) => {
                            let _ = write!(out, "<a href=\"{}\">{inner}</a>", esc(&to));
                        }
                        None => out.push_str(&inner),
                    }
                }
                Inline::Picture(p) => out.push_str(&self.picture(p)),
                Inline::Note(n) => {
                    let saved = self.right_to_left;
                    let body = self.inner_blocks(&n.blocks);
                    self.right_to_left = saved;
                    self.notes.push((n.label.clone(), body));
                    let k = self.notes.len();
                    let role = match self.syntax {
                        Syntax::Html => "",
                        Syntax::Epub => " epub:type=\"noteref\" role=\"doc-noteref\"",
                    };
                    let _ = write!(
                        out,
                        "<sup class=\"fnref\"><a{role} href=\"#fn{k}\" id=\"fnref{k}\">{}</a></sup>",
                        esc(&n.label)
                    );
                }
                Inline::Formula(f) => out.push_str(&self.formula(f, size)),
                Inline::Anchor(name) => out.push_str(&self.anchor(name)),
                Inline::Page(number) => out.push_str(&self.printed_page(number)),
                Inline::Break => {
                    let _ = write!(out, "<br{}>", self.void());
                }
                Inline::Tab => out.push_str("<span class=\"tab\"></span>"),
                Inline::Field(_, inner) => out.push_str(&self.inlines(inner)),
            }
            if open == Some(k) {
                out.push_str("</span>");
                open = None;
            }
        }
        out
    }

    /// The direction of paragraph style `s`, as an attribute.
    fn dir(&mut self, s: usize) -> &'static str {
        self.right_to_left = self.flow.para_styles[s].rtl;
        match self.right_to_left {
            true => " dir=\"rtl\"",
            false => "",
        }
    }

    /// A formula as MathML, in the size of the text around it, `around`
    /// (its own where there is none), with the spaces at its ends.
    fn formula(&mut self, f: &Formula, around: Option<f64>) -> String {
        self.used_math = true;
        let text = line_text(&f.shown);
        let mut style = String::new();
        let size = around.unwrap_or(f.size);
        if self.layout == Layout::Accurate && (size - self.em).abs() > 0.05 * self.em {
            let _ = write!(style, "font-size:{};", self.rem(size));
        }
        if self.layout == Layout::Accurate
            && let Some(c) = &f.color
        {
            let _ = write!(style, "color:{c};");
        }
        let mut math = f.math.mathml(f.block);
        // (The browser takes single letters for the mathematical italic
        // ones, which the font of the text may have.)
        let chars = math.chars().flat_map(|c| [Some(c), italic(c)]);
        let all = self.chars.entry(String::new()).or_default();
        all.extend(chars.flatten());
        if !style.is_empty() {
            math.insert_str("<math".len(), &format!(" style=\"{style}\""));
        }
        let space = |yes: bool| if yes { " " } else { "" };
        format!(
            "{}{math}{}",
            space(text.starts_with(' ')),
            space(text.ends_with(' '))
        )
    }

    /// A picture in a line: SVG in the page, an image as a data URL.
    fn picture(&mut self, p: &Picture) -> String {
        let (file, alt) = (p.resource.as_str(), p.text());
        let (w, h, above) = (p.width, p.height, p.above);
        let Some(Resource {
            media_type: mime,
            data,
        }) = self.flow.resources.get(file)
        else {
            return esc(alt);
        };
        let style = match self.layout {
            // (A figure as a part of the width, whatever the reader's size
            // of the text; a small picture in a line with the text.)
            Layout::Simple if w > 0.25 * self.flow.page.text_width => {
                format!("width:{}", self.percent(w))
            }
            _ => format!(
                "width:{};aspect-ratio:{:.4};vertical-align:{}",
                self.rem(w),
                w / h.max(0.01),
                self.rem(above - h)
            ),
        };
        let alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
        if alt.is_empty() && matches!(p.kind, PictureKind::Image | PictureKind::Drawing) {
            self.alt_missing = true;
        }
        let void = self.void();
        let img = |url: &str| {
            format!(
                "<img class=\"pic\" src=\"{}\" alt=\"{}\" style=\"{style}\"{void}>",
                esc(url),
                esc(&alt)
            )
        };
        if *mime != "image/svg+xml" {
            return img(&self.assets.url(file, mime, data));
        }
        // A large picture (a page of a PDF file with its photographs)
        // as an image, at twice its size on the screen.
        if data.len() > self.raster_above {
            let key = format!("{file}#raster");
            let url = match self.assets.urls.get(&key) {
                Some(u) => Some(u.clone()),
                None => {
                    let px = w / self.base * TEXT_PX * RASTER_SCALE;
                    raster(data, px).map(|(ext, mime, bytes)| {
                        let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
                        let url = self.assets.url(&format!("{stem}.{ext}"), mime, &bytes);
                        self.assets.urls.insert(key, url.clone());
                        url
                    })
                }
            };
            if let Some(url) = url {
                return img(&url);
            }
        }
        if self.assets.dir.is_some() && data.len() > SVG_INLINE_MAX {
            return img(&self.assets.url(file, mime, data));
        }
        self.pictures += 1;
        let svg = inline_svg(data, self.pictures, (w, h), self.base);
        let label = if alt.is_empty() {
            String::new()
        } else {
            format!(" aria-label=\"{}\"", esc(&alt))
        };
        format!("<span class=\"pic\" role=\"img\"{label} style=\"{style}\">{svg}</span>")
    }

    fn list(&mut self, list: &List) -> String {
        let label = self
            .flow
            .levels(list)
            .first()
            .map(|l| l.label.clone())
            .unwrap_or(Label::Bullet("\u{2022}".into()));
        let (tag, class, start) = self.list_class(&label);
        let start = match start {
            Some(s) if s != 1 => format!(" start=\"{s}\""),
            _ => String::new(),
        };
        // (The labels are where the items' lines start.)
        let first = list.items.first().and_then(|i| i.blocks.first());
        let dir = match first {
            Some(Block::Para(p)) => self.dir(p.style),
            _ => "",
        };
        let mut out = format!("<{tag}{}{start}{dir}>\n", class_attr(class));
        let mut number = start_of(&label);
        for item in &list.items {
            number = item.value.unwrap_or(number);
            match item.value {
                Some(v) if tag == "ol" || self.syntax == Syntax::Html => {
                    let _ = write!(out, "<li value=\"{v}\">");
                }
                _ => out.push_str("<li>"),
            }
            // (The label of an item that starts with a list, of the outer
            // one, is before it.)
            let mut before = self.item_label.take().unwrap_or_default();
            let shown = match &label {
                // In the middle of the lower case letters.
                Label::Image(file, (w, h)) => Some(self.picture(&Picture {
                    resource: file.clone(),
                    width: *w,
                    height: *h,
                    above: h / 2.0 + 0.22 * self.base,
                    kind: PictureKind::Rule,
                    alt: Some(String::new()),
                })),
                _ => text_label(&label, number).map(|text| {
                    let all = self.chars.entry(String::new()).or_default();
                    all.extend(text.chars());
                    esc(&text)
                }),
            };
            self.item_label = shown.map(|s| format!("<span class=\"lb\">{s}</span>"));
            if !matches!(item.blocks.first(), Some(Block::Para(_))) {
                before.extend(self.item_label.take());
            }
            if !before.is_empty() {
                let _ = writeln!(out, "<p class=\"li\">{before}</p>");
            }
            let labelled = self.item_label.is_some();
            let mut content = self.inner_blocks(&item.blocks);
            // (A paragraph without content does not take the label.)
            if let Some(label) = self.item_label.take() {
                let _ = writeln!(out, "<p class=\"li\">{label}</p>");
            }
            if self.layout == Layout::Simple
                && !labelled
                && let Some(("", text)) = one_paragraph(&content)
            {
                content = text.to_owned();
            }
            out.push_str(content.trim_end());
            out.push_str("</li>\n");
            number = number.saturating_add(1);
        }
        let _ = writeln!(out, "</{tag}>");
        out
    }

    /// The element, class and first number of a list with `label`s. The
    /// labels every reader draws in the same way (`1.`, a disc) are the
    /// list's, the others are text (see [`text_label`]).
    fn list_class(&self, label: &Label) -> (&'static str, &'static str, Option<u32>) {
        match label {
            // (The pictures are in the items, see [`Markup::list`].)
            Label::Image(..) => ("ul", "labelled", None),
            Label::Number { start, .. } if text_label(label, 1).is_some() => {
                ("ol", "labelled", Some(*start))
            }
            Label::Number { format, start, .. } => {
                let class = match format {
                    NumberFormat::LowerAlpha => "lower-alpha",
                    NumberFormat::UpperAlpha => "upper-alpha",
                    NumberFormat::LowerRoman => "lower-roman",
                    NumberFormat::UpperRoman => "upper-roman",
                    NumberFormat::Arabic => "",
                };
                ("ol", class, Some(*start))
            }
            Label::Bullet(_) if text_label(label, 1).is_some() => ("ul", "labelled", None),
            Label::Bullet(_) => ("ul", "", None),
        }
    }

    /// A table, its columns as wide as their cells (in the browser's
    /// fonts).
    fn table(&mut self, table: &Table) -> String {
        let rows = &table.rows;
        let place = match table.position {
            // At the column's right edge.
            Position::Left(m)
                if m > 2.0 * self.base
                    && m + table.columns.iter().sum::<f64>() > self.flow.page.text_width - 2.0 =>
            {
                "margin-left:auto;margin-right:0".to_owned()
            }
            Position::Left(m) => format!("margin-left:{}", self.place(m)),
            Position::Centred => "margin-left:auto;margin-right:auto".to_owned(),
        };
        let role = match self.syntax {
            Syntax::Epub if table.purpose == Purpose::Layout => " role=\"presentation\"",
            _ => "",
        };
        let simple = self.layout == Layout::Simple;
        let place = match simple {
            true => String::new(),
            false => format!(" style=\"{place}\""),
        };
        let mut out = format!("<table{role}{place}>\n");
        let header_rows = table.header_rows.min(rows.len());
        for (k, row) in rows.iter().enumerate() {
            // A longtable's head: repeated on each page when printed.
            if k == 0 && header_rows > 0 {
                out.push_str("<thead>\n");
            }
            if k == header_rows && header_rows > 0 {
                out.push_str("<tbody>\n");
            }
            // A row's height in a table is its least height.
            // The rules that go through all the row.
            let sides = ["top", "bottom", "left", "right"];
            let through = |side: usize| {
                simple && side < 2 && row.cells.iter().all(|c| c.rules[side] != Rule::None)
            };
            let rules = |of: &dyn Fn(usize) -> bool| -> String {
                let sides = sides.iter().enumerate().filter(|(k, _)| of(*k));
                let classes: Vec<String> = sides.map(|(_, s)| format!("rule-{s}")).collect();
                classes.join(" ")
            };
            match row.height {
                _ if simple => {
                    let _ = write!(out, "<tr{}>", class_attr(&rules(&through)));
                }
                Some(h) => {
                    let _ = write!(out, "<tr style=\"height:{}\">", self.rem(h));
                }
                None => out.push_str("<tr>"),
            }
            for c in &row.cells {
                let mut span = if c.columns > 1 {
                    format!(" colspan=\"{}\"", c.columns)
                } else {
                    String::new()
                };
                if c.rows > 1 {
                    let _ = write!(span, " rowspan=\"{}\"", c.rows);
                }
                if simple {
                    let outer = std::mem::replace(&mut self.cell, false);
                    let body = self.inner_blocks(&c.blocks);
                    self.cell = outer;
                    let mut class = rules(&|k| c.rules[k] != Rule::None && !through(k));
                    // (A cell of one paragraph is the paragraph.)
                    let mut body = body.trim_end();
                    if let Some((of, text)) = one_paragraph(body) {
                        class = format!("{class} {of}");
                        body = text;
                    }
                    let class = class_attr(class.trim());
                    let _ = write!(out, "<td{span}{class}>{body}</td>");
                    continue;
                }
                let mut style = String::new();
                for (rule, side) in c.rules.iter().zip(sides) {
                    if *rule != Rule::None {
                        let _ = write!(style, "border-{side}:1px solid;");
                    }
                }
                if c.padding != (0.0, 0.0) {
                    let _ = write!(
                        style,
                        "padding-left:{};padding-right:{};",
                        self.rem(c.padding.0),
                        self.rem(c.padding.1)
                    );
                }
                if let Some(bg) = &c.background {
                    let _ = write!(style, "background-color:{bg};");
                }
                let style = if style.is_empty() {
                    String::new()
                } else {
                    format!(" style=\"{style}\"")
                };
                let outer = std::mem::replace(&mut self.cell, c.padding == (0.0, 0.0));
                let body = self.inner_blocks(&c.blocks);
                self.cell = outer;
                let _ = write!(out, "<td{span}{style}>{}</td>", body.trim_end());
            }
            out.push_str("</tr>\n");
            if k + 1 == header_rows {
                out.push_str("</thead>\n");
            }
        }
        if header_rows > 0 && header_rows < rows.len() {
            out.push_str("</tbody>\n");
        }
        out.push_str("</table>\n");
        out
    }
}

/// An SVG picture to put in the page: its size `w` by `h` points in a text
/// of size `base`, for readers that take no style sheet (with one, it is
/// its box's), its ids its own (prefixed with the picture's number).
fn inline_svg(data: &[u8], k: usize, (w, h): (f64, f64), base: f64) -> String {
    let s = String::from_utf8_lossy(data);
    let Some(start) = s.find("<svg") else {
        return String::new();
    };
    let s = &s[start..];
    let end = s.find('>').unwrap_or(s.len());
    let mut root = s[..end].to_owned();
    for (a, v) in [("width", w), ("height", h)] {
        let key = format!(" {a}=\"");
        if let Some(p) = root.find(&key) {
            let v0 = p + key.len();
            if let Some(len) = root[v0..].find('"') {
                root.replace_range(
                    v0..v0 + len,
                    &format!("{:.1}", (v / base * TEXT_PX).max(0.1)),
                );
            }
        }
    }
    let rest = &s[end..];
    let p = format!("i{k}-");
    let rest = rest
        .replace(" id=\"", &format!(" id=\"{p}"))
        .replace("href=\"#", &format!("href=\"#{p}"))
        .replace("url(#", &format!("url(#{p}"));
    let mut out = root;
    out.push_str(&rest);
    out.trim_end().to_owned()
}

/// An SVG picture drawn as an image `px` pixels wide, on white: its
/// extension, media type and data. PNG, or JPEG where that is less than
/// a third of the PNG's size (photographs).
fn raster(svg: &[u8], px: f64) -> Option<(&'static str, &'static str, Vec<u8>)> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let scale = (px / f64::from(size.width())).clamp(0.01, 16.0) as f32;
    let w = ((size.width() * scale).ceil() as u32).clamp(1, 8192);
    let h = ((size.height() * scale).ceil() as u32).clamp(1, 8192);
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png = pixmap.encode_png().ok()?;
    // Opaque (on white): the premultiplied colours are the colours.
    let rgb: Vec<u8> = pixmap
        .data()
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut jpeg = Vec::new();
    let encoded = jpeg_encoder::Encoder::new(&mut jpeg, 85).encode(
        &rgb,
        w as u16,
        h as u16,
        jpeg_encoder::ColorType::Rgb,
    );
    if encoded.is_ok() && jpeg.len() * 3 < png.len() {
        Some(("jpg", "image/jpeg", jpeg))
    } else {
        Some(("png", "image/png", png))
    }
}

/// Text in HTML.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            // (No characters of XML.)
            '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Text in a CSS string.
pub fn css_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Data in base64.
pub fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Inline {
        Inline::Text(t.to_owned(), 0)
    }

    #[test]
    fn contents_lines_lose_their_page_numbers() {
        let link = Inline::Link(Target::new("#section.2"), vec![text("2 Installing")]);
        let line = [link.clone(), text(" ."), text(" ."), text(" 12")];
        assert_eq!(without_page_number(&line).map(|l| l.len()), Some(1));
        let line = [link.clone(), Inline::Tab, text("xiv")];
        assert_eq!(without_page_number(&line).map(|l| l.len()), Some(1));
        // Text after the link that is not a number stays.
        let line = [link, text(" and more")];
        assert!(without_page_number(&line).is_none());
    }

    #[test]
    fn links_between_pages() {
        let owner: HashMap<String, usize> = [("a".to_owned(), 0), ("b".to_owned(), 1)]
            .into_iter()
            .collect();
        let names = ["d.html".to_owned(), "d-1.html".to_owned()];
        let body = "<a href=\"#a\">x</a><a href=\"#b\">y</a><a href=\"#c\">z</a>";
        assert_eq!(
            link_pages(body, 0, &owner, &names),
            "<a href=\"#a\">x</a><a href=\"d-1.html#b\">y</a><a href=\"#c\">z</a>"
        );
    }
}
