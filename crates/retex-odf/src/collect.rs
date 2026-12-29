//! What the pages contain: their text and the structure marked by the
//! support code, as a tree of marked-content sequences per page.

use std::collections::{BTreeSet, HashSet};

use retex_flow::math::symbol;
use retex_svg::{Hooks, Mark, TextRun};

use crate::bidi;
use crate::styles::Fonts;

/// A run of text on a page.
#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    /// Where each character starts.
    pub char_x: Vec<f64>,
    /// Where the middle of each character is on the page, if the run is
    /// not where its characters are (see [`crate::bidi`]).
    pub page_x: Vec<f64>,
    /// The character code of each character (see [`TextRun::codes`]).
    pub codes: Vec<u32>,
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
    /// hyphenation (its hyphen is not text) or in a word without one (a
    /// URL's).
    pub eol: bool,
    pub hyphen: bool,
    pub join: bool,
    /// Whether the run's lowercase letters are small capitals (see
    /// [`glyph_forms`]).
    pub small_caps: bool,
    /// Whether it is written from right to left.
    pub rtl: bool,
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
    /// The alternative text that the document gives for an image in it.
    pub alt: Option<String>,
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
    /// The alternative text that the document gives.
    pub alt: Option<String>,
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
    fn end_line(&mut self, how: &str) {
        match self.items.last_mut() {
            Some(Item::Run(r)) => {
                r.eol = true;
                r.hyphen = how == "hyphen";
                r.join = how == "join";
            }
            Some(Item::Node(n)) => {
                n.eol |= CAPTURED.contains(&n.role.as_str());
                n.end_line(how);
            }
            _ => {}
        }
    }

    /// Puts the space `c` after the node's last run, if text ends it.
    fn end_word(&mut self, c: char) -> bool {
        match self.items.last_mut() {
            Some(Item::Run(r)) => {
                if !r.text.ends_with(char::is_whitespace) {
                    r.text.push(c);
                    r.char_x.push(r.x1);
                    r.codes.push(u32::MAX);
                }
                true
            }
            Some(Item::Node(n))
                if !CAPTURED.contains(&n.role.as_str()) && !DRAWN.contains(&n.role.as_str()) =>
            {
                n.end_word(c)
            }
            _ => false,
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
    /// Whether LaTeX sets it in two columns (`twocolumn`).
    pub two_column: bool,
    /// The page's number, as it is printed.
    pub number: Option<String>,
    /// LaTeX's text block (`[x, y, width, height]`), and the language
    /// (`\languagename`).
    pub text_block: Option<[f64; 4]>,
    pub language: Option<String>,
    /// The natural height of the page's material where a forced break
    /// (`\newpage`, `\clearpage`) ended it.
    pub forced: Option<f64>,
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
    /// The alternative text given for the next image.
    alt: Option<String>,
    /// For the text front end: the text that is turned or mirrored on the
    /// page, and the number of its page.
    pub turned: Vec<(usize, String)>,
    /// For the text front end: the fonts with glyphs of unknown characters.
    pub unknown: BTreeSet<String>,
    /// How many places of notes without a mark there are so far.
    note_points: usize,
    /// Where the last run, if turned, ends on the page, and its place in
    /// the text.
    turned_end: Option<((f64, f64), (f64, f64))>,
    /// A space that TeX has before the next run.
    space: Option<char>,
}

impl Collector {
    pub fn new(pictures: HashSet<usize>, text: bool) -> Collector {
        Collector {
            pages: Vec::new(),
            stack: Vec::new(),
            pictures,
            size: (0.0, 0.0),
            text,
            alt: None,
            turned: Vec::new(),
            unknown: BTreeSet::new(),
            note_points: 0,
            turned_end: None,
            space: None,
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

/// The character of a glyph whose character the file does not say.
const UNKNOWN: char = retex_svg::UNKNOWN;

impl Collector {
    /// The text of `run`, its places and codes, with the characters of the
    /// glyphs of fonts of symbols (for the text front end), without the
    /// glyphs of unknown characters; none if nothing is left.
    fn with_characters(&mut self, run: &TextRun) -> Option<(String, Vec<f64>, Vec<u32>)> {
        // (Those in pictures are drawn.)
        let drawn = |n: &Node| {
            CAPTURED.contains(&n.role.as_str())
                || DRAWN.contains(&n.role.as_str())
                || self.pictures.contains(&n.id)
        };
        let lost = self.text && run.visible && !self.stack.iter().any(drawn);
        let mut out = (String::new(), Vec::new(), Vec::new());
        for ((c, x), code) in run.text.chars().zip(run.char_x).zip(run.codes) {
            let c = match symbol(run.font, *code).filter(|_| self.text) {
                Some(s) => s,
                None if c == UNKNOWN => {
                    if lost {
                        self.unknown.insert(run.font.to_owned());
                    }
                    continue;
                }
                None => c,
            };
            out.0.push(c);
            out.1.push(*x);
            out.2.push(*code);
        }
        (!out.0.is_empty()).then_some(out)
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
        let alt = (role == "picture").then(|| self.alt.take()).flatten();
        self.stack.push(Node {
            id,
            role,
            mark: mark.clone(),
            start: at,
            end: at,
            items: Vec::new(),
            eol: false,
            alt,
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
        // The place of a note whose text prints no mark.
        if mark.prop("R") == Some("notemark") {
            self.note_points += 1;
            if let Some(top) = self.stack.last_mut() {
                top.items.push(Item::Node(Node {
                    id: usize::MAX - self.note_points,
                    role: "notemark".into(),
                    mark: mark.clone(),
                    start: at,
                    end: at,
                    ..Node::default()
                }));
            }
            return;
        }
        // The alternative text of the image that follows.
        if mark.prop("R") == Some("alt") {
            let alt = Some(mark.prop("K").unwrap_or_default().to_owned());
            // (In a picture, such as an image in an `\fbox`: its own.)
            match self.stack.iter_mut().find(|n| n.role == "picture") {
                Some(n) => n.alt = n.alt.take().or(alt),
                None => self.alt = alt,
            }
            return;
        }
        if let Some(r @ ("eol" | "hyphen" | "join")) = mark.prop("R") {
            if let Some(top) = self.stack.last_mut() {
                top.end_line(r);
            }
            return;
        }
        if let Some(r @ ("space" | "nbsp")) = mark.prop("R") {
            let c = if r == "space" { ' ' } else { '\u{a0}' };
            if !self.stack.last_mut().is_some_and(|top| top.end_word(c)) {
                self.space = Some(c);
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
            page.two_column = mark.prop("Two").is_some();
            page.number = mark.prop("Page").map(str::to_owned);
            page.forced = num("Nat");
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
            alt: self.alt.take(),
        }));
        true
    }

    fn text(&mut self, run: &TextRun) -> bool {
        let known;
        let run = if run.text.contains(UNKNOWN)
            || self.text && run.codes.iter().any(|c| symbol(run.font, *c).is_some())
        {
            match self.with_characters(run) {
                Some((text, char_x, codes)) => {
                    known = (char_x, codes);
                    &TextRun {
                        text,
                        char_x: &known.0,
                        codes: &known.1,
                        ..run.clone()
                    }
                }
                None => return false,
            }
        } else {
            run
        };
        let level = (run.start.1 - run.end.1).abs() < 0.01;
        // Text from right to left goes to the left, and combining marks
        // take no space (see `bidi`).
        let given = |n: &Node| n.role.is_empty() && n.mark.prop("ActualText").is_some();
        let shaped = self.text
            && (run.text.chars().any(bidi::is_rtl)
                || self.stack.iter().any(bidi::from_right) && bidi::goes_left(run.char_x)
                || run.text.chars().next().is_some_and(bidi::is_mark)
                || self.stack.last().is_some_and(given));
        let upright = level && (run.end.0 > run.start.0 || shaped);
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
        // Upright, opaque text only: the rest stays in the picture. There is
        // none for the text front end: turned text is upright there, and
        // transparent text has the colour it has on white.
        let captured =
            |n: &Node| CAPTURED.contains(&n.role.as_str()) || DRAWN.contains(&n.role.as_str());
        let flows = self.text && !self.stack.iter().any(captured);
        let taken = on_page
            && run.visible
            && (upright || flows)
            && (run.alpha >= 1.0 || flows && run.alpha > 0.0)
            && !run.text.trim().is_empty()
            && !drawn
            && !picture;
        // Hidden text is neither text nor drawn.
        if !on_page {
            return true;
        }
        if taken && !upright {
            let page = self.pages.len();
            match self.turned.last_mut() {
                Some((p, t)) if *p == page => {
                    t.push(' ');
                    t.push_str(run.text.trim());
                }
                _ => self.turned.push((page, run.text.trim().to_owned())),
            }
        }
        // Turned text takes no width in its line; what goes on where it ends
        // on the page goes on there.
        let (x0, x1, y) = if taken && !upright {
            let (mut x, mut y) = (run.start.0.min(run.end.0), run.start.1);
            if let Some((end, before)) = self.turned_end {
                let far = (run.start.0 - end.0).hypot(run.start.1 - end.1);
                if far < run.size {
                    (x, y) = (before.0 + far, before.1);
                }
            }
            self.turned_end = Some((run.end, (x, y)));
            (x, x, y)
        } else {
            self.turned_end = None;
            (run.start.0, run.end.0, run.start.1)
        };
        let char_x = match taken && !upright {
            true => vec![x0; run.char_x.len()],
            false => run.char_x.to_vec(),
        };
        let alpha = if taken { run.alpha.min(1.0) } else { 1.0 };
        let (mut text, mut char_x, mut codes) = (run.text.clone(), char_x, run.codes.to_vec());
        if let Some(c) = self.space.take()
            && !text.starts_with(char::is_whitespace)
        {
            text.insert(0, c);
            char_x.insert(0, x0);
            codes.insert(0, u32::MAX);
        }
        if let Some(top) = self.stack.last_mut() {
            top.items.push(Item::Run(Run {
                text,
                char_x,
                page_x: Vec::new(),
                codes,
                x0,
                x1,
                y,
                size: run.size,
                font: run.font.to_owned(),
                color: run.color.map(|c| 1.0 - alpha * (1.0 - c)),
                taken,
                eol: false,
                hyphen: false,
                join: false,
                small_caps: false,
                rtl: false,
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

/// What a character of a run is shown as (see [`glyph_forms`]).
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Plain,
    SmallCap,
    Superior,
    Inferior,
}

/// The size of superscripts and subscripts set with an OpenType font's
/// superior and inferior glyphs, and how far they are raised and lowered,
/// in the text's size: LaTeX's `\textsuperscript` with Computer Modern's
/// mathematics (7pt for 10pt, raised by 3.6pt; lowered by 1.5pt).
const SCRIPT_SIZE: f64 = 0.7;
const SUPERIOR_RAISE: f64 = 0.36;
const INFERIOR_DROP: f64 = 0.15;

/// Marks the runs of `node` and its descendants whose lowercase letters
/// are an OpenType font's small or petite capitals (`smcp`, `pcap`, as
/// `\textsc` sets them): the text is the letters (the fonts' `ToUnicode`
/// maps), the glyphs the capitals. Runs of an OpenType font's superior
/// or inferior glyphs (`sups`, `subs`, `sinf`: realscripts'
/// `\textsuperscript`, which kpfonts loads), which TeX sets on the
/// baseline, become text of a smaller size raised (lowered) as LaTeX
/// raises its superscripts. A run with several is cut where they change.
pub fn glyph_forms(node: &mut Node, fonts: &mut Fonts) {
    let items = std::mem::take(&mut node.items);
    for item in items {
        let r = match item {
            Item::Run(r) => r,
            Item::Node(mut n) => {
                glyph_forms(&mut n, fonts);
                node.items.push(Item::Node(n));
                continue;
            }
            i => {
                node.items.push(i);
                continue;
            }
        };
        let chars: Vec<char> = r.text.chars().collect();
        if chars.len() != r.codes.len() || chars.len() != r.char_x.len() {
            node.items.push(Item::Run(r));
            continue;
        }
        let face = fonts.get(&r.font);
        let scripts: Vec<Option<bool>> = chars
            .iter()
            .zip(&r.codes)
            .map(|(&c, &code)| face.script(c, code))
            .collect();
        let scripted = scripts.iter().any(Option::is_some);
        // Each character's form: a small capital, a superior or inferior
        // glyph, a letter (lowercase; any letter or digit in a run with
        // scripts) that is none of these, or neither (it goes with the
        // letters before it).
        let kinds: Vec<Option<Form>> = chars
            .iter()
            .zip(&r.codes)
            .zip(&scripts)
            .map(|((&c, &code), script)| match script {
                Some(true) => Some(Form::Superior),
                Some(false) => Some(Form::Inferior),
                None if face.is_small_cap(c, code) => Some(Form::SmallCap),
                None if c.is_lowercase() || (scripted && c.is_alphanumeric()) => Some(Form::Plain),
                None => None,
            })
            .collect();
        if kinds.iter().flatten().all(|k| *k == Form::Plain) {
            node.items.push(Item::Run(r));
            continue;
        }
        // The pieces: cut where a letter's kind differs from the last
        // letter's, before the spaces ahead of it.
        let mut cuts = vec![0];
        let mut kind = kinds
            .iter()
            .flatten()
            .next()
            .copied()
            .unwrap_or(Form::Plain);
        let mut piece_kinds = vec![kind];
        for (i, k) in kinds.iter().enumerate() {
            if let Some(k) = *k
                && k != kind
            {
                let start = *cuts.last().unwrap_or(&0);
                let mut at = i;
                while at > start + 1 && chars[at - 1] == ' ' {
                    at -= 1;
                }
                cuts.push(at);
                piece_kinds.push(k);
                kind = k;
            }
        }
        cuts.push(chars.len());
        let n = cuts.len() - 1;
        for (j, w) in cuts.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let last = j + 1 == n;
            let (size, y) = match piece_kinds[j] {
                Form::Superior => (r.size * SCRIPT_SIZE, r.y - r.size * SUPERIOR_RAISE),
                Form::Inferior => (r.size * SCRIPT_SIZE, r.y + r.size * INFERIOR_DROP),
                _ => (r.size, r.y),
            };
            node.items.push(Item::Run(Run {
                text: chars[a..b].iter().collect(),
                char_x: r.char_x[a..b].to_vec(),
                codes: r.codes[a..b].to_vec(),
                x0: if j == 0 { r.x0 } else { r.char_x[a] },
                x1: if last { r.x1 } else { r.char_x[b] },
                eol: r.eol && last,
                hyphen: r.hyphen && last,
                join: r.join && last,
                small_caps: piece_kinds[j] == Form::SmallCap,
                size,
                y,
                ..r.clone()
            }));
        }
    }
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
