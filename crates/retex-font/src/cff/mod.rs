//! The Compact Font Format (`CFF ` table), as specified in Adobe Technical
//! Note #5176 ("The Compact Font Format Specification") and #5177 ("The
//! Type 2 Charstring Format").
//!
//! A CFF font set consists of a header, the Name INDEX, the Top DICT INDEX,
//! the String INDEX and the Global Subr INDEX, followed by data that the Top
//! DICT points to: the charset, the CharStrings INDEX, the Private DICT
//! (with its local Subrs) and, for CID-keyed fonts, the FDArray (one Font
//! DICT with its own Private DICT per font group) and FDSelect (the group
//! of each glyph).

pub mod charstring;
pub mod dict;
pub mod std_strings;
pub mod subset;

use std::ops::Range;

use crate::Error;
use crate::reader::Reader;
pub use dict::{Dict, Operand, op};

/// A parsed CFF INDEX: the byte ranges of its objects within the data
/// it was parsed from.
#[derive(Debug, Clone, Default)]
pub struct Index {
    /// Object ranges, absolute in the CFF data.
    pub items: Vec<Range<usize>>,
    /// The byte offset just past the INDEX.
    pub end: usize,
}

impl Index {
    /// Parses an INDEX starting at `offset` of `data`.
    pub fn parse(data: &[u8], offset: usize) -> Result<Index, Error> {
        let mut r = Reader::at(data, offset)?;
        let count = r.u16()? as usize;
        Self::parse_objects(data, r, count)
    }

    /// Parses an INDEX of a `CFF2` table, whose count has 32 bits.
    pub fn parse_cff2(data: &[u8], offset: usize) -> Result<Index, Error> {
        let mut r = Reader::at(data, offset)?;
        let count = r.u32()? as usize;
        crate::reader::charge(count)?;
        Self::parse_objects(data, r, count)
    }

    /// Parses the rest of an INDEX of `count` objects, which `r` is at.
    fn parse_objects(data: &[u8], mut r: Reader, count: usize) -> Result<Index, Error> {
        if count == 0 {
            return Ok(Index {
                items: Vec::new(),
                end: r.pos(),
            });
        }
        // Every object has an offset of at least one byte.
        if count >= data.len() {
            return Err(Error::Truncated);
        }
        let off_size = r.u8()?;
        let base = r.pos() + (count + 1) * off_size as usize - 1;
        let mut items = Vec::with_capacity(count);
        let mut prev = r.offset(off_size)? as usize;
        for _ in 0..count {
            let next = r.offset(off_size)? as usize;
            if next < prev {
                return Err(Error::Malformed("decreasing INDEX offsets"));
            }
            items.push(base + prev..base + next);
            prev = next;
        }
        let end = base + prev;
        if end > data.len() {
            return Err(Error::Truncated);
        }
        Ok(Index { items, end })
    }

    /// The number of objects.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the INDEX is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The bytes of object `i`.
    pub fn get<'a>(&self, data: &'a [u8], i: usize) -> Option<&'a [u8]> {
        self.items.get(i).and_then(|r| data.get(r.clone()))
    }

    /// The bytes of all objects.
    pub fn objects<'a>(&self, data: &'a [u8]) -> Vec<&'a [u8]> {
        self.items
            .iter()
            .map(|r| data.get(r.clone()).unwrap_or(&[]))
            .collect()
    }
}

/// Serializes an INDEX of the given objects.
pub fn write_index(out: &mut Vec<u8>, objects: &[&[u8]]) {
    out.extend_from_slice(&(objects.len() as u16).to_be_bytes());
    if objects.is_empty() {
        return;
    }
    let total: usize = objects.iter().map(|o| o.len()).sum::<usize>() + 1;
    let off_size: u8 = match total {
        0..=0xff => 1,
        0x100..=0xffff => 2,
        0x10000..=0xff_ffff => 3,
        _ => 4,
    };
    out.push(off_size);
    let mut off = 1usize;
    let put = |out: &mut Vec<u8>, v: usize| {
        let b = (v as u32).to_be_bytes();
        out.extend_from_slice(&b[4 - off_size as usize..]);
    };
    put(out, off);
    for o in objects {
        off += o.len();
        put(out, off);
    }
    for o in objects {
        out.extend_from_slice(o);
    }
}

/// A Private DICT together with its local subroutines.
#[derive(Debug, Clone, Default)]
pub struct PrivateDict {
    /// The Private DICT.
    pub dict: Dict,
    /// The local Subrs INDEX (absolute ranges in the CFF data).
    pub subrs: Index,
    /// `defaultWidthX`.
    pub default_width_x: f64,
    /// `nominalWidthX`.
    pub nominal_width_x: f64,
}

impl PrivateDict {
    fn parse(data: &[u8], operands: Option<&[Operand]>) -> Result<PrivateDict, Error> {
        let Some([size, offset]) = operands else {
            return Ok(PrivateDict::default());
        };
        let (size, offset) = (size.as_i32(), offset.as_i32());
        if size < 0 || offset < 0 {
            return Err(Error::Malformed("negative Private DICT offset"));
        }
        let (size, offset) = (size as usize, offset as usize);
        let bytes = data
            .get(offset..offset + size)
            .ok_or(Error::Malformed("Private DICT out of range"))?;
        let dict = Dict::parse(bytes)?;
        let subrs = match dict.int(op::SUBRS) {
            Some(o) if o > 0 => Index::parse(data, offset + o as usize)?,
            _ => Index::default(),
        };
        Ok(PrivateDict {
            default_width_x: dict.num(op::DEFAULT_WIDTH_X).unwrap_or(0.0),
            nominal_width_x: dict.num(op::NOMINAL_WIDTH_X).unwrap_or(0.0),
            dict,
            subrs,
        })
    }
}

/// A parsed CFF font (the first font of the font set).
#[derive(Debug, Clone)]
pub struct Cff {
    /// The raw CFF table.
    pub data: Vec<u8>,
    /// The PostScript name from the Name INDEX.
    pub name: String,
    /// The Top DICT.
    pub top: Dict,
    /// The String INDEX.
    pub strings: Index,
    /// The Global Subr INDEX.
    pub global_subrs: Index,
    /// The CharStrings INDEX (one charstring per glyph).
    pub charstrings: Index,
    /// The charset: the SID (name-keyed fonts) or CID (CID-keyed fonts) of
    /// each glyph.
    pub charset: Vec<u16>,
    /// Whether the font is CID-keyed (has `ROS`).
    pub is_cid: bool,
    /// The Private DICT (name-keyed fonts).
    pub private: PrivateDict,
    /// The Font DICTs and their Private DICTs (CID-keyed fonts).
    pub fd_array: Vec<(Dict, PrivateDict)>,
    /// The font DICT index of each glyph (CID-keyed fonts).
    pub fd_select: Vec<u8>,
    /// Control boxes computed so far (see [`Cff::cached_control_box`]),
    /// shared by all sizes of the font.
    control_boxes: Vec<std::sync::OnceLock<Option<[f64; 4]>>>,
}

impl Cff {
    /// Parses a CFF table.
    pub fn parse(data: &[u8]) -> Result<Cff, Error> {
        let mut r = Reader::new(data);
        let major = r.u8()?;
        if major != 1 {
            return Err(Error::Unsupported("CFF version other than 1"));
        }
        let _minor = r.u8()?;
        let hdr_size = r.u8()?;
        let names = Index::parse(data, hdr_size as usize)?;
        let tops = Index::parse(data, names.end)?;
        let strings = Index::parse(data, tops.end)?;
        let global_subrs = Index::parse(data, strings.end)?;
        let name = names
            .get(data, 0)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();
        let top = Dict::parse(tops.get(data, 0).ok_or(Error::Malformed("no Top DICT"))?)?;
        if top.int(op::CHARSTRING_TYPE).unwrap_or(2) != 2 {
            return Err(Error::Unsupported("charstring type other than 2"));
        }
        let cs_off = top
            .int(op::CHAR_STRINGS)
            .ok_or(Error::Malformed("no CharStrings"))?;
        let charstrings =
            Index::parse(data, usize::try_from(cs_off).map_err(|_| Error::Truncated)?)?;
        let n = charstrings.len();
        let charset = parse_charset(data, top.int(op::CHARSET).unwrap_or(0), n)?;
        let is_cid = top.get(op::ROS).is_some();
        let mut fd_array = Vec::new();
        let mut fd_select = Vec::new();
        let mut private = PrivateDict::default();
        if is_cid {
            let fda = top
                .int(op::FD_ARRAY)
                .ok_or(Error::Malformed("CID font without FDArray"))?;
            let fdi = Index::parse(data, usize::try_from(fda).map_err(|_| Error::Truncated)?)?;
            for i in 0..fdi.len() {
                let d = Dict::parse(fdi.get(data, i).unwrap_or(&[]))?;
                let p = PrivateDict::parse(data, d.get(op::PRIVATE))?;
                fd_array.push((d, p));
            }
            let fds = top
                .int(op::FD_SELECT)
                .ok_or(Error::Malformed("CID font without FDSelect"))?;
            let fds = usize::try_from(fds).map_err(|_| Error::Truncated)?;
            for fd in parse_fd_select(data, fds, n)? {
                match u8::try_from(fd) {
                    Ok(f) if usize::from(f) < fd_array.len() => fd_select.push(f),
                    _ => return Err(Error::Malformed("FDSelect index out of range")),
                }
            }
        } else {
            private = PrivateDict::parse(data, top.get(op::PRIVATE))?;
        }
        Ok(Cff {
            data: data.to_vec(),
            name,
            top,
            strings,
            global_subrs,
            charstrings,
            charset,
            is_cid,
            private,
            fd_array,
            fd_select,
            control_boxes: (0..n).map(|_| std::sync::OnceLock::new()).collect(),
        })
    }

    /// The number of glyphs.
    pub fn num_glyphs(&self) -> usize {
        self.charstrings.len()
    }

    /// Resolves a string id.
    pub fn string(&self, sid: u16) -> Option<&str> {
        let sid = sid as usize;
        if sid < std_strings::STANDARD_STRINGS.len() {
            return Some(std_strings::STANDARD_STRINGS[sid]);
        }
        let b = self
            .strings
            .get(&self.data, sid - std_strings::STANDARD_STRINGS.len())?;
        std::str::from_utf8(b).ok()
    }

    /// The glyph name of glyph `gid` (name-keyed fonts only).
    pub fn glyph_name(&self, gid: u16) -> Option<&str> {
        if self.is_cid {
            return None;
        }
        self.string(*self.charset.get(gid as usize)?)
    }

    /// The glyph names of the font's own encoding, by code (name-keyed
    /// fonts only; `None` for the predefined Expert encoding, or if it
    /// cannot be read).
    pub fn encoding(&self) -> Option<Vec<Option<String>>> {
        if self.is_cid {
            return None;
        }
        let offset = match self.top.int(op::ENCODING).unwrap_or(0) {
            0 => {
                let name = |c| crate::type1::standard_encoding_name(c).map(str::to_owned);
                return Some((0..256).map(name).collect());
            }
            1 => return None,
            o => usize::try_from(o).ok()?,
        };
        let mut out = vec![None; 256];
        let mut r = Reader::at(&self.data, offset).ok()?;
        let format = r.u8().ok()?;
        // Glyphs in order, from the one after .notdef.
        let mut gid = 1u16;
        for _ in 0..r.u8().ok()? {
            let first = r.u8().ok()?;
            let left = match format & 0x7f {
                0 => 0,
                1 => r.u8().ok()?,
                _ => return None,
            };
            for code in usize::from(first)..=usize::from(first) + usize::from(left) {
                if let Some(slot) = out.get_mut(code) {
                    *slot = self.glyph_name(gid).map(str::to_owned);
                }
                gid = gid.checked_add(1)?;
            }
        }
        // The supplement: more codes, by name.
        if format & 0x80 != 0 {
            for _ in 0..r.u8().ok()? {
                let code = r.u8().ok()?;
                out[usize::from(code)] = self.string(r.u16().ok()?).map(str::to_owned);
            }
        }
        Some(out)
    }

    /// The Private DICT that applies to glyph `gid`.
    pub fn private_for(&self, gid: u16) -> &PrivateDict {
        if self.is_cid {
            let fd = self.fd_select.get(gid as usize).copied().unwrap_or(0) as usize;
            if let Some((_, p)) = self.fd_array.get(fd) {
                return p;
            }
        }
        &self.private
    }

    /// The charstring of glyph `gid`.
    pub fn charstring(&self, gid: u16) -> Option<&[u8]> {
        self.charstrings.get(&self.data, gid as usize)
    }

    /// The `FontMatrix` (default `[0.001 0 0 0.001 0 0]`).
    pub fn font_matrix(&self) -> [f64; 6] {
        match self.top.get(op::FONT_MATRIX) {
            Some(v) if v.len() == 6 => {
                let mut m = [0.0; 6];
                for (d, s) in m.iter_mut().zip(v) {
                    *d = s.as_f64();
                }
                m
            }
            _ => [0.001, 0.0, 0.0, 0.001, 0.0, 0.0],
        }
    }

    /// Interprets the charstring of `gid`, sending its outline to `sink`.
    /// Returns the advance width encoded in the charstring.
    pub fn outline(&self, gid: u16, sink: &mut dyn charstring::OutlineSink) -> Result<f64, Error> {
        let cs = self
            .charstring(gid)
            .ok_or(Error::Malformed("no such glyph"))?;
        let p = self.private_for(gid);
        let ctx = charstring::Context {
            data: &self.data,
            global_subrs: &self.global_subrs,
            local_subrs: &p.subrs,
            default_width_x: p.default_width_x,
            nominal_width_x: p.nominal_width_x,
            standard_glyph: &|code| {
                let name = crate::type1::standard_encoding_name(code)?;
                let gid =
                    (0..self.num_glyphs() as u16).find(|&g| self.glyph_name(g) == Some(name))?;
                self.charstring(gid)
            },
        };
        charstring::interpret(&ctx, cs, sink)
    }

    /// The control box of glyph `gid` (see [`charstring::BBoxes`]).
    pub fn control_box(&self, gid: u16) -> Result<Option<[f64; 4]>, Error> {
        let mut b = charstring::ControlBox::default();
        self.outline(gid, &mut b)?;
        Ok(b.get())
    }

    /// [`control_box`](Self::control_box), computed once per glyph; a
    /// charstring that cannot be interpreted counts as empty.
    pub fn cached_control_box(&self, gid: u16) -> Option<[f64; 4]> {
        match self.control_boxes.get(usize::from(gid)) {
            Some(cell) => *cell.get_or_init(|| self.control_box(gid).ok().flatten()),
            None => self.control_box(gid).ok().flatten(),
        }
    }

    /// The control box and the exact bounding box of glyph `gid` (see
    /// [`charstring::BBoxes`]).
    pub fn bboxes(&self, gid: u16) -> Result<charstring::BBoxes, Error> {
        let mut b = charstring::BBoxes::default();
        self.outline(gid, &mut b)?;
        Ok(b)
    }
}

fn parse_charset(data: &[u8], offset: i32, n: usize) -> Result<Vec<u16>, Error> {
    let mut out = Vec::with_capacity(n);
    out.push(0u16);
    match offset {
        0 => {
            // ISOAdobe: SIDs 0..=228 in order.
            out.extend((1..n).map(|i| i.min(228) as u16));
            return Ok(out);
        }
        1 | 2 => return Err(Error::Unsupported("predefined Expert charsets")),
        _ => {}
    }
    let mut r = Reader::at(data, usize::try_from(offset).map_err(|_| Error::Truncated)?)?;
    let format = r.u8()?;
    match format {
        0 => {
            while out.len() < n {
                out.push(r.u16()?);
            }
        }
        1 | 2 => {
            while out.len() < n {
                let first = r.u16()?;
                let left = if format == 1 {
                    u32::from(r.u8()?)
                } else {
                    u32::from(r.u16()?)
                };
                for k in 0..=left {
                    if out.len() >= n {
                        break;
                    }
                    out.push((u32::from(first) + k) as u16);
                }
            }
        }
        _ => return Err(Error::Malformed("unknown charset format")),
    }
    Ok(out)
}

/// The Font DICT of each of the `n` glyphs, from the FDSelect at `offset`
/// (format 4 is that of `CFF2`).
pub(crate) fn parse_fd_select(data: &[u8], offset: usize, n: usize) -> Result<Vec<u16>, Error> {
    let mut r = Reader::at(data, offset)?;
    let format = r.u8()?;
    let mut out = vec![0u16; n];
    match format {
        0 => {
            for v in out.iter_mut() {
                *v = u16::from(r.u8()?);
            }
        }
        3 | 4 => {
            let wide = format == 4;
            // The glyph indices and counts of format 4 have 32 bits, its
            // Font DICT indices 16.
            let glyph = |r: &mut Reader| {
                if wide {
                    r.u32()
                } else {
                    r.u16().map(u32::from)
                }
            };
            let ranges = glyph(&mut r)?;
            crate::reader::charge(ranges as usize)?;
            let mut first = glyph(&mut r)? as usize;
            for _ in 0..ranges {
                let fd = if wide { r.u16()? } else { u16::from(r.u8()?) };
                let next = glyph(&mut r)? as usize;
                for v in out.iter_mut().take(next.min(n)).skip(first) {
                    *v = fd;
                }
                first = next;
            }
        }
        _ => return Err(Error::Malformed("unknown FDSelect format")),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font of three empty glyphs (`.notdef`, `space`, `exclam`: the
    /// charset is the predefined one) with the encoding `data`.
    fn font(data: &[u8]) -> Cff {
        let build = |encoding: usize, glyphs: usize| {
            let mut out = vec![1, 0, 4, 4];
            write_index(&mut out, &[b"F"]);
            let mut top = Vec::new();
            dict::write_int5(&mut top, encoding as i32);
            top.push(op::ENCODING as u8);
            dict::write_int5(&mut top, glyphs as i32);
            top.push(op::CHAR_STRINGS as u8);
            write_index(&mut out, &[&top]);
            write_index(&mut out, &[]);
            write_index(&mut out, &[]);
            let at = out.len();
            out.extend(data);
            let glyphs = out.len();
            write_index(&mut out, &[&[14], &[14], &[14]]);
            (out, at, glyphs)
        };
        // (The offsets do not change the dictionary's size.)
        let (_, encoding, glyphs) = build(0, 0);
        Cff::parse(&build(encoding, glyphs).0).unwrap()
    }

    #[test]
    fn own_encodings() {
        let codes = |data: &[u8]| -> Vec<(usize, String)> {
            let e = font(data).encoding().unwrap();
            e.into_iter()
                .enumerate()
                .filter_map(|(c, n)| Some((c, n?)))
                .collect()
        };
        let named = |c: usize, n: &str| (c, n.to_owned());
        let both = [named(65, "space"), named(66, "exclam")];
        // Codes, a range of codes, codes and a supplement (string 2 is
        // `exclam`).
        assert_eq!(codes(&[0, 2, 65, 66]), both);
        assert_eq!(codes(&[1, 1, 65, 1]), both);
        assert_eq!(codes(&[0x80, 1, 65, 1, 66, 0, 2]), both);
        // Cut short.
        assert!(font(&[1, 200]).encoding().is_none_or(|e| e.len() == 256));
    }
}
