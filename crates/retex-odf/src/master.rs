//! What the slides of a deck draw alike: the drawing elements that the
//! background pictures of most slides have in common (a beamer theme's
//! head and foot lines, its frame title bar, the page's colour), for a
//! slide master to draw once.
//!
//! A background picture (`Shape::Background`) is a page's SVG: its
//! definitions, then the page's transformation and clip as two nested
//! groups, then the drawing elements in the order drawn. Elements are the
//! same when their text is, with the definitions they refer to (glyph
//! outlines, clips, gradients) put in place of their ids, which differ
//! from page to page.
//!
//! The master is drawn under a slide's shapes. An element can move there
//! when the elements of the slide's background drawn before it, and left
//! on the slide, do not overlap it (their boxes, which include their
//! curves' control points and their strokes, are apart): it was drawn
//! over them, and is still where nothing of the slide's background is
//! drawn over it. The elements that move keep their order.

use std::collections::{HashMap, HashSet};

use crate::picture::{draws, prune};
use crate::slides::{Deck, Shape};

/// The master's picture, and what is left of the slides' backgrounds.
pub struct Master {
    /// The SVG picture of the elements the slides share, of the page's
    /// size.
    pub svg: Vec<u8>,
    pub width: f64,
    pub height: f64,
    /// For each background picture of a slide that shows the master (by
    /// its name in the slide's pictures): the picture without the
    /// master's elements, `None` where nothing is left.
    pub rest: HashMap<String, Option<Vec<u8>>>,
    /// Whether each slide shows the master's picture.
    pub shown: Vec<bool>,
}

/// A box: left, bottom, right, top (in the elements' coordinates).
type Bbox = [f64; 4];

/// A drawing element of a background: its key, its byte range in the
/// SVG text, its box (`None` where it is not known).
struct Element {
    key: String,
    range: std::ops::Range<usize>,
    bbox: Option<Bbox>,
}

/// A background picture, parsed.
struct Picture {
    /// The page's transformation and clip (with the definitions they
    /// refer to): equal for pictures whose elements can be compared.
    frame: String,
    elements: Vec<Element>,
}

/// The master of `deck`, if at least two slides, and at least half of
/// them, share elements of their backgrounds.
pub fn master(deck: &Deck) -> Option<Master> {
    let n = deck.slides.len();
    // The title slides (those with a subtitle).
    let titles: Vec<bool> = deck
        .slides
        .iter()
        .map(|s| {
            s.frames.iter().any(|f| f.class == Some("subtitle"))
                || s.shapes
                    .iter()
                    .any(|(sh, _)| matches!(sh, Shape::Line(l) if l.class == Some("subtitle")))
        })
        .collect();
    let need = (n.div_ceil(2)).max(2);
    if n < need {
        return None;
    }
    // Each slide's background. A slide is a candidate when one
    // background, which parses, is shown in all its states. (Where the
    // states have backgrounds of their own, each hides those under it
    // where all states are shown at once, as in an editor: without the
    // page's fill, they would be drawn over each other.)
    let mut slides: Vec<Option<Background>> = Vec::new();
    for slide in &deck.slides {
        let backgrounds: Vec<(&String, &Vec<bool>)> = slide
            .shapes
            .iter()
            .filter_map(|(shape, vis)| match shape {
                Shape::Background { name, .. } => Some((name, vis)),
                _ => None,
            })
            .collect();
        let background = match backgrounds.as_slice() {
            [(name, vis)] if vis.iter().all(|v| *v) => slide
                .pictures
                .iter()
                .find(|(k, _)| k == *name)
                .and_then(|(_, d)| std::str::from_utf8(d).ok())
                .and_then(|text| {
                    Some(Background {
                        name,
                        text,
                        picture: parse(text)?,
                    })
                }),
            _ => None,
        };
        slides.push(background);
    }
    // The page's frame most backgrounds have; the others are left out.
    let mut frames: HashMap<&str, usize> = HashMap::new();
    for b in slides.iter().flatten() {
        *frames.entry(b.picture.frame.as_str()).or_default() += 1;
    }
    let (frame, _) = frames
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))?;
    let frame = frame.to_owned();
    for s in &mut slides {
        if s.as_ref().is_some_and(|b| b.picture.frame != frame) {
            *s = None;
        }
    }
    let mut count: HashMap<&str, usize> = HashMap::new();
    for b in slides.iter().flatten() {
        let keys: HashSet<&str> = b.picture.elements.iter().map(|e| e.key.as_str()).collect();
        for k in keys {
            *count.entry(k).or_default() += 1;
        }
    }
    // The master's elements, in the order of the slide that has most of
    // those most slides share.
    let shared = |k: &str| count.get(k).is_some_and(|c| *c >= need);
    let reference = slides
        .iter()
        .flatten()
        .max_by_key(|b| b.picture.elements.iter().filter(|e| shared(&e.key)).count())?;
    let mut keys: Vec<String> = Vec::new();
    for e in &reference.picture.elements {
        if shared(&e.key) && !keys.contains(&e.key) {
            keys.push(e.key.clone());
        }
    }
    // Fewer elements while more slides take them all: the set whose
    // elements, times the slides that take them, are the most. A glyph
    // (a use of a definition) counts a tenth of a rule or a fill: a line
    // of text (a section's name) weighs about one bar.
    let weight = |keys: &[String]| -> f64 {
        keys.iter()
            .map(|k| if k.starts_with("<use") { 0.1 } else { 1.0 })
            .sum()
    };
    let mut best: Option<(f64, Vec<String>, Vec<bool>)> = None;
    while !keys.is_empty() {
        let mut shown = vec![false; n];
        let mut failures: HashMap<usize, usize> = HashMap::new();
        for (s, b) in slides.iter().enumerate() {
            let Some(b) = b else {
                continue;
            };
            match matches(&b.picture, &keys) {
                Ok(_) => shown[s] = true,
                Err(k) => *failures.entry(k).or_default() += 1,
            }
        }
        let count = shown.iter().filter(|s| **s).count();
        // Title slides, which have a layout of their own, do not count: a
        // theme draws them differently.
        let others = (0..n).filter(|&s| shown[s] && !titles[s]).count();
        let score = others as f64 * weight(&keys);
        if count >= need && best.as_ref().is_none_or(|b| score > b.0 + 1e-9) {
            best = Some((score, keys.clone(), shown));
        }
        // Without the element most slides fail on.
        let Some((worst, _)) = failures
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        else {
            break;
        };
        keys.remove(worst);
    }
    let (_, keys, shown) = best?;
    Some(build(&slides, &keys, &shown, deck))
}

/// A slide's background picture: its name, its SVG text, parsed.
struct Background<'a> {
    name: &'a str,
    text: &'a str,
    picture: Picture,
}

/// The pictures of the master and of the slides that show it.
fn build(slides: &[Option<Background>], keys: &[String], shown: &[bool], deck: &Deck) -> Master {
    let mut rest = HashMap::new();
    let mut svg = Vec::new();
    for (s, b) in slides.iter().enumerate() {
        let Some(b) = b.as_ref().filter(|_| shown[s]) else {
            continue;
        };
        let Ok(moved) = matches(&b.picture, keys) else {
            continue;
        };
        let elements = &b.picture.elements;
        if svg.is_empty() {
            // The master: the first such picture's elements that move.
            let keep: Vec<_> = (0..elements.len())
                .filter(|i| !moved.contains(i))
                .map(|i| elements[i].range.clone())
                .collect();
            svg = prune(&remove(b.text, &keep)).into_bytes();
        }
        let cut: Vec<_> = moved.iter().map(|&i| elements[i].range.clone()).collect();
        let left = prune(&remove(b.text, &cut));
        rest.insert(b.name.to_owned(), draws(&left).then(|| left.into_bytes()));
    }
    Master {
        svg,
        width: deck.width,
        height: deck.height,
        rest,
        shown: shown.to_vec(),
    }
}

/// `text` without the byte ranges `cut` (in order, apart).
fn remove(text: &str, cut: &[std::ops::Range<usize>]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for r in cut {
        out.push_str(&text[at..r.start]);
        at = r.end;
        // The line the element was on.
        if text[at..].starts_with('\n') {
            at += 1;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// The indices of the elements of `p` that are the master's (`keys`, in
/// this order), if `p` has them all and they can move under the rest;
/// else the index in `keys` of the first that cannot.
fn matches(p: &Picture, keys: &[String]) -> Result<Vec<usize>, usize> {
    let mut moved = Vec::with_capacity(keys.len());
    let mut moves = vec![false; p.elements.len()];
    let mut at = 0;
    for (k, key) in keys.iter().enumerate() {
        let Some(i) = (at..p.elements.len()).find(|&i| p.elements[i].key == *key) else {
            return Err(k);
        };
        // What stays and is drawn before it must not overlap it.
        let b = p.elements[i].bbox;
        let clash = (0..i)
            .filter(|&j| !moves[j])
            .any(|j| match (b, p.elements[j].bbox) {
                (Some(a), Some(c)) => a[0] < c[2] && c[0] < a[2] && a[1] < c[3] && c[1] < a[3],
                _ => true,
            });
        if clash {
            return Err(k);
        }
        moved.push(i);
        moves[i] = true;
        at = i + 1;
    }
    Ok(moved)
}

/// The definitions of an SVG picture, by id: their text, without the id.
struct Defs<'a> {
    text: &'a str,
    nodes: HashMap<&'a str, roxmltree::Node<'a, 'a>>,
    keys: HashMap<String, String>,
}

impl Defs<'_> {
    /// `text` with each reference (`#id`) to a definition replaced by the
    /// definition's key.
    fn resolve(&mut self, text: &str, depth: usize) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(i) = rest.find('#') {
            out.push_str(&rest[..i]);
            let after = &rest[i + 1..];
            let len = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(after.len());
            let id = &after[..len];
            match self.key(id, depth) {
                Some(k) => {
                    out.push('{');
                    out.push_str(&k);
                    out.push('}');
                }
                None => {
                    out.push('#');
                    out.push_str(id);
                }
            }
            rest = &after[len..];
        }
        out.push_str(rest);
        out
    }

    fn key(&mut self, id: &str, depth: usize) -> Option<String> {
        if let Some(k) = self.keys.get(id) {
            return Some(k.clone());
        }
        if depth > 8 {
            return None;
        }
        let node = *self.nodes.get(id)?;
        let src = &self.text[node.range()];
        let own = format!(" id=\"{id}\"");
        let k = self.resolve(&src.replacen(&own, "", 1), depth + 1);
        self.keys.insert(id.to_owned(), k.clone());
        Some(k)
    }
}

/// A background picture's frame and elements, if it has the structure
/// of a page: definitions, a group of the page's transformation and in
/// it one of its clip, the elements in that.
fn parse(text: &str) -> Option<Picture> {
    let doc = roxmltree::Document::parse(text).ok()?;
    let svg = doc.root_element();
    let mut defs = Defs {
        text,
        nodes: HashMap::new(),
        keys: HashMap::new(),
    };
    let mut outer = None;
    for c in svg.children().filter(roxmltree::Node::is_element) {
        match c.tag_name().name() {
            "defs" => {
                for d in c.children().filter(roxmltree::Node::is_element) {
                    if let Some(id) = d.attribute("id") {
                        defs.nodes.insert(id, d);
                    }
                }
            }
            "g" if outer.is_none() => outer = Some(c),
            _ => return None,
        }
    }
    let outer = outer?;
    let mut inner = outer.children().filter(roxmltree::Node::is_element);
    let clip = inner.next()?;
    if inner.next().is_some() || clip.tag_name().name() != "g" {
        return None;
    }
    let start_tag = |n: roxmltree::Node| {
        let r = n.range();
        let t = &text[r];
        t[..t.find('>').map_or(t.len(), |i| i + 1)].to_owned()
    };
    let head = format!(
        "{} {} {}",
        start_tag(svg),
        start_tag(outer),
        start_tag(clip)
    );
    let frame = defs.resolve(&head, 0);
    let mut elements = Vec::new();
    for e in clip.children().filter(roxmltree::Node::is_element) {
        let range = e.range();
        let key = defs.resolve(&text[range.clone()], 0);
        let bbox = bbox(e, &defs.nodes, 0);
        elements.push(Element { key, range, bbox });
    }
    Some(Picture { frame, elements })
}

/// An affine transformation (`matrix(a b c d e f)`).
type Matrix = [f64; 6];

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// The transformation of an element (`matrix(...)` only; `None` for
/// another form).
fn transform(n: roxmltree::Node) -> Option<Matrix> {
    let Some(t) = n.attribute("transform") else {
        return Some(IDENTITY);
    };
    let inner = t.trim().strip_prefix("matrix(")?.strip_suffix(')')?;
    let v: Vec<f64> = inner
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    (v.len() == 6).then(|| [v[0], v[1], v[2], v[3], v[4], v[5]])
}

/// The box of `b` transformed by `m`.
fn apply(m: Matrix, b: Bbox) -> Bbox {
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])] {
        let (tx, ty) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        out = union(out, [tx, ty, tx, ty]);
    }
    out
}

fn union(a: Bbox, b: Bbox) -> Bbox {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn grow(b: Bbox, d: f64) -> Bbox {
    [b[0] - d, b[1] - d, b[2] + d, b[3] + d]
}

/// The box of a drawing element, in its parent's coordinates: paths,
/// uses of definitions, rectangles, images and groups of them; `None`
/// for anything else (filters, masks, text).
fn bbox(n: roxmltree::Node, defs: &HashMap<&str, roxmltree::Node>, depth: usize) -> Option<Bbox> {
    if depth > 8 || n.attribute("filter").is_some() || n.attribute("mask").is_some() {
        return None;
    }
    let m = transform(n)?;
    let num = |k: &str| n.attribute(k).map_or(Some(0.0), |v| v.parse::<f64>().ok());
    let own = match n.tag_name().name() {
        "path" => path_box(n.attribute("d")?)?,
        "rect" | "image" => {
            let (x, y) = (num("x")?, num("y")?);
            let (w, h) = (num("width")?, num("height")?);
            [x, y, x + w, y + h]
        }
        "use" => {
            let href = n
                .attribute(("http://www.w3.org/1999/xlink", "href"))
                .or_else(|| n.attribute("href"))?;
            let def = *defs.get(href.strip_prefix('#')?)?;
            let b = bbox(def, defs, depth + 1)?;
            let (x, y) = (num("x")?, num("y")?);
            [b[0] + x, b[1] + y, b[2] + x, b[3] + y]
        }
        "g" => {
            let mut b: Option<Bbox> = None;
            for c in n.children().filter(roxmltree::Node::is_element) {
                let cb = bbox(c, defs, depth + 1)?;
                b = Some(b.map_or(cb, |b| union(b, cb)));
            }
            b?
        }
        _ => return None,
    };
    // A stroke reaches half its width beyond the outline (and its joins
    // further): the whole width, and a margin.
    let stroke = match n.attribute("stroke") {
        Some(s) if s != "none" => n
            .attribute("stroke-width")
            .and_then(|w| w.parse::<f64>().ok())
            .unwrap_or(1.0),
        _ => 0.0,
    };
    Some(grow(apply(m, grow(own, stroke)), 0.25))
}

/// The box of a path's points (its end and control points), `None` for
/// a path it cannot read.
fn path_box(d: &str) -> Option<Bbox> {
    let mut tokens = Vec::new();
    let mut num = String::new();
    let flush = |num: &mut String, tokens: &mut Vec<Token>| -> Option<()> {
        if !num.is_empty() {
            tokens.push(Token::Num(num.parse().ok()?));
            num.clear();
        }
        Some(())
    };
    for c in d.chars() {
        if c.is_ascii_alphabetic() && c != 'e' && c != 'E' {
            flush(&mut num, &mut tokens)?;
            tokens.push(Token::Cmd(c));
        } else if c == '-' && !num.is_empty() && !num.ends_with(['e', 'E']) {
            flush(&mut num, &mut tokens)?;
            num.push(c);
        } else if c == ' ' || c == ',' || c == '\n' || c == '\t' {
            flush(&mut num, &mut tokens)?;
        } else {
            num.push(c);
        }
    }
    flush(&mut num, &mut tokens)?;
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let (mut x, mut y) = (0.0, 0.0);
    let (mut sx, mut sy) = (0.0, 0.0);
    let mut i = 0;
    let mut cmd = 'M';
    let add = |b: &mut Bbox, px: f64, py: f64| *b = union(*b, [px, py, px, py]);
    while i < tokens.len() {
        if let Token::Cmd(c) = tokens[i] {
            cmd = c;
            i += 1;
            if c == 'Z' || c == 'z' {
                x = sx;
                y = sy;
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        let arity = match cmd.to_ascii_uppercase() {
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'S' | 'Q' => 4,
            'C' => 6,
            'A' => 7,
            _ => return None,
        };
        let mut v = [0.0; 7];
        for slot in v.iter_mut().take(arity) {
            match tokens.get(i) {
                Some(Token::Num(n)) => *slot = *n,
                _ => return None,
            }
            i += 1;
        }
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            'H' => {
                x = v[0] + ox;
                add(&mut b, x, y);
            }
            'V' => {
                y = v[0] + if rel { y } else { 0.0 };
                add(&mut b, x, y);
            }
            'A' => {
                // Within the radii of either end.
                let r = v[0].abs().max(v[1].abs());
                add(&mut b, x - r, y - r);
                add(&mut b, x + r, y + r);
                x = v[5] + ox;
                y = v[6] + oy;
                add(&mut b, x - r, y - r);
                add(&mut b, x + r, y + r);
            }
            c => {
                for k in (0..arity).step_by(2) {
                    add(&mut b, v[k] + ox, v[k + 1] + oy);
                }
                x = v[arity - 2] + ox;
                y = v[arity - 1] + oy;
                if c == 'M' {
                    (sx, sy) = (x, y);
                    // Further pairs are lines.
                    cmd = if rel { 'l' } else { 'L' };
                }
            }
        }
    }
    (b[0] <= b[2]).then_some(b)
}

#[derive(Clone, Copy)]
enum Token {
    Cmd(char),
    Num(f64),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(defs: &str, body: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"100pt\" height=\"80pt\" viewBox=\"0 0 100 80\">\n<defs>\n<clipPath id=\"c1\"><rect x=\"0\" y=\"0\" width=\"100\" height=\"80\"/></clipPath>\n{defs}</defs>\n<g transform=\"matrix(1 0 0 -1 0 80)\">\n<g clip-path=\"url(#c1)\">\n{body}</g>\n</g>\n</svg>\n"
        )
    }

    #[test]
    fn path_boxes() {
        assert_eq!(path_box("M0 0H10V5H0Z"), Some([0.0, 0.0, 10.0, 5.0]));
        assert_eq!(
            path_box("M1 1l2 3c1 1 2 -4 3 0"),
            Some([1.0, 0.0, 6.0, 5.0])
        );
        assert_eq!(path_box("M0 0X1"), None);
    }

    #[test]
    fn elements_keyed_by_definitions() {
        // The same glyph under another id is the same element.
        let a = page(
            "<path id=\"f2\" d=\"M0 0H1V1Z\"/>\n",
            "<use xlink:href=\"#f2\" transform=\"matrix(1 0 0 1 5 5)\"/>\n",
        );
        let b = page(
            "<path id=\"f9\" d=\"M0 0H1V1Z\"/>\n",
            "<use xlink:href=\"#f9\" transform=\"matrix(1 0 0 1 5 5)\"/>\n",
        );
        let (pa, pb) = (parse(&a).unwrap(), parse(&b).unwrap());
        assert_eq!(pa.frame, pb.frame);
        assert_eq!(pa.elements[0].key, pb.elements[0].key);
        assert_eq!(pa.elements[0].bbox, Some([4.5, 4.5, 6.5, 6.5]));
    }

    #[test]
    fn elements_move_under_what_they_do_not_overlap() {
        let bar = "<path d=\"M0 0H100V10H0Z\" fill=\"#000\"/>\n";
        let text = "<path d=\"M40 2H60V8H40Z\" fill=\"#fff\"/>\n";
        let other = "<path d=\"M0 30H10V40H0Z\" fill=\"#f00\"/>\n";
        let p = parse(&page("", &format!("{other}{bar}{text}"))).unwrap();
        let keys: Vec<String> = [1, 2].iter().map(|&i| p.elements[i].key.clone()).collect();
        // The bar and its text move under the red square, apart from it.
        assert_eq!(matches(&p, &keys), Ok(vec![1, 2]));
        // The text alone cannot: the bar, left, was under it.
        assert_eq!(matches(&p, &keys[1..]), Err(0));
    }
}
