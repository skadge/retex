//! Checks of a PDF for what printers' preflight flags beyond the PDF/X
//! standard (the Ghent Workgroup's GWG 2022 specification and common
//! prepress practice): images of too low a resolution at their printed
//! size, total ink coverage, small text in rich black or in several
//! inks, small white text,
//! white set to overprint, hairlines, registration colour, content close
//! to the trim, art that stops at the trim without bleed, and bitmap
//! fonts.
//!
//! The pages are interpreted (their content streams and the forms they
//! draw) with the graphics state that matters for these checks: the
//! transformation, the clipping box, the colours and overprint, the line
//! width and the text state. Findings are grouped by kind and page, with
//! a count, the worst value and the place of the worst object, so that a
//! page of full-bleed art gives one finding, not one per object.
//! The bleed is checked on the rendered page instead (module `edges`),
//! and a form XObject is one object for the safety margin.

use std::collections::BTreeMap;

use retex_image::pdf::{Dict, Object, PdfFile};

use crate::boxes::{MM, Rect};
use crate::content::{self, Token};
use crate::table::{Entry, Table};

/// The least resolution of contone (colour and gray) images, in pixels
/// per inch at the printed size: GWG 2022 reports images below 150 ppi
/// as errors for offset printing.
pub const MIN_PPI: f64 = 150.0;
/// Below this resolution, GWG 2022 warns that a contone image may print
/// soft (150 to 224 ppi): a note.
pub const LOW_PPI: f64 = 225.0;
/// The least resolution of one-bit images (GWG 2022, offset).
pub const MIN_BITMAP_PPI: f64 = 550.0;
/// Above this resolution, an image is far finer than any press prints.
pub const MAX_PPI: f64 = 1200.0;
/// The total ink coverage above which inks dry poorly (GWG 2022,
/// sheet-fed offset on coated paper: 320%).
pub const MAX_INK: f64 = 3.2;
// The sizes and widths below are in PostScript points (bp), the unit of
// PDF and of GWG 2022's limits, and the limits are exact: TeX's 8 pt is
// 7.97 bp, below 8.

/// What a size may fall short of a limit by and still meet it: the
/// rounding of the matrices that scale it (MetaPost's labels at 8 bp
/// are 7.99999 bp).
const NOISE: f64 = 1e-3;

/// Text below this size is not printed in rich black (GWG 2022: 12 pt).
pub const RICH_BLACK_TEXT: f64 = 12.0;
/// White (reversed) text below this size fills in (GWG 2022, offset: 8 pt).
pub const WHITE_TEXT: f64 = 8.0;
/// Text below this size is printed in one ink (GWG 2022: 8 pt), since
/// the inks of a mixture misregister.
pub const SMALL_TEXT_INKS: f64 = 8.0;
/// Lines thinner than this may not print (GWG 2022: 0.25 pt).
pub const HAIRLINE: f64 = 0.25;
/// Black text below this size, and black lines thinner than
/// [`BLACK_LINE`], overprint the inks under them (GWG 2022: 12 pt, 2 pt).
pub const BLACK_TEXT: f64 = crate::overprint::TEXT;
/// See [`BLACK_TEXT`].
pub const BLACK_LINE: f64 = crate::overprint::LINE;
/// The most areas of colour remembered on a page, for the black that
/// knocks out of them; beyond, they are merged into their bounding box.
const MAX_AREAS: usize = 2048;
/// The safety margin inside the trim (3 mm).
pub const SAFETY: f64 = 3.0 * MM;
/// The bleed art needs beyond the trim when the page has none (3 mm).
pub const BLEED: f64 = 3.0 * MM;
/// Images smaller than this (pixels) are not checked for resolution:
/// one-pixel fills and dots.
const TINY_IMAGE: u32 = 4;

/// What a check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A contone image below [`MIN_PPI`] at its printed size.
    LowResolution,
    /// A contone image from [`MIN_PPI`] to below [`LOW_PPI`] (a note).
    ModerateResolution,
    /// A one-bit image below [`MIN_BITMAP_PPI`].
    LowResolutionBitmap,
    /// An image above [`MAX_PPI`] (a note: the file is larger than
    /// needed).
    HighResolution,
    /// Total ink above [`MAX_INK`].
    InkCoverage,
    /// Text below [`RICH_BLACK_TEXT`] in black with other inks.
    RichBlackText,
    /// White text below [`WHITE_TEXT`].
    SmallWhiteText,
    /// Text below [`SMALL_TEXT_INKS`] printed with more than one ink.
    SmallTextInks,
    /// A white object set to overprint: it disappears on press.
    WhiteOverprint,
    /// Black text below [`BLACK_TEXT`] (DeviceCMYK, black ink alone)
    /// over other inks, knocking out of them instead of overprinting.
    BlackTextKnockout,
    /// A black line thinner than [`BLACK_LINE`] over other inks, knocking
    /// out of them.
    BlackLineKnockout,
    /// A line (or filled rule) thinner than [`HAIRLINE`], or of width 0.
    Hairline,
    /// Registration colour (the `All` separation) inside the bleed.
    Registration,
    /// An object less than [`SAFETY`] inside the trim; a form XObject
    /// (an included graphic) is one object.
    NearTrim,
    /// Art that reaches the trim and stops before the end of the bleed
    /// (or of [`BLEED`]), on the rendered page.
    NoBleed,
    /// A Type 3 font drawn from bitmaps (METAFONT's PK fonts).
    BitmapFont,
}

impl Kind {
    /// Every check, in the order of a report.
    pub const ALL: [Kind; 16] = [
        Kind::LowResolution,
        Kind::ModerateResolution,
        Kind::LowResolutionBitmap,
        Kind::HighResolution,
        Kind::InkCoverage,
        Kind::RichBlackText,
        Kind::SmallWhiteText,
        Kind::SmallTextInks,
        Kind::WhiteOverprint,
        Kind::BlackTextKnockout,
        Kind::BlackLineKnockout,
        Kind::Hairline,
        Kind::Registration,
        Kind::NearTrim,
        Kind::NoBleed,
        Kind::BitmapFont,
    ];

    /// The check in words, with its limit.
    pub fn title(self) -> String {
        let mm = |p: f64| format!("{}", (p / MM * 10.0).round() / 10.0);
        match self {
            Kind::LowResolution => format!("images of {MIN_PPI} ppi or more"),
            Kind::ModerateResolution => format!("images of {LOW_PPI} ppi or more"),
            Kind::LowResolutionBitmap => format!("one-bit images of {MIN_BITMAP_PPI} ppi or more"),
            Kind::HighResolution => format!("images of {MAX_PPI} ppi at most"),
            Kind::InkCoverage => format!("total ink {}% at most", (MAX_INK * 100.0).round()),
            Kind::RichBlackText => {
                format!("black text under {RICH_BLACK_TEXT} pt in black ink alone")
            }
            Kind::SmallWhiteText => format!("white text of {WHITE_TEXT} pt or more"),
            Kind::SmallTextInks => {
                format!("text under {SMALL_TEXT_INKS} pt in one ink")
            }
            Kind::WhiteOverprint => "no white object set to overprint".to_owned(),
            Kind::BlackTextKnockout => {
                format!("black text under {BLACK_TEXT} pt overprints")
            }
            Kind::BlackLineKnockout => {
                format!("black lines under {BLACK_LINE} pt overprint")
            }
            Kind::Hairline => format!("lines of {HAIRLINE} pt or more"),
            Kind::Registration => "no registration colour on the page".to_owned(),
            Kind::NearTrim => format!("content {} mm or more inside the trim", mm(SAFETY)),
            Kind::NoBleed => format!("art at the edge reaches {} mm of bleed", mm(BLEED)),
            Kind::BitmapFont => "no bitmap fonts".to_owned(),
        }
    }
}

/// The findings of one kind on one page.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// What.
    pub kind: Kind,
    /// The page, from 1.
    pub page: u32,
    /// How many objects (for [`Kind::NoBleed`], places along the edges).
    pub count: usize,
    /// The worst value: pixels per inch, total ink (1.0 = 100%), text
    /// size or line width (points), distance to the trim (points); for
    /// [`Kind::NoBleed`], the length of the edges where art stops short
    /// (points).
    pub value: f64,
    /// A point of the worst object, in the page's coordinates.
    pub at: (f64, f64),
    /// The worst object's box.
    pub area: Rect,
    /// The image XObject of the worst object, for images.
    pub image: Option<u32>,
    /// More about the worst object: a font's name; for text, the size its
    /// glyphs are drawn at when it is larger than the size it is set at;
    /// for [`Kind::NoBleed`], the edges and places (as "40 mm of the right
    /// edge (120 to 160 mm from the top)", in millimetres from the trim's
    /// top left corner as the page is seen).
    pub detail: Option<String>,
}

/// Why a PDF could not be checked.
pub type Error = crate::Error;

/// An affine transformation `[a b c d e f]`.
type Matrix = [f64; 6];

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m` then `n`.
fn concat(m: &Matrix, n: &Matrix) -> Matrix {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

fn apply(m: &Matrix, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// The box of `r` transformed by `m`.
fn transform(m: &Matrix, r: &Rect) -> Rect {
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in [(r[0], r[1]), (r[2], r[1]), (r[0], r[3]), (r[2], r[3])] {
        let (x, y) = apply(m, x, y);
        out[0] = out[0].min(x);
        out[1] = out[1].min(y);
        out[2] = out[2].max(x);
        out[3] = out[3].max(y);
    }
    out
}

fn intersect(a: &Rect, b: &Rect) -> Option<Rect> {
    let r = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (r[0] <= r[2] && r[1] <= r[3]).then_some(r)
}

/// A colour, as far as the checks need it.
#[derive(Clone, Debug, PartialEq)]
enum Colour {
    Gray(f64),
    Rgb([f64; 3]),
    Cmyk([f64; 4]),
    /// Separation or DeviceN: the colorants and their tints.
    Spot(Vec<Vec<u8>>, Vec<f64>),
    /// A pattern, Lab, Indexed: not looked at.
    Other,
}

/// The inks a colour prints with: cyan, magenta, yellow, black and the
/// number of other (spot) inks; and whether it is registration colour.
struct Inks {
    cmyk: [f64; 4],
    spots: usize,
    registration: bool,
}

impl Colour {
    /// Whether it is DeviceCMYK (or ICC-based CMYK) with black ink alone.
    fn black_only(&self) -> bool {
        matches!(self, Colour::Cmyk([c, m, y, k]) if *c <= 0.0 && *m <= 0.0 && *y <= 0.0 && *k > 0.0)
    }

    fn inks(&self) -> Option<Inks> {
        let mut i = Inks {
            cmyk: [0.0; 4],
            spots: 0,
            registration: false,
        };
        match self {
            Colour::Gray(g) => i.cmyk[3] = 1.0 - g.clamp(0.0, 1.0),
            // Neutral RGB is taken as black ink (as retex converts it);
            // other RGB as three inks of its complements.
            Colour::Rgb([r, g, b]) => {
                if (r - g).abs() < 0.01 && (g - b).abs() < 0.01 {
                    i.cmyk[3] = 1.0 - r.clamp(0.0, 1.0);
                } else {
                    i.cmyk = [1.0 - r, 1.0 - g, 1.0 - b, 0.0];
                }
            }
            Colour::Cmyk(c) => i.cmyk = c.map(|v| v.clamp(0.0, 1.0)),
            Colour::Spot(names, tints) => {
                for (n, &t) in names.iter().zip(tints) {
                    let t = t.clamp(0.0, 1.0);
                    match n.as_slice() {
                        b"All" if t > 0.0 => i.registration = true,
                        b"None" => {}
                        b"Cyan" => i.cmyk[0] = t,
                        b"Magenta" => i.cmyk[1] = t,
                        b"Yellow" => i.cmyk[2] = t,
                        b"Black" => i.cmyk[3] = t,
                        _ if t > 0.0 => i.spots += 1,
                        _ => {}
                    }
                }
                if i.registration {
                    i.cmyk = [1.0; 4];
                }
            }
            Colour::Other => return None,
        }
        Some(i)
    }
}

impl Inks {
    fn total(&self) -> f64 {
        self.cmyk.iter().sum::<f64>() + self.spots as f64
    }

    /// Whether it prints cyan, magenta, yellow or a spot ink.
    fn coloured(&self) -> bool {
        self.cmyk[..3].iter().any(|&v| v > 0.0) || self.spots > 0 || self.registration
    }

    /// The number of inks it prints with.
    fn count(&self) -> usize {
        self.cmyk.iter().filter(|&&v| v > 0.0).count() + self.spots
    }

    /// Whether it prints no ink: white.
    fn white(&self) -> bool {
        self.total() < 0.005 && !self.registration
    }

    /// Black with other inks under it: rich black (or registration).
    fn rich_black(&self) -> bool {
        let [c, m, y, k] = self.cmyk;
        self.registration || (k >= 0.85 && c.max(m).max(y) > 0.05)
    }
}

/// The graphics state.
#[derive(Clone)]
struct Gs {
    ctm: Matrix,
    clip: Option<Rect>,
    fill: Colour,
    stroke: Colour,
    fill_space: Space,
    stroke_space: Space,
    line_width: f64,
    overprint_fill: bool,
    overprint_stroke: bool,
    /// Overprint mode 1: zero CMYK components leave the inks below.
    overprint_mode1: bool,
    font: Option<u32>,
    size: f64,
    char_spacing: f64,
    word_spacing: f64,
    scale: f64,
    leading: f64,
    rise: f64,
    render: i64,
}

/// A colour space set with `cs`/`CS`.
#[derive(Clone, Debug)]
enum Space {
    Gray,
    Rgb,
    Cmyk,
    Spot(Vec<Vec<u8>>),
    Other,
}

impl Space {
    fn colour(&self, v: &[f64]) -> Colour {
        match (self, v) {
            (Space::Gray, [g]) => Colour::Gray(*g),
            (Space::Rgb, [r, g, b]) => Colour::Rgb([*r, *g, *b]),
            (Space::Cmyk, [c, m, y, k]) => Colour::Cmyk([*c, *m, *y, *k]),
            (Space::Spot(n), t) if t.len() == n.len() => Colour::Spot(n.clone(), t.to_vec()),
            _ => Colour::Other,
        }
    }

    fn initial(&self) -> Colour {
        match self {
            Space::Gray => Colour::Gray(0.0),
            Space::Rgb => Colour::Rgb([0.0; 3]),
            Space::Cmyk => Colour::Cmyk([0.0, 0.0, 0.0, 1.0]),
            Space::Spot(n) => Colour::Spot(n.clone(), vec![1.0; n.len()]),
            Space::Other => Colour::Other,
        }
    }
}

/// The colour space `o` (a name or an array), in resources `res`.
fn space(t: &Table, o: &Object, res: Option<&Dict>, depth: usize) -> Space {
    if depth > 8 {
        return Space::Other;
    }
    match o {
        Object::Name(n) => match n.as_slice() {
            b"DeviceGray" | b"G" | b"CalGray" => Space::Gray,
            b"DeviceRGB" | b"RGB" | b"CalRGB" => Space::Rgb,
            b"DeviceCMYK" | b"CMYK" => Space::Cmyk,
            _ => match res
                .and_then(|r| r.get(b"ColorSpace"))
                .and_then(|c| t.dict(c))
                .and_then(|c| c.get(n))
            {
                Some(v) => {
                    let v = t.resolve(v).cloned().unwrap_or(Object::Null);
                    space(t, &v, None, depth + 1)
                }
                None => Space::Other,
            },
        },
        Object::Array(a) => match a.first().and_then(Object::as_name) {
            Some(b"ICCBased") => {
                let n = a
                    .get(1)
                    .and_then(|s| t.dict(s))
                    .and_then(|d| d.get(b"N"))
                    .and_then(Object::as_i64);
                match n {
                    Some(1) => Space::Gray,
                    Some(3) => Space::Rgb,
                    Some(4) => Space::Cmyk,
                    _ => Space::Other,
                }
            }
            Some(b"CalGray") => Space::Gray,
            Some(b"CalRGB") => Space::Rgb,
            Some(b"Separation") => match a.get(1).and_then(|n| t.resolve(n)) {
                Some(Object::Name(n)) => Space::Spot(vec![n.clone()]),
                _ => Space::Other,
            },
            Some(b"DeviceN") => match a.get(1).and_then(|n| t.resolve(n)) {
                Some(Object::Array(names)) => Space::Spot(
                    names
                        .iter()
                        .filter_map(|n| n.as_name().map(<[u8]>::to_vec))
                        .collect(),
                ),
                _ => Space::Other,
            },
            _ => Space::Other,
        },
        Object::Ref(..) => match t.resolve(o) {
            Some(v) => {
                let v = v.clone();
                space(t, &v, res, depth + 1)
            }
            None => Space::Other,
        },
        _ => Space::Other,
    }
}

/// A font's widths, to know where text ends.
struct Font {
    /// Two-byte codes (a Type 0 font).
    two_bytes: bool,
    first: u32,
    widths: Vec<f64>,
    /// Type 0: (first code, widths) runs and the default width.
    cid_widths: Vec<(u32, u32, f64)>,
    default: f64,
    /// Glyph space to text space (Type 3: its FontMatrix's a).
    scale: f64,
    /// How much larger the glyphs are drawn than the font size says: a
    /// CFF font's own FontMatrix (some give their glyphs in 2048 units
    /// per em) against the usual 1/1000.
    size_scale: f64,
    /// A Type 3 font, whose FontMatrix is part of its size as set.
    type3: bool,
}

impl Font {
    /// The scale of the size that is checked against the set size: the
    /// smaller of the set and the drawn size, except for Type 3 fonts.
    fn checked_scale(&self) -> f64 {
        if self.type3 {
            self.size_scale
        } else {
            self.size_scale.min(1.0)
        }
    }

    fn read(t: &Table, d: &Dict) -> Font {
        let num = |o: Option<&Object>| o.and_then(|o| t.resolve(o)).and_then(Object::as_f64);
        let subtype = d.get(b"Subtype").and_then(Object::as_name);
        if subtype == Some(b"Type0") {
            let desc = d
                .get(b"DescendantFonts")
                .and_then(|a| t.resolve(a))
                .and_then(|a| match a {
                    Object::Array(a) => a.first(),
                    _ => None,
                })
                .and_then(|f| t.dict(f));
            let mut runs = Vec::new();
            let mut default = 1000.0;
            if let Some(desc) = desc {
                default = num(desc.get(b"DW")).unwrap_or(1000.0);
                if let Some(Object::Array(w)) = desc.get(b"W").and_then(|w| t.resolve(w)) {
                    let mut i = 0;
                    while i < w.len() {
                        let Some(c) = w[i].as_f64() else { break };
                        match w.get(i + 1).and_then(|v| t.resolve(v)) {
                            Some(Object::Array(list)) => {
                                for (k, v) in list.iter().enumerate() {
                                    let c = c as u32 + k as u32;
                                    runs.push((c, c, v.as_f64().unwrap_or(default)));
                                }
                                i += 2;
                            }
                            Some(o) => {
                                let (Some(last), Some(width)) =
                                    (o.as_f64(), w.get(i + 2).and_then(Object::as_f64))
                                else {
                                    break;
                                };
                                runs.push((c as u32, last as u32, width));
                                i += 3;
                            }
                            None => break,
                        }
                    }
                }
            }
            runs.sort_by_key(|r| r.0);
            let size_scale = desc.map_or(1.0, |d| cff_scale(t, d));
            return Font {
                two_bytes: true,
                first: 0,
                widths: Vec::new(),
                cid_widths: runs,
                default,
                scale: 0.001,
                size_scale,
                type3: false,
            };
        }
        let scale = match d.get(b"FontMatrix").and_then(|m| t.resolve(m)) {
            Some(Object::Array(m)) => m.first().and_then(Object::as_f64).unwrap_or(0.001),
            _ => 0.001,
        };
        let widths = match d.get(b"Widths").and_then(|w| t.resolve(w)) {
            Some(Object::Array(w)) => w.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect(),
            _ => Vec::new(),
        };
        Font {
            two_bytes: false,
            first: num(d.get(b"FirstChar")).unwrap_or(0.0) as u32,
            widths,
            cid_widths: Vec::new(),
            default: if subtype == Some(b"Type3") {
                0.0
            } else {
                500.0
            },
            // Type 3 glyphs are as large as their FontMatrix makes them.
            size_scale: if subtype == Some(b"Type3") {
                scale / 0.001
            } else {
                cff_scale(t, d)
            },
            scale,
            type3: subtype == Some(b"Type3"),
        }
    }

    /// The codes of string `s` with their widths in text space units
    /// (before the size), and whether each is a space (code 32).
    fn glyphs(&self, s: &[u8]) -> Vec<(f64, bool)> {
        if self.two_bytes {
            s.chunks(2)
                .map(|c| {
                    let code = (u32::from(c[0]) << 8) | u32::from(*c.get(1).unwrap_or(&0));
                    let i = self.cid_widths.partition_point(|r| r.1 < code);
                    let w = match self.cid_widths.get(i) {
                        Some(&(a, b, w)) if a <= code && code <= b => w,
                        _ => self.default,
                    };
                    (w * self.scale, false)
                })
                .collect()
        } else {
            s.iter()
                .map(|&c| {
                    let w = u32::from(c)
                        .checked_sub(self.first)
                        .and_then(|i| self.widths.get(i as usize))
                        .copied()
                        .unwrap_or(self.default);
                    (w * self.scale, c == 32)
                })
                .collect()
        }
    }
}

/// The scale from the size font object `n` is set at to the size the
/// checks use: the smaller of the set size and the size its glyphs are
/// drawn at (Type 3 fonts: the drawn size).
pub(crate) fn font_size_scale(t: &Table, n: u32) -> f64 {
    let d = t.get(n).and_then(Entry::dict).cloned().unwrap_or_default();
    Font::read(t, &d).checked_scale()
}

/// The scale of a CFF font's glyphs against the usual 1/1000 of the font
/// size, from the FontMatrix of its Top DICT and, for a CID-keyed font,
/// of its first Font DICT; `d` is the font (or its descendant) dictionary.
fn cff_scale(t: &Table, d: &Dict) -> f64 {
    let desc = if d.get(b"Type").and_then(Object::as_name) == Some(b"FontDescriptor") {
        Some(d)
    } else {
        d.get(b"FontDescriptor").and_then(|f| t.dict(f))
    };
    let Some(Object::Ref(n, _)) = desc.and_then(|d| d.get(b"FontFile3")) else {
        return 1.0;
    };
    let Some(Entry::Stream { dict, data }) = t.get(*n) else {
        return 1.0;
    };
    let Ok(cff) = retex_image::pdf::filter::decode(dict, data) else {
        return 1.0;
    };
    let Some((scale, bbox)) = cff_matrix_scale(&cff) else {
        return 1.0;
    };
    // Glyphs whose outlines are in other units than the font matrix says
    // (2048 per em under a matrix of 1/1000) are drawn that much larger:
    // the CFF's FontBBox against the descriptor's tells by how much.
    let desc_box = desc
        .and_then(|d| d.get(b"FontBBox"))
        .and_then(|b| t.resolve(b))
        .and_then(crate::press::rect);
    if let (Some(b), Some(d)) = (bbox, desc_box) {
        let ratio = (b[3] - b[1]) / (d[3] - d[1]);
        if ratio.is_finite() && (1.2..10.0).contains(&ratio) {
            return scale * ratio;
        }
    }
    scale
}

/// The vertical scale of CFF data's font matrix, divided by 1/1000, and
/// its FontBBox.
fn cff_matrix_scale(c: &[u8]) -> Option<(f64, Option<[f64; 4]>)> {
    // An INDEX at `o`: its entries and where it ends.
    fn index(c: &[u8], o: usize) -> Option<(Vec<&[u8]>, usize)> {
        let count = usize::from(u16::from_be_bytes([*c.get(o)?, *c.get(o + 1)?]));
        if count == 0 {
            return Some((Vec::new(), o + 2));
        }
        let size = usize::from(*c.get(o + 2)?);
        let off = |i: usize| -> Option<usize> {
            let at = o + 3 + i * size;
            Some(
                c.get(at..at + size)?
                    .iter()
                    .fold(0usize, |a, &b| (a << 8) | usize::from(b)),
            )
        };
        let base = o + 3 + (count + 1) * size - 1;
        let mut out = Vec::new();
        for i in 0..count {
            out.push(c.get(base + off(i)?..base + off(i + 1)?)?);
        }
        Some((out, base + off(count)?))
    }
    // A DICT's operators and their operands.
    fn dict(d: &[u8]) -> Vec<(u16, Vec<f64>)> {
        let mut out = Vec::new();
        let mut ops = Vec::new();
        let mut i = 0;
        while i < d.len() {
            let b = d[i];
            match b {
                0..=21 => {
                    let op = if b == 12 {
                        i += 1;
                        1200 + u16::from(*d.get(i).unwrap_or(&0))
                    } else {
                        u16::from(b)
                    };
                    i += 1;
                    out.push((op, std::mem::take(&mut ops)));
                }
                28 if i + 2 < d.len() => {
                    ops.push(f64::from(i16::from_be_bytes([d[i + 1], d[i + 2]])));
                    i += 3;
                }
                29 if i + 4 < d.len() => {
                    ops.push(f64::from(i32::from_be_bytes([
                        d[i + 1],
                        d[i + 2],
                        d[i + 3],
                        d[i + 4],
                    ])));
                    i += 5;
                }
                30 => {
                    let mut s = String::new();
                    i += 1;
                    'real: while i < d.len() {
                        let x = d[i];
                        i += 1;
                        for nib in [x >> 4, x & 15] {
                            match nib {
                                0..=9 => s.push((b'0' + nib) as char),
                                10 => s.push('.'),
                                11 => s.push('e'),
                                12 => s.push_str("e-"),
                                14 => s.push('-'),
                                15 => break 'real,
                                _ => {}
                            }
                        }
                    }
                    ops.push(s.parse().unwrap_or(0.0));
                }
                32..=246 => {
                    ops.push(f64::from(b) - 139.0);
                    i += 1;
                }
                247..=250 if i + 1 < d.len() => {
                    ops.push((f64::from(b) - 247.0) * 256.0 + f64::from(d[i + 1]) + 108.0);
                    i += 2;
                }
                251..=254 if i + 1 < d.len() => {
                    ops.push(-(f64::from(b) - 251.0) * 256.0 - f64::from(d[i + 1]) - 108.0);
                    i += 2;
                }
                _ => i += 1,
            }
        }
        out
    }
    let matrix = |d: &[(u16, Vec<f64>)]| {
        d.iter()
            .find(|(op, v)| *op == 1207 && v.len() == 6)
            .map(|(_, v)| [v[0], v[1], v[2], v[3]])
    };
    let (_, after_names) = index(c, usize::from(*c.get(2)?))?;
    let (tops, _) = index(c, after_names)?;
    let top = dict(tops.first()?);
    let mut m = matrix(&top).unwrap_or([0.001, 0.0, 0.0, 0.001]);
    // CID-keyed: the Font DICT's matrix follows the Top DICT's.
    if let Some((_, v)) = top.iter().find(|(op, v)| *op == 1236 && v.len() == 1)
        && let Some((fds, _)) = index(c, v[0] as usize)
        && let Some(fd) = fds.first()
        && let Some(f) = matrix(&dict(fd))
    {
        m = [
            f[0] * m[0] + f[1] * m[2],
            f[0] * m[1] + f[1] * m[3],
            f[2] * m[0] + f[3] * m[2],
            f[2] * m[1] + f[3] * m[3],
        ];
    }
    let scale = (m[2] * m[2] + m[3] * m[3]).sqrt() / 0.001;
    let bbox = top
        .iter()
        .find(|(op, v)| *op == 5 && v.len() == 4)
        .map(|(_, v)| [v[0], v[1], v[2], v[3]]);
    (scale > 0.05 && scale < 50.0).then_some((scale, bbox))
}

/// The bytes of a string operand (literal or hexadecimal).
fn string_bytes(o: &Object) -> Vec<u8> {
    let Object::String(s) = o else {
        return Vec::new();
    };
    if s.first() == Some(&b'<') {
        let hex: Vec<u8> = s.iter().copied().filter(u8::is_ascii_hexdigit).collect();
        return hex
            .chunks(2)
            .map(|c| {
                let v = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
                (v(c[0]) << 4) | c.get(1).map_or(0, |&b| v(b))
            })
            .collect();
    }
    let inner = s.get(1..s.len().saturating_sub(1)).unwrap_or(&[]);
    let mut out = Vec::new();
    let mut i = 0;
    while i < inner.len() {
        let c = inner[i];
        i += 1;
        if c != b'\\' {
            out.push(c);
            continue;
        }
        let Some(&e) = inner.get(i) else { break };
        i += 1;
        match e {
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'0'..=b'7' => {
                let mut v = u32::from(e - b'0');
                for _ in 0..2 {
                    match inner.get(i) {
                        Some(&d @ b'0'..=b'7') => {
                            v = v * 8 + u32::from(d - b'0');
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(v as u8);
            }
            b'\r' => {
                if inner.get(i) == Some(&b'\n') {
                    i += 1;
                }
            }
            b'\n' => {}
            other => out.push(other),
        }
    }
    out
}

/// What an image is, as the checks need it.
#[derive(Clone)]
struct ImageInfo {
    width: u32,
    height: u32,
    bitmap: bool,
    /// Whether it has a soft mask or a mask: what it covers is not known.
    masked: bool,
    /// The worst total ink and the share of pixels above [`MAX_INK`]
    /// (CMYK images).
    ink: Option<(f64, f64)>,
}

/// One object found by the interpreter, before grouping.
struct Hit {
    kind: Kind,
    value: f64,
    area: Rect,
    image: Option<u32>,
    detail: Option<String>,
}

/// A form XObject drawn from the page's content, judged as one object
/// for the safety margin: the box of what it paints with ink, and
/// whether any of it is in a known colour.
#[derive(Default)]
struct Unit {
    extent: Option<Rect>,
    known: bool,
}

impl Unit {
    fn add(&mut self, area: Rect, unknown: bool) {
        let e = self.extent.get_or_insert(area);
        e[0] = e[0].min(area[0]);
        e[1] = e[1].min(area[1]);
        e[2] = e[2].max(area[2]);
        e[3] = e[3].max(area[3]);
        self.known |= !unknown;
    }
}

/// Where the checks of a page stand.
struct Page<'a> {
    t: &'a Table,
    trim: Rect,
    bleed: Rect,
    hits: Vec<Hit>,
    /// The areas painted so far with cyan, magenta, yellow, a spot ink or
    /// a colour not known (images, shadings).
    coloured: Vec<Rect>,
    fonts: BTreeMap<u32, Font>,
    images: &'a mut BTreeMap<u32, Option<ImageInfo>>,
    bitmap_fonts: &'a mut BTreeMap<u32, String>,
    /// The form XObject being drawn from the page's content, if any.
    unit: Option<Unit>,
}

/// Checks the PDF `pdf`. Returns the findings, by page and kind.
pub fn check(pdf: &[u8]) -> Result<Vec<Finding>, Error> {
    let file = PdfFile::parse(pdf).map_err(|e| Error::Read(e.to_string()))?;
    let t = Table::read(&file)?;
    let pages: Vec<(u32, (Rect, Rect, Rect))> = t
        .pages()
        .into_iter()
        .enumerate()
        .filter_map(|(i, (_, page))| Some((i as u32 + 1, boxes(&t, &page)?)))
        .collect();
    // The bleed on the rendered pages, beside the checks of the objects.
    let mut out = std::thread::scope(|s| {
        let edges =
            std::thread::Builder::new().spawn_scoped(s, || crate::edges::pages(pdf, &pages));
        let mut out = check_table(&t);
        match edges {
            Ok(edges) => out.extend(edges.join().unwrap_or_default()),
            // No thread starts (WebAssembly has none): after the objects.
            Err(_) => out.extend(crate::edges::pages(pdf, &pages)),
        }
        out
    });
    out.sort_by_key(|f| (f.page, f.kind));
    Ok(out)
}

/// The CropBox, TrimBox and BleedBox of `page`, within its MediaBox (the
/// TrimBox the CropBox and the BleedBox the TrimBox when they are not
/// given).
fn boxes(t: &Table, page: &Dict) -> Option<(Rect, Rect, Rect)> {
    let get = |k: &[u8]| {
        page.get(k)
            .and_then(|b| t.resolve(b))
            .and_then(crate::press::rect)
    };
    let media = get(b"MediaBox")?;
    let crop = get(b"CropBox")
        .and_then(|c| intersect(&c, &media))
        .unwrap_or(media);
    let trim = get(b"TrimBox")
        .or_else(|| get(b"ArtBox"))
        .and_then(|r| intersect(&r, &crop))
        .unwrap_or(crop);
    let bleed = get(b"BleedBox")
        .and_then(|r| intersect(&r, &crop))
        .unwrap_or(trim);
    Some((crop, trim, bleed))
}

/// Checks the pages of `t`, by their objects: all but the bleed, which
/// [`check`] looks at on the rendered pages.
pub fn check_table(t: &Table) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut images = BTreeMap::new();
    let mut bitmap_fonts = BTreeMap::new();
    for (i, (_, page)) in t.pages().into_iter().enumerate() {
        let Some((crop, trim, bleed)) = boxes(t, &page) else {
            continue;
        };
        let mut p = Page {
            t,
            trim,
            bleed,
            hits: Vec::new(),
            coloured: Vec::new(),
            fonts: BTreeMap::new(),
            images: &mut images,
            bitmap_fonts: &mut bitmap_fonts,
            unit: None,
        };
        let res = page.get(b"Resources").and_then(|r| t.dict(r)).cloned();
        let mut data = Vec::new();
        for n in content_refs(t, &page) {
            if let Some(Entry::Stream { dict, data: d }) = t.get(n)
                && let Ok(d) = retex_image::pdf::filter::decode(dict, d)
            {
                data.extend_from_slice(&d);
                data.push(b'\n');
            }
        }
        let gs = Gs {
            ctm: IDENTITY,
            clip: Some(crop),
            fill: Colour::Gray(0.0),
            stroke: Colour::Gray(0.0),
            fill_space: Space::Gray,
            stroke_space: Space::Gray,
            line_width: 1.0,
            overprint_fill: false,
            overprint_stroke: false,
            overprint_mode1: false,
            font: None,
            size: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            render: 0,
        };
        p.run(&data, res.as_ref(), gs, 0);
        out.extend(group(i as u32 + 1, &p.hits));
    }
    out
}

/// The content streams of `page`.
fn content_refs(t: &Table, page: &Dict) -> Vec<u32> {
    match page.get(b"Contents") {
        Some(Object::Ref(n, _)) => match t.get(*n) {
            Some(Entry::Plain(Object::Array(a))) => a
                .iter()
                .filter_map(|o| match o {
                    Object::Ref(n, _) => Some(*n),
                    _ => None,
                })
                .collect(),
            _ => vec![*n],
        },
        Some(Object::Array(a)) => a
            .iter()
            .filter_map(|o| match o {
                Object::Ref(n, _) => Some(*n),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The hits of a page grouped by kind: one finding per kind, with the
/// worst object's value and place.
fn group(page: u32, hits: &[Hit]) -> Vec<Finding> {
    let mut by: BTreeMap<Kind, Finding> = BTreeMap::new();
    for h in hits {
        // Lower is worse, except for ink and too high a resolution.
        let worse = |new: f64, old: f64| match h.kind {
            Kind::InkCoverage | Kind::HighResolution => new > old,
            _ => new < old,
        };
        let centre = ((h.area[0] + h.area[2]) / 2.0, (h.area[1] + h.area[3]) / 2.0);
        match by.get_mut(&h.kind) {
            Some(f) => {
                f.count += 1;
                if worse(h.value, f.value) {
                    f.value = h.value;
                    f.at = centre;
                    f.area = h.area;
                    f.image = h.image;
                    f.detail = h.detail.clone();
                }
            }
            None => {
                by.insert(
                    h.kind,
                    Finding {
                        kind: h.kind,
                        page,
                        count: 1,
                        value: h.value,
                        at: centre,
                        area: h.area,
                        image: h.image,
                        detail: h.detail.clone(),
                    },
                );
            }
        }
    }
    by.into_values().collect()
}

impl Page<'_> {
    /// Interprets content `data` with resources `res`.
    fn run(&mut self, data: &[u8], res: Option<&Dict>, mut gs: Gs, depth: usize) {
        if depth > 12 {
            return;
        }
        let tokens = content::parse(data);
        let mut stack: Vec<Gs> = Vec::new();
        let mut path: Option<Rect> = None;
        // Whether the path is only rectangles, and the smallest side of
        // its rectangles.
        let mut rects_only = true;
        let mut thinnest = f64::MAX;
        let mut pending_clip = false;
        let mut tm = IDENTITY;
        let mut tlm = IDENTITY;
        let mut operand_start = 0;
        for (i, tok) in tokens.iter().enumerate() {
            let op = match tok {
                Token::Operand(_) => continue,
                Token::InlineImage { dict, .. } => {
                    self.inline_image(dict, &gs);
                    operand_start = i + 1;
                    continue;
                }
                Token::Op(op) => op.as_slice(),
            };
            let operands = &tokens[operand_start..i];
            operand_start = i + 1;
            let nums = content::numbers(operands).unwrap_or_default();
            let mut add = |x: f64, y: f64, ctm: &Matrix| {
                let (x, y) = apply(ctm, x, y);
                let r = path.get_or_insert([x, y, x, y]);
                r[0] = r[0].min(x);
                r[1] = r[1].min(y);
                r[2] = r[2].max(x);
                r[3] = r[3].max(y);
            };
            match op {
                b"q" => stack.push(gs.clone()),
                b"Q" => {
                    if let Some(s) = stack.pop() {
                        gs = s;
                    }
                }
                b"cm" if nums.len() == 6 => {
                    let m = [nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]];
                    gs.ctm = concat(&m, &gs.ctm);
                }
                b"w" if nums.len() == 1 => gs.line_width = nums[0],
                b"gs" => {
                    if let Some(Token::Operand(Object::Name(n))) = operands.last()
                        && let Some(d) = res
                            .and_then(|r| r.get(b"ExtGState"))
                            .and_then(|g| self.t.dict(g))
                            .and_then(|g| g.get(n))
                            .and_then(|g| self.t.dict(g))
                    {
                        let b = |k: &[u8]| match d.get(k) {
                            Some(Object::Bool(b)) => Some(*b),
                            _ => None,
                        };
                        if let Some(v) = b(b"OP") {
                            gs.overprint_stroke = v;
                            gs.overprint_fill = v;
                        }
                        if let Some(v) = b(b"op") {
                            gs.overprint_fill = v;
                        }
                        if let Some(m) = d.get(b"OPM").and_then(Object::as_i64) {
                            gs.overprint_mode1 = m == 1;
                        }
                        if let Some(w) = d.get(b"LW").and_then(Object::as_f64) {
                            gs.line_width = w;
                        }
                    }
                }
                b"m" | b"l" if nums.len() == 2 => {
                    if op == b"l" {
                        rects_only = false;
                    }
                    add(nums[0], nums[1], &gs.ctm);
                }
                b"c" if nums.len() == 6 => {
                    rects_only = false;
                    for p in nums.chunks(2) {
                        add(p[0], p[1], &gs.ctm);
                    }
                }
                b"v" | b"y" if nums.len() == 4 => {
                    rects_only = false;
                    for p in nums.chunks(2) {
                        add(p[0], p[1], &gs.ctm);
                    }
                }
                b"re" if nums.len() == 4 => {
                    let r = transform(
                        &gs.ctm,
                        &[nums[0], nums[1], nums[0] + nums[2], nums[1] + nums[3]],
                    );
                    thinnest = thinnest.min((r[2] - r[0]).min(r[3] - r[1]));
                    add(r[0], r[1], &IDENTITY);
                    add(r[2], r[3], &IDENTITY);
                }
                b"h" => {}
                b"W" | b"W*" => pending_clip = true,
                b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" | b"n" => {
                    if let Some(r) = path {
                        let fills = !matches!(op, b"S" | b"s" | b"n");
                        let strokes = matches!(op, b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*");
                        if fills {
                            self.fill(&gs, r, rects_only.then_some(thinnest));
                        }
                        if strokes {
                            self.stroke(&gs, r);
                        }
                        if pending_clip {
                            gs.clip = gs.clip.and_then(|c| intersect(&c, &r));
                        }
                    }
                    path = None;
                    rects_only = true;
                    thinnest = f64::MAX;
                    pending_clip = false;
                }
                // Colour.
                b"g" if nums.len() == 1 => {
                    gs.fill_space = Space::Gray;
                    gs.fill = Colour::Gray(nums[0]);
                }
                b"G" if nums.len() == 1 => {
                    gs.stroke_space = Space::Gray;
                    gs.stroke = Colour::Gray(nums[0]);
                }
                b"rg" if nums.len() == 3 => {
                    gs.fill_space = Space::Rgb;
                    gs.fill = Colour::Rgb([nums[0], nums[1], nums[2]]);
                }
                b"RG" if nums.len() == 3 => {
                    gs.stroke_space = Space::Rgb;
                    gs.stroke = Colour::Rgb([nums[0], nums[1], nums[2]]);
                }
                b"k" if nums.len() == 4 => {
                    gs.fill_space = Space::Cmyk;
                    gs.fill = Colour::Cmyk([nums[0], nums[1], nums[2], nums[3]]);
                }
                b"K" if nums.len() == 4 => {
                    gs.stroke_space = Space::Cmyk;
                    gs.stroke = Colour::Cmyk([nums[0], nums[1], nums[2], nums[3]]);
                }
                b"cs" | b"CS" => {
                    if let Some(Token::Operand(o)) = operands.last() {
                        let s = space(self.t, o, res, 0);
                        if op == b"cs" {
                            gs.fill = s.initial();
                            gs.fill_space = s;
                        } else {
                            gs.stroke = s.initial();
                            gs.stroke_space = s;
                        }
                    }
                }
                b"sc" | b"scn" | b"SC" | b"SCN" => {
                    let v: Vec<f64> = operands
                        .iter()
                        .filter_map(|t| match t {
                            Token::Operand(o) => o.as_f64(),
                            _ => None,
                        })
                        .collect();
                    let pattern = operands
                        .iter()
                        .any(|t| matches!(t, Token::Operand(Object::Name(_))));
                    let fill = op == b"sc" || op == b"scn";
                    let c = if pattern {
                        Colour::Other
                    } else if fill {
                        gs.fill_space.colour(&v)
                    } else {
                        gs.stroke_space.colour(&v)
                    };
                    if fill {
                        gs.fill = c;
                    } else {
                        gs.stroke = c;
                    }
                }
                // XObjects and shadings.
                b"Do" => {
                    if let Some(Token::Operand(Object::Name(n))) = operands.last()
                        && let Some(Object::Ref(x, _)) = res
                            .and_then(|r| r.get(b"XObject"))
                            .and_then(|x| self.t.dict(x))
                            .and_then(|x| x.get(n))
                    {
                        self.xobject(*x, &gs, res, depth);
                    }
                }
                b"sh" => {
                    // The shading paints the clipping region: its colour
                    // is not looked at, its place is.
                    if let Some(c) = gs.clip {
                        self.colour_at(c);
                        self.place(c, true);
                    }
                }
                // Text.
                b"BT" => {
                    tm = IDENTITY;
                    tlm = IDENTITY;
                }
                b"Tf" => {
                    if let [Token::Operand(Object::Name(f)), Token::Operand(s)] = operands {
                        gs.size = s.as_f64().unwrap_or(0.0);
                        gs.font = res
                            .and_then(|r| r.get(b"Font"))
                            .and_then(|x| self.t.dict(x))
                            .and_then(|x| x.get(f))
                            .and_then(|f| match f {
                                Object::Ref(n, _) => Some(*n),
                                _ => None,
                            });
                    }
                }
                b"Tc" if nums.len() == 1 => gs.char_spacing = nums[0],
                b"Tw" if nums.len() == 1 => gs.word_spacing = nums[0],
                b"Tz" if nums.len() == 1 => gs.scale = nums[0] / 100.0,
                b"TL" if nums.len() == 1 => gs.leading = nums[0],
                b"Ts" if nums.len() == 1 => gs.rise = nums[0],
                b"Tr" if nums.len() == 1 => gs.render = nums[0] as i64,
                b"Td" | b"TD" if nums.len() == 2 => {
                    if op == b"TD" {
                        gs.leading = -nums[1];
                    }
                    tlm = concat(&[1.0, 0.0, 0.0, 1.0, nums[0], nums[1]], &tlm);
                    tm = tlm;
                }
                b"Tm" if nums.len() == 6 => {
                    tlm = [nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]];
                    tm = tlm;
                }
                b"T*" => {
                    tlm = concat(&[1.0, 0.0, 0.0, 1.0, 0.0, -gs.leading], &tlm);
                    tm = tlm;
                }
                b"Tj" | b"'" | b"\"" | b"TJ" => {
                    if op == b"'" || op == b"\"" {
                        if op == b"\"" && nums.len() >= 2 {
                            gs.word_spacing = nums[0];
                            gs.char_spacing = nums[1];
                        }
                        tlm = concat(&[1.0, 0.0, 0.0, 1.0, 0.0, -gs.leading], &tlm);
                        tm = tlm;
                    }
                    let parts: Vec<&Object> = match operands.last() {
                        Some(Token::Operand(Object::Array(a))) => a.iter().collect(),
                        Some(Token::Operand(o)) => vec![o],
                        _ => Vec::new(),
                    };
                    self.text(&gs, &mut tm, &parts);
                }
                _ => {}
            }
        }
    }

    /// The font object `n`.
    fn font(&mut self, n: u32) -> &Font {
        let t = self.t;
        self.fonts.entry(n).or_insert_with(|| {
            let d = t.get(n).and_then(Entry::dict).cloned().unwrap_or_default();
            Font::read(t, &d)
        })
    }

    /// Shows the strings and kerns of `parts`, moving `tm`.
    fn text(&mut self, gs: &Gs, tm: &mut Matrix, parts: &[&Object]) {
        let Some(f) = gs.font else { return };
        if gs.render == 3 || gs.render == 7 {
            // Invisible text (an OCR layer) and clipping: nothing printed.
            for p in parts {
                self.advance(gs, f, tm, p);
            }
            return;
        }
        self.bitmap_font(f);
        let start = *tm;
        for p in parts {
            self.advance(gs, f, tm, p);
        }
        // The text's box in text space, from the start to where it ends,
        // from the descender to the ascender.
        let h = gs.size;
        let end = apply(&invert(&start), tm[4], tm[5]).0;
        let em = h * self.font(f).size_scale.max(1.0);
        let text_box = [0.0, -0.25 * em + gs.rise, end, 0.8 * em + gs.rise];
        let trm = concat(&start, &gs.ctm);
        let area = transform(&trm, &text_box);
        let Some(area) = gs.clip.map_or(Some(area), |c| intersect(&area, &c)) else {
            return;
        };
        // The size as set: the text matrix and the transformation scale
        // the font size. The glyphs of a CFF font in 2048 units per em
        // under a matrix of 1/1000 (as LuaTeX embeds them) are drawn
        // 2.048 times larger; printers' preflight reads the size as set,
        // and the smaller of the two is checked, the other given as the
        // finding's detail.
        let (size_scale, checked) = {
            let font = self.font(f);
            (font.size_scale, font.checked_scale())
        };
        let set_size = h * (trm[2] * trm[2] + trm[3] * trm[3]).sqrt();
        let drawn = set_size * size_scale;
        let size = set_size * checked;
        let detail = (drawn > size * 1.05).then(|| format!("{drawn:.1}"));
        let colour = if gs.render == 1 { &gs.stroke } else { &gs.fill };
        let overprint = if gs.render == 1 {
            gs.overprint_stroke
        } else {
            gs.overprint_fill
        };
        let Some(inks) = colour.inks() else {
            self.colour_at(area);
            self.place(area, true);
            return;
        };
        if !self.inside_bleed(&area) {
            return;
        }
        if size < BLACK_TEXT - NOISE
            && colour.black_only()
            && !(overprint && gs.overprint_mode1)
            && self.over_colour(&area)
        {
            self.hit_text(Kind::BlackTextKnockout, size, area, &detail);
        }
        if inks.coloured() {
            self.colour_at(area);
        }
        if inks.white() {
            if overprint {
                self.hit(Kind::WhiteOverprint, size, area, None);
            } else if size < WHITE_TEXT - NOISE {
                self.hit_text(Kind::SmallWhiteText, size, area, &detail);
            }
            return;
        }
        if inks.registration {
            self.hit(Kind::Registration, size, area, None);
        } else {
            if size < RICH_BLACK_TEXT - NOISE && inks.rich_black() {
                self.hit_text(Kind::RichBlackText, size, area, &detail);
            } else if size < SMALL_TEXT_INKS - NOISE && inks.count() > 1 {
                self.hit_text(Kind::SmallTextInks, size, area, &detail);
            }
            if inks.total() > MAX_INK + 1e-6 {
                self.hit(Kind::InkCoverage, inks.total(), area, None);
            }
        }
        self.place(area, false);
    }

    /// Moves `tm` past string or kern `p` in font `f`.
    fn advance(&mut self, gs: &Gs, f: u32, tm: &mut Matrix, p: &Object) {
        let (size, tc, tw, th) = (gs.size, gs.char_spacing, gs.word_spacing, gs.scale);
        let tx = match p {
            Object::String(_) => {
                let bytes = string_bytes(p);
                let font = self.font(f);
                font.glyphs(&bytes)
                    .into_iter()
                    .map(|(w, space)| (w * size + tc + if space { tw } else { 0.0 }) * th)
                    .sum()
            }
            o => -o.as_f64().unwrap_or(0.0) / 1000.0 * size * th,
        };
        *tm = concat(&[1.0, 0.0, 0.0, 1.0, tx, 0.0], tm);
    }

    /// Notes font `n` if it is a Type 3 font drawn from bitmaps.
    fn bitmap_font(&mut self, n: u32) {
        if self.bitmap_fonts.contains_key(&n) {
            return;
        }
        let t = self.t;
        let Some(d) = t.get(n).and_then(Entry::dict) else {
            return;
        };
        if d.get(b"Subtype").and_then(Object::as_name) != Some(b"Type3") {
            return;
        }
        let bitmap = d
            .get(b"CharProcs")
            .and_then(|c| t.dict(c))
            .is_some_and(|c| {
                c.0.iter().take(4).any(|(_, v)| match v {
                    Object::Ref(m, _) => match t.get(*m) {
                        Some(Entry::Stream { dict, data }) => {
                            retex_image::pdf::filter::decode(dict, data)
                                .is_ok_and(|s| s.windows(3).any(|w| w == b"BI " || w == b"BI\n"))
                        }
                        _ => false,
                    },
                    _ => false,
                })
            });
        let name = d
            .get(b"BaseFont")
            .and_then(Object::as_name)
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .unwrap_or_default();
        self.bitmap_fonts.insert(n, name.clone());
        if bitmap {
            let area = self.trim;
            self.hits.push(Hit {
                kind: Kind::BitmapFont,
                value: 0.0,
                area,
                image: None,
                detail: Some(name),
            });
        }
    }

    /// A fill of path box `r`; `line`: the width of a path of
    /// rectangles (a rule), its thinnest side.
    fn fill(&mut self, gs: &Gs, r: Rect, line: Option<f64>) {
        let Some(area) = gs.clip.map_or(Some(r), |c| intersect(&r, &c)) else {
            return;
        };
        let Some(inks) = gs.fill.inks() else {
            self.colour_at(area);
            self.place(area, true);
            return;
        };
        let overprint = gs.overprint_fill && gs.overprint_mode1;
        self.paint(&inks, &gs.fill, gs.overprint_fill, overprint, area, line);
    }

    /// A stroke of the path whose box is `r`.
    fn stroke(&mut self, gs: &Gs, r: Rect) {
        let m = &gs.ctm;
        let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        let width = gs.line_width * scale;
        let r = [
            r[0] - width / 2.0,
            r[1] - width / 2.0,
            r[2] + width / 2.0,
            r[3] + width / 2.0,
        ];
        let Some(area) = gs.clip.map_or(Some(r), |c| intersect(&r, &c)) else {
            return;
        };
        let Some(inks) = gs.stroke.inks() else {
            self.colour_at(area);
            self.place(area, true);
            return;
        };
        let overprint = gs.overprint_stroke && gs.overprint_mode1;
        self.paint(
            &inks,
            &gs.stroke,
            gs.overprint_stroke,
            overprint,
            area,
            Some(width),
        );
    }

    /// The checks of a fill or stroke in `inks` (colour `colour`), set
    /// to overprint (`overprint`; in mode 1: `black_overprints`); `line`:
    /// the width of a line.
    fn paint(
        &mut self,
        inks: &Inks,
        colour: &Colour,
        overprint: bool,
        black_overprints: bool,
        area: Rect,
        line: Option<f64>,
    ) {
        if !self.inside_bleed(&area) {
            return;
        }
        if let Some(w) = line
            && w < BLACK_LINE - NOISE
            && colour.black_only()
            && !black_overprints
            && self.over_colour(&area)
        {
            self.hit(Kind::BlackLineKnockout, w.max(0.0), area, None);
        }
        if inks.coloured() {
            self.colour_at(area);
        }
        if inks.white() {
            if overprint {
                self.hit(Kind::WhiteOverprint, 0.0, area, None);
            }
            return;
        }
        if inks.registration {
            self.hit(Kind::Registration, 0.0, area, None);
        } else if inks.total() > MAX_INK + 1e-6 {
            self.hit(Kind::InkCoverage, inks.total(), area, None);
        }
        if let Some(w) = line
            && w < HAIRLINE
        {
            self.hit(Kind::Hairline, w.max(0.0), area, None);
        }
        self.place(area, false);
    }

    /// Notes that `area` has colour (other inks than black) under what
    /// is drawn next.
    fn colour_at(&mut self, area: Rect) {
        if self
            .coloured
            .iter()
            .any(|c| c[0] <= area[0] && c[1] <= area[1] && c[2] >= area[2] && c[3] >= area[3])
        {
            return;
        }
        self.coloured.push(area);
        if self.coloured.len() > MAX_AREAS {
            let all = self.coloured.iter().fold(area, |a, c| {
                [
                    a[0].min(c[0]),
                    a[1].min(c[1]),
                    a[2].max(c[2]),
                    a[3].max(c[3]),
                ]
            });
            self.coloured = vec![all];
        }
    }

    /// Whether `area` overlaps colour drawn before.
    fn over_colour(&self, area: &Rect) -> bool {
        self.coloured.iter().any(|c| {
            c[0] < area[2] - 0.01
                && area[0] < c[2] - 0.01
                && c[1] < area[3] - 0.01
                && area[1] < c[3] - 0.01
        })
    }

    /// Whether `area` prints: it is inside the BleedBox (crop marks and
    /// slugs lie outside it).
    fn inside_bleed(&self, area: &Rect) -> bool {
        let b = &self.bleed;
        area[0] < b[2] - 0.01
            && area[2] > b[0] + 0.01
            && area[1] < b[3] - 0.01
            && area[3] > b[1] + 0.01
    }

    /// The check of where something with ink is drawn: too close to the
    /// trim. `unknown`: its colour is not known (a shading, a pattern),
    /// so it may be white. Inside a form XObject drawn from the page,
    /// the area is added to the form's extent instead, and the form is
    /// judged as one object (see [`Page::xobject`]). Whether art at the
    /// edge reaches into the bleed is checked on the rendered page
    /// ([`crate::edges`]).
    fn place(&mut self, area: Rect, unknown: bool) {
        if !self.inside_bleed(&area) {
            return;
        }
        if let Some(u) = &mut self.unit {
            u.add(area, unknown);
            return;
        }
        self.margin(area, unknown);
    }

    /// The safety margin of an object whose ink covers `area`: art that
    /// reaches the trim (within half a point) runs off the page and is
    /// not checked for it, nor is what may be white (`unknown`).
    fn margin(&mut self, area: Rect, unknown: bool) {
        let t = self.trim;
        let tol = 0.5;
        // How far beyond each edge of the trim it goes (negative: inside).
        let beyond = [
            t[0] - area[0],
            t[1] - area[1],
            area[2] - t[2],
            area[3] - t[3],
        ];
        if unknown || beyond.iter().any(|&b| b > -tol) {
            return;
        }
        let distance = (-beyond[0]).min(-beyond[1]).min(-beyond[2]).min(-beyond[3]);
        if distance < SAFETY {
            self.hit(Kind::NearTrim, distance, area, None);
        }
    }

    /// A finding of text of `size`, drawn at size `drawn` if it differs.
    fn hit_text(&mut self, kind: Kind, size: f64, area: Rect, drawn: &Option<String>) {
        self.hits.push(Hit {
            kind,
            value: size,
            area,
            image: None,
            detail: drawn.clone(),
        });
    }

    fn hit(&mut self, kind: Kind, value: f64, area: Rect, image: Option<u32>) {
        self.hits.push(Hit {
            kind,
            value,
            area,
            image,
            detail: None,
        });
    }

    /// XObject `n`, drawn with `gs`.
    fn xobject(&mut self, n: u32, gs: &Gs, res: Option<&Dict>, depth: usize) {
        let t = self.t;
        let Some(Entry::Stream { dict, data }) = t.get(n) else {
            return;
        };
        match dict.get(b"Subtype").and_then(Object::as_name) {
            Some(b"Image") => {
                let info = self.image_info(n);
                self.image(gs, info, Some(n));
            }
            Some(b"Form") => {
                let mut g = gs.clone();
                if let Some(Object::Array(m)) = dict.get(b"Matrix").and_then(|m| t.resolve(m))
                    && let Some(m) = m.iter().map(Object::as_f64).collect::<Option<Vec<_>>>()
                    && m.len() == 6
                {
                    g.ctm = concat(&[m[0], m[1], m[2], m[3], m[4], m[5]], &g.ctm);
                }
                if let Some(b) = dict
                    .get(b"BBox")
                    .and_then(|b| t.resolve(b))
                    .and_then(crate::press::rect)
                {
                    let b = transform(&g.ctm, &b);
                    g.clip = g.clip.and_then(|c| intersect(&c, &b));
                    if g.clip.is_none() {
                        return;
                    }
                }
                let own = dict.get(b"Resources").and_then(|r| t.dict(r)).cloned();
                let Ok(content) = retex_image::pdf::filter::decode(dict, data) else {
                    return;
                };
                // An included graphic (a PDF or SVG file, a TikZ
                // picture saved as a form) is placed as a form XObject:
                // the outermost form is one object for the safety margin,
                // with the forms and images it draws.
                if self.unit.is_some() {
                    self.run(&content, own.as_ref().or(res), g, depth + 1);
                } else {
                    self.unit = Some(Unit::default());
                    self.run(&content, own.as_ref().or(res), g, depth + 1);
                    if let Some(Unit {
                        extent: Some(e),
                        known,
                    }) = self.unit.take()
                    {
                        self.margin(e, !known);
                    }
                }
            }
            _ => {}
        }
    }

    /// Image XObject `n`: its size, its depth, and for CMYK its ink.
    fn image_info(&mut self, n: u32) -> Option<ImageInfo> {
        let t = self.t;
        self.images
            .entry(n)
            .or_insert_with(|| {
                let Some(Entry::Stream { dict, data }) = t.get(n) else {
                    return None;
                };
                let num = |k: &[u8]| {
                    dict.get(k)
                        .and_then(|o| t.resolve(o))
                        .and_then(Object::as_i64)
                };
                let width = num(b"Width")? as u32;
                let height = num(b"Height")? as u32;
                let mask = matches!(dict.get(b"ImageMask"), Some(Object::Bool(true)));
                let bitmap = mask || num(b"BitsPerComponent") == Some(1);
                let cmyk = dict
                    .get(b"ColorSpace")
                    .map(|c| {
                        let c = t.resolve(c).cloned().unwrap_or(Object::Null);
                        matches!(space(t, &c, None, 0), Space::Cmyk)
                    })
                    .unwrap_or(false);
                let ink = if cmyk && num(b"BitsPerComponent") == Some(8) {
                    image_ink(dict, data, width, height)
                } else {
                    None
                };
                let masked = dict.get(b"SMask").is_some() || dict.get(b"Mask").is_some();
                Some(ImageInfo {
                    width,
                    height,
                    bitmap,
                    masked,
                    ink,
                })
            })
            .clone()
    }

    /// An inline image, `BI` dictionary `dict`.
    fn inline_image(&mut self, dict: &[u8], gs: &Gs) {
        let toks = content::parse(dict);
        let mut d = Dict::default();
        let mut it = toks.iter();
        while let (Some(Token::Operand(Object::Name(k))), Some(Token::Operand(v))) =
            (it.next(), it.next())
        {
            d.0.push((k.clone(), v.clone()));
        }
        let num = |a: &[u8], b: &[u8]| d.get(a).or_else(|| d.get(b)).and_then(Object::as_i64);
        let (Some(w), Some(h)) = (num(b"W", b"Width"), num(b"H", b"Height")) else {
            return;
        };
        let mask = matches!(
            d.get(b"IM").or_else(|| d.get(b"ImageMask")),
            Some(Object::Bool(true))
        );
        let info = ImageInfo {
            width: w as u32,
            height: h as u32,
            bitmap: mask || num(b"BPC", b"BitsPerComponent") == Some(1),
            masked: false,
            ink: None,
        };
        self.image(gs, Some(info), None);
    }

    /// The checks of an image placed with `gs`.
    fn image(&mut self, gs: &Gs, info: Option<ImageInfo>, n: Option<u32>) {
        let area = transform(&gs.ctm, &[0.0, 0.0, 1.0, 1.0]);
        let Some(area) = gs.clip.map_or(Some(area), |c| intersect(&area, &c)) else {
            return;
        };
        if !self.inside_bleed(&area) {
            return;
        }
        // An image's pixels are taken as colour; a one-bit image is drawn
        // in the fill colour.
        let mask = info.as_ref().is_some_and(|i| i.bitmap);
        if !mask || gs.fill.inks().is_none_or(|i| i.coloured()) {
            self.colour_at(area);
        }
        let Some(info) = info else {
            self.place(area, true);
            return;
        };
        let m = &gs.ctm;
        let w = (m[0] * m[0] + m[1] * m[1]).sqrt();
        let h = (m[2] * m[2] + m[3] * m[3]).sqrt();
        if w > 0.5 && h > 0.5 && info.width >= TINY_IMAGE && info.height >= TINY_IMAGE {
            let ppi = (f64::from(info.width) / w).min(f64::from(info.height) / h) * 72.0;
            let push = |p: &mut Self, kind| {
                p.hits.push(Hit {
                    kind,
                    value: ppi,
                    area,
                    image: n,
                    detail: None,
                });
            };
            if info.bitmap && ppi < MIN_BITMAP_PPI {
                push(self, Kind::LowResolutionBitmap);
            } else if !info.bitmap && ppi < MIN_PPI {
                push(self, Kind::LowResolution);
            } else if !info.bitmap && ppi < LOW_PPI {
                push(self, Kind::ModerateResolution);
            } else if !info.bitmap && ppi > MAX_PPI {
                push(self, Kind::HighResolution);
            }
        }
        if let Some((worst, share)) = info.ink
            && share > 0.01
        {
            self.hits.push(Hit {
                kind: Kind::InkCoverage,
                value: worst,
                area,
                image: n,
                detail: None,
            });
        }
        // A mask, or a one-bit image's white, may leave the edges bare.
        self.place(area, info.bitmap || info.masked);
    }
}

/// The inverse of `m`.
fn invert(m: &Matrix) -> Matrix {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return IDENTITY;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(m[4] * a + m[5] * c), -(m[4] * b + m[5] * d)]
}

/// The worst total ink of an 8-bit CMYK image (1.0 = 100%) and the share
/// of its pixels above [`MAX_INK`]; `None` if it cannot be decoded.
fn image_ink(dict: &Dict, data: &[u8], w: u32, h: u32) -> Option<(f64, f64)> {
    let filters: Vec<&[u8]> = match dict.get(b"Filter") {
        None => Vec::new(),
        Some(Object::Name(n)) => vec![n],
        Some(Object::Array(a)) => a.iter().filter_map(Object::as_name).collect(),
        _ => return None,
    };
    let pixels = if filters.last() == Some(&&b"DCTDecode"[..]) {
        let mut d = dict.clone();
        // The filters before the JPEG one.
        let rest: Vec<Object> = filters[..filters.len() - 1]
            .iter()
            .map(|f| Object::Name(f.to_vec()))
            .collect();
        crate::table::set(&mut d, b"Filter", Object::Array(rest));
        let jpeg = retex_image::pdf::filter::decode(&d, data).ok()?;
        crate::cmyk::decode_jpeg_cmyk(&jpeg)?
    } else {
        retex_image::pdf::filter::decode(dict, data).ok()?
    };
    let n = (w as usize) * (h as usize);
    if pixels.len() < n * 4 || n == 0 {
        return None;
    }
    // A Decode array [1 0 1 0 1 0 1 0] inverts the values.
    let inverted = matches!(dict.get(b"Decode"), Some(Object::Array(a))
        if a.first().and_then(Object::as_f64) == Some(1.0));
    let mut worst = 0.0f64;
    let mut over = 0usize;
    for p in pixels[..n * 4].chunks(4) {
        let sum: u32 = p
            .iter()
            .map(|&v| u32::from(if inverted { 255 - v } else { v }))
            .sum();
        let ink = f64::from(sum) / 255.0;
        worst = worst.max(ink);
        if ink > MAX_INK {
            over += 1;
        }
    }
    Some((worst, over as f64 / n as f64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::{name, set};

    /// A one-page file of `w` by `h` points drawing `content`, with the
    /// page entries `boxes` and resources `res`; `extra`: more objects
    /// (from number 5).
    fn page(
        w: f64,
        h: f64,
        content: &str,
        boxes: &[(&[u8], Rect)],
        res: Dict,
        extra: Vec<Entry>,
    ) -> Table {
        let rect = |r: Rect| Object::Array(r.iter().map(|&v| Object::Real(v)).collect());
        let mut catalog = Dict::default();
        set(&mut catalog, b"Type", name(b"Catalog"));
        set(&mut catalog, b"Pages", Object::Ref(2, 0));
        let mut pages = Dict::default();
        set(&mut pages, b"Type", name(b"Pages"));
        set(&mut pages, b"Kids", Object::Array(vec![Object::Ref(3, 0)]));
        set(&mut pages, b"Count", Object::Int(1));
        let mut p = Dict::default();
        set(&mut p, b"Type", name(b"Page"));
        set(&mut p, b"Parent", Object::Ref(2, 0));
        set(&mut p, b"MediaBox", rect([0.0, 0.0, w, h]));
        for (k, r) in boxes {
            set(&mut p, k, rect(*r));
        }
        set(&mut p, b"Contents", Object::Ref(4, 0));
        set(&mut p, b"Resources", Object::Dict(res));
        let mut objects = vec![
            None,
            Some(Entry::Plain(Object::Dict(catalog))),
            Some(Entry::Plain(Object::Dict(pages))),
            Some(Entry::Plain(Object::Dict(p))),
            Some(Entry::Stream {
                dict: Dict::default(),
                data: content.as_bytes().to_vec(),
            }),
        ];
        objects.extend(extra.into_iter().map(Some));
        Table {
            objects,
            root: 1,
            info: None,
            id: None,
        }
    }

    fn found(t: &Table) -> Vec<(Kind, usize, f64)> {
        check_table(t)
            .into_iter()
            .map(|f| (f.kind, f.count, (f.value * 100.0).round() / 100.0))
            .collect()
    }

    #[test]
    fn ink_coverage_and_rich_black() {
        let t = page(
            200.0,
            200.0,
            "1 1 1 1 k 50 50 20 20 re f 0.9 0.9 0.9 0.9 k 80 50 20 20 re f \
             0.2 0.2 0.2 0.2 k 110 50 20 20 re f",
            &[],
            Dict::default(),
            Vec::new(),
        );
        assert_eq!(found(&t), vec![(Kind::InkCoverage, 2, 4.0)]);
    }

    #[test]
    fn hairlines_grouped_by_page() {
        // 0.1 pt, 0 pt, and 0.1 pt scaled to 0.2 pt: three; 0.2 pt
        // scaled to 0.4 pt is not one, nor is a line outside the bleed.
        let t = page(
            200.0,
            200.0,
            "0 G 0.1 w 50 50 m 100 50 l S 0 w 50 60 m 100 60 l S \
             q 2 0 0 2 0 0 cm 0.1 w 25 35 m 50 35 l S 0.2 w 25 40 m 50 40 l S Q \
             0.1 w -10 -5 m -2 -5 l S 50 80 100 0.1 re f",
            &[],
            Dict::default(),
            Vec::new(),
        );
        assert_eq!(found(&t), vec![(Kind::Hairline, 4, 0.0)]);
    }

    /// The findings of `t` written and read again, with the bleed checked
    /// on the rendered page: the kinds, counts and values (NoBleed's in
    /// whole millimetres), and NoBleed's places.
    fn found_rendered(t: &Table) -> (Vec<(Kind, usize, f64)>, Vec<String>) {
        let f = check(&t.write((1, 6))).unwrap();
        let kinds = f
            .iter()
            .map(|f| {
                let v = if f.kind == Kind::NoBleed {
                    (f.value / MM).round()
                } else {
                    (f.value * 100.0).round() / 100.0
                };
                (f.kind, f.count, v)
            })
            .collect();
        let places = f.iter().filter_map(|f| f.detail.clone()).collect();
        (kinds, places)
    }

    /// A page of 220 by 220 points with a trim 10 points inside it and
    /// the bleed the whole page (3.5 mm), drawing `content`.
    fn bled(content: &str, res: Dict, extra: Vec<Entry>) -> Table {
        let boxes: &[(&[u8], Rect)] = &[
            (b"TrimBox", [10.0, 10.0, 210.0, 210.0]),
            (b"BleedBox", [0.0, 0.0, 220.0, 220.0]),
        ];
        page(220.0, 220.0, content, boxes, res, extra)
    }

    #[test]
    fn bleed_on_the_rendered_page() {
        // No bleed: a full-page fill stops at the trim, on all four
        // edges (71 mm each).
        let t = page(
            200.0,
            200.0,
            "0 0 1 0 k 0 0 200 200 re f",
            &[],
            Dict::default(),
            Vec::new(),
        );
        let (kinds, places) = found_rendered(&t);
        assert_eq!(kinds, vec![(Kind::NoBleed, 4, 282.0)]);
        assert_eq!(places, vec!["all four edges"]);
        // A background that stops at the trim, and one that stops 1 mm
        // into the bleed, on the right edge only.
        for x in [210.0, 212.83] {
            let t = bled(
                &format!("0 0 1 0 k 0 0 {x} 220 re f"),
                Dict::default(),
                Vec::new(),
            );
            let (kinds, places) = found_rendered(&t);
            assert_eq!(kinds, vec![(Kind::NoBleed, 1, 71.0)], "{x}");
            assert_eq!(places, vec!["the whole right edge (71 mm)"]);
        }
        // Part of an edge: 20 mm, from 10 to 30 mm below the top of the
        // trim.
        let t = bled(
            "0 0 1 0 k 150 125.04 60 56.69 re f",
            Dict::default(),
            Vec::new(),
        );
        assert_eq!(
            found_rendered(&t).1,
            vec!["20 mm of the right edge (10 to 30 mm from the top)"]
        );
        // A background that reaches the end of the bleed.
        let t = bled("0 0 1 0 k 0 0 220 220 re f", Dict::default(), Vec::new());
        assert_eq!(found_rendered(&t).0, vec![]);
        // White at the edge, alone, and over a background that reaches
        // the end of the bleed (paper inside the trim, ink beyond it).
        let t = bled("1 g 10 10 200 200 re f", Dict::default(), Vec::new());
        assert_eq!(found_rendered(&t).0, vec![]);
        let t = bled(
            "0 0 1 0 k 0 0 220 220 re f 0 0 0 0 k 10 10 200 200 re f",
            Dict::default(),
            Vec::new(),
        );
        assert_eq!(found_rendered(&t).0, vec![]);
    }

    #[test]
    fn safety_margin() {
        // A fill 2 points inside the trim.
        let t = bled("0 0 1 0 k 12 100 20 20 re f", Dict::default(), Vec::new());
        assert_eq!(found(&t), vec![(Kind::NearTrim, 1, 2.0)]);
        // Text 2 mm inside the trim (its box from the descender).
        let mut font = Dict::default();
        set(&mut font, b"Type", name(b"Font"));
        set(&mut font, b"Subtype", name(b"Type1"));
        let mut fonts = Dict::default();
        set(&mut fonts, b"F1", Object::Ref(5, 0));
        let mut res = Dict::default();
        set(&mut res, b"Font", Object::Dict(fonts));
        let t = bled(
            "BT /F1 10 Tf 0 0 0 1 k 100 17.67 Td (Near the trim) Tj ET",
            res,
            vec![Entry::Plain(Object::Dict(font))],
        );
        assert_eq!(found(&t), vec![(Kind::NearTrim, 1, 5.17)]);
    }

    #[test]
    fn a_drawing_of_small_pieces_across_the_trim() {
        // Squares of 1 point, 1 point apart, from 150 to 218 across the
        // right edge of the trim (210): each one that ends inside the
        // trim is near it, and those that cross it stop short of the end
        // of the bleed.
        let mut pieces = String::from("0 0 1 0 k ");
        let mut y = 20.0;
        while y < 200.0 {
            let mut x = 150.0;
            while x < 218.0 {
                pieces.push_str(&format!("{x} {y} 1 1 re f "));
                x += 2.0;
            }
            y += 2.0;
        }
        let drawn = bled(&pieces, Dict::default(), Vec::new());
        assert!(found(&drawn).iter().any(|f| f.0 == Kind::NearTrim));
        assert!(
            !found_rendered(&drawn)
                .0
                .iter()
                .any(|f| f.0 == Kind::NoBleed)
        );
        // Placed as a form XObject (an included graphic), it is one
        // object, which crosses the trim; on the rendered page, the
        // pieces leave no run of a millimetre at the edge.
        let mut form = Dict::default();
        set(&mut form, b"Type", name(b"XObject"));
        set(&mut form, b"Subtype", name(b"Form"));
        set(
            &mut form,
            b"BBox",
            Object::Array(vec![
                Object::Int(0),
                Object::Int(0),
                Object::Int(220),
                Object::Int(220),
            ]),
        );
        let mut xo = Dict::default();
        set(&mut xo, b"Fm1", Object::Ref(5, 0));
        let mut res = Dict::default();
        set(&mut res, b"XObject", Object::Dict(xo));
        let t = bled(
            "q /Fm1 Do Q",
            res,
            vec![Entry::Stream {
                dict: form,
                data: pieces.into_bytes(),
            }],
        );
        assert_eq!(found_rendered(&t).0, vec![]);
    }

    #[test]
    fn white_overprint_and_registration() {
        let mut gs = Dict::default();
        set(&mut gs, b"OP", Object::Bool(true));
        set(&mut gs, b"op", Object::Bool(true));
        let mut ext = Dict::default();
        set(&mut ext, b"GSop", Object::Dict(gs));
        let mut all = Dict::default();
        set(
            &mut all,
            b"Reg",
            Object::Array(vec![
                name(b"Separation"),
                name(b"All"),
                name(b"DeviceCMYK"),
                Object::Null,
            ]),
        );
        let mut res = Dict::default();
        set(&mut res, b"ExtGState", Object::Dict(ext));
        set(&mut res, b"ColorSpace", Object::Dict(all));
        let t = page(
            200.0,
            200.0,
            "q /GSop gs 0 0 0 0 k 50 50 20 20 re f Q /Reg cs 1 scn 80 80 20 20 re f",
            &[],
            res,
            Vec::new(),
        );
        assert_eq!(
            found(&t),
            vec![(Kind::WhiteOverprint, 1, 0.0), (Kind::Registration, 1, 0.0)]
        );
    }

    #[test]
    fn image_resolution_at_the_printed_size() {
        let image = |w: i64, bpc: i64| {
            let mut d = Dict::default();
            set(&mut d, b"Type", name(b"XObject"));
            set(&mut d, b"Subtype", name(b"Image"));
            set(&mut d, b"Width", Object::Int(w));
            set(&mut d, b"Height", Object::Int(w));
            set(&mut d, b"ColorSpace", name(b"DeviceGray"));
            set(&mut d, b"BitsPerComponent", Object::Int(bpc));
            Entry::Stream {
                dict: d,
                data: Vec::new(),
            }
        };
        let mut xo = Dict::default();
        set(&mut xo, b"Im1", Object::Ref(5, 0));
        set(&mut xo, b"Im2", Object::Ref(6, 0));
        let mut res = Dict::default();
        set(&mut res, b"XObject", Object::Dict(xo));
        // 100 pixels over 2 inches: 50 ppi; 1000 one-bit pixels over 1
        // inch: 1000 ppi, below 550 no; over 2 inches: 500; 100 pixels
        // over half an inch: 200 ppi, a note; over a third: 300.
        let t = page(
            400.0,
            400.0,
            "q 144 0 0 144 50 50 cm /Im1 Do Q q 72 0 0 72 250 50 cm /Im2 Do Q \
             q 144 0 0 144 50 220 cm /Im2 Do Q q 36 0 0 36 300 300 cm /Im1 Do Q \
             q 24 0 0 24 350 300 cm /Im1 Do Q",
            &[],
            res,
            vec![image(100, 8), image(1000, 1)],
        );
        let f = check_table(&t);
        assert_eq!(f.len(), 3, "{f:?}");
        assert_eq!(
            (f[0].kind, f[0].value.round(), f[0].image),
            (Kind::LowResolution, 50.0, Some(5))
        );
        assert_eq!(
            (f[1].kind, f[1].value.round(), f[1].count),
            (Kind::ModerateResolution, 200.0, 1)
        );
        assert_eq!(
            (f[2].kind, f[2].value.round(), f[2].count),
            (Kind::LowResolutionBitmap, 500.0, 1)
        );
    }

    #[test]
    fn black_knocking_out_other_inks() {
        let mut font = Dict::default();
        set(&mut font, b"Type", name(b"Font"));
        set(&mut font, b"Subtype", name(b"Type1"));
        let mut fonts = Dict::default();
        set(&mut fonts, b"F1", Object::Ref(5, 0));
        let mut op = Dict::default();
        set(&mut op, b"op", Object::Bool(true));
        set(&mut op, b"OP", Object::Bool(true));
        set(&mut op, b"OPM", Object::Int(1));
        let mut ext = Dict::default();
        set(&mut ext, b"Op", Object::Dict(op));
        let mut res = Dict::default();
        set(&mut res, b"Font", Object::Dict(fonts));
        set(&mut res, b"ExtGState", Object::Dict(ext));
        // A cyan box and a gray (black ink) one; black text and lines
        // over the cyan one knock out, over the gray one or beside the
        // boxes they do not, nor where they overprint.
        let t = page(
            300.0,
            300.0,
            "0.3 0 0 0 k 20 20 120 120 re f 0 0 0 0.2 k 160 20 120 120 re f \
             BT /F1 9 Tf 0 0 0 0.9 k 30 50 Td (over cyan) Tj ET \
             BT /F1 9 Tf 170 50 Td (over gray) Tj ET \
             BT /F1 9 Tf 30 200 Td (on paper) Tj ET \
             BT /F1 14 Tf 30 100 Td (large) Tj ET \
             0 0 0 1 K 1 w 30 80 m 130 80 l S 3 w 30 90 m 130 90 l S \
             0 0 0 1 k 30 70 100 0.5 re f \
             q /Op gs BT /F1 9 Tf 30 30 Td (overprints) Tj ET 0.5 w 30 25 m 130 25 l S Q",
            &[],
            res,
            vec![Entry::Plain(Object::Dict(font))],
        );
        assert_eq!(
            found(&t),
            vec![
                (Kind::BlackTextKnockout, 1, 9.0),
                (Kind::BlackLineKnockout, 2, 0.5)
            ]
        );
    }

    #[test]
    fn text_checked_at_the_smaller_of_its_set_and_drawn_sizes() {
        let font = |size_scale, type3| Font {
            two_bytes: false,
            first: 0,
            widths: Vec::new(),
            cid_widths: Vec::new(),
            default: 500.0,
            scale: 0.001,
            size_scale,
            type3,
        };
        // A CFF font of 2048 units per em under a 1/1000 matrix: its set
        // size; a Type 3 font: its FontMatrix's size.
        assert_eq!(font(2.048, false).checked_scale(), 1.0);
        assert_eq!(font(0.5, false).checked_scale(), 0.5);
        assert_eq!(font(10.0, true).checked_scale(), 10.0);
    }

    #[test]
    fn small_text_in_rich_black_and_white() {
        // A simple font of widths 500.
        let mut font = Dict::default();
        set(&mut font, b"Type", name(b"Font"));
        set(&mut font, b"Subtype", name(b"Type1"));
        let mut fonts = Dict::default();
        set(&mut fonts, b"F1", Object::Ref(5, 0));
        let mut res = Dict::default();
        set(&mut res, b"Font", Object::Dict(fonts));
        let t = page(
            300.0,
            300.0,
            "BT /F1 9 Tf 0.6 0.4 0.4 1 k 50 200 Td (Rich) Tj ET \
             BT /F1 20 Tf 50 150 Td (Large rich) Tj ET \
             BT /F1 6 Tf 0 0 0 0 k 50 100 Td (white) Tj ET \
             BT /F1 6 Tf 0 0 0 1 k 50 50 Td (black) Tj ET \
             BT /F1 7.97011 Tf 0 0 0 0 k 150 100 Td (8 TeX points) Tj ET \
             BT /F1 8 Tf 0 0 0 0 k 150 50 Td (8 bp) Tj ET \
             BT /F1 7.5 Tf 0.5 0.001 0 0 k 150 200 Td (two inks) Tj ET \
             BT /F1 7.5 Tf 0 0 1 0 k 150 220 Td (one ink) Tj ET \
             BT /F1 8 Tf 0.5 0.5 0 0 k 150 240 Td (8 bp) Tj ET",
            &[],
            res,
            vec![Entry::Plain(Object::Dict(font))],
        );
        assert_eq!(
            found(&t),
            vec![
                (Kind::RichBlackText, 1, 9.0),
                (Kind::SmallWhiteText, 2, 6.0),
                (Kind::SmallTextInks, 1, 7.5)
            ]
        );
    }
}
