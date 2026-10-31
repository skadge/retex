//! The character-to-glyph mapping table (`cmap`).
//!
//! The table holds several subtables, each for a platform/encoding pair.
//! This module reads the Unicode subtables: format 4 (BMP, segment
//! mapping), format 12 (full Unicode, segmented coverage) and format 14
//! (Unicode variation sequences). Format 12 is preferred over format 4 when
//! both are present.

use std::collections::HashMap;

use crate::Error;
use crate::reader::Reader;

/// A Unicode character map.
#[derive(Debug, Clone, Default)]
pub struct Cmap {
    /// `(code point, glyph id)` pairs sorted by code point, without
    /// mappings to glyph 0.
    pub mappings: Vec<(u32, u16)>,
    /// Non-default variation sequences from format 14:
    /// `(base, selector) → glyph`.
    pub variations: HashMap<(u32, u32), u16>,
    /// Whether the table has a format 14 subtable (variation sequences).
    pub has_variations: bool,
}

impl Cmap {
    /// Parses a `cmap` table.
    pub fn parse(data: &[u8]) -> Result<Cmap, Error> {
        let mut r = Reader::new(data);
        let _version = r.u16()?;
        let n = r.u16()?;
        let mut best: Option<(u8, usize)> = None;
        let mut var_offset = None;
        for _ in 0..n {
            let platform = r.u16()?;
            let encoding = r.u16()?;
            let offset = r.u32()? as usize;
            let Ok(format) = Reader::at(data, offset).and_then(|mut r| r.u16()) else {
                continue;
            };
            let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
            if !unicode {
                continue;
            }
            if format == 14 {
                var_offset = Some(offset);
                continue;
            }
            let rank = match format {
                12 => 2,
                4 => 1,
                _ => continue,
            };
            if best.is_none_or(|(r, _)| rank > r) {
                best = Some((rank, offset));
            }
        }
        let mut mappings = match best {
            Some((2, off)) => parse_format12(data, off)?,
            Some((_, off)) => parse_format4(data, off)?,
            None => Vec::new(),
        };
        mappings.retain(|&(_, g)| g != 0);
        mappings.sort_unstable_by_key(|&(c, _)| c);
        mappings.dedup_by_key(|&mut (c, _)| c);
        let variations = match var_offset {
            Some(off) => parse_format14(data, off).unwrap_or_default(),
            None => HashMap::new(),
        };
        Ok(Cmap {
            mappings,
            variations,
            has_variations: var_offset.is_some(),
        })
    }

    /// Maps a code point to a glyph id.
    pub fn glyph(&self, c: u32) -> Option<u16> {
        self.mappings
            .binary_search_by_key(&c, |&(k, _)| k)
            .ok()
            .map(|i| self.mappings[i].1)
    }
}

fn parse_format4(data: &[u8], offset: usize) -> Result<Vec<(u32, u16)>, Error> {
    let mut r = Reader::at(data, offset)?;
    r.skip(6)?;
    let segx2 = r.u16()? as usize;
    r.skip(6)?;
    let ends = r.pos();
    let starts = ends + segx2 + 2;
    let deltas = starts + segx2;
    let ranges = deltas + segx2;
    let mut out = Vec::new();
    for s in 0..segx2 / 2 {
        let end = Reader::at(data, ends + 2 * s)?.u16()?;
        let start = Reader::at(data, starts + 2 * s)?.u16()?;
        let delta = Reader::at(data, deltas + 2 * s)?.u16()?;
        let range_pos = ranges + 2 * s;
        let range = Reader::at(data, range_pos)?.u16()? as usize;
        if start > end {
            continue;
        }
        // Segments of a real table do not overlap, so they map at most
        // 65536 characters; overlapping ones could map 2^31.
        if out.len() + usize::from(end - start) > 0x10000 {
            return Err(Error::Malformed("cmap format 4 maps too many characters"));
        }
        for c in start..=end {
            if c == 0xFFFF {
                break;
            }
            let g = if range == 0 {
                c.wrapping_add(delta)
            } else {
                let pos = range_pos + range + 2 * (c - start) as usize;
                let g = Reader::at(data, pos).and_then(|mut r| r.u16()).unwrap_or(0);
                if g == 0 { 0 } else { g.wrapping_add(delta) }
            };
            out.push((u32::from(c), g));
        }
    }
    Ok(out)
}

fn parse_format12(data: &[u8], offset: usize) -> Result<Vec<(u32, u16)>, Error> {
    let mut r = Reader::at(data, offset)?;
    r.skip(12)?;
    let n = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..n {
        let start = r.u32()?;
        let end = r.u32()?.min(0x10FFFF);
        let g = r.u32()?;
        if start > end {
            continue;
        }
        if out.len() + (end - start) as usize > 0x110000 {
            return Err(Error::Malformed("cmap format 12 maps too many characters"));
        }
        for (k, c) in (start..=end).enumerate() {
            let gid = g.saturating_add(k as u32);
            if gid > 0xFFFF {
                break;
            }
            out.push((c, gid as u16));
        }
    }
    Ok(out)
}

fn parse_format14(data: &[u8], offset: usize) -> Result<HashMap<(u32, u32), u16>, Error> {
    let mut r = Reader::at(data, offset)?;
    r.skip(6)?;
    let n = r.u32()?;
    let mut out = HashMap::new();
    for _ in 0..n {
        let selector = r.u24()?;
        let _default = r.u32()?;
        let non_default = r.u32()? as usize;
        if non_default != 0 {
            let mut t = Reader::at(data, offset + non_default)?;
            let m = t.u32()?;
            for _ in 0..m {
                let c = t.u24()?;
                let g = t.u16()?;
                out.insert((c, selector), g);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    /// A format 4 subtable whose `n` segments all map characters 1 to
    /// 0xFFFE.
    fn overlapping_format4(n: u16) -> Vec<u8> {
        let mut t = Vec::new();
        let be = |t: &mut Vec<u8>, v: u16| t.extend_from_slice(&v.to_be_bytes());
        for v in [4, 0, 0, 2 * n, 0, 0, 0] {
            be(&mut t, v);
        }
        for _ in 0..n {
            be(&mut t, 0xFFFE); // ends
        }
        be(&mut t, 0);
        for _ in 0..n {
            be(&mut t, 1); // starts
        }
        for _ in 0..n {
            be(&mut t, 1); // deltas
        }
        for _ in 0..n {
            be(&mut t, 0); // range offsets
        }
        t
    }

    #[test]
    fn overlapping_format4_segments_are_malformed() {
        // 1000 segments of 65534 characters: 65 million mappings.
        assert!(super::parse_format4(&overlapping_format4(1000), 0).is_err());
        assert_eq!(
            super::parse_format4(&overlapping_format4(1), 0)
                .unwrap()
                .len(),
            0xFFFE
        );
    }
}
