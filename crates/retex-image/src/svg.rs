//! SVG images: an SVG file becomes a one-page PDF file in memory, which is
//! then included like any other PDF page (sizes, boxes, caching and form
//! XObjects unchanged).
//!
//! `usvg` parses the file and resolves CSS, `use`, units, inheritance and
//! the text layout; this module writes the resulting tree as PDF:
//!
//! * groups: `cm`; opacity, blend modes, isolation and masks through
//!   transparency group form XObjects and soft masks;
//! * paths: fills (non-zero, even-odd), strokes (width, caps, joins, miter
//!   limit, dashes) in colours, gradients (axial and radial shadings,
//!   painted with `sh` inside the shape's clip; `repeat`/`reflect` by
//!   repeating the stops; stop opacities through a soft mask) and tiling
//!   patterns; a path in plain colours that occurs more than once (the
//!   same outline and paint, typically from `<use>` elements) is written
//!   once, as a form XObject drawn in each place ([`shared`]);
//! * clip paths: one clipping path made of all their shapes;
//! * images: JPEG passed through, PNG decoded (alpha as `SMask`), nested
//!   SVG images drawn in place; GIF and WebP are left out;
//! * text: the glyph outlines `usvg` produced, and over them an invisible
//!   copy of the text (rendering mode 3, a Type 3 font without glyphs and
//!   with a ToUnicode map) so that the text can be searched and copied;
//! * filters are left out (the figure is drawn without them).
//!
//! One SVG user unit (a CSS pixel, 1/96 in) is 0.75 bp, as in Inkscape's
//! PDF export.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use usvg::tiny_skia_path::{self as tsp, PathSegment};
use usvg::{BlendMode, FillRule, Group, ImageKind, Node, Paint, SpreadMethod, Transform};

use crate::Error;

/// Finds the files of a font family (all its members; the best match for
/// the weight and style is chosen among them) for SVG text.
pub type FontFinder = dyn Fn(&str) -> Vec<PathBuf> + Send + Sync;

thread_local! {
    static FINDER: RefCell<Option<Arc<FontFinder>>> = const { RefCell::new(None) };
}

/// Sets how SVG text finds its fonts (on this thread). Without a finder,
/// text in SVG files is left out.
pub fn set_font_finder(f: Arc<FontFinder>) {
    FINDER.with_borrow_mut(|x| *x = Some(f));
}

/// The version of the conversion: files in the cache that another one made
/// are not used. To be raised with a change of what [`to_pdf`] writes.
const REVISION: u32 = 1;

/// The start of a cache file: then the number of notes, and the notes and
/// the PDF file, each after its length.
const CACHE_MAGIC: &[u8; 8] = b"RTXSVG01";

thread_local! {
    static CACHE_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Sets the directory where [`to_pdf_cached`] keeps conversions (on this
/// thread). Without one, files are converted each time.
pub fn set_cache_dir(dir: Option<PathBuf>) {
    CACHE_DIR.with_borrow_mut(|d| *d = dir);
}

/// Whether the conversion of `data` depends on `data` alone: no text (and
/// so no installed font) and no images, which may be other files. What
/// cannot be told (compressed files, entities) counts as depending on
/// something else.
fn self_contained(data: &[u8]) -> bool {
    !data.starts_with(&[0x1f, 0x8b])
        && find(data, b"<!ENTITY").is_none()
        && find(data, b"feImage").is_none()
        && !data
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c == b'<' || c == b':')
            .any(|(i, _)| {
                let name = &data[i + 1..];
                name.starts_with(b"text") || name.starts_with(b"image")
            })
}

/// [`to_pdf`], from the cache if it holds the conversion of the same file
/// (a drawing with many paths can take longer than the rest of the
/// document).
pub fn to_pdf_cached(data: &[u8], dir: Option<&Path>) -> Result<Converted, Error> {
    let cache = CACHE_DIR
        .with_borrow(Clone::clone)
        .filter(|_| self_contained(data));
    let Some(cache) = cache else {
        return to_pdf(data, dir);
    };
    let hash = data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let name = format!("{hash:016x}-{:x}-r{REVISION}.svg.img", data.len());
    let path = cache.join(&name);
    if let Some(c) = std::fs::read(&path).ok().and_then(|b| from_cache(&b)) {
        return Ok(c);
    }
    let c = to_pdf(data, dir)?;
    // Written under a temporary name and renamed, so that concurrent runs
    // never read a partial file; failures are ignored.
    let process = if cfg!(target_family = "wasm") {
        // (No processes, and `id` panics.)
        0
    } else {
        std::process::id()
    };
    let tmp = cache.join(format!("{name}.{process}"));
    if std::fs::create_dir_all(&cache).is_ok()
        && std::fs::write(&tmp, to_cache(&c)).is_ok()
        && std::fs::rename(&tmp, &path).is_err()
    {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(c)
}

fn to_cache(c: &Converted) -> Vec<u8> {
    let mut out = CACHE_MAGIC.to_vec();
    out.extend_from_slice(&(c.warnings.len() as u64).to_le_bytes());
    for part in c
        .warnings
        .iter()
        .map(String::as_bytes)
        .chain([c.pdf.as_slice()])
    {
        out.extend_from_slice(&(part.len() as u64).to_le_bytes());
        out.extend_from_slice(part);
    }
    out
}

fn from_cache(data: &[u8]) -> Option<Converted> {
    fn number(d: &mut &[u8]) -> Option<usize> {
        let (n, rest) = d.split_first_chunk::<8>()?;
        *d = rest;
        usize::try_from(u64::from_le_bytes(*n)).ok()
    }
    fn part<'a>(d: &mut &'a [u8]) -> Option<&'a [u8]> {
        let n = number(d)?;
        let (part, rest) = d.split_at_checked(n)?;
        *d = rest;
        Some(part)
    }
    let mut d = data.strip_prefix(CACHE_MAGIC)?;
    let mut warnings = Vec::new();
    for _ in 0..number(&mut d)? {
        warnings.push(String::from_utf8(part(&mut d)?.to_vec()).ok()?);
    }
    let pdf = part(&mut d)?.to_vec();
    d.is_empty().then_some(Converted { pdf, warnings })
}

/// Whether `data` is an SVG file: XML whose first element is `svg`, or
/// gzip-compressed (`.svgz`) such XML.
pub fn is_svg(data: &[u8]) -> bool {
    if data.starts_with(&[0x1f, 0x8b]) {
        let mut head = Vec::new();
        let mut dec = flate2::read::GzDecoder::new(data);
        let mut buf = [0u8; 4096];
        while head.len() < 4096 {
            match std::io::Read::read(&mut dec, &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => head.extend_from_slice(&buf[..n]),
            }
        }
        return is_svg_text(&head);
    }
    is_svg_text(data)
}

fn is_svg_text(data: &[u8]) -> bool {
    let mut d = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    for _ in 0..64 {
        d = d.trim_ascii_start();
        if d.starts_with(b"<!--") {
            let Some(i) = find(d, b"-->") else {
                return false;
            };
            d = &d[i + 3..];
        } else if d.starts_with(b"<?") {
            let Some(i) = find(d, b"?>") else {
                return false;
            };
            d = &d[i + 2..];
        } else if d.starts_with(b"<!DOCTYPE") || d.starts_with(b"<!doctype") {
            // An internal subset ends with `]>`.
            let gt = find(d, b">");
            let open = find(d, b"[");
            let end = match (open, gt) {
                (Some(o), Some(g)) if o < g => find(d, b"]>").map(|i| i + 2),
                (_, g) => g.map(|i| i + 1),
            };
            let Some(i) = end else {
                return false;
            };
            d = &d[i..];
        } else {
            let name = d.strip_prefix(b"<").unwrap_or(b"");
            let name = name
                .iter()
                .position(|&b| b.is_ascii_whitespace() || b == b'>' || b == b'/')
                .map_or(name, |i| &name[..i]);
            return name == b"svg" || name.ends_with(b":svg");
        }
    }
    false
}

fn find(d: &[u8], pat: &[u8]) -> Option<usize> {
    d.windows(pat.len()).position(|w| w == pat)
}

/// A converted SVG file.
pub struct Converted {
    /// The PDF file.
    pub pdf: Vec<u8>,
    /// What could not be converted, one note each.
    pub warnings: Vec<String>,
}

/// Converts the SVG file `data` (relative references resolved against
/// `dir`) into a one-page PDF file.
pub fn to_pdf(data: &[u8], dir: Option<&Path>) -> Result<Converted, Error> {
    let opt = usvg::Options {
        resources_dir: dir.map(Path::to_path_buf),
        font_resolver: font_resolver(),
        image_href_resolver: image_resolver(),
        ..usvg::Options::default()
    };
    let tree = parse(data, &opt)?;
    let mut w = Writer::new(&tree);
    let size = tree.size();
    let (wpt, hpt) = (size.width() * 0.75, size.height() * 0.75);
    let mut c = Canvas::default();
    c.cm(Transform::from_row(0.75, 0.0, 0.0, -0.75, 0.0, hpt));
    w.children(&mut c, tree.root());
    if w.hidden && !w.drawn {
        w.warn("nothing is drawn, since every element of the SVG file has visibility hidden");
    }
    Ok(w.finish(c, [0.0, 0.0, wpt as f64, hpt as f64]))
}

/// Converts element `id` of SVG document `data` (or the whole document)
/// into a one-page PDF file, as OpenType draws an SVG glyph: the
/// document's units (font units) become `scale` PDF units, y upwards,
/// the origin in place. The page is the box of what the element draws;
/// `None` if there is no such element or it draws nothing. Relative
/// references are not resolved.
pub fn glyph_to_pdf(data: &[u8], id: Option<&str>, scale: f64) -> Result<Option<Converted>, Error> {
    let opt = usvg::Options {
        font_resolver: font_resolver(),
        image_href_resolver: image_resolver(),
        ..usvg::Options::default()
    };
    let tree = parse(data, &opt)?;
    let root;
    let node = match id {
        Some(id) => match tree.node_by_id(id) {
            Some(n) => n,
            // The element may be the `svg` element itself (observed in
            // MezenetsUnicode), which usvg keeps as no node.
            None if root_id(data).as_deref() == Some(id) => {
                root = Node::Group(Box::new(tree.root().clone()));
                &root
            }
            None => return Ok(None),
        },
        None => {
            root = Node::Group(Box::new(tree.root().clone()));
            &root
        }
    };
    let b = node.abs_stroke_bounding_box();
    if !(b.width() > 0.0 || b.height() > 0.0) {
        return Ok(None);
    }
    // The transform of the element's parent: a group's own transform is
    // written with the group.
    let parent = match node {
        Node::Group(g) => match g.transform().invert() {
            Some(inv) => g.abs_transform().pre_concat(inv),
            None => return Ok(None),
        },
        n => n.abs_transform(),
    };
    let mut w = Writer::new(&tree);
    let mut c = Canvas::default();
    c.cm(Transform::from_row(
        scale as f32,
        0.0,
        0.0,
        -scale as f32,
        0.0,
        0.0,
    ));
    c.cm(parent);
    w.node(&mut c, node);
    let s = scale;
    let media = [
        f64::from(b.left()) * s,
        -f64::from(b.bottom()) * s,
        f64::from(b.right()) * s,
        -f64::from(b.top()) * s,
    ];
    Ok(Some(w.finish(c, media)))
}

/// The `id` of the `svg` element of SVG document `data` (gzip-compressed
/// or not), if it has one.
fn root_id(data: &[u8]) -> Option<String> {
    let unzipped;
    let data = if data.starts_with(&[0x1f, 0x8b]) {
        unzipped = usvg::decompress_svgz(data).ok()?;
        &unzipped[..]
    } else {
        data
    };
    let text = std::str::from_utf8(data).ok()?;
    let opt = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..roxmltree::ParsingOptions::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, opt).ok()?;
    doc.root_element().attribute("id").map(str::to_owned)
}

/// The largest number allowed in an SVG file's geometry (in its own
/// units). usvg turns arcs, circles, ellipses and rounded corners into
/// curves whose number grows with their size, and lays text along a path
/// by its length: at sizes near 10^20 that takes hours, at 10^12 no
/// longer than at 1 (a real drawing stays far below; 10^12 px is 260 000
/// km).
const MAX_COORDINATE: f64 = 1e12;

/// The deepest nesting of elements allowed: parsing and converting
/// recurse for each level, and a file nested a million deep overflows
/// the stack (real drawings stay below a hundred).
const MAX_NESTING: usize = 1000;

/// How deep the elements of XML text `text` are nested, at most (an
/// estimate from the tags, comments, CDATA sections, processing
/// instructions and the DOCTYPE skipped).
fn nesting(text: &str) -> usize {
    let b = text.as_bytes();
    let find = |from: usize, pat: &[u8]| {
        b[from.min(b.len())..]
            .windows(pat.len())
            .position(|w| w == pat)
            .map_or(b.len(), |i| from + i + pat.len())
    };
    let (mut i, mut depth, mut max) = (0, 0usize, 0);
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &b[i..];
        if rest.starts_with(b"<!--") {
            i = find(i + 4, b"-->");
        } else if rest.starts_with(b"<![CDATA[") {
            i = find(i + 9, b"]]>");
        } else if rest.starts_with(b"<?") {
            i = find(i + 2, b"?>");
        } else if rest.starts_with(b"<!") {
            // The DOCTYPE: an internal subset ends with `]>`.
            let gt = find(i, b">");
            let open = find(i, b"[");
            i = if open < gt { find(open, b"]>") } else { gt };
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            i = find(i, b">");
        } else {
            // A start tag, its attribute values quoted.
            let mut j = i + 1;
            let mut quote = None;
            while j < b.len() {
                match (quote, b[j]) {
                    (None, b'"' | b'\'') => quote = Some(b[j]),
                    (Some(q), c) if c == q => quote = None,
                    (None, b'>') => break,
                    _ => {}
                }
                j += 1;
            }
            if b.get(j.wrapping_sub(1)) != Some(&b'/') {
                depth += 1;
                max = max.max(depth);
            }
            i = j + 1;
        }
    }
    max
}

/// The attributes whose numbers are geometry.
const GEOMETRY: &[&str] = &[
    "d",
    "points",
    "x",
    "y",
    "width",
    "height",
    "rx",
    "ry",
    "r",
    "cx",
    "cy",
    "fx",
    "fy",
    "fr",
    "x1",
    "y1",
    "x2",
    "y2",
    "viewBox",
    "markerWidth",
    "markerHeight",
    "refX",
    "refY",
    "startOffset",
    "textLength",
    "dx",
    "dy",
    "rotate",
    "stroke-dasharray",
    "stroke-dashoffset",
    "font-size",
    "letter-spacing",
    "word-spacing",
    "baseline-shift",
    "transform",
    "gradientTransform",
    "patternTransform",
];

/// Whether the skews of transform `t` are below 89.9999 degrees, whose
/// tangent (the factor of the skew) is 10^6: `skewY(90)` scales by
/// 10^16 (the numbers of transforms are checked with the others).
fn skews_in_range(t: &str) -> bool {
    t.split("skew").skip(1).all(|r| {
        numbers(r)
            .next()
            .is_none_or(|a| a.to_radians().tan().abs() < 1e6)
    })
}

/// The SVG file `data` (gzip-compressed or not) as usvg's tree.
fn parse(data: &[u8], opt: &usvg::Options) -> Result<usvg::Tree, Error> {
    let svg_err = |e: usvg::Error| Error::Malformed(format!("SVG: {e}"));
    let unzipped;
    let data = if data.starts_with(&[0x1f, 0x8b]) {
        unzipped = usvg::decompress_svgz(data).map_err(svg_err)?;
        &unzipped[..]
    } else {
        data
    };
    let text = std::str::from_utf8(data).map_err(|_| svg_err(usvg::Error::NotAnUtf8Str))?;
    if nesting(text) > MAX_NESTING {
        return Err(Error::Malformed(format!(
            "SVG: elements are nested more than {MAX_NESTING} deep"
        )));
    }
    let xml_opt = || roxmltree::ParsingOptions {
        allow_dtd: true,
        ..roxmltree::ParsingOptions::default()
    };
    let blanked: String;
    let mut doc = roxmltree::Document::parse_with_options(text, xml_opt())
        .map_err(|e| svg_err(usvg::Error::ParsingFailed(e)))?;
    // Filters are left out of the PDF; an feImage drawing an element of
    // the file can make usvg recurse without end (the element uses the
    // filter), so its reference is blanked.
    let refs = fe_image_refs(&doc);
    if !refs.is_empty() {
        let mut t = text.as_bytes().to_vec();
        for r in refs {
            t[r].fill(b' ');
        }
        blanked = String::from_utf8(t).map_err(|_| svg_err(usvg::Error::NotAnUtf8Str))?;
        doc = roxmltree::Document::parse_with_options(&blanked, xml_opt())
            .map_err(|e| svg_err(usvg::Error::ParsingFailed(e)))?;
    }
    if !geometry_in_range(&doc) {
        return Err(Error::Malformed(
            "SVG: the drawing has coordinates of 10^12 or more, or strokes 10^6 wide".to_owned(),
        ));
    }
    if patterns_recurse(&doc) {
        return Err(Error::Malformed(
            "SVG: a pattern is painted with itself".to_owned(),
        ));
    }
    // usvg panics on some damaged files (sizes that overflow).
    crate::contained(|| usvg::Tree::from_xmltree(&doc, opt))
        .ok_or_else(|| Error::Malformed("SVG: the file cannot be read (damaged)".to_owned()))?
        .map_err(svg_err)
}

/// The widest stroke allowed: tiny-skia strokes a path in single
/// precision, and from widths near 10^7 its subdivision takes seconds to
/// hours (10^6 px is 260 m).
const MAX_STROKE_WIDTH: f64 = 1e6;

/// Whether every number in the geometry of `doc` is below
/// [`MAX_COORDINATE`], and every stroke width below [`MAX_STROKE_WIDTH`]
/// (as an attribute or in a `style`).
fn geometry_in_range(doc: &roxmltree::Document) -> bool {
    // A width in percent is of the viewport (its diagonal): at most of
    // the largest one.
    let viewport = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "svg")
        .flat_map(|n| ["width", "height", "viewBox"].map(|a| n.attribute(a)))
        .flatten()
        .flat_map(numbers)
        .fold(1000.0f64, |m, v| m.max(v.abs()));
    let narrow = |v: &str| {
        let scale = if v.contains('%') {
            viewport * 1.5 / 100.0
        } else {
            1.0
        };
        finite(v) && numbers(v).all(|w| (w * scale).abs() < MAX_STROKE_WIDTH)
    };
    doc.descendants().all(|n| {
        n.attributes()
            .filter(|a| GEOMETRY.contains(&a.name()))
            .all(|a| {
                finite(a.value())
                    && numbers(a.value()).all(|v| v.abs() < MAX_COORDINATE)
                    && (!a.name().ends_with("ransform") || skews_in_range(a.value()))
            })
            && n.attribute("stroke-width").is_none_or(narrow)
            && n.attribute("style").is_none_or(|st| {
                st.split(';').all(|d| match d.split_once(':') {
                    Some((k, v)) if k.trim() == "stroke-width" => narrow(v),
                    _ => true,
                })
            })
    })
}

/// Where the values of the references of `feImage` filter primitives to
/// elements of `doc` (`href="#id"`) are in its text.
fn fe_image_refs(doc: &roxmltree::Document) -> Vec<std::ops::Range<usize>> {
    doc.descendants()
        .filter(|n| n.tag_name().name() == "feImage")
        .flat_map(|n| {
            n.attributes()
                .filter(|a| a.name() == "href" && a.value().trim_start().starts_with('#'))
                .map(|a| a.range_value())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The ids that the paint property `prop` (`fill` or `stroke`) of
/// element `n` refers to, as an attribute or in its `style`, if it sets
/// the property.
fn paint_ref<'a>(n: roxmltree::Node<'a, '_>, prop: &str) -> Option<Vec<&'a str>> {
    let mut found: Option<Vec<&'a str>> = None;
    if let Some(v) = n.attribute(prop) {
        found = Some(url_ids(v).collect());
    }
    if let Some(style) = n.attribute("style") {
        for decl in style.split(';') {
            if let Some((k, v)) = decl.split_once(':')
                && k.trim() == prop
            {
                found = Some(url_ids(v).collect());
            }
        }
    }
    found
}

/// The ids in the `url(#id)` references of `v`.
fn url_ids(v: &str) -> impl Iterator<Item = &str> {
    v.split("url(").skip(1).filter_map(|r| {
        let r = r.trim_start().trim_start_matches(['"', '\'']);
        let id = r.strip_prefix('#')?;
        let end = id.find(|c: char| c == ')' || c == '"' || c == '\'' || c.is_whitespace())?;
        Some(&id[..end])
    })
}

/// Whether a pattern of `doc` is painted with itself: its content uses
/// it, or a pattern that uses it, also through paint it inherits from
/// the pattern's ancestors (usvg recurses without end on those inherited
/// cycles and overflows the stack). Paint set by style sheets is not
/// seen.
fn patterns_recurse(doc: &roxmltree::Document) -> bool {
    use std::collections::HashMap;
    let mut edges: HashMap<&str, Vec<&str>> = HashMap::new();
    for p in doc
        .descendants()
        .filter(|n| n.tag_name().name() == "pattern")
    {
        let Some(id) = p.attribute("id") else {
            continue;
        };
        let mut to = Vec::new();
        // Inherited by the content that does not set its own: the
        // nearest fill and stroke.
        for prop in ["fill", "stroke"] {
            let inherits = p.descendants().skip(1).any(|d| {
                d.is_element()
                    && d.ancestors()
                        .take_while(|a| *a != p)
                        .all(|a| paint_ref(a, prop).is_none())
            });
            if inherits && let Some(ids) = p.ancestors().find_map(|a| paint_ref(a, prop)) {
                to.extend(ids);
            }
        }
        for d in p.descendants().skip(1) {
            for prop in ["fill", "stroke"] {
                to.extend(paint_ref(d, prop).unwrap_or_default());
            }
        }
        // The template whose content it takes.
        let href = p
            .attribute("href")
            .or_else(|| p.attribute(("http://www.w3.org/1999/xlink", "href")));
        if let Some(h) = href.and_then(|h| h.strip_prefix('#')) {
            to.push(h);
        }
        edges.entry(id).or_default().extend(to);
    }
    // A cycle, by depth-first search (0: not seen, 1: on the path, 2: done).
    let mut state: HashMap<&str, u8> = HashMap::new();
    fn visit<'a>(
        id: &'a str,
        edges: &HashMap<&'a str, Vec<&'a str>>,
        state: &mut HashMap<&'a str, u8>,
    ) -> bool {
        match state.get(id) {
            Some(1) => return true,
            Some(2) => return false,
            _ => {}
        }
        state.insert(id, 1);
        for &next in edges.get(id).into_iter().flatten() {
            if edges.contains_key(next) && visit(next, edges, state) {
                return true;
            }
        }
        state.insert(id, 2);
        false
    }
    let ids: Vec<&str> = edges.keys().copied().collect();
    ids.into_iter().any(|id| visit(id, &edges, &mut state))
}

/// Whether `s` spells no infinite or undefined number (`inf`, `NaN`),
/// which usvg's parser reads.
fn finite(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    !l.contains("inf") && !l.contains("nan")
}

/// The numbers in `s` (SVG's syntax: `1e5`, `-.5`, `1-2` is two numbers).
fn numbers(s: &str) -> impl Iterator<Item = f64> + '_ {
    let b = s.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < b.len() {
            let start = i;
            let digit = |j: usize| b.get(j).is_some_and(u8::is_ascii_digit);
            let mut j = i;
            if matches!(b[j], b'+' | b'-') {
                j += 1;
            }
            let int = j;
            while digit(j) {
                j += 1;
            }
            let mut frac = false;
            if b.get(j) == Some(&b'.') && digit(j + 1) {
                j += 1;
                while digit(j) {
                    j += 1;
                }
                frac = true;
            }
            if j == int && !frac {
                i = start + 1;
                continue;
            }
            if matches!(b.get(j), Some(b'e' | b'E')) {
                let mut k = j + 1;
                if matches!(b.get(k), Some(b'+' | b'-')) {
                    k += 1;
                }
                if digit(k) {
                    while digit(k) {
                        k += 1;
                    }
                    j = k;
                }
            }
            i = j;
            if let Ok(v) = s[start..j].parse::<f64>() {
                return Some(v);
            }
        }
        None
    })
}

/// usvg's image loading, with nested SVG images refused when their
/// geometry is out of range (see [`MAX_COORDINATE`]) or their elements
/// nested too deeply (see [`MAX_NESTING`]), and references to
/// anything but regular files (devices, directories) ignored.
fn image_resolver() -> usvg::ImageHrefResolver<'static> {
    let data = usvg::ImageHrefResolver::default_data_resolver();
    let string = usvg::ImageHrefResolver::default_string_resolver();
    let acceptable = |d: &[u8]| -> bool {
        if !is_svg(d) {
            return true;
        }
        let unzipped;
        let d = if d.starts_with(&[0x1f, 0x8b]) {
            match usvg::decompress_svgz(d) {
                Ok(u) => {
                    unzipped = u;
                    &unzipped[..]
                }
                Err(_) => return false,
            }
        } else {
            d
        };
        let xml_opt = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..roxmltree::ParsingOptions::default()
        };
        std::str::from_utf8(d)
            .ok()
            .filter(|t| nesting(t) <= MAX_NESTING)
            .and_then(|t| roxmltree::Document::parse_with_options(t, xml_opt).ok())
            .is_some_and(|doc| {
                geometry_in_range(&doc) && !patterns_recurse(&doc) && fe_image_refs(&doc).is_empty()
            })
    };
    usvg::ImageHrefResolver {
        resolve_data: Box::new(move |mime, d, opt| {
            if acceptable(&d) {
                data(mime, d, opt)
            } else {
                None
            }
        }),
        resolve_string: Box::new(move |href, opt| {
            // Regular files only: a device (`/dev/zero`) is read forever.
            let path = opt.get_abs_path(Path::new(href));
            if !path.is_file() {
                return None;
            }
            match std::fs::read(&path) {
                Ok(d) if acceptable(&d) => string(href, opt),
                _ => None,
            }
        }),
    }
}

/// Generic families, as the fonts a Linux desktop would choose, then the
/// faces of a TeX tree (which may have none of the desktop's fonts).
const SERIF: &[&str] = &[
    "DejaVu Serif",
    "Liberation Serif",
    "Noto Serif",
    "TeX Gyre Termes",
    "Latin Modern Roman",
];
const SANS: &[&str] = &[
    "DejaVu Sans",
    "Liberation Sans",
    "Noto Sans",
    "TeX Gyre Heros",
    "Latin Modern Sans",
];
const MONO: &[&str] = &[
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Noto Sans Mono",
    "TeX Gyre Cursor",
    "Latin Modern Mono",
];

/// The generic family a font family's name suggests, for a family that
/// cannot be loaded: monospace for code fonts, serif for the names of
/// serif faces, sans-serif otherwise.
fn guessed_generic(name: &str) -> usvg::FontFamily {
    let n = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["mono", "courier", "code", "consol", "typewriter", "menlo"]) {
        usvg::FontFamily::Monospace
    } else if !has(&["sans"])
        && has(&[
            "serif",
            "times",
            "roman",
            "garamond",
            "georgia",
            "palatino",
            "baskerville",
            "bodoni",
            "caslon",
            "cambria",
            "book",
            "minion",
            "charter",
            "didot",
        ])
    {
        usvg::FontFamily::Serif
    } else {
        usvg::FontFamily::SansSerif
    }
}

/// usvg's font selection, loading the font files the finder names on
/// demand (instead of all installed fonts up front).
fn font_resolver() -> usvg::FontResolver<'static> {
    let Some(finder) = FINDER.with_borrow(Clone::clone) else {
        return usvg::FontResolver::default();
    };
    let loaded: Arc<Mutex<HashSet<PathBuf>>> = Arc::default();
    let load = {
        let loaded = loaded.clone();
        let finder = finder.clone();
        move |db: &mut Arc<usvg::fontdb::Database>, name: &str| -> bool {
            let files = finder(name);
            let mut l = loaded
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for path in &files {
                if l.insert(path.clone())
                    && let Ok(data) = std::fs::read(path)
                {
                    Arc::make_mut(db).load_font_data(data);
                }
            }
            !files.is_empty()
        }
    };
    let load = Arc::new(load);
    let load2 = load.clone();
    let generic = move |db: &mut Arc<usvg::fontdb::Database>| {
        for (list, set) in [(SERIF, 0), (SANS, 1), (MONO, 2)] {
            if let Some(name) = list.iter().find(|n| load(db, n)) {
                let db = Arc::make_mut(db);
                match set {
                    0 => {
                        db.set_serif_family(*name);
                        db.set_cursive_family(*name);
                        db.set_fantasy_family(*name);
                    }
                    1 => db.set_sans_serif_family(*name),
                    _ => db.set_monospace_family(*name),
                }
            }
        }
    };
    let generic = Arc::new(generic);
    let generic2 = generic.clone();
    let default_font = usvg::FontResolver::default_font_selector();
    let default_fallback = usvg::FontResolver::default_fallback_selector();
    usvg::FontResolver {
        select_font: Box::new(move |font, db| {
            // usvg falls back to its serif family when none of the
            // families can be had: a family the finder cannot load is
            // replaced by the generic family its name suggests, and the
            // last fallback is sans-serif.
            let mut found = false;
            let mut first_named = None;
            for f in font.families() {
                match f {
                    usvg::FontFamily::Named(name) => {
                        found |= load2(db, name);
                        first_named.get_or_insert(name.as_str());
                    }
                    _ => found = true,
                }
            }
            generic(db);
            if found {
                return default_font(font, db);
            }
            let wanted = first_named.map_or(usvg::FontFamily::SansSerif, guessed_generic);
            let name = match wanted {
                usvg::FontFamily::Serif => return default_font(font, db),
                usvg::FontFamily::Monospace => db.family_name(&usvg::fontdb::Family::Monospace),
                _ => db.family_name(&usvg::fontdb::Family::SansSerif),
            }
            .to_owned();
            let serif = db.family_name(&usvg::fontdb::Family::Serif).to_owned();
            Arc::make_mut(db).set_serif_family(name);
            let id = default_font(font, db);
            Arc::make_mut(db).set_serif_family(serif);
            id
        }),
        select_fallback: Box::new(move |c, used, db| {
            generic2(db);
            default_fallback(c, used, db)
        }),
    }
}

/// The objects of the PDF file being written.
#[derive(Default)]
struct Pdf {
    objs: Vec<Option<Vec<u8>>>,
}

impl Pdf {
    fn reserve(&mut self) -> usize {
        self.objs.push(None);
        self.objs.len()
    }

    fn set(&mut self, id: usize, body: impl Into<Vec<u8>>) {
        self.objs[id - 1] = Some(body.into());
    }

    fn add(&mut self, body: impl Into<Vec<u8>>) -> usize {
        self.objs.push(Some(body.into()));
        self.objs.len()
    }

    /// A Flate-compressed stream with the dictionary entries `dict`.
    fn stream(&mut self, dict: &str, data: &[u8]) -> usize {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = z.write_all(data);
        let data = z.finish().unwrap_or_default();
        self.raw_stream(&format!("{dict}/Filter/FlateDecode"), &data)
    }

    /// A stream written as is (`dict` names its filter, if any).
    fn raw_stream(&mut self, dict: &str, data: &[u8]) -> usize {
        let mut body = format!("<<{dict}/Length {}>>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.add(body)
    }

    fn finish(self, root: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::with_capacity(self.objs.len());
        for (i, o) in self.objs.iter().enumerate() {
            offsets.push(out.len());
            let _ = writeln!(out, "{} 0 obj", i + 1);
            out.extend_from_slice(o.as_deref().unwrap_or(b"null"));
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let _ = write!(
            out,
            "xref\n0 {}\n0000000000 65535 f \n",
            self.objs.len() + 1
        );
        for o in offsets {
            let _ = writeln!(out, "{o:010} 00000 n ");
        }
        let _ = write!(
            out,
            "trailer\n<</Size {}/Root {root} 0 R>>\nstartxref\n{xref}\n%%EOF\n",
            self.objs.len() + 1
        );
        out
    }
}

/// A number as PDF writes it: at most four decimals, no trailing zeros.
fn n(v: f32) -> String {
    let mut s = String::with_capacity(12);
    push_n(&mut s, v);
    s
}

/// Appends [`n`]`(v)` to `out`: a drawing has hundreds of thousands of
/// numbers.
fn push_n(out: &mut String, v: f32) {
    if !v.is_finite() {
        out.push('0');
        return;
    }
    // From 2^24 on, single precision has no fractions; the exact digits
    // of a huge number take long to compute, its shortest form does not.
    if v.abs() >= 1e7 {
        let _ = write!(out, "{v}");
        return;
    }
    // In ten-thousandths, exactly (a single-precision number times 10^4 is
    // exact in double precision), rounded half to even: the digits
    // `{:.4}` writes, without its slow exact formatting.
    let x = (f64::from(v) * 10000.0).round_ties_even() as i64;
    if x < 0 {
        out.push('-');
    }
    // The digits from the last one on: at most 11, and the point.
    let mut a = x.unsigned_abs();
    let mut digits = ['0'; 16];
    let mut i = digits.len();
    let mut decimals = 4;
    while decimals > 0 && a % 10 == 0 {
        a /= 10;
        decimals -= 1;
    }
    let point = decimals > 0;
    loop {
        if point && decimals == 0 {
            i -= 1;
            digits[i] = '.';
        }
        i -= 1;
        digits[i] = char::from(b'0' + (a % 10) as u8);
        a /= 10;
        decimals -= 1;
        if a == 0 && decimals < 0 {
            break;
        }
    }
    out.extend(&digits[i..]);
}

/// [`n`] as it was written before: the reference of its test.
#[cfg(test)]
fn n_exact(v: f32) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    if v.abs() >= 1e7 {
        return format!("{v}");
    }
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn matrix(t: Transform) -> String {
    format!(
        "{} {} {} {} {} {}",
        n(t.sx),
        n(t.ky),
        n(t.kx),
        n(t.sy),
        n(t.tx),
        n(t.ty)
    )
}

/// The resources of one content stream, by object number.
#[derive(Default)]
struct Resources {
    gs: Vec<usize>,
    xobject: Vec<usize>,
    shading: Vec<usize>,
    pattern: Vec<usize>,
    font: Vec<usize>,
}

fn index_of(v: &mut Vec<usize>, id: usize) -> usize {
    v.iter().position(|&x| x == id).unwrap_or_else(|| {
        v.push(id);
        v.len() - 1
    })
}

impl Resources {
    fn dict(&self) -> String {
        let mut s = String::from("<<");
        for (key, prefix, ids) in [
            ("ExtGState", "G", &self.gs),
            ("XObject", "X", &self.xobject),
            ("Shading", "S", &self.shading),
            ("Pattern", "P", &self.pattern),
            ("Font", "F", &self.font),
        ] {
            if ids.is_empty() {
                continue;
            }
            let _ = write!(s, "/{key}<<");
            for (i, id) in ids.iter().enumerate() {
                let _ = write!(s, "/{prefix}{i} {id} 0 R");
            }
            s.push_str(">>");
        }
        s.push_str(">>");
        s
    }
}

/// One content stream being written, with the transformation from its
/// own default space to the current one (for tiling patterns, whose
/// matrix is relative to the default space).
#[derive(Default)]
struct Canvas {
    ops: String,
    res: Resources,
    ctm: Transform,
    saved: Vec<Transform>,
}

impl Canvas {
    fn op(&mut self, s: &str) {
        self.ops.push_str(s);
        self.ops.push('\n');
    }

    fn save(&mut self) {
        self.saved.push(self.ctm);
        self.op("q");
    }

    fn restore(&mut self) {
        self.ctm = self.saved.pop().unwrap_or_default();
        self.op("Q");
    }

    fn cm(&mut self, t: Transform) {
        if t.is_identity() {
            return;
        }
        self.ctm = self.ctm.pre_concat(t);
        let m = matrix(t);
        self.op(&format!("{m} cm"));
    }

    fn gs(&mut self, id: usize) {
        let i = index_of(&mut self.res.gs, id);
        self.op(&format!("/G{i} gs"));
    }

    fn xobject(&mut self, id: usize) {
        let i = index_of(&mut self.res.xobject, id);
        self.op(&format!("/X{i} Do"));
    }

    /// Path operator `op` with the coordinates of `points`.
    fn segment(&mut self, points: &[tsp::Point], op: &str) {
        for a in points {
            push_n(&mut self.ops, a.x);
            self.ops.push(' ');
            push_n(&mut self.ops, a.y);
            self.ops.push(' ');
        }
        self.op(op);
    }

    fn path(&mut self, p: &tsp::Path) {
        let mut last = tsp::Point::zero();
        for seg in p.segments() {
            match seg {
                PathSegment::MoveTo(a) => {
                    self.segment(&[a], "m");
                    last = a;
                }
                PathSegment::LineTo(a) => {
                    self.segment(&[a], "l");
                    last = a;
                }
                PathSegment::QuadTo(b, a) => {
                    // The cubic with the same curve.
                    let k = 2.0 / 3.0;
                    let c1 = tsp::Point::from_xy(
                        last.x + (b.x - last.x) * k,
                        last.y + (b.y - last.y) * k,
                    );
                    let c2 = tsp::Point::from_xy(a.x + (b.x - a.x) * k, a.y + (b.y - a.y) * k);
                    self.segment(&[c1, c2, a], "c");
                    last = a;
                }
                PathSegment::CubicTo(b, c, a) => {
                    self.segment(&[b, c, a], "c");
                    last = a;
                }
                PathSegment::Close => self.op("h"),
            }
        }
    }
}

struct Writer<'a> {
    pdf: Pdf,
    warnings: Vec<String>,
    tree: &'a usvg::Tree,
    /// The invisible text fonts: object number and the text of each code
    /// (from 1).
    text_fonts: Vec<(usize, Vec<String>)>,
    text_codes: HashMap<String, (usize, u8)>,
    upem: HashMap<usvg::fontdb::ID, f32>,
    empty_glyph: Option<usize>,
    /// Whether the page uses transparency (and gets a page group).
    transparency: bool,
    /// Whether a shape, image or glyph was drawn.
    drawn: bool,
    /// Whether a shape, image or glyph was left out for its `visibility`.
    hidden: bool,
    /// How often each path of the tree occurs, by [`shape_key`].
    shape_counts: HashMap<String, usize>,
    /// The form XObjects of the paths written once (see [`shared`]).
    shape_forms: HashMap<String, usize>,
}

impl<'a> Writer<'a> {
    fn new(tree: &'a usvg::Tree) -> Self {
        let mut w = Writer {
            pdf: Pdf::default(),
            warnings: Vec::new(),
            tree,
            text_fonts: Vec::new(),
            text_codes: HashMap::new(),
            upem: HashMap::new(),
            empty_glyph: None,
            transparency: false,
            drawn: false,
            hidden: false,
            shape_counts: HashMap::new(),
            shape_forms: HashMap::new(),
        };
        count_shapes(tree.root(), &mut w.shape_counts);
        w
    }

    /// The PDF file of one page, `media` its MediaBox, drawn by `c`.
    fn finish(mut self, c: Canvas, media: [f64; 4]) -> Converted {
        let catalog = self.pdf.reserve();
        let pages = self.pdf.reserve();
        let page = self.pdf.reserve();
        let res = c.res.dict();
        let contents = self.pdf.stream("", c.ops.as_bytes());
        self.finish_text_fonts();
        self.pdf
            .set(catalog, format!("<</Type/Catalog/Pages {pages} 0 R>>"));
        self.pdf
            .set(pages, format!("<</Type/Pages/Kids[{page} 0 R]/Count 1>>"));
        let group = if self.transparency {
            "/Group<</S/Transparency/CS/DeviceRGB>>"
        } else {
            ""
        };
        let m = media.map(|v| n(v as f32));
        self.pdf.set(
            page,
            format!(
                "<</Type/Page/Parent {pages} 0 R/MediaBox[{} {} {} {}]{group}/Resources {res}/Contents {contents} 0 R>>",
                m[0], m[1], m[2], m[3]
            ),
        );
        Converted {
            pdf: self.pdf.finish(catalog),
            warnings: self.warnings,
        }
    }

    fn warn(&mut self, msg: &str) {
        if !self.warnings.iter().any(|w| w == msg) {
            self.warnings.push(msg.to_owned());
        }
    }

    fn children(&mut self, c: &mut Canvas, g: &Group) {
        for node in g.children() {
            self.node(c, node);
        }
    }

    fn node(&mut self, c: &mut Canvas, node: &Node) {
        match node {
            Node::Group(g) => self.group(c, g),
            Node::Path(p) => self.path(c, p),
            Node::Image(i) => self.image(c, i),
            Node::Text(t) => {
                self.group(c, t.flattened());
                self.invisible_text(c, t);
            }
        }
    }

    fn group(&mut self, c: &mut Canvas, g: &Group) {
        if !g.filters().is_empty() {
            self.warn("SVG filters are not supported; the image is drawn without them");
        }
        c.save();
        c.cm(g.transform());
        match g.clip_path() {
            Some(cp) if clip_is_simple(cp) => {
                self.clip(c, cp);
                self.group_body(c, g);
            }
            Some(cp) => {
                // The group drawn through an alpha mask of the clip's shapes.
                let bbox = g.layer_bounding_box().to_rect();
                let mut inner = Canvas::default();
                self.group_body(&mut inner, g);
                let form = self.form(inner, bbox, true, false);
                let smask = self.clip_mask(cp, bbox);
                self.transparency = true;
                let gs = self.pdf.add(format!("<</SMask {smask}>>"));
                c.gs(gs);
                c.xobject(form);
            }
            None => self.group_body(c, g),
        }
        c.restore();
    }

    /// The group's children, with its opacity, blend mode and mask.
    fn group_body(&mut self, c: &mut Canvas, g: &Group) {
        let alpha = g.opacity().get();
        let blend = g.blend_mode();
        if alpha < 1.0 || blend != BlendMode::Normal || g.mask().is_some() || g.isolate() {
            self.transparency = true;
            let bbox = g.layer_bounding_box().to_rect();
            let mut inner = Canvas::default();
            self.children(&mut inner, g);
            // Opacity and masks isolate the group (SVG 2 compositing).
            let isolated = g.isolate() || alpha < 1.0 || g.mask().is_some();
            let form = self.form(inner, bbox, true, isolated);
            let mut gs = String::from("<<");
            if alpha < 1.0 {
                let _ = write!(gs, "/ca {}/CA {}", n(alpha), n(alpha));
            }
            if blend != BlendMode::Normal {
                let _ = write!(gs, "/BM/{}", blend_name(blend));
            }
            if let Some(m) = g.mask() {
                let smask = self.smask(m);
                let _ = write!(gs, "/SMask {smask}");
            }
            gs.push_str(">>");
            let gs = self.pdf.add(gs);
            c.gs(gs);
            c.xobject(form);
        } else {
            self.children(c, g);
        }
    }

    /// A form XObject from `inner`, a transparency group if `group`.
    fn form(&mut self, inner: Canvas, bbox: tsp::Rect, group: bool, isolated: bool) -> usize {
        let res = inner.res.dict();
        let mut dict = format!(
            "/Type/XObject/Subtype/Form/BBox[{} {} {} {}]/Resources {res}",
            n(bbox.left()),
            n(bbox.top()),
            n(bbox.right()),
            n(bbox.bottom())
        );
        if group {
            dict.push_str("/Group<</S/Transparency/CS/DeviceRGB");
            if isolated {
                dict.push_str("/I true");
            }
            dict.push_str(">>");
        }
        self.pdf.stream(&dict, inner.ops.as_bytes())
    }

    /// A soft mask dictionary for `m`.
    fn smask(&mut self, m: &usvg::Mask) -> String {
        let r = m.rect().to_rect();
        let mut inner = Canvas::default();
        inner.op(&format!(
            "{} {} {} {} re W n",
            n(r.x()),
            n(r.y()),
            n(r.width()),
            n(r.height())
        ));
        if let Some(m2) = m.mask() {
            let mut sub = Canvas::default();
            self.children(&mut sub, m.root());
            let form = self.form(sub, r, true, false);
            let smask = self.smask(m2);
            let gs = self.pdf.add(format!("<</SMask {smask}>>"));
            inner.gs(gs);
            inner.xobject(form);
        } else {
            self.children(&mut inner, m.root());
        }
        let form = self.form(inner, r, true, false);
        let kind = match m.kind() {
            usvg::MaskType::Luminance => "Luminosity",
            usvg::MaskType::Alpha => "Alpha",
        };
        format!("<</Type/Mask/S/{kind}/G {form} 0 R>>")
    }

    /// Clips to `cp` (see [`clip_is_simple`]): one clipping path.
    fn clip(&mut self, c: &mut Canvas, cp: &usvg::ClipPath) {
        if let Some(inner) = cp.clip_path() {
            self.clip(c, inner);
        }
        let mut shapes = Vec::new();
        clip_shapes(cp.root(), cp.transform(), &mut shapes);
        let Some((p, rule)) = shapes.first() else {
            c.op("0 0 0 0 re W n");
            return;
        };
        c.path(p);
        c.op(if *rule == FillRule::EvenOdd {
            "W* n"
        } else {
            "W n"
        });
    }

    /// An alpha soft mask of the shapes of `cp`, each with its clip rule
    /// and its own clip path, covering `bbox`.
    fn clip_mask(&mut self, cp: &usvg::ClipPath, bbox: tsp::Rect) -> String {
        let mut m = Canvas::default();
        match cp.clip_path() {
            Some(inner) if clip_is_simple(inner) => {
                self.clip(&mut m, inner);
                self.clip_shapes_drawn(&mut m, cp, bbox);
            }
            Some(inner) => {
                let mut sub = Canvas::default();
                self.clip_shapes_drawn(&mut sub, cp, bbox);
                let form = self.form(sub, bbox, true, false);
                let smask = self.clip_mask(inner, bbox);
                let gs = self.pdf.add(format!("<</SMask {smask}>>"));
                m.gs(gs);
                m.xobject(form);
            }
            None => self.clip_shapes_drawn(&mut m, cp, bbox),
        }
        let form = self.form(m, bbox, true, false);
        format!("<</Type/Mask/S/Alpha/G {form} 0 R>>")
    }

    fn clip_shapes_drawn(&mut self, m: &mut Canvas, cp: &usvg::ClipPath, bbox: tsp::Rect) {
        m.save();
        m.cm(cp.transform());
        m.op("0 g");
        let bbox = cp
            .transform()
            .invert()
            .and_then(|t| bbox.transform(t))
            .unwrap_or(bbox);
        self.clip_fill(m, cp.root(), bbox);
        m.restore();
    }

    /// Fills the shapes of a clip path's group (opaque, for an alpha mask).
    fn clip_fill(&mut self, m: &mut Canvas, g: &Group, bbox: tsp::Rect) {
        for node in g.children() {
            match node {
                Node::Path(p) if p.is_visible() => {
                    m.path(p.data());
                    let rule = p.fill().map_or(FillRule::NonZero, usvg::Fill::rule);
                    m.op(if rule == FillRule::EvenOdd { "f*" } else { "f" });
                }
                Node::Group(g2) => {
                    m.save();
                    m.cm(g2.transform());
                    let bbox = g2
                        .transform()
                        .invert()
                        .and_then(|t| bbox.transform(t))
                        .unwrap_or(bbox);
                    match g2.clip_path() {
                        Some(cp2) if clip_is_simple(cp2) => {
                            self.clip(m, cp2);
                            self.clip_fill(m, g2, bbox);
                        }
                        Some(cp2) => {
                            let mut sub = Canvas::default();
                            sub.op("0 g");
                            self.clip_fill(&mut sub, g2, bbox);
                            let form = self.form(sub, bbox, true, false);
                            let smask = self.clip_mask(cp2, bbox);
                            let gs = self.pdf.add(format!("<</SMask {smask}>>"));
                            m.gs(gs);
                            m.xobject(form);
                        }
                        None => self.clip_fill(m, g2, bbox),
                    }
                    m.restore();
                }
                Node::Text(t) => self.clip_fill(m, t.flattened(), bbox),
                _ => {}
            }
        }
    }

    fn path(&mut self, c: &mut Canvas, p: &usvg::Path) {
        if !p.is_visible() {
            self.hidden = true;
            return;
        }
        self.drawn = true;
        if let Some(key) = shape_key(p)
            && shared(&key, self.shape_counts.get(&key).copied().unwrap_or(0))
        {
            let id = match self.shape_forms.get(&key) {
                Some(&id) => id,
                None => {
                    let mut inner = Canvas::default();
                    self.paint_path(&mut inner, p);
                    let id = self.form(inner, form_bbox(p), false, false);
                    self.shape_forms.insert(key, id);
                    id
                }
            };
            c.xobject(id);
            return;
        }
        self.paint_path(c, p);
    }

    /// Fills and strokes `p` in the order it asks for.
    fn paint_path(&mut self, c: &mut Canvas, p: &usvg::Path) {
        match p.paint_order() {
            usvg::PaintOrder::FillAndStroke => {
                self.fill(c, p);
                self.stroke(c, p);
            }
            usvg::PaintOrder::StrokeAndFill => {
                self.stroke(c, p);
                self.fill(c, p);
            }
        }
    }

    fn opacity_gs(&mut self, c: &mut Canvas, key: &str, alpha: f32) {
        if alpha < 1.0 {
            self.transparency = true;
            let gs = self.pdf.add(format!("<</{key} {}>>", n(alpha)));
            c.gs(gs);
        }
    }

    fn fill(&mut self, c: &mut Canvas, p: &usvg::Path) {
        let Some(f) = p.fill() else {
            return;
        };
        let op = if f.rule() == FillRule::EvenOdd {
            "f*"
        } else {
            "f"
        };
        match f.paint() {
            Paint::Color(col) => {
                c.save();
                self.opacity_gs(c, "ca", f.opacity().get());
                c.op(&format!("{} rg", rgb(*col)));
                c.path(p.data());
                c.op(op);
                c.restore();
            }
            Paint::Pattern(pat) => {
                let bounds = p.data().bounds();
                self.with_opacity(c, f.opacity().get(), bounds, |w, c| {
                    let id = w.pattern(c, pat);
                    let i = index_of(&mut c.res.pattern, id);
                    c.op(&format!("/Pattern cs /P{i} scn"));
                    c.path(p.data());
                    c.op(op);
                });
            }
            paint => self.gradient_fill(c, p.data(), f.rule(), paint, f.opacity().get()),
        }
    }

    fn stroke(&mut self, c: &mut Canvas, p: &usvg::Path) {
        let Some(s) = p.stroke() else {
            return;
        };
        match s.paint() {
            Paint::Color(col) => {
                c.save();
                self.opacity_gs(c, "CA", s.opacity().get());
                stroke_params(c, s);
                c.op(&format!("{} RG", rgb(*col)));
                c.path(p.data());
                c.op("S");
                c.restore();
            }
            Paint::Pattern(pat) => {
                let bounds = p.stroke_bounding_box();
                self.with_opacity(c, s.opacity().get(), bounds, |w, c| {
                    stroke_params(c, s);
                    let id = w.pattern(c, pat);
                    let i = index_of(&mut c.res.pattern, id);
                    c.op(&format!("/Pattern CS /P{i} SCN"));
                    c.path(p.data());
                    c.op("S");
                });
            }
            paint => {
                // The outline of the stroke, filled with the gradient.
                let ts = s.to_tiny_skia();
                let mut path = p.data().clone();
                if let Some(d) = &ts.dash {
                    match path.dash(d, 4.0) {
                        Some(d) => path = d,
                        None => return,
                    }
                }
                if let Some(outline) = path.stroke(&ts, 4.0) {
                    self.gradient_fill(c, &outline, FillRule::NonZero, paint, s.opacity().get());
                }
            }
        }
    }

    /// Fills `shape` with a gradient: its shading painted inside the shape.
    fn gradient_fill(
        &mut self,
        c: &mut Canvas,
        shape: &tsp::Path,
        rule: FillRule,
        paint: &Paint,
        opacity: f32,
    ) {
        let base: &usvg::BaseGradient = match paint {
            Paint::LinearGradient(g) => g,
            Paint::RadialGradient(g) => g,
            _ => return,
        };
        let gts = base.transform();
        let Some(inv) = gts.invert() else {
            return;
        };
        // The shape's bounds in the gradient's space.
        let Some(bounds) = shape.bounds().transform(inv) else {
            return;
        };
        let stops = stops(base.stops());
        let Some(sh) = self.shading(paint, &stops, bounds, false) else {
            return;
        };
        c.save();
        c.path(shape);
        c.op(if rule == FillRule::EvenOdd {
            "W* n"
        } else {
            "W n"
        });
        c.cm(gts);
        let alphas: Vec<f32> = stops.iter().map(|s| s.2).collect();
        let uniform = alphas.iter().all(|&a| (a - alphas[0]).abs() < 1e-4);
        if uniform {
            self.opacity_gs(c, "ca", opacity * alphas[0]);
        } else if let Some(gray) = self.shading(paint, &stops, bounds, true) {
            self.transparency = true;
            let mut m = Canvas::default();
            let i = index_of(&mut m.res.shading, gray);
            m.op(&format!("/S{i} sh"));
            let form = self.form(m, bounds, true, false);
            let mut gs = format!("<</SMask<</Type/Mask/S/Luminosity/G {form} 0 R>>");
            if opacity < 1.0 {
                let _ = write!(gs, "/ca {}", n(opacity));
            }
            gs.push_str(">>");
            let gs = self.pdf.add(gs);
            c.gs(gs);
        }
        let i = index_of(&mut c.res.shading, sh);
        c.op(&format!("/S{i} sh"));
        c.restore();
    }

    /// The shading of a gradient, covering `bounds` (in the gradient's
    /// space) for `repeat` and `reflect`; of the stop opacities as gray
    /// levels if `alpha`.
    fn shading(
        &mut self,
        paint: &Paint,
        stops: &[Stop],
        bounds: tsp::Rect,
        alpha: bool,
    ) -> Option<usize> {
        let color = |s: &Stop| -> String {
            if alpha {
                n(s.2)
            } else {
                format!("{} {} {}", n(s.1[0]), n(s.1[1]), n(s.1[2]))
            }
        };
        let space = if alpha { "DeviceGray" } else { "DeviceRGB" };
        let corners = [
            (bounds.left(), bounds.top()),
            (bounds.right(), bounds.top()),
            (bounds.left(), bounds.bottom()),
            (bounds.right(), bounds.bottom()),
        ];
        let dict = match paint {
            Paint::LinearGradient(g) => {
                let (x1, y1, x2, y2) = (g.x1(), g.y1(), g.x2(), g.y2());
                let (dx, dy) = (x2 - x1, y2 - y1);
                let len2 = dx * dx + dy * dy;
                let (mut t0, mut t1) = (0.0f32, 1.0f32);
                if g.spread_method() != SpreadMethod::Pad && len2 > 0.0 {
                    for (x, y) in corners {
                        let t = ((x - x1) * dx + (y - y1) * dy) / len2;
                        t0 = t0.min(t.floor());
                        t1 = t1.max(t.ceil());
                    }
                    // Not more than 1000 repetitions.
                    t0 = t0.max(-500.0);
                    t1 = t1.min(500.0);
                }
                let f = self.function(stops, &color, g.spread_method(), t0, t1);
                format!(
                    "<</ShadingType 2/ColorSpace/{space}/Coords[{} {} {} {}]/Domain[{} {}]/Function {f}/Extend[true true]>>",
                    n(x1 + t0 * dx),
                    n(y1 + t0 * dy),
                    n(x1 + t1 * dx),
                    n(y1 + t1 * dy),
                    n(t0),
                    n(t1)
                )
            }
            Paint::RadialGradient(g) => {
                let (cx, cy, r) = (g.cx(), g.cy(), g.r().get());
                let (fx, fy, fr) = (g.fx(), g.fy(), g.fr().get());
                let concentric = fx == cx && fy == cy && fr == 0.0;
                if g.spread_method() != SpreadMethod::Pad && concentric && r > 0.0 {
                    let mut t1 = 1.0f32;
                    for (x, y) in corners {
                        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / r;
                        t1 = t1.max(d.ceil());
                    }
                    let t1 = t1.min(1000.0);
                    let f = self.function(stops, &color, g.spread_method(), 0.0, t1);
                    format!(
                        "<</ShadingType 3/ColorSpace/{space}/Coords[{} {} 0 {} {} {}]/Domain[0 {}]/Function {f}/Extend[true true]>>",
                        n(cx),
                        n(cy),
                        n(cx),
                        n(cy),
                        n(r * t1),
                        n(t1)
                    )
                } else {
                    if g.spread_method() != SpreadMethod::Pad {
                        self.warn(
                            "repeated radial SVG gradients with a focal point are drawn padded",
                        );
                    }
                    let f = self.function(stops, &color, SpreadMethod::Pad, 0.0, 1.0);
                    format!(
                        "<</ShadingType 3/ColorSpace/{space}/Coords[{} {} {} {} {} {}]/Function {f}/Extend[true true]>>",
                        n(fx),
                        n(fy),
                        n(fr),
                        n(cx),
                        n(cy),
                        n(r)
                    )
                }
            }
            _ => return None,
        };
        Some(self.pdf.add(dict))
    }

    /// The colour function of `stops` over `[t0, t1]`, repeated or
    /// reflected outside `[0, 1]`.
    fn function(
        &mut self,
        stops: &[Stop],
        color: &dyn Fn(&Stop) -> String,
        spread: SpreadMethod,
        t0: f32,
        t1: f32,
    ) -> String {
        // The stops over the whole domain.
        let mut all: Vec<(f32, String)> = Vec::new();
        let (k0, k1) = (t0.floor() as i32, t1.ceil() as i32);
        // At most 2^16 stops in all: many stops repeated many times make
        // a function of millions (the last period then covers the rest).
        let periods = (65536 / stops.len().max(1)).max(1) as i32;
        let k1 = k1.min(k0.saturating_add(periods));
        for k in k0..k1.max(k0 + 1) {
            let reflect = spread == SpreadMethod::Reflect && k.rem_euclid(2) == 1;
            let period: Vec<(f32, String)> = if reflect {
                stops
                    .iter()
                    .rev()
                    .map(|s| (k as f32 + 1.0 - s.0, color(s)))
                    .collect()
            } else {
                stops.iter().map(|s| (k as f32 + s.0, color(s))).collect()
            };
            all.extend(period);
        }
        if spread == SpreadMethod::Pad {
            all = stops.iter().map(|s| (s.0, color(s))).collect();
        }
        // Strictly increasing offsets.
        for i in 1..all.len() {
            if all[i].0 <= all[i - 1].0 {
                all[i].0 = all[i - 1].0 + 1e-4;
            }
        }
        let (lo, hi) = if spread == SpreadMethod::Pad {
            (0.0, 1.0)
        } else {
            (t0, t1)
        };
        let seg = |a: &(f32, String), b: &(f32, String)| {
            format!(
                "<</FunctionType 2/Domain[0 1]/C0[{}]/C1[{}]/N 1>>",
                a.1, b.1
            )
        };
        if all.len() == 2 {
            return format!(
                "<</FunctionType 2/Domain[{} {}]/C0[{}]/C1[{}]/N 1>>",
                n(lo),
                n(hi),
                all[0].1,
                all[1].1
            );
        }
        let mut funcs = String::new();
        let mut bounds = String::new();
        let mut encode = String::new();
        for i in 0..all.len() - 1 {
            funcs.push_str(&seg(&all[i], &all[i + 1]));
            encode.push_str("0 1 ");
            if i > 0 {
                let _ = write!(bounds, "{} ", n(all[i].0));
            }
        }
        format!(
            "<</FunctionType 3/Domain[{} {}]/Functions[{funcs}]/Bounds[{}]/Encode[{}]>>",
            n(lo),
            n(hi),
            bounds.trim_end(),
            encode.trim_end()
        )
    }

    /// Draws with `draw`, at opacity `alpha` through a transparency group
    /// covering `bounds` (renderers ignore `ca` and `CA` for patterns).
    fn with_opacity(
        &mut self,
        c: &mut Canvas,
        alpha: f32,
        bounds: tsp::Rect,
        draw: impl FnOnce(&mut Self, &mut Canvas),
    ) {
        c.save();
        if alpha < 1.0 {
            let mut inner = Canvas::default();
            draw(self, &mut inner);
            let form = self.form(inner, bounds, true, false);
            self.opacity_gs(c, "ca", alpha);
            c.xobject(form);
        } else {
            draw(self, c);
        }
        c.restore();
    }

    /// A tiling pattern for `pat`, drawn from canvas `c`.
    fn pattern(&mut self, c: &Canvas, pat: &usvg::Pattern) -> usize {
        let mut inner = Canvas::default();
        self.children(&mut inner, pat.root());
        let r = pat.rect();
        // The content is relative to the tile's corner.
        let m = c
            .ctm
            .pre_concat(pat.transform())
            .pre_translate(r.x(), r.y());
        let res = inner.res.dict();
        let dict = format!(
            "/Type/Pattern/PatternType 1/PaintType 1/TilingType 1/BBox[0 0 {} {}]/XStep {}/YStep {}/Matrix[{}]/Resources {res}",
            n(r.width()),
            n(r.height()),
            n(r.width()),
            n(r.height()),
            matrix(m)
        );
        self.pdf.stream(&dict, inner.ops.as_bytes())
    }

    fn image(&mut self, c: &mut Canvas, img: &usvg::Image) {
        if !img.is_visible() {
            self.hidden = true;
            return;
        }
        self.drawn = true;
        let size = img.size();
        let interpolate = !matches!(
            img.rendering_mode(),
            usvg::ImageRendering::OptimizeSpeed
                | usvg::ImageRendering::CrispEdges
                | usvg::ImageRendering::Pixelated
        );
        let xobject = match img.kind() {
            ImageKind::JPEG(d) => self.jpeg(d, interpolate),
            ImageKind::PNG(d) => self.png(d, interpolate),
            ImageKind::SVG(tree) => {
                let ts = tree.size();
                c.save();
                c.cm(Transform::from_scale(
                    size.width() / ts.width(),
                    size.height() / ts.height(),
                ));
                self.children(c, tree.root());
                c.restore();
                return;
            }
            ImageKind::GIF(_) | ImageKind::WEBP(_) => {
                self.warn("GIF and WebP images in SVG files are not supported");
                return;
            }
        };
        let Some(x) = xobject else {
            self.warn("an image in the SVG file could not be read");
            return;
        };
        c.save();
        c.cm(Transform::from_row(
            size.width(),
            0.0,
            0.0,
            -size.height(),
            0.0,
            size.height(),
        ));
        c.xobject(x);
        c.restore();
    }

    fn jpeg(&mut self, data: &[u8], interpolate: bool) -> Option<usize> {
        let h = crate::jpeg::header(data).ok()?;
        let (space, decode) = match h.components {
            1 => ("DeviceGray", ""),
            4 if h.adobe => ("DeviceCMYK", "/Decode[1 0 1 0 1 0 1 0]"),
            4 => ("DeviceCMYK", ""),
            _ => ("DeviceRGB", ""),
        };
        let interp = if interpolate { "/Interpolate true" } else { "" };
        Some(self.pdf.raw_stream(
            &format!(
                "/Type/XObject/Subtype/Image/Width {}/Height {}/ColorSpace/{space}/BitsPerComponent {}{decode}{interp}/Filter/DCTDecode",
                h.width, h.height, h.bits
            ),
            data,
        ))
    }

    fn png(&mut self, data: &[u8], interpolate: bool) -> Option<usize> {
        let r = crate::png::decode(data).ok()?;
        let interp = if interpolate { "/Interpolate true" } else { "" };
        let smask = r.alpha.as_ref().map(|a| {
            let id = self.pdf.stream(
                &format!(
                    "/Type/XObject/Subtype/Image/Width {}/Height {}/ColorSpace/DeviceGray/BitsPerComponent {}{interp}",
                    r.width, r.height, r.bits
                ),
                a,
            );
            format!("/SMask {id} 0 R")
        });
        if smask.is_some() {
            self.transparency = true;
        }
        let space = if r.components == 1 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        };
        Some(self.pdf.stream(
            &format!(
                "/Type/XObject/Subtype/Image/Width {}/Height {}/ColorSpace/{space}/BitsPerComponent {}{interp}{}",
                r.width,
                r.height,
                r.bits,
                smask.unwrap_or_default()
            ),
            &r.data,
        ))
    }

    /// The text of `t`, invisible, over its glyphs: each glyph's text at
    /// the glyph's position, as wide as its advance.
    fn invisible_text(&mut self, c: &mut Canvas, t: &usvg::Text) {
        for span in t.layouted() {
            if !span.visible {
                continue;
            }
            let glyphs = &span.positioned_glyphs;
            for (i, g) in glyphs.iter().enumerate() {
                if g.text.is_empty() || g.text.chars().all(char::is_control) {
                    continue;
                }
                let upem = self.units_per_em(g.font);
                let tm = g.transform().pre_scale(upem, -upem);
                // The advance, in ems: to the next glyph's origin.
                let width = glyphs
                    .get(i + 1)
                    .and_then(|next| {
                        let o = next.transform();
                        let mut p = [tsp::Point::from_xy(o.tx, o.ty)];
                        tm.invert()?.map_points(&mut p);
                        Some(p[0].x)
                    })
                    .filter(|w| *w > 0.0 && *w < 10.0)
                    .unwrap_or(0.5);
                let (font, code) = self.text_code(&g.text);
                let fi = index_of(&mut c.res.font, font);
                let tm = tm.pre_scale(width, 1.0);
                c.op(&format!(
                    "BT 3 Tr /F{fi} 1 Tf {} Tm <{code:02X}> Tj ET",
                    matrix(tm)
                ));
            }
        }
    }

    fn units_per_em(&mut self, id: usvg::fontdb::ID) -> f32 {
        if let Some(u) = self.upem.get(&id) {
            return *u;
        }
        let u = self
            .tree
            .fontdb()
            .with_face_data(id, sfnt_units_per_em)
            .flatten()
            .unwrap_or(1000.0);
        self.upem.insert(id, u);
        u
    }

    /// The invisible font and code for `text`.
    fn text_code(&mut self, text: &str) -> (usize, u8) {
        if let Some(fc) = self.text_codes.get(text) {
            return *fc;
        }
        if self.text_fonts.last().is_none_or(|f| f.1.len() >= 255) {
            let id = self.pdf.reserve();
            self.text_fonts.push((id, Vec::new()));
        }
        let f = self.text_fonts.last_mut().expect("pushed above");
        f.1.push(text.to_owned());
        let fc = (f.0, f.1.len() as u8);
        self.text_codes.insert(text.to_owned(), fc);
        fc
    }

    /// Writes the invisible fonts: Type 3 fonts whose glyphs draw nothing
    /// and are one em wide, with a ToUnicode map.
    fn finish_text_fonts(&mut self) {
        let fonts = std::mem::take(&mut self.text_fonts);
        if fonts.is_empty() {
            return;
        }
        let empty = *self
            .empty_glyph
            .get_or_insert_with(|| self.pdf.stream("", b"1000 0 d0"));
        for (id, texts) in fonts {
            let mut cmap = String::from(
                "/CIDInit/ProcSet findresource begin\n12 dict begin\nbegincmap\n\
                 /CIDSystemInfo<</Registry(Adobe)/Ordering(UCS)/Supplement 0>>def\n\
                 /CMapName/Adobe-Identity-UCS def\n/CMapType 2 def\n\
                 1 begincodespacerange\n<01><FF>\nendcodespacerange\n",
            );
            for chunk in texts.chunks(100).enumerate() {
                let (k, chunk) = chunk;
                let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
                for (j, t) in chunk.iter().enumerate() {
                    let code = k * 100 + j + 1;
                    let hex: String = t.encode_utf16().map(|u| format!("{u:04X}")).collect();
                    let _ = writeln!(cmap, "<{code:02X}><{hex}>");
                }
                cmap.push_str("endbfchar\n");
            }
            cmap.push_str("endcmap\nCMapName currentdict/CMap defineresource pop\nend\nend\n");
            let tounicode = self.pdf.stream("", cmap.as_bytes());
            let last = texts.len();
            let mut diffs = String::from("1");
            let mut procs = String::new();
            for i in 1..=last {
                let _ = write!(diffs, "/g{i}");
                let _ = write!(procs, "/g{i} {empty} 0 R");
            }
            let widths = vec!["1000"; last].join(" ");
            self.pdf.set(
                id,
                format!(
                    "<</Type/Font/Subtype/Type3/FontBBox[0 0 0 0]/FontMatrix[0.001 0 0 0.001 0 0]\
                     /CharProcs<<{procs}>>/Encoding<</Type/Encoding/Differences[{diffs}]>>\
                     /FirstChar 1/LastChar {last}/Widths[{widths}]/Resources<<>>/ToUnicode {tounicode} 0 R>>"
                ),
            );
        }
    }
}

/// What identifies a path drawn in plain colours: its paint (fill, stroke,
/// paint order) and its outline as written. `None` for invisible paths and
/// paths painted with gradients or patterns, which are always written in
/// place (a pattern's matrix is relative to the content stream it is used
/// in, and a gradient's shading depends on the shape's bounds).
fn shape_key(p: &usvg::Path) -> Option<String> {
    if !p.is_visible() {
        return None;
    }
    let mut c = Canvas::default();
    if let Some(f) = p.fill() {
        let Paint::Color(col) = f.paint() else {
            return None;
        };
        let rule = if f.rule() == FillRule::EvenOdd {
            "*"
        } else {
            ""
        };
        c.op(&format!("f{rule} {} {}", rgb(*col), n(f.opacity().get())));
    }
    if let Some(s) = p.stroke() {
        let Paint::Color(col) = s.paint() else {
            return None;
        };
        c.op(&format!("S {} {}", rgb(*col), n(s.opacity().get())));
        stroke_params(&mut c, s);
    }
    if p.paint_order() == usvg::PaintOrder::StrokeAndFill {
        c.op("SF");
    }
    c.path(p.data());
    Some(c.ops)
}

/// Counts the paths of `g` by [`shape_key`] (`<use>` elements, resolved by
/// usvg, repeat a path under different transformations).
fn count_shapes(g: &Group, counts: &mut HashMap<String, usize>) {
    for node in g.children() {
        match node {
            Node::Group(g) => count_shapes(g, counts),
            Node::Path(p) => {
                if let Some(k) = shape_key(p) {
                    *counts.entry(k).or_default() += 1;
                }
            }
            Node::Text(t) => count_shapes(t.flattened(), counts),
            Node::Image(_) => {}
        }
    }
}

/// Whether a path of key `key` that occurs `count` times is written once,
/// as a form XObject that each occurrence draws (`/Xn Do` in the
/// occurrence's transformation): when it occurs more than once and the
/// copies it saves are larger than a form's dictionary (about 150 bytes)
/// and the invocations (about 10 bytes each).
fn shared(key: &str, count: usize) -> bool {
    count >= 2 && (count - 1) * key.len() >= 256 + 10 * count
}

/// The bounding box of a shared path's form: the path's, with its stroke,
/// and a margin of half its size. The box clips what the form draws, and
/// renderers that clip with anti-aliasing lighten the edge pixels of a
/// shape near its box: with a margin of 1%, a glyph drawn 10 pixels high
/// differs from the same path drawn in place by up to 145 levels at its
/// edges in poppler; with half its size, by none.
fn form_bbox(p: &usvg::Path) -> tsp::Rect {
    let b = p.stroke_bounding_box();
    let pad = b.width().max(b.height()) * 0.5 + p.stroke().map_or(0.0, |s| s.width().get());
    tsp::Rect::from_ltrb(
        b.left() - pad,
        b.top() - pad,
        b.right() + pad,
        b.bottom() + pad,
    )
    .unwrap_or(b)
}

/// Whether `cp` is one shape (with clip paths that are, too): then it is
/// one clipping path; otherwise an alpha mask of its shapes.
fn clip_is_simple(cp: &usvg::ClipPath) -> bool {
    fn walk(g: &Group, count: &mut usize) -> bool {
        for node in g.children() {
            match node {
                Node::Path(p) if p.is_visible() => *count += 1,
                Node::Group(g2) => {
                    if g2.clip_path().is_some() || !walk(g2, count) {
                        return false;
                    }
                }
                Node::Text(t) => {
                    if !walk(t.flattened(), count) {
                        return false;
                    }
                }
                _ => {}
            }
        }
        true
    }
    let mut count = 0;
    walk(cp.root(), &mut count) && count <= 1 && cp.clip_path().is_none_or(clip_is_simple)
}

/// The shapes of a clip path's group, in the clip path's space.
fn clip_shapes(g: &Group, ts: Transform, out: &mut Vec<(tsp::Path, FillRule)>) {
    for node in g.children() {
        match node {
            Node::Path(p) if p.is_visible() => {
                if let Some(t) = p.data().clone().transform(ts) {
                    let rule = p.fill().map_or(FillRule::NonZero, usvg::Fill::rule);
                    out.push((t, rule));
                }
            }
            Node::Group(g2) => clip_shapes(g2, ts.pre_concat(g2.transform()), out),
            Node::Text(t) => clip_shapes(t.flattened(), ts, out),
            _ => {}
        }
    }
}

/// A gradient stop: offset, colour (0–1), opacity.
type Stop = (f32, [f32; 3], f32);

/// The stops with offsets from 0 to 1: offset, colour (0–1), opacity.
fn stops(s: &[usvg::Stop]) -> Vec<Stop> {
    let mut v: Vec<Stop> = s
        .iter()
        .map(|s| {
            let c = s.color();
            (
                s.offset().get(),
                [
                    f32::from(c.red) / 255.0,
                    f32::from(c.green) / 255.0,
                    f32::from(c.blue) / 255.0,
                ],
                s.opacity().get(),
            )
        })
        .collect();
    if v.is_empty() {
        v.push((0.0, [0.0; 3], 0.0));
    }
    if v[0].0 > 0.0 {
        let first = (0.0, v[0].1, v[0].2);
        v.insert(0, first);
    }
    let last = v[v.len() - 1];
    if last.0 < 1.0 {
        v.push((1.0, last.1, last.2));
    }
    if v.len() == 1 {
        v.push((1.0, v[0].1, v[0].2));
    }
    v
}

fn rgb(c: usvg::Color) -> String {
    format!(
        "{} {} {}",
        n(f32::from(c.red) / 255.0),
        n(f32::from(c.green) / 255.0),
        n(f32::from(c.blue) / 255.0)
    )
}

fn stroke_params(c: &mut Canvas, s: &usvg::Stroke) {
    let cap = match s.linecap() {
        usvg::LineCap::Butt => 0,
        usvg::LineCap::Round => 1,
        usvg::LineCap::Square => 2,
    };
    let join = match s.linejoin() {
        usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => 0,
        usvg::LineJoin::Round => 1,
        usvg::LineJoin::Bevel => 2,
    };
    let mut ops = format!(
        "{} w {cap} J {join} j {} M",
        n(s.width().get()),
        n(s.miterlimit().get())
    );
    if let Some(d) = s.dasharray() {
        let arr: Vec<String> = d.iter().map(|&x| n(x)).collect();
        let _ = write!(ops, " [{}] {} d", arr.join(" "), n(s.dashoffset()));
    }
    c.op(&ops);
}

fn blend_name(b: BlendMode) -> &'static str {
    match b {
        BlendMode::Normal => "Normal",
        BlendMode::Multiply => "Multiply",
        BlendMode::Screen => "Screen",
        BlendMode::Overlay => "Overlay",
        BlendMode::Darken => "Darken",
        BlendMode::Lighten => "Lighten",
        BlendMode::ColorDodge => "ColorDodge",
        BlendMode::ColorBurn => "ColorBurn",
        BlendMode::HardLight => "HardLight",
        BlendMode::SoftLight => "SoftLight",
        BlendMode::Difference => "Difference",
        BlendMode::Exclusion => "Exclusion",
        BlendMode::Hue => "Hue",
        BlendMode::Saturation => "Saturation",
        BlendMode::Color => "Color",
        BlendMode::Luminosity => "Luminosity",
    }
}

/// `unitsPerEm` from the `head` table of face `index` of an OpenType file.
fn sfnt_units_per_em(data: &[u8], index: u32) -> Option<f32> {
    let u16_at = |i: usize| data.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let u32_at = |i: usize| {
        data.get(i..i + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let mut dir = 0usize;
    if data.starts_with(b"ttcf") {
        dir = u32_at(12 + 4 * index as usize)? as usize;
    }
    let tables = u16_at(dir + 4)? as usize;
    for t in 0..tables {
        let rec = dir + 12 + 16 * t;
        if data.get(rec..rec + 4)? == b"head" {
            let off = u32_at(rec + 8)? as usize;
            return u16_at(off + 18).filter(|&u| u > 0).map(f32::from);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SVG glyphs: an element of the document by its id, or the `svg`
    /// element itself, in font units, y upwards on the PDF page.
    #[test]
    fn conversions_are_cached_only_when_they_depend_on_the_file_alone() {
        for (svg, alone) in [
            (r#"<svg><path d="M0 0h9v9z"/></svg>"#, true),
            ("<svg><text>a</text></svg>", false),
            ("<s:svg><s:text>a</s:text></s:svg>", false),
            (r#"<svg><image href="a.png"/></svg>"#, false),
            (r#"<!DOCTYPE svg [<!ENTITY a "b">]><svg/>"#, false),
        ] {
            assert_eq!(self_contained(svg.as_bytes()), alone, "{svg}");
        }
        assert!(!self_contained(&[0x1f, 0x8b, 8]));
        let c = Converted {
            pdf: b"%PDF-".to_vec(),
            warnings: vec!["é".to_owned(), String::new()],
        };
        let bytes = to_cache(&c);
        let back = from_cache(&bytes).unwrap();
        assert_eq!((back.pdf, back.warnings), (c.pdf, c.warnings));
        for n in 0..bytes.len() {
            assert!(from_cache(&bytes[..n]).is_none());
        }
    }

    #[test]
    fn cached_conversion_is_the_conversion() {
        let dir = std::env::temp_dir().join(format!("retex-svg-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">
            <path d="M0 0h9v9z" fill="#123456"/></svg>"##;
        let want = to_pdf(svg, None).unwrap().pdf;
        set_cache_dir(Some(dir.clone()));
        let made = to_pdf_cached(svg, None).unwrap().pdf;
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let read = to_pdf_cached(svg, None).unwrap().pdf;
        set_cache_dir(None);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(made == want && read == want);
    }

    #[test]
    fn glyphs_by_id() {
        let doc = br#"<svg xmlns="http://www.w3.org/2000/svg"><g id="glyph3"><rect x="100" y="-700" width="600" height="700"/></g><rect id="glyph4" x="0" y="0" width="10" height="10"/></svg>"#;
        let page = |c: Converted| {
            let pdf = retex_pdf_reader::PdfFile::parse(&c.pdf).unwrap();
            pdf.page(1).unwrap().raw_box(crate::PageBox::Media)
        };
        let g = glyph_to_pdf(doc, Some("glyph3"), 1.0).unwrap().unwrap();
        assert_eq!(page(g), [100.0, 0.0, 700.0, 700.0]);
        let g = glyph_to_pdf(doc, Some("glyph4"), 2.0).unwrap().unwrap();
        assert_eq!(page(g), [0.0, -20.0, 20.0, 0.0]);
        assert!(glyph_to_pdf(doc, Some("glyph5"), 1.0).unwrap().is_none());
        let root = br#"<svg id="glyph7" xmlns="http://www.w3.org/2000/svg"><path d="M0 0L100 -100L200 0Z"/></svg>"#;
        let g = glyph_to_pdf(root, Some("glyph7"), 1.0).unwrap().unwrap();
        assert_eq!(page(g), [0.0, 0.0, 200.0, 100.0]);
    }

    #[test]
    fn detects_svg() {
        assert!(is_svg(b"<svg xmlns='http://www.w3.org/2000/svg'/>"));
        assert!(is_svg(
            b"\xEF\xBB\xBF<?xml version='1.0'?>\n<!-- made by hand -->\n\
              <!DOCTYPE svg PUBLIC '-//W3C//DTD SVG 1.1//EN' 'x' [<!ENTITY a 'b'>]>\n<svg>"
        ));
        assert!(is_svg(b"<svg:svg xmlns:svg='http://www.w3.org/2000/svg'>"));
        assert!(!is_svg(b"<html><svg></svg></html>"));
        assert!(!is_svg(b"%PDF-1.5"));
        assert!(!is_svg(b"<svgx>"));
    }

    #[test]
    fn converts_shapes() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
            <rect x="10" y="10" width="80" height="40" fill="#ff0000" stroke="blue" stroke-width="2"/>
            <g opacity="0.5"><circle cx="150" cy="50" r="30" fill="green"/></g>
            <linearGradient id="g"><stop offset="0" stop-color="red"/><stop offset="0.5" stop-color="white"/><stop offset="1" stop-color="blue"/></linearGradient>
            <rect x="10" y="60" width="180" height="30" fill="url(#g)"/>
        </svg>"##;
        let c = to_pdf(svg, None).unwrap();
        assert!(c.warnings.is_empty());
        let f = retex_pdf_reader::PdfFile::from_vec(c.pdf).unwrap();
        assert_eq!(f.page_count(), 1);
        let b = f.page(1).unwrap().bbox(crate::PageBox::Media);
        assert_eq!(b, [0.0, 0.0, 150.0, 75.0]);
    }

    /// The streams of `pdf`, decompressed.
    fn contents(pdf: &[u8]) -> String {
        let mut content = String::new();
        let mut rest = pdf;
        while let Some(i) = find(rest, b"stream\n") {
            let mut out = Vec::new();
            let mut z = flate2::read::ZlibDecoder::new(&rest[i + 7..]);
            let _ = std::io::Read::read_to_end(&mut z, &mut out);
            content.push_str(&String::from_utf8_lossy(&out));
            rest = &rest[i + 7..];
        }
        content
    }

    /// Elements with `visibility="hidden"` (inherited by the elements of a
    /// group) are left out; a file that draws nothing for that reason
    /// gets a warning (#55: a slide exported with its content hidden).
    #[test]
    fn hidden_elements() {
        let hidden = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <g visibility="hidden"><g><rect width="50" height="50" fill="red"/></g></g>
            <rect x="50" width="50" height="50" style="visibility:hidden"/>
        </svg>"##;
        let c = to_pdf(hidden, None).unwrap();
        assert_eq!(c.warnings.len(), 1, "{:?}", c.warnings);
        assert!(c.warnings[0].contains("visibility hidden"));
        assert!(!contents(&c.pdf).contains(" rg"));
        // A visible element inside a hidden group is drawn, and the hidden
        // ones are left out without a warning.
        let partly = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <g visibility="hidden"><rect width="50" height="50" fill="red"/>
            <rect x="50" width="50" height="50" fill="#00ff00" visibility="visible"/></g>
        </svg>"##;
        let c = to_pdf(partly, None).unwrap();
        assert!(c.warnings.is_empty(), "{:?}", c.warnings);
        let content = contents(&c.pdf);
        assert!(content.contains("0 1 0 rg") && !content.contains("1 0 0 rg"));
    }

    /// A family the finder cannot load is replaced by the generic family
    /// its name suggests, here with a finder that knows only Latin Modern
    /// (a TeX tree without the desktop's fonts, #58).
    #[test]
    fn unknown_families_by_their_name() {
        let dir = Path::new("/usr/share/texmf/fonts/opentype/public/lm");
        let file = |f: &str| dir.join(f);
        if !file("lmsans10-regular.otf").is_file() {
            return;
        }
        set_font_finder(Arc::new(move |name: &str| {
            let f = match name {
                "Latin Modern Roman" => "lmroman10-regular.otf",
                "Latin Modern Sans" => "lmsans10-regular.otf",
                "Latin Modern Mono" => "lmmono10-regular.otf",
                _ => return Vec::new(),
            };
            vec![file(f)]
        }));
        let draw = |family: &str| {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="50"><text x="5" y="40" font-family="{family}" font-size="30">Ag</text></svg>"#
            );
            contents(&to_pdf(svg.as_bytes(), None).unwrap().pdf)
        };
        let (sans, mono, serif) = (
            draw("Latin Modern Sans"),
            draw("Latin Modern Mono"),
            draw("Latin Modern Roman"),
        );
        assert!(sans != mono && sans != serif && mono != serif);
        assert_eq!(draw("Roboto"), sans);
        assert_eq!(draw("Inter"), sans);
        assert_eq!(draw("Courier New"), mono);
        assert_eq!(draw("Fira Code"), mono);
        assert_eq!(draw("Georgia"), serif);
        assert_eq!(draw("Roboto, serif"), serif);
        assert_eq!(draw("sans-serif"), sans);
        FINDER.with_borrow_mut(|x| *x = None);
    }

    /// A nested SVG image whose size overflows made usvg panic (found
    /// by fuzzing): the image is left out.
    #[test]
    fn nested_image_of_overflowing_size() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image width="10" height="10" href="data:image/svg+xml;utf8,%3Csvg xmlns=%27http://www.w3.org/2000/svg%27 width=%273e38%27 height=%2710%27/%3E"/></svg>"##;
        assert!(to_pdf(svg, None).is_ok());
    }

    #[test]
    fn nesting_depth() {
        assert_eq!(
            nesting("<svg><g a='>'><rect/></g><!-- <g><g> --><g/></svg>"),
            2
        );
        assert_eq!(
            nesting("<?xml?><!DOCTYPE svg [<!ENTITY a \"b\">]><svg><![CDATA[<g>]]></svg>"),
            1
        );
        let deep = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\">{}</svg>",
            "<g>".repeat(1_000_000)
        );
        let Err(e) = to_pdf(deep.as_bytes(), None) else {
            panic!("converted");
        };
        assert!(e.to_string().contains("nested"), "{e}");
    }

    /// Patterns painted with themselves through inherited paint made usvg
    /// overflow the stack (found by fuzzing).
    #[test]
    fn patterns_painted_with_themselves() {
        let pat = |id: &str, content: &str| {
            format!(
                r#"<pattern id="{id}" width="10" height="10" patternUnits="userSpaceOnUse">{content}</pattern>"#
            )
        };
        for (root, defs) in [
            (
                r#"fill="url(#a)""#,
                pat("a", r#"<rect width="5" height="5"/>"#),
            ),
            (
                r#"style="stroke: url('#a')""#,
                pat("a", r#"<rect width="5" height="5"/>"#),
            ),
            (
                r#"fill="url(#a)""#,
                pat("a", r#"<rect width="5" height="5" fill="url(#b)"/>"#)
                    + &pat(
                        "b",
                        r#"<rect width="5" height="5" fill="red"/><circle r="3"/>"#,
                    ),
            ),
        ] {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" {root}>{defs}<rect width="9" height="9"/></svg>"#
            );
            let Err(e) = to_pdf(svg.as_bytes(), None) else {
                panic!("{svg} was converted");
            };
            assert!(e.to_string().contains("itself"), "{e}");
        }
        // Content with its own paint does not inherit.
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" fill="url(#a)" stroke="url(#a)">{}<rect width="9" height="9"/></svg>"#,
            pat(
                "a",
                r#"<g fill="red" stroke="none"><rect width="5" height="5"/></g>"#
            )
        );
        assert!(to_pdf(svg.as_bytes(), None).is_ok());
        // A pattern used by another, without a cycle.
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">{}{}<rect width="9" height="9" fill="url(#a)"/></svg>"#,
            pat("a", r#"<rect width="5" height="5" fill="url(#b)"/>"#),
            pat("b", r#"<rect width="5" height="5" fill="red"/>"#)
        );
        assert!(to_pdf(svg.as_bytes(), None).is_ok());
    }

    /// An feImage drawing the element that uses its filter made usvg
    /// overflow the stack (found by fuzzing).
    #[test]
    fn fe_image_cycles() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><filter id="f"><feImage xlink:href="#u"/></filter><g id="g" filter="url(#f)"><rect width="5" height="5"/></g><use id="u" href="#g"/></svg>"##;
        let c = to_pdf(svg, None).unwrap();
        assert!(
            c.warnings.iter().any(|w| w.contains("filters")),
            "{:?}",
            c.warnings
        );
    }

    /// The fast number formatting writes what `{:.4}` writes.
    #[test]
    fn numbers_as_pdf_writes_them() {
        let mut x: u32 = 0x9e37_79b9;
        let mut values = vec![
            0.0f32,
            -0.0,
            0.5,
            0.00005,
            -0.00005,
            0.00015,
            1.23456,
            9_999_999.0,
            -1e-9,
        ];
        for _ in 0..1_000_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let v = f32::from_bits(x);
            if v.is_finite() {
                values.push(v);
                values.push((x % 2_000_000) as f32 / 100.0 - 10_000.0);
                values.push((x % 200_000) as f32 / 10_000.0);
            }
        }
        for v in values {
            assert_eq!(n(v), n_exact(v), "{v:e}");
        }
    }

    #[test]
    fn numbers_in_attributes() {
        let v: Vec<f64> = numbers("M1e5-2.5.5L-.5e-3 3e A1 1 0 0 1 5em 7").collect();
        assert_eq!(
            v,
            [
                1e5, -2.5, 0.5, -0.5e-3, 3.0, 1.0, 1.0, 0.0, 0.0, 1.0, 5.0, 7.0
            ]
        );
    }

    /// Geometry that usvg takes hours to convert (an arc, a circle of
    /// 10^30) is refused, in the file and in a nested SVG image (found by
    /// fuzzing).
    #[test]
    fn huge_geometry_is_refused() {
        for shape in [
            r#"<path d="M0 0 A10 10 0 1 1 1e30 5"/>"#,
            r#"<circle r="1e30"/>"#,
            r#"<line x1="inf" x2="5"/>"#,
            r#"<text rotate="16 inf" font-size="1136" stroke="red">x</text>"#,
            r#"<rect width="5" height="5" transform="skewY(90)"/>"#,
            r#"<svg viewBox="0 0 1e30 1e30"><circle r="50%"/></svg>"#,
        ] {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">{shape}</svg>"#
            );
            let Err(e) = to_pdf(svg.as_bytes(), None) else {
                panic!("{shape} was converted");
            };
            assert!(e.to_string().contains("10^12"), "{e}");
        }
        // A stroke of 2 * 10^9 around a circle of 7 * 10^8.
        for attr in [
            r#"stroke-width="2147483648""#,
            r#"style="stroke-width: 1e7""#,
        ] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" stroke="#9d6" {attr}><circle r="694049064"/></svg>"##
            );
            assert!(to_pdf(svg.as_bytes(), None).is_err(), "{attr}");
        }
        // A width in percent of a viewport of 10^9.
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="1104942061" stroke="#9d6" stroke-width="0.955%"><circle r="694049064"/></svg>"##;
        let Err(e) = to_pdf(svg, None) else {
            panic!("converted");
        };
        assert!(e.to_string().contains("strokes"), "{e}");
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image width="10" height="10" href="data:image/svg+xml;utf8,%3Csvg xmlns=%27http://www.w3.org/2000/svg%27 width=%2710%27 height=%2710%27%3E%3Ccircle r=%271e30%27/%3E%3C/svg%3E"/><rect width="5" height="5"/></svg>"##;
        let start = std::time::Instant::now();
        assert!(to_pdf(svg, None).is_ok());
        assert!(start.elapsed().as_secs() < 5);
    }

    /// An image referring to a device is ignored, not read forever.
    #[cfg(unix)]
    #[test]
    fn images_of_devices_are_ignored() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image width="10" height="10" href="/dev/zero"/></svg>"##;
        assert!(to_pdf(svg, None).is_ok());
    }

    #[test]
    fn repeated_paths_are_written_once() {
        // A path used 20 times in black, once in red; a small one used
        // twice; one with a gradient used 20 times.
        let mut svg = String::from(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="400" height="400">
            <defs><path id="a" d="M0 0C10 20 30 40 50 60C70 80 90 100 110 120C130 140 150 160 170 180L0 180Z"/>
            <path id="b" d="M0 0h1v1z"/>
            <linearGradient id="g"><stop offset="0" stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs>"##,
        );
        for i in 0..20 {
            svg.push_str(&format!(
                r##"<use xlink:href="#a" transform="translate({i} {i}) rotate({i})"/>
                <use xlink:href="#a" fill="url(#g)" transform="translate({i} 0)"/>"##
            ));
        }
        svg.push_str(r##"<use xlink:href="#a" fill="red"/><use xlink:href="#b"/><use xlink:href="#b" x="5"/></svg>"##);
        let c = to_pdf(svg.as_bytes(), None).unwrap();
        let pdf = String::from_utf8_lossy(&c.pdf);
        // One form without a transparency group, drawn 20 times.
        assert_eq!(pdf.matches("/Subtype/Form").count(), 1, "{pdf}");
        assert!(!pdf.contains("/Group<</S/Transparency"));
        let content = contents(&c.pdf);
        assert_eq!(content.matches("/X0 Do").count(), 20);
        // The red one, the small ones and the gradients are drawn in place.
        assert!(content.contains("1 0 0 rg"));
        assert_eq!(content.matches(" sh").count(), 20);
        assert_eq!(content.matches("0 0 m\n1 0 l").count(), 2);
    }

    #[test]
    fn units_per_em_of_a_font() {
        let mut f = vec![0u8; 12 + 16 + 54];
        f[4..6].copy_from_slice(&1u16.to_be_bytes());
        f[12..16].copy_from_slice(b"head");
        f[20..24].copy_from_slice(&28u32.to_be_bytes());
        f[28 + 18..28 + 20].copy_from_slice(&2048u16.to_be_bytes());
        assert_eq!(sfnt_units_per_em(&f, 0), Some(2048.0));
    }
}
