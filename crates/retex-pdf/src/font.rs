//! Font embedding.
//!
//! LuaTeX embeds OpenType fonts with CFF outlines as composite fonts: a
//! `Type0` font with `Identity-H` encoding whose descendant is a
//! `CIDFontType0` with the subset CFF in a `FontFile3` stream
//! (`/Subtype /CIDFontType0C`). Character codes in the content stream are
//! two-byte CIDs, and the CIDs are the glyph indices of the original font.
//!
//! # Objects (observed in LuaTeX 1.22 output)
//!
//! For a font tagged `NGANVV` (the subset prefix) named `LMRoman10-Regular`:
//!
//! ```text
//! 4 0 obj  << /Type /Font /Subtype /Type0 /Encoding /Identity-H
//!             /BaseFont /NGANVV+LMRoman10-Regular /DescendantFonts [ 11 0 R ]
//!             /ToUnicode 10 0 R >>
//! 11 0 obj << /Type /Font /Subtype /CIDFontType0 /BaseFont /NGANVV+LMRoman10-Regular
//!             /FontDescriptor 7 0 R /W 6 0 R
//!             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>
//! 7 0 obj  << /Type /FontDescriptor /FontName /NGANVV+LMRoman10-Regular /Flags 4
//!             /FontBBox [ -430 -290 1417 1127 ] /Ascent 1127 /CapHeight 683
//!             /Descent -290 /ItalicAngle 0 /StemV 93 /XHeight 431
//!             /FontFile3 9 0 R /CIDSet 8 0 R >>
//! 6 0 obj  [ 47 [ 556 ] 50 [ 444 ] 62 [ 750 ] 72 [ 278 ] 81 [ 500 500 ] ]
//! ```
//!
//! * The `Type0` object number is allocated when the font is first used on
//!   a page; the others when the font is written at the end of the document,
//!   in the order `/W`, descriptor, `CIDSet`, `FontFile3`, `ToUnicode`,
//!   `CIDFontType0`. They are written in the order `/W`, `CIDSet`,
//!   `FontFile3`, descriptor, `ToUnicode`, `Type0`, `CIDFontType0`. Fonts are
//!   written in the reverse order of their first use.
//! * `/W` lists the used CIDs in increasing order, grouped into runs of
//!   consecutive CIDs, always in the `c [ w1 w2 … ]` form (never
//!   `c_first c_last w`, even for equal widths).
//! * `/CIDSet` is a bitmap of the used CIDs, most significant bit first,
//!   `max_cid / 8 + 1` bytes long. CID 0 is not marked unless used. There is
//!   none with `\pdfvariable omitcidset` or in PDF 2.0 files.
//! * The `ToUnicode` CMap has the exact text produced by [`to_unicode_cmap`]:
//!   `bfchar` blocks of at most 100 entries, sorted by CID, the target
//!   Unicode string as UTF-16BE (several code points for ligatures).
//!
//! # Descriptor values
//!
//! Comparing LuaTeX's descriptors with the font tables (Latin Modern, TeX
//! Gyre) gives: `FontBBox` = the CFF `FontBBox`; `Ascent`/`Descent` = the
//! `hhea` ascender/descender; `CapHeight`/`XHeight` = `OS/2` `sCapHeight`
//! and `sxHeight`; `ItalicAngle` = `post.italicAngle` rounded down
//! ([`italic_angle`]); `Flags` = 4 (symbolic). The origin of LuaTeX's
//! `StemV` value is not established yet (93 for LM Roman 10 Regular, 102
//! for LM Roman 10 Italic and LM Sans 10 Bold, 175 for LM Mono, 83 for TeX
//! Gyre Termes); it is an input here. These values are the font loader's
//! business: this crate takes a finished [`FontDescriptor`].
//!
//! For fonts with units per em other than 1000 the backend truncates the
//! descriptor values toward zero and takes `CapHeight` from the height of
//! "H" and `XHeight` from `\fontdimen5` (observed for Inter, Crimson,
//! Yinit, Font Awesome and Simple Icons).
//!
//! # TrueType fonts
//!
//! Fonts with TrueType outlines ([`FontKind::TrueType`]) have the same
//! objects, with a `CIDFontType2` descendant that has
//! `/CIDToGIDMap /Identity` right after its subtype, and the subset font in
//! a `FontFile2` stream without `/Length1` (`FontFile2` replaces
//! `FontFile3` in the descriptor):
//!
//! ```text
//! 11 0 obj << /Type /Font /Subtype /CIDFontType2 /CIDToGIDMap /Identity
//!             /BaseFont /SBRDKY+DejaVuSans /FontDescriptor 7 0 R /W 6 0 R
//!             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>
//! 6 0 obj  [ 17 [ 317.9 ] 20 [ 636.2 ] 43 [ 752 ] … ]
//! ```
//!
//! Whatever the font's units per em, the glyph space is in thousandths of
//! an em: the `Tf` size is the font size, and `/W` has the widths in
//! thousandths with one decimal, without a trailing `.0` (see
//! [`FontSpec::glyph_space_units`] and [`widths_array`]).
//!
//! Type 1 fonts (`FontFile`) are not embedded through [`write_font`].

use std::collections::{BTreeSet, HashMap};

use crate::Error;
use crate::md5::md5;
use crate::object::{ObjRef, write_hex16, write_name};
use crate::writer::{Deflating, PdfWriter};

/// How a font program is embedded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontKind {
    /// CFF outlines: `Type0` + `CIDFontType0` + `FontFile3 /CIDFontType0C`.
    CidCff,
    /// TrueType outlines: `Type0` + `CIDFontType2` + `FontFile2`.
    TrueType,
    /// Type 1 fonts: `Type1` + `FontFile` (not yet supported).
    Type1,
}

/// The font descriptor values (in glyph space units, 1/1000 em).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontDescriptor {
    /// `/Flags` (LuaTeX writes 4, "symbolic").
    pub flags: u32,
    /// `/FontBBox`: llx, lly, urx, ury.
    pub bbox: [i32; 4],
    /// `/ItalicAngle` in degrees.
    pub italic_angle: i32,
    /// `/Ascent`.
    pub ascent: i32,
    /// `/Descent` (negative).
    pub descent: i32,
    /// `/CapHeight`.
    pub cap_height: i32,
    /// `/XHeight`.
    pub x_height: i32,
    /// `/StemV`.
    pub stem_v: i32,
}

/// LuaTeX's `/ItalicAngle` from the `post` table's 16.16 fixed-point value:
/// rounded down (−9.46° → −10, −14.04° → −15).
pub fn italic_angle(post_italic_angle: i32) -> i32 {
    post_italic_angle.div_euclid(65536)
}

/// Per-glyph data needed by the backend.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct GlyphInfo {
    /// Advance width in tenths of a `/W` unit: of 1/1000 em for a font
    /// with 1000 units per em, of a font unit otherwise (see
    /// [`FontSpec::units_per_em`]).
    pub width10: i32,
    /// The advance width in `/W` units from the font's `hmtx` table. LuaTeX
    /// positions glyphs (`TJ` adjustments) with it rather than with the
    /// `/W` width: for Inter at 7.005pt, 60 "H" (`/W` 1522.1, advance 1522)
    /// need no adjustment.
    pub advance: i32,
    /// The Unicode text the glyph represents (several characters for a
    /// ligature, empty if unknown), for the `ToUnicode` CMap.
    pub unicode: String,
}

/// A font to embed: everything except the font program, which is
/// requested when the document is finished (after subsetting).
#[derive(Clone, Debug)]
pub struct FontSpec {
    /// How the font is embedded.
    pub kind: FontKind,
    /// The PostScript name without subset tag, e.g. `LMRoman10-Regular`.
    pub ps_name: String,
    /// Descriptor values.
    pub descriptor: FontDescriptor,
    /// Glyph data by CID (= glyph index of the original font).
    pub glyphs: HashMap<u16, GlyphInfo>,
    /// The font's units per em. For a value other than 1000, LuaTeX keeps
    /// the glyph space in font units: the embedded CFF has the
    /// `FontMatrix` `[0.001 0 0 0.001 0 0]`, the `Tf` size is scaled by
    /// 1000/`units_per_em`, and `/W` and `TJ` are in font units (see
    /// [`widths_array`]). TrueType fonts always use thousandths of an em
    /// ([`FontSpec::glyph_space_units`]).
    pub units_per_em: u16,
    /// Whether glyphs are positioned (`TJ` adjustments) with their `/W`
    /// widths rather than their `hmtx` advances: TrueType fonts, and
    /// fonts first used extended (observed).
    pub position_by_widths: bool,
    /// Whether the font is for vertical writing: its `Type0` font has
    /// the `Identity-V` encoding, and its glyphs advance downwards (see
    /// `Content::glyph_vertical`).
    pub vertical: bool,
}

impl FontSpec {
    /// The units per em of the PDF glyph space (`/W`, `TJ`): 1000 for
    /// TrueType fonts, the font's units per em otherwise.
    pub fn glyph_space_units(&self) -> u16 {
        match self.kind {
            FontKind::TrueType => 1000,
            _ => self.units_per_em,
        }
    }
}

/// The embedded font program, produced after subsetting.
#[derive(Clone, Debug, Default)]
pub struct FontProgram {
    /// The six-letter subset tag. `None` lets the backend derive one with
    /// [`subset_tag`].
    pub tag: Option<String>,
    /// The font program: for [`FontKind::CidCff`], a CID-keyed CFF (bare
    /// `CFF ` table data).
    pub data: Vec<u8>,
}

/// A deterministic six-letter subset tag derived from the font name and the
/// used CIDs (an MD5 digest mapped to `A`–`Z`).
///
/// This is not LuaTeX's algorithm, which is not known yet; it only provides
/// a stable default.
pub fn subset_tag(ps_name: &str, used: &BTreeSet<u16>) -> String {
    let mut data = ps_name.as_bytes().to_vec();
    for cid in used {
        data.extend_from_slice(&cid.to_be_bytes());
    }
    md5(&data)[..6]
        .iter()
        .map(|b| (b'A' + b % 26) as char)
        .collect()
}

/// The `/W` array for the used CIDs. Widths are integers for CFF fonts
/// with 1000 units per em and have one decimal for other CFF fonts
/// (`1412.9`, `1150.0`), as observed. TrueType fonts have one decimal
/// without a trailing `.0` (`317.9`, `752`).
pub fn widths_array(
    used: &BTreeSet<u16>,
    glyphs: &HashMap<u16, GlyphInfo>,
    kind: FontKind,
    units_per_em: u16,
) -> Vec<u8> {
    let mut out = b"[".to_vec();
    let mut prev: Option<u16> = None;
    for &cid in used {
        let w10 = glyphs.get(&cid).map_or(0, |g| g.width10);
        let sign = if w10 < 0 { "-" } else { "" };
        let a = w10.unsigned_abs();
        let w = if kind == FontKind::TrueType {
            if a.is_multiple_of(10) {
                format!("{sign}{}", a / 10)
            } else {
                format!("{sign}{}.{}", a / 10, a % 10)
            }
        } else if units_per_em == 1000 {
            crate::num::round_div(i128::from(w10), 10).to_string()
        } else {
            format!("{sign}{}.{}", a / 10, a % 10)
        };
        if prev.is_some_and(|p| p as u32 + 1 == cid as u32) {
            out.extend_from_slice(format!(" {w}").as_bytes());
        } else {
            if prev.is_some() {
                out.extend_from_slice(b" ]");
            }
            out.extend_from_slice(format!(" {cid} [ {w}").as_bytes());
        }
        prev = Some(cid);
    }
    if prev.is_some() {
        out.extend_from_slice(b" ]");
    }
    out.extend_from_slice(b" ]");
    out
}

/// The `CIDSet` bitmap of the used CIDs.
pub fn cid_set(used: &BTreeSet<u16>) -> Vec<u8> {
    let max = used.iter().next_back().copied().unwrap_or(0) as usize;
    let mut bits = vec![0u8; max / 8 + 1];
    for &cid in used {
        bits[cid as usize / 8] |= 0x80 >> (cid % 8);
    }
    bits
}

/// The `ToUnicode` CMap in LuaTeX's format. `name` is the tagged font name
/// (`NGANVV-LMRoman10-Regular`, with a hyphen after the tag).
pub fn to_unicode_cmap(
    name: &str,
    used: &BTreeSet<u16>,
    glyphs: &HashMap<u16, GlyphInfo>,
) -> Vec<u8> {
    let mut s = format!(
        "%!PS-Adobe-3.0 Resource-CMap\n\
         %%DocumentNeededResources: ProcSet (CIDInit)\n\
         %%IncludeResource: ProcSet (CIDInit)\n\
         %%BeginResource: CMap (TeX-{name}-0)\n\
         %%Title: (TeX-{name}-0 TeX {name} 0)\n\
         %%Version: 1.000\n\
         %%EndComments\n\
         /CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo\n\
         << /Registry (TeX)\n\
         /Ordering ({name})\n\
         /Supplement 0\n\
         >> def\n\
         /CMapName /TeX-Identity-{name} def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <0000> <FFFF>\n\
         endcodespacerange\n"
    )
    .into_bytes();
    let entries: Vec<(u16, &str)> = used
        .iter()
        .filter_map(|cid| {
            glyphs
                .get(cid)
                .filter(|g| !g.unicode.is_empty())
                .map(|g| (*cid, g.unicode.as_str()))
        })
        .collect();
    for chunk in entries.chunks(100) {
        s.extend_from_slice(format!("{} beginbfchar\n", chunk.len()).as_bytes());
        for (cid, text) in chunk {
            s.push(b'<');
            write_hex16(&mut s, *cid);
            s.extend_from_slice(b"> <");
            for unit in text.encode_utf16() {
                write_hex16(&mut s, unit);
            }
            s.extend_from_slice(b">\n");
        }
        s.extend_from_slice(b"endbfchar\n");
    }
    s.extend_from_slice(
        b"endcmap\n\
          CMapName currentdict /CMap defineresource pop\n\
          end\n\
          end\n\
          %%EndResource\n\
          %%EOF\n",
    );
    s
}

/// Writes all objects of a font except the `Type0` number allocation,
/// which happened at first use (`type0`). `compressed`: the data of
/// `program`, being compressed ([`PdfWriter::start_compressing`]).
pub(crate) fn write_font<W: std::io::Write>(
    w: &mut PdfWriter<W>,
    type0: ObjRef,
    spec: &FontSpec,
    used: &BTreeSet<u16>,
    program: &FontProgram,
    compressed: Option<Deflating>,
    omit_cidset: bool,
) -> Result<(), Error> {
    let truetype = match spec.kind {
        FontKind::CidCff => false,
        FontKind::TrueType => true,
        FontKind::Type1 => return Err(Error::Unsupported("Type 1 font embedding")),
    };
    let tag = match &program.tag {
        Some(t) => t.clone(),
        None => subset_tag(&spec.ps_name, used),
    };
    let base = format!("{tag}+{}", spec.ps_name);
    let mut base_name = Vec::new();
    write_name(&mut base_name, &base);

    let w_ref = w.alloc();
    w.write_object(
        w_ref,
        &widths_array(used, &spec.glyphs, spec.kind, spec.units_per_em),
    )?;
    let fd_ref = w.alloc();
    let cidset_ref = if omit_cidset { None } else { Some(w.alloc()) };
    let file_ref = w.alloc();
    if let Some(r) = cidset_ref {
        w.write_stream(r, b"", &cid_set(used), true)?;
    }
    let file_attr: &[u8] = if truetype {
        b""
    } else {
        b"/Subtype /CIDFontType0C"
    };
    match compressed {
        Some(d) => w.write_stream_compressed(file_ref, file_attr, &d.wait()?)?,
        None => w.write_stream(file_ref, file_attr, &program.data, true)?,
    }

    let d = &spec.descriptor;
    let mut fd = b"<< /Type /FontDescriptor /FontName ".to_vec();
    fd.extend_from_slice(&base_name);
    fd.extend_from_slice(
        format!(
            " /Flags {} /FontBBox [ {} {} {} {} ] /Ascent {} /CapHeight {} /Descent {} \
             /ItalicAngle {} /StemV {} /XHeight {} /FontFile{} {file_ref}",
            d.flags,
            d.bbox[0],
            d.bbox[1],
            d.bbox[2],
            d.bbox[3],
            d.ascent,
            d.cap_height,
            d.descent,
            d.italic_angle,
            d.stem_v,
            d.x_height,
            if truetype { 2 } else { 3 },
        )
        .as_bytes(),
    );
    if let Some(r) = cidset_ref {
        fd.extend_from_slice(format!(" /CIDSet {r}").as_bytes());
    }
    fd.extend_from_slice(b" >>");
    w.write_object(fd_ref, &fd)?;

    let tu_ref = w.alloc();
    let cmap_name = format!("{tag}-{}", spec.ps_name);
    w.write_stream(
        tu_ref,
        b"",
        &to_unicode_cmap(&cmap_name, used, &spec.glyphs),
        true,
    )?;

    let cid_ref = w.alloc();
    let mut t0 = if spec.vertical {
        b"<< /Type /Font /Subtype /Type0 /Encoding /Identity-V /BaseFont ".to_vec()
    } else {
        b"<< /Type /Font /Subtype /Type0 /Encoding /Identity-H /BaseFont ".to_vec()
    };
    t0.extend_from_slice(&base_name);
    t0.extend_from_slice(
        format!(" /DescendantFonts [ {cid_ref} ] /ToUnicode {tu_ref} >>").as_bytes(),
    );
    w.write_object(type0, &t0)?;

    let mut cf: Vec<u8> = if truetype {
        b"<< /Type /Font /Subtype /CIDFontType2 /CIDToGIDMap /Identity /BaseFont ".to_vec()
    } else {
        b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont ".to_vec()
    };
    cf.extend_from_slice(&base_name);
    cf.extend_from_slice(
        format!(
            " /FontDescriptor {fd_ref} /W {w_ref} /CIDSystemInfo << /Registry (Adobe) \
             /Ordering (Identity) /Supplement 0 >> >>"
        )
        .as_bytes(),
    );
    w.write_object(cid_ref, &cf)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m0_glyphs() -> (BTreeSet<u16>, HashMap<u16, GlyphInfo>) {
        let data: &[(u16, i32, &str)] = &[
            (0x2f, 556, "d"),
            (0x32, 444, "e"),
            (0x3e, 750, "H"),
            (0x48, 278, "l"),
            (0x51, 500, "o"),
            (0x52, 500, "1"),
            (0x60, 392, "r"),
            (0x71, 1028, "W"),
        ];
        let mut g = HashMap::new();
        for &(cid, width, u) in data {
            g.insert(
                cid,
                GlyphInfo {
                    width10: width * 10,
                    advance: width,
                    unicode: u.to_string(),
                },
            );
        }
        (data.iter().map(|d| d.0).collect(), g)
    }

    #[test]
    fn widths_like_luatex() {
        let (used, g) = m0_glyphs();
        assert_eq!(
            String::from_utf8(widths_array(&used, &g, FontKind::CidCff, 1000)).unwrap(),
            "[ 47 [ 556 ] 50 [ 444 ] 62 [ 750 ] 72 [ 278 ] 81 [ 500 500 ] 96 [ 392 ] 113 [ 1028 ] ]"
        );
        assert_eq!(
            widths_array(&BTreeSet::new(), &g, FontKind::CidCff, 1000),
            b"[ ]"
        );
        // Inter (2048 units per em), as written by LuaTeX.
        let mut g = HashMap::new();
        for (cid, width10) in [(2u16, 14129), (411, 13220), (459, 20181)] {
            g.insert(
                cid,
                GlyphInfo {
                    width10,
                    advance: width10 / 10,
                    unicode: String::new(),
                },
            );
        }
        let used = g.keys().copied().collect();
        assert_eq!(
            String::from_utf8(widths_array(&used, &g, FontKind::CidCff, 2048)).unwrap(),
            "[ 2 [ 1412.9 ] 411 [ 1322.0 ] 459 [ 2018.1 ] ]"
        );
        // TrueType: thousandths, one decimal, no trailing ".0" (DejaVu Sans).
        let mut g = HashMap::new();
        for (cid, width10) in [(17u16, 3179), (20, 6362), (43, 7520)] {
            g.insert(
                cid,
                GlyphInfo {
                    width10,
                    advance: width10 / 10,
                    unicode: String::new(),
                },
            );
        }
        let used = g.keys().copied().collect();
        assert_eq!(
            String::from_utf8(widths_array(&used, &g, FontKind::TrueType, 2048)).unwrap(),
            "[ 17 [ 317.9 ] 20 [ 636.2 ] 43 [ 752 ] ]"
        );
    }

    #[test]
    fn cidset_like_luatex() {
        let (used, _) = m0_glyphs();
        assert_eq!(
            cid_set(&used),
            [
                0, 0, 0, 0, 0, 0x01, 0x20, 0x02, 0x00, 0x80, 0x60, 0x00, 0x80, 0x00, 0x40
            ]
        );
    }

    #[test]
    fn tounicode_like_luatex() {
        let (used, g) = m0_glyphs();
        let cmap =
            String::from_utf8(to_unicode_cmap("NGANVV-LMRoman10-Regular", &used, &g)).unwrap();
        let expected = "%!PS-Adobe-3.0 Resource-CMap
%%DocumentNeededResources: ProcSet (CIDInit)
%%IncludeResource: ProcSet (CIDInit)
%%BeginResource: CMap (TeX-NGANVV-LMRoman10-Regular-0)
%%Title: (TeX-NGANVV-LMRoman10-Regular-0 TeX NGANVV-LMRoman10-Regular 0)
%%Version: 1.000
%%EndComments
/CIDInit /ProcSet findresource begin
12 dict begin
begincmap
/CIDSystemInfo
<< /Registry (TeX)
/Ordering (NGANVV-LMRoman10-Regular)
/Supplement 0
>> def
/CMapName /TeX-Identity-NGANVV-LMRoman10-Regular def
/CMapType 2 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
8 beginbfchar
<002F> <0064>
<0032> <0065>
<003E> <0048>
<0048> <006C>
<0051> <006F>
<0052> <0031>
<0060> <0072>
<0071> <0057>
endbfchar
endcmap
CMapName currentdict /CMap defineresource pop
end
end
%%EndResource
%%EOF
";
        assert_eq!(cmap, expected);
    }

    #[test]
    fn tounicode_ligatures_and_blocks() {
        let mut g = HashMap::new();
        let mut used = BTreeSet::new();
        for cid in 0..150u16 {
            used.insert(cid);
            g.insert(
                cid,
                GlyphInfo {
                    width10: 5000,
                    advance: 500,
                    unicode: "ffi".into(),
                },
            );
        }
        g.insert(
            149,
            GlyphInfo {
                width10: 5000,
                advance: 500,
                unicode: "\u{1D400}".into(),
            },
        );
        let cmap = String::from_utf8(to_unicode_cmap("X-Y", &used, &g)).unwrap();
        assert!(cmap.contains("100 beginbfchar\n<0000> <006600660069>\n"));
        assert!(cmap.contains("50 beginbfchar\n"));
        assert!(cmap.contains("<0095> <D835DC00>\n"));
    }

    #[test]
    fn italic_angles() {
        assert_eq!(italic_angle(0), 0);
        assert_eq!(italic_angle((-9.4626f64 * 65536.0) as i32), -10);
        assert_eq!(italic_angle((-14.0362f64 * 65536.0) as i32), -15);
        assert_eq!(italic_angle(-10 * 65536), -10);
    }

    #[test]
    fn tags_are_six_letters() {
        let (used, _) = m0_glyphs();
        let t = subset_tag("LMRoman10-Regular", &used);
        assert_eq!(t.len(), 6);
        assert!(t.bytes().all(|b| b.is_ascii_uppercase()));
        assert_eq!(t, subset_tag("LMRoman10-Regular", &used));
    }
}
