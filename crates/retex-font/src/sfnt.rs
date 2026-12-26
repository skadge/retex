//! The sfnt container and the simple OpenType tables.
//!
//! An OpenType file starts with a table directory (OpenType spec, "Font
//! file organization"): a version tag (`OTTO` for CFF outlines,
//! `0x00010000` or `true` for TrueType outlines), the number of tables and
//! one record (tag, checksum, offset, length) per table. Font collections
//! (`ttcf`) start with a header listing the offsets of their member fonts.
//!
//! This module parses the directory and the fixed-layout tables `head`,
//! `hhea`, `maxp`, `hmtx`, `OS/2`, `post` and `name`.

use crate::Error;
use crate::reader::{Reader, slice_from};

/// A four-byte table or feature tag.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Tag(pub [u8; 4]);

impl Tag {
    /// Builds a tag from a string, padding with spaces to four bytes.
    /// Longer strings are truncated.
    pub fn new(s: &str) -> Tag {
        let mut t = [b' '; 4];
        for (d, s) in t.iter_mut().zip(s.bytes()) {
            *d = s;
        }
        Tag(t)
    }

    /// The tag as a string (lossy for non-ASCII bytes).
    pub fn as_str(&self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }
}

impl std::fmt::Debug for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "'{}'", self.as_str())
    }
}

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.as_str())
    }
}

/// One entry of the table directory.
#[derive(Debug, Clone, Copy)]
pub struct TableRecord {
    /// The table tag.
    pub tag: Tag,
    /// Byte offset of the table from the start of the file.
    pub offset: u32,
    /// Length of the table in bytes.
    pub length: u32,
}

/// The table directory of one font.
#[derive(Debug, Clone)]
pub struct TableDirectory {
    /// The sfnt version tag (`OTTO`, `\0\1\0\0` or `true`).
    pub version: Tag,
    /// The table records, in file order.
    pub tables: Vec<TableRecord>,
}

impl TableDirectory {
    /// Parses the directory of font number `index` in `data` (an OpenType
    /// file or a collection).
    pub fn parse(data: &[u8], index: u32) -> Result<TableDirectory, Error> {
        let mut r = Reader::new(data);
        let mut version = Tag(r.bytes(4)?.try_into().map_err(|_| Error::Truncated)?);
        if &version.0 == b"ttcf" {
            r.skip(4)?;
            let count = r.u32()?;
            if index >= count {
                return Err(Error::Malformed("font index out of range in collection"));
            }
            r.skip(4 * index as usize)?;
            let off = r.u32()? as usize;
            r = Reader::at(data, off)?;
            version = Tag(r.bytes(4)?.try_into().map_err(|_| Error::Truncated)?);
        } else if index != 0 {
            return Err(Error::Malformed("font index given for a non-collection"));
        }
        match &version.0 {
            b"OTTO" | b"\0\x01\0\0" | b"true" => {}
            _ => return Err(Error::Malformed("not an OpenType font")),
        }
        let num = r.u16()?;
        r.skip(6)?;
        let mut tables = Vec::with_capacity(num as usize);
        for _ in 0..num {
            let tag = Tag(r.bytes(4)?.try_into().map_err(|_| Error::Truncated)?);
            let _checksum = r.u32()?;
            let offset = r.u32()?;
            let length = r.u32()?;
            tables.push(TableRecord {
                tag,
                offset,
                length,
            });
        }
        Ok(TableDirectory { version, tables })
    }

    /// Returns the bytes of table `tag`, if present.
    pub fn table<'a>(&self, data: &'a [u8], tag: Tag) -> Result<Option<&'a [u8]>, Error> {
        match self.tables.iter().find(|t| t.tag == tag) {
            None => Ok(None),
            Some(t) => {
                let start = t.offset as usize;
                let end = start
                    .checked_add(t.length as usize)
                    .ok_or_else(crate::reader::truncated)?;
                data.get(start..end)
                    .map(Some)
                    .ok_or_else(crate::reader::truncated)
            }
        }
    }
}

/// The font header (`head`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Head {
    /// Font units per em.
    pub units_per_em: u16,
    /// Bounding box of all glyphs: xMin, yMin, xMax, yMax.
    pub bbox: [i16; 4],
    /// `macStyle` bits (bold = 1, italic = 2).
    pub mac_style: u16,
    /// `indexToLocFormat` (0 = short `loca` offsets, 1 = long).
    pub index_to_loc_format: i16,
    /// `fontRevision` as a 16.16 fixed-point number.
    pub font_revision: i32,
}

impl Head {
    /// Parses a `head` table.
    pub fn parse(data: &[u8]) -> Result<Head, Error> {
        let mut r = Reader::new(data);
        r.skip(4)?;
        let font_revision = r.i32()?;
        r.skip(4 + 4 + 2)?;
        let units_per_em = r.u16()?;
        r.skip(16)?;
        let bbox = [r.i16()?, r.i16()?, r.i16()?, r.i16()?];
        let mac_style = r.u16()?;
        r.skip(2 + 2)?;
        let index_to_loc_format = r.i16()?;
        if units_per_em == 0 {
            return Err(Error::Malformed("unitsPerEm is zero"));
        }
        Ok(Head {
            units_per_em,
            bbox,
            mac_style,
            index_to_loc_format,
            font_revision,
        })
    }
}

/// The horizontal header (`hhea`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Hhea {
    /// Typographic ascender.
    pub ascender: i16,
    /// Typographic descender (negative below the baseline).
    pub descender: i16,
    /// Line gap.
    pub line_gap: i16,
    /// Maximum advance width.
    pub advance_width_max: u16,
    /// Number of entries in `hmtx` with an advance width.
    pub number_of_h_metrics: u16,
}

impl Hhea {
    /// Parses an `hhea` table.
    pub fn parse(data: &[u8]) -> Result<Hhea, Error> {
        let mut r = Reader::new(data);
        r.skip(4)?;
        let ascender = r.i16()?;
        let descender = r.i16()?;
        let line_gap = r.i16()?;
        let advance_width_max = r.u16()?;
        r.skip(22)?;
        let number_of_h_metrics = r.u16()?;
        Ok(Hhea {
            ascender,
            descender,
            line_gap,
            advance_width_max,
            number_of_h_metrics,
        })
    }
}

/// Parses `maxp` and returns the number of glyphs.
pub fn parse_maxp(data: &[u8]) -> Result<u16, Error> {
    let mut r = Reader::new(data);
    r.skip(4)?;
    r.u16()
}

/// Horizontal metrics (`hmtx`): advance width and left side bearing per
/// glyph.
#[derive(Debug, Clone, Default)]
pub struct Hmtx {
    /// Advance widths, one per glyph.
    pub advances: Vec<u16>,
    /// Left side bearings, one per glyph.
    pub lsbs: Vec<i16>,
}

impl Hmtx {
    /// Parses `hmtx` for `num_glyphs` glyphs with `num_metrics` long
    /// metrics. Glyphs after the last long metric repeat its advance.
    pub fn parse(data: &[u8], num_metrics: u16, num_glyphs: u16) -> Result<Hmtx, Error> {
        let mut r = Reader::new(data);
        let n = num_glyphs as usize;
        let m = (num_metrics as usize).min(n);
        let mut advances = Vec::with_capacity(n);
        let mut lsbs = Vec::with_capacity(n);
        for _ in 0..m {
            advances.push(r.u16()?);
            lsbs.push(r.i16()?);
        }
        let last = advances.last().copied().unwrap_or(0);
        for _ in m..n {
            advances.push(last);
            // Some fonts omit trailing bearings; tolerate that.
            lsbs.push(r.i16().unwrap_or(0));
        }
        Ok(Hmtx { advances, lsbs })
    }
}

/// The subset of the `OS/2` table that TeX font loading uses.
#[derive(Debug, Clone, Copy, Default)]
pub struct Os2 {
    /// Table version.
    pub version: u16,
    /// Average character width.
    pub x_avg_char_width: i16,
    /// Weight class (400 = regular, 700 = bold).
    pub weight_class: u16,
    /// Width class (5 = medium).
    pub width_class: u16,
    /// Embedding permissions (`fsType`).
    pub fs_type: u16,
    /// PANOSE proportion (`bProportion`; 9 = monospaced).
    pub panose_proportion: u8,
    /// Font selection flags.
    pub fs_selection: u16,
    /// Typographic ascender.
    pub typo_ascender: i16,
    /// Typographic descender.
    pub typo_descender: i16,
    /// Typographic line gap.
    pub typo_line_gap: i16,
    /// Windows ascent.
    pub win_ascent: u16,
    /// Windows descent.
    pub win_descent: u16,
    /// x-height (version 2 and later, else 0).
    pub x_height: i16,
    /// Cap height (version 2 and later, else 0).
    pub cap_height: i16,
}

impl Os2 {
    /// Parses an `OS/2` table.
    pub fn parse(data: &[u8]) -> Result<Os2, Error> {
        let mut r = Reader::new(data);
        let version = r.u16()?;
        let x_avg_char_width = r.i16()?;
        let weight_class = r.u16()?;
        let width_class = r.u16()?;
        let fs_type = r.u16()?;
        r.seek(35)?;
        let panose_proportion = r.u8()?;
        r.seek(62)?;
        let fs_selection = r.u16()?;
        r.seek(68)?;
        let typo_ascender = r.i16()?;
        let typo_descender = r.i16()?;
        let typo_line_gap = r.i16()?;
        let win_ascent = r.u16()?;
        let win_descent = r.u16()?;
        let (mut x_height, mut cap_height) = (0, 0);
        if version >= 2 {
            r.seek(86)?;
            x_height = r.i16()?;
            cap_height = r.i16()?;
        }
        Ok(Os2 {
            version,
            x_avg_char_width,
            weight_class,
            width_class,
            fs_type,
            panose_proportion,
            fs_selection,
            typo_ascender,
            typo_descender,
            typo_line_gap,
            win_ascent,
            win_descent,
            x_height,
            cap_height,
        })
    }
}

/// The `post` table header, plus glyph names for format 2.
#[derive(Debug, Clone, Default)]
pub struct Post {
    /// Italic angle in degrees, counter-clockwise from vertical, as 16.16
    /// fixed point (negative for fonts leaning right).
    pub italic_angle: i32,
    /// Underline position.
    pub underline_position: i16,
    /// Underline thickness.
    pub underline_thickness: i16,
    /// Whether the font is monospaced.
    pub is_fixed_pitch: bool,
    /// Glyph names (format 2 only; empty otherwise).
    pub glyph_names: Vec<String>,
}

impl Post {
    /// Parses a `post` table.
    pub fn parse(data: &[u8]) -> Result<Post, Error> {
        let mut r = Reader::new(data);
        let version = r.u32()?;
        let italic_angle = r.i32()?;
        let underline_position = r.i16()?;
        let underline_thickness = r.i16()?;
        let is_fixed_pitch = r.u32()? != 0;
        let mut glyph_names = Vec::new();
        if version == 0x0002_0000 {
            r.seek(32)?;
            let n = r.u16()? as usize;
            let mut idx = Vec::with_capacity(n);
            for _ in 0..n {
                idx.push(r.u16()?);
            }
            let mut custom = Vec::new();
            while let Ok(len) = r.u8() {
                let s = r.bytes(len as usize)?;
                custom.push(String::from_utf8_lossy(s).into_owned());
            }
            for i in idx {
                let name = if (i as usize) < crate::cff::std_strings::MAC_GLYPH_NAMES.len() {
                    crate::cff::std_strings::MAC_GLYPH_NAMES[i as usize].to_string()
                } else {
                    custom
                        .get(i as usize - crate::cff::std_strings::MAC_GLYPH_NAMES.len())
                        .cloned()
                        .unwrap_or_default()
                };
                glyph_names.push(name);
            }
        }
        Ok(Post {
            italic_angle,
            underline_position,
            underline_thickness,
            is_fixed_pitch,
            glyph_names,
        })
    }

    /// The italic angle in degrees.
    pub fn italic_angle_degrees(&self) -> f64 {
        f64::from(self.italic_angle) / 65536.0
    }
}

/// One record of the `name` table, decoded to a string.
#[derive(Debug, Clone)]
pub struct NameRecord {
    /// Platform id (1 = Macintosh, 3 = Windows).
    pub platform_id: u16,
    /// Encoding id.
    pub encoding_id: u16,
    /// Language id.
    pub language_id: u16,
    /// Name id (1 = family, 2 = subfamily, 4 = full name, 6 = PostScript
    /// name, 16/17 = typographic family/subfamily).
    pub name_id: u16,
    /// The decoded string.
    pub value: String,
}

/// Parses the `name` table. UTF-16BE strings (platforms 0 and 3) are
/// decoded; Macintosh Roman strings are decoded as Latin-1.
pub fn parse_name(data: &[u8]) -> Result<Vec<NameRecord>, Error> {
    let mut r = Reader::new(data);
    let _format = r.u16()?;
    let count = r.u16()?;
    let storage = r.u16()? as usize;
    let strings = slice_from(data, storage)?;
    let mut out = Vec::with_capacity(count as usize);
    // Records may share their strings, but a malformed table can make
    // 65535 records of the same 64 KiB string (4 GiB of names): records
    // beyond a few times the string storage are left out.
    let mut budget = strings.len().saturating_mul(4).saturating_add(1 << 16);
    for _ in 0..count {
        let platform_id = r.u16()?;
        let encoding_id = r.u16()?;
        let language_id = r.u16()?;
        let name_id = r.u16()?;
        let length = r.u16()? as usize;
        let offset = r.u16()? as usize;
        let Some(bytes) = strings.get(offset..offset + length) else {
            continue;
        };
        let Some(rest) = budget.checked_sub(length) else {
            break;
        };
        budget = rest;
        let value = if platform_id == 0 || platform_id == 3 {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            bytes.iter().map(|&b| char::from(b)).collect()
        };
        out.push(NameRecord {
            platform_id,
            encoding_id,
            language_id,
            name_id,
            value,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn shared_name_strings_have_a_budget() {
        // 5000 records, all naming the same 60000-byte string: 300 MB of
        // names without the budget.
        let n: u16 = 5000;
        let len: u16 = 60000;
        let storage = 6 + 12 * usize::from(n);
        let mut t = Vec::new();
        for v in [0, n, storage as u16] {
            t.extend_from_slice(&v.to_be_bytes());
        }
        for _ in 0..n {
            for v in [1u16, 0, 0, 4, len, 0] {
                t.extend_from_slice(&v.to_be_bytes());
            }
        }
        t.resize(storage + usize::from(len), b'x');
        let start = std::time::Instant::now();
        let names = super::parse_name(&t).unwrap();
        assert!(names.len() < 10, "{} names", names.len());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }
}
