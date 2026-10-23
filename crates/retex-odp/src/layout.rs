//! A page's content as the shapes of a slide.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::collect::{CAPTURED, Item, Node, PageData, Picture, Run};
use crate::styles::{Fonts, StyleSet, escape, pt, text_content, text_props};

/// What a page's tree holds, in order.
enum Block<'a> {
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
}

enum Part<'a> {
    Run(&'a Run),
    /// A picture: the sequence drawn as a picture, if one.
    Hole(Option<usize>),
    /// A list item's label.
    Label(&'a Node),
}

/// The presentation class of the text of a role.
fn class_of(role: &str) -> Option<&'static str> {
    match role {
        "title" | "doctitle" => Some("title"),
        "subtitle" => Some("subtitle"),
        _ => None,
    }
}

fn blocks<'a>(node: &'a Node, class: Option<&'static str>, out: &mut Vec<Block<'a>>) {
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
                para_parts(n, &mut parts, &mut inner, &mut c);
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
/// paragraphs or pictures, which go to `inner`).
fn para_parts<'a>(
    node: &'a Node,
    parts: &mut Vec<Part<'a>>,
    inner: &mut Vec<Block<'a>>,
    class: &mut Option<&'static str>,
) {
    for item in &node.items {
        match item {
            Item::Run(r) if r.taken => parts.push(Part::Run(r)),
            Item::Run(_) => {}
            Item::Image(i) => {
                parts.push(Part::Hole(None));
                inner.push(Block::Image(i));
            }
            // Mathematics: its text, then its picture (if some of it is not
            // text).
            Item::Node(n) if n.role == "math" => {
                let runs = n.runs();
                parts.extend(runs.iter().filter(|r| r.taken).map(|r| Part::Run(r)));
                if runs.iter().any(|r| !r.taken) {
                    parts.push(Part::Hole(None));
                    inner.push(Block::Region(n));
                }
            }
            Item::Node(n) if n.role == "label" => parts.push(Part::Label(n)),
            Item::Node(n) if CAPTURED.contains(&n.role.as_str()) => {
                parts.push(Part::Hole(Some(n.id)));
                inner.push(Block::Region(n));
            }
            // A paragraph in a line (a box of text): a frame of its own.
            Item::Node(n) if n.role == "p" => {
                let mut sub = Vec::new();
                let mut more = Vec::new();
                let mut c = *class;
                para_parts(n, &mut sub, &mut more, &mut c);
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
                para_parts(n, parts, inner, class);
            }
        }
    }
}

/// A line: runs on one baseline, with a tab before the runs after a
/// picture.
struct Line<'a> {
    runs: Vec<(&'a Run, bool)>,
}

impl Line<'_> {
    fn x0(&self) -> f64 {
        self.runs[0].0.x0
    }

    fn x1(&self) -> f64 {
        self.runs.last().map_or(0.0, |r| r.0.x1)
    }

    /// The baseline: that of the run with the most characters.
    fn y(&self) -> f64 {
        self.runs
            .iter()
            .max_by_key(|r| r.0.text.trim().chars().count())
            .map_or(0.0, |r| r.0.y)
    }
}

/// Runs in lines, in the order shown.
fn lines<'a>(parts: &[Part<'a>]) -> Vec<Line<'a>> {
    let mut out: Vec<Line> = Vec::new();
    let mut hole = false;
    for p in parts {
        let r = match p {
            Part::Label(_) => continue,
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

/// The shapes of a slide, as XML, and the files they use.
pub struct Slide {
    pub xml: String,
    pub pictures: Vec<(String, Vec<u8>)>,
}

/// The styles of the document.
pub struct Styles<'a> {
    pub fonts: Fonts<'a>,
    pub text: StyleSet,
    pub para: StyleSet,
    pub lists: StyleSet,
    /// The image files, by content (shared by slides).
    pub images: HashMap<Vec<u8>, String>,
    /// The files to add to the package.
    pub files: Vec<(String, &'static str, Vec<u8>)>,
}

impl Styles<'_> {
    /// The name in the package of an image file.
    fn picture(&mut self, data: &[u8], ext: &'static str) -> String {
        if let Some(n) = self.images.get(data) {
            return n.clone();
        }
        let name = format!("Pictures/image{}.{ext}", self.images.len() + 1);
        let mime = if ext == "png" {
            "image/png"
        } else {
            "image/jpeg"
        };
        self.files.push((name.clone(), mime, data.to_vec()));
        self.images.insert(data.to_vec(), name.clone());
        name
    }
}

pub fn slide(num: usize, data: &PageData, page: &retex_svg::Page, styles: &mut Styles) -> Slide {
    let mut bs = Vec::new();
    blocks(&data.root, None, &mut bs);
    let mut svg = page.svg.clone();
    let mut pictures = Vec::new();
    let mut shapes = String::new();
    let mut paras: Vec<Option<Para>> = bs
        .iter()
        .map(|b| match b {
            Block::Para { node, parts, class } => Para::new(node, parts, *class, &page.regions),
            _ => None,
        })
        .collect();
    // List depths: the number of item margins up to a paragraph's (the
    // depth LaTeX gives is off by one around the paragraphs that end
    // when a list starts or ends).
    let mut margins: Vec<f64> = paras
        .iter()
        .flatten()
        .filter(|p| !p.label.is_empty() || p.label_pic.is_some())
        .map(|p| p.margin)
        .collect();
    margins.sort_by(f64::total_cmp);
    margins.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    for p in paras.iter_mut().flatten() {
        if p.margin > 0.5 {
            p.depth = margins.iter().filter(|m| **m <= p.margin + 0.5).count();
        }
    }
    // Pictures as labels: list bullets.
    let mut bullets: HashMap<usize, (String, [f64; 4])> = HashMap::new();
    for p in paras.iter().flatten() {
        if let (Some((id, _)), true) = (p.label_pic, p.label.is_empty())
            && let Some((name, data, b)) = region_picture(&mut svg, page, num, id)
        {
            pictures.push((name.clone(), data));
            bullets.insert(id, (name, b));
        }
        // What else a label draws goes with it (a ball behind a number).
        if let Some(n) = p.label_node {
            let _ = cut_group(&mut svg, n.id);
        }
    }
    let mut group: Vec<Para> = Vec::new();
    for (k, b) in bs.iter().enumerate() {
        if matches!(b, Block::Loose { .. }) && !group.is_empty() {
            shapes.push_str(&text_frame(&group, styles, &bullets));
            group.clear();
        }
        match b {
            Block::Region(n) => {
                if n.role == "navigation" {
                    let _ = cut_group(&mut svg, n.id);
                    continue;
                }
                let Some((name, data, b)) = region_picture(&mut svg, page, num, n.id) else {
                    continue;
                };
                let alt: String = n
                    .runs()
                    .iter()
                    .map(|r| r.text.as_str())
                    .collect::<Vec<_>>()
                    .join("");
                let _ = writeln!(
                    shapes,
                    "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"image/svg+xml\"/><svg:title>{}</svg:title></draw:frame>",
                    pt(b[0]),
                    pt(b[1]),
                    pt(b[2] - b[0]),
                    pt(b[3] - b[1]),
                    escape(&alt)
                );
                pictures.push((name, data));
            }
            Block::Image(i) => {
                let name = styles.picture(&i.data, i.ext);
                let _ = writeln!(
                    shapes,
                    "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>",
                    pt(i.x),
                    pt(i.y),
                    pt(i.width),
                    pt(i.height)
                );
            }
            Block::Para { .. } => {
                let Some(p) = paras[k].take() else {
                    continue;
                };
                if group.last().is_some_and(|last| !last.continued_by(&p)) {
                    shapes.push_str(&text_frame(&group, styles, &bullets));
                    group.clear();
                }
                group.push(p);
            }
            Block::Loose { runs, class } => {
                let parts: Vec<Part> = runs.iter().map(|r| Part::Run(r)).collect();
                for line in lines(&parts) {
                    shapes.push_str(&loose_line(&line, *class, styles));
                }
            }
        }
    }
    if !group.is_empty() {
        shapes.push_str(&text_frame(&group, styles, &bullets));
    }
    let mut xml = String::new();
    if draws(&svg) {
        let name = format!("Pictures/s{num}.svg");
        let _ = writeln!(
            xml,
            "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"0pt\" svg:y=\"0pt\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"image/svg+xml\"/></draw:frame>",
            pt(page.width),
            pt(page.height)
        );
        pictures.insert(0, (name, svg.into_bytes()));
    }
    xml.push_str(&shapes);
    Slide { xml, pictures }
}

/// The attributes that give a text frame its style (and class).
fn frame_style(class: Option<&str>) -> String {
    match class {
        Some(c) => format!("presentation:style-name=\"prText\" presentation:class=\"{c}\""),
        None => "draw:style-name=\"grText\"".into(),
    }
}

/// The spans of a line, raised relative to its baseline, and the
/// line's ascent and descent; tabs (before runs after pictures) are at
/// their runs' positions from `left`, added to `tabs`.
fn spans(line: &Line, left: f64, styles: &mut Styles, tabs: &mut Vec<f64>) -> (String, f64, f64) {
    let y = line.y();
    let mut out = String::new();
    let (mut ascent, mut descent) = (0.0f64, 0.0f64);
    let mut prev: Option<&Run> = None;
    for &(r, tab) in &line.runs {
        let face = styles.fonts.get(&r.font);
        ascent = ascent.max(face.ascent * r.size);
        descent = descent.max(face.descent * r.size);
        let props = text_props(face, r.size, r.color, y - r.y);
        let style = styles.text.get(props);
        let mut text = r.text.clone();
        let gap = prev.map_or(0.0, |p| (r.x0 - p.x1) / r.size.max(p.size));
        // A space between words; a wider skip is a tab to the run.
        let tab = tab || gap > 0.6;
        if let Some(p) = prev
            && !tab
            && gap > 0.15
            && !p.text.ends_with(' ')
            && !text.starts_with(' ')
        {
            text.insert(0, ' ');
        }
        if tab {
            tabs.push(r.x0 - left);
            out.push_str("<text:tab/>");
            text = text.trim_start().to_owned();
        }
        let _ = write!(
            out,
            "<text:span text:style-name=\"{style}\">{}</text:span>",
            text_content(&text)
        );
        prev = Some(r);
    }
    (out, ascent, descent)
}

fn tab_stops(tabs: &[f64]) -> String {
    if tabs.is_empty() {
        return String::new();
    }
    let mut t: Vec<f64> = tabs.to_vec();
    t.sort_by(f64::total_cmp);
    t.dedup_by(|a, b| (*a - *b).abs() < 0.1);
    let mut s = String::from("<style:tab-stops>");
    for x in t {
        let _ = write!(s, "<style:tab-stop style:position=\"{}\"/>", pt(x));
    }
    s.push_str("</style:tab-stops>");
    s
}

/// A paragraph ready for a text frame.
struct Para<'a> {
    node: &'a Node,
    lines: Vec<Line<'a>>,
    class: Option<&'static str>,
    /// The list depth (0 outside lists).
    depth: usize,
    /// LaTeX's `\@totalleftmargin`.
    margin: f64,
    /// The runs of the item label, taken out of the first line.
    label: Vec<&'a Run>,
    /// A picture as the label (beamer's balls): its sequence and box.
    label_pic: Option<(usize, [f64; 4])>,
    /// The label's sequence, if LaTeX marked it.
    label_node: Option<&'a Node>,
    /// The left and right edges of the box TeX set the lines in.
    l: f64,
    r: f64,
}

impl<'a> Para<'a> {
    fn new(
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
        // The label LaTeX marked: its text, or its picture.
        if let Some(Part::Label(n)) = parts.iter().find(|p| !matches!(p, Part::Hole(None))) {
            label = n.runs().into_iter().filter(|r| r.taken).collect();
            if label.is_empty() {
                label_pic = regions.iter().find(|r| r.0 == n.id).copied();
            }
        } else if margin > 0.5 {
            // A picture before the text, left of the box.
            for p in parts {
                match p {
                    Part::Run(_) | Part::Label(_) => break,
                    Part::Hole(Some(id)) => {
                        if let Some(&(_, b)) = regions.iter().find(|r| r.0 == *id)
                            && b[2] <= l + 0.3
                        {
                            label_pic = Some((*id, b));
                            break;
                        }
                    }
                    Part::Hole(None) => {}
                }
            }
        }
        if lines.is_empty() {
            return None;
        }
        let label_node = parts.iter().find_map(|p| match p {
            Part::Label(n) => Some(*n),
            _ => None,
        });
        Some(Para {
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
        })
    }

    fn first_y(&self) -> f64 {
        self.lines[0].y()
    }

    fn last_y(&self) -> f64 {
        self.lines.last().map_or(0.0, Line::y)
    }

    /// The left edge of what the paragraph shows.
    fn left(&self) -> f64 {
        let x = self.l.min(self.lines[0].x0());
        let x = self.label_pic.map_or(x, |(_, b)| x.min(b[0] - 0.5));
        self.label.first().map_or(x, |r| x.min(r.x0))
    }

    /// Whether `next` continues this paragraph's text frame: the same
    /// class, below, in the same column.
    fn continued_by(&self, next: &Para) -> bool {
        self.class == next.class
            && next.first_y() > self.last_y() + 0.1
            && self.l.max(next.l) < self.r.min(next.r) - 1.0
    }
}

/// A list level's style for its first label.
fn list_level(
    level: usize,
    label: &[&Run],
    indent: f64,
    width: f64,
    text_size: f64,
    styles: &mut Styles,
) -> String {
    let text: String = label.iter().map(|r| r.text.as_str()).collect::<String>();
    let text = text.trim();
    let props = format!(
        "<style:list-level-properties text:space-before=\"{}\" text:min-label-width=\"{}\"/>",
        pt(indent.max(0.0)),
        pt(width.max(0.0))
    );
    let Some(run) = label.first() else {
        return format!(
            "<text:list-level-style-bullet text:level=\"{level}\" text:bullet-char=\"\u{2022}\">{props}</text:list-level-style-bullet>"
        );
    };
    let face = styles.fonts.get(&run.font);
    let tprops = format!(
        "<style:text-properties style:font-name=\"{}\" fo:color=\"{}\" fo:font-size=\"{}%\"/>",
        escape(&face.decl),
        crate::styles::hex(run.color),
        (run.size / text_size.max(1e-6) * 100.0).round()
    );
    // Numbers: `1.`, `a)`, `(iv)`, ...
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
        Some((f, start)) if !suffix.is_empty() || !prefix.is_empty() || f == "1" => format!(
            "<text:list-level-style-number text:level=\"{level}\" style:num-format=\"{f}\" style:num-prefix=\"{}\" style:num-suffix=\"{}\" text:start-value=\"{start}\">{props}{tprops}</text:list-level-style-number>",
            escape(prefix),
            escape(suffix)
        ),
        _ => {
            let c = text.chars().next().unwrap_or('\u{2022}');
            format!(
                "<text:list-level-style-bullet text:level=\"{level}\" text:bullet-char=\"{}\">{props}{tprops}</text:list-level-style-bullet>",
                escape(&c.to_string())
            )
        }
    }
}

/// What kind of label a label is: its number format, or its bullet.
fn label_kind(label: &[&Run]) -> String {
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

fn roman(s: &str) -> u32 {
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

/// Paragraphs as one text frame: each in the box TeX set it in, its
/// lines broken where TeX broke them, list items as lists.
fn text_frame(
    paras: &[Para],
    styles: &mut Styles,
    bullets: &HashMap<usize, (String, [f64; 4])>,
) -> String {
    let Some(p0) = paras.first() else {
        return String::new();
    };
    let left = paras.iter().map(Para::left).fold(f64::MAX, f64::min);
    let right = paras.iter().map(|p| p.r).fold(f64::MIN, f64::max);
    // The lists: paragraphs in lists, a new one where a top-level label
    // changes kind (an itemize after an enumerate).
    let mut segment = vec![0usize; paras.len()];
    let mut seg = 0;
    let mut kind: Option<String> = None;
    for (k, p) in paras.iter().enumerate() {
        if p.depth == 0 {
            if kind.take().is_some() {
                seg += 1;
            }
        } else if p.depth == 1 && (!p.label.is_empty() || p.label_pic.is_some()) {
            let key = if p.label.is_empty() {
                "picture".into()
            } else {
                label_kind(&p.label)
            };
            if kind.as_ref().is_some_and(|k| *k != key) {
                seg += 1;
            }
            kind = Some(key);
        }
        segment[k] = seg;
    }
    // Each list's style: a level for each depth, from its first label.
    let mut list_styles = Vec::new();
    for s in 0..=seg {
        let members: Vec<&Para> = paras
            .iter()
            .zip(&segment)
            .filter(|(p, k)| **k == s && p.depth > 0)
            .map(|(p, _)| p)
            .collect();
        let max_depth = members.iter().map(|p| p.depth).max().unwrap_or(0);
        if max_depth == 0 {
            list_styles.push(None);
            continue;
        }
        let mut levels = String::new();
        for d in 1..=max_depth {
            let p = members
                .iter()
                .find(|p| p.depth == d && (!p.label.is_empty() || p.label_pic.is_some()));
            if let Some(p) = p
                && p.label.is_empty()
                && let Some((id, _)) = p.label_pic
                && let Some((name, b)) = bullets.get(&id)
            {
                let _ = write!(
                    levels,
                    "<text:list-level-style-image text:level=\"{d}\" xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"><style:list-level-properties text:space-before=\"{}\" text:min-label-width=\"{}\" fo:width=\"{}\" fo:height=\"{}\" style:vertical-pos=\"middle\" style:vertical-rel=\"line\"/></text:list-level-style-image>",
                    pt((b[0] - left).max(0.0)),
                    pt((p.l - b[0]).max(0.0)),
                    pt(b[2] - b[0]),
                    pt(b[3] - b[1])
                );
                continue;
            }
            let (label, indent, width, size) = match p {
                Some(p) => (
                    p.label.as_slice(),
                    p.label[0].x0 - left,
                    p.l - p.label[0].x0,
                    p.lines[0].runs[0].0.size,
                ),
                None => (&[][..], 0.0, 0.0, 10.0),
            };
            levels.push_str(&list_level(d, label, indent, width, size, styles));
        }
        list_styles.push(Some(styles.lists.get(levels)));
    }
    let mut current = usize::MAX;
    let mut out = String::new();
    let mut open = 0;
    let mut cursor: Option<f64> = None;
    let mut top = 0.0;
    let mut bottom = 0.0;
    for (k, p) in paras.iter().enumerate() {
        let list_style = &list_styles[segment[k]];
        let n = p.lines.len();
        let h = if n > 1 {
            (p.last_y() - p.first_y()) / (n - 1) as f64
        } else {
            p.node
                .num("B")
                .filter(|b| *b > 0.0)
                .unwrap_or(p.lines[0].runs[0].0.size * 1.2)
        };
        let list = p.depth > 0 && list_styles[segment[k]].is_some();
        let tab_origin = if list { p.l } else { left };
        let mut tabs = Vec::new();
        let mut text = String::new();
        let (mut a0, mut line_h) = (0.0f64, h);
        for (k, line) in p.lines.iter().enumerate() {
            let (s, _, desc) = spans(line, tab_origin, styles, &mut tabs);
            if k == 0 {
                // Where the paragraph's first baseline is in its line.
                a0 = h - desc;
                line_h = h;
            }
            if k > 0 {
                text.push_str("<text:line-break/>");
            }
            text.push_str(&s);
        }
        let align = p.node.mark.prop("A").unwrap_or("j");
        let text_align = match align {
            "c" => "center",
            "r" => "end",
            "l" => "start",
            _ => "justify",
        };
        let (margin, indent) = if list {
            (0.0, 0.0)
        } else if matches!(align, "j" | "l") {
            (p.l - left, p.lines[0].x0() - p.l)
        } else {
            (p.l - left, 0.0)
        };
        let line_top = p.first_y() - a0;
        let space = match cursor {
            None => {
                top = line_top;
                0.0
            }
            Some(c) => (line_top - c).max(0.0),
        };
        let end = line_top + n as f64 * line_h;
        cursor = Some(end);
        bottom = end;
        let pstyle = styles.para.get(format!(
            "<style:paragraph-properties fo:margin-top=\"{}\" fo:margin-bottom=\"0pt\" fo:margin-left=\"{}\" fo:margin-right=\"0pt\" fo:text-indent=\"{}\" fo:line-height=\"{}\" fo:text-align=\"{text_align}\">{}</style:paragraph-properties>",
            pt(space),
            pt(margin),
            pt(indent),
            pt(h),
            tab_stops(&tabs)
        ));
        let para_xml = format!("<text:p text:style-name=\"{pstyle}\">{text}</text:p>");
        let d = if list { p.depth } else { 0 };
        if segment[k] != current {
            while open > 0 {
                out.push_str("</text:list-item></text:list>");
                open -= 1;
            }
            current = segment[k];
        }
        while open > d {
            out.push_str("</text:list-item></text:list>");
            open -= 1;
        }
        if d > 0 && open == d && (!p.label.is_empty() || p.label_pic.is_some()) {
            out.push_str("</text:list-item><text:list-item>");
        }
        while open < d {
            match (list_style, open) {
                (Some(ls), 0) => {
                    let _ = write!(out, "<text:list text:style-name=\"{ls}\"><text:list-item>");
                }
                _ => out.push_str("<text:list><text:list-item>"),
            }
            open += 1;
        }
        out.push_str(&para_xml);
    }
    while open > 0 {
        out.push_str("</text:list-item></text:list>");
        open -= 1;
    }
    format!(
        "<draw:frame {} draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:text-box>{out}</draw:text-box></draw:frame>\n",
        frame_style(p0.class),
        pt(left),
        pt(top),
        pt(right - left),
        pt(bottom - top)
    )
}

/// A line of text outside paragraphs, in a frame of its own.
fn loose_line(line: &Line, class: Option<&str>, styles: &mut Styles) -> String {
    let mut tabs = Vec::new();
    let (s, ascent, descent) = spans(line, line.x0(), styles, &mut tabs);
    let pstyle = styles.para.get(format!(
        "<style:paragraph-properties fo:margin-top=\"0pt\" fo:margin-bottom=\"0pt\" fo:margin-left=\"0pt\" fo:margin-right=\"0pt\" fo:text-indent=\"0pt\" fo:line-height=\"100%\">{}</style:paragraph-properties>",
        tab_stops(&tabs)
    ));
    let width = (line.x1() - line.x0()) * 1.02 + 1.0;
    format!(
        "<draw:frame {} draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:text-box><text:p text:style-name=\"{pstyle}\">{s}</text:p></draw:text-box></draw:frame>\n",
        frame_style(class),
        pt(line.x0()),
        pt(line.y() - ascent),
        pt(width),
        pt(ascent + descent)
    )
}

/// The group of marked-content sequence `id`, cut from `svg`, as a
/// picture file of its own: its name, data and box (with a margin).
fn region_picture(
    svg: &mut String,
    page: &retex_svg::Page,
    num: usize,
    id: usize,
) -> Option<(String, Vec<u8>, [f64; 4])> {
    let group = cut_group(svg, id)?;
    let &(_, bbox) = page.regions.iter().find(|r| r.0 == id)?;
    let name = format!("Pictures/s{num}-{id}.svg");
    let pad = 0.5;
    let (x, y, w, h) = (
        bbox[0] - pad,
        bbox[1] - pad,
        bbox[2] - bbox[0] + 2.0 * pad,
        bbox[3] - bbox[1] + 2.0 * pad,
    );
    let defs = defs_of(svg);
    let f = page.flip;
    let doc = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         version=\"1.1\" width=\"{w:.3}pt\" height=\"{h:.3}pt\" viewBox=\"{x:.3} {y:.3} {w:.3} {h:.3}\">\n\
         <defs>{defs}</defs>\n<g transform=\"matrix({} {} {} {} {} {})\">\n{group}</g>\n</svg>\n",
        f[0], f[1], f[2], f[3], f[4], f[5]
    );
    Some((name, doc.into_bytes(), [x, y, x + w, y + h]))
}

/// Removes the group of marked-content sequence `id` from `svg`; returns
/// its content.
fn cut_group(svg: &mut String, id: usize) -> Option<String> {
    let open = format!("<g id=\"mark{id}\">\n");
    let start = svg.find(&open)?;
    let body = start + open.len();
    let mut depth = 1;
    let mut i = body;
    let bytes = svg.as_bytes();
    while i < bytes.len() {
        if bytes[i..].starts_with(b"</g>") {
            depth -= 1;
            if depth == 0 {
                let inner = svg[body..i].to_owned();
                svg.replace_range(start..i + 4, "");
                return Some(inner);
            }
            i += 4;
        } else if bytes[i..].starts_with(b"<g ") || bytes[i..].starts_with(b"<g>") {
            depth += 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    None
}

fn defs_of(svg: &str) -> &str {
    let Some(a) = svg.find("<defs>") else {
        return "";
    };
    let b = svg[a..].find("</defs>").map_or(svg.len(), |b| a + b);
    &svg[a + 6..b]
}

/// Whether an SVG page draws anything.
fn draws(svg: &str) -> bool {
    let body = svg.split("</defs>").nth(1).unwrap_or(svg);
    ["<path", "<use", "<rect", "<image", "<text"]
        .iter()
        .any(|t| body.contains(t))
}
