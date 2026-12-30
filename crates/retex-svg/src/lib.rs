//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! SVG output: the pages of a PDF file as one SVG document.
//!
//! The document is laid out as Inkscape lays out a multi-page document:
//! the pages side by side on one canvas (user units are PDF points), each
//! declared as an `inkscape:page` in `sodipodi:namedview` and drawn in its
//! own layer group (`inkscape:groupmode="layer"`, with the page's number
//! as `id="pageN"`). The document's size and `viewBox` are the first
//! page's: Inkscape takes them for its first page, the others are beside
//! it (a browser shows the first page only). The PDF content streams are
//! interpreted:
//!
//! * paths, fills and strokes become `<path>` elements with the current
//!   transformation as their `transform`; clipping paths become
//!   `<clipPath>`s on groups that close with the graphics state;
//! * colours of all colour spaces become sRGB; constant opacity, blend
//!   modes and soft masks become `fill-opacity`/`stroke-opacity`,
//!   `mix-blend-mode` and `<mask>`s;
//! * axial and radial shadings become gradients; tiling patterns become
//!   `<pattern>`s; forms are drawn in place, transparency groups with
//!   their opacity;
//! * images become `data:` URIs (JPEG passed through, others as PNG);
//! * text becomes `<text>` elements (from the fonts' ToUnicode maps), in
//!   the fonts' families, weights and styles, each character at its
//!   position, so it can be edited: it is drawn with the fonts the viewer
//!   has. Where text cannot be given back that way (math fonts, Type 3
//!   fonts, glyphs without Unicode, scripts a viewer would shape again)
//!   the glyphs become shared `<path>` definitions in glyph units, from
//!   the embedded Type 1, CFF and TrueType programs (Type 3 glyphs are
//!   drawn from their procedures), placed with `<use>`;
//! * link annotations become `<a>` elements (`#pageN` for links inside
//!   the document).
//!
//! Gouraud-shaded triangle meshes are drawn as small flat triangles
//! ([`mesh`]). What has no SVG equivalent (patch meshes, JPEG 2000
//! images, knockout groups) is left out, with a warning.

mod cmap;
mod color;
mod content;
mod fonts;
mod function;
mod image;
mod mesh;
pub mod outline;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use retex_pdf_reader::PageBox;
use retex_pdf_reader::matrix::{IDENTITY, Matrix, apply, concat, invert, transform};
use retex_pdf_reader::object::{Dict, Object, Stream};
use retex_pdf_reader::{PdfFile, string};

use color::{ColorSpace, hex};
use fonts::{Font, GlyphId, Program, decode_name};

/// The converted document.
pub struct Converted {
    /// The SVG document.
    pub svg: String,
    /// What could not be converted, one note each.
    pub warnings: Vec<String>,
}

/// A marked-content sequence or point (`BMC`/`BDC`, `MP`/`DP`).
#[derive(Clone, Debug, Default)]
pub struct Mark {
    /// The tag.
    pub tag: String,
    /// The entries of the properties dictionary whose values are names,
    /// strings or numbers, as text.
    pub props: Vec<(String, String)>,
}

impl Mark {
    /// The value of property `key`.
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// In a [`TextRun`], a glyph whose character the file does not say.
pub const UNKNOWN: char = '\u{ffff}';

/// A run of text shown by one `Tj` or `TJ` (see [`Hooks::text`]).
#[derive(Clone, Debug)]
pub struct TextRun<'a> {
    /// The text, with a space where a kern moves right by 0.15 em or more
    /// (interword spaces of a fifth of an em, shrunk in justified lines);
    /// in a font whose glyphs all have one width (a monospaced font), a
    /// space per glyph width the kern moves. A glyph whose character the
    /// file does not say is [`UNKNOWN`] (fonts of one-byte codes only).
    pub text: String,
    /// Where each character of `text` starts, in points from the page's
    /// left edge.
    pub char_x: &'a [f64],
    /// The character code each character of `text` comes from (for
    /// fonts with Identity encodings, the glyph's CID); `u32::MAX` for
    /// the spaces of wide kerns.
    pub codes: &'a [u32],
    /// The baseline's start, in points from the page's top left corner
    /// (y downwards).
    pub start: (f64, f64),
    /// The baseline's end (after the last glyph's advance).
    pub end: (f64, f64),
    /// The font size on the page, in points.
    pub size: f64,
    /// The font's name (`BaseFont`, without a subset prefix).
    pub font: &'a str,
    /// The fill colour (sRGB, 0 to 1).
    pub color: [f64; 3],
    /// The fill opacity.
    pub alpha: f64,
    /// Whether the glyphs are painted (not rendering mode 3 or 7).
    pub visible: bool,
    /// The marked-content sequences open around the text, outermost first.
    pub marks: &'a [usize],
}

/// An image drawn upright (see [`Hooks::image`]).
#[derive(Debug)]
pub struct Image<'a> {
    /// Its top left corner, in points from the page's top left corner.
    pub x: f64,
    /// See `x`.
    pub y: f64,
    /// Its size on the page, in points.
    pub width: f64,
    /// See `width`.
    pub height: f64,
    /// The image as a `data:` URI (PNG or JPEG).
    pub uri: &'a str,
    /// The fill opacity.
    pub alpha: f64,
    /// The marked-content sequences open around it, outermost first.
    pub marks: &'a [usize],
}

/// An annotation (see [`Hooks::annotation`]).
#[derive(Clone, Debug, Default)]
pub struct Annotation {
    /// Its box (`[x0, y0, x1, y1]`, points from the page's top left
    /// corner).
    pub rect: [f64; 4],
    /// Its subtype (`Link`, `Movie`, ...).
    pub subtype: String,
    /// The URI of a link.
    pub uri: Option<String>,
    /// The page (from 1) a link goes to.
    pub page: Option<usize>,
    /// The file of a movie, a sound or a link that launches it.
    pub file: Option<String>,
    /// A movie's activation: the entries of its `/A` dictionary with a
    /// name, number or boolean value (`Mode`, `ShowControls`, ...), or a
    /// time (`Start`, `Duration`, in seconds); for
    /// RichMedia, `Condition` (`PO` page open, `PV` page visible, `XA`
    /// a click).
    pub activation: Vec<(String, String)>,
    /// The data of [`Annotation::file`] when the PDF embeds it (the
    /// video of a RichMedia annotation, as media9 writes it).
    pub embedded: Option<Vec<u8>>,
}

/// Whether a file name is a video's or a sound's, by its extension.
fn is_media_name(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "mp4"
            | "m4v"
            | "webm"
            | "ogv"
            | "mov"
            | "avi"
            | "mkv"
            | "mpg"
            | "mpeg"
            | "mp3"
            | "wav"
            | "ogg"
            | "oga"
            | "m4a"
            | "flac"
            | "aac"
    )
}

/// What a caller of [`convert_pages`] learns of the content, and decides.
pub trait Hooks {
    /// The start of page `number` (from 1), of `width` by `height`
    /// points.
    fn start_page(&mut self, _number: usize, _width: f64, _height: f64) {}
    /// The start of marked-content sequence `id`, with the origin of the
    /// current transformation `at` (points from the page's top left
    /// corner). True to draw its content in a group `<g id="markN">` whose
    /// box is in [`Page::regions`].
    fn begin(&mut self, _id: usize, _mark: &Mark, _at: (f64, f64)) -> bool {
        false
    }
    /// The end of marked-content sequence `id`.
    fn end(&mut self, _id: usize, _at: (f64, f64)) {}
    /// A marked-content point.
    fn point(&mut self, _mark: &Mark, _at: (f64, f64)) {}
    /// An annotation of the page.
    fn annotation(&mut self, _annotation: &Annotation) {}
    /// Whether [`Hooks::image`] wants to see images.
    fn wants_images(&self) -> bool {
        false
    }
    /// An upright image without a mask. True to leave it out of the SVG.
    fn image(&mut self, _image: &Image) -> bool {
        false
    }
    /// A run of text. True to leave its glyphs out of the SVG.
    fn text(&mut self, _run: &TextRun) -> bool {
        false
    }
}

struct NoHooks;

impl Hooks for NoHooks {}

/// One page of [`convert_pages`].
pub struct Page {
    /// The page's width, in points.
    pub width: f64,
    /// The page's height, in points.
    pub height: f64,
    /// The page as a standalone SVG document (no background).
    pub svg: String,
    /// The transformation from PDF page space to the SVG's (`[a b c d e
    /// f]`), around the page's content.
    pub flip: [f64; 6],
    /// The transition to the page (the entries of its `/Trans`
    /// dictionary with a name or number value: `S`, `D`, `Dm`, ...).
    pub transition: Vec<(String, String)>,
    /// How long the page is shown before the next (`/Dur`), in seconds.
    pub duration: Option<f64>,
    /// The groups of the marked-content sequences [`Hooks::begin`] asked
    /// for, with the boxes (`[x0, y0, x1, y1]`, points from the page's top
    /// left corner) of what they draw (`x0 > x1` if nothing).
    pub regions: Vec<(usize, [f64; 4])>,
}

/// Whether `c` belongs to a script whose glyphs a viewer would shape
/// again (reordered, joined, marks placed): right-to-left and Indic
/// scripts, those of South-East Asia, combining marks. Such text stays
/// outlines: its characters in logical order, each at
/// its own position, do not give the glyphs back.
fn needs_shaping(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0590..=0x08FF
            | 0x0900..=0x0DFF
            | 0x0E00..=0x0FFF
            | 0x1000..=0x109F
            | 0x1780..=0x17FF
            | 0x1A00..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xA8E0..=0xA8FF
            | 0xFB1D..=0xFDFF
            | 0xFE20..=0xFE2F
            | 0xFE70..=0xFEFF
            | 0x10800..=0x10FFF
            | 0x1E800..=0x1EFFF
    )
}

/// Whether `base_font` is a math font, whose glyphs (variants of the same
/// character in several sizes, pieces of extensible delimiters) stay
/// outlines.
fn is_math_font(base_font: &str) -> bool {
    let name = base_font.rsplit('+').next().unwrap_or(base_font);
    let upper = name.to_ascii_uppercase();
    [
        "CMMI", "CMSY", "CMEX", "CMBSY", "MSAM", "MSBM", "EUFM", "EUSM", "RSFS", "STMARY",
        "LMMATH", "MATH",
    ]
    .iter()
    .any(|p| upper.starts_with(p) || (*p == "MATH" && upper.contains(p)))
}

/// The CSS family, weight and italic style of a PDF font name: TeX's
/// fonts by the families they are installed as (Latin Modern for
/// Computer Modern), others with spaces between the words of the name.
fn css_font(base_font: &str) -> (String, u32, bool) {
    let name = base_font.rsplit('+').next().unwrap_or(base_font);
    let (stem, style) = name.split_once(['-', ',']).unwrap_or((name, ""));
    let all = name.to_ascii_lowercase();
    let mut weight = if all.contains("bold") || all.starts_with("cmbx") || all.starts_with("cmb") {
        700
    } else {
        400
    };
    for (w, k) in [
        (600, "semibold"),
        (600, "demi"),
        (500, "medium"),
        (300, "light"),
    ] {
        if style.to_ascii_lowercase().contains(k) {
            weight = w;
        }
    }
    let italic = ["italic", "oblique", "slant"]
        .iter()
        .any(|k| all.contains(k))
        || ["cmti", "cmsl", "cmbxti", "cmitt", "cmssi"]
            .iter()
            .any(|k| all.starts_with(k));
    let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let lower = stem.to_ascii_lowercase();
    let generic =
        if lower.contains("mono") || lower.starts_with("cmtt") || lower.contains("courier") {
            "monospace"
        } else if lower.contains("sans") || lower.starts_with("cmss") {
            "sans-serif"
        } else {
            "serif"
        };
    let family = if let Some(rest) = stem.strip_prefix("LM") {
        format!("Latin Modern {}", words(rest).replace("Slant", "Slanted"))
    } else if lower.starts_with("cm") {
        match generic {
            "monospace" => "Latin Modern Mono".to_owned(),
            "sans-serif" => "Latin Modern Sans".to_owned(),
            _ => "Latin Modern Roman".to_owned(),
        }
    } else {
        words(stem).replace("Te X", "TeX")
    };
    (format!("'{family}', {generic}"), weight, italic)
}

/// `CamelCase` as words: `TeXGyrePagella` gives `Te X Gyre Pagella`.
fn words(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if prev.is_lowercase() || (prev.is_uppercase() && next_lower) {
                out.push(' ');
            }
        }
        out.push(c);
    }
    out
}

/// The space between pages, in points.
const GAP: f64 = 20.0;

/// A number with at most three decimals, no trailing zeros.
fn n(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    // Exact decimals of a huge number take long (a damaged file's
    // coordinates); there are none to keep.
    if v.abs() >= 1e15 {
        return format!("{v:e}");
    }
    // In thousandths, rounded half to even from the exact binary value
    // (the digits `{:.3}` writes, without its slow exact formatting).
    let x = thousandths(v);
    if x == 0 {
        return "0".into();
    }
    let a = x.unsigned_abs();
    let mut s = String::with_capacity(12);
    if x < 0 {
        s.push('-');
    }
    let _ = write!(s, "{}", a / 1000);
    let f = a % 1000;
    if f != 0 {
        let digits = [
            b'0' + (f / 100) as u8,
            b'0' + (f / 10 % 10) as u8,
            b'0' + (f % 10) as u8,
        ];
        let keep = if f.is_multiple_of(100) {
            1
        } else if f.is_multiple_of(10) {
            2
        } else {
            3
        };
        s.push('.');
        s.push_str(std::str::from_utf8(&digits[..keep]).unwrap_or(""));
    }
    s
}

/// `v` (finite, below 10^15 in magnitude) times 1000, rounded half to
/// even, computed exactly.
fn thousandths(v: f64) -> i64 {
    let bits = v.to_bits();
    let neg = bits >> 63 != 0;
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1 << 52) - 1);
    // v = m * 2^e.
    let (m, e) = if exp == 0 {
        (frac, -1074)
    } else {
        (frac | (1 << 52), exp - 1075)
    };
    let t = u128::from(m) * 1000;
    let r = if e >= 0 {
        t << e
    } else if -e >= 127 {
        0
    } else {
        let sh = (-e) as u32;
        let q = t >> sh;
        let rem = t & ((1u128 << sh) - 1);
        let half = 1u128 << (sh - 1);
        if rem > half || (rem == half && q & 1 == 1) {
            q + 1
        } else {
            q
        }
    };
    let r = r as i64;
    if neg { -r } else { r }
}

/// The numbers of an array object.
pub(crate) fn nums(o: &Object) -> Vec<f64> {
    match o {
        Object::Array(a) => a.iter().filter_map(num).collect(),
        o => num(o).into_iter().collect(),
    }
}

/// A number object's value.
pub(crate) fn num(o: &Object) -> Option<f64> {
    o.as_f64()
}

/// An empty box (`[x0, y0, x1, y1]`).
const EMPTY: [f64; 4] = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];

fn intersect(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// Extends box `b` to point `p`.
fn grow(b: &mut [f64; 4], p: (f64, f64)) {
    b[0] = b[0].min(p.0);
    b[1] = b[1].min(p.1);
    b[2] = b[2].max(p.0);
    b[3] = b[3].max(p.1);
}

fn matrix_attr(m: Matrix) -> String {
    if m == IDENTITY {
        return String::new();
    }
    format!(
        " transform=\"matrix({} {} {} {} {} {})\"",
        n(m[0]),
        n(m[1]),
        n(m[2]),
        n(m[3]),
        n(m[4]),
        n(m[5])
    )
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

fn resolve(pdf: &PdfFile, o: &Object) -> Option<Object> {
    match o {
        Object::Ref(..) => pdf.resolve(o).map(|r| r.as_ref().clone()),
        o => Some(o.clone()),
    }
}

/// A paint: a colour or a pattern (with the colour of an uncoloured one).
#[derive(Clone, Debug)]
enum Paint {
    Color([f64; 3]),
    Pattern(Vec<u8>, Option<[f64; 3]>),
}

#[derive(Clone)]
struct GState {
    ctm: Matrix,
    fill_cs: ColorSpace,
    stroke_cs: ColorSpace,
    fill: Paint,
    stroke: Paint,
    fill_alpha: f64,
    stroke_alpha: f64,
    blend: Option<String>,
    line_width: f64,
    cap: i64,
    join: i64,
    miter: f64,
    dash: Option<(Vec<f64>, f64)>,
    font: Option<Rc<Font>>,
    size: f64,
    char_spacing: f64,
    word_spacing: f64,
    hscale: f64,
    leading: f64,
    rise: f64,
    mode: i64,
    /// Groups opened at this level (clips, masks), closed by `Q`.
    open: usize,
    /// The clipping path's box in page space.
    clip: [f64; 4],
}

impl GState {
    fn new(ctm: Matrix) -> GState {
        GState {
            ctm,
            fill_cs: ColorSpace::Gray,
            stroke_cs: ColorSpace::Gray,
            fill: Paint::Color([0.0; 3]),
            stroke: Paint::Color([0.0; 3]),
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            blend: None,
            line_width: 1.0,
            cap: 0,
            join: 0,
            miter: 10.0,
            dash: None,
            font: None,
            size: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            hscale: 1.0,
            leading: 0.0,
            rise: 0.0,
            mode: 0,
            open: 0,
            clip: [f64::MIN, f64::MIN, f64::MAX, f64::MAX],
        }
    }
}

/// The resources of a content stream.
#[derive(Clone, Default)]
struct Resources(Option<Dict>);

impl Resources {
    fn new(pdf: &PdfFile, o: Option<&Object>) -> Resources {
        Resources(o.and_then(|o| match resolve(pdf, o)? {
            Object::Dict(d) => Some(d),
            _ => None,
        }))
    }

    /// Entry `name` of the category (`/Font`, `/XObject`, …), unresolved.
    fn get(&self, pdf: &PdfFile, category: &[u8], name: &[u8]) -> Option<Object> {
        let cat = resolve(pdf, self.0.as_ref()?.get(category)?)?;
        match cat {
            Object::Dict(d) => d.get(name).cloned(),
            _ => None,
        }
    }
}

/// One content stream being interpreted.
struct Frame {
    res: Resources,
    /// The stream's default space (to page space): for patterns' matrices.
    base: Matrix,
    /// A colour forced on all painting (uncoloured patterns, Type 3
    /// glyphs with `d1`).
    forced: Option<[f64; 3]>,
    depth: u32,
}

struct Writer<'a> {
    pdf: &'a PdfFile,
    hooks: &'a mut dyn Hooks,
    /// Whether text is drawn as `<text>` in the fonts' families
    /// (editable, in the fonts the viewer has) where it can be, and links
    /// as `<a>`; otherwise (pages for the OpenDocument output) glyphs are
    /// outlines and annotations go to the hooks.
    editable: bool,
    /// PDF page space to the page's SVG space (y down).
    flip: Matrix,
    /// The marked-content sequences open: id, and whether drawn as a group.
    marks: Vec<(usize, bool)>,
    next_mark: usize,
    /// The groups of marked-content sequences on the page, with their
    /// boxes in page space.
    regions: Vec<(usize, [f64; 4])>,
    defs: String,
    warnings: Vec<String>,
    next_id: usize,
    /// The start of every id the document defines (clip paths, glyphs,
    /// gradients, ...), so that several SVG documents placed in one HTML
    /// page do not define the same ids.
    id_prefix: String,
    fonts: HashMap<u32, Rc<Font>>,
    next_font_key: u32,
    glyphs: HashMap<(u32, GlyphId), Option<String>>,
    images: HashMap<(u32, String), String>,
    page_numbers: HashMap<u32, usize>,
    /// The current page's box in page space, for `sh`.
    page_box: [f64; 4],
    /// The operators interpreted on the current page, forms, patterns
    /// and glyph procedures included, each stream counting as 64 and a
    /// quarter of its operators more, for its parsing, and each byte of
    /// text shown as one (see [`MAX_OPS`]).
    ops: usize,
    /// The form XObjects being drawn (object numbers): one that draws
    /// itself is left out.
    active_forms: Vec<u32>,
    /// Marked-content sequences open beyond [`MAX_MARKS`], ignored.
    deep_marks: usize,
}

/// The most marked-content sequences open at once that are followed (a
/// real document nests a few; each one open is updated for every glyph
/// drawn).
const MAX_MARKS: usize = 64;

/// The most operators interpreted on one page: forms drawing other forms
/// several times each grow exponentially with their nesting, and a page
/// of a damaged or hostile file would not finish (a page of a real
/// document has a few million at most).
const MAX_OPS: usize = 1 << 23;

impl Writer<'_> {
    fn warn(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        if !self.warnings.contains(&m) {
            self.warnings.push(m);
        }
    }

    fn id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{}{prefix}{}", self.id_prefix, self.next_id)
    }
}

/// Converts every page of `pdf`.
pub fn convert(pdf: &PdfFile) -> Converted {
    let mut hooks = NoHooks;
    let mut w = Writer::new(pdf, &mut hooks);
    w.editable = true;
    let count = pdf.page_count();
    let mut pages = Vec::new();
    for i in 1..=count {
        if let Ok(p) = pdf.page(i) {
            w.page_numbers.insert(p.obj, i as usize);
            pages.push(p);
        }
    }
    // The canvas: pages side by side, the first one the document's.
    let sizes: Vec<(f64, f64)> = pages.iter().map(|p| page_size(p)).collect();
    let (width, height) = sizes.first().copied().unwrap_or((0.0, 0.0));
    let mut namedview = String::new();
    let mut body = String::new();
    let mut x = 0.0;
    for (k, (p, (pw, ph))) in pages.iter().zip(&sizes).enumerate() {
        let num = k + 1;
        let _ = writeln!(
            namedview,
            "<inkscape:page x=\"{}\" y=\"0\" width=\"{}\" height=\"{}\" id=\"inkscape-page{num}\" inkscape:label=\"{num}\"/>",
            n(x),
            n(*pw),
            n(*ph)
        );
        let _ = writeln!(
            body,
            "<g id=\"page{num}\" inkscape:groupmode=\"layer\" inkscape:label=\"Page {num}\">\n<rect x=\"{}\" y=\"0\" width=\"{}\" height=\"{}\" fill=\"#ffffff\"/>",
            n(x),
            n(*pw),
            n(*ph)
        );
        w.page(p, x, &mut body);
        body.push_str("</g>\n");
        x += pw + GAP;
    }
    let svg = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" \
         xmlns:sodipodi=\"http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd\" \
         version=\"1.1\" width=\"{w}pt\" height=\"{h}pt\" viewBox=\"0 0 {w} {h}\" style=\"background-color:#d8d8d8\">\n\
         <sodipodi:namedview id=\"namedview\" pagecolor=\"#ffffff\" bordercolor=\"#666666\" inkscape:document-units=\"pt\">\n\
         {namedview}</sodipodi:namedview>\n\
         <defs>\n{defs}</defs>\n{body}</svg>\n",
        w = n(width),
        h = n(height),
        defs = w.defs,
    );
    Converted {
        svg,
        warnings: w.warnings,
    }
}

/// Converts every page of `pdf` to its own SVG document, its glyphs as
/// outlines, telling `hooks` about the text and marked content. Also
/// returns what could not be converted.
pub fn convert_pages(pdf: &PdfFile, hooks: &mut dyn Hooks) -> (Vec<Page>, Vec<String>) {
    convert_pages_with_ids(pdf, hooks, &|_| String::new())
}

/// As [`convert_pages`], the ids of page `i` (from 1) starting with
/// `prefix(i)`: the pages can then be placed in one HTML page.
pub fn convert_pages_with_ids(
    pdf: &PdfFile,
    hooks: &mut dyn Hooks,
    prefix: &dyn Fn(u32) -> String,
) -> (Vec<Page>, Vec<String>) {
    let mut w = Writer::new(pdf, hooks);
    for i in 1..=pdf.page_count() {
        if let Ok(p) = pdf.page(i) {
            w.page_numbers.insert(p.obj, i as usize);
        }
    }
    let mut out = Vec::new();
    for i in 1..=pdf.page_count() {
        let Ok(p) = pdf.page(i) else {
            continue;
        };
        w.id_prefix = prefix(i);
        out.push(w.page_document(i, &p));
    }
    (out, w.warnings)
}

/// Converts page `number` (from 1) of `pdf` to its own SVG document, as
/// [`convert_pages`] does, without hooks. Also returns what could not be
/// converted. `None` if there is no such page.
pub fn convert_page(pdf: &PdfFile, number: u32) -> Option<(Page, Vec<String>)> {
    convert_page_with_ids(pdf, number, "")
}

/// As [`convert_page`], every id starting with `prefix`.
pub fn convert_page_with_ids(
    pdf: &PdfFile,
    number: u32,
    prefix: &str,
) -> Option<(Page, Vec<String>)> {
    let p = pdf.page(number).ok()?;
    let mut hooks = NoHooks;
    let mut w = Writer::new(pdf, &mut hooks);
    w.id_prefix = prefix.to_owned();
    for i in 1..=pdf.page_count() {
        if let Ok(q) = pdf.page(i) {
            w.page_numbers.insert(q.obj, i as usize);
        }
    }
    let page = w.page_document(number, &p);
    Some((page, w.warnings))
}

impl Writer<'_> {
    /// Page `i` (`p`) as a standalone SVG document.
    fn page_document(&mut self, i: u32, p: &retex_pdf_reader::Page) -> Page {
        let w = self;
        let pdf = w.pdf;
        w.page_numbers.insert(p.obj, i as usize);
        let (width, height) = page_size(p);
        w.hooks.start_page(i as usize, width, height);
        // Ids start again: the same content gives the same document.
        w.next_id = 0;
        w.defs.clear();
        w.glyphs.clear();
        w.images.clear();
        w.regions.clear();
        let mut body = String::new();
        w.page(p, 0.0, &mut body);
        let flip = w.flip;
        let regions = w
            .regions
            .iter()
            .map(|&(id, b)| {
                if b[0] > b[2] {
                    return (id, EMPTY);
                }
                let (x0, y0) = apply(flip, b[0], b[1]);
                let (x1, y1) = apply(flip, b[2], b[3]);
                (id, [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
            })
            .collect();
        let svg = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
             version=\"1.1\" width=\"{w}pt\" height=\"{h}pt\" viewBox=\"0 0 {w} {h}\">\n\
             <defs>\n{defs}</defs>\n{body}</svg>\n",
            w = n(width),
            h = n(height),
            defs = w.defs,
        );
        let mut transition = Vec::new();
        if let Some(Object::Dict(t)) = p.dict.get(b"Trans").and_then(|t| resolve(pdf, t)) {
            for (k, v) in &t.0 {
                let v = match resolve(pdf, v) {
                    Some(Object::Name(nm)) => {
                        String::from_utf8_lossy(&decode_name(&nm)).into_owned()
                    }
                    Some(o) => match o.as_f64() {
                        Some(x) => n(x),
                        None => continue,
                    },
                    None => continue,
                };
                transition.push((String::from_utf8_lossy(&decode_name(k)).into_owned(), v));
            }
        }
        let duration = p
            .dict
            .get(b"Dur")
            .and_then(|d| resolve(pdf, d))
            .and_then(|d| d.as_f64());
        Page {
            width,
            height,
            svg,
            flip,
            regions,
            transition,
            duration,
        }
    }
}

/// The size of a page as shown (its crop box, rotated).
fn page_size(p: &retex_pdf_reader::Page) -> (f64, f64) {
    let b = p.bbox(PageBox::Crop);
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    if p.rotate % 180 == 90 { (h, w) } else { (w, h) }
}

impl<'a> Writer<'a> {
    fn new(pdf: &'a PdfFile, hooks: &'a mut dyn Hooks) -> Writer<'a> {
        Writer {
            pdf,
            hooks,
            editable: false,
            flip: IDENTITY,
            marks: Vec::new(),
            next_mark: 0,
            regions: Vec::new(),
            defs: String::new(),
            warnings: Vec::new(),
            next_id: 0,
            id_prefix: String::new(),
            fonts: HashMap::new(),
            next_font_key: 1 << 24,
            glyphs: HashMap::new(),
            images: HashMap::new(),
            page_numbers: HashMap::new(),
            page_box: [0.0; 4],
            ops: 0,
            active_forms: Vec::new(),
            deep_marks: 0,
        }
    }
}

impl Writer<'_> {
    /// Draws page `p` at `x` on the canvas.
    fn page(&mut self, p: &retex_pdf_reader::Page, x: f64, body: &mut String) {
        let pdf = self.pdf;
        let b = p.bbox(PageBox::Crop);
        // PDF page space to the canvas: y flipped, the page box at (x, 0),
        // then the page's rotation (clockwise).
        let flip = match p.rotate {
            90 => [0.0, 1.0, 1.0, 0.0, x - b[1], -b[0]],
            180 => [-1.0, 0.0, 0.0, 1.0, x + b[2], -b[1]],
            270 => [0.0, -1.0, -1.0, 0.0, x + b[3], b[2]],
            _ => [1.0, 0.0, 0.0, -1.0, x - b[0], b[3]],
        };
        self.flip = flip;
        let _ = writeln!(body, "<g{}>", matrix_attr(flip));
        self.page_box = b;
        self.ops = 0;
        self.deep_marks = 0;
        let clip = self.id("c");
        let _ = writeln!(
            self.defs,
            "<clipPath id=\"{clip}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>",
            n(b[0]),
            n(b[1]),
            n(b[2] - b[0]),
            n(b[3] - b[1])
        );
        let _ = writeln!(body, "<g clip-path=\"url(#{clip})\">");
        let res = Resources::new(pdf, p.resources.as_ref());
        let data = page_contents(pdf, p.contents());
        let mut frame = Frame {
            res,
            base: IDENTITY,
            forced: None,
            depth: 0,
        };
        let mut out = String::new();
        self.run(&data, &mut frame, GState::new(IDENTITY), &mut out);
        // Sequences left open by the page.
        for (id, group) in std::mem::take(&mut self.marks).into_iter().rev() {
            if group {
                out.push_str("</g>\n");
            }
            self.hooks.end(id, (0.0, 0.0));
        }
        body.push_str(&out);
        body.push_str("</g>\n");
        if self.editable {
            self.links(&p.dict, body);
        } else {
            self.annotations(&p.dict);
        }
        body.push_str("</g>\n");
    }

    /// Extends the boxes of the groups of open marked-content sequences
    /// by the rectangle `r` of a space that `m` maps to page space.
    fn cover(&mut self, gs: &GState, m: Matrix, r: [f64; 4]) {
        if !self.marks.iter().any(|m| m.1) {
            return;
        }
        let b = intersect(transform(m, r), gs.clip);
        if b[0] > b[2] || b[1] > b[3] {
            return;
        }
        let pts = [(b[0], b[1]), (b[2], b[3])];
        for &(id, group) in &self.marks {
            if !group {
                continue;
            }
            // The regions are in the order of their ids.
            if let Ok(k) = self.regions.binary_search_by_key(&id, |r| r.0) {
                let b = &mut self.regions[k].1;
                for (x, y) in pts {
                    b[0] = b[0].min(x);
                    b[1] = b[1].min(y);
                    b[2] = b[2].max(x);
                    b[3] = b[3].max(y);
                }
            }
        }
    }

    /// A marked-content sequence's or point's tag and properties.
    fn mark(&self, frame: &Frame, args: &[Object]) -> Mark {
        let pdf = self.pdf;
        let tag = match args.first() {
            Some(Object::Name(nm)) => String::from_utf8_lossy(&decode_name(nm)).into_owned(),
            _ => String::new(),
        };
        let props = match args.get(1) {
            Some(Object::Dict(d)) => Some(d.clone()),
            Some(Object::Name(nm)) => frame
                .res
                .get(pdf, b"Properties", nm)
                .and_then(|o| resolve(pdf, &o))
                .and_then(|o| match o {
                    Object::Dict(d) => Some(d),
                    _ => None,
                }),
            _ => None,
        };
        let mut out = Vec::new();
        if let Some(d) = props {
            for (k, v) in &d.0 {
                let v = match resolve(pdf, v) {
                    Some(Object::Name(nm)) => {
                        String::from_utf8_lossy(&decode_name(&nm)).into_owned()
                    }
                    Some(Object::String(s)) => text_string(&string::bytes(&s)),
                    Some(o) => match o.as_f64() {
                        Some(x) => n(x),
                        None => continue,
                    },
                    None => continue,
                };
                out.push((String::from_utf8_lossy(&decode_name(k)).into_owned(), v));
            }
        }
        Mark { tag, props: out }
    }
}

/// The text of a string of a mark's properties: UTF-16BE with its byte
/// order mark (ISO 32000-2, 7.9.2.2: `ActualText`), otherwise UTF-8, as
/// the support code writes it. What is neither becomes U+FFFD.
fn text_string(bytes: &[u8]) -> String {
    let Some(utf16) = bytes.strip_prefix(&[0xfe, 0xff]) else {
        return String::from_utf8_lossy(bytes).into_owned();
    };
    let units = utf16.chunks(2).map(|u| match *u {
        [a, b] => u16::from_be_bytes([a, b]),
        // (Half a unit: no character.)
        _ => 0xfffd,
    });
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// The decoded contents of a page (a stream or an array of streams).
fn page_contents(pdf: &PdfFile, o: Option<&Object>) -> Vec<u8> {
    let mut data = Vec::new();
    let Some(o) = o.and_then(|o| resolve(pdf, o)) else {
        return data;
    };
    let streams = match o {
        Object::Array(a) => a.iter().filter_map(|x| resolve(pdf, x)).collect(),
        o => vec![o],
    };
    for s in streams {
        if let Object::Stream(s) = s
            && let Ok(d) = pdf.decode_stream(&s)
        {
            data.extend_from_slice(&d);
            data.push(b'\n');
        }
    }
    data
}

impl Writer<'_> {
    /// Interprets `data` with the graphics state `gs`, writing to `out`.
    fn run(&mut self, data: &[u8], frame: &mut Frame, gs: GState, out: &mut String) {
        if frame.depth > 24 {
            self.warn("forms or patterns nested too deeply are left out");
            return;
        }
        if self.ops > MAX_OPS {
            return;
        }
        let ops = content::parse(data);
        // A stream costs as much as some operators (its resources, its
        // parsing).
        self.ops += 64 + ops.len() / 4;
        let mut stack: Vec<GState> = Vec::new();
        let mut gs = gs;
        let mut path = String::new();
        let mut cur = (0.0, 0.0);
        let mut start = (0.0, 0.0);
        let mut clip: Option<bool> = None;
        // The path's box in user space.
        let mut pbox = EMPTY;
        let mut tm = IDENTITY;
        let mut tlm = IDENTITY;
        for op in &ops {
            self.ops += 1;
            if self.ops > MAX_OPS {
                self.warn("the page has too much content (nested forms): the rest is left out");
                break;
            }
            let a = &op.args;
            let f = |i: usize| a.get(i).and_then(num).unwrap_or(0.0);
            match op.op.as_slice() {
                b"q" => {
                    stack.push(gs.clone());
                    gs.open = 0;
                }
                b"Q" => {
                    for _ in 0..gs.open {
                        out.push_str("</g>\n");
                    }
                    if let Some(g) = stack.pop() {
                        gs = g;
                    } else {
                        gs.open = 0;
                    }
                }
                b"cm" => gs.ctm = concat([f(0), f(1), f(2), f(3), f(4), f(5)], gs.ctm),
                b"w" => gs.line_width = f(0),
                b"J" => gs.cap = f(0) as i64,
                b"j" => gs.join = f(0) as i64,
                b"M" => gs.miter = f(0),
                b"d" => {
                    let arr = a.first().map(nums).unwrap_or_default();
                    gs.dash = if arr.is_empty() || arr.iter().all(|v| *v == 0.0) {
                        None
                    } else {
                        Some((arr, f(1)))
                    };
                }
                b"gs" => {
                    if let Some(Object::Name(nm)) = a.first() {
                        self.ext_gstate(frame, &mut gs, nm, out);
                    }
                }
                // Paths.
                b"m" => {
                    cur = (f(0), f(1));
                    start = cur;
                    grow(&mut pbox, cur);
                    let _ = write!(path, "M{} {}", n(cur.0), n(cur.1));
                }
                b"l" => {
                    cur = (f(0), f(1));
                    grow(&mut pbox, cur);
                    let _ = write!(path, "L{} {}", n(cur.0), n(cur.1));
                }
                b"c" => {
                    cur = (f(4), f(5));
                    for k in 0..3 {
                        grow(&mut pbox, (f(2 * k), f(2 * k + 1)));
                    }
                    let _ = write!(
                        path,
                        "C{} {} {} {} {} {}",
                        n(f(0)),
                        n(f(1)),
                        n(f(2)),
                        n(f(3)),
                        n(f(4)),
                        n(f(5))
                    );
                }
                b"v" => {
                    grow(&mut pbox, (f(0), f(1)));
                    grow(&mut pbox, (f(2), f(3)));
                    let _ = write!(
                        path,
                        "C{} {} {} {} {} {}",
                        n(cur.0),
                        n(cur.1),
                        n(f(0)),
                        n(f(1)),
                        n(f(2)),
                        n(f(3))
                    );
                    cur = (f(2), f(3));
                }
                b"y" => {
                    grow(&mut pbox, (f(0), f(1)));
                    grow(&mut pbox, (f(2), f(3)));
                    let _ = write!(
                        path,
                        "C{} {} {} {} {} {}",
                        n(f(0)),
                        n(f(1)),
                        n(f(2)),
                        n(f(3)),
                        n(f(2)),
                        n(f(3))
                    );
                    cur = (f(2), f(3));
                }
                b"h" => {
                    path.push('Z');
                    cur = start;
                }
                b"re" => {
                    let (x, y, w, h) = (f(0), f(1), f(2), f(3));
                    grow(&mut pbox, (x, y));
                    grow(&mut pbox, (x + w, y + h));
                    let _ = write!(
                        path,
                        "M{} {}H{}V{}H{}Z",
                        n(x),
                        n(y),
                        n(x + w),
                        n(y + h),
                        n(x)
                    );
                    cur = (x, y);
                    start = cur;
                }
                b"W" => clip = Some(false),
                b"W*" => clip = Some(true),
                b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => {
                    let o = op.op.as_slice();
                    if matches!(o, b"s" | b"b" | b"b*") {
                        path.push('Z');
                    }
                    let fill = matches!(o, b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*");
                    let stroke = matches!(o, b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*");
                    let even_odd = matches!(o, b"f*" | b"B*" | b"b*");
                    if (fill || stroke) && !path.is_empty() {
                        self.paint(frame, &gs, &path, fill, stroke, even_odd, out);
                        let pad = if stroke { gs.line_width / 2.0 } else { 0.0 };
                        self.cover(
                            &gs,
                            gs.ctm,
                            [pbox[0] - pad, pbox[1] - pad, pbox[2] + pad, pbox[3] + pad],
                        );
                    }
                    if let Some(eo) = clip.take()
                        && !path.is_empty()
                    {
                        gs.clip = intersect(gs.clip, transform(gs.ctm, pbox));
                        let id = self.id("c");
                        let rule = if eo { " clip-rule=\"evenodd\"" } else { "" };
                        let _ = writeln!(
                            self.defs,
                            "<clipPath id=\"{id}\"><path d=\"{path}\"{}{rule}/></clipPath>",
                            matrix_attr(gs.ctm)
                        );
                        let _ = writeln!(out, "<g clip-path=\"url(#{id})\">");
                        gs.open += 1;
                    }
                    path.clear();
                    pbox = EMPTY;
                }
                // Colours.
                b"CS" | b"cs" => {
                    let cs = a
                        .first()
                        .and_then(|o| {
                            ColorSpace::parse(self.pdf, o, &|nm| {
                                frame.res.get(self.pdf, b"ColorSpace", nm)
                            })
                        })
                        .unwrap_or(ColorSpace::Gray);
                    let init = cs.initial();
                    let c = Paint::Color(cs.to_rgb(&init));
                    if op.op == b"CS" {
                        gs.stroke_cs = cs;
                        gs.stroke = c;
                    } else {
                        gs.fill_cs = cs;
                        gs.fill = c;
                    }
                }
                b"SC" | b"SCN" | b"sc" | b"scn" => {
                    let stroke = op.op[0] == b'S';
                    let cs = if stroke { &gs.stroke_cs } else { &gs.fill_cs };
                    let comps: Vec<f64> = a.iter().filter_map(num).collect();
                    let paint = match (cs, a.last()) {
                        (ColorSpace::Pattern(under), Some(Object::Name(p))) => {
                            Paint::Pattern(p.clone(), under.as_ref().map(|u| u.to_rgb(&comps)))
                        }
                        _ => Paint::Color(cs.to_rgb(&comps)),
                    };
                    if stroke {
                        gs.stroke = paint;
                    } else {
                        gs.fill = paint;
                    }
                }
                b"G" | b"g" => {
                    let c = Paint::Color([f(0).clamp(0.0, 1.0); 3]);
                    if op.op == b"G" {
                        (gs.stroke_cs, gs.stroke) = (ColorSpace::Gray, c);
                    } else {
                        (gs.fill_cs, gs.fill) = (ColorSpace::Gray, c);
                    }
                }
                b"RG" | b"rg" => {
                    let c = Paint::Color([f(0), f(1), f(2)].map(|v| v.clamp(0.0, 1.0)));
                    if op.op == b"RG" {
                        (gs.stroke_cs, gs.stroke) = (ColorSpace::Rgb, c);
                    } else {
                        (gs.fill_cs, gs.fill) = (ColorSpace::Rgb, c);
                    }
                }
                b"K" | b"k" => {
                    let c = Paint::Color(ColorSpace::Cmyk.to_rgb(&[f(0), f(1), f(2), f(3)]));
                    if op.op == b"K" {
                        (gs.stroke_cs, gs.stroke) = (ColorSpace::Cmyk, c);
                    } else {
                        (gs.fill_cs, gs.fill) = (ColorSpace::Cmyk, c);
                    }
                }
                b"sh" => {
                    let sh = match a.first() {
                        Some(Object::Name(nm)) => frame.res.get(self.pdf, b"Shading", nm),
                        _ => None,
                    };
                    if let Some(sh) = &sh
                        && let Some((paths, bbox)) = self.mesh(sh, frame)
                    {
                        self.cover(&gs, gs.ctm, bbox);
                        let opacity = if gs.fill_alpha < 1.0 {
                            format!(" opacity=\"{}\"", n(gs.fill_alpha))
                        } else {
                            String::new()
                        };
                        // Not antialiased: no seams between the pieces.
                        let _ = writeln!(
                            out,
                            "<g{}{opacity}{} shape-rendering=\"crispEdges\">\n{paths}</g>",
                            matrix_attr(gs.ctm),
                            blend_attr(&gs)
                        );
                    } else if let Some(sh) = &sh
                        && let Some(grad) = self.gradient(sh, gs.fill_alpha, None, frame)
                    {
                        // A rectangle covering the page, in user space.
                        let inv = invert(gs.ctm).unwrap_or(IDENTITY);
                        let b = self.page_box;
                        let pts = [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])]
                            .map(|(x, y)| apply(inv, x, y));
                        let (x0, x1) = (
                            pts.iter().map(|p| p.0).fold(f64::MAX, f64::min),
                            pts.iter().map(|p| p.0).fold(f64::MIN, f64::max),
                        );
                        let (y0, y1) = (
                            pts.iter().map(|p| p.1).fold(f64::MAX, f64::min),
                            pts.iter().map(|p| p.1).fold(f64::MIN, f64::max),
                        );
                        self.cover(&gs, gs.ctm, [x0, y0, x1, y1]);
                        let _ = writeln!(
                            out,
                            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"url(#{grad})\"{}{}/>",
                            n(x0),
                            n(y0),
                            n(x1 - x0),
                            n(y1 - y0),
                            matrix_attr(gs.ctm),
                            blend_attr(&gs)
                        );
                    }
                }
                b"Do" => {
                    if let Some(Object::Name(nm)) = a.first() {
                        self.xobject(frame, &gs, nm, out);
                    }
                }
                // Text.
                b"BT" => {
                    tm = IDENTITY;
                    tlm = IDENTITY;
                }
                b"ET" => {}
                b"Tc" => gs.char_spacing = f(0),
                b"Tw" => gs.word_spacing = f(0),
                b"Tz" => gs.hscale = f(0) / 100.0,
                b"TL" => gs.leading = f(0),
                b"Ts" => gs.rise = f(0),
                b"Tr" => gs.mode = f(0) as i64,
                b"Tf" => {
                    if let Some(Object::Name(nm)) = a.first() {
                        gs.font = self.font(frame, nm);
                    }
                    gs.size = f(1);
                }
                b"Td" => {
                    tlm = concat([1.0, 0.0, 0.0, 1.0, f(0), f(1)], tlm);
                    tm = tlm;
                }
                b"TD" => {
                    gs.leading = -f(1);
                    tlm = concat([1.0, 0.0, 0.0, 1.0, f(0), f(1)], tlm);
                    tm = tlm;
                }
                b"Tm" => {
                    tlm = [f(0), f(1), f(2), f(3), f(4), f(5)];
                    tm = tlm;
                }
                b"T*" => {
                    tlm = concat([1.0, 0.0, 0.0, 1.0, 0.0, -gs.leading], tlm);
                    tm = tlm;
                }
                b"Tj" | b"'" | b"\"" | b"TJ" => {
                    if op.op == b"'" || op.op == b"\"" {
                        if op.op == b"\"" {
                            gs.word_spacing = f(0);
                            gs.char_spacing = f(1);
                        }
                        tlm = concat([1.0, 0.0, 0.0, 1.0, 0.0, -gs.leading], tlm);
                        tm = tlm;
                    }
                    let items: Vec<Object> = if op.op == b"TJ" {
                        match a.first() {
                            Some(Object::Array(v)) => v.clone(),
                            _ => Vec::new(),
                        }
                    } else {
                        a.last().cloned().into_iter().collect()
                    };
                    self.show(frame, &gs, &mut tm, &items, out);
                }
                b"BMC" | b"BDC" if self.marks.len() >= MAX_MARKS => self.deep_marks += 1,
                b"EMC" if self.deep_marks > 0 => self.deep_marks -= 1,
                b"BMC" | b"BDC" => {
                    let mark = self.mark(frame, a);
                    let id = self.next_mark;
                    self.next_mark += 1;
                    let at = apply(self.flip, gs.ctm[4], gs.ctm[5]);
                    let group = self.hooks.begin(id, &mark, at);
                    if group {
                        let _ = writeln!(out, "<g id=\"mark{id}\">");
                        self.regions.push((id, EMPTY));
                    }
                    self.marks.push((id, group));
                }
                b"EMC" => {
                    if let Some((id, group)) = self.marks.pop() {
                        if group {
                            out.push_str("</g>\n");
                        }
                        self.hooks.end(id, apply(self.flip, gs.ctm[4], gs.ctm[5]));
                    }
                }
                b"MP" | b"DP" => {
                    let mark = self.mark(frame, a);
                    self.hooks
                        .point(&mark, apply(self.flip, gs.ctm[4], gs.ctm[5]));
                }
                b"d0" | b"d1" | b"BX" | b"EX" | b"ri" | b"i" => {}
                b"BI" => self.warn("inline images are not supported"),
                _ => {}
            }
        }
        // Groups left open by an unbalanced stream.
        let open = gs.open + stack.iter().map(|g| g.open).sum::<usize>();
        for _ in 0..open {
            out.push_str("</g>\n");
        }
    }

    /// The `fill` or `stroke` attribute value of a paint.
    fn paint_value(&mut self, frame: &Frame, gs: &GState, p: &Paint, alpha: f64) -> String {
        if let Some(c) = frame.forced {
            return hex(c);
        }
        match p {
            Paint::Color(c) => hex(*c),
            Paint::Pattern(name, under) => {
                let Some(pat) = frame.res.get(self.pdf, b"Pattern", name) else {
                    return "none".into();
                };
                match self.pattern(frame, gs, &pat, *under, alpha) {
                    Some(id) => format!("url(#{id})"),
                    None => "none".into(),
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        frame: &Frame,
        gs: &GState,
        path: &str,
        fill: bool,
        stroke: bool,
        even_odd: bool,
        out: &mut String,
    ) {
        let mut attrs = String::new();
        if fill {
            let v = self.paint_value(frame, gs, &gs.fill.clone(), gs.fill_alpha);
            let _ = write!(attrs, " fill=\"{v}\"");
            if even_odd {
                attrs.push_str(" fill-rule=\"evenodd\"");
            }
            if gs.fill_alpha < 1.0 {
                let _ = write!(attrs, " fill-opacity=\"{}\"", n(gs.fill_alpha));
            }
        } else {
            attrs.push_str(" fill=\"none\"");
        }
        if stroke {
            let v = self.paint_value(frame, gs, &gs.stroke.clone(), gs.stroke_alpha);
            let _ = write!(attrs, " stroke=\"{v}\"");
            stroke_attrs(gs, &mut attrs);
        }
        let _ = writeln!(
            out,
            "<path d=\"{path}\"{attrs}{}{}/>",
            matrix_attr(gs.ctm),
            blend_attr(gs)
        );
    }

    fn ext_gstate(&mut self, frame: &Frame, gs: &mut GState, name: &[u8], out: &mut String) {
        let Some(Object::Dict(d)) = frame
            .res
            .get(self.pdf, b"ExtGState", name)
            .and_then(|o| resolve(self.pdf, &o))
        else {
            return;
        };
        let pdf = self.pdf;
        let get = |k: &[u8]| d.get(k).and_then(|v| resolve(pdf, v));
        if let Some(v) = get(b"LW").as_ref().and_then(num) {
            gs.line_width = v;
        }
        if let Some(v) = get(b"LC").and_then(|v| v.as_i64()) {
            gs.cap = v;
        }
        if let Some(v) = get(b"LJ").and_then(|v| v.as_i64()) {
            gs.join = v;
        }
        if let Some(v) = get(b"ML").as_ref().and_then(num) {
            gs.miter = v;
        }
        if let Some(Object::Array(dv)) = get(b"D") {
            let arr = dv.first().map(nums).unwrap_or_default();
            gs.dash = (!arr.is_empty()).then(|| (arr, dv.get(1).and_then(num).unwrap_or(0.0)));
        }
        if let Some(v) = get(b"ca").as_ref().and_then(num) {
            gs.fill_alpha = v.clamp(0.0, 1.0);
        }
        if let Some(v) = get(b"CA").as_ref().and_then(num) {
            gs.stroke_alpha = v.clamp(0.0, 1.0);
        }
        if let Some(bm) = get(b"BM") {
            let name = match bm {
                Object::Name(nm) => Some(nm),
                Object::Array(a) => a.into_iter().find_map(|x| match x {
                    Object::Name(nm) => Some(nm),
                    _ => None,
                }),
                _ => None,
            };
            gs.blend = name.and_then(|nm| blend_css(&decode_name(&nm)).map(str::to_owned));
        }
        if let Some(Object::Dict(sm)) = get(b"SMask")
            && let Some(id) = self.soft_mask(frame, gs, &sm)
        {
            let _ = writeln!(out, "<g mask=\"url(#{id})\">");
            gs.open += 1;
        }
    }

    /// A `<mask>` for a soft mask dictionary, in page space.
    fn soft_mask(&mut self, frame: &Frame, gs: &GState, sm: &Dict) -> Option<String> {
        let pdf = self.pdf;
        let key = match sm.get(b"G") {
            Some(Object::Ref(num, _)) => Some(*num),
            _ => None,
        };
        let g = match sm.get(b"G").and_then(|g| resolve(pdf, g))? {
            Object::Stream(s) => s,
            _ => return None,
        };
        let alpha = matches!(sm.get(b"S"), Some(Object::Name(nm)) if nm == b"Alpha");
        let id = self.id("m");
        let mut inner = String::new();
        // The backdrop of a luminosity mask outside the group.
        if !alpha
            && let Some(bc) = sm.get(b"BC").map(nums)
            && !bc.is_empty()
        {
            let cs = match bc.len() {
                1 => ColorSpace::Gray,
                4 => ColorSpace::Cmyk,
                _ => ColorSpace::Rgb,
            };
            let b = self.page_box;
            let _ = writeln!(
                inner,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
                n(b[0] - 1e4),
                n(b[1] - 1e4),
                n(b[2] - b[0] + 2e4),
                n(b[3] - b[1] + 2e4),
                hex(cs.to_rgb(&bc))
            );
        }
        let mut sub = GState::new(gs.ctm);
        sub.fill_alpha = 1.0;
        if !self.enter_form(key) {
            return None;
        }
        self.form(frame, &sub, &g, &mut inner, true);
        self.leave_form(key);
        let kind = if alpha {
            " style=\"mask-type:alpha\""
        } else {
            ""
        };
        let _ = writeln!(
            self.defs,
            "<mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" x=\"-100000\" y=\"-100000\" width=\"200000\" height=\"200000\"{kind}>\n{inner}</mask>"
        );
        Some(id)
    }

    fn xobject(&mut self, frame: &Frame, gs: &GState, name: &[u8], out: &mut String) {
        let Some(o) = frame.res.get(self.pdf, b"XObject", name) else {
            return;
        };
        let key = match o {
            Object::Ref(num, _) => Some(num),
            _ => None,
        };
        let Some(Object::Stream(s)) = resolve(self.pdf, &o) else {
            return;
        };
        if !self.enter_form(key) {
            return;
        }
        self.xobject_stream(frame, gs, &s, key, out);
        self.leave_form(key);
    }

    /// Starts drawing the form with object number `key`: false (with a
    /// warning) if it is being drawn already, in which case it draws
    /// itself.
    fn enter_form(&mut self, key: Option<u32>) -> bool {
        if let Some(k) = key {
            if self.active_forms.contains(&k) {
                self.warn("a form that draws itself is left out");
                return false;
            }
            self.active_forms.push(k);
        }
        true
    }

    fn leave_form(&mut self, key: Option<u32>) {
        if key.is_some() {
            self.active_forms.pop();
        }
    }

    fn xobject_stream(
        &mut self,
        frame: &Frame,
        gs: &GState,
        s: &Stream,
        key: Option<u32>,
        out: &mut String,
    ) {
        match s.dict.get(b"Subtype") {
            // A page of an included PDF file is a marked sequence of its
            // own (tag `Included`), for hooks that keep it in one piece.
            Some(Object::Name(t))
                if t == b"Form"
                    && (s.dict.get(b"PTEX.PageNumber").is_some()
                        || s.dict.get(b"PTEX.InfoDict").is_some()) =>
            {
                let id = self.next_mark;
                self.next_mark += 1;
                let mark = Mark {
                    tag: "Included".to_owned(),
                    props: Vec::new(),
                };
                let at = apply(self.flip, gs.ctm[4], gs.ctm[5]);
                let group = self.hooks.begin(id, &mark, at);
                if group {
                    let _ = writeln!(out, "<g id=\"mark{id}\">");
                    self.regions.push((id, EMPTY));
                }
                self.marks.push((id, group));
                self.form(frame, gs, s, out, false);
                self.marks.pop();
                if group {
                    out.push_str("</g>\n");
                }
                self.hooks.end(id, at);
            }
            Some(Object::Name(t)) if t == b"Form" => self.form(frame, gs, s, out, false),
            Some(Object::Name(t)) if t == b"Image" => self.image(frame, gs, s, key, out),
            _ => {}
        }
    }

    /// Draws the form `s` in place (a transparency group with the fill
    /// opacity and blend mode, as one group).
    fn form(&mut self, frame: &Frame, gs: &GState, s: &Stream, out: &mut String, plain: bool) {
        let pdf = self.pdf;
        let m = s
            .dict
            .get(b"Matrix")
            .and_then(|v| resolve(pdf, v))
            .map(|v| nums(&v))
            .filter(|v| v.len() == 6);
        let m = m.map_or(IDENTITY, |v| [v[0], v[1], v[2], v[3], v[4], v[5]]);
        let ctm = concat(m, gs.ctm);
        let res = match s.dict.get(b"Resources") {
            Some(r) => Resources::new(pdf, Some(r)),
            None => frame.res.clone(),
        };
        let Ok(data) = pdf.decode_stream(s) else {
            self.warn("a form's content cannot be decoded");
            return;
        };
        let mut sub = gs.clone();
        sub.ctm = ctm;
        sub.open = 0;
        let mut opened = 0;
        // Clip to the form's box.
        if let Some(bb) = s
            .dict
            .get(b"BBox")
            .and_then(|v| resolve(pdf, v))
            .map(|v| nums(&v))
            .filter(|v| v.len() == 4)
        {
            let id = self.id("c");
            let (x0, x1) = (bb[0].min(bb[2]), bb[0].max(bb[2]));
            let (y0, y1) = (bb[1].min(bb[3]), bb[1].max(bb[3]));
            let _ = writeln!(
                self.defs,
                "<clipPath id=\"{id}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{}/></clipPath>",
                n(x0),
                n(y0),
                n(x1 - x0),
                n(y1 - y0),
                matrix_attr(ctm)
            );
            let _ = writeln!(out, "<g clip-path=\"url(#{id})\">");
            opened += 1;
            sub.clip = intersect(sub.clip, transform(ctm, [x0, y0, x1, y1]));
        }
        let group = s.dict.get(b"Group").is_some();
        if group && !plain && (gs.fill_alpha < 1.0 || gs.blend.is_some()) {
            let mut attrs = String::new();
            if gs.fill_alpha < 1.0 {
                let _ = write!(attrs, " opacity=\"{}\"", n(gs.fill_alpha));
            }
            attrs.push_str(&blend_attr(gs));
            let _ = writeln!(out, "<g{attrs}>");
            opened += 1;
            sub.fill_alpha = 1.0;
            sub.stroke_alpha = 1.0;
            sub.blend = None;
        }
        let mut f = Frame {
            res,
            base: ctm,
            forced: frame.forced,
            depth: frame.depth + 1,
        };
        self.run(&data, &mut f, sub, out);
        for _ in 0..opened {
            out.push_str("</g>\n");
        }
    }

    fn image(
        &mut self,
        frame: &Frame,
        gs: &GState,
        s: &Stream,
        key: Option<u32>,
        out: &mut String,
    ) {
        let fill = match (&frame.forced, &gs.fill) {
            (Some(c), _) | (None, Paint::Color(c)) => *c,
            _ => [0.0; 3],
        };
        // An upright image for the hooks, as a file.
        let m = gs.ctm;
        if m[1] == 0.0 && m[2] == 0.0 && m[0] > 0.0 && m[3] > 0.0 && self.hooks.wants_images() {
            let res = frame.res.clone();
            let pdf = self.pdf;
            if let Ok(image::ImageData::Plain(uri)) =
                image::image_uri(pdf, s, fill, &|nm| res.get(pdf, b"ColorSpace", nm))
            {
                let (x0, y0) = apply(self.flip, m[4], m[5] + m[3]);
                let img = Image {
                    x: x0,
                    y: y0,
                    width: m[0],
                    height: m[3],
                    uri: &uri,
                    alpha: gs.fill_alpha,
                    marks: &self.marks.iter().map(|m| m.0).collect::<Vec<_>>(),
                };
                if self.hooks.image(&img) {
                    return;
                }
            }
        }
        let cache_key = (key.unwrap_or(u32::MAX), hex(fill));
        let id = match key.and_then(|_| self.images.get(&cache_key).cloned()) {
            Some(id) => id,
            None => {
                let res = frame.res.clone();
                let pdf = self.pdf;
                let uri =
                    match image::image_uri(pdf, s, fill, &|nm| res.get(pdf, b"ColorSpace", nm)) {
                        Ok(u) => u,
                        Err(e) => {
                            self.warn(e);
                            return;
                        }
                    };
                let id = self.id("i");
                match uri {
                    image::ImageData::Plain(uri) => {
                        let _ = writeln!(
                            self.defs,
                            "<image id=\"{id}\" width=\"1\" height=\"1\" preserveAspectRatio=\"none\" xlink:href=\"{uri}\"/>"
                        );
                    }
                    image::ImageData::Masked(uri, mask) => {
                        let m = self.id("m");
                        let _ = writeln!(
                            self.defs,
                            "<mask id=\"{m}\" maskUnits=\"userSpaceOnUse\" x=\"0\" y=\"0\" width=\"1\" height=\"1\"><image width=\"1\" height=\"1\" preserveAspectRatio=\"none\" xlink:href=\"{mask}\"/></mask>\n\
                             <g id=\"{id}\" mask=\"url(#{m})\"><image width=\"1\" height=\"1\" preserveAspectRatio=\"none\" xlink:href=\"{uri}\"/></g>"
                        );
                    }
                }
                if key.is_some() {
                    self.images.insert(cache_key, id.clone());
                }
                id
            }
        };
        let m = concat([1.0, 0.0, 0.0, -1.0, 0.0, 1.0], gs.ctm);
        self.cover(gs, gs.ctm, [0.0, 0.0, 1.0, 1.0]);
        let opacity = if gs.fill_alpha < 1.0 {
            format!(" opacity=\"{}\"", n(gs.fill_alpha))
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "<use xlink:href=\"#{id}\"{}{opacity}{}/>",
            matrix_attr(m),
            blend_attr(gs)
        );
    }

    /// A mesh shading (types 4 and 5, see [`mesh`]) as SVG paths in
    /// shading space, and their box; `None` for other shadings.
    fn mesh(&mut self, sh: &Object, frame: &Frame) -> Option<(String, [f64; 4])> {
        let pdf = self.pdf;
        let Object::Stream(s) = resolve(pdf, sh)? else {
            return None;
        };
        let d = &s.dict;
        let get = |k: &[u8]| d.get(k).and_then(|v| resolve(pdf, v));
        let int = |k: &[u8]| get(k).and_then(|v| v.as_i64()).unwrap_or(0);
        let kind = int(b"ShadingType");
        if kind != 4 && kind != 5 {
            return None;
        }
        let res = frame.res.clone();
        let cs = get(b"ColorSpace")
            .and_then(|c| ColorSpace::parse(pdf, &c, &|nm| res.get(pdf, b"ColorSpace", nm)))?;
        let func = d
            .get(b"Function")
            .and_then(|f| function::Function::parse(pdf, f));
        let bits = |k: &[u8]| int(k).clamp(0, 64) as u32;
        let layout = mesh::Layout {
            kind,
            coord_bits: bits(b"BitsPerCoordinate"),
            comp_bits: bits(b"BitsPerComponent"),
            flag_bits: bits(b"BitsPerFlag"),
            decode: get(b"Decode").map(|v| nums(&v)).unwrap_or_default(),
            comps: if func.is_some() { 1 } else { cs.components() },
            per_row: int(b"VerticesPerRow").max(0) as usize,
        };
        let data = pdf.decode_stream(&s).ok()?;
        let tris = mesh::triangles(&data, &layout);
        if tris.is_empty() {
            self.warn("a mesh shading without triangles was left out");
            return None;
        }
        let mut bbox = EMPTY;
        for (p, _) in tris.iter().flatten() {
            bbox = [
                bbox[0].min(p[0]),
                bbox[1].min(p[1]),
                bbox[2].max(p[0]),
                bbox[3].max(p[1]),
            ];
        }
        let color = |c: &[f64]| match &func {
            Some(f) => cs.to_rgb(&f.eval(c)),
            None => cs.to_rgb(c),
        };
        let svg = mesh::paths(&tris, &color);
        // Up to 40 000 paths each time the mesh is drawn: they count
        // toward the page's budget, by their size.
        self.ops += svg.len() / 4;
        Some((svg, bbox))
    }

    /// A gradient for a shading (or a shading pattern, with its matrix
    /// `m` from shading space to the painted element's user space).
    fn gradient(
        &mut self,
        sh: &Object,
        alpha: f64,
        m: Option<Matrix>,
        frame: &Frame,
    ) -> Option<String> {
        let pdf = self.pdf;
        let d = match resolve(pdf, sh)? {
            Object::Dict(d) => d,
            Object::Stream(s) => s.dict.clone(),
            _ => return None,
        };
        let get = |k: &[u8]| d.get(k).and_then(|v| resolve(pdf, v));
        let kind = get(b"ShadingType").and_then(|v| v.as_i64()).unwrap_or(0);
        if kind != 2 && kind != 3 {
            self.warn(format!("shadings of type {kind} are not supported"));
            return None;
        }
        let res = frame.res.clone();
        let cs = get(b"ColorSpace")
            .and_then(|c| ColorSpace::parse(pdf, &c, &|nm| res.get(pdf, b"ColorSpace", nm)))?;
        let func = function::Function::parse(pdf, d.get(b"Function")?)?;
        let coords = get(b"Coords").map(|v| nums(&v)).unwrap_or_default();
        let dom = get(b"Domain")
            .map(|v| nums(&v))
            .filter(|v| v.len() == 2)
            .unwrap_or_else(|| vec![0.0, 1.0]);
        let extend: Vec<bool> = match get(b"Extend") {
            Some(Object::Array(a)) => a.iter().map(|x| matches!(x, Object::Bool(true))).collect(),
            _ => vec![false, false],
        };
        let mut stops: Vec<(f64, [f64; 3], f64)> = func
            .stops(dom[0], dom[1])
            .into_iter()
            .map(|(o, c)| (o, cs.to_rgb(&c), alpha))
            .collect();
        // Evaluating the function (a PostScript program, often) counts
        // toward the page's budget.
        self.ops += 16 * stops.len();
        let id = self.id("g");
        let transform = m.map_or(String::new(), |m| {
            matrix_attr(m).replace(" transform=", " gradientTransform=")
        });
        let tag;
        let geometry;
        if kind == 2 && coords.len() >= 4 {
            let (mut x0, mut y0, mut x1, mut y1) = (coords[0], coords[1], coords[2], coords[3]);
            // No extension at an end: the axis made a little longer, with
            // a transparent stop there.
            let (dx, dy) = (x1 - x0, y1 - y0);
            let ext = 0.001;
            let (no0, no1) = (
                !extend.first().copied().unwrap_or(false),
                !extend.get(1).copied().unwrap_or(false),
            );
            if no0 || no1 {
                let k0 = if no0 { ext } else { 0.0 };
                let k1 = if no1 { ext } else { 0.0 };
                let total = 1.0 + k0 + k1;
                for s in &mut stops {
                    s.0 = (s.0 + k0) / total;
                }
                if no0 {
                    let first = stops[0];
                    stops.insert(0, (0.0, first.1, 0.0));
                    stops.insert(1, (k0 / total * 0.999, first.1, 0.0));
                }
                if no1 {
                    let last = *stops.last()?;
                    stops.push(((1.0 + k0) / total + (k1 / total) * 0.001, last.1, 0.0));
                    stops.push((1.0, last.1, 0.0));
                }
                (x0, y0, x1, y1) = (x0 - dx * k0, y0 - dy * k0, x1 + dx * k1, y1 + dy * k1);
            }
            tag = "linearGradient";
            geometry = format!(
                " x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"",
                n(x0),
                n(y0),
                n(x1),
                n(y1)
            );
        } else if kind == 3 && coords.len() >= 6 {
            tag = "radialGradient";
            geometry = format!(
                " fx=\"{}\" fy=\"{}\" fr=\"{}\" cx=\"{}\" cy=\"{}\" r=\"{}\"",
                n(coords[0]),
                n(coords[1]),
                n(coords[2]),
                n(coords[3]),
                n(coords[4]),
                n(coords[5])
            );
        } else {
            return None;
        }
        let mut s =
            format!("<{tag} id=\"{id}\" gradientUnits=\"userSpaceOnUse\"{geometry}{transform}>");
        for (o, c, a) in &stops {
            let op = if *a < 1.0 {
                format!(" stop-opacity=\"{}\"", n(*a))
            } else {
                String::new()
            };
            let _ = write!(
                s,
                "<stop offset=\"{}\" stop-color=\"{}\"{op}/>",
                n(o.clamp(0.0, 1.0)),
                hex(*c)
            );
        }
        let _ = writeln!(s, "</{tag}>");
        self.defs.push_str(&s);
        Some(id)
    }

    /// A paint server for the pattern `pat`, as used by an element whose
    /// transform is `gs.ctm`.
    fn pattern(
        &mut self,
        frame: &Frame,
        gs: &GState,
        pat: &Object,
        under: Option<[f64; 3]>,
        alpha: f64,
    ) -> Option<String> {
        let pdf = self.pdf;
        let (dict, stream) = match resolve(pdf, pat)? {
            Object::Dict(d) => (d, None),
            Object::Stream(s) => (s.dict.clone(), Some(s)),
            _ => return None,
        };
        let get = |k: &[u8]| dict.get(k).and_then(|v| resolve(pdf, v));
        let pm = get(b"Matrix").map(|v| nums(&v)).filter(|v| v.len() == 6);
        let pm = pm.map_or(IDENTITY, |v| [v[0], v[1], v[2], v[3], v[4], v[5]]);
        // Pattern space to the element's user space.
        let m = concat(concat(pm, frame.base), invert(gs.ctm).unwrap_or(IDENTITY));
        match get(b"PatternType").and_then(|v| v.as_i64()) {
            Some(2) => {
                let sh = dict.get(b"Shading")?.clone();
                if let Some((paths, b)) = self.mesh(&sh, frame) {
                    // One tile, the mesh's box: nothing is painted around
                    // it where a path stays inside it. The tile's content
                    // has its origin at the tile's corner.
                    let id = self.id("p");
                    let transform = matrix_attr(m).replace(" transform=", " patternTransform=");
                    let _ = writeln!(
                        self.defs,
                        "<pattern id=\"{id}\" patternUnits=\"userSpaceOnUse\" x=\"{x}\" y=\"{y}\" width=\"{}\" height=\"{}\"{transform}>\n\
                         <g shape-rendering=\"crispEdges\" transform=\"translate({} {})\">\n{paths}</g>\n</pattern>",
                        n(b[2] - b[0]),
                        n(b[3] - b[1]),
                        n(-b[0]),
                        n(-b[1]),
                        x = n(b[0]),
                        y = n(b[1]),
                    );
                    return Some(id);
                }
                self.gradient(&sh, alpha, Some(m), frame)
            }
            Some(1) => {
                let s = stream?;
                let bb = get(b"BBox").map(|v| nums(&v)).filter(|v| v.len() == 4)?;
                let xs = get(b"XStep")
                    .as_ref()
                    .and_then(num)
                    .unwrap_or(bb[2] - bb[0]);
                let ys = get(b"YStep")
                    .as_ref()
                    .and_then(num)
                    .unwrap_or(bb[3] - bb[1]);
                let uncoloured = get(b"PaintType").and_then(|v| v.as_i64()) == Some(2);
                let res = match dict.get(b"Resources") {
                    Some(r) => Resources::new(pdf, Some(r)),
                    None => frame.res.clone(),
                };
                let data = pdf.decode_stream(&s).ok()?;
                let id = self.id("p");
                let mut inner = String::new();
                let mut f = Frame {
                    res,
                    base: IDENTITY,
                    forced: if uncoloured {
                        Some(under.unwrap_or([0.0; 3]))
                    } else {
                        None
                    },
                    depth: frame.depth + 1,
                };
                self.run(&data, &mut f, GState::new(IDENTITY), &mut inner);
                let transform = matrix_attr(m).replace(" transform=", " patternTransform=");
                let _ = writeln!(
                    self.defs,
                    "<pattern id=\"{id}\" patternUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{transform}>\n{inner}</pattern>",
                    n(bb[0].min(bb[2])),
                    n(bb[1].min(bb[3])),
                    n(xs.abs()),
                    n(ys.abs())
                );
                Some(id)
            }
            _ => None,
        }
    }

    /// The font `name` of the resources.
    fn font(&mut self, frame: &Frame, name: &[u8]) -> Option<Rc<Font>> {
        let o = frame.res.get(self.pdf, b"Font", name)?;
        let key = match o {
            Object::Ref(num, _) => num,
            _ => {
                self.next_font_key += 1;
                self.next_font_key
            }
        };
        if let Some(f) = self.fonts.get(&key) {
            return Some(f.clone());
        }
        let mut warnings = Vec::new();
        let f = Font::load(self.pdf, &o, key, &mut |w| warnings.push(w));
        for w in warnings {
            self.warn(w);
        }
        let f = Rc::new(f?);
        if matches!(f.program, Program::None) {
            self.warn(format!(
                "font {} is not embedded; its text is drawn with a similar font",
                f.base_font
            ));
        }
        self.fonts.insert(key, f.clone());
        Some(f)
    }

    /// The definition of a glyph's outline.
    fn glyph_def(&mut self, font: &Font, g: &GlyphId) -> Option<String> {
        let key = (font.key, g.clone());
        if let Some(id) = self.glyphs.get(&key) {
            return id.clone();
        }
        let id = font.outline(g).filter(|d| !d.is_empty()).map(|d| {
            let id = self.id("f");
            let _ = writeln!(self.defs, "<path id=\"{id}\" d=\"{d}\"/>");
            id
        });
        self.glyphs.insert(key, id.clone());
        id
    }

    /// Shows the strings and adjustments of `items` (`Tj`, `TJ`).
    fn show(
        &mut self,
        frame: &Frame,
        gs: &GState,
        tm: &mut Matrix,
        items: &[Object],
        out: &mut String,
    ) {
        let Some(font) = gs.font.clone() else {
            return;
        };
        // Past the page's budget (Type 3 glyphs that show text in their
        // own font), nothing more is drawn.
        if self.ops > MAX_OPS {
            return;
        }
        let size = gs.size;
        let th = gs.hscale;
        let base = [size * th, 0.0, 0.0, size, 0.0, gs.rise];
        let first = concat(concat(base, *tm), gs.ctm);
        let mut text = String::new();
        let mut xs: Vec<f64> = Vec::new();
        // The text for the hooks, with spaces for wide kerns.
        let mut spaced = String::new();
        // Where its characters start, on the page.
        let mut char_x: Vec<f64> = Vec::new();
        let mut codes: Vec<u32> = Vec::new();
        let mut glyphs: Vec<(u32, Matrix, f64)> = Vec::new();
        let mut advance = 0.0;
        let type3 = matches!(font.program, Program::Type3 { .. });
        // The glyphs' width in a monospaced font (verbatim text).
        let mono = if type3 { None } else { font.monospaced() };
        let visible = gs.mode != 3 && gs.mode != 7;
        for item in items {
            match item {
                Object::String(raw) => {
                    // Each glyph counts as an operator.
                    self.ops += raw.len();
                    if self.ops > MAX_OPS {
                        break;
                    }
                    let bytes = string::bytes(raw);
                    for (code, len) in font.codes(&bytes) {
                        let trm = concat(concat(base, *tm), gs.ctm);
                        let w0 = if type3 {
                            font.width(code) * font.matrix[0]
                        } else {
                            font.width(code) / 1000.0
                        };
                        let adv = (w0 * size
                            + gs.char_spacing
                            + if len == 1 && code == 32 {
                                gs.word_spacing
                            } else {
                                0.0
                            })
                            * th;
                        glyphs.push((code, trm, w0));
                        // The text layer: positions in the first glyph's
                        // units (one em), spread over a ligature's advance.
                        let t = font.text(code, len);
                        let known = !t.is_empty();
                        let k = t.chars().count().max(1);
                        for (j, c) in t.chars().enumerate() {
                            xs.push(
                                (advance + w0 * size * th * j as f64 / k as f64)
                                    / (size * th).max(1e-9),
                            );
                            text.push(c);
                        }
                        spaced.push_str(&t);
                        for j in 0..t.chars().count() {
                            let f = w0 * j as f64 / k as f64;
                            let (x, _) = apply(self.flip, trm[4] + trm[0] * f, trm[5] + trm[1] * f);
                            char_x.push(x);
                            codes.push(code);
                        }
                        // A glyph without a text, in a font of symbols.
                        if !known && len == 1 {
                            spaced.push(UNKNOWN);
                            char_x.push(apply(self.flip, trm[4], trm[5]).0);
                            codes.push(code);
                        }
                        advance += adv;
                        *tm = concat([1.0, 0.0, 0.0, 1.0, adv, 0.0], *tm);
                    }
                }
                o => {
                    let adj = num(o).unwrap_or(0.0);
                    // In a monospaced font, a space per glyph width (from a half).
                    let w = mono.map_or(f64::MAX, |w| w / 1000.0);
                    let least = mono.map_or(150.0, |w| (w / 2.0).max(150.0));
                    if adj <= -least && !spaced.is_empty() && !spaced.ends_with(' ') {
                        if self.editable {
                            xs.push(advance / (size * th).max(1e-9));
                            text.push(' ');
                        }
                        let n = ((-adj / 1000.0 / w).round() as usize).clamp(1, 64);
                        for j in 0..n {
                            spaced.push(' ');
                            let step = if n > 1 { w * size * th * j as f64 } else { 0.0 };
                            let m = concat(
                                concat(base, concat([1.0, 0.0, 0.0, 1.0, step, 0.0], *tm)),
                                gs.ctm,
                            );
                            char_x.push(apply(self.flip, m[4], m[5]).0);
                            codes.push(u32::MAX);
                        }
                    }
                    let adv = -adj / 1000.0 * size * th;
                    advance += adv;
                    *tm = concat([1.0, 0.0, 0.0, 1.0, adv, 0.0], *tm);
                }
            }
        }
        let taken = if spaced.is_empty() {
            false
        } else {
            let last = concat(concat(base, *tm), gs.ctm);
            let color = match (&frame.forced, &gs.fill) {
                (Some(c), _) | (None, Paint::Color(c)) => *c,
                _ => [0.0; 3],
            };
            let flip = self.flip;
            let page = |m: Matrix| apply(flip, m[4], m[5]);
            let marks: Vec<usize> = self.marks.iter().map(|m| m.0).collect();
            let run = TextRun {
                text: spaced,
                char_x: &char_x,
                codes: &codes,
                start: page(first),
                end: page(last),
                // The em, not the `Tf` size: LuaTeX scales the latter
                // for CFF fonts whose units per em are not 1000.
                size: first[2].hypot(first[3]) * font.em,
                font: font.base_font.rsplit('+').next().unwrap_or(""),
                color,
                alpha: gs.fill_alpha,
                visible,
                marks: &marks,
            };
            self.hooks.text(&run)
        };
        let as_text = self.editable
            && visible
            && !type3
            && !text.trim().is_empty()
            && !is_math_font(&font.base_font)
            && !text.chars().any(needs_shaping)
            && glyphs.iter().all(|&(code, _, _)| {
                !font
                    .text(code, if font.two_byte { 2 } else { 1 })
                    .is_empty()
            });
        if visible && !taken && !as_text {
            let fill = self.paint_value(frame, gs, &gs.fill.clone(), gs.fill_alpha);
            for (code, trm, w0) in glyphs {
                if self.ops > MAX_OPS {
                    break;
                }
                self.draw_glyph(frame, gs, &font, code, trm, &fill, out);
                self.cover(gs, trm, [0.0, -0.25, w0.max(0.0), 0.85]);
            }
        }
        if as_text {
            let fill = self.paint_value(frame, gs, &gs.fill.clone(), gs.fill_alpha);
            let (family, weight, style) = css_font(&font.base_font);
            let mut attrs = format!(" font-family=\"{}\"", escape(&family));
            if weight != 400 {
                let _ = write!(attrs, " font-weight=\"{weight}\"");
            }
            if style {
                attrs.push_str(" font-style=\"italic\"");
            }
            let _ = write!(attrs, " fill=\"{fill}\"");
            if gs.fill_alpha < 1.0 {
                let _ = write!(attrs, " fill-opacity=\"{}\"", n(gs.fill_alpha));
            }
            // One text unit (an em) in page space (y up, in the page's
            // flipped group): upright text gets its size and positions in
            // points, flipped back; other text a transform.
            let c = first;
            if c[1].abs() < 1e-9 && c[2].abs() < 1e-9 && c[0] > 0.0 && c[3] > 0.0 {
                let x: Vec<String> = xs.iter().map(|v| n(c[4] + v * c[0])).collect();
                let _ = writeln!(
                    out,
                    "<text xml:space=\"preserve\" font-size=\"{}\"{attrs} x=\"{}\" y=\"{}\" transform=\"scale(1,-1)\">{}</text>",
                    n(c[3] * font.em),
                    x.join(" "),
                    n(-c[5]),
                    escape(&text)
                );
            } else {
                let flip = concat([1.0, 0.0, 0.0, -1.0, 0.0, 0.0], first);
                let x: Vec<String> = xs.iter().map(|v| n(*v)).collect();
                let _ = writeln!(
                    out,
                    "<text xml:space=\"preserve\" font-size=\"{}\"{attrs} x=\"{}\" y=\"0\"{}>{}</text>",
                    n(font.em),
                    x.join(" "),
                    matrix_attr(flip),
                    escape(&text)
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_glyph(
        &mut self,
        frame: &Frame,
        gs: &GState,
        font: &Rc<Font>,
        code: u32,
        trm: Matrix,
        fill: &str,
        out: &mut String,
    ) {
        if let Program::Type3 { procs, resources } = &font.program {
            let Some(GlyphId::Name(nm)) = font.glyph(code) else {
                return;
            };
            let Some(s) = procs.get(&nm) else {
                return;
            };
            let Ok(data) = self.pdf.decode_stream(s) else {
                return;
            };
            let m = concat(font.matrix, trm);
            let res = match resources {
                Some(r) => Resources::new(self.pdf, Some(r)),
                None => frame.res.clone(),
            };
            // `d1` glyphs take the current colour.
            let coloured = data.windows(2).any(|w| w == b"d0");
            let forced = match (&gs.fill, coloured) {
                (Paint::Color(c), false) => Some(*c),
                _ => frame.forced,
            };
            let mut f = Frame {
                res,
                base: m,
                forced,
                depth: frame.depth + 1,
            };
            let mut sub = GState::new(m);
            sub.fill_alpha = gs.fill_alpha;
            self.run(&data, &mut f, sub, out);
            return;
        }
        let m = concat(font.matrix, trm);
        let Some(g) = font.glyph(code) else {
            return;
        };
        if matches!(font.program, Program::None) {
            let text = font.text(code, if font.two_byte { 2 } else { 1 });
            let family = font
                .base_font
                .rsplit('+')
                .next()
                .unwrap_or("serif")
                .to_owned();
            let flip = concat([1.0, 0.0, 0.0, -1.0, 0.0, 0.0], trm);
            let _ = writeln!(
                out,
                "<text font-family=\"{}, serif\" font-size=\"1\" fill=\"{fill}\"{}>{}</text>",
                escape(&family),
                matrix_attr(flip),
                escape(&text)
            );
            return;
        }
        let Some(id) = self.glyph_def(font, &g) else {
            return;
        };
        let mut attrs = String::new();
        let (do_fill, do_stroke) = match gs.mode % 4 {
            1 => (false, true),
            2 => (true, true),
            _ => (true, false),
        };
        if do_fill {
            let _ = write!(attrs, " fill=\"{fill}\"");
            if gs.fill_alpha < 1.0 {
                let _ = write!(attrs, " fill-opacity=\"{}\"", n(gs.fill_alpha));
            }
        } else {
            attrs.push_str(" fill=\"none\"");
        }
        if do_stroke {
            let stroke = self.paint_value(frame, gs, &gs.stroke.clone(), gs.stroke_alpha);
            // The line width in glyph units.
            let scale = |m: Matrix| (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
            let k = scale(gs.ctm) / scale(m).max(1e-12);
            let mut g2 = gs.clone();
            g2.line_width *= k;
            let _ = write!(attrs, " stroke=\"{stroke}\"");
            stroke_attrs(&g2, &mut attrs);
        }
        let _ = writeln!(
            out,
            "<use xlink:href=\"#{id}\"{attrs}{}{}/>",
            matrix_attr(m),
            blend_attr(gs)
        );
    }

    /// Links of the page's annotations, over the page.
    fn links(&mut self, page: &Dict, out: &mut String) {
        let pdf = self.pdf;
        let Some(Object::Array(annots)) = page.get(b"Annots").and_then(|a| resolve(pdf, a)) else {
            return;
        };
        for a in annots {
            let Some(Object::Dict(d)) = resolve(pdf, &a) else {
                continue;
            };
            if !matches!(d.get(b"Subtype"), Some(Object::Name(t)) if t == b"Link") {
                continue;
            }
            let r = d
                .get(b"Rect")
                .and_then(|r| resolve(pdf, r))
                .map(|r| nums(&r))
                .unwrap_or_default();
            if r.len() != 4 {
                continue;
            }
            let action = d.get(b"A").and_then(|x| resolve(pdf, x));
            let href = match action {
                Some(Object::Dict(act)) => match act.get(b"S") {
                    Some(Object::Name(s)) if s == b"URI" => {
                        match act.get(b"URI").and_then(|u| resolve(pdf, u)) {
                            Some(Object::String(u)) => {
                                Some(String::from_utf8_lossy(&string::bytes(&u)).into_owned())
                            }
                            _ => None,
                        }
                    }
                    Some(Object::Name(s)) if s == b"GoTo" => act
                        .get(b"D")
                        .and_then(|dest| self.dest_page(dest))
                        .map(|p| format!("#page{p}")),
                    _ => None,
                },
                _ => d
                    .get(b"Dest")
                    .and_then(|dest| self.dest_page(dest))
                    .map(|p| format!("#page{p}")),
            };
            if let Some(h) = href {
                let (x0, x1) = (r[0].min(r[2]), r[0].max(r[2]));
                let (y0, y1) = (r[1].min(r[3]), r[1].max(r[3]));
                let _ = writeln!(
                    out,
                    "<a xlink:href=\"{}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#000\" fill-opacity=\"0\"/></a>",
                    escape(&h),
                    n(x0),
                    n(y0),
                    n(x1 - x0),
                    n(y1 - y0)
                );
            }
        }
    }

    /// The page number of a destination (an array, or a name looked up
    /// in the catalog's `/Dests` or `/Names` tree).
    /// Tells the hooks about the page's annotations.
    fn annotations(&mut self, page: &Dict) {
        let pdf = self.pdf;
        let Some(Object::Array(annots)) = page.get(b"Annots").and_then(|a| resolve(pdf, a)) else {
            return;
        };
        let text = |o: Option<Object>| match o {
            Some(Object::String(u)) => {
                Some(String::from_utf8_lossy(&string::bytes(&u)).into_owned())
            }
            _ => None,
        };
        // A file specification: a string or a dictionary's `/F` or `/UF`.
        let file = |o: Option<Object>| match o {
            Some(Object::Dict(fs)) => text(fs.get(b"UF").and_then(|x| resolve(pdf, x)))
                .or_else(|| text(fs.get(b"F").and_then(|x| resolve(pdf, x)))),
            o => text(o),
        };
        for a in annots {
            let Some(Object::Dict(d)) = resolve(pdf, &a) else {
                continue;
            };
            let r = d
                .get(b"Rect")
                .and_then(|r| resolve(pdf, r))
                .map(|r| nums(&r))
                .unwrap_or_default();
            if r.len() != 4 {
                continue;
            }
            let (x0, y0) = apply(self.flip, r[0], r[1]);
            let (x1, y1) = apply(self.flip, r[2], r[3]);
            let mut an = Annotation {
                rect: [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)],
                subtype: match d.get(b"Subtype") {
                    Some(Object::Name(t)) => String::from_utf8_lossy(&decode_name(t)).into_owned(),
                    _ => String::new(),
                },
                ..Annotation::default()
            };
            match d.get(b"A").and_then(|x| resolve(pdf, x)) {
                Some(Object::Dict(act)) => match act.get(b"S") {
                    Some(Object::Name(s)) if s == b"URI" => {
                        an.uri = text(act.get(b"URI").and_then(|u| resolve(pdf, u)));
                    }
                    Some(Object::Name(s)) if s == b"GoTo" => {
                        an.page = act.get(b"D").and_then(|dest| self.dest_page(dest));
                    }
                    Some(Object::Name(s)) if s == b"Launch" => {
                        an.file = file(act.get(b"F").and_then(|x| resolve(pdf, x)));
                    }
                    _ => {
                        for (k, v) in &act.0 {
                            let v = match resolve(pdf, v) {
                                Some(Object::Name(nm)) => {
                                    String::from_utf8_lossy(&decode_name(&nm)).into_owned()
                                }
                                Some(Object::Bool(b)) => b.to_string(),
                                // A time as `[units per-second]` (`/Start`,
                                // `/Duration`), in seconds.
                                Some(Object::Array(t))
                                    if t.len() == 2
                                        && num(&t[1]).is_some_and(|s| s > 0.0)
                                        && num(&t[0]).is_some() =>
                                {
                                    n(num(&t[0]).unwrap_or(0.0) / num(&t[1]).unwrap_or(1.0))
                                }
                                Some(o) => match o.as_f64() {
                                    Some(x) => n(x),
                                    None => continue,
                                },
                                None => continue,
                            };
                            an.activation
                                .push((String::from_utf8_lossy(&decode_name(k)).into_owned(), v));
                        }
                    }
                },
                _ => an.page = d.get(b"Dest").and_then(|dest| self.dest_page(dest)),
            }
            if let Some(Object::Dict(m)) = d.get(b"Movie").and_then(|x| resolve(pdf, x)) {
                an.file = file(m.get(b"F").and_then(|x| resolve(pdf, x)));
            }
            if let Some(Object::Stream(snd)) = d.get(b"Sound").and_then(|x| resolve(pdf, x)) {
                an.file = file(snd.dict.get(b"F").and_then(|x| resolve(pdf, x)));
            }
            if an.subtype == "RichMedia" {
                self.rich_media(&d, &mut an);
            }
            self.hooks.annotation(&an);
        }
    }

    /// The video of a RichMedia annotation (ISO 32000-2, 13.7), as media9
    /// writes it: the instance's asset when it is a video, else the asset
    /// its Flash player's `source=` names, else the first video among the
    /// assets; its data when the PDF embeds it; `?loop` when the player
    /// loops, `autostart` when it plays at once (`autoPlay=true`); the
    /// activation's condition.
    fn rich_media(&self, annot: &Dict, an: &mut Annotation) {
        let pdf = self.pdf;
        let dict = |o: Option<&Object>| match o.and_then(|x| resolve(pdf, x)) {
            Some(Object::Dict(d)) => Some(d),
            _ => None,
        };
        let text = |o: Option<&Object>| match o.and_then(|x| resolve(pdf, x)) {
            Some(Object::String(u)) => {
                Some(String::from_utf8_lossy(&string::bytes(&u)).into_owned())
            }
            Some(Object::Stream(st)) => pdf
                .decode_stream(&st)
                .ok()
                .map(|b| String::from_utf8_lossy(&b).into_owned()),
            _ => None,
        };
        let name_of = |fs: &Dict| text(fs.get(b"UF")).or_else(|| text(fs.get(b"F")));
        let Some(content) = dict(annot.get(b"RichMediaContent")) else {
            return;
        };
        // The assets: a name tree of file specifications.
        let mut assets: Vec<(String, Dict)> = Vec::new();
        let mut stack: Vec<Dict> = dict(content.get(b"Assets")).into_iter().collect();
        while let Some(node) = stack.pop() {
            if assets.len() > 1000 {
                break;
            }
            if let Some(Object::Array(names)) = node.get(b"Names").and_then(|x| resolve(pdf, x)) {
                for pair in names.chunks(2) {
                    if let [k, v] = pair
                        && let (Some(k), Some(v)) = (text(Some(k)), dict(Some(v)))
                    {
                        assets.push((k, v));
                    }
                }
            }
            if let Some(Object::Array(kids)) = node.get(b"Kids").and_then(|x| resolve(pdf, x)) {
                stack.extend(kids.iter().filter_map(|k| dict(Some(k))).take(1000));
            }
        }
        // The first configuration's first instance: its asset and its
        // Flash variables.
        let instance = match content.get(b"Configurations").and_then(|x| resolve(pdf, x)) {
            Some(Object::Array(configs)) => {
                configs.first().and_then(|c| dict(Some(c))).and_then(|c| {
                    match c.get(b"Instances").and_then(|x| resolve(pdf, x)) {
                        Some(Object::Array(i)) => i.first().and_then(|i| dict(Some(i))),
                        _ => None,
                    }
                })
            }
            _ => None,
        };
        let asset = instance.as_ref().and_then(|i| dict(i.get(b"Asset")));
        let vars = instance
            .as_ref()
            .and_then(|i| dict(i.get(b"Params")))
            .and_then(|p| text(p.get(b"FlashVars")))
            .unwrap_or_default();
        let var = |k: &str| {
            vars.split('&').find_map(|kv| {
                kv.split_once('=')
                    .filter(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_owned())
            })
        };
        let by_name = |n: &str| {
            let base = n.rsplit('/').next().unwrap_or(n);
            assets
                .iter()
                .find(|(k, _)| k == n || k.rsplit('/').next() == Some(base))
                .map(|(k, fs)| (k.clone(), Some(fs.clone())))
        };
        let chosen: Option<(String, Option<Dict>)> = asset
            .as_ref()
            .and_then(|fs| {
                name_of(fs)
                    .filter(|n| is_media_name(n))
                    .map(|n| (n, Some(fs.clone())))
            })
            .or_else(|| {
                let src = var("source")?;
                by_name(&src).or(Some((src, None)))
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|(k, _)| is_media_name(k))
                    .map(|(k, fs)| (k.clone(), Some(fs.clone())))
            });
        let Some((name, fs)) = chosen else {
            return;
        };
        an.embedded = fs
            .as_ref()
            .and_then(|fs| dict(fs.get(b"EF")))
            .and_then(|ef| ef.get(b"F").and_then(|x| resolve(pdf, x)))
            .and_then(|o| match o {
                Object::Stream(st) => pdf.decode_stream(&st).ok(),
                _ => None,
            });
        // The player's options as pdfpc's after the name (`?loop`).
        let options: Vec<&str> = [("loop", "loop"), ("autoPlay", "autostart")]
            .into_iter()
            .filter(|(k, _)| var(k).is_some_and(|v| v == "true"))
            .map(|(_, o)| o)
            .collect();
        an.file = Some(if options.is_empty() {
            name
        } else {
            format!("{name}?{}", options.join("&"))
        });
        if let Some(Object::Name(c)) = dict(annot.get(b"RichMediaSettings"))
            .and_then(|s| dict(s.get(b"Activation")))
            .and_then(|a| a.get(b"Condition").and_then(|x| resolve(pdf, x)))
        {
            an.activation.push((
                "Condition".to_owned(),
                String::from_utf8_lossy(&decode_name(&c)).into_owned(),
            ));
        }
    }

    fn dest_page(&self, dest: &Object) -> Option<usize> {
        let pdf = self.pdf;
        let d = resolve(pdf, dest)?;
        let arr = match &d {
            Object::Array(a) => a.clone(),
            Object::Name(_) | Object::String(_) => {
                let key = match &d {
                    Object::Name(nm) => decode_name(nm),
                    Object::String(s) => string::bytes(s),
                    _ => unreachable!(),
                };
                let found = self.named_dest(&key)?;
                match resolve(pdf, &found)? {
                    Object::Array(a) => a,
                    Object::Dict(dd) => match dd.get(b"D").and_then(|x| resolve(pdf, x))? {
                        Object::Array(a) => a,
                        _ => return None,
                    },
                    _ => return None,
                }
            }
            _ => return None,
        };
        match arr.first()? {
            Object::Ref(num, _) => self.page_numbers.get(num).copied(),
            Object::Int(i) => Some(*i as usize + 1),
            _ => None,
        }
    }

    fn named_dest(&self, key: &[u8]) -> Option<Object> {
        let pdf = self.pdf;
        let root = match resolve(pdf, pdf.trailer().get(b"Root")?)? {
            Object::Dict(d) => d,
            _ => return None,
        };
        if let Some(Object::Dict(dests)) = root.get(b"Dests").and_then(|x| resolve(pdf, x))
            && let Some(v) = dests.get(key)
        {
            return Some(v.clone());
        }
        let names = match resolve(pdf, root.get(b"Names")?)? {
            Object::Dict(d) => d,
            _ => return None,
        };
        let tree = resolve(pdf, names.get(b"Dests")?)?;
        self.name_tree(&tree, key, 0)
    }

    fn name_tree(&self, node: &Object, key: &[u8], depth: u32) -> Option<Object> {
        let pdf = self.pdf;
        if depth > 32 {
            return None;
        }
        let Object::Dict(d) = resolve(pdf, node)? else {
            return None;
        };
        if let Some(Object::Array(pairs)) = d.get(b"Names").and_then(|x| resolve(pdf, x)) {
            for p in pairs.chunks(2) {
                if let Object::String(s) = &p[0]
                    && string::bytes(s) == key
                {
                    return p.get(1).cloned();
                }
            }
        }
        if let Some(Object::Array(kids)) = d.get(b"Kids").and_then(|x| resolve(pdf, x)) {
            for k in kids {
                if let Some(v) = self.name_tree(&k, key, depth + 1) {
                    return Some(v);
                }
            }
        }
        None
    }
}

fn stroke_attrs(gs: &GState, attrs: &mut String) {
    if gs.line_width <= 0.0 {
        // The thinnest line a device can draw.
        attrs.push_str(" stroke-width=\"1\" vector-effect=\"non-scaling-stroke\"");
    } else {
        let _ = write!(attrs, " stroke-width=\"{}\"", n(gs.line_width));
    }
    match gs.cap {
        1 => attrs.push_str(" stroke-linecap=\"round\""),
        2 => attrs.push_str(" stroke-linecap=\"square\""),
        _ => {}
    }
    match gs.join {
        1 => attrs.push_str(" stroke-linejoin=\"round\""),
        2 => attrs.push_str(" stroke-linejoin=\"bevel\""),
        _ => {}
    }
    if gs.join == 0 && (gs.miter - 4.0).abs() > 1e-9 {
        let _ = write!(attrs, " stroke-miterlimit=\"{}\"", n(gs.miter.max(1.0)));
    }
    if let Some((arr, phase)) = &gs.dash {
        let v: Vec<String> = arr.iter().map(|x| n(*x)).collect();
        let _ = write!(attrs, " stroke-dasharray=\"{}\"", v.join(" "));
        if *phase != 0.0 {
            let _ = write!(attrs, " stroke-dashoffset=\"{}\"", n(*phase));
        }
    }
    if gs.stroke_alpha < 1.0 {
        let _ = write!(attrs, " stroke-opacity=\"{}\"", n(gs.stroke_alpha));
    }
}

fn blend_attr(gs: &GState) -> String {
    gs.blend
        .as_ref()
        .map_or(String::new(), |b| format!(" style=\"mix-blend-mode:{b}\""))
}

fn blend_css(name: &[u8]) -> Option<&'static str> {
    Some(match name {
        b"Multiply" => "multiply",
        b"Screen" => "screen",
        b"Overlay" => "overlay",
        b"Darken" => "darken",
        b"Lighten" => "lighten",
        b"ColorDodge" => "color-dodge",
        b"ColorBurn" => "color-burn",
        b"HardLight" => "hard-light",
        b"SoftLight" => "soft-light",
        b"Difference" => "difference",
        b"Exclusion" => "exclusion",
        b"Hue" => "hue",
        b"Saturation" => "saturation",
        b"Color" => "color",
        b"Luminosity" => "luminosity",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strings of a mark: UTF-16BE with a byte order mark, UTF-8
    /// without; what is damaged is replaced.
    #[test]
    fn strings_of_marks() {
        assert_eq!(text_string("p\u{e9}".as_bytes()), "p\u{e9}");
        assert_eq!(
            text_string(&[0xfe, 0xff, 0x09, 0x26, 0x09, 0x41, 0xd8, 0x35, 0xdc, 0x00]),
            "\u{926}\u{941}\u{1d400}"
        );
        assert_eq!(text_string(&[0xfe, 0xff, 0xd8, 0x35]), "\u{fffd}");
        assert_eq!(text_string(&[0xfe, 0xff, 0x00, 0x41, 0x00]), "A\u{fffd}");
        assert_eq!(text_string(&[0xfe, 0xff]), "");
        assert_eq!(text_string(&[b'a', 0xff]), "a\u{fffd}");
    }

    /// `n` writes the digits of `{:.3}` (ties to even on the exact value).
    #[test]
    fn numbers_as_format_writes_them() {
        let exact = |v: f64| {
            let s = format!("{v:.3}");
            let s = s.trim_end_matches('0').trim_end_matches('.');
            if s == "-0" {
                "0".to_owned()
            } else {
                s.to_owned()
            }
        };
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut vals = vec![
            0.0,
            -0.0,
            0.0005,
            -0.0005,
            0.0015,
            1.0625,
            2.5e-4,
            1e-300,
            5e-324,
            999999999999999.9,
        ];
        for _ in 0..200_000 {
            let r = next();
            let v = match r % 4 {
                // Ties: k/2000 for an odd k, often exact in binary.
                0 => (r >> 8) as f64 % 2_000_000.0 / 2000.0,
                1 => f64::from_bits(r) % 1e15,
                2 => (r >> 11) as f64 / (1u64 << 53) as f64 * 1000.0 - 500.0,
                _ => ((r >> 20) % 100_000) as f64 / 8.0,
            };
            if v.is_finite() {
                vals.push(if r & 1 == 0 { v } else { -v });
            }
        }
        for v in vals {
            assert_eq!(n(v), exact(v), "{v:e}");
        }
    }

    #[test]
    fn matrices() {
        let m = concat(
            [2.0, 0.0, 0.0, 2.0, 1.0, 1.0],
            [1.0, 0.0, 0.0, 1.0, 10.0, 0.0],
        );
        assert_eq!(apply(m, 1.0, 1.0), (13.0, 3.0));
        let i = invert(m).unwrap();
        let (x, y) = apply(i, 13.0, 3.0);
        assert!((x - 1.0).abs() < 1e-9 && (y - 1.0).abs() < 1e-9);
    }

    #[test]
    fn numbers() {
        assert_eq!(n(1.0), "1");
        assert_eq!(n(-0.0001), "0");
        assert_eq!(n(2.5), "2.5");
        assert_eq!(n(1.23456), "1.235");
        assert_eq!(n(1e300), "1e300");
    }

    #[test]
    fn font_names() {
        let f = |name| css_font(name);
        assert_eq!(
            f("ABCDEF+LMRoman10-Regular"),
            ("'Latin Modern Roman', serif".to_owned(), 400, false)
        );
        assert_eq!(
            f("LMRomanSlant10-Regular"),
            ("'Latin Modern Roman Slanted', serif".to_owned(), 400, true)
        );
        assert_eq!(
            f("LMMono10-Regular"),
            ("'Latin Modern Mono', monospace".to_owned(), 400, false)
        );
        assert_eq!(
            f("CMBX12"),
            ("'Latin Modern Roman', serif".to_owned(), 700, false)
        );
        assert!(f("CMTI10").2);
        assert_eq!(
            f("TeXGyrePagella-BoldItalic"),
            ("'TeX Gyre Pagella', serif".to_owned(), 700, true)
        );
        assert_eq!(
            f("Inter-Regular"),
            ("'Inter', serif".to_owned(), 400, false)
        );
        assert!(is_math_font("XYZ+CMMI10") && is_math_font("LatinModernMath-Regular"));
        assert!(!is_math_font("LMRoman10-Regular"));
        assert!(needs_shaping('ب') && needs_shaping('\u{301}') && !needs_shaping('é'));
    }

    /// A PDF file of one page with resources `res` and contents
    /// `content`, and the objects `objs` (numbered from 4).
    pub(crate) fn pdf_file(res: &str, content: &str, objs: &[&str]) -> PdfFile {
        let mut bodies = vec![
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
            format!(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Resources{res}/Contents {} 0 R>>",
                objs.len() + 4
            ),
        ];
        bodies.extend(objs.iter().map(|o| (*o).to_owned()));
        bodies.push(format!(
            "<</Length {}>>stream\n{content}\nendstream",
            content.len() + 1
        ));
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, b) in bodies.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{b}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", bodies.len() + 1).as_bytes(),
        );
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n",
                bodies.len() + 1
            )
            .as_bytes(),
        );
        PdfFile::parse(&out).unwrap()
    }

    /// Forms that draw themselves, directly or through a soft mask, are
    /// left out (found by fuzzing: each drew itself twice, 2^24 times in
    /// all).
    #[test]
    fn forms_that_draw_themselves() {
        let form = "<</Type/XObject/Subtype/Form/BBox[0 0 10 10]/Resources<</XObject<</X 4 0 R>>>>/Length 28>>stream\n0 0 5 5 re f /X Do /X Do\nendstream";
        let pdf = pdf_file("<</XObject<</X 4 0 R>>>>", "/X Do", &[form]);
        let c = convert(&pdf);
        assert!(
            c.warnings.iter().any(|w| w.contains("draws itself")),
            "{:?}",
            c.warnings
        );
        assert!(c.svg.len() < 10_000);
        let gs = "<</Type/ExtGState/SMask<</S/Luminosity/G 5 0 R>>>>";
        let mask = "<</Type/XObject/Subtype/Form/BBox[0 0 10 10]/Group<</S/Transparency>>/Resources<</ExtGState<</G 4 0 R>>>>/Length 19>>stream\n/G gs 0 0 5 5 re f\nendstream";
        let pdf = pdf_file(
            "<</ExtGState<</G 4 0 R>>>>",
            "/G gs 0 0 9 9 re f",
            &[gs, mask],
        );
        let c = convert(&pdf);
        assert!(
            c.warnings.iter().any(|w| w.contains("draws itself")),
            "{:?}",
            c.warnings
        );
    }

    /// Distinct forms that each draw the next one four times: the page's
    /// operators are limited.
    #[test]
    fn exponential_forms_are_cut() {
        let mut objs = Vec::new();
        let levels = 14;
        for i in 0..levels {
            let next = if i + 1 < levels {
                "/N Do /N Do /N Do /N Do"
            } else {
                "0 0 1 1 re f"
            };
            objs.push(format!(
                "<</Type/XObject/Subtype/Form/BBox[0 0 10 10]/Resources<</XObject<</N {} 0 R>>>>/Length {}>>stream\n{next}\nendstream",
                i + 5,
                next.len() + 1
            ));
        }
        let objs: Vec<&str> = objs.iter().map(String::as_str).collect();
        let pdf = pdf_file("<</XObject<</N 4 0 R>>>>", "/N Do", &objs);
        let c = convert(&pdf);
        assert!(
            c.warnings.iter().any(|w| w.contains("too much content")),
            "{:?}",
            c.warnings
        );
    }
}
