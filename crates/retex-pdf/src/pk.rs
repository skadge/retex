//! Bitmap fonts: PK files (Metafont's packed rasters) and the Type 3
//! fonts LuaTeX draws them with.
//!
//! A TFM font without a Type 1 font in the map file is drawn from its PK
//! file at `\pdfvariable pkresolution` (made by `mktexpk` when missing).
//! Each character used becomes a glyph procedure painting the character's
//! raster as an image mask, as observed in LuaTeX's output:
//!
//! ```text
//! 70.83 0 2 0 69 57 d1
//! q
//! 66 0 0 57 2 0 cm
//! BI
//! /W 66
//! /H 57
//! /IM true
//! /BPC 1
//! /D [1 0]
//! ID <rows>
//! EI
//! Q
//! ```
//!
//! Glyph space is in pixels: the font matrix scales a pixel to `72/dpi`
//! big points at the font's size.
//!
//! The PK format: a preamble (`247`, `89`, a comment, the design size,
//! checksum and resolutions), then character packets, specials (`240` to
//! `244`) and no-ops (`246`) up to the postamble (`245`). A packet starts
//! with a flag byte: its high nybble is `dyn_f`, bit 3 the colour of the
//! first run, and its low three bits select the short, extended short or
//! long form of the header (packet length, counting the bytes after the
//! character code, which follows it; TFM width, escapement,
//! raster width and height, offsets of the reference point from the
//! upper-left pixel). The raster follows, either as plain bits
//! (`dyn_f` = 14) or as run lengths in packed nybbles, with repeated rows.

use std::collections::{BTreeSet, HashMap};

/// The raster of one character.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PkGlyph {
    /// Width in pixels.
    pub w: u32,
    /// Height in pixels.
    pub h: u32,
    /// Horizontal offset of the reference point from the left column
    /// (positive: the reference point is to the right of it).
    pub hoff: i32,
    /// Vertical offset of the reference point from the top row
    /// (positive: the reference point is below it).
    pub voff: i32,
    /// The rows, top first, each `(w + 7) / 8` bytes, most significant
    /// bit first, 1 for black.
    pub rows: Vec<u8>,
}

impl PkGlyph {
    /// The bounding box in pixels, as LuaTeX writes it: `[llx lly urx
    /// ury]` with one more column on the right.
    pub fn bbox(&self) -> [i32; 4] {
        let llx = -self.hoff;
        let lly = self.voff - self.h as i32 + 1;
        [llx, lly, llx + self.w as i32 + 1, lly + self.h as i32]
    }
}

/// A TeX font drawn from its PK file.
#[derive(Clone, Debug)]
pub struct Bitmap {
    /// The rasters.
    pub font: std::sync::Arc<PkFont>,
    /// Their resolution.
    pub dpi: u32,
    /// The resolution of the font's `/FontMatrix` and `/Widths`:
    /// `\pdfvariable pkresolution`, also when the rasters are at another
    /// one (a font scaled from its design size, read from a PK file at
    /// the scaled resolution). LuaTeX does so (observed: `ifsym10` at
    /// 24.88pt, rasters at 1493 dpi, is drawn with the matrix and the
    /// widths of 600 dpi, 2.49 times larger than its size).
    pub res: u32,
    /// The size of the TeX font in sp.
    pub size: i32,
    /// The PK file, as the log names it.
    pub file: String,
}

/// A parsed PK file.
#[derive(Clone, Debug, Default)]
pub struct PkFont {
    /// The characters (codes below 256).
    pub glyphs: HashMap<u8, PkGlyph>,
}

/// Reads PK data; `None` if it is not a PK file.
pub fn parse(data: &[u8]) -> Option<PkFont> {
    let mut r = Bytes { data, pos: 0 };
    if r.u8()? != 247 || r.u8()? != 89 {
        return None;
    }
    let k = r.u8()? as usize;
    r.skip(k + 16)?;
    let mut font = PkFont::default();
    loop {
        let flag = r.u8()?;
        match flag {
            240..=243 => {
                let n = r.uint(usize::from(flag - 239))? as usize;
                r.skip(n)?;
            }
            244 => r.skip(4)?,
            245 => break,
            246 => {}
            247..=255 => return None,
            _ => {
                let (code, glyph) = read_char(&mut r, flag)?;
                if let Ok(c) = u8::try_from(code) {
                    font.glyphs.insert(c, glyph);
                }
            }
        }
    }
    Some(font)
}

/// Reads the character packet that starts with `flag`.
fn read_char(r: &mut Bytes, flag: u8) -> Option<(u32, PkGlyph)> {
    let dyn_f = flag >> 4;
    let black = flag & 8 != 0;
    let (code, w, h, hoff, voff, end) = match flag & 7 {
        0..=3 => {
            let pl = (usize::from(flag & 3) << 8) + r.u8()? as usize;
            let code = r.u8()?;
            let start = r.pos;
            r.skip(3 + 1)?; // TFM width, escapement
            let w = r.u8()?;
            let h = r.u8()?;
            let hoff = r.u8()? as i8;
            let voff = r.u8()? as i8;
            (
                u32::from(code),
                u32::from(w),
                u32::from(h),
                i32::from(hoff),
                i32::from(voff),
                start + pl,
            )
        }
        4..=6 => {
            let pl = (usize::from(flag & 3) << 16) + r.uint(2)? as usize;
            let code = r.u8()?;
            let start = r.pos;
            r.skip(3 + 2)?;
            let w = r.uint(2)? as u32;
            let h = r.uint(2)? as u32;
            let hoff = r.uint(2)? as u16 as i16;
            let voff = r.uint(2)? as u16 as i16;
            (
                u32::from(code),
                w,
                h,
                i32::from(hoff),
                i32::from(voff),
                start + pl,
            )
        }
        _ => {
            let pl = r.uint(4)? as usize;
            let code = r.uint(4)? as u32;
            let start = r.pos;
            r.skip(4 + 4 + 4)?; // TFM width, dx, dy
            let w = r.uint(4)? as u32;
            let h = r.uint(4)? as u32;
            let hoff = r.uint(4)? as u32 as i32;
            let voff = r.uint(4)? as u32 as i32;
            (code, w, h, hoff, voff, start.checked_add(pl)?)
        }
    };
    // Rasters larger than any real character are refused.
    if w > 0x4000 || h > 0x4000 {
        return None;
    }
    let raster = r.data.get(r.pos..end.min(r.data.len()))?;
    let rows = if dyn_f == 14 {
        unpack_bits(raster, w, h)
    } else {
        unpack_runs(raster, dyn_f, black, w, h)?
    };
    r.pos = end;
    Some((
        code,
        PkGlyph {
            w,
            h,
            hoff,
            voff,
            rows,
        },
    ))
}

/// A raster stored as consecutive bits.
fn unpack_bits(raster: &[u8], w: u32, h: u32) -> Vec<u8> {
    let stride = w.div_ceil(8) as usize;
    let mut rows = vec![0u8; stride * h as usize];
    let mut bit = 0usize;
    for y in 0..h as usize {
        for x in 0..w as usize {
            let b = raster
                .get(bit / 8)
                .is_some_and(|&v| v & (0x80 >> (bit % 8)) != 0);
            if b {
                rows[y * stride + x / 8] |= 0x80 >> (x % 8);
            }
            bit += 1;
        }
    }
    rows
}

/// A raster stored as run lengths.
fn unpack_runs(raster: &[u8], dyn_f: u8, mut black: bool, w: u32, h: u32) -> Option<Vec<u8>> {
    let stride = w.div_ceil(8) as usize;
    let (w, h) = (w as usize, h as usize);
    let mut rows = vec![0u8; stride * h];
    let mut nyb = Nybbles {
        data: raster,
        pos: 0,
    };
    let mut row = vec![false; w];
    let (mut x, mut y) = (0usize, 0usize);
    let mut repeat = 0usize;
    while y < h {
        let (mut count, rep) = packed_num(&mut nyb, dyn_f)?;
        if let Some(n) = rep {
            repeat = n;
            continue;
        }
        while count > 0 && y < h {
            let n = count.min(w - x);
            for v in &mut row[x..x + n] {
                *v = black;
            }
            x += n;
            count -= n;
            if x == w {
                // The row is complete: store it, with its repeats.
                for _ in 0..=repeat {
                    if y >= h {
                        break;
                    }
                    for (i, &v) in row.iter().enumerate() {
                        if v {
                            rows[y * stride + i / 8] |= 0x80 >> (i % 8);
                        }
                    }
                    y += 1;
                }
                repeat = 0;
                x = 0;
            }
        }
        black = !black;
    }
    Some(rows)
}

/// A packed number: a run length, or (for nybbles 14 and 15) a repeat
/// count of the current row.
fn packed_num(nyb: &mut Nybbles, dyn_f: u8) -> Option<(usize, Option<usize>)> {
    let dyn_f = usize::from(dyn_f);
    let i = usize::from(nyb.next()?);
    let n = if i == 0 {
        let mut zeros = 0;
        let mut j = 0;
        while j == 0 {
            j = usize::from(nyb.next()?);
            zeros += 1;
            if zeros > 8 {
                return None;
            }
        }
        // As many more nybbles as there were zeros.
        for _ in 0..zeros {
            j = j * 16 + usize::from(nyb.next()?);
        }
        (j + (13 - dyn_f) * 16 + dyn_f).checked_sub(15)?
    } else if i <= dyn_f {
        i
    } else if i < 14 {
        (i - dyn_f - 1) * 16 + usize::from(nyb.next()?) + dyn_f + 1
    } else {
        let rep = if i == 14 {
            packed_num(nyb, dyn_f as u8)?.0
        } else {
            1
        };
        return Some((0, Some(rep)));
    };
    Some((n, None))
}

struct Nybbles<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Nybbles<'_> {
    fn next(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos / 2)?;
        let v = if self.pos.is_multiple_of(2) {
            b >> 4
        } else {
            b & 15
        };
        self.pos += 1;
        Some(v)
    }
}

struct Bytes<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bytes<'_> {
    fn u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn uint(&mut self, n: usize) -> Option<u64> {
        let mut v = 0u64;
        for _ in 0..n {
            v = (v << 8) | u64::from(self.u8()?);
        }
        Some(v)
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        let end = self.pos.checked_add(n)?;
        (end <= self.data.len()).then(|| self.pos = end)
    }
}

/// A number with at most two decimals, as LuaTeX writes Type 3 widths.
fn decimals2(v: f64) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}

/// The width of a character in pixels: `width` in tenths of thousandths
/// of an em of a font of `size` sp, at `dpi`.
pub fn pixel_width(width: i32, size: i32, dpi: u32) -> f64 {
    f64::from(width) / 10000.0 * f64::from(size) / 65536.0 * f64::from(dpi) / 72.27
}

/// The glyph procedure of a character `g` of width `wx` pixels.
pub fn char_proc(g: &PkGlyph, wx: f64) -> Vec<u8> {
    let [llx, lly, urx, ury] = g.bbox();
    let mut out = format!(
        "{} 0 {llx} {lly} {urx} {ury} d1\nq\n{} 0 0 {} {llx} {lly} cm\nBI\n/W {}\n/H {}\n\
         /IM true\n/BPC 1\n/D [1 0]\nID ",
        decimals2(wx),
        g.w,
        g.h,
        g.w,
        g.h
    )
    .into_bytes();
    out.extend_from_slice(&g.rows);
    out.extend_from_slice(b"\nEI\nQ\n");
    out
}

/// The `/Widths` array (pixels) of the characters `used`.
pub fn widths_array(used: &BTreeSet<u8>, width: impl Fn(u8) -> f64) -> Vec<u8> {
    let (Some(&first), Some(&last)) = (used.first(), used.last()) else {
        return b"[ ]".to_vec();
    };
    let mut s = String::from("[");
    for c in first..=last {
        if used.contains(&c) {
            s.push_str(&decimals2(width(c)));
        } else {
            s.push('0');
        }
        s.push(' ');
    }
    s.push_str(" ]");
    s.into_bytes()
}

/// The encoding of a Type 3 font: glyph `a<code>` for each code used.
pub fn encoding_dict(used: &BTreeSet<u8>) -> Vec<u8> {
    let mut s = String::from("<< /Type /Encoding /Differences [ ");
    let mut prev: Option<u8> = None;
    for &c in used {
        match prev {
            Some(p) if p.checked_add(1) == Some(c) => {}
            Some(p) => {
                s.push_str(&format!("{} /.notdef {c} ", u16::from(p) + 1));
            }
            None => s.push_str(&format!("{c} ")),
        }
        s.push_str(&format!("/a{c} "));
        prev = Some(c);
    }
    s.push_str("] >>");
    s.into_bytes()
}

/// The scale of the font matrix of a bitmap font of `size` sp drawn at
/// `dpi` (pixels to text space units), as written: 5 decimals.
pub fn font_scale(size: i32, dpi: u32) -> f64 {
    let size_bp = f64::from(size) / 65536.0 * 72.0 / 72.27;
    let scale = 72.0 / f64::from(dpi.max(1)) / size_bp;
    format!("{scale:.5}").parse().unwrap_or(scale)
}

/// The width in pixels of a character `width` sp wide in a bitmap font of
/// `size` sp drawn at `dpi`: its width in text space divided by the scale
/// of the font matrix as written, so that the advance is the TeX width
/// (observed in pdfTeX: bbm10's `2`, 602.78 thousandths of an em with a
/// matrix of 0.01204, is 50.06 pixels where 600 dpi gives 50.04).
pub fn tex_pixel_width(width: i32, size: i32, dpi: u32) -> f64 {
    f64::from(width) / f64::from(size.max(1)) / font_scale(size, dpi)
}

/// The font dictionary of a Type 3 font: resource name `name`, its
/// glyphs' bounding box, `size` in sp, `dpi`, and its parts.
#[allow(clippy::too_many_arguments)]
pub fn font_dict(
    name: &str,
    bbox: [i32; 4],
    size: i32,
    dpi: u32,
    used: &BTreeSet<u8>,
    widths: crate::ObjRef,
    encoding: crate::ObjRef,
    procs: crate::ObjRef,
) -> Vec<u8> {
    let m = format!("{:.5}", font_scale(size, dpi));
    format!(
        "<< /Type /Font /Subtype /Type3 /Name /{name} /FontBBox [ {} {} {} {} ] \
         /Resources << /ProcSet [ /PDF /ImageB ] >> /FontMatrix [{m} 0 0 {m} 0 0 ] \
         /FirstChar {} /LastChar {} /Widths {widths} /Encoding {encoding} /CharProcs {procs} >>",
        bbox[0],
        bbox[1],
        bbox[2],
        bbox[3],
        used.first().copied().unwrap_or(0),
        used.last().copied().unwrap_or(0),
    )
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PK file with one character, given as its packet.
    fn pk(packet: &[u8]) -> Vec<u8> {
        let mut d = vec![247, 89, 0];
        d.extend_from_slice(&[0; 16]);
        d.extend_from_slice(packet);
        d.push(245);
        d
    }

    #[test]
    fn bitmap_raster() {
        // dyn_f 14, short form: code 65, 3 x 2 pixels, bits 101 011.
        let p = pk(&[0xe0, 9, 65, 0, 0, 0, 3, 3, 2, 0xff, 1, 0b1010_1100]);
        let f = parse(&p).unwrap();
        let g = &f.glyphs[&65];
        assert_eq!((g.w, g.h, g.hoff, g.voff), (3, 2, -1, 1));
        assert_eq!(g.rows, [0b1010_0000, 0b0110_0000]);
        assert_eq!(g.bbox(), [1, 0, 5, 2]);
    }

    #[test]
    fn run_length_raster() {
        // dyn_f 1, starting white: rows 0000, 0110, 0110 are the runs
        // 5 (white), 2, 2, 2 and 1. With dyn_f 1, a nybble up to 1 is its
        // value, and 2 to 13 start a two-nybble number
        // (i - 2) * 16 + next + 2.
        let nybbles: [u8; 10] = [2, 3, 2, 0, 2, 0, 2, 0, 1, 0];
        let mut raster = Vec::new();
        for pair in nybbles.chunks(2) {
            raster.push((pair[0] << 4) | pair[1]);
        }
        let mut packet = vec![0x10, 0, 66, 0, 0, 0, 4, 4, 3, 0, 2];
        packet.extend_from_slice(&raster);
        packet[1] = (packet.len() - 3) as u8;
        let f = parse(&pk(&packet)).unwrap();
        let g = &f.glyphs[&66];
        assert_eq!(g.rows, [0, 0b0110_0000, 0b0110_0000]);
    }

    #[test]
    fn dictionaries() {
        let used: BTreeSet<u8> = [78, 82].into_iter().collect();
        assert_eq!(
            String::from_utf8(encoding_dict(&used)).unwrap(),
            "<< /Type /Encoding /Differences [ 78 /a78 79 /.notdef 82 /a82 ] >>"
        );
        assert_eq!(
            String::from_utf8(widths_array(&used, |c| if c == 78 { 70.83 } else { 69.68 }))
                .unwrap(),
            "[70.83 0 0 0 69.68  ]"
        );
    }
}
