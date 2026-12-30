//! PDF fonts: character codes to glyph outlines, widths and text.
//!
//! Simple fonts (Type 1, TrueType, Type 3) have one-byte codes; composite
//! fonts (Type 0) with the `Identity-H` encoding have two-byte codes that
//! are CIDs. The embedded programs give the outlines: Type 1 (`FontFile`),
//! CFF (`FontFile3`, name-keyed or CID-keyed) and TrueType (`FontFile2`).

mod encoding;

use std::collections::HashMap;
use std::rc::Rc;

use retex_font::cff::Cff;
use retex_pdf_reader::PdfFile;
use retex_pdf_reader::object::{Dict, Object, Stream};

use crate::cmap::ToUnicode;
use crate::outline::{PathData, TrueType, type1_outline};
use crate::{num, nums};

/// A font's glyph program.
pub enum Program {
    /// A Type 1 font: charstrings by name and the `Subrs`.
    Type1 {
        glyphs: HashMap<String, Vec<u8>>,
        subrs: Vec<Vec<u8>>,
    },
    /// A CFF font; for CID-keyed fonts, CID to glyph.
    Cff {
        cff: Box<Cff>,
        cids: HashMap<u16, u16>,
    },
    /// A TrueType font.
    TrueType(Box<TrueType>),
    /// A Type 3 font: glyph procedures by name and its resources.
    Type3 {
        procs: HashMap<String, Rc<Stream>>,
        resources: Option<Object>,
    },
    /// No embedded program: the text is drawn with an SVG font.
    None,
}

/// A font as used by text operators.
pub struct Font {
    /// A key unique in the document, for glyph definitions.
    pub key: u32,
    /// Two-byte codes (`Identity-H`).
    pub two_byte: bool,
    widths: HashMap<u32, f64>,
    default_width: f64,
    /// Glyph space to text space.
    pub matrix: [f64; 6],
    /// The glyph program.
    pub program: Program,
    /// Glyph names of the codes of a simple font.
    encoding: Vec<Option<String>>,
    /// CIDToGIDMap of a CIDFontType2 font, if not the identity.
    cid_to_gid: Option<Vec<u16>>,
    to_unicode: Option<ToUnicode>,
    /// The base font name (for fonts without a program).
    pub base_font: String,
    /// The size of the font's em in text space (1 but for CFF fonts
    /// whose units per em are not 1000: see [`em_size`]).
    pub em: f64,
    /// Whether the font is symbolic (TrueType code lookup).
    symbolic: bool,
}

/// A glyph of a font: what identifies it, for outline caching.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum GlyphId {
    /// A glyph index.
    Index(u16),
    /// A glyph name.
    Name(String),
}

fn resolve(pdf: &PdfFile, o: &Object) -> Option<Object> {
    match o {
        Object::Ref(..) => pdf.resolve(o).map(|r| r.as_ref().clone()),
        o => Some(o.clone()),
    }
}

fn dict_of(pdf: &PdfFile, o: &Object) -> Option<Dict> {
    match resolve(pdf, o)? {
        Object::Dict(d) => Some(d),
        Object::Stream(s) => Some(s.dict.clone()),
        _ => None,
    }
}

fn stream_of(pdf: &PdfFile, o: &Object) -> Option<Rc<Stream>> {
    match resolve(pdf, o)? {
        Object::Stream(s) => Some(s),
        _ => None,
    }
}

fn name_of(o: Option<&Object>) -> Option<String> {
    match o? {
        Object::Name(n) => Some(String::from_utf8_lossy(&decode_name(n)).into_owned()),
        _ => None,
    }
}

/// A name with its `#xx` escapes decoded.
pub fn decode_name(n: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(n.len());
    let mut i = 0;
    while i < n.len() {
        if n[i] == b'#'
            && let Some(v) = n
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(n[i]);
            i += 1;
        }
    }
    out
}

impl Font {
    /// Reads the font dictionary `o`.
    pub fn load(pdf: &PdfFile, o: &Object, key: u32, warn: &mut dyn FnMut(String)) -> Option<Font> {
        let d = dict_of(pdf, o)?;
        let subtype = name_of(d.get(b"Subtype")).unwrap_or_default();
        let base_font = name_of(d.get(b"BaseFont")).unwrap_or_default();
        let to_unicode = d
            .get(b"ToUnicode")
            .and_then(|t| stream_of(pdf, t))
            .and_then(|s| pdf.decode_stream(&s).ok())
            .map(|b| ToUnicode::parse(&b));
        if subtype == "Type0" {
            let enc = name_of(d.get(b"Encoding")).unwrap_or_default();
            if enc != "Identity-H" && enc != "Identity-V" {
                warn(format!("font {base_font}: encoding {enc} is not supported"));
            }
            let desc = match resolve(pdf, d.get(b"DescendantFonts")?)? {
                Object::Array(a) => dict_of(pdf, a.first()?)?,
                _ => return None,
            };
            let mut widths = HashMap::new();
            if let Some(Object::Array(w)) = desc.get(b"W").and_then(|w| resolve(pdf, w)) {
                let mut i = 0;
                while i + 1 < w.len() {
                    let first = w[i].as_i64().unwrap_or(0) as u32;
                    match resolve(pdf, &w[i + 1]) {
                        Some(Object::Array(ws)) => {
                            for (k, v) in ws.iter().enumerate() {
                                widths.insert(first + k as u32, num(v).unwrap_or(0.0));
                            }
                            i += 2;
                        }
                        _ => {
                            let last = w[i + 1].as_i64().unwrap_or(0) as u32;
                            let v = w.get(i + 2).and_then(num).unwrap_or(0.0);
                            for c in first..=last.min(first + 65535) {
                                widths.insert(c, v);
                            }
                            i += 3;
                        }
                    }
                }
            }
            let default_width = desc.get(b"DW").and_then(num).unwrap_or(1000.0);
            let fd = desc.get(b"FontDescriptor").and_then(|f| dict_of(pdf, f));
            let cid_to_gid = desc
                .get(b"CIDToGIDMap")
                .and_then(|m| stream_of(pdf, m))
                .and_then(|s| pdf.decode_stream(&s).ok())
                .map(|b| {
                    b.chunks(2)
                        .map(|p| u16::from(p[0]) << 8 | u16::from(*p.get(1).unwrap_or(&0)))
                        .collect()
                });
            let (program, matrix) = fd
                .as_ref()
                .map(|fd| load_program(pdf, fd, &base_font, warn))
                .unwrap_or((Program::None, [0.001, 0.0, 0.0, 0.001, 0.0, 0.0]));
            let em = em_size(pdf, fd.as_ref(), &program, matrix);
            return Some(Font {
                key,
                two_byte: true,
                widths,
                default_width,
                matrix,
                program,
                encoding: Vec::new(),
                cid_to_gid,
                to_unicode,
                base_font,
                symbolic: false,
                em,
            });
        }
        // A simple font.
        let first = d.get(b"FirstChar").and_then(|v| v.as_i64()).unwrap_or(0) as u32;
        let mut widths = HashMap::new();
        if let Some(Object::Array(w)) = d.get(b"Widths").and_then(|w| resolve(pdf, w)) {
            for (k, v) in w.iter().enumerate() {
                widths.insert(
                    first + k as u32,
                    resolve(pdf, v).as_ref().and_then(num).unwrap_or(0.0),
                );
            }
        }
        let fd = d.get(b"FontDescriptor").and_then(|f| dict_of(pdf, f));
        let symbolic = fd
            .as_ref()
            .and_then(|f| f.get(b"Flags"))
            .and_then(|f| f.as_i64())
            .is_some_and(|f| f & 4 != 0);
        let (program, matrix) = if subtype == "Type3" {
            let m = d
                .get(b"FontMatrix")
                .map(|m| nums(&resolve(pdf, m).unwrap_or(Object::Null)))
                .unwrap_or_default();
            let matrix = if m.len() == 6 {
                [m[0], m[1], m[2], m[3], m[4], m[5]]
            } else {
                [0.001, 0.0, 0.0, 0.001, 0.0, 0.0]
            };
            let mut procs = HashMap::new();
            if let Some(cp) = d.get(b"CharProcs").and_then(|c| dict_of(pdf, c)) {
                for (k, v) in &cp.0 {
                    if let Some(s) = stream_of(pdf, v) {
                        procs.insert(String::from_utf8_lossy(&decode_name(k)).into_owned(), s);
                    }
                }
            }
            let resources = d.get(b"Resources").and_then(|r| resolve(pdf, r));
            (Program::Type3 { procs, resources }, matrix)
        } else {
            fd.as_ref()
                .map(|fd| load_program(pdf, fd, &base_font, warn))
                .unwrap_or((Program::None, [0.001, 0.0, 0.0, 0.001, 0.0, 0.0]))
        };
        // The encoding: the base (the one named, the program's own, or
        // the standard one), then the differences.
        let entry = d.get(b"Encoding").and_then(|e| resolve(pdf, e));
        let base = match &entry {
            Some(Object::Dict(ed)) => name_of(ed.get(b"BaseEncoding")),
            e => name_of(e.as_ref()),
        };
        let builtin = || match &program {
            Program::Type1 { .. } => builtin_encoding(pdf, fd.as_ref()),
            Program::Cff { cff, .. } => cff.encoding(),
            _ => None,
        };
        let mut encoding = base
            .and_then(|n| encoding::named(&n))
            .or_else(builtin)
            .or_else(|| encoding::named("StandardEncoding"))
            .unwrap_or_default();
        match entry {
            Some(Object::Dict(ed)) => {
                if let Some(Object::Array(diffs)) =
                    ed.get(b"Differences").and_then(|x| resolve(pdf, x))
                {
                    let mut code = 0usize;
                    for item in diffs {
                        match item {
                            Object::Int(c) => code = c.clamp(0, 255) as usize,
                            Object::Name(nm) => {
                                if code < 256 {
                                    encoding[code] = Some(
                                        String::from_utf8_lossy(&decode_name(&nm)).into_owned(),
                                    );
                                }
                                code += 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
            Some(Object::Name(_)) | None => {}
            _ => {}
        }
        Some(Font {
            key,
            two_byte: false,
            widths,
            default_width: 0.0,
            matrix,
            program,
            encoding,
            cid_to_gid: None,
            to_unicode,
            base_font,
            symbolic,
            em: 1.0,
        })
    }

    /// The codes of a string, with their byte lengths.
    pub fn codes(&self, s: &[u8]) -> Vec<(u32, u8)> {
        if self.two_byte {
            s.chunks(2)
                .map(|p| (u32::from(p[0]) << 8 | u32::from(*p.get(1).unwrap_or(&0)), 2))
                .collect()
        } else {
            s.iter().map(|&b| (u32::from(b), 1)).collect()
        }
    }

    /// The width of `code`, in thousandths of text space (glyph space
    /// for Type 3 fonts).
    pub fn width(&self, code: u32) -> f64 {
        self.widths
            .get(&code)
            .copied()
            .unwrap_or(self.default_width)
    }

    /// The width of all the font's glyphs (those of nonzero width), if
    /// they have one (a monospaced font), in thousandths of text space.
    pub fn monospaced(&self) -> Option<f64> {
        let mut widths = self.widths.values().copied().filter(|w| *w > 0.0);
        let first = widths.next()?;
        widths.all(|w| (w - first).abs() < 1e-6).then_some(first)
    }

    /// The glyph of `code`.
    pub fn glyph(&self, code: u32) -> Option<GlyphId> {
        if self.two_byte {
            let cid = code as u16;
            return Some(match &self.program {
                Program::Cff { cids, cff } if cff.is_cid => GlyphId::Index(*cids.get(&cid)?),
                _ => GlyphId::Index(match &self.cid_to_gid {
                    Some(m) => *m.get(cid as usize)?,
                    None => cid,
                }),
            });
        }
        let name = self.encoding.get(code as usize).cloned().flatten();
        match &self.program {
            Program::TrueType(tt) => {
                // Symbolic fonts: (3,0) with the code, at 0xF000 or not;
                // others: (3,1) by Unicode of the name, or (1,0).
                let find = |pe: (u16, u16), c: u32| {
                    tt.cmaps
                        .iter()
                        .find(|(k, _)| *k == pe)
                        .and_then(|(_, m)| m.get(&c).copied())
                };
                let g = if self.symbolic {
                    find((3, 0), code)
                        .or_else(|| find((3, 0), 0xF000 + code))
                        .or_else(|| find((1, 0), code))
                } else {
                    name.as_deref()
                        .and_then(name_unicode)
                        .and_then(|u| u.chars().next())
                        .and_then(|u| find((3, 1), u as u32))
                        .or_else(|| find((1, 0), code))
                        .or_else(|| find((3, 0), 0xF000 + code))
                };
                g.map(GlyphId::Index)
            }
            _ => name.map(GlyphId::Name),
        }
    }

    /// The outline of a glyph, in glyph units.
    pub fn outline(&self, g: &GlyphId) -> Option<String> {
        match (&self.program, g) {
            (Program::Type1 { glyphs, subrs }, GlyphId::Name(n)) => {
                Some(type1_outline(glyphs.get(n)?, subrs, glyphs))
            }
            (Program::Cff { cff, .. }, GlyphId::Index(gid)) => {
                let mut p = PathData::default();
                cff.outline(*gid, &mut p).ok()?;
                Some(p.finish())
            }
            (Program::Cff { cff, .. }, GlyphId::Name(n)) => {
                let gid = (0..cff.num_glyphs() as u16)
                    .find(|&g| cff.glyph_name(g) == Some(n.as_str()))?;
                let mut p = PathData::default();
                cff.outline(gid, &mut p).ok()?;
                Some(p.finish())
            }
            (Program::TrueType(tt), GlyphId::Index(gid)) => Some(tt.outline(*gid)),
            _ => None,
        }
    }

    /// The text of `code` (for the invisible text layer).
    pub fn text(&self, code: u32, len: u8) -> String {
        if let Some(t) = self
            .to_unicode
            .as_ref()
            .and_then(|m| m.map.get(&(code, len)))
        {
            return t.clone();
        }
        if !self.two_byte
            && let Some(Some(n)) = self.encoding.get(code as usize)
            && let Some(u) = name_unicode(n)
        {
            return u;
        }
        if self.two_byte {
            return String::new();
        }
        char::from_u32(code)
            .filter(|c| !c.is_control())
            .map(String::from)
            .unwrap_or_default()
    }
}

/// The size of a font's em in text space. A CFF font whose units per em
/// are not 1000 keeps them as glyph units with the `FontMatrix` of a
/// thousandth, LuaTeX scaling the `Tf` size instead: its em is then
/// units/1000. The descriptor's `/FontBBox` is in thousandths of an em
/// and the program's in its units, so their heights give the ratio
/// (2.048 for Inter, 1.024 for Crimson, 1 for Latin Modern).
fn em_size(pdf: &PdfFile, fd: Option<&Dict>, program: &Program, matrix: [f64; 6]) -> f64 {
    let Program::Cff { cff, .. } = program else {
        return 1.0;
    };
    if (matrix[3] - 0.001).abs() > 1e-9 {
        return 1.0;
    }
    let program_height = match cff.top.get(5) {
        Some(v) if v.len() == 4 => v[3].as_f64() - v[1].as_f64(),
        _ => return 1.0,
    };
    let descriptor_height = match fd
        .and_then(|d| d.get(b"FontBBox"))
        .and_then(|b| resolve(pdf, b))
    {
        Some(Object::Array(b)) if b.len() == 4 => {
            num(&b[3]).unwrap_or(0.0) - num(&b[1]).unwrap_or(0.0)
        }
        _ => return 1.0,
    };
    let ratio = program_height / descriptor_height;
    if ratio.is_finite() && (0.1..=20.0).contains(&ratio) {
        ratio
    } else {
        1.0
    }
}

/// The program of a font descriptor and its glyph space matrix.
fn load_program(
    pdf: &PdfFile,
    fd: &Dict,
    name: &str,
    warn: &mut dyn FnMut(String),
) -> (Program, [f64; 6]) {
    let thousandth = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];
    if let Some(s) = fd.get(b"FontFile").and_then(|f| stream_of(pdf, f)) {
        let Ok(data) = pdf.decode_stream(&s) else {
            return (Program::None, thousandth);
        };
        let l1 = s
            .dict
            .get(b"Length1")
            .and_then(|v| resolve(pdf, v))
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .max(0) as usize;
        let l2 = s
            .dict
            .get(b"Length2")
            .and_then(|v| resolve(pdf, v))
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .max(0) as usize;
        let l1 = l1.min(data.len());
        let enc = data[l1..(l1 + l2).min(data.len())].to_vec();
        let Some(t1) = retex_font::type1::Type1::from_parts(data[..l1].to_vec(), enc) else {
            warn(format!("font {name}: its Type 1 program cannot be read"));
            return (Program::None, thousandth);
        };
        let (glyphs, subrs) = t1.charstrings();
        return (Program::Type1 { glyphs, subrs }, thousandth);
    }
    if let Some(s) = fd.get(b"FontFile2").and_then(|f| stream_of(pdf, f)) {
        if let Some(tt) = pdf.decode_stream(&s).ok().and_then(TrueType::parse) {
            let k = 1.0 / tt.upem;
            return (Program::TrueType(Box::new(tt)), [k, 0.0, 0.0, k, 0.0, 0.0]);
        }
        warn(format!("font {name}: its TrueType program cannot be read"));
        return (Program::None, thousandth);
    }
    if let Some(s) = fd.get(b"FontFile3").and_then(|f| stream_of(pdf, f)) {
        let sub = name_of(s.dict.get(b"Subtype")).unwrap_or_default();
        let Ok(data) = pdf.decode_stream(&s) else {
            return (Program::None, thousandth);
        };
        let cff_data = if sub == "OpenType" {
            // An OpenType font: its `CFF ` table, or TrueType outlines.
            match retex_font::sfnt::TableDirectory::parse(&data, 0)
                .ok()
                .and_then(|d| {
                    d.table(&data, retex_font::sfnt::Tag::new("CFF "))
                        .ok()
                        .flatten()
                        .map(<[u8]>::to_vec)
                }) {
                Some(c) => c,
                None => {
                    if let Some(tt) = TrueType::parse(data) {
                        let k = 1.0 / tt.upem;
                        return (Program::TrueType(Box::new(tt)), [k, 0.0, 0.0, k, 0.0, 0.0]);
                    }
                    return (Program::None, thousandth);
                }
            }
        } else {
            data
        };
        match Cff::parse(&cff_data) {
            Ok(cff) => {
                let m = cff.font_matrix();
                let cids = if cff.is_cid {
                    cff.charset
                        .iter()
                        .enumerate()
                        .map(|(g, &c)| (c, g as u16))
                        .collect()
                } else {
                    HashMap::new()
                };
                return (
                    Program::Cff {
                        cff: Box::new(cff),
                        cids,
                    },
                    m,
                );
            }
            Err(_) => {
                warn(format!("font {name}: its CFF program cannot be read"));
                return (Program::None, thousandth);
            }
        }
    }
    (Program::None, thousandth)
}

/// The built-in encoding of an embedded Type 1 program.
fn builtin_encoding(pdf: &PdfFile, fd: Option<&Dict>) -> Option<Vec<Option<String>>> {
    let s = fd?.get(b"FontFile").and_then(|f| stream_of(pdf, f))?;
    let data = pdf.decode_stream(&s).ok()?;
    let l1 = s
        .dict
        .get(b"Length1")
        .and_then(|v| resolve(pdf, v))
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .max(0) as usize;
    let t1 = retex_font::type1::Type1::from_parts(data[..l1.min(data.len())].to_vec(), Vec::new())?;
    if t1.builtin.is_empty() {
        return None;
    }
    let mut e: Vec<Option<String>> = t1.builtin.clone();
    e.resize(256, None);
    Some(e)
}

/// The text of a glyph name: `uniXXXX`, `uXXXX[XX]`, a ligature or a
/// common name.
pub fn name_unicode(n: &str) -> Option<String> {
    let base = n.split('.').next().unwrap_or(n);
    if let Some(h) = base.strip_prefix("uni")
        && h.len() >= 4
        && h.len() % 4 == 0
    {
        let units: Vec<u16> = (0..h.len() / 4)
            .filter_map(|i| u16::from_str_radix(&h[4 * i..4 * i + 4], 16).ok())
            .collect();
        return String::from_utf16(&units).ok();
    }
    if let Some(h) = base.strip_prefix('u')
        && (4..=6).contains(&h.len())
        && let Ok(v) = u32::from_str_radix(h, 16)
    {
        return char::from_u32(v).map(String::from);
    }
    if base.len() == 1 && base.chars().all(|c| c.is_ascii_alphabetic()) {
        return Some(base.to_owned());
    }
    let s = match base {
        "space" => " ",
        "exclam" => "!",
        "quotedbl" => "\"",
        "numbersign" => "#",
        "dollar" => "$",
        "percent" => "%",
        "ampersand" => "&",
        "quoteright" => "’",
        "quotesingle" => "'",
        "grave" => "`",
        "parenleft" => "(",
        "parenright" => ")",
        "asterisk" => "*",
        "plus" => "+",
        "comma" => ",",
        "hyphen" | "minus" => "-",
        "period" => ".",
        "slash" => "/",
        "zero" => "0",
        "one" => "1",
        "two" => "2",
        "three" => "3",
        "four" => "4",
        "five" => "5",
        "six" => "6",
        "seven" => "7",
        "eight" => "8",
        "nine" => "9",
        "colon" => ":",
        "semicolon" => ";",
        "less" => "<",
        "equal" => "=",
        "greater" => ">",
        "question" => "?",
        "at" => "@",
        "bracketleft" => "[",
        "backslash" => "\\",
        "bracketright" => "]",
        "asciicircum" => "^",
        "underscore" => "_",
        "quoteleft" => "‘",
        "braceleft" => "{",
        "bar" => "|",
        "braceright" => "}",
        "asciitilde" => "~",
        "endash" => "–",
        "emdash" => "—",
        "quotedblleft" => "“",
        "quotedblright" => "”",
        "quotedblbase" => "„",
        "quotesinglbase" => "‚",
        "bullet" => "•",
        "dagger" => "†",
        "daggerdbl" => "‡",
        "ellipsis" => "…",
        "fi" => "fi",
        "fl" => "fl",
        "ff" => "ff",
        "ffi" => "ffi",
        "ffl" => "ffl",
        "dotlessi" => "ı",
        "dotlessj" => "ȷ",
        "germandbls" => "ß",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "OE" => "Œ",
        "oslash" => "ø",
        "Oslash" => "Ø",
        "eacute" => "é",
        "egrave" => "è",
        "ecircumflex" => "ê",
        "edieresis" => "ë",
        "aacute" => "á",
        "agrave" => "à",
        "acircumflex" => "â",
        "adieresis" => "ä",
        "atilde" => "ã",
        "aring" => "å",
        "ccedilla" => "ç",
        "iacute" => "í",
        "igrave" => "ì",
        "icircumflex" => "î",
        "idieresis" => "ï",
        "ntilde" => "ñ",
        "oacute" => "ó",
        "ograve" => "ò",
        "ocircumflex" => "ô",
        "odieresis" => "ö",
        "otilde" => "õ",
        "uacute" => "ú",
        "ugrave" => "ù",
        "ucircumflex" => "û",
        "udieresis" => "ü",
        "Eacute" => "É",
        "Egrave" => "È",
        "Ecircumflex" => "Ê",
        "Edieresis" => "Ë",
        "Acircumflex" => "Â",
        "Atilde" => "Ã",
        "Aring" => "Å",
        "Icircumflex" => "Î",
        "Idieresis" => "Ï",
        "Iacute" => "Í",
        "Igrave" => "Ì",
        "Ntilde" => "Ñ",
        "Oacute" => "Ó",
        "Ograve" => "Ò",
        "Ocircumflex" => "Ô",
        "Otilde" => "Õ",
        "Uacute" => "Ú",
        "Ugrave" => "Ù",
        "Ucircumflex" => "Û",
        "Yacute" => "Ý",
        "yacute" => "ý",
        "ydieresis" => "ÿ",
        "Ydieresis" => "Ÿ",
        "Eth" => "Ð",
        "eth" => "ð",
        "Thorn" => "Þ",
        "thorn" => "þ",
        "Scaron" => "Š",
        "scaron" => "š",
        "Zcaron" => "Ž",
        "zcaron" => "ž",
        "florin" => "ƒ",
        "perthousand" => "‰",
        "trademark" => "™",
        "guilsinglleft" => "‹",
        "guilsinglright" => "›",
        "cent" => "¢",
        "currency" => "¤",
        "brokenbar" => "¦",
        "logicalnot" => "¬",
        "ordfeminine" => "ª",
        "ordmasculine" => "º",
        "onesuperior" => "¹",
        "twosuperior" => "²",
        "threesuperior" => "³",
        "onequarter" => "¼",
        "onehalf" => "½",
        "threequarters" => "¾",
        "Aacute" => "Á",
        "Agrave" => "À",
        "Adieresis" => "Ä",
        "Odieresis" => "Ö",
        "Udieresis" => "Ü",
        "Ccedilla" => "Ç",
        "section" => "§",
        "paragraph" => "¶",
        "copyright" => "©",
        "registered" => "®",
        "degree" => "°",
        "periodcentered" => "·",
        "guillemotleft" => "«",
        "guillemotright" => "»",
        "exclamdown" => "¡",
        "questiondown" => "¿",
        "sterling" => "£",
        "yen" => "¥",
        "Euro" | "euro" => "€",
        "multiply" => "×",
        "divide" => "÷",
        "plusminus" => "±",
        "infinity" => "∞",
        "summation" => "∑",
        "product" => "∏",
        "integral" => "∫",
        "radical" => "√",
        "partialdiff" => "∂",
        "Delta" => "Δ",
        "Omega" => "Ω",
        "mu" => "μ",
        "pi" => "π",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "nu" => "ν",
        "xi" => "ξ",
        "rho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        _ => return None,
    };
    Some(s.to_owned())
}
