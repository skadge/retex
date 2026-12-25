//! The PDF font objects of TFM-based TeX fonts, drawn with Type 1 fonts.
//!
//! The PDF font is a simple font (one byte per character) whose `/Widths`
//! come from the TFM metrics. The font map and the font programs are read
//! by `retex-font` ([`retex_font::fontmap`], [`retex_font::type1`]).

use std::collections::{BTreeSet, HashMap};

use retex_font::type1::Type1;

/// A six-letter subset tag derived from the glyph names kept.
pub fn subset_tag(names: &BTreeSet<String>, ps_name: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in names
        .iter()
        .flat_map(|n| n.bytes().chain([0]))
        .chain(ps_name.bytes())
    {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (0..6)
        .map(|i| (b'A' + ((h >> (i * 5)) % 26) as u8) as char)
        .collect()
}

/// A Type 1 font for the TeX fonts loaded from one TFM file, from its map
/// line.
#[derive(Clone, Debug, Default)]
pub struct Type1Spec {
    /// The TFM name.
    pub tfm: String,
    /// The PostScript name.
    pub ps_name: String,
    /// The `/Flags` the map line gives, if any.
    pub flags: Option<u32>,
    /// The font file named by the map line (`cmr10.pfb`), if any.
    pub font_file: Option<String>,
    /// The parsed font file.
    pub program: Option<std::sync::Arc<Type1>>,
    /// The encoding file named by the map line (`lm-ec.enc`), if any.
    pub enc_file: Option<String>,
    /// Its glyph names.
    pub encoding: Option<Vec<String>>,
    /// Metrics from the TFM file.
    pub metrics: SimpleMetrics,
    /// `SlantFont` and `ExtendFont` of the map line, in thousandths.
    pub slant: i64,
    /// See `slant`.
    pub extend: i64,
    /// Entries added to the font dictionary (`\pdfextension fontattr`,
    /// `pdf.setfontattributes`).
    pub attrs: Vec<u8>,
    /// The PK rasters of a font without a Type 1 font, drawn as a Type 3
    /// font (see [`crate::pk`]).
    pub bitmap: Option<crate::pk::Bitmap>,
}

/// Metrics the PDF font needs from the TeX side.
#[derive(Clone, Debug, Default)]
pub struct SimpleMetrics {
    /// Advance widths in tenths of a thousandth of an em, by character code.
    pub widths: HashMap<u8, i32>,
    /// TeX widths (sp), by character code, for pdfTeX's text positioning.
    pub tex_widths: HashMap<u8, i32>,
    /// pdfTeX's `/Widths`: every code from the first to the last used one
    /// with its width, separated by single spaces.
    pub pdftex: bool,
    /// Ascent, descent, cap height and x-height in thousandths of an em.
    pub ascent: i32,
    /// Descent (negative).
    pub descent: i32,
    /// Cap height.
    pub cap_height: i32,
    /// X-height.
    pub x_height: i32,
    /// The quad (TFM parameter 6).
    pub quad: i32,
    /// The width of character 46 (a period in most text fonts).
    pub period: i32,
}

/// The fourteen standard PDF fonts and their font descriptor flags.
const STANDARD_FONTS: [(&str, u32); 14] = [
    ("Courier", 35),
    ("Courier-Bold", 35 + 0x40000),
    ("Courier-Oblique", 35 + 64),
    ("Courier-BoldOblique", 35 + 64 + 0x40000),
    ("Helvetica", 32),
    ("Helvetica-Bold", 32 + 0x40000),
    ("Helvetica-Oblique", 32 + 64),
    ("Helvetica-BoldOblique", 32 + 64 + 0x40000),
    ("Times-Roman", 34),
    ("Times-Bold", 34 + 0x40000),
    ("Times-Italic", 34 + 64),
    ("Times-BoldItalic", 34 + 64 + 0x40000),
    ("Symbol", 4),
    ("ZapfDingbats", 4),
];

/// The font descriptor of a font that is not embedded, from its TFM
/// metrics, and the warnings LuaTeX prints about it (observed: the flags
/// of the map line, else those of a standard font, else 34; the bounding
/// box from the quad, the height of `h` and the depth of `y`; a third of
/// the width of character 46 as the stem width).
pub fn nonembedded_descriptor(spec: &Type1Spec) -> (Vec<u8>, Vec<String>) {
    let name = &spec.ps_name;
    let standard = STANDARD_FONTS
        .iter()
        .find(|(n, _)| n == name)
        .map(|&(_, f)| f);
    let mut warnings = Vec::new();
    let flags = match spec.flags {
        Some(f) => f,
        None => {
            let f = standard.unwrap_or(34);
            warnings.push(format!(
                "No flags specified for non-embedded font '{name}' ({}), I'm using {f}, \
                 fix your map entry",
                spec.tfm
            ));
            f
        }
    };
    if standard.is_none() {
        warnings.push(format!(
            "font '{name}' is not a standard font; I suppose it is available to your PDF \
             viewer then"
        ));
    }
    let m = &spec.metrics;
    let stem_v = (f64::from(m.period) / 3.0).round() as i64;
    let body = format!(
        "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} /FontBBox [ 0 {} {} {} ] \
         /Ascent {} /CapHeight {} /Descent {} /ItalicAngle 0 /StemV {stem_v} /XHeight {} >>",
        m.descent, m.quad, m.ascent, m.ascent, m.cap_height, m.descent, m.x_height
    );
    (body.into_bytes(), warnings)
}

/// The `/Widths` array of a font using characters `used` (written as a
/// separate object): from the first to the last character used, 0 for the
/// others.
pub fn widths_array(used: &BTreeSet<u8>, metrics: &SimpleMetrics) -> Vec<u8> {
    let first = used.first().copied().unwrap_or(0);
    let last = used.last().copied().unwrap_or(0);
    let mut d = String::from("[");
    for c in first..=last {
        // Observed: pdfTeX writes the widths of the codes it does not use
        // too, LuaTeX 0.
        let w = if used.contains(&c) || metrics.pdftex {
            metrics.widths.get(&c).copied().unwrap_or(0)
        } else {
            0
        };
        // Tenths of a unit, written with one decimal when needed.
        if w % 10 == 0 {
            d.push_str(&format!("{} ", w / 10));
        } else {
            let sign = if w < 0 { "-" } else { "" };
            d.push_str(&format!("{sign}{}.{} ", (w / 10).abs(), (w % 10).abs()));
        }
    }
    // pdfTeX: no space before the bracket.
    if metrics.pdftex && d.ends_with(' ') {
        d.pop();
    }
    d.push(']');
    d.into_bytes()
}

/// Objects a Type 1 font dictionary refers to.
#[derive(Clone, Copy, Debug)]
pub struct FontDictRefs {
    /// `/FontDescriptor` (none for a font that is not embedded).
    pub descriptor: Option<crate::ObjRef>,
    /// `/Widths`.
    pub widths: crate::ObjRef,
    /// `/Encoding` (none for the font's built-in encoding).
    pub encoding: Option<crate::ObjRef>,
    /// `/ToUnicode` (`\pdfvariable gentounicode`).
    pub to_unicode: Option<crate::ObjRef>,
}

/// The font dictionary of a Type 1 font named `base_font` using
/// characters `used`.
pub fn font_dict(
    base_font: &str,
    used: &BTreeSet<u8>,
    refs: FontDictRefs,
    attrs: &[u8],
) -> Vec<u8> {
    let first = used.first().copied().unwrap_or(0);
    let last = used.last().copied().unwrap_or(0);
    let mut d = format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base_font}");
    if let Some(r) = refs.descriptor {
        d.push_str(&format!(" /FontDescriptor {r}"));
    }
    d.push_str(&format!(
        " /FirstChar {first} /LastChar {last} /Widths {}",
        refs.widths
    ));
    if let Some(r) = refs.encoding {
        d.push_str(&format!(" /Encoding {r}"));
    }
    if let Some(r) = refs.to_unicode {
        d.push_str(&format!(" /ToUnicode {r}"));
    }
    if !attrs.is_empty() {
        d.push(' ');
        d.push_str(&String::from_utf8_lossy(attrs));
    }
    d.push_str(" >>");
    d.into_bytes()
}

/// The encoding dictionary for the characters `used` (by all fonts using
/// encoding `enc`): `/Differences` with runs of consecutive codes.
pub fn encoding_dict(used: &BTreeSet<u8>, enc: &[String]) -> Vec<u8> {
    let mut d = String::from("<< /Type /Encoding /Differences [ ");
    let mut next: Option<u8> = None;
    for &c in used {
        if next != Some(c) {
            d.push_str(&format!("{c} "));
        }
        d.push('/');
        d.push_str(enc.get(usize::from(c)).map_or(".notdef", String::as_str));
        d.push(' ');
        next = c.checked_add(1);
    }
    d.push_str("] >>");
    d.into_bytes()
}

/// The font descriptor's body. `charset` lists the glyphs of the subset
/// (`/CharSet`, unless omitted).
pub fn descriptor(
    font: &Type1,
    font_name: &str,
    metrics: &SimpleMetrics,
    charset: Option<&BTreeSet<String>>,
    file: crate::ObjRef,
) -> Vec<u8> {
    let [a, b, c, d] = font.bbox;
    let mut s = format!(
        "<< /Type /FontDescriptor /FontName /{font_name} /Flags 4 /FontBBox [ {a} {b} {c} {d} ] \
         /Ascent {} /CapHeight {} /Descent {} /ItalicAngle {} /StemV {} /XHeight {}",
        metrics.ascent,
        metrics.cap_height,
        metrics.descent,
        font.italic_angle.trunc() as i64,
        font.stem_v,
        metrics.x_height
    );
    if let Some(names) = charset {
        s.push_str(" /CharSet(");
        for n in names {
            s.push_str(" /");
            s.push_str(n);
        }
        s.push(')');
    }
    s.push_str(&format!(" /FontFile {file} >>"));
    s.into_bytes()
}

/// The Unicode text of glyph `name`, as UTF-16 code units: from
/// `\pdfextension glyphtounicode` (`table`), else from a `uniXXXX` or
/// `uXXXX` name; a suffix after a dot is ignored and the parts of a name
/// with underscores (`f_f_i`) are concatenated.
pub fn glyph_unicode(name: &str, table: &HashMap<String, Vec<u16>>) -> Option<Vec<u16>> {
    if let Some(v) = table.get(name) {
        return Some(v.clone());
    }
    let base = name.split('.').next().unwrap_or(name);
    if base.is_empty() {
        return None;
    }
    if base != name
        && let Some(v) = table.get(base)
    {
        return Some(v.clone());
    }
    if base.contains('_') {
        let mut out = Vec::new();
        for part in base.split('_') {
            out.extend(glyph_unicode(part, table)?);
        }
        return Some(out);
    }
    let hex = |h: &str| {
        h.bytes()
            .all(|c| c.is_ascii_digit() || (b'A'..=b'F').contains(&c))
    };
    let cps: Vec<u32> = if let Some(h) = base.strip_prefix("uni")
        && !h.is_empty()
        && h.len() % 4 == 0
        && hex(h)
    {
        (0..h.len() / 4)
            .map(|i| u32::from_str_radix(&h[i * 4..i * 4 + 4], 16).unwrap_or(0))
            .collect()
    } else if let Some(h) = base.strip_prefix('u')
        && (4..=6).contains(&h.len())
        && hex(h)
    {
        vec![u32::from_str_radix(h, 16).ok()?]
    } else {
        return None;
    };
    let mut units = Vec::new();
    for cp in cps {
        let ch = char::from_u32(cp)?;
        let mut buf = [0u16; 2];
        units.extend_from_slice(ch.encode_utf16(&mut buf));
    }
    Some(units)
}

/// Parses the Unicode side of `\pdfextension glyphtounicode`: hex numbers
/// separated by spaces, each a UTF-16 code unit as written (observed:
/// `D875 DFCB` is written as is), or a code point above U+FFFF.
pub fn parse_unicode_value(text: &str) -> Option<Vec<u16>> {
    let mut v = Vec::new();
    for t in text.split_whitespace() {
        let n = u32::from_str_radix(t, 16).ok()?;
        match u16::try_from(n) {
            Ok(u) => v.push(u),
            Err(_) => {
                let mut buf = [0u16; 2];
                v.extend_from_slice(char::from_u32(n)?.encode_utf16(&mut buf));
            }
        }
    }
    (!v.is_empty()).then_some(v)
}

/// The `ToUnicode` CMap of a Type 1 font whose encoding is `label`
/// (`<enc>` for an encoding file, `<tfm>-builtin` for the built-in one)
/// and maps codes to `names`. Every code with a known Unicode value is
/// mapped, used or not: consecutive codes with consecutive values in
/// `bfrange`s, the others in `bfchar`s, at most 100 per block.
/// An entry `tfm:<tfm>/<glyph>` of `table` is for the font whose TFM file
/// is `tfm` alone, and comes before the entry `<glyph>` (as pdfTeX's
/// manual describes `\pdfglyphtounicode`).
pub fn type1_cmap(
    label: &str,
    tfm: &str,
    names: &[Option<String>],
    table: &HashMap<String, Vec<u16>>,
) -> Vec<u8> {
    let map: Vec<Option<Vec<u16>>> = (0..256)
        .map(|c| {
            names
                .get(c)
                .and_then(Option::as_deref)
                .filter(|n| *n != ".notdef")
                .and_then(|n| {
                    table
                        .get(&format!("tfm:{tfm}/{n}"))
                        .cloned()
                        .or_else(|| glyph_unicode(n, table))
                })
        })
        .collect();
    let mut ranges: Vec<(usize, usize, u16)> = Vec::new();
    let mut chars: Vec<(usize, &[u16])> = Vec::new();
    let mut c = 0;
    while c < 256 {
        let Some(v) = &map[c] else {
            c += 1;
            continue;
        };
        let (s, mut e) = (c, c);
        if let [u] = v[..] {
            // Observed: a range [s, e] also ends where it is longer than
            // what is left after it (e - s + 1 > 255 - e).
            while e + 1 < 256
                && e - s < 255 - e
                && let Some([n]) = map[e + 1].as_deref()
                && u32::from(*n) == u32::from(u) + (e + 1 - s) as u32
                && *n >> 8 == u >> 8
            {
                e += 1;
            }
        }
        if e > s {
            ranges.push((s, e, v[0]));
        } else {
            chars.push((s, v));
        }
        c = e + 1;
    }
    let mut out = format!(
        "%!PS-Adobe-3.0 Resource-CMap\n\
         %%DocumentNeededResources: ProcSet (CIDInit)\n\
         %%IncludeResource: ProcSet (CIDInit)\n\
         %%BeginResource: CMap (TeX-{label}-0)\n\
         %%Title: (TeX-{label}-0 TeX {label} 0)\n\
         %%Version: 1.000\n\
         %%EndComments\n\
         /CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo\n\
         << /Registry (TeX)\n\
         /Ordering ({label})\n\
         /Supplement 0\n\
         >> def\n\
         /CMapName /TeX-{label}-0 def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <00> <FF>\n\
         endcodespacerange\n"
    );
    for chunk in ranges.chunks(100) {
        out.push_str(&format!("{} beginbfrange\n", chunk.len()));
        for (s, e, u) in chunk {
            out.push_str(&format!("<{s:02X}> <{e:02X}> <{u:04X}>\n"));
        }
        out.push_str("endbfrange\n");
    }
    for chunk in chars.chunks(100) {
        out.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (c, v) in chunk {
            out.push_str(&format!("<{c:02X}> <"));
            for u in *v {
                out.push_str(&format!("{u:04X}"));
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\n");
    }
    out.push_str(
        "endcmap\n\
         CMapName currentdict /CMap defineresource pop\n\
         end\n\
         end\n\
         %%EndResource\n\
         %%EOF\n",
    );
    out.into_bytes()
}
