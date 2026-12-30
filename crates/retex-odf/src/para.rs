//! Paragraphs as the support code marks them: their lines, list labels
//! and spans, shared by the presentation and the text front ends.

use std::collections::HashMap;
use std::fmt::Write as _;

pub use retex_flow::Rule;
use retex_flow::{Label, LabelText, NumberFormat};

use crate::collect::{CAPTURED, Item, Node, Picture, Run};
use crate::styles::{
    Fonts, StyleSet, escape, format_code, hex, number_format, pt, text_content, thousandth,
};

/// What a page's tree holds, in order.
pub enum Block<'a> {
    /// A paragraph: its runs, with the pictures (`Hole`) in its lines.
    Para {
        node: &'a Node,
        parts: Vec<Part<'a>>,
        class: Option<&'static str>,
    },
    /// Text outside paragraphs.
    Loose {
        runs: Vec<&'a Run>,
        class: Option<&'static str>,
    },
    /// A sequence drawn as a picture.
    Region(&'a Node),
    /// An image.
    Image(&'a Picture),
    /// What TeX put between the lines of a paragraph from elsewhere (a
    /// footnote's text, a float, between the columns or pages it is split
    /// across).
    Nested(&'a Node),
}

pub enum Part<'a> {
    Run(&'a Run),
    /// A picture in a line.
    Hole(Hole<'a>),
    /// A list item's label.
    Label(&'a Node),
    /// The place of a note whose text prints no mark.
    Mark(&'a Node),
}

/// A picture in a line of a paragraph.
#[derive(Clone, Copy)]
pub enum Hole<'a> {
    Image(&'a Picture),
    /// A formula that is not all text.
    Math(&'a Node),
    /// Another sequence drawn as a picture.
    Region(&'a Node),
}

impl Hole<'_> {
    /// The sequence of a picture other than a formula.
    pub fn region(&self) -> Option<usize> {
        match self {
            Hole::Region(n) => Some(n.id),
            _ => None,
        }
    }
}

/// The roles of what TeX puts between the lines of a paragraph from
/// elsewhere (and, for the text front end, tables and boxes of text).
pub const NESTED: &[&str] = &["fn", "float"];
pub const TEXT_NESTED: &[&str] = &["fn", "float", "table", "box"];

/// The presentation class of the text of a role.
pub fn class_of(role: &str) -> Option<&'static str> {
    match role {
        "title" | "doctitle" => Some("title"),
        "subtitle" => Some("subtitle"),
        _ => None,
    }
}

pub fn blocks<'a>(node: &'a Node, class: Option<&'static str>, out: &mut Vec<Block<'a>>) {
    for item in &node.items {
        match item {
            Item::Run(r) if r.taken => match out.last_mut() {
                Some(Block::Loose { runs, class: c }) if *c == class => runs.push(r),
                _ => out.push(Block::Loose {
                    runs: vec![r],
                    class,
                }),
            },
            Item::Run(_) => {}
            Item::Image(i) => out.push(Block::Image(i)),
            Item::Node(n) if CAPTURED.contains(&n.role.as_str()) => out.push(Block::Region(n)),
            Item::Node(n) if n.role == "p" => {
                let mut parts = Vec::new();
                let mut inner = Vec::new();
                let mut c = class;
                para_parts(n, &mut parts, &mut inner, &mut c, NESTED);
                out.push(Block::Para {
                    node: n,
                    parts,
                    class: c,
                });
                out.extend(inner);
            }
            Item::Node(n) => blocks(n, class_of(&n.role).or(class), out),
        }
    }
}

/// The runs of paragraph `node` (and of the sequences in it that are not
/// paragraphs or pictures, which go to `inner`, as those of roles
/// `nested`).
pub fn para_parts<'a>(
    node: &'a Node,
    parts: &mut Vec<Part<'a>>,
    inner: &mut Vec<Block<'a>>,
    class: &mut Option<&'static str>,
    nested: &[&str],
) {
    for item in &node.items {
        match item {
            Item::Run(r) if r.taken => parts.push(Part::Run(r)),
            Item::Run(_) => {}
            Item::Image(i) => {
                parts.push(Part::Hole(Hole::Image(i)));
                inner.push(Block::Image(i));
            }
            // Mathematics: its text, then its picture (if some of it is not
            // text).
            Item::Node(n) if n.role == "math" => {
                let runs = n.runs();
                parts.extend(runs.iter().filter(|r| r.taken).map(|r| Part::Run(r)));
                if runs.iter().any(|r| !r.taken) {
                    parts.push(Part::Hole(Hole::Math(n)));
                    inner.push(Block::Region(n));
                }
            }
            Item::Node(n) if n.role == "label" => parts.push(Part::Label(n)),
            Item::Node(n) if n.role == "notemark" => parts.push(Part::Mark(n)),
            Item::Node(n) if nested.contains(&n.role.as_str()) => inner.push(Block::Nested(n)),
            // (In presentations.) A tabular whose cells hold paragraphs: the
            // text of its cells, each at its place over what is drawn.
            Item::Node(n) if n.role == "table" => blocks(n, *class, inner),
            Item::Node(n) if CAPTURED.contains(&n.role.as_str()) => {
                parts.push(Part::Hole(Hole::Region(n)));
                inner.push(Block::Region(n));
            }
            // A paragraph in a line (a box of text): a frame of its own.
            Item::Node(n) if n.role == "p" => {
                let mut sub = Vec::new();
                let mut more = Vec::new();
                let mut c = *class;
                para_parts(n, &mut sub, &mut more, &mut c, nested);
                inner.push(Block::Para {
                    node: n,
                    parts: sub,
                    class: c,
                });
                inner.extend(more);
            }
            Item::Node(n) => {
                if let Some(c) = class_of(&n.role) {
                    *class = Some(c);
                }
                para_parts(n, parts, inner, class, nested);
            }
        }
    }
}

/// A line: runs on one baseline, with a tab before the runs after a
/// picture.
pub struct Line<'a> {
    pub runs: Vec<(&'a Run, bool)>,
}

impl Line<'_> {
    pub fn x0(&self) -> f64 {
        self.runs[0].0.x0
    }

    pub fn x1(&self) -> f64 {
        self.runs.last().map_or(0.0, |r| r.0.x1)
    }

    /// The baseline: that of the run with the most characters, unless it
    /// is a script of a larger run's (`1st`, whose `st` is raised and
    /// smaller): then the larger run's. (A drop cap, more than 1.6 times
    /// the text's size, is not such a run.)
    pub fn y(&self) -> f64 {
        let Some(main) = self
            .runs
            .iter()
            .max_by_key(|r| r.0.text.trim().chars().count())
            .map(|r| r.0)
        else {
            return 0.0;
        };
        self.runs
            .iter()
            .map(|r| r.0)
            .filter(|r| {
                r.size > 1.15 * main.size
                    && r.size < 1.6 * main.size
                    && (r.y - main.y).abs() > 0.5
                    && (r.y - main.y).abs() < 0.5 * r.size
            })
            .max_by_key(|r| r.text.trim().chars().count())
            .map_or(main.y, |r| r.y)
    }
}

/// Runs in lines, in the order shown.
pub fn lines<'a>(parts: &[Part<'a>]) -> Vec<Line<'a>> {
    let mut out: Vec<Line> = Vec::new();
    let mut hole = false;
    for p in parts {
        let r = match p {
            Part::Label(_) | Part::Mark(_) => continue,
            Part::Hole(_) => {
                hole = true;
                continue;
            }
            Part::Run(r) => *r,
        };
        if let Some(l) = out.last_mut() {
            let last = l.runs.last().expect("lines are not empty").0;
            let em = last.size.max(r.size);
            let same = (r.y - last.y).abs() < 0.6 * em;
            if same && r.x0 > last.x1 - 0.3 * em && (hole || r.x0 < last.x1 + 3.0 * em) {
                l.runs.push((r, hole));
                hole = false;
                continue;
            }
        }
        out.push(Line {
            runs: vec![(r, false)],
        });
        hole = false;
    }
    out
}

/// The styles of the document.
pub struct Styles<'a> {
    pub fonts: Fonts<'a>,
    pub text: StyleSet,
    pub para: StyleSet,
    pub lists: StyleSet,
    /// The styles of text frames.
    pub graphic: StyleSet,
    /// The styles of tables, their columns, rows and cells.
    pub tables: StyleSet,
    pub columns: StyleSet,
    pub rows: StyleSet,
    pub cells: StyleSet,
    pub files: Files,
    /// Reads a file of the document (a movie's).
    pub read_file: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// The media files, by path.
    pub media: HashMap<String, String>,
    /// The last number given to an `xml:id`: ids are unique in the
    /// document, not only on their slide.
    pub last_id: usize,
}

impl<'a> Styles<'a> {
    /// The automatic styles of tables.
    pub fn table_styles(&self) -> String {
        format!(
            "{}{}{}{}",
            self.tables.xml, self.columns.xml, self.rows.xml, self.cells.xml
        )
    }

    pub fn new(fonts: Fonts<'a>, read_file: &'a dyn Fn(&str) -> Option<Vec<u8>>) -> Styles<'a> {
        Styles {
            fonts,
            text: StyleSet::new("text", "T"),
            para: StyleSet::new("paragraph", "P"),
            lists: StyleSet::new_list("L"),
            graphic: StyleSet::new("graphic", "gr"),
            tables: StyleSet::new("table", "Tb"),
            columns: StyleSet::new("table-column", "TbC"),
            rows: StyleSet::new("table-row", "TbR"),
            cells: StyleSet::new("table-cell", "TbX"),
            files: Files::default(),
            read_file,
            media: HashMap::new(),
            last_id: 0,
        }
    }

    /// The name in the package of a media file (or its path, if it cannot
    /// be read).
    pub fn media_file(&mut self, path: &str) -> String {
        if let Some(n) = self.media.get(path) {
            return n.clone();
        }
        let name = match (self.read_file)(path) {
            Some(data) => {
                let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
                let name = format!("Media/{}-{}", self.media.len() + 1, base);
                let mime = media_type(path).unwrap_or("application/octet-stream");
                self.files.list.push((name.clone(), mime, data));
                name
            }
            None => path.to_owned(),
        };
        self.media.insert(path.to_owned(), name.clone());
        name
    }

    /// The name in the package of a movie the PDF embeds, `data` the
    /// file's, `path` its name in the PDF.
    pub fn media_data(&mut self, path: &str, data: &[u8]) -> String {
        if let Some(n) = self.media.get(path) {
            return n.clone();
        }
        let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let name = format!("Media/{}-{}", self.media.len() + 1, base);
        let mime = media_type(path).unwrap_or("application/octet-stream");
        self.files.list.push((name.clone(), mime, data.to_vec()));
        self.media.insert(path.to_owned(), name.clone());
        name
    }
}

/// The files of a document's package: name, media type and data.
#[derive(Default)]
pub struct Files {
    pub list: Vec<(String, &'static str, Vec<u8>)>,
    /// The names of the image files, by content (one for the same image).
    images: HashMap<Vec<u8>, String>,
}

impl Files {
    /// The name in the package of an image file.
    pub fn picture(&mut self, data: &[u8], ext: &'static str) -> String {
        if let Some(n) = self.images.get(data) {
            return n.clone();
        }
        let name = format!("Pictures/image{}.{ext}", self.images.len() + 1);
        let mime = if ext == "png" {
            "image/png"
        } else {
            "image/jpeg"
        };
        self.list.push((name.clone(), mime, data.to_vec()));
        self.images.insert(data.to_vec(), name.clone());
        name
    }
}

/// The text of a sequence drawn as a picture (its alternative): its
/// runs, a space between those apart on a baseline (a table's cells).
pub fn alt(n: &Node) -> String {
    let mut out = String::new();
    let mut prev: Option<&Run> = None;
    for r in n.runs() {
        if let Some(p) = prev
            && (r.y - p.y).abs() < 0.1
            && r.x0 - p.x1 > 0.15 * r.size
            && !out.ends_with(' ')
            && !r.text.starts_with(' ')
        {
            out.push(' ');
        }
        out.push_str(&r.text);
        prev = Some(r);
    }
    out
}

/// A piece of text in a span of style `style`, in a link to `href` if
/// one.
pub fn piece_xml(out: &mut String, piece: &str, href: Option<&str>, style: &str) {
    let body = match href {
        Some(href) => format!(
            "<text:a xlink:type=\"simple\" xlink:href=\"{}\">{}</text:a>",
            escape(href),
            text_content(piece)
        ),
        None => text_content(piece),
    };
    let _ = write!(
        out,
        "<text:span text:style-name=\"{style}\">{body}</text:span>"
    );
}

/// Text `text` of run `r` (`prefix` more characters before the run's,
/// spaces) in pieces in and out of the boxes of `links` (boxes and
/// targets), each with the target of the link it is in.
pub fn link_pieces<'l, T: PartialEq>(
    r: &Run,
    text: &str,
    prefix: isize,
    links: &'l [([f64; 4], T)],
) -> Vec<(String, Option<&'l T>)> {
    let my = r.y - r.size * 0.3;
    let link_at = |i: usize| -> Option<&'l T> {
        let i = usize::try_from(i as isize - prefix).ok()?;
        let x0 = *r.char_x.get(i)?;
        let x1 = r.char_x.get(i + 1).copied().unwrap_or(r.x1);
        let mx = r.page_x.get(i).copied().unwrap_or((x0 + x1) / 2.0);
        links
            .iter()
            .find(|(b, _)| b[0] <= mx && mx <= b[2] && b[1] <= my && my <= b[3])
            .map(|(_, h)| h)
    };
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<(String, Option<&T>)> = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let link = link_at(start);
        let mut end = start + 1;
        while end < chars.len() && link_at(end) == link {
            end += 1;
        }
        // The end of a word past the end of its line, where TeX ends the
        // box of the link it is in.
        let rest = &chars[start..end];
        if link.is_none()
            && end == chars.len()
            && r.join
            && !rest.contains(&' ')
            && let Some((word, Some(_))) = out.last_mut()
        {
            word.extend(rest);
            break;
        }
        out.push((chars[start..end].iter().collect(), link));
        start = end;
    }
    out
}

/// Tab positions, sorted, those less than 0.1pt apart once.
pub fn stops(tabs: &[f64]) -> Vec<f64> {
    let mut t: Vec<f64> = tabs.to_vec();
    t.sort_by(f64::total_cmp);
    t.dedup_by(|a, b| (*a - *b).abs() < 0.1);
    t
}

pub fn tab_stops(tabs: &[f64]) -> String {
    if tabs.is_empty() {
        return String::new();
    }
    let mut s = String::from("<style:tab-stops>");
    for x in stops(tabs) {
        let _ = write!(s, "<style:tab-stop style:position=\"{}\"/>", pt(x));
    }
    s.push_str("</style:tab-stops>");
    s
}

/// A paragraph ready for a text frame.
pub struct Para<'a> {
    pub node: &'a Node,
    pub lines: Vec<Line<'a>>,
    pub class: Option<&'static str>,
    /// The list depth (0 outside lists).
    pub depth: usize,
    /// LaTeX's `\@totalleftmargin`.
    pub margin: f64,
    /// The runs of the item label, taken out of the first line.
    pub label: Vec<&'a Run>,
    /// A picture as the label (beamer's balls): its sequence and box.
    pub label_pic: Option<(usize, [f64; 4])>,
    /// The label's sequence, if LaTeX marked it.
    pub label_node: Option<&'a Node>,
    /// The picture of a picture label: its file's name and box.
    pub bullet: Option<(String, [f64; 4])>,
    /// The left and right edges of the box TeX set the lines in.
    pub l: f64,
    pub r: f64,
    /// The vertical list TeX set the paragraph in (the frame's body, a
    /// column, a block's body), numbered on the page.
    pub list: Option<u32>,
}

impl<'a> Para<'a> {
    pub fn new(
        node: &'a Node,
        parts: &[Part<'a>],
        class: Option<&'static str>,
        regions: &[(usize, [f64; 4])],
    ) -> Option<Para<'a>> {
        let mut lines = lines(parts);
        let first = lines.first()?;
        let l = node.start.0;
        let mut r = node.end.0;
        if r < l + 1.0 {
            r = l + node.num("W").unwrap_or(first.x1() - l);
        }
        // In a list (`\@totalleftmargin` set by `\list`; its depth comes
        // from the margins of the items on the page, see `slide`).
        let margin = node.num("M").unwrap_or(0.0);
        let mut label = Vec::new();
        let marked = parts.iter().any(|p| matches!(p, Part::Label(_)));
        if margin > 0.5 && !marked {
            // The label: what of the first line is left of the box.
            let line = &mut lines[0];
            while let Some(&(run, _)) = line.runs.first()
                && run.x1 <= l + 0.3
            {
                label.push(run);
                line.runs.remove(0);
            }
            if lines[0].runs.is_empty() {
                lines.remove(0);
            }
        }
        let mut label_pic = None;
        // The label LaTeX marked: its text, or its picture. An empty label
        // before another (that of `center`'s `\item`, which the first
        // item of a list in it carries too) is not the item's.
        let shows = |n: &Node| {
            n.runs().iter().any(|r| r.taken)
                || regions.iter().any(|r| r.0 == n.id && r.1[0] <= r.1[2])
        };
        let leading: Vec<&Part> = parts
            .iter()
            .filter(|p| !matches!(p, Part::Hole(h) if h.region().is_none()))
            .collect();
        let mut skip = 0;
        while let [Part::Label(n), Part::Label(_), ..] = leading[skip..]
            && !shows(n)
        {
            skip += 1;
        }
        if let Some(Part::Label(n)) = leading.get(skip) {
            label = n.runs().into_iter().filter(|r| r.taken).collect();
            // A word (description lists): text, at the start of the line.
            if is_word_label(&label) {
                for (k, r) in label.drain(..).enumerate() {
                    lines[0].runs.insert(k, (r, false));
                }
            }
            if label.is_empty() {
                label_pic = regions
                    .iter()
                    .find(|r| r.0 == n.id && r.1[0] <= r.1[2])
                    .copied();
            }
        } else if margin > 0.5 {
            // A picture before the text, left of the box.
            for p in parts {
                match p {
                    Part::Run(_) | Part::Label(_) | Part::Mark(_) => break,
                    Part::Hole(h) => {
                        if let Some(id) = h.region()
                            && let Some(&(_, b)) = regions.iter().find(|r| r.0 == id)
                            && b[0] <= b[2]
                            && b[2] <= l + 0.3
                        {
                            label_pic = Some((id, b));
                            break;
                        }
                    }
                }
            }
        }
        if lines.is_empty() {
            return None;
        }
        let label_node = parts
            .iter()
            .filter_map(|p| match p {
                Part::Label(n) => Some(*n),
                _ => None,
            })
            .nth(skip);
        Some(Para {
            bullet: None,
            label_pic,
            label_node,
            node,
            lines,
            class,
            depth: 0,
            margin,
            label,
            l,
            r,
            list: node.num("V").map(|v| v as u32),
        })
    }

    /// The level of a list whose items are labelled as this one, the
    /// list's indents from `left`.
    pub fn level(&self, left: f64) -> ListLevel<'a> {
        match (self.label.first(), &self.bullet) {
            (None, Some((name, b))) => ListLevel::Image {
                name: name.clone(),
                bullet: *b,
                space_before: (b[0] - left).max(0.0),
                min_label_width: (self.l - b[0]).max(0.0),
            },
            (Some(first), _) => ListLevel::Label {
                label: self.label.clone(),
                indent: first.x0 - left,
                width: self.l - first.x0,
                size: self.lines[0].runs[0].0.size,
            },
            (None, None) => ListLevel::Label {
                label: Vec::new(),
                indent: 0.0,
                width: 0.0,
                size: 10.0,
            },
        }
    }

    pub fn first_y(&self) -> f64 {
        self.lines[0].y()
    }

    pub fn last_y(&self) -> f64 {
        self.lines.last().map_or(0.0, Line::y)
    }

    /// The left edge of what the paragraph shows.
    pub fn left(&self) -> f64 {
        let x = self.l.min(self.lines[0].x0());
        let x = self.label_pic.map_or(x, |(_, b)| x.min(b[0] - 0.5));
        self.label.first().map_or(x, |r| x.min(r.x0))
    }

    /// Whether `next` continues this paragraph's text frame: the same
    /// class, below, in the same column, set in the same vertical list.
    pub fn continued_by(&self, next: &Para) -> bool {
        self.class == next.class
            && self.list == next.list
            && next.first_y() > self.last_y() + 0.1
            && self.overlaps(next)
    }

    /// Whether the two paragraphs share some width.
    pub fn overlaps(&self, other: &Para) -> bool {
        self.l.max(other.l) < self.r.min(other.r) - 1.0
    }
}

/// The style of a level of a list, from its first label.
pub fn list_level(level: &ListLevel, fonts: &mut Fonts) -> retex_flow::ListLevel {
    match level {
        ListLevel::Image {
            name,
            bullet: b,
            space_before,
            min_label_width,
        } => retex_flow::ListLevel {
            label: Label::Image(
                name.clone(),
                (thousandth(b[2] - b[0]), thousandth(b[3] - b[1])),
            ),
            before: thousandth(*space_before),
            width: thousandth(*min_label_width),
            text: None,
        },
        ListLevel::Label {
            label,
            indent,
            width,
            size,
        } => {
            let text: String = label.iter().map(|r| r.text.as_str()).collect::<String>();
            let text = text.trim();
            let bullet = |c: Option<char>| Label::Bullet(c.unwrap_or('\u{2022}').to_string());
            retex_flow::ListLevel {
                label: match numbering(text) {
                    _ if label.is_empty() => bullet(None),
                    Some(n) => Label::Number {
                        format: number_format(n.format),
                        prefix: n.prefix.to_owned(),
                        suffix: n.suffix.to_owned(),
                        start: n.start,
                    },
                    None => bullet(text.chars().next()),
                },
                before: thousandth(indent.max(0.0)),
                width: thousandth(width.max(0.0)),
                text: label.first().map(|run| LabelText {
                    family: fonts.get(&run.font).decl.clone(),
                    color: hex(run.color),
                    scale: (run.size / size.max(1e-6) * 100.0).round() / 100.0,
                }),
            }
        }
    }
}

/// A level of a list as ODF, `d` its number from 1.
pub fn level_xml(d: usize, level: &retex_flow::ListLevel) -> String {
    let place = format!(
        "text:space-before=\"{}\" text:min-label-width=\"{}\"",
        pt(level.before),
        pt(level.width)
    );
    let props = format!("<style:list-level-properties {place}/>");
    let text = level.text.as_ref().map_or(String::new(), |t| {
        format!(
            "<style:text-properties style:font-name=\"{}\" fo:color=\"{}\" fo:font-size=\"{}%\"/>",
            escape(&t.family),
            t.color,
            (t.scale * 100.0).round()
        )
    });
    match &level.label {
        Label::Image(name, (w, h)) => format!(
            "<text:list-level-style-image text:level=\"{d}\" xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"><style:list-level-properties {place} fo:width=\"{}\" fo:height=\"{}\" style:vertical-pos=\"middle\" style:vertical-rel=\"line\"/></text:list-level-style-image>",
            pt(*w),
            pt(*h)
        ),
        Label::Number {
            format,
            prefix,
            suffix,
            start,
        } => format!(
            "<text:list-level-style-number text:level=\"{d}\" style:num-format=\"{}\" style:num-prefix=\"{}\" style:num-suffix=\"{}\" text:start-value=\"{start}\">{props}{text}</text:list-level-style-number>",
            format_code(*format),
            escape(prefix),
            escape(suffix)
        ),
        Label::Bullet(c) => format!(
            "<text:list-level-style-bullet text:level=\"{d}\" text:bullet-char=\"{}\">{props}{text}</text:list-level-style-bullet>",
            escape(c)
        ),
    }
}

/// A list label read as a number: its format (`1`, `i`, `I`, `a`, `A`),
/// its value, and what comes before and after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbering<'t> {
    pub format: &'static str,
    pub start: u32,
    pub prefix: &'static str,
    pub suffix: &'t str,
}

/// The number of a list label (`1.`, `a)`, `(iv)`, `[2]`), trimmed;
/// `None` for a bullet (a letter alone, without anything around it, is
/// a bullet too).
pub fn numbering(text: &str) -> Option<Numbering<'_>> {
    let (prefix, rest) = match text.chars().next() {
        Some(c @ ('(' | '[')) => (if c == '(' { "(" } else { "[" }, &text[1..]),
        _ => ("", text),
    };
    let body: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
    let suffix = &rest[body.len()..];
    let format = if !body.is_empty() && body.chars().all(|c| c.is_ascii_digit()) {
        Some(("1", body.parse::<u32>().unwrap_or(1)))
    } else if !body.is_empty()
        && body.chars().all(|c| "ivxlcdm".contains(c))
        && body.len() <= 4
        && body != "c"
        && body != "d"
    {
        Some(("i", roman(&body)))
    } else if !body.is_empty()
        && body.chars().all(|c| "IVXLCDM".contains(c))
        && body.len() <= 4
        && body != "C"
        && body != "D"
    {
        Some(("I", roman(&body.to_ascii_lowercase())))
    } else if body.len() == 1 && body.chars().all(|c| c.is_ascii_lowercase()) {
        Some(("a", u32::from(body.as_bytes()[0] - b'a' + 1)))
    } else if body.len() == 1 && body.chars().all(|c| c.is_ascii_uppercase()) {
        Some(("A", u32::from(body.as_bytes()[0] - b'A' + 1)))
    } else {
        None
    };
    match format {
        Some((f, start)) if !suffix.is_empty() || !prefix.is_empty() || f == "1" => {
            Some(Numbering {
                format: f,
                start,
                prefix,
                suffix,
            })
        }
        _ => None,
    }
}

/// Whether a label is text (a description list's, `Step 1:`, `2.1`), not
/// a bullet, which is one character, or a number with punctuation around
/// it.
pub fn is_word_label(label: &[&Run]) -> bool {
    let text: String = label.iter().map(|r| r.text.as_str()).collect();
    is_text_label(text.trim())
}

fn is_text_label(text: &str) -> bool {
    if text.chars().count() < 2 {
        return false;
    }
    let Some(n) = numbering(text) else {
        return true;
    };
    let body = &text[n.prefix.len()..text.len() - n.suffix.len()];
    let format = number_format(n.format);
    n.suffix
        .chars()
        .any(|c| c.is_alphanumeric() || c.is_whitespace())
        // (Not a number, or not one of a list: `ill.`, `0001`.)
        || format.text(n.start) != body
}

/// What kind of label a label is: its number format, or its bullet.
pub fn label_kind(label: &[&Run]) -> String {
    let text: String = label.iter().map(|r| r.text.as_str()).collect();
    let t = text.trim().trim_start_matches(['(', '[']);
    let body: String = t.chars().take_while(|c| c.is_alphanumeric()).collect();
    if body.is_empty() {
        return t.chars().next().map(String::from).unwrap_or_default();
    }
    match body.chars().next() {
        Some(c) if c.is_ascii_digit() => "1".into(),
        Some(c) if c.is_lowercase() => "a".into(),
        _ => "A".into(),
    }
}

/// The body of a label (`3` of `3.`, `c` of `(c)`).
fn label_body(label: &[&Run]) -> String {
    let text: String = label.iter().map(|r| r.text.as_str()).collect();
    let t = text.trim().trim_start_matches(['(', '[']);
    t.chars().take_while(|c| c.is_alphanumeric()).collect()
}

/// The number of `label`, one of `level`'s: none if the label is not
/// written as the level's are.
pub fn item_value(label: &[&Run], level: &retex_flow::ListLevel) -> Option<u32> {
    let Label::Number {
        format,
        prefix,
        suffix,
        ..
    } = &level.label
    else {
        return None;
    };
    let text: String = label.iter().map(|r| r.text.as_str()).collect();
    let body = text.trim().strip_prefix(prefix.as_str())?;
    let body = body.strip_suffix(suffix.as_str())?;
    let mut letters = body.chars();
    match format {
        NumberFormat::Arabic => body.parse().ok(),
        NumberFormat::LowerRoman | NumberFormat::UpperRoman => {
            let body = body.to_ascii_lowercase();
            let all = !body.is_empty() && body.chars().all(|c| "ivxlcdm".contains(c));
            all.then(|| roman(&body))
        }
        NumberFormat::LowerAlpha | NumberFormat::UpperAlpha => {
            let c = letters.next().filter(char::is_ascii_alphabetic)?;
            let n = u32::from(c.to_ascii_lowercase()) - u32::from('a') + 1;
            letters.next().is_none().then_some(n)
        }
    }
}

/// The number of a numbered label (`3.`, `(c)`, `iv)`), if it is one,
/// after a label whose body was `prev`: a single letter after a single
/// letter is a letter (`i` after `h`), otherwise a roman number where it
/// can be one.
pub fn label_value(label: &[&Run], prev: Option<&str>) -> Option<u32> {
    let body = label_body(label);
    let letters =
        prev.is_some_and(|p| p.chars().count() == 1 && p.chars().all(|c| c.is_alphabetic()));
    let roman_of = |b: &str| b.len() <= 4 && b.chars().all(|c| "ivxlcdm".contains(c));
    if body.is_empty() {
        None
    } else if body.chars().all(|c| c.is_ascii_digit()) {
        body.parse().ok()
    } else if body.len() == 1
        && body.chars().all(|c| c.is_ascii_alphabetic())
        && (letters || !roman_of(&body.to_ascii_lowercase()))
    {
        Some(u32::from(
            body.to_ascii_lowercase().as_bytes()[0] - b'a' + 1,
        ))
    } else if roman_of(&body)
        || roman_of(&body.to_ascii_lowercase()) && body.chars().all(|c| c.is_ascii_uppercase())
    {
        Some(roman(&body.to_ascii_lowercase()))
    } else {
        None
    }
}

pub fn roman(s: &str) -> u32 {
    let v = |c| match c {
        'i' => 1,
        'v' => 5,
        'x' => 10,
        'l' => 50,
        'c' => 100,
        'd' => 500,
        'm' => 1000,
        _ => 0,
    };
    let d: Vec<u32> = s.chars().map(v).collect();
    let mut n = 0;
    for (k, &x) in d.iter().enumerate() {
        if d.get(k + 1).is_some_and(|&y| y > x) {
            n -= x as i64;
        } else {
            n += x as i64;
        }
    }
    n.max(1) as u32
}

/// The media type of a movie or sound file, by its extension.
pub fn media_type(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mkv" => "video/x-matroska",
        "mpg" | "mpeg" => "video/mpeg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        _ => return None,
    })
}

/// A level of a list, from its first label.
#[derive(Clone)]
pub enum ListLevel<'a> {
    /// A picture (beamer's balls): its file's name and box, the space
    /// before it (from the list's left edge) and the space it and the
    /// gap after it take.
    Image {
        name: String,
        bullet: [f64; 4],
        space_before: f64,
        min_label_width: f64,
    },
    /// A label of text (empty: none was found, a bullet), from `indent`
    /// (from the list's left edge), `width` wide with the gap after it;
    /// `size` is the size of the item's text.
    Label {
        label: Vec<&'a Run>,
        indent: f64,
        width: f64,
        size: f64,
    },
}

/// The style of a list (its levels' styles, `text:list-style`'s
/// content), by name.
pub fn list_style(levels: &[ListLevel], styles: &mut Styles) -> String {
    let xml = levels
        .iter()
        .enumerate()
        .map(|(k, l)| level_xml(k + 1, &list_level(l, &mut styles.fonts)))
        .collect();
    styles.lists.get(xml)
}

/// The lists of paragraphs (see [`list_levels`]).
pub struct Lists<'a> {
    /// The top-level list of each paragraph.
    pub segment: Vec<usize>,
    /// The levels of each list (`None` for what is outside lists): of the
    /// top-level lists, then of the lists in them.
    pub levels: Vec<Option<Vec<ListLevel<'a>>>>,
    /// The lists each paragraph is in, the outermost first, as many as its
    /// depth. The levels of a list in another are those of its own first
    /// label and of the lists around it (two lists of one depth in one
    /// list may be an itemize and an enumerate).
    pub path: Vec<Vec<usize>>,
}

/// What tells apart the labels of two lists.
fn label_key(p: &Para) -> Option<String> {
    match (&p.bullet, &p.label_pic) {
        _ if !p.label.is_empty() => Some(label_kind(&p.label)),
        // (Beamer's bullets are pictures: another size, another bullet.)
        (Some((_, b)), _) | (None, Some((_, b))) => Some(format!(
            "picture {:.0} {:.0}",
            (b[2] - b[0]) * 4.0,
            (b[3] - b[1]) * 4.0
        )),
        _ => None,
    }
}

/// A list open while the paragraphs are read.
#[derive(Default)]
struct OpenList {
    /// Its index in [`Lists::levels`].
    id: usize,
    /// The kind of its labels, the number of the last and its text.
    kind: Option<String>,
    last: Option<u32>,
    prev: Option<String>,
}

impl OpenList {
    /// Notes the label of `p`; whether it starts another list: its kind is
    /// another, or the numbers start again (two enumerates in a row).
    fn starts_another(&mut self, p: &Para) -> bool {
        let Some(key) = label_key(p) else {
            return false;
        };
        let value = label_value(&p.label, self.prev.as_deref());
        let another = self.kind.as_ref().is_some_and(|k| *k != key)
            || value.is_some_and(|v| self.last.is_some_and(|l| v <= l));
        self.prev = Some(label_body(&p.label));
        self.kind = Some(key);
        self.last = value;
        another
    }
}

/// The lists of paragraphs (each with the left edge its list's indents
/// are from; `None`: what is not a paragraph, which ends a list): a new
/// one where a label changes kind (an itemize after an enumerate).
pub fn list_levels<'a>(paras: &[Option<(&Para<'a>, f64)>]) -> Lists<'a> {
    let mut segment = vec![0usize; paras.len()];
    let mut seg = 0;
    let mut top = OpenList::default();
    for (k, p) in paras.iter().enumerate() {
        match p {
            Some((p, _)) if p.depth > 0 => {
                if p.depth == 1 && top.starts_another(p) {
                    seg += 1;
                }
            }
            _ => {
                if std::mem::take(&mut top).kind.is_some() {
                    seg += 1;
                }
            }
        }
        segment[k] = seg;
    }
    // Each list's levels: one for each depth, from its first label.
    let mut levels: Vec<Option<Vec<ListLevel<'a>>>> = Vec::new();
    for s in 0..=seg {
        let members: Vec<(&Para, f64)> = paras
            .iter()
            .zip(&segment)
            .filter_map(|(p, k)| p.filter(|p| *k == s && p.0.depth > 0))
            .collect();
        let max_depth = members.iter().map(|p| p.0.depth).max().unwrap_or(0);
        if max_depth == 0 {
            levels.push(None);
            continue;
        }
        let level = |d| {
            let p = members
                .iter()
                .find(|p| p.0.depth == d && label_key(p.0).is_some());
            match p {
                Some(&(p, left)) => p.level(left),
                None => ListLevel::Label {
                    label: Vec::new(),
                    indent: 0.0,
                    width: 0.0,
                    size: 10.0,
                },
            }
        };
        levels.push(Some((1..=max_depth).map(level).collect()));
    }
    // The lists in lists: each with the levels of the list around it, and
    // its own from its first label.
    let mut path = Vec::with_capacity(paras.len());
    let mut open: Vec<OpenList> = Vec::new();
    for (p, &s) in paras.iter().zip(&segment) {
        let Some((p, left)) = p.filter(|p| p.0.depth > 0) else {
            open.clear();
            path.push(Vec::new());
            continue;
        };
        if open.first().is_none_or(|o| o.id != s) {
            open.clear();
            open.push(OpenList {
                id: s,
                ..OpenList::default()
            });
        }
        open.truncate(p.depth);
        if p.depth > 1 && open.len() == p.depth && open[p.depth - 1].starts_another(p) {
            open.pop();
        }
        while open.len() < p.depth {
            let around = levels[open[open.len() - 1].id].clone();
            open.push(OpenList {
                id: levels.len(),
                ..OpenList::default()
            });
            levels.push(around);
        }
        let list = &mut open[p.depth - 1];
        if p.depth > 1
            && list.kind.is_none()
            && let Some(key) = label_key(p)
        {
            list.kind = Some(key);
            list.last = label_value(&p.label, None);
            list.prev = Some(label_body(&p.label));
            if let Some(level) = levels[list.id]
                .as_mut()
                .and_then(|l| l.get_mut(p.depth - 1))
            {
                *level = p.level(left);
            }
        }
        path.push(open.iter().map(|o| o.id).collect());
    }
    Lists {
        segment,
        levels,
        path,
    }
}

/// The lists open around the paragraphs being written.
#[derive(Default)]
pub struct Nesting {
    /// The lists (see [`list_levels`]), and whether the item open in each
    /// has a label.
    open: Vec<(usize, bool)>,
}

impl Nesting {
    /// Opens and closes lists for a paragraph in the lists `path`, a new
    /// item if it is `labelled`; `styles`: the lists' styles.
    pub fn to(
        &mut self,
        out: &mut String,
        path: &[usize],
        labelled: bool,
        styles: &[Option<String>],
    ) {
        let same = self
            .open
            .iter()
            .zip(path)
            .take_while(|(o, p)| o.0 == **p)
            .count();
        self.close_to(out, same);
        let depth = path.len();
        if depth > 0 && self.open.len() == depth && labelled {
            let last = &mut self.open[depth - 1].1;
            out.push_str(end_of_item(*last));
            out.push_str("<text:list-item>");
            *last = true;
        }
        while self.open.len() < depth {
            let k = self.open.len();
            let style = styles[path[k]].as_deref();
            let around = k.checked_sub(1).and_then(|k| styles[path[k]].as_deref());
            match style.filter(|_| style != around) {
                Some(s) => {
                    let _ = write!(out, "<text:list text:style-name=\"{s}\">");
                }
                None => out.push_str("<text:list>"),
            }
            // A paragraph without a label (a quote's) starts no item, nor
            // do the lists around a list that starts one.
            let item = labelled && k + 1 == depth;
            out.push_str(if item {
                "<text:list-item>"
            } else {
                "<text:list-header>"
            });
            self.open.push((path[k], item));
        }
    }

    /// Closes the lists open beyond the first `depth`.
    fn close_to(&mut self, out: &mut String, depth: usize) {
        while self.open.len() > depth
            && let Some((_, item)) = self.open.pop()
        {
            out.push_str(end_of_item(item));
            out.push_str("</text:list>");
        }
    }

    /// Closes the lists open.
    pub fn close(&mut self, out: &mut String) {
        self.close_to(out, 0);
    }
}

/// The end of a list's item, or of its header.
fn end_of_item(item: bool) -> &'static str {
    if item {
        "</text:list-item>"
    } else {
        "</text:list-header>"
    }
}

/// A table the support code marked (a tabular): its rows and their
/// cells, and the widths of its columns.
pub struct Grid<'a> {
    pub rows: Vec<(&'a Node, Vec<&'a Node>)>,
    pub widths: Vec<f64>,
    /// Where the columns start.
    starts: Vec<f64>,
}

impl<'a> Grid<'a> {
    /// The table of sequence `node`: its columns where the cells of the
    /// rows with most start, as wide as the widest that spans one.
    pub fn new(node: &'a Node) -> Option<Grid<'a>> {
        let mut rows = Vec::new();
        cells_of(node, "row", &mut rows);
        let rows: Vec<(&Node, Vec<&Node>)> = rows
            .into_iter()
            .map(|r| {
                let mut cells = Vec::new();
                cells_of(r, "cell", &mut cells);
                (r, cells)
            })
            .collect();
        let n = rows
            .iter()
            .map(|(_, cells)| cells.iter().map(|c| span(c)).sum::<usize>())
            .max()?;
        if n == 0 {
            return None;
        }
        let mut starts = vec![f64::MAX; n];
        let mut widths = vec![0.0f64; n];
        for (_, cells) in &rows {
            if cells.iter().map(|c| span(c)).sum::<usize>() < n {
                continue;
            }
            let mut j = 0;
            for c in cells {
                starts[j] = starts[j].min(c.start.0);
                if span(c) == 1 {
                    widths[j] = widths[j].max(c.end.0 - c.start.0);
                }
                j += span(c);
            }
        }
        // A column reaches the next one's start (tabularray's cells end
        // where their content does), the last one the table's end (not a
        // longtable's row's, as wide as the line).
        for j in 0..n {
            let next = if j + 1 < n {
                starts[j + 1]
            } else if node.mark.prop("LT").is_none() {
                node.end.0
            } else {
                f64::MAX
            };
            if starts[j] < f64::MAX && next < f64::MAX && next > starts[j] {
                widths[j] = widths[j].max(next - starts[j]);
            }
        }
        Some(Grid {
            rows,
            widths,
            starts,
        })
    }

    /// A cell's columns: the one it starts in, and how many it spans (a
    /// box over several columns may say it spans one).
    fn place(&self, c: &Node) -> (usize, usize) {
        let n = self.widths.len();
        let s = &self.starts;
        let j = (0..n)
            .min_by(|&a, &b| {
                (s[a] - c.start.0)
                    .abs()
                    .total_cmp(&(s[b] - c.start.0).abs())
            })
            .unwrap_or(0);
        let covers = (j + 1..n).filter(|&k| s[k] < c.end.0 - 1.0).count();
        (j, span(c).max(covers + 1).min(n - j))
    }

    /// The rows, a slot for each column: the cells, the columns before
    /// and after them left empty, those covered by a cell that spans
    /// columns or rows.
    pub fn layout(&self) -> Vec<Vec<GridSlot<'a>>> {
        let n = self.widths.len();
        let slot = |d: usize| {
            if d > 0 {
                GridSlot::Covered
            } else {
                GridSlot::Empty
            }
        };
        let spans = self.row_spans();
        // The rows each column is still covered for by a cell above.
        let mut down = vec![0usize; n];
        let mut out = Vec::new();
        for (r, (row, cells)) in self.rows.iter().enumerate() {
            let mut slots = Vec::new();
            let mut j = 0;
            for (k, c) in cells.iter().enumerate() {
                let (at, s) = self.place(c);
                // Columns before it left empty, or covered from above.
                for d in down.iter().take(at.min(n)).skip(j) {
                    slots.push(slot(*d));
                }
                j = j.max(at);
                if j >= n {
                    break;
                }
                let s = s.min(n - j).max(1);
                // An empty cell under a cell spanning rows.
                if down[j] > 0 {
                    for _ in 0..s {
                        slots.push(GridSlot::Covered);
                    }
                    j += s;
                    continue;
                }
                let right = c.start.0 + self.widths[j..j + s].iter().sum::<f64>();
                let v = spans[r][k];
                if v > 1 {
                    for d in &mut down[j..j + s] {
                        *d = v;
                    }
                }
                slots.push(GridSlot::Cell {
                    row,
                    cell: c,
                    right,
                    columns: s,
                    rows: v,
                });
                for _ in 1..s {
                    slots.push(GridSlot::Covered);
                }
                j += s;
            }
            // Rows with fewer cells.
            for d in down.iter().skip(j) {
                slots.push(slot(*d));
            }
            for d in &mut down {
                *d = d.saturating_sub(1);
            }
            out.push(slots);
        }
        out
    }

    /// The rows each cell spans (\multirow's), at most as many as the
    /// cells below it in its columns are empty.
    fn row_spans(&self) -> Vec<Vec<usize>> {
        let empty_at = |r: usize, col: usize| {
            self.rows[r].1.iter().all(|c| {
                let (at, s) = self.place(c);
                !(at <= col && col < at + s) || c.runs().is_empty()
            })
        };
        self.rows
            .iter()
            .enumerate()
            .map(|(r, (_, cells))| {
                cells
                    .iter()
                    .map(|c| {
                        let want = c.num("V").map_or(1, |v| (v as usize).max(1));
                        let (at, s) = self.place(c);
                        let mut v = 1;
                        while v < want
                            && r + v < self.rows.len()
                            && (at..at + s).all(|col| empty_at(r + v, col))
                        {
                            v += 1;
                        }
                        v
                    })
                    .collect()
            })
            .collect()
    }
}

/// A column of a row of a [`Grid`].
pub enum GridSlot<'a> {
    /// No cell.
    Empty,
    /// Covered by a cell that spans columns or rows.
    Covered,
    /// A cell of a row, its box's right edge from its columns, and the
    /// columns and rows it spans.
    Cell {
        row: &'a Node,
        cell: &'a Node,
        right: f64,
        columns: usize,
        rows: usize,
    },
}

/// A covered cell.
pub const COVERED_CELL: &str = "<table:covered-table-cell/>";

/// A `table:table-cell` of style `style` spanning `columns` and `rows`
/// (the covered cells after it are slots of their own), `body` its
/// paragraphs (none for an empty cell).
pub fn cell_xml(style: &str, columns: usize, rows: usize, body: &str) -> String {
    let mut spanned = String::new();
    if columns > 1 {
        let _ = write!(spanned, " table:number-columns-spanned=\"{columns}\"");
    }
    if rows > 1 {
        let _ = write!(spanned, " table:number-rows-spanned=\"{rows}\"");
    }
    let body = body.trim_end();
    format!(
        "<table:table-cell table:style-name=\"{style}\"{spanned} office:value-type=\"string\">{body}</table:table-cell>"
    )
}

/// The columns a cell says it spans.
fn span(c: &Node) -> usize {
    c.num("S").map_or(1, |s| (s as usize).max(1))
}

/// The sequences of role `role` in `node`, not in each other's (nor in
/// tables in it).
fn cells_of<'a>(node: &'a Node, role: &str, out: &mut Vec<&'a Node>) {
    for i in &node.items {
        if let Item::Node(n) = i {
            if n.role == role {
                out.push(n);
            } else if n.role != "table" && n.mark.prop("Table").is_none() {
                cells_of(n, role, out);
            }
        }
    }
}

/// The space between the edges of cell `c` (of width `width`) and its
/// content, left and right: TeX's (`\tabcolsep`, none after `@{}`), less
/// 1pt, for Writer's words that are a little wider than TeX's (a line
/// that just fits would be broken).
pub fn padding(c: &Node, width: f64) -> (f64, f64) {
    let get = |k: &str| (c.num(k).unwrap_or(0.0) - 1.0).max(0.0);
    let (l, r) = (get("PL"), get("PR"));
    if l + r < width { (l, r) } else { (0.0, 0.0) }
}

/// The background of cell `c` (colortbl's colours), `#rrggbb`.
pub fn background(c: &Node) -> Option<String> {
    let h = c.mark.prop("Bg")?;
    (h.len() == 6 && h.chars().all(|ch| ch.is_ascii_hexdigit()))
        .then(|| format!("#{}", h.to_ascii_lowercase()))
}

/// The rules around a table's cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub top: Rule,
    pub bottom: Rule,
    pub left: Rule,
    pub right: Rule,
}

/// The rules of cell `c` of row `row`: TeX's rules, the row's above and
/// below it or the cell's own (\cline's), a double rule for two rules
/// side by side (`||`, `\hline\hline`).
pub fn rules(row: &Node, c: &Node) -> Rules {
    let get = |n: &Node, k: &str| n.num(k).unwrap_or(0.0);
    // The thickness of the row's rules (booktabs' are thicker), 0.4pt
    // (\arrayrulewidth) if not known.
    let width = |k: &str| match row.num(k) {
        Some(w) if w > 0.05 && w < 5.0 => w,
        _ => 0.4,
    };
    let rule = |n: f64, w: f64| {
        if n >= 2.0 {
            Rule::Double
        } else if n >= 1.0 {
            Rule::Single(w)
        } else {
            Rule::None
        }
    };
    Rules {
        top: rule(get(row, "T").max(get(c, "T")), width("Tw")),
        bottom: rule(get(row, "B").max(get(c, "B")), width("Bw")),
        left: rule(get(c, "L"), 0.4),
        right: rule(get(c, "Rr"), 0.4),
    }
}

/// Rules as the borders of a cell's style.
pub fn borders_xml(rules: &Rules) -> String {
    let sides = [
        ("top", rules.top),
        ("bottom", rules.bottom),
        ("left", rules.left),
        ("right", rules.right),
    ];
    let mut out = String::new();
    for (side, rule) in sides {
        let border = match rule {
            Rule::Double => "2.8pt double #000000".to_owned(),
            Rule::Single(w) => format!("{}pt solid #000000", hundredth(w)),
            Rule::None => "none".to_owned(),
        };
        let _ = write!(out, " fo:border-{side}=\"{border}\"");
    }
    for (side, rule) in sides {
        if rule == Rule::Double {
            let _ = write!(out, " style:border-line-width-{side}=\"0.4pt 2pt 0.4pt\"");
        }
    }
    out
}

/// A rule's thickness to a hundredth of a point.
pub fn hundredth(w: f64) -> f64 {
    (w * 100.0).round() / 100.0
}
