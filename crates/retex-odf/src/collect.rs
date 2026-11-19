//! What the pages contain: their text and the structure marked by the
//! support code, as a tree of marked-content sequences per page.

use std::collections::HashSet;

use retex_svg::{Hooks, Mark, TextRun};

use crate::styles::Fonts;

/// A run of text on a page.
#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    /// Where each character starts.
    pub char_x: Vec<f64>,
    pub x0: f64,
    pub x1: f64,
    /// The baseline.
    pub y: f64,
    pub size: f64,
    pub font: String,
    pub color: [f64; 3],
    /// Whether the run is text in the slide (not drawn in a picture).
    pub taken: bool,
    /// Whether a line of a paragraph ends after the run, and whether at a
    /// hyphenation (its hyphen is not text).
    pub eol: bool,
    pub hyphen: bool,
}

/// A marked-content sequence.
#[derive(Debug, Default)]
pub struct Node {
    pub id: usize,
    /// The support code's role (`p`, `title`, `mathd`, ...); empty for
    /// other sequences.
    pub role: String,
    pub mark: Mark,
    /// The origin at the start and at the end.
    pub start: (f64, f64),
    pub end: (f64, f64),
    pub items: Vec<Item>,
    /// Whether a line of a paragraph ends after the sequence (a formula
    /// drawn as a picture).
    pub eol: bool,
}

#[derive(Debug)]
pub enum Item {
    Run(Run),
    Node(Node),
    Image(Picture),
}

/// An image placed upright.
#[derive(Debug)]
pub struct Picture {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The image file's data and extension.
    pub data: Vec<u8>,
    pub ext: &'static str,
}

impl Node {
    /// The runs of the node and of its descendants, in order.
    pub fn runs(&self) -> Vec<&Run> {
        let mut out = Vec::new();
        self.each_run(&mut |r| out.push(r));
        out
    }

    fn each_run<'a>(&'a self, f: &mut dyn FnMut(&'a Run)) {
        for i in &self.items {
            match i {
                Item::Run(r) => f(r),
                Item::Node(n) => n.each_run(f),
                Item::Image(_) => {}
            }
        }
    }

    /// Notes that a line of a paragraph ends after the node's content:
    /// on its last run, or on its last sequence drawn as a picture.
    fn end_line(&mut self, hyphen: bool) {
        match self.items.last_mut() {
            Some(Item::Run(r)) => {
                r.eol = true;
                r.hyphen = hyphen;
            }
            Some(Item::Node(n)) => {
                n.eol |= CAPTURED.contains(&n.role.as_str());
                n.end_line(hyphen);
            }
            _ => {}
        }
    }

    /// The numeric property `key` of the node's mark.
    pub fn num(&self, key: &str) -> Option<f64> {
        self.mark.prop(key)?.parse().ok()
    }

    /// Calls `f` on the node and on each of its descendants.
    pub fn each_node<'a>(&'a self, f: &mut dyn FnMut(&'a Node)) {
        f(self);
        for i in &self.items {
            if let Item::Node(n) = i {
                n.each_node(f);
            }
        }
    }

    /// Whether the node or a descendant has role `role`.
    #[allow(dead_code)]
    pub fn contains(&self, role: &str) -> bool {
        self.role == role
            || self.items.iter().any(|i| match i {
                Item::Node(n) => n.contains(role),
                _ => false,
            })
    }
}

impl Node {
    /// The tree, for `RETEX_ODF_DEBUG`.
    pub fn dump(&self, depth: usize, out: &mut String) {
        use std::fmt::Write as _;
        let pad = "  ".repeat(depth);
        let _ = writeln!(
            out,
            "{pad}[{} {}] {:.2},{:.2} -> {:.2},{:.2} {:?}",
            self.id, self.role, self.start.0, self.start.1, self.end.0, self.end.1, self.mark.props
        );
        for i in &self.items {
            match i {
                Item::Run(r) => {
                    let _ = writeln!(
                        out,
                        "{pad}  {:?} {:.2}..{:.2} @{:.2} {} {:.2}{}",
                        r.text,
                        r.x0,
                        r.x1,
                        r.y,
                        r.font,
                        r.size,
                        if r.taken { "" } else { " (drawn)" }
                    );
                }
                Item::Node(n) => n.dump(depth + 1, out),
                Item::Image(p) => {
                    let _ = writeln!(
                        out,
                        "{pad}  image {:.2},{:.2} {:.2}x{:.2}",
                        p.x, p.y, p.width, p.height
                    );
                }
            }
        }
    }
}

/// A page.
#[derive(Debug, Default)]
pub struct PageData {
    pub root: Node,
    /// beamer's frame (counted by the support code) and the page of a
    /// frame with frame breaks.
    pub frame: Option<(i64, i64)>,
    /// The page's annotations.
    pub annotations: Vec<retex_svg::Annotation>,
    /// beamer's notes of the slide.
    pub notes: Vec<String>,
    /// LaTeX's text block (`[x, y, width, height]`), and the language
    /// (`\languagename`).
    pub text_block: Option<[f64; 4]>,
    pub language: Option<String>,
}

/// Roles whose content is drawn in its own picture (for `math`, what
/// does not stay text).
pub const CAPTURED: &[&str] = &["math", "mathc", "mathd", "navigation", "picture", "label"];

/// Roles whose text stays drawn (the theme's parts, built mathematics).
const DRAWN: &[&str] = &[
    "header",
    "footer",
    "sidebar",
    "navigation",
    "background",
    "mathc",
    "mathd",
    "picture",
];

/// A first look at the pages: the formulas (`math` sequences) with text
/// in fonts that cannot be embedded, drawn as pictures.
pub struct Probe<'a> {
    pub fonts: Fonts<'a>,
    /// The open sequences: id and whether `math`.
    stack: Vec<(usize, bool)>,
    pub pictures: HashSet<usize>,
}

impl<'a> Probe<'a> {
    pub fn new(fonts: Fonts<'a>) -> Probe<'a> {
        Probe {
            fonts,
            stack: Vec::new(),
            pictures: HashSet::new(),
        }
    }
}

impl Hooks for Probe<'_> {
    fn begin(&mut self, id: usize, mark: &Mark, _at: (f64, f64)) -> bool {
        self.stack
            .push((id, mark.tag == "ODF" && mark.prop("R") == Some("math")));
        false
    }

    fn end(&mut self, _id: usize, _at: (f64, f64)) {
        self.stack.pop();
    }

    fn text(&mut self, run: &TextRun) -> bool {
        if let Some(&(id, _)) = self.stack.iter().rev().find(|m| m.1)
            && self.fonts.get(run.font).file.is_none()
        {
            self.pictures.insert(id);
        }
        false
    }
}

pub struct Collector {
    pub pages: Vec<PageData>,
    /// The open sequences of the page, the outermost first.
    stack: Vec<Node>,
    /// The formulas drawn as pictures (see [`Probe`]).
    pictures: HashSet<usize>,
    /// The page's size.
    size: (f64, f64),
    /// Whether for the text front end: floats are drawn in groups of
    /// their own (for what they draw outside pictures: rules, boxes),
    /// tabulars are tables.
    text: bool,
}

impl Collector {
    pub fn new(pictures: HashSet<usize>, text: bool) -> Collector {
        Collector {
            pages: Vec::new(),
            stack: Vec::new(),
            pictures,
            size: (0.0, 0.0),
            text,
        }
    }

    /// Closes the open sequences of the page.
    pub fn finish_page(&mut self) {
        while self.stack.len() > 1 {
            self.pop((0.0, 0.0));
        }
        if let (Some(root), Some(page)) = (self.stack.pop(), self.pages.last_mut()) {
            page.root = root;
        }
    }

    fn pop(&mut self, at: (f64, f64)) {
        if self.stack.len() < 2 {
            return;
        }
        let mut n = self.stack.pop().expect("checked");
        n.end = at;
        if let Some(parent) = self.stack.last_mut() {
            parent.items.push(Item::Node(n));
        }
    }
}

impl Hooks for Collector {
    fn start_page(&mut self, _number: usize, width: f64, height: f64) {
        self.size = (width, height);
        self.finish_page();
        self.pages.push(PageData::default());
        self.stack.push(Node::default());
    }

    fn begin(&mut self, id: usize, mark: &Mark, at: (f64, f64)) -> bool {
        let role = if mark.tag == "ODF" {
            mark.prop("R").unwrap_or_default().to_owned()
        } else if mark.tag == "Included"
            && !self
                .stack
                .iter()
                .any(|n| CAPTURED.contains(&n.role.as_str()) || DRAWN.contains(&n.role.as_str()))
        {
            // An included PDF page (a figure) is a picture, its text
            // drawn in it, unless a part around it is drawn already.
            "picture".to_owned()
        } else {
            String::new()
        };
        let role = if self.text && role == "mathc" && mark.prop("Table").is_some() {
            "table".to_owned()
        } else {
            role
        };
        let captured = CAPTURED.contains(&role.as_str())
            || (self.text && (role == "float" || role == "table"));
        self.stack.push(Node {
            id,
            role,
            mark: mark.clone(),
            start: at,
            end: at,
            items: Vec::new(),
            eol: false,
        });
        captured
    }

    fn end(&mut self, _id: usize, at: (f64, f64)) {
        self.pop(at);
    }

    fn point(&mut self, mark: &Mark, at: (f64, f64)) {
        if mark.tag != "ODF" {
            return;
        }
        // A label, or an anchor of hyperref's: a node of its own, where it
        // is.
        if matches!(mark.prop("R"), Some("label" | "anchor")) {
            if let Some(top) = self.stack.last_mut() {
                top.items.push(Item::Node(Node {
                    id: usize::MAX,
                    role: "bookmark".into(),
                    mark: mark.clone(),
                    start: at,
                    end: at,
                    ..Node::default()
                }));
            }
            return;
        }
        if let Some(r @ ("eol" | "hyphen")) = mark.prop("R") {
            if let Some(top) = self.stack.last_mut() {
                top.end_line(r == "hyphen");
            }
            return;
        }
        if mark.prop("R") == Some("note")
            && let (Some(t), Some(page)) = (mark.prop("T"), self.pages.last_mut())
        {
            page.notes.push(t.to_owned());
            return;
        }
        let num = |k| mark.prop(k).and_then(|v| v.parse::<f64>().ok());
        if let (Some(x), Some(y), Some(w), Some(h), Some(page)) = (
            num("TL"),
            num("TT"),
            num("TW"),
            num("TH"),
            self.pages.last_mut(),
        ) {
            page.text_block = Some([at.0 + x, at.1 + y, w, h]);
            page.language = mark.prop("Lang").map(str::to_owned);
        }
        if let (Some(f), Some(page)) = (num("Frame"), self.pages.last_mut()) {
            page.frame = Some((f as i64, num("Part").unwrap_or(0.0) as i64));
        }
    }

    fn wants_images(&self) -> bool {
        true
    }

    fn annotation(&mut self, a: &retex_svg::Annotation) {
        if let Some(page) = self.pages.last_mut() {
            page.annotations.push(a.clone());
        }
    }

    fn image(&mut self, image: &retex_svg::Image) -> bool {
        let drawn = self.stack.iter().any(|n| DRAWN.contains(&n.role.as_str()));
        if drawn || image.alpha < 1.0 {
            return false;
        }
        let Some((data, ext)) = decode_uri(image.uri) else {
            return false;
        };
        let Some(top) = self.stack.last_mut() else {
            return false;
        };
        top.items.push(Item::Image(Picture {
            x: image.x,
            y: image.y,
            width: image.width,
            height: image.height,
            data,
            ext,
        }));
        true
    }

    fn text(&mut self, run: &TextRun) -> bool {
        let upright = (run.start.1 - run.end.1).abs() < 0.01 && run.end.0 > run.start.0;
        let drawn = self.stack.iter().any(|n| DRAWN.contains(&n.role.as_str()));
        // Mathematics stays text only in fonts that can be embedded.
        let picture = self
            .stack
            .iter()
            .rev()
            .find(|n| n.role == "math")
            .is_some_and(|n| self.pictures.contains(&n.id));
        // Text off the page is hidden (beamer's covered overlays).
        let (w, h) = self.size;
        let on_page =
            run.start.0 < w && run.end.0 > 0.0 && run.start.1 > 0.0 && run.start.1 < h + run.size;
        // Upright, opaque text only: the rest stays in the picture.
        let taken = on_page
            && run.visible
            && upright
            && run.alpha >= 1.0
            && !run.text.trim().is_empty()
            && !drawn
            && !picture;
        // Hidden text is neither text nor drawn.
        if !on_page {
            return true;
        }
        if let Some(top) = self.stack.last_mut() {
            top.items.push(Item::Run(Run {
                text: run.text.clone(),
                char_x: run.char_x.to_vec(),
                x0: run.start.0,
                x1: run.end.0,
                y: run.start.1,
                size: run.size,
                font: run.font.to_owned(),
                color: run.color,
                taken,
                eol: false,
                hyphen: false,
            }));
        }
        taken
    }
}

/// The data of a `data:image/png;base64,` or `image/jpeg` URI.
fn decode_uri(uri: &str) -> Option<(Vec<u8>, &'static str)> {
    let (head, b64) = uri.split_once(";base64,")?;
    let ext = match head {
        "data:image/png" => "png",
        "data:image/jpeg" => "jpg",
        _ => return None,
    };
    let mut out = Vec::with_capacity(b64.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in b64.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some((out, ext))
}

#[cfg(test)]
mod tests {
    #[test]
    fn data_uris() {
        let (d, e) = super::decode_uri("data:image/png;base64,iVBORw0KGgo=").unwrap();
        assert_eq!(e, "png");
        assert_eq!(d, b"\x89PNG\r\n\x1a\n");
        assert!(super::decode_uri("data:image/gif;base64,AAAA").is_none());
    }
}
