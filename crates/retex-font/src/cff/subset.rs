//! CFF subsetting for PDF embedding.
//!
//! LuaTeX embeds OpenType/CFF fonts as CID-keyed CFF (`FontFile3` with
//! subtype `CIDFontType0C`) under a `Type0` font with `Identity-H`
//! encoding. The subset written here is byte-for-byte the one LuaTeX
//! writes (checked against `tests/gate/m0.pdf` and further LuaTeX output for
//! Latin Modern, TeX Gyre and Noto CJK fonts), except for the subset tag:
//!
//! * The CID of a glyph is its glyph id for name-keyed fonts, and its
//!   original CID for CID-keyed fonts. Text is shown as two-byte CIDs, and
//!   `/W` and `ToUnicode` are keyed by them. Glyph 0 (`.notdef`) is always
//!   included, and the subset keeps the original glyph order.
//! * Subroutines are inlined: the subset has empty Global and local Subr
//!   INDEXes and the Private DICTs lose their `Subrs` entry.
//! * Name-keyed fonts: the Top DICT is `ROS` (`Adobe`, `Identity`, 0)
//!   followed by the original entries in their order (without `Private`,
//!   `Encoding`, `UniqueID` and `XUID`), then `CIDCount` (largest CID plus
//!   one), `FDArray` and `FDSelect`. The String INDEX holds the subset font
//!   name, the Top DICT strings in order, then `Adobe` and `Identity`. One
//!   Font DICT holds `FontName` and the original Private DICT.
//! * CID-keyed fonts keep their Top DICT, String INDEX and all Font DICTs
//!   (with the original FD indices in `FDSelect`); only offsets change.
//! * Layout: header (`01 00 04 04`), Name INDEX (subset name), Top DICT
//!   INDEX, String INDEX, empty Global Subr INDEX, charset (format 0),
//!   FDSelect (format 3), CharStrings, FDArray, Private DICTs. Offsets in
//!   the Top DICT use the 5-byte integer form; reals are rewritten as in
//!   [`super::dict::write_real`].
//! * A `FontMatrix` in the Top DICT keeps its place but becomes
//!   `[0.001 0 0 0.001 0 0]` (observed for fonts with 1024, 1200, 1792,
//!   2000, 2048 and 4096 units per em, whose matrices are the inverse of
//!   their units per em): the PDF backend scales the font size by
//!   1000/units per em instead, and gives widths in font units. The
//!   PDF/X conversion writes the font again with the matrix of its units
//!   per em ([`with_font_matrix`]).
//! * The font name is `TAG+PostScriptName` with a six-letter uppercase tag.
//!   LuaTeX's tag derivation is not reproduced; [`subset_tag`] derives one
//!   from a hash of the name and the glyph set. It does not affect
//!   rendering.

use super::charstring::subr_bias;
use super::dict::{Dict, Operand, op};
use super::{Cff, Index, PrivateDict, write_index};
use crate::Error;
use crate::work::Work;

/// A CID-keyed CFF subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CffSubset {
    /// The CFF data (the `FontFile3` stream content).
    pub data: Vec<u8>,
    /// The font name with its subset tag (`ABCDEF+LMRoman10-Regular`).
    pub font_name: String,
    /// The original glyph ids in the subset, sorted: subset glyph *i* is
    /// original glyph `glyphs[i]`.
    pub glyphs: Vec<u16>,
    /// The CID of each subset glyph (the code used in the PDF content
    /// stream, `/W` and `ToUnicode`).
    pub cids: Vec<u16>,
}

/// The CID that LuaTeX uses for glyph `gid` of `cff`: the glyph id for
/// name-keyed fonts, the charset's CID for CID-keyed fonts.
pub fn cid_for_glyph(cff: &Cff, gid: u16) -> u16 {
    if cff.is_cid {
        cff.charset.get(gid as usize).copied().unwrap_or(gid)
    } else {
        gid
    }
}

/// A six-letter subset tag derived from `name` and the glyph set.
pub fn subset_tag(name: &str, glyphs: &[u16]) -> String {
    // FNV-1a, 64 bit.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for b in name.bytes() {
        eat(b);
    }
    for g in glyphs {
        for b in g.to_be_bytes() {
            eat(b);
        }
    }
    let mut tag = String::with_capacity(6);
    for _ in 0..6 {
        tag.push(char::from(b'A' + (h % 26) as u8));
        h /= 26;
    }
    tag
}

struct Flattener<'a> {
    cff: &'a Cff,
    local: &'a Index,
    stack: Vec<f64>,
    nstems: usize,
    last_num: usize,
    out: Vec<u8>,
    work: &'a mut Work,
}

impl Flattener<'_> {
    /// Copies `code` to the output with subroutine calls inlined. Returns
    /// `true` when `endchar` was reached.
    fn run(&mut self, code: &[u8], depth: usize) -> Result<bool, Error> {
        if depth > 10 {
            return Err(Error::Malformed("charstring subroutine nesting too deep"));
        }
        self.work.charge(code.len())?;
        let mut i = 0;
        while i < code.len() {
            let b0 = code[i];
            let start = i;
            let (len, val) = match b0 {
                32..=246 => (1, Some(f64::from(i32::from(b0) - 139))),
                247..=250 => {
                    let b1 = i32::from(*code.get(i + 1).ok_or_else(crate::reader::truncated)?);
                    (2, Some(f64::from((i32::from(b0) - 247) * 256 + b1 + 108)))
                }
                251..=254 => {
                    let b1 = i32::from(*code.get(i + 1).ok_or_else(crate::reader::truncated)?);
                    (2, Some(f64::from(-(i32::from(b0) - 251) * 256 - b1 - 108)))
                }
                28 => {
                    let b = code
                        .get(i + 1..i + 3)
                        .ok_or_else(crate::reader::truncated)?;
                    (3, Some(f64::from(i16::from_be_bytes([b[0], b[1]]))))
                }
                255 => {
                    let b = code
                        .get(i + 1..i + 5)
                        .ok_or_else(crate::reader::truncated)?;
                    let v = i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                    (5, Some(f64::from(v) / 65536.0))
                }
                _ => (0, None),
            };
            if let Some(v) = val {
                self.last_num = self.out.len();
                self.out.extend_from_slice(&code[start..start + len]);
                self.stack.push(v);
                i += len;
                continue;
            }
            i += 1;
            match b0 {
                10 | 29 => {
                    let idx = self
                        .stack
                        .pop()
                        .ok_or(Error::Malformed("subroutine call without index"))?;
                    // Drop the index operand from the output.
                    self.out.truncate(self.last_num);
                    let subrs = if b0 == 10 {
                        self.local
                    } else {
                        &self.cff.global_subrs
                    };
                    let n = idx as i32 + subr_bias(subrs.len());
                    let sub = usize::try_from(n)
                        .ok()
                        .and_then(|n| subrs.get(&self.cff.data, n))
                        .ok_or(Error::Malformed("invalid subroutine number"))?;
                    // After the call, the last number written before it is
                    // no longer the top of the stack.
                    self.last_num = usize::MAX;
                    if self.run(sub, depth + 1)? {
                        return Ok(true);
                    }
                }
                11 => return Ok(false),
                14 => {
                    self.out.push(14);
                    return Ok(true);
                }
                1 | 3 | 18 | 23 => {
                    self.nstems += self.stack.len() / 2;
                    self.stack.clear();
                    self.out.push(b0);
                }
                19 | 20 => {
                    self.nstems += self.stack.len() / 2;
                    self.stack.clear();
                    self.out.push(b0);
                    let n = self.nstems.div_ceil(8);
                    let mask = code.get(i..i + n).ok_or_else(crate::reader::truncated)?;
                    self.out.extend_from_slice(mask);
                    i += n;
                }
                12 => {
                    let b1 = *code.get(i).ok_or_else(crate::reader::truncated)?;
                    i += 1;
                    if !(34..=37).contains(&b1) {
                        // Arithmetic and storage operators would require
                        // evaluating the stack.
                        return Err(Error::Unsupported("charstring arithmetic in subset"));
                    }
                    self.stack.clear();
                    self.out.extend_from_slice(&[12, b1]);
                }
                _ => {
                    self.stack.clear();
                    self.out.push(b0);
                }
            }
        }
        Ok(false)
    }
}

/// Inlines all subroutine calls of glyph `gid`'s charstring.
fn flatten_charstring(cff: &Cff, gid: u16, work: &mut Work) -> Result<Vec<u8>, Error> {
    let cs = cff
        .charstring(gid)
        .ok_or(Error::Malformed("no such glyph"))?;
    let private = cff.private_for(gid);
    let mut f = Flattener {
        cff,
        local: &private.subrs,
        stack: Vec::new(),
        nstems: 0,
        last_num: usize::MAX,
        out: Vec::with_capacity(cs.len() * 2),
        work,
    };
    let ended = f.run(cs, 0)?;
    if !ended {
        f.out.push(14);
    }
    Ok(f.out)
}

/// Strings of a CFF being written: standard strings are referenced by SID,
/// others are appended to the String INDEX.
#[derive(Default)]
struct Strings {
    custom: Vec<Vec<u8>>,
}

impl Strings {
    fn sid(&mut self, s: &[u8]) -> i32 {
        if let Some(i) = super::std_strings::STANDARD_STRINGS
            .iter()
            .position(|x| x.as_bytes() == s)
        {
            return i as i32;
        }
        if let Some(i) = self.custom.iter().position(|x| x == s) {
            return (391 + i) as i32;
        }
        self.custom.push(s.to_vec());
        (390 + self.custom.len()) as i32
    }
}

/// Private DICT entries that are copied (everything but `Subrs`).
/// The `FontMatrix` LuaTeX writes in place of the font's own: glyph space
/// units are 1/1000 of text space whatever the font's units per em (the
/// backend scales the `Tf` size instead).
fn unit_font_matrix() -> Vec<Operand> {
    let z = Operand::Int(0);
    vec![Operand::Real(0.001), z, z, Operand::Real(0.001), z, z]
}

fn private_without_subrs(p: &PrivateDict) -> Dict {
    let mut d = p.dict.clone();
    d.remove(op::SUBRS);
    d
}

/// Builds a CID-keyed CFF subset containing `glyphs` (original glyph
/// ids; `.notdef` is added) of `cff`. `postscript_name` is the base font
/// name; the result's name is prefixed by a subset tag.
pub fn subset_cid(cff: &Cff, postscript_name: &str, glyphs: &[u16]) -> Result<CffSubset, Error> {
    subset_cid_with_tag(cff, postscript_name, glyphs, None)
}

/// [`subset_cid`] with an explicit six-letter subset tag.
pub fn subset_cid_with_tag(
    cff: &Cff,
    postscript_name: &str,
    glyphs: &[u16],
    tag: Option<&str>,
) -> Result<CffSubset, Error> {
    let n = cff.num_glyphs();
    let mut gids: Vec<u16> = glyphs
        .iter()
        .copied()
        .filter(|&g| (g as usize) < n)
        .chain(std::iter::once(0))
        .collect();
    gids.sort_unstable();
    gids.dedup();
    let tag = match tag {
        Some(t) => t.to_string(),
        None => subset_tag(postscript_name, &gids),
    };
    let font_name = format!("{tag}+{postscript_name}");
    write_cid(cff, gids, font_name, None)
}

/// CID-keyed font `cff` written again whole, with `matrix` as the
/// `FontMatrix` of its Top DICT (put in place of the font's own, or
/// added after the other entries). The layout and the rest of the font
/// are as for a subset of all its glyphs under its own name.
///
/// The PDF/X conversion writes a font of 2048 units per em with the
/// matrix `[1/2048 0 0 1/2048 0 0]` in place of the
/// `[0.001 0 0 0.001 0 0]` of [`subset_cid`].
pub fn with_font_matrix(cff: &Cff, matrix: [f64; 6]) -> Result<Vec<u8>, Error> {
    if !cff.is_cid {
        return Err(Error::Unsupported(
            "name-keyed CFF in place of a CID-keyed one",
        ));
    }
    let n = u16::try_from(cff.num_glyphs()).map_err(|_| Error::Unsupported("huge CFF"))?;
    let m = matrix
        .iter()
        .map(|&v| {
            if v.fract() == 0.0 && v.abs() < 1e9 {
                Operand::Int(v as i32)
            } else {
                Operand::Real(v)
            }
        })
        .collect();
    Ok(write_cid(cff, (0..n).collect(), cff.name.clone(), Some(m))?.data)
}

/// The CID-keyed CFF of glyphs `gids` (sorted, with `.notdef`) of `cff`,
/// named `font_name`. `matrix`: the `FontMatrix` to write; `None` gives
/// LuaTeX's (an existing `FontMatrix` becomes `[0.001 0 0 0.001 0 0]`).
fn write_cid(
    cff: &Cff,
    gids: Vec<u16>,
    font_name: String,
    matrix: Option<Vec<Operand>>,
) -> Result<CffSubset, Error> {
    let font_matrix = || matrix.clone().unwrap_or_else(unit_font_matrix);

    // Charstrings, with subroutines inlined.
    let mut work = Work::font();
    let mut charstrings = Vec::with_capacity(gids.len());
    for &g in &gids {
        charstrings.push(flatten_charstring(cff, g, &mut work)?);
    }

    // FDSelect: CID-keyed fonts keep all their Font DICTs and the original
    // FD indices; name-keyed fonts get a single Font DICT.
    let fd_select: Vec<u8> = gids
        .iter()
        .map(|&g| {
            if cff.is_cid {
                cff.fd_select.get(g as usize).copied().unwrap_or(0)
            } else {
                0
            }
        })
        .collect();
    // The charset maps subset glyphs to CIDs: original glyph ids for
    // name-keyed fonts, the original CIDs for CID-keyed ones.
    let charset_cids: Vec<u16> = gids.iter().map(|&g| cid_for_glyph(cff, g)).collect();

    let mut strings = Strings::default();
    let mut top = Dict::default();
    let mut fds: Vec<(Dict, Dict)> = Vec::new();
    let offset_ops = [op::CHARSET, op::CHAR_STRINGS, op::FD_ARRAY, op::FD_SELECT];
    if cff.is_cid {
        // The Top DICT and the strings are kept; only offsets change.
        for i in 0..cff.strings.len() {
            strings
                .custom
                .push(cff.strings.get(&cff.data, i).unwrap_or(&[]).to_vec());
        }
        for (o, v) in &cff.top.entries {
            if *o == op::PRIVATE || *o == op::ENCODING {
                continue;
            }
            let v = if offset_ops.contains(o) {
                vec![Operand::Int(0)]
            } else if *o == op::FONT_MATRIX {
                font_matrix()
            } else {
                v.clone()
            };
            top.entries.push((*o, v));
        }
        if matrix.is_some() && top.get(op::FONT_MATRIX).is_none() {
            top.entries.push((op::FONT_MATRIX, font_matrix()));
        }
        for (d, p) in &cff.fd_array {
            let mut fd = d.clone();
            fd.set(op::PRIVATE, vec![Operand::Int(0), Operand::Int(0)]);
            fds.push((fd, private_without_subrs(p)));
        }
    } else {
        // The subset name is the first custom string, as in LuaTeX's
        // output; then the strings of the Top DICT, then the ROS strings.
        strings.custom.push(font_name.as_bytes().to_vec());
        let sid_ops = [
            op::VERSION,
            op::NOTICE,
            op::COPYRIGHT,
            op::FULL_NAME,
            op::FAMILY_NAME,
            op::WEIGHT,
            op::POSTSCRIPT,
            op::BASE_FONT_NAME,
        ];
        top.entries.push((op::ROS, Vec::new()));
        for (o, v) in &cff.top.entries {
            match *o {
                op::PRIVATE | op::ENCODING | op::UNIQUE_ID | op::XUID => continue,
                o if offset_ops.contains(&o) => top.entries.push((o, vec![Operand::Int(0)])),
                op::FONT_MATRIX => top.entries.push((op::FONT_MATRIX, font_matrix())),
                o if sid_ops.contains(&o) => {
                    if let Some(s) = v.first().and_then(|s| cff.string(s.as_i32() as u16)) {
                        let sid = strings.sid(s.as_bytes());
                        top.entries.push((o, vec![Operand::Int(sid)]));
                    }
                }
                o => top.entries.push((o, v.clone())),
            }
        }
        if top.get(op::CHARSET).is_none() {
            top.entries.push((op::CHARSET, vec![Operand::Int(0)]));
        }
        let ros = vec![
            Operand::Int(strings.sid(b"Adobe")),
            Operand::Int(strings.sid(b"Identity")),
            Operand::Int(0),
        ];
        top.set(op::ROS, ros);
        let max_cid = *gids.last().unwrap_or(&0);
        top.entries
            .push((op::CID_COUNT, vec![Operand::Int(i32::from(max_cid) + 1)]));
        top.entries.push((op::FD_ARRAY, vec![Operand::Int(0)]));
        top.entries.push((op::FD_SELECT, vec![Operand::Int(0)]));
        let mut fd = Dict::default();
        fd.entries.push((
            op::FONT_NAME,
            vec![Operand::Int(strings.sid(font_name.as_bytes()))],
        ));
        fd.entries
            .push((op::PRIVATE, vec![Operand::Int(0), Operand::Int(0)]));
        fds.push((fd, private_without_subrs(&cff.private)));
    }
    let fixed = offset_ops;

    // Layout: header, Name, Top, String, GSubr, charset, FDSelect,
    // CharStrings, FDArray, Private DICTs.
    let header = [1u8, 0, 4, 4];
    let name_index = {
        let mut v = Vec::new();
        write_index(&mut v, &[font_name.as_bytes()]);
        v
    };
    let mut top_bytes = Vec::new();
    top.write(&mut top_bytes, &fixed);
    let top_index_len = {
        let mut v = Vec::new();
        write_index(&mut v, &[&top_bytes]);
        v.len()
    };
    let string_index = {
        let refs: Vec<&[u8]> = strings.custom.iter().map(Vec::as_slice).collect();
        let mut v = Vec::new();
        write_index(&mut v, &refs);
        v
    };
    let gsubr_index = [0u8, 0];

    let mut charset = vec![0u8];
    for &c in &charset_cids[1..] {
        charset.extend_from_slice(&c.to_be_bytes());
    }
    let mut fdsel = vec![3u8];
    let mut ranges: Vec<(u16, u8)> = Vec::new();
    for (i, &fd) in fd_select.iter().enumerate() {
        if ranges.last().is_none_or(|r| r.1 != fd) {
            ranges.push((i as u16, fd));
        }
    }
    fdsel.extend_from_slice(&(ranges.len() as u16).to_be_bytes());
    for (first, fd) in &ranges {
        fdsel.extend_from_slice(&first.to_be_bytes());
        fdsel.push(*fd);
    }
    fdsel.extend_from_slice(&(gids.len() as u16).to_be_bytes());
    let cs_index = {
        let refs: Vec<&[u8]> = charstrings.iter().map(Vec::as_slice).collect();
        let mut v = Vec::new();
        write_index(&mut v, &refs);
        v
    };

    let base =
        header.len() + name_index.len() + top_index_len + string_index.len() + gsubr_index.len();
    let charset_off = base;
    let fdselect_off = charset_off + charset.len();
    let cs_off = fdselect_off + fdsel.len();
    let fdarray_off = cs_off + cs_index.len();

    // Private DICTs follow the FDArray; their sizes do not depend on
    // offsets, but the FDArray's size depends on the Private offsets, so
    // encode those with fixed width too.
    let private_bytes: Vec<Vec<u8>> = fds
        .iter()
        .map(|(_, p)| {
            let mut v = Vec::new();
            p.write(&mut v, &[]);
            v
        })
        .collect();
    let fd_bytes_len = |fds: &[(Dict, Dict)]| {
        let encoded: Vec<Vec<u8>> = fds
            .iter()
            .map(|(d, _)| {
                let mut v = Vec::new();
                d.write(&mut v, &[op::PRIVATE]);
                v
            })
            .collect();
        let refs: Vec<&[u8]> = encoded.iter().map(Vec::as_slice).collect();
        let mut v = Vec::new();
        write_index(&mut v, &refs);
        v.len()
    };
    let fdarray_len = fd_bytes_len(&fds);
    let mut priv_off = fdarray_off + fdarray_len;
    for (i, (fd, _)) in fds.iter_mut().enumerate() {
        let size = private_bytes[i].len();
        fd.set(
            op::PRIVATE,
            vec![
                Operand::Int(size as i32),
                Operand::Int(i32::try_from(priv_off).map_err(|_| Error::Unsupported("huge CFF"))?),
            ],
        );
        priv_off += size;
    }
    let fdarray = {
        let encoded: Vec<Vec<u8>> = fds
            .iter()
            .map(|(d, _)| {
                let mut v = Vec::new();
                d.write(&mut v, &[op::PRIVATE]);
                v
            })
            .collect();
        let refs: Vec<&[u8]> = encoded.iter().map(Vec::as_slice).collect();
        let mut v = Vec::new();
        write_index(&mut v, &refs);
        v
    };

    let to_i32 = |v: usize| i32::try_from(v).map_err(|_| Error::Unsupported("huge CFF"));
    top.set(op::CHARSET, vec![Operand::Int(to_i32(charset_off)?)]);
    top.set(op::CHAR_STRINGS, vec![Operand::Int(to_i32(cs_off)?)]);
    top.set(op::FD_ARRAY, vec![Operand::Int(to_i32(fdarray_off)?)]);
    top.set(op::FD_SELECT, vec![Operand::Int(to_i32(fdselect_off)?)]);
    let mut top_bytes = Vec::new();
    top.write(&mut top_bytes, &fixed);

    let mut out = Vec::with_capacity(priv_off);
    out.extend_from_slice(&header);
    out.extend_from_slice(&name_index);
    write_index(&mut out, &[&top_bytes]);
    out.extend_from_slice(&string_index);
    out.extend_from_slice(&gsubr_index);
    debug_assert_eq!(out.len(), charset_off);
    out.extend_from_slice(&charset);
    out.extend_from_slice(&fdsel);
    out.extend_from_slice(&cs_index);
    out.extend_from_slice(&fdarray);
    for p in &private_bytes {
        out.extend_from_slice(p);
    }
    Ok(CffSubset {
        data: out,
        font_name,
        glyphs: gids,
        cids: charset_cids,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_six_uppercase_letters() {
        let t = subset_tag("LMRoman10-Regular", &[0, 47, 50]);
        assert_eq!(t.len(), 6);
        assert!(t.bytes().all(|b| b.is_ascii_uppercase()));
        assert_ne!(t, subset_tag("LMRoman10-Regular", &[0, 47, 51]));
    }

    /// Subroutine k calls subroutine k + 1 twenty times, up to subroutine 9.
    #[test]
    fn nested_subroutines_are_limited() {
        let subrs: Vec<Vec<u8>> = (0..9u8).map(|k| [33 + k, 29].repeat(20)).collect();
        let subrs: Vec<&[u8]> = subrs.iter().map(Vec::as_slice).chain([&[11][..]]).collect();
        let mut data = Vec::new();
        write_index(&mut data, &subrs);
        let at = data.len();
        write_index(&mut data, &[&[32, 29, 14], &[32 + 7, 29, 14]]);
        let cff = Cff {
            global_subrs: Index::parse(&data, 0).unwrap(),
            charstrings: Index::parse(&data, at).unwrap(),
            data,
            name: String::new(),
            top: Dict::default(),
            strings: Index::default(),
            charset: Vec::new(),
            is_cid: false,
            private: PrivateDict::default(),
            fd_array: Vec::new(),
            fd_select: Vec::new(),
            control_boxes: Vec::new(),
        };
        let mut work = Work::glyph();
        assert_eq!(flatten_charstring(&cff, 1, &mut work).unwrap(), [14]);
        assert!(flatten_charstring(&cff, 0, &mut work).is_err());
    }
}
