//! CFF DICT data (CFF spec, section 4 "DICT Data").
//!
//! A DICT is a sequence of operands followed by an operator. Operands are
//! integers (1, 2, 3 or 5 bytes) or real numbers (nibble-encoded decimal
//! strings). Operators are one byte (0–21) or two bytes (12 followed by a
//! second byte); two-byte operators are represented here as `0x0C00 | b`.

use crate::Error;

/// A DICT operand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Operand {
    /// An integer operand.
    Int(i32),
    /// A real operand.
    Real(f64),
}

impl Operand {
    /// The operand as a floating-point number.
    pub fn as_f64(self) -> f64 {
        match self {
            Operand::Int(i) => f64::from(i),
            Operand::Real(r) => r,
        }
    }

    /// The operand as an integer (reals are truncated).
    pub fn as_i32(self) -> i32 {
        match self {
            Operand::Int(i) => i,
            Operand::Real(r) => r as i32,
        }
    }
}

/// Two-byte operator code for `12 b`.
pub const fn esc(b: u8) -> u16 {
    0x0C00 | b as u16
}

/// Operator codes used by this crate.
pub mod op {
    use super::esc;
    /// `version` (SID).
    pub const VERSION: u16 = 0;
    /// `Notice` (SID).
    pub const NOTICE: u16 = 1;
    /// `FullName` (SID).
    pub const FULL_NAME: u16 = 2;
    /// `FamilyName` (SID).
    pub const FAMILY_NAME: u16 = 3;
    /// `Weight` (SID).
    pub const WEIGHT: u16 = 4;
    /// `FontBBox`.
    pub const FONT_BBOX: u16 = 5;
    /// `UniqueID`.
    pub const UNIQUE_ID: u16 = 13;
    /// `XUID`.
    pub const XUID: u16 = 14;
    /// `charset` offset.
    pub const CHARSET: u16 = 15;
    /// `Encoding` offset.
    pub const ENCODING: u16 = 16;
    /// `CharStrings` offset.
    pub const CHAR_STRINGS: u16 = 17;
    /// `Private` (size, offset).
    pub const PRIVATE: u16 = 18;
    /// `Subrs` offset (Private DICT, relative to the Private DICT).
    pub const SUBRS: u16 = 19;
    /// `defaultWidthX` (Private DICT).
    pub const DEFAULT_WIDTH_X: u16 = 20;
    /// `nominalWidthX` (Private DICT).
    pub const NOMINAL_WIDTH_X: u16 = 21;
    /// `vsindex` (Private DICT of `CFF2`).
    pub const VSINDEX: u16 = 22;
    /// `vstore` offset (Top DICT of `CFF2`).
    pub const VSTORE: u16 = 24;
    /// `Copyright` (SID).
    pub const COPYRIGHT: u16 = esc(0);
    /// `isFixedPitch`.
    pub const IS_FIXED_PITCH: u16 = esc(1);
    /// `ItalicAngle`.
    pub const ITALIC_ANGLE: u16 = esc(2);
    /// `UnderlinePosition`.
    pub const UNDERLINE_POSITION: u16 = esc(3);
    /// `UnderlineThickness`.
    pub const UNDERLINE_THICKNESS: u16 = esc(4);
    /// `PaintType`.
    pub const PAINT_TYPE: u16 = esc(5);
    /// `CharstringType`.
    pub const CHARSTRING_TYPE: u16 = esc(6);
    /// `FontMatrix`.
    pub const FONT_MATRIX: u16 = esc(7);
    /// `StrokeWidth`.
    pub const STROKE_WIDTH: u16 = esc(8);
    /// `PostScript` (SID).
    pub const POSTSCRIPT: u16 = esc(21);
    /// `BaseFontName` (SID).
    pub const BASE_FONT_NAME: u16 = esc(22);
    /// `ROS` (registry SID, ordering SID, supplement).
    pub const ROS: u16 = esc(30);
    /// `CIDFontVersion`.
    pub const CID_FONT_VERSION: u16 = esc(31);
    /// `CIDFontRevision`.
    pub const CID_FONT_REVISION: u16 = esc(32);
    /// `CIDFontType`.
    pub const CID_FONT_TYPE: u16 = esc(33);
    /// `CIDCount`.
    pub const CID_COUNT: u16 = esc(34);
    /// `UIDBase`.
    pub const UID_BASE: u16 = esc(35);
    /// `FDArray` offset.
    pub const FD_ARRAY: u16 = esc(36);
    /// `FDSelect` offset.
    pub const FD_SELECT: u16 = esc(37);
    /// `FontName` (SID).
    pub const FONT_NAME: u16 = esc(38);
}

/// A parsed DICT: operators with their operands, in order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dict {
    /// The entries in the order they appear.
    pub entries: Vec<(u16, Vec<Operand>)>,
}

impl Dict {
    /// Parses DICT data.
    pub fn parse(data: &[u8]) -> Result<Dict, Error> {
        Self::parse_with(data, 21, 48)
    }

    /// Parses the DICT data of a `CFF2` table, which has more operators
    /// and longer operand lists. Blends are left as they are written, with
    /// the default values first.
    pub fn parse_cff2(data: &[u8]) -> Result<Dict, Error> {
        Self::parse_with(data, 27, 513)
    }

    /// Parses DICT data whose operators go up to `last_op` and take up to
    /// `max_operands` operands.
    fn parse_with(data: &[u8], last_op: u8, max_operands: usize) -> Result<Dict, Error> {
        let mut entries = Vec::new();
        let mut operands = Vec::new();
        let mut i = 0;
        while i < data.len() {
            let b0 = data[i];
            match b0 {
                12 => {
                    let b1 = *data.get(i + 1).ok_or_else(crate::reader::truncated)?;
                    entries.push((esc(b1), std::mem::take(&mut operands)));
                    i += 2;
                }
                _ if b0 <= last_op => {
                    entries.push((u16::from(b0), std::mem::take(&mut operands)));
                    i += 1;
                }
                28 => {
                    let b = data
                        .get(i + 1..i + 3)
                        .ok_or_else(crate::reader::truncated)?;
                    operands.push(Operand::Int(i32::from(i16::from_be_bytes([b[0], b[1]]))));
                    i += 3;
                }
                29 => {
                    let b = data
                        .get(i + 1..i + 5)
                        .ok_or_else(crate::reader::truncated)?;
                    operands.push(Operand::Int(i32::from_be_bytes([b[0], b[1], b[2], b[3]])));
                    i += 5;
                }
                30 => {
                    let (v, n) = parse_real(data.get(i + 1..).unwrap_or(&[]))?;
                    operands.push(Operand::Real(v));
                    i += 1 + n;
                }
                32..=246 => {
                    operands.push(Operand::Int(i32::from(b0) - 139));
                    i += 1;
                }
                247..=250 => {
                    let b1 = i32::from(*data.get(i + 1).ok_or_else(crate::reader::truncated)?);
                    operands.push(Operand::Int((i32::from(b0) - 247) * 256 + b1 + 108));
                    i += 2;
                }
                251..=254 => {
                    let b1 = i32::from(*data.get(i + 1).ok_or_else(crate::reader::truncated)?);
                    operands.push(Operand::Int(-(i32::from(b0) - 251) * 256 - b1 - 108));
                    i += 2;
                }
                _ => return Err(Error::Malformed("invalid DICT byte")),
            }
            if operands.len() > max_operands {
                return Err(Error::Malformed("too many DICT operands"));
            }
        }
        Ok(Dict { entries })
    }

    /// The operands of operator `op`, if present.
    pub fn get(&self, op: u16) -> Option<&[Operand]> {
        self.entries
            .iter()
            .find(|(o, _)| *o == op)
            .map(|(_, v)| v.as_slice())
    }

    /// The first operand of `op` as an integer.
    pub fn int(&self, op: u16) -> Option<i32> {
        self.get(op).and_then(|v| v.first()).map(|o| o.as_i32())
    }

    /// The first operand of `op` as a number.
    pub fn num(&self, op: u16) -> Option<f64> {
        self.get(op).and_then(|v| v.first()).map(|o| o.as_f64())
    }

    /// Serializes the DICT. Integers use the shortest encoding unless
    /// `fixed_width_ops` contains the operator, in which case they use the
    /// 5-byte form (so that offsets can be patched without changing the
    /// size).
    pub fn write(&self, out: &mut Vec<u8>, fixed_width_ops: &[u16]) {
        for (op, operands) in &self.entries {
            let fixed = fixed_width_ops.contains(op);
            for o in operands {
                match *o {
                    Operand::Int(v) if fixed => write_int5(out, v),
                    Operand::Int(v) => write_int(out, v),
                    Operand::Real(r) => write_real(out, r),
                }
            }
            if *op >= 0x0C00 {
                out.push(12);
                out.push((*op & 0xFF) as u8);
            } else {
                out.push(*op as u8);
            }
        }
    }

    /// Sets (replaces or appends) the operands of `op`.
    pub fn set(&mut self, op: u16, operands: Vec<Operand>) {
        if let Some(e) = self.entries.iter_mut().find(|(o, _)| *o == op) {
            e.1 = operands;
        } else {
            self.entries.push((op, operands));
        }
    }

    /// Removes `op`.
    pub fn remove(&mut self, op: u16) {
        self.entries.retain(|(o, _)| *o != op);
    }
}

/// Writes an integer DICT operand in its shortest form.
pub fn write_int(out: &mut Vec<u8>, v: i32) {
    if (-107..=107).contains(&v) {
        out.push((v + 139) as u8);
    } else if (108..=1131).contains(&v) {
        let w = v - 108;
        out.push((w / 256 + 247) as u8);
        out.push((w % 256) as u8);
    } else if (-1131..=-108).contains(&v) {
        let w = -v - 108;
        out.push((w / 256 + 251) as u8);
        out.push((w % 256) as u8);
    } else if (-32768..=32767).contains(&v) {
        out.push(28);
        out.extend_from_slice(&(v as i16).to_be_bytes());
    } else {
        write_int5(out, v);
    }
}

/// Writes an integer DICT operand in the 5-byte form.
pub fn write_int5(out: &mut Vec<u8>, v: i32) {
    out.push(29);
    out.extend_from_slice(&v.to_be_bytes());
}

/// Writes a real DICT operand in nibble form, formatted the way LuaTeX
/// writes reals into CFF subsets: normalized scientific notation with up
/// to nine significant digits (`4.546E-2`, `-1.40362E1`), trailing zeros
/// removed and a zero exponent omitted (`2.00399995`).
pub fn write_real(out: &mut Vec<u8>, r: f64) {
    let s = format_real(r);
    let mut nibbles = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            c @ b'0'..=b'9' => nibbles.push(c - b'0'),
            b'.' => nibbles.push(0xa),
            b'-' => nibbles.push(0xe),
            b'E' if b.get(i + 1) == Some(&b'-') => {
                nibbles.push(0xc);
                i += 1;
            }
            b'E' => nibbles.push(0xb),
            _ => {}
        }
        i += 1;
    }
    nibbles.push(0xf);
    if nibbles.len() % 2 == 1 {
        nibbles.push(0xf);
    }
    out.push(30);
    for p in nibbles.chunks(2) {
        out.push((p[0] << 4) | p[1]);
    }
}

/// Formats a real as `d.ddddddddE±n` (see [`write_real`]).
fn format_real(r: f64) -> String {
    if !r.is_finite() {
        return "0".to_string();
    }
    let s = format!("{r:.8e}");
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let mant = if mant.contains('.') {
        mant.trim_end_matches('0').trim_end_matches('.')
    } else {
        mant
    };
    match exp {
        "0" => mant.to_string(),
        e => format!("{mant}E{e}"),
    }
}

/// Parses a nibble-encoded real number; returns it and the number of bytes
/// consumed.
fn parse_real(data: &[u8]) -> Result<(f64, usize), Error> {
    let mut s = String::new();
    for (i, &b) in data.iter().enumerate() {
        for nib in [b >> 4, b & 0xf] {
            match nib {
                0..=9 => s.push(char::from(b'0' + nib)),
                0xa => s.push('.'),
                0xb => s.push('E'),
                0xc => s.push_str("E-"),
                0xe => s.push('-'),
                0xf => {
                    let v = s.parse::<f64>().unwrap_or(0.0);
                    return Ok((v, i + 1));
                }
                _ => return Err(Error::Malformed("invalid real nibble")),
            }
        }
    }
    Err(Error::Truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ints() {
        for v in [
            0, 1, -1, 107, 108, -107, -108, 1131, -1131, 1132, 32767, -32768, 100000,
        ] {
            let mut out = Vec::new();
            write_int(&mut out, v);
            out.push(op::UNIQUE_ID as u8);
            let d = Dict::parse(&out).unwrap();
            assert_eq!(d.int(op::UNIQUE_ID), Some(v));
        }
    }

    #[test]
    fn roundtrip_reals() {
        for v in [0.001, -0.5, 1.25e-5, 0.0174532, 123.456] {
            let mut out = Vec::new();
            write_real(&mut out, v);
            out.extend_from_slice(&[12, 7]);
            let d = Dict::parse(&out).unwrap();
            let got = d.num(op::FONT_MATRIX).unwrap();
            assert!((got - v).abs() < 1e-9 * v.abs().max(1.0), "{v} {got}");
        }
    }

    #[test]
    fn spec_examples() {
        // Examples from the CFF spec, table 4 / table 5.
        let d = Dict::parse(&[0x8b, 0, 0xef, 0, 0x27, 0, 0xfa, 0x7c, 0, 0xfe, 0x7c, 0]).unwrap();
        let v: Vec<i32> = d.entries.iter().map(|e| e.1[0].as_i32()).collect();
        assert_eq!(v, [0, 100, -100, 1000, -1000]);
        let d = Dict::parse(&[0x1e, 0xe2, 0xa2, 0x5f, 0x0f]).unwrap();
        assert_eq!(d.num(15), Some(-2.25));
        let mut out = Vec::new();
        d.write(&mut out, &[]);
        assert_eq!(out, [0x1e, 0xe2, 0xa2, 0x5f, 0x0f]);
        // LuaTeX's formatting of reals.
        for (v, enc) in [
            (0.04546, &[0x1e, 0x4a, 0x54, 0x6c, 0x2f][..]),
            (-14.0362, &[0x1e, 0xe1, 0xa4, 0x03, 0x62, 0xb1, 0xff]),
            (2.00399995, &[0x1e, 0x2a, 0x00, 0x39, 0x99, 0x95, 0xff]),
            (0.039625, &[0x1e, 0x3a, 0x96, 0x25, 0xc2, 0xff]),
        ] {
            let mut out = Vec::new();
            write_real(&mut out, v);
            assert_eq!(out, enc, "{v}");
        }
        let d = Dict::parse(&[0x1e, 0x0a, 0x14, 0x05, 0x41, 0xc3, 0xff, 0x0f]).unwrap();
        assert_eq!(d.num(15), Some(0.140541e-3));
    }
}
