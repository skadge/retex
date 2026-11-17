//! Instances of CFF2 outlines, as CFF (version 1) fonts.
//!
//! A variable OpenType font with PostScript outlines keeps them in a
//! `CFF2` table: charstrings without widths or `endchar`, whose operands
//! may be blends of a default value and deltas per region of the item
//! variation store. [`to_cff`] evaluates the blends at a location and
//! writes the outlines as a CID-keyed CFF table (`ROS` Adobe-Identity-0,
//! CID = glyph id), the form LuaTeX embeds an instance of such a font in
//! (observed: Cantarell VF at weight 700, `FontFile3` of subtype
//! `CIDFontType0C`):
//!
//! * subroutines are inlined and the hints kept;
//! * every operand is rounded on its own, halves away from zero, so that
//!   the errors add up along the outline (observed: Cantarell's `A` at
//!   weight 700 starts at -3.5, written -4, and its second point, 157,
//!   is reached by a step of 160.5, written 161);
//! * the Private DICT is empty (no blue zones or stems; observed).
//!
//! Written from the CFF2 specification (OpenType 1.8, "CFF2 - Compact
//! Font Format (CFF) Version 2") and the Type 2 charstring format
//! (Adobe Technical Note #5177).

use crate::Error;
use crate::cff::dict::{op, write_int5};
use crate::cff::write_index;
use crate::reader::Reader;
use crate::variations::ItemVariationStore;

/// A DICT of CFF2: operators with their operands (blends left as they
/// are: only offsets and `vsindex` are read here).
fn parse_dict(data: &[u8]) -> Result<Vec<(u16, Vec<f64>)>, Error> {
    let mut out = Vec::new();
    let mut operands = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i];
        match b0 {
            12 => {
                let b1 = *data.get(i + 1).ok_or(Error::Truncated)?;
                out.push((1200 + u16::from(b1), std::mem::take(&mut operands)));
                i += 2;
            }
            0..=27 => {
                out.push((u16::from(b0), std::mem::take(&mut operands)));
                i += 1;
            }
            28 => {
                let b = data.get(i + 1..i + 3).ok_or(Error::Truncated)?;
                operands.push(f64::from(i16::from_be_bytes([b[0], b[1]])));
                i += 3;
            }
            29 => {
                let b = data.get(i + 1..i + 5).ok_or(Error::Truncated)?;
                operands.push(f64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])));
                i += 5;
            }
            30 => {
                // A real: skipped up to its end nibble.
                i += 1;
                loop {
                    let b = *data.get(i).ok_or(Error::Truncated)?;
                    i += 1;
                    if b & 0x0F == 0x0F || b >> 4 == 0x0F {
                        break;
                    }
                }
                operands.push(0.0);
            }
            32..=246 => {
                operands.push(f64::from(i32::from(b0) - 139));
                i += 1;
            }
            247..=250 => {
                let b1 = i32::from(*data.get(i + 1).ok_or(Error::Truncated)?);
                operands.push(f64::from((i32::from(b0) - 247) * 256 + b1 + 108));
                i += 2;
            }
            251..=254 => {
                let b1 = i32::from(*data.get(i + 1).ok_or(Error::Truncated)?);
                operands.push(f64::from(-(i32::from(b0) - 251) * 256 - b1 - 108));
                i += 2;
            }
            _ => return Err(Error::Malformed("invalid CFF2 DICT byte")),
        }
    }
    Ok(out)
}

fn dict_get(d: &[(u16, Vec<f64>)], op: u16) -> Option<&[f64]> {
    d.iter().find(|(o, _)| *o == op).map(|(_, v)| v.as_slice())
}

fn dict_offset(d: &[(u16, Vec<f64>)], op: u16) -> Option<usize> {
    dict_get(d, op)
        .and_then(|v| v.last())
        .map(|&v| v.max(0.0) as usize)
}

/// A CFF2 INDEX (32-bit count): its objects.
fn parse_index(data: &[u8], offset: usize) -> Result<(Vec<&[u8]>, usize), Error> {
    let mut r = Reader::at(data, offset)?;
    let count = r.u32()? as usize;
    if count == 0 {
        return Ok((Vec::new(), offset + 4));
    }
    crate::reader::charge(count)?;
    let off_size = r.u8()?;
    if !(1..=4).contains(&off_size) {
        return Err(Error::Malformed("CFF2 INDEX offset size"));
    }
    let offsets = (0..=count)
        .map(|_| r.offset(off_size).map(|o| o as usize))
        .collect::<Result<Vec<_>, _>>()?;
    let base = r.pos() - 1;
    let objects = offsets
        .windows(2)
        .map(|w| data.get(base + w[0]..base + w[1]).ok_or(Error::Truncated))
        .collect::<Result<Vec<_>, _>>()?;
    let end = base + offsets[count];
    Ok((objects, end))
}

/// The FD index of every glyph.
fn parse_fd_select(data: &[u8], offset: usize, n: usize) -> Result<Vec<usize>, Error> {
    let mut r = Reader::at(data, offset)?;
    let mut out = vec![0usize; n];
    match r.u8()? {
        0 => {
            for v in out.iter_mut() {
                *v = usize::from(r.u8()?);
            }
        }
        3 => {
            let ranges = usize::from(r.u16()?);
            let mut first = usize::from(r.u16()?);
            for _ in 0..ranges {
                let fd = usize::from(r.u8()?);
                let next = usize::from(r.u16()?);
                for v in out.iter_mut().take(next.min(n)).skip(first) {
                    *v = fd;
                }
                first = next;
            }
        }
        4 => {
            let ranges = r.u32()? as usize;
            crate::reader::charge(ranges)?;
            let mut first = r.u32()? as usize;
            for _ in 0..ranges {
                let fd = usize::from(r.u16()?);
                let next = r.u32()? as usize;
                for v in out.iter_mut().take(next.min(n)).skip(first) {
                    *v = fd;
                }
                first = next;
            }
        }
        _ => return Err(Error::Malformed("CFF2 FDSelect format")),
    }
    Ok(out)
}

/// A Font DICT's Private DICT: its local subroutines and `vsindex`.
struct Private<'a> {
    subrs: Vec<&'a [u8]>,
    vsindex: usize,
}

fn bias(n: usize) -> i64 {
    if n < 1240 {
        107
    } else if n < 33900 {
        1131
    } else {
        32768
    }
}

/// How an operand is rounded.
#[derive(Clone, Copy)]
pub enum Rounding {
    /// Halves away from zero (LuaTeX).
    HalfAway,
    /// Halves up (HarfBuzz).
    HalfUp,
}

impl Rounding {
    fn apply(self, v: f64) -> f64 {
        match self {
            Rounding::HalfAway => v.round(),
            Rounding::HalfUp => (v + 0.5).floor(),
        }
    }
}

/// Evaluates one charstring into Type 2 bytes.
struct Instancer<'a, 'b> {
    global: &'b [&'a [u8]],
    private: &'b Private<'a>,
    store: Option<&'b ItemVariationStore<'a>>,
    coords: &'b [f64],
    rounding: Rounding,
    vsindex: usize,
    scalars: Option<Vec<f64>>,
    stack: Vec<f64>,
    stems: usize,
    out: Vec<u8>,
    depth: u8,
}

fn write_operand(out: &mut Vec<u8>, v: i32) {
    if (-1131..=1131).contains(&v) {
        crate::cff::dict::write_int(out, v);
    } else {
        // Type 2: 16.16 fixed for what a short int cannot hold.
        let v = v.clamp(-32768, 32767);
        out.push(255);
        out.extend_from_slice(&(v << 16).to_be_bytes());
    }
}

impl Instancer<'_, '_> {
    fn flush(&mut self) {
        for v in std::mem::take(&mut self.stack) {
            let r = self.rounding.apply(v) as i32;
            write_operand(&mut self.out, r);
        }
    }

    fn scalars(&mut self) -> Result<&[f64], Error> {
        if self.scalars.is_none() {
            let s = match self.store {
                Some(st) => st.scalars(self.vsindex, self.coords)?,
                None => Vec::new(),
            };
            self.scalars = Some(s);
        }
        Ok(self.scalars.as_deref().unwrap_or(&[]))
    }

    fn run(&mut self, cs: &[u8]) -> Result<(), Error> {
        if self.depth > 10 {
            return Err(Error::Malformed("CFF2 subroutines nested too deep"));
        }
        crate::reader::charge(cs.len())?;
        let mut i = 0;
        while i < cs.len() {
            let b0 = cs[i];
            i += 1;
            match b0 {
                28 => {
                    let b = cs.get(i..i + 2).ok_or(Error::Truncated)?;
                    self.stack.push(f64::from(i16::from_be_bytes([b[0], b[1]])));
                    i += 2;
                }
                32..=246 => self.stack.push(f64::from(i32::from(b0) - 139)),
                247..=250 => {
                    let b1 = i32::from(*cs.get(i).ok_or(Error::Truncated)?);
                    self.stack
                        .push(f64::from((i32::from(b0) - 247) * 256 + b1 + 108));
                    i += 1;
                }
                251..=254 => {
                    let b1 = i32::from(*cs.get(i).ok_or(Error::Truncated)?);
                    self.stack
                        .push(f64::from(-(i32::from(b0) - 251) * 256 - b1 - 108));
                    i += 1;
                }
                255 => {
                    let b = cs.get(i..i + 4).ok_or(Error::Truncated)?;
                    let v = i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                    self.stack.push(f64::from(v) / 65536.0);
                    i += 4;
                }
                // callsubr, callgsubr: inlined.
                10 | 29 => {
                    let n = self.stack.pop().ok_or(Error::Malformed("callsubr"))? as i64;
                    let subrs: &[&[u8]] = if b0 == 10 {
                        &self.private.subrs
                    } else {
                        self.global
                    };
                    let k = usize::try_from(n + bias(subrs.len()))
                        .map_err(|_| Error::Malformed("subroutine index"))?;
                    let sub = *subrs.get(k).ok_or(Error::Malformed("subroutine index"))?;
                    self.depth += 1;
                    self.run(sub)?;
                    self.depth -= 1;
                }
                // vsindex
                15 => {
                    let v = self.stack.pop().ok_or(Error::Malformed("vsindex"))?;
                    self.vsindex = v.max(0.0) as usize;
                    self.scalars = None;
                }
                // blend: n values from their defaults and deltas.
                16 => {
                    let n = self.stack.pop().ok_or(Error::Malformed("blend"))?.max(0.0) as usize;
                    let sc = self.scalars()?.to_vec();
                    let k = sc.len();
                    let total = n * (k + 1);
                    if self.stack.len() < total {
                        return Err(Error::Malformed("blend operands"));
                    }
                    let base = self.stack.len() - total;
                    let mut vals: Vec<f64> = self.stack[base..base + n].to_vec();
                    for (j, v) in vals.iter_mut().enumerate() {
                        let deltas = &self.stack[base + n + j * k..base + n + (j + 1) * k];
                        for (d, s) in deltas.iter().zip(&sc) {
                            *v += d * s;
                        }
                    }
                    self.stack.truncate(base);
                    self.stack.extend(vals);
                }
                // Stem hints (hstem, vstem, hstemhm, vstemhm).
                1 | 3 | 18 | 23 => {
                    self.stems += self.stack.len() / 2;
                    self.flush();
                    self.out.push(b0);
                }
                // hintmask, cntrmask: an implicit vstem, then the mask.
                19 | 20 => {
                    self.stems += self.stack.len() / 2;
                    self.flush();
                    self.out.push(b0);
                    let len = self.stems.div_ceil(8);
                    let mask = cs.get(i..i + len).ok_or(Error::Truncated)?;
                    self.out.extend_from_slice(mask);
                    i += len;
                }
                12 => {
                    let b1 = *cs.get(i).ok_or(Error::Truncated)?;
                    i += 1;
                    self.flush();
                    self.out.extend_from_slice(&[12, b1]);
                }
                // return, endchar: not in CFF2; the end of a subroutine.
                11 => return Ok(()),
                14 => {}
                _ => {
                    self.flush();
                    self.out.push(b0);
                }
            }
            if self.stack.len() > 513 {
                return Err(Error::Malformed("CFF2 argument stack"));
            }
        }
        Ok(())
    }
}

/// The `CFF2` table `data` at the normalized `coords`, as a CID-keyed
/// `CFF` table named `name` with font box `bbox` (the `head` table's,
/// observed).
pub fn to_cff(
    data: &[u8],
    coords: &[f64],
    name: &str,
    bbox: [i16; 4],
    rounding: Rounding,
) -> Result<Vec<u8>, Error> {
    let mut r = Reader::new(data);
    if r.u8()? != 2 {
        return Err(Error::Unsupported("CFF2 version"));
    }
    let _minor = r.u8()?;
    let header_size = usize::from(r.u8()?);
    let top_len = usize::from(r.u16()?);
    let top = parse_dict(
        data.get(header_size..header_size + top_len)
            .ok_or(Error::Truncated)?,
    )?;
    let (global, _) = parse_index(data, header_size + top_len)?;
    let cs_off = dict_offset(&top, 17).ok_or(Error::Malformed("CFF2 without CharStrings"))?;
    let (charstrings, _) = parse_index(data, cs_off)?;
    let n = charstrings.len();
    let store_data;
    let store = match dict_offset(&top, 24) {
        Some(o) if o != 0 => {
            // A uint16 length, then the item variation store.
            store_data = crate::reader::slice_from(data, o + 2)?;
            Some(ItemVariationStore::parse(store_data)?)
        }
        _ => None,
    };
    let fd_off = dict_offset(&top, 1236).ok_or(Error::Malformed("CFF2 without FDArray"))?;
    let (fds, _) = parse_index(data, fd_off)?;
    let mut privates = Vec::with_capacity(fds.len());
    for fd in &fds {
        let d = parse_dict(fd)?;
        let (size, off) = match dict_get(&d, 18) {
            Some([s, o]) => (s.max(0.0) as usize, o.max(0.0) as usize),
            _ => (0, 0),
        };
        let pdata = data.get(off..off + size).ok_or(Error::Truncated)?;
        let p = parse_dict(pdata)?;
        let subrs = match dict_offset(&p, 19) {
            Some(s) if size > 0 => parse_index(data, off + s)?.0,
            _ => Vec::new(),
        };
        let vsindex = dict_get(&p, 22)
            .and_then(|v| v.last())
            .map_or(0, |&v| v.max(0.0) as usize);
        privates.push(Private { subrs, vsindex });
    }
    if privates.is_empty() {
        return Err(Error::Malformed("CFF2 with an empty FDArray"));
    }
    let fd_select = match dict_offset(&top, 1237) {
        Some(o) if fds.len() > 1 => parse_fd_select(data, o, n)?,
        _ => vec![0; n],
    };
    let mut glyphs = Vec::with_capacity(n);
    for (g, cs) in charstrings.iter().enumerate() {
        let private = privates
            .get(fd_select[g])
            .ok_or(Error::Malformed("CFF2 FDSelect index"))?;
        let mut ins = Instancer {
            global: &global,
            private,
            store: store.as_ref(),
            coords,
            rounding,
            vsindex: private.vsindex,
            scalars: None,
            stack: Vec::new(),
            stems: 0,
            out: Vec::new(),
            depth: 0,
        };
        ins.run(cs)?;
        ins.flush();
        ins.out.push(14);
        glyphs.push(ins.out);
    }
    let matrix = dict_get(&top, 1207).map(<[f64]>::to_vec);
    Ok(write_cid_cff(name, bbox, matrix.as_deref(), &glyphs))
}

/// A CID-keyed CFF font: one Font DICT with an empty Private DICT, CID =
/// glyph id.
fn write_cid_cff(
    name: &str,
    bbox: [i16; 4],
    matrix: Option<&[f64]>,
    glyphs: &[Vec<u8>],
) -> Vec<u8> {
    let n = glyphs.len();
    // Strings: Adobe (391), Identity (392), the font name (393).
    let mut strings = Vec::new();
    write_index(&mut strings, &[b"Adobe", b"Identity", name.as_bytes()]);
    let mut names = Vec::new();
    write_index(&mut names, &[name.as_bytes()]);
    let mut empty = Vec::new();
    write_index(&mut empty, &[]);
    let mut charset = vec![2u8];
    if n > 1 {
        charset.extend_from_slice(&1u16.to_be_bytes());
        charset.extend_from_slice(&((n - 2) as u16).to_be_bytes());
    }
    let mut fd_select = vec![3u8];
    fd_select.extend_from_slice(&1u16.to_be_bytes());
    fd_select.extend_from_slice(&0u16.to_be_bytes());
    fd_select.push(0);
    fd_select.extend_from_slice(&(n as u16).to_be_bytes());
    let refs: Vec<&[u8]> = glyphs.iter().map(Vec::as_slice).collect();
    let mut charstrings = Vec::new();
    write_index(&mut charstrings, &refs);
    let push_op = |d: &mut Vec<u8>, o: u16| {
        if o >= 1200 {
            d.extend_from_slice(&[12, (o - 1200) as u8]);
        } else {
            d.push(o as u8);
        }
    };
    // The Top DICT with offsets in the 5-byte form: its size does not
    // depend on them.
    let top = |cs: usize, chs: usize, fda: usize, fds: usize| -> Vec<u8> {
        let mut d = Vec::new();
        write_int5(&mut d, 391);
        write_int5(&mut d, 392);
        write_int5(&mut d, 0);
        push_op(&mut d, 1230);
        for v in bbox {
            write_int5(&mut d, i32::from(v));
        }
        push_op(&mut d, op::FONT_BBOX);
        if let Some(m) = matrix {
            for &v in m {
                crate::cff::dict::write_real(&mut d, v);
            }
            push_op(&mut d, 1207);
        }
        write_int5(&mut d, n as i32);
        push_op(&mut d, 1234);
        write_int5(&mut d, chs as i32);
        push_op(&mut d, op::CHARSET);
        write_int5(&mut d, cs as i32);
        push_op(&mut d, op::CHAR_STRINGS);
        write_int5(&mut d, fda as i32);
        push_op(&mut d, 1236);
        write_int5(&mut d, fds as i32);
        push_op(&mut d, 1237);
        d
    };
    let top_len = {
        let mut t = Vec::new();
        write_index(&mut t, &[&top(0, 0, 0, 0)]);
        t.len()
    };
    let start = 4 + names.len() + top_len + strings.len() + empty.len();
    let charset_off = start;
    let fd_select_off = charset_off + charset.len();
    let cs_off = fd_select_off + fd_select.len();
    let fd_array_off = cs_off + charstrings.len();
    // The Font DICT: FontName, Private (empty, after the FDArray).
    let font_dict = |private: usize| -> Vec<u8> {
        let mut d = Vec::new();
        write_int5(&mut d, 393);
        push_op(&mut d, 1238);
        write_int5(&mut d, 0);
        write_int5(&mut d, private as i32);
        push_op(&mut d, op::PRIVATE);
        d
    };
    let fd_len = {
        let mut t = Vec::new();
        write_index(&mut t, &[&font_dict(0)]);
        t.len()
    };
    let private_off = fd_array_off + fd_len;
    let mut out = vec![1, 0, 4, 4];
    out.extend_from_slice(&names);
    write_index(
        &mut out,
        &[&top(cs_off, charset_off, fd_array_off, fd_select_off)],
    );
    out.extend_from_slice(&strings);
    out.extend_from_slice(&empty);
    out.extend_from_slice(&charset);
    out.extend_from_slice(&fd_select);
    out.extend_from_slice(&charstrings);
    write_index(&mut out, &[&font_dict(private_off)]);
    debug_assert_eq!(out.len(), private_off);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_and_rounding() {
        // One region with scalar 0.75: 10 blend(+3) -> 12.25 -> 12;
        // -3.5 (fixed) -> -4 halves away from zero.
        let cs = [
            139 + 10,
            139 + 3,
            139 + 1,
            16,
            255,
            0xFF,
            0xFC,
            0x80,
            0x00,
            21,
        ];
        let private = Private {
            subrs: Vec::new(),
            vsindex: 0,
        };
        let mut ins = Instancer {
            global: &[],
            private: &private,
            store: None,
            coords: &[],
            rounding: Rounding::HalfAway,
            vsindex: 0,
            scalars: Some(vec![0.75]),
            stack: Vec::new(),
            stems: 0,
            out: Vec::new(),
            depth: 0,
        };
        ins.run(&cs).unwrap();
        assert_eq!(ins.out, vec![139 + 12, 139 - 4, 21]);
    }
}
