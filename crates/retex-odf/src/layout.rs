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
    /// The styles of text frames.
    pub graphic: StyleSet,
    /// The image files, by content (shared by slides).
    pub images: HashMap<Vec<u8>, String>,
    /// The files to add to the package.
    pub files: Vec<(String, &'static str, Vec<u8>)>,
    /// The links of the page being laid out: boxes and targets.
    pub links: Vec<([f64; 4], String)>,
    /// The slide of each page (from 1, by page index).
    pub slide_of_page: Vec<usize>,
    /// Reads a file of the document (a movie's).
    pub read_file: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// The media files, by path.
    pub media: HashMap<String, String>,
}

impl Styles<'_> {
    /// The link of an annotation, if one: a URI or a slide.
    pub fn href(&self, a: &retex_svg::Annotation) -> Option<String> {
        if let Some(u) = &a.uri {
            return Some(u.clone());
        }
        let p = a.page?;
        let slide = self.slide_of_page.get(p.checked_sub(1)?)?;
        Some(format!("#page{slide}"))
    }

    /// The name in the package of a media file (or its path, if it cannot
    /// be read).
    fn media_file(&mut self, path: &str) -> String {
        if let Some(n) = self.media.get(path) {
            return n.clone();
        }
        let name = match (self.read_file)(path) {
            Some(data) => {
                let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
                let name = format!("Media/{}-{}", self.media.len() + 1, base);
                let mime = media_type(path).unwrap_or("application/octet-stream");
                self.files.push((name.clone(), mime, data));
                name
            }
            None => path.to_owned(),
        };
        self.media.insert(path.to_owned(), name.clone());
        name
    }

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

/// What a page shows, before it becomes the shapes of a slide (the pages
/// of a beamer frame are merged).
pub enum Elem<'a> {
    /// A shape's XML (without its id), the files it uses, and its key
    /// (equal for what looks the same).
    Shape {
        key: String,
        xml: String,
        files: Vec<(String, Vec<u8>)>,
    },
    /// A paragraph, the files it uses, and its key.
    Para {
        key: String,
        para: Box<Para<'a>>,
        files: Vec<(String, Vec<u8>)>,
    },
}

impl Elem<'_> {
    fn key(&self) -> &str {
        match self {
            Elem::Shape { key, .. } | Elem::Para { key, .. } => key,
        }
    }
}

/// The elements of a page, in the order shown.
pub fn page_elements<'a>(
    num: usize,
    data: &'a PageData,
    page: &retex_svg::Page,
    styles: &mut Styles,
) -> Vec<Elem<'a>> {
    let mut bs = Vec::new();
    blocks(&data.root, None, &mut bs);
    let mut svg = page.svg.clone();
    let mut out = Vec::new();
    styles.links = data
        .annotations
        .iter()
        .filter_map(|a| Some((a.rect, styles.href(a)?)))
        .collect();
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
    let mut bullet_files: HashMap<usize, (String, Vec<u8>)> = HashMap::new();
    for p in paras.iter_mut().flatten() {
        if p.margin > 0.5 {
            p.depth = margins.iter().filter(|m| **m <= p.margin + 0.5).count();
        }
        // Pictures as labels: list bullets.
        if let (Some((id, _)), true) = (p.label_pic, p.label.is_empty())
            && let Some((name, data, b)) = region_picture(&mut svg, page, num, id)
        {
            bullet_files.insert(id, (name.clone(), data));
            p.bullet = Some((name, b));
        }
        // What else a label draws goes with it (a ball behind a number).
        if let Some(n) = p.label_node {
            let _ = cut_group(&mut svg, n.id);
        }
    }
    for (k, b) in bs.iter().enumerate() {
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
                let xml = format!(
                    "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"image/svg+xml\"/><svg:title>{}</svg:title></draw:frame>\n",
                    pt(b[0]),
                    pt(b[1]),
                    pt(b[2] - b[0]),
                    pt(b[3] - b[1]),
                    escape(&alt)
                );
                out.push(Elem::Shape {
                    key: String::from_utf8_lossy(&data).into_owned(),
                    xml,
                    files: vec![(name, data)],
                });
            }
            Block::Image(i) => {
                let name = styles.picture(&i.data, i.ext);
                let xml = format!(
                    "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>\n",
                    pt(i.x),
                    pt(i.y),
                    pt(i.width),
                    pt(i.height)
                );
                out.push(Elem::Shape {
                    key: xml.clone(),
                    xml,
                    files: Vec::new(),
                });
            }
            Block::Para { .. } => {
                let Some(p) = paras[k].take() else {
                    continue;
                };
                let files = p
                    .label_pic
                    .and_then(|(id, _)| bullet_files.remove(&id))
                    .into_iter()
                    .collect();
                out.push(Elem::Para {
                    key: para_key(&p),
                    para: Box::new(p),
                    files,
                });
            }
            Block::Loose { runs, class } => {
                let parts: Vec<Part> = runs.iter().map(|r| Part::Run(r)).collect();
                for line in lines(&parts) {
                    let xml = loose_line(&line, *class, styles);
                    out.push(Elem::Shape {
                        key: xml.clone(),
                        xml,
                        files: Vec::new(),
                    });
                }
            }
        }
    }
    // Movies and sounds, over the rest.
    for a in &data.annotations {
        if let Some(xml) = media_shape(a, styles) {
            out.push(Elem::Shape {
                key: xml.clone(),
                xml,
                files: Vec::new(),
            });
        }
    }
    // What is drawn off the page is hidden (beamer's covered overlays).
    for &(id, b) in &page.regions {
        if b[0] > b[2] || b[2] < 0.0 || b[0] > page.width || b[3] < 0.0 || b[1] > page.height {
            let _ = cut_group(&mut svg, id);
        }
    }
    // The groups left (their ids differ from page to page).
    let svg = prune(&svg).replace("<g id=\"mark", "<g data-mark=\"");
    let svg = strip_marks(&svg);
    if draws(&svg) {
        let name = format!("Pictures/s{num}.svg");
        let xml = format!(
            "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"0pt\" svg:y=\"0pt\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"image/svg+xml\"/></draw:frame>\n",
            pt(page.width),
            pt(page.height)
        );
        out.insert(
            0,
            Elem::Shape {
                key: svg.clone(),
                xml,
                files: vec![(name, svg.into_bytes())],
            },
        );
    }
    out
}

/// Whether the first line of paragraph `next`, of several lines, is too
/// close to `prev` for a frame (its line height would need a negative
/// space above it): it then gets a frame of its own.
fn too_close(prev: &Para, next: &Para, styles: &mut Styles) -> bool {
    let n = next.lines.len();
    if n < 2 {
        return false;
    }
    let mut descent = |line: &Line| {
        line.runs
            .iter()
            .map(|(r, _)| styles.fonts.get(&r.font).descent * r.size)
            .fold(0.0f64, f64::max)
    };
    let h = (next.last_y() - next.first_y()) / (n - 1) as f64;
    let d_prev = prev.lines.last().map_or(0.0, &mut descent);
    let d_next = descent(&next.lines[0]);
    next.first_y() - (h - d_next) < prev.last_y() + d_prev - 0.5
}

/// The media type of a movie or sound file, by its extension.
fn media_type(path: &str) -> Option<&'static str> {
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

/// The shape of a movie or sound of an annotation: a media player where
/// the PDF has it, its file embedded.
fn media_shape(a: &retex_svg::Annotation, styles: &mut Styles) -> Option<String> {
    // A launched file can carry player options (`clip.mp4?start=22&noaudio`).
    let (file, query) = a
        .file
        .as_deref()?
        .split_once('?')
        .unwrap_or((a.file.as_deref()?, ""));
    let flag = |k: &str| query.split('&').any(|o| o == k);
    let media = matches!(
        a.subtype.as_str(),
        "Movie" | "Sound" | "Screen" | "RichMedia"
    );
    if !media && media_type(file).is_none() {
        return None;
    }
    let href = styles.media_file(file);
    let opt = |k: &str| {
        a.activation
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    let looped = matches!(opt("Mode"), Some("Repeat" | "Palindrome")) || flag("loop");
    let muted = flag("noaudio") || flag("mute");
    let b = a.rect;
    Some(format!(
        "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:plugin xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"application/vnd.sun.star.media\"><draw:param draw:name=\"Loop\" draw:value=\"{looped}\"/><draw:param draw:name=\"Mute\" draw:value=\"{muted}\"/><draw:param draw:name=\"VolumeDB\" draw:value=\"0\"/><draw:param draw:name=\"Zoom\" draw:value=\"fit\"/></draw:plugin><svg:title>{}</svg:title></draw:frame>\n",
        pt(b[0]),
        pt(b[1]),
        pt((b[2] - b[0]).max(1.0)),
        pt((b[3] - b[1]).max(1.0)),
        escape(&href),
        escape(file)
    ))
}

/// What identifies a paragraph's look: its place, label and text.
fn para_key(p: &Para) -> String {
    let mut k = format!(
        "{:.1} {:.1} {} {}|",
        p.l,
        p.first_y(),
        p.depth,
        p.bullet.is_some()
    );
    for r in &p.label {
        let _ = write!(k, "{}{:?}", r.text, r.color);
    }
    k.push('|');
    for line in &p.lines {
        for (r, tab) in &line.runs {
            let _ = write!(
                k,
                "{}/{}/{:.2}/{:?}/{:.1}/{tab};",
                r.text, r.font, r.size, r.color, r.x0
            );
        }
        k.push('\n');
    }
    k
}

/// The slide of pages shown one after the other (the slides of a beamer
/// frame): what they show, what appears and disappears on each click.
pub fn compose(pages: Vec<Vec<Elem>>, styles: &mut Styles) -> Slide {
    let n = pages.len();
    // The elements of all the pages, and on which pages they show.
    let mut union: Vec<(Elem, Vec<bool>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (k, elems) in pages.into_iter().enumerate() {
        for e in elems {
            match index.get(e.key()) {
                Some(&i) => union[i].1[k] = true,
                None => {
                    index.insert(e.key().to_owned(), union.len());
                    let mut vis = vec![false; n];
                    vis[k] = true;
                    union.push((e, vis));
                }
            }
        }
    }
    let mut xml = String::new();
    let mut pictures = Vec::new();
    // Per click: (id, entrance) of what changes.
    let mut clicks: Vec<Vec<(String, bool)>> = vec![Vec::new(); n.saturating_sub(1)];
    let animate = |id: &str, vis: &[bool], clicks: &mut Vec<Vec<(String, bool)>>| {
        for c in 1..vis.len() {
            if vis[c] != vis[c - 1] {
                clicks[c - 1].push((id.to_owned(), vis[c]));
            }
        }
    };
    let mut next_id = 0;
    let mut id = |prefix: &str| {
        next_id += 1;
        format!("{prefix}{next_id}")
    };
    // Shapes first (pictures under the text), in order.
    let mut paras: Vec<(&Para, &Vec<bool>)> = Vec::new();
    for (e, vis) in &union {
        match e {
            Elem::Shape { xml: x, files, .. } => {
                let sid = id("s");
                let _ = write!(
                    xml,
                    "{}",
                    x.replacen(
                        "<draw:frame ",
                        &format!("<draw:frame draw:id=\"{sid}\" xml:id=\"{sid}\" "),
                        1
                    )
                );
                pictures.extend(files.iter().cloned());
                animate(&sid, vis, &mut clicks);
            }
            Elem::Para { para, files, .. } => {
                pictures.extend(files.iter().cloned());
                paras.push((para, vis));
            }
        }
    }
    // Paragraphs in text frames: each continues the frame of the paragraph
    // it is under (columns side by side make frames of their own).
    let mut order: Vec<usize> = (0..paras.len()).collect();
    order.sort_by(|&a, &b| {
        paras[a]
            .0
            .first_y()
            .total_cmp(&paras[b].0.first_y())
            .then(paras[a].0.l.total_cmp(&paras[b].0.l))
    });
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut placed: Vec<usize> = Vec::new();
    for i in order {
        let p = paras[i].0;
        match groups
            .iter_mut()
            .filter(|g| {
                let last = paras[*g.last().expect("not empty")].0;
                // Nor across text in between (the eyebrow and the list
                // around a row of columns, in one list).
                let between = placed.iter().any(|&q: &usize| {
                    let q = paras[q].0;
                    q.first_y() > last.last_y() + 0.1 && q.first_y() < p.first_y() && q.overlaps(p)
                });
                last.continued_by(p) && !between && !too_close(last, p, styles)
            })
            .max_by(|a, b| {
                let y = |g: &Vec<usize>| paras[*g.last().expect("not empty")].0.last_y();
                y(a).total_cmp(&y(b))
            }) {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
        placed.push(i);
    }
    for g in groups {
        let members: Vec<&Para> = g.iter().map(|&i| paras[i].0).collect();
        let fid = id("t");
        let same = g.iter().all(|&i| paras[i].1 == paras[g[0]].1);
        let ids: Vec<Option<String>> = g
            .iter()
            .map(|&i| (!same && paras[i].1.iter().any(|v| !v)).then(|| id("p")))
            .collect();
        xml.push_str(&text_frame(&members, &ids, &fid, styles));
        if same {
            animate(&fid, paras[g[0]].1, &mut clicks);
        } else {
            for (k, &i) in g.iter().enumerate() {
                if let Some(pid) = &ids[k] {
                    animate(pid, paras[i].1, &mut clicks);
                }
            }
        }
    }
    xml.push_str(&timing(&clicks));
    Slide { xml, pictures }
}

/// The animations of a slide: on each click, what appears and what
/// disappears (beamer's overlays).
fn timing(clicks: &[Vec<(String, bool)>]) -> String {
    if clicks.iter().all(Vec::is_empty) {
        return String::new();
    }
    let mut s = String::from(
        "<anim:par presentation:node-type=\"timing-root\"><anim:seq presentation:node-type=\"main-sequence\">",
    );
    for effects in clicks.iter().filter(|c| !c.is_empty()) {
        s.push_str("<anim:par smil:begin=\"next\"><anim:par smil:begin=\"0s\">");
        for (k, (target, enter)) in effects.iter().enumerate() {
            let (class, preset, to) = if *enter {
                ("entrance", "ooo-entrance-appear", "visible")
            } else {
                ("exit", "ooo-exit-disappear", "hidden")
            };
            let node = if k == 0 { "on-click" } else { "with-previous" };
            let _ = write!(
                s,
                "<anim:par smil:begin=\"0s\" smil:fill=\"hold\" presentation:node-type=\"{node}\" presentation:preset-class=\"{class}\" presentation:preset-id=\"{preset}\"><anim:set smil:begin=\"0s\" smil:dur=\"0.001s\" smil:fill=\"hold\" smil:targetElement=\"{target}\" smil:attributeName=\"visibility\" smil:to=\"{to}\"/></anim:par>"
            );
        }
        s.push_str("</anim:par></anim:par>");
    }
    s.push_str("</anim:seq></anim:par>\n");
    s
}

/// The attributes that give a text frame its style (and class).
/// A frame of text set flush left (`grow`) grows wider rather than wrap
/// a line that is wider in LibreOffice than in TeX (it is at least
/// `width` wide; others keep their width, for centring).
fn frame_style(class: Option<&str>, width: f64, grow: bool, styles: &mut Styles) -> String {
    if !grow && class.is_none() {
        return "draw:style-name=\"grText\"".into();
    }
    let props = format!(
        "<style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:auto-grow-height=\"false\" draw:auto-grow-width=\"true\" fo:min-width=\"{}\" draw:textarea-vertical-align=\"top\" draw:textarea-horizontal-align=\"left\" draw:fit-to-size=\"false\" style:shrink-to-fit=\"false\" fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"0pt\" fo:padding-right=\"0pt\"/>",
        pt(width)
    );
    match class {
        // Placeholders keep their width (Impress lays out growing ones
        // differently).
        Some(c) => format!("presentation:style-name=\"prText\" presentation:class=\"{c}\""),
        None => format!("draw:style-name=\"{}\"", styles.graphic.get(props)),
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
        // The run in pieces in and out of links' boxes.
        let prefix = text.chars().count().saturating_sub(r.text.chars().count());
        let my = r.y - r.size * 0.3;
        let link_at = |i: usize| -> Option<&String> {
            let i = i.checked_sub(prefix)?;
            let x0 = *r.char_x.get(i)?;
            let x1 = r.char_x.get(i + 1).copied().unwrap_or(r.x1);
            let mx = (x0 + x1) / 2.0;
            styles
                .links
                .iter()
                .find(|(b, _)| b[0] <= mx && mx <= b[2] && b[1] <= my && my <= b[3])
                .map(|(_, h)| h)
        };
        let chars: Vec<char> = text.chars().collect();
        let mut start = 0;
        while start < chars.len() {
            let link = link_at(start).cloned();
            let mut end = start + 1;
            while end < chars.len() && link_at(end) == link.as_ref() {
                end += 1;
            }
            let piece: String = chars[start..end].iter().collect();
            let body = match link {
                Some(href) => format!(
                    "<text:a xlink:type=\"simple\" xlink:href=\"{}\">{}</text:a>",
                    escape(&href),
                    text_content(&piece)
                ),
                None => text_content(&piece),
            };
            let _ = write!(
                out,
                "<text:span text:style-name=\"{style}\">{body}</text:span>"
            );
            start = end;
        }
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
pub struct Para<'a> {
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
    /// The picture of a picture label: its file's name and box.
    bullet: Option<(String, [f64; 4])>,
    /// The left and right edges of the box TeX set the lines in.
    l: f64,
    r: f64,
    /// The vertical list TeX set the paragraph in (the frame's body, a
    /// column, a block's body), numbered on the page.
    list: Option<u32>,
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
                    Part::Run(_) | Part::Label(_) => break,
                    Part::Hole(Some(id)) => {
                        if let Some(&(_, b)) = regions.iter().find(|r| r.0 == *id)
                            && b[0] <= b[2]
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
    /// class, below, in the same column, set in the same vertical list.
    fn continued_by(&self, next: &Para) -> bool {
        self.class == next.class
            && self.list == next.list
            && next.first_y() > self.last_y() + 0.1
            && self.overlaps(next)
    }

    /// Whether the two paragraphs share some width.
    fn overlaps(&self, other: &Para) -> bool {
        self.l.max(other.l) < self.r.min(other.r) - 1.0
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

/// Whether a label is a word (a description list's), not a bullet or a
/// number.
fn is_word_label(label: &[&Run]) -> bool {
    let text: String = label.iter().map(|r| r.text.as_str()).collect();
    let t = text.trim().trim_start_matches(['(', '[']);
    let body: String = t.chars().take_while(|c| c.is_alphanumeric()).collect();
    body.chars().count() > 1
        && !body.chars().all(|c| c.is_ascii_digit())
        && !body.chars().all(|c| "ivxlcdm".contains(c))
        && !body.chars().all(|c| "IVXLCDM".contains(c))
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
/// `ids`: the paragraphs' ids (those animated on their own); `id`: the
/// frame's.
fn text_frame(paras: &[&Para], ids: &[Option<String>], id: &str, styles: &mut Styles) -> String {
    let Some(p0) = paras.first() else {
        return String::new();
    };
    let left = paras.iter().map(|p| p.left()).fold(f64::MAX, f64::min);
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
            .map(|(p, _)| *p)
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
                && let Some((name, b)) = &p.bullet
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
        let mut h = if n > 1 {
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
        let (mut a0, mut line_h, mut d0) = (0.0f64, h, 0.0);
        for (k, line) in p.lines.iter().enumerate() {
            let (s, _, desc) = spans(line, tab_origin, styles, &mut tabs);
            if k == 0 {
                // Where the paragraph's first baseline is in its line.
                a0 = h - desc;
                line_h = h;
                d0 = desc;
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
        // A line closer to the previous paragraph than its line height
        // (boxes stacked tightly): a smaller line height.
        if n == 1
            && let Some(c) = cursor
            && p.first_y() - a0 < c
        {
            h = (p.first_y() + d0 - c).max(d0 + 0.5);
            a0 = h - d0;
            line_h = h;
        }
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
        let pid = match &ids[k] {
            Some(i) => format!(" xml:id=\"{i}\""),
            None => String::new(),
        };
        let para_xml = format!("<text:p text:style-name=\"{pstyle}\"{pid}>{text}</text:p>");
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
        "<draw:frame draw:id=\"{id}\" xml:id=\"{id}\" {} draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:text-box>{out}</draw:text-box></draw:frame>\n",
        frame_style(
            p0.class,
            right - left,
            paras
                .iter()
                .all(|p| matches!(p.node.mark.prop("A").unwrap_or("j"), "j" | "l")),
            styles
        ),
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
        frame_style(class, width, true, styles),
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
    let &(_, bbox) = page
        .regions
        .iter()
        .find(|r| r.0 == id && r.1[0] <= r.1[2])?;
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
    Some((name, prune(&doc).into_bytes(), [x, y, x + w, y + h]))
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

/// `svg` without the attributes that name the groups of marked content.
fn strip_marks(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(i) = rest.find(" data-mark=\"") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 12..];
        rest = after.split_once('"').map_or("", |(_, r)| r);
    }
    out.push_str(rest);
    out
}

/// `svg` without the definitions nothing uses (those of the groups cut
/// out of it, ...).
fn prune(svg: &str) -> String {
    let (Some(a), Some(b)) = (svg.find("<defs>"), svg.find("</defs>")) else {
        return svg.to_owned();
    };
    let defs = &svg[a + 6..b];
    // The top-level elements of the definitions, with their ids.
    let mut elems: Vec<(Option<&str>, &str)> = Vec::new();
    let bytes = defs.as_bytes();
    let (mut i, mut depth, mut start) = (0, 0usize, 0);
    while let Some(lt) = defs[i..].find('<') {
        let at = i + lt;
        let Some(gt) = defs[at..].find('>') else {
            break;
        };
        let end = at + gt + 1;
        let closing = bytes.get(at + 1) == Some(&b'/');
        let selfclosing = bytes[end - 2] == b'/';
        if depth == 0 && !closing {
            start = at;
        }
        if closing {
            depth = depth.saturating_sub(1);
        } else if !selfclosing {
            depth += 1;
        }
        if depth == 0 {
            let e = &defs[start..end];
            let id = e
                .split_once(" id=\"")
                .and_then(|(_, r)| r.split_once('"'))
                .map(|(id, _)| id);
            elems.push((id, e));
        }
        i = end;
    }
    let body = &svg[b..];
    let refs = |text: &str, out: &mut Vec<String>| {
        for part in text.split('#').skip(1) {
            let id: String = part
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            out.push(id);
        }
    };
    let mut used: Vec<String> = Vec::new();
    refs(body, &mut used);
    let mut keep = vec![false; elems.len()];
    loop {
        let mut more = false;
        for (k, (id, e)) in elems.iter().enumerate() {
            if !keep[k] && id.is_some_and(|id| used.iter().any(|u| u == id)) {
                keep[k] = true;
                refs(e, &mut used);
                more = true;
            }
        }
        if !more {
            break;
        }
    }
    let mut out = String::with_capacity(svg.len());
    out.push_str(&svg[..a + 6]);
    out.push('\n');
    for (k, (_, e)) in elems.iter().enumerate() {
        if keep[k] {
            out.push_str(e);
            out.push('\n');
        }
    }
    out.push_str(body);
    out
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
