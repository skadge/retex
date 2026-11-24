//! Fonts for the web: a font file with the outlines of the glyphs a page
//! does not need left out, as WOFF (version 1).
//!
//! The browser shapes the text again (it breaks the lines anew, Arabic
//! and Devanagari need their substitutions), so the font keeps its tables
//! and its glyph ids: `cmap`, `GSUB`, `GPOS` and the metrics are those of
//! the original. The glyphs kept are those the characters of the text
//! map to and those that the substitutions of `GSUB` give from them (all
//! of its lookups, until no glyph is added), with the components of
//! composite glyphs. The others become empty: in `glyf`, glyphs without
//! data; in `CFF `, charstrings that draw nothing (as long as the
//! original, so that the table's offsets stay). A font of another kind
//! (`CFF2`) is kept whole.
//!
//! WOFF 1.0 (W3C Recommendation, 2012): the sfnt's tables, each
//! compressed with zlib where that makes it smaller.

use std::collections::BTreeSet;
use std::io::Write as _;

use retex_font::cmap::Cmap;
use retex_font::sfnt::{TableDirectory, Tag};

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// The sfnt font `data` with only the glyphs needed for the characters
/// `chars`; `None` when it cannot be read or is of a kind left whole.
pub fn subset(data: &[u8], chars: &BTreeSet<char>) -> Option<Vec<u8>> {
    let dir = TableDirectory::parse(data, 0).ok()?;
    let table = |t: &str| dir.table(data, Tag::new(t)).ok().flatten();
    let cmap = Cmap::parse(table("cmap")?).ok()?;
    let num_glyphs = u16_at(table("maxp")?, 4)?;
    let mut keep: BTreeSet<u16> = BTreeSet::new();
    keep.insert(0);
    for c in chars {
        if let Some(g) = cmap.glyph(u32::from(*c)) {
            keep.insert(g);
        }
    }
    if let Some(gsub) = table("GSUB") {
        gsub_closure(gsub, &mut keep);
    }
    keep.retain(|&g| g < num_glyphs);
    let mut tables: Vec<(Tag, Vec<u8>)> = dir
        .tables
        .iter()
        .map(|t| (t.tag, table(&t.tag.as_str()).unwrap_or_default().to_vec()))
        .collect();
    let set = |tables: &mut Vec<(Tag, Vec<u8>)>, tag: &str, d: Vec<u8>| {
        if let Some(t) = tables.iter_mut().find(|t| t.0 == Tag::new(tag)) {
            t.1 = d;
        }
    };
    if let (Some(glyf), Some(loca), Some(head)) = (table("glyf"), table("loca"), table("head")) {
        let long = u16_at(head, 50)? != 0;
        let (glyf, loca) = hollow_glyf(glyf, loca, long, num_glyphs, &mut keep)?;
        let mut head = head.to_vec();
        head.get_mut(50..52)?.copy_from_slice(&1u16.to_be_bytes());
        set(&mut tables, "glyf", glyf);
        set(&mut tables, "loca", loca);
        set(&mut tables, "head", head);
    } else if let Some(cff) = table("CFF ") {
        set(&mut tables, "CFF ", hollow_cff(cff, &keep)?);
    } else {
        return None;
    }
    Some(sfnt(&dir.version.0, tables))
}

/// The glyphs of a coverage table: (glyph, coverage index).
fn coverage(d: &[u8], at: usize) -> Vec<(u16, usize)> {
    let mut out = Vec::new();
    match u16_at(d, at) {
        Some(1) => {
            let n = u16_at(d, at + 2).unwrap_or(0) as usize;
            for i in 0..n {
                if let Some(g) = u16_at(d, at + 4 + 2 * i) {
                    out.push((g, i));
                }
            }
        }
        Some(2) => {
            let n = u16_at(d, at + 2).unwrap_or(0) as usize;
            for i in 0..n {
                let r = at + 4 + 6 * i;
                let (Some(s), Some(e), Some(k)) =
                    (u16_at(d, r), u16_at(d, r + 2), u16_at(d, r + 4))
                else {
                    break;
                };
                if e < s || out.len() > 0x10000 {
                    continue;
                }
                for g in s..=e {
                    out.push((g, k as usize + usize::from(g - s)));
                }
            }
        }
        _ => {}
    }
    out
}

/// Adds to `keep` the glyphs the substitutions of `gsub` make of glyphs
/// in it (lookup types 1 to 4, 7 and 8; the contextual ones apply lookups
/// that are among them), until none is added.
fn gsub_closure(gsub: &[u8], keep: &mut BTreeSet<u16>) {
    let Some(list) = u16_at(gsub, 8).map(usize::from) else {
        return;
    };
    let lookups = u16_at(gsub, list).unwrap_or(0) as usize;
    // The subtables: their type and offset in `gsub`.
    let mut subtables: Vec<(u16, usize)> = Vec::new();
    for l in 0..lookups {
        let Some(at) = u16_at(gsub, list + 2 + 2 * l).map(|o| list + usize::from(o)) else {
            continue;
        };
        let (Some(kind), Some(n)) = (u16_at(gsub, at), u16_at(gsub, at + 4)) else {
            continue;
        };
        for s in 0..n as usize {
            let Some(sub) = u16_at(gsub, at + 6 + 2 * s).map(|o| at + usize::from(o)) else {
                continue;
            };
            if kind == 7 {
                if let (Some(k), Some(o)) = (u16_at(gsub, sub + 2), u32_at(gsub, sub + 4)) {
                    subtables.push((k, sub + o as usize));
                }
            } else {
                subtables.push((kind, sub));
            }
        }
    }
    for _ in 0..16 {
        let before = keep.len();
        for &(kind, at) in &subtables {
            substitute(gsub, kind, at, keep);
        }
        if keep.len() == before {
            break;
        }
    }
}

/// The glyphs substitution subtable `at` (of lookup type `kind`) makes of
/// glyphs in `keep`, added to it.
fn substitute(d: &[u8], kind: u16, at: usize, keep: &mut BTreeSet<u16>) {
    let format = u16_at(d, at).unwrap_or(0);
    let cov = |o: usize| u16_at(d, at + o).map_or(Vec::new(), |c| coverage(d, at + usize::from(c)));
    let mut add = Vec::new();
    match (kind, format) {
        (1, 1) => {
            let delta = u16_at(d, at + 4).unwrap_or(0);
            for (g, _) in cov(2) {
                if keep.contains(&g) {
                    add.push(g.wrapping_add(delta));
                }
            }
        }
        (1, 2) => {
            for (g, i) in cov(2) {
                if keep.contains(&g)
                    && let Some(s) = u16_at(d, at + 6 + 2 * i)
                {
                    add.push(s);
                }
            }
        }
        // Multiple and alternate substitutions: sequences of glyphs.
        (2 | 3, 1) => {
            for (g, i) in cov(2) {
                if !keep.contains(&g) {
                    continue;
                }
                let Some(seq) = u16_at(d, at + 6 + 2 * i).map(|o| at + usize::from(o)) else {
                    continue;
                };
                let n = u16_at(d, seq).unwrap_or(0) as usize;
                add.extend((0..n).filter_map(|k| u16_at(d, seq + 2 + 2 * k)));
            }
        }
        // Ligatures whose components are all kept.
        (4, 1) => {
            for (g, i) in cov(2) {
                if !keep.contains(&g) {
                    continue;
                }
                let Some(set) = u16_at(d, at + 6 + 2 * i).map(|o| at + usize::from(o)) else {
                    continue;
                };
                for l in 0..u16_at(d, set).unwrap_or(0) as usize {
                    let Some(lig) = u16_at(d, set + 2 + 2 * l).map(|o| set + usize::from(o)) else {
                        continue;
                    };
                    let (Some(out), Some(n)) = (u16_at(d, lig), u16_at(d, lig + 2)) else {
                        continue;
                    };
                    let all = (1..n as usize)
                        .all(|k| u16_at(d, lig + 2 + 2 * k).is_some_and(|c| keep.contains(&c)));
                    if all {
                        add.push(out);
                    }
                }
            }
        }
        // Reverse chaining single substitution.
        (8, 1) => {
            let back = u16_at(d, at + 4).unwrap_or(0) as usize;
            let ahead_at = at + 6 + 2 * back;
            let ahead = u16_at(d, ahead_at).unwrap_or(0) as usize;
            let subs = ahead_at + 2 + 2 * ahead;
            for (g, i) in cov(2) {
                if keep.contains(&g)
                    && let Some(s) = u16_at(d, subs + 2 + 2 * i)
                {
                    add.push(s);
                }
            }
        }
        _ => {}
    }
    keep.extend(add);
}

/// `glyf` and `loca` (long offsets) with the glyphs not in `keep` empty;
/// the components of composite glyphs kept are added to `keep`.
fn hollow_glyf(
    glyf: &[u8],
    loca: &[u8],
    long: bool,
    num_glyphs: u16,
    keep: &mut BTreeSet<u16>,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let offset = |g: u16| -> Option<usize> {
        if long {
            u32_at(loca, 4 * usize::from(g)).map(|o| o as usize)
        } else {
            u16_at(loca, 2 * usize::from(g)).map(|o| 2 * usize::from(o))
        }
    };
    let data = |g: u16| -> Option<&[u8]> {
        let (s, e) = (offset(g)?, offset(g + 1)?);
        glyf.get(s..e.max(s))
    };
    // Composite glyphs' components.
    let mut todo: Vec<u16> = keep.iter().copied().collect();
    while let Some(g) = todo.pop() {
        let Some(d) = data(g) else { continue };
        if d.len() < 10 || (u16_at(d, 0)? as i16) >= 0 {
            continue;
        }
        let mut at = 10;
        loop {
            let (Some(flags), Some(c)) = (u16_at(d, at), u16_at(d, at + 2)) else {
                break;
            };
            if c < num_glyphs && keep.insert(c) {
                todo.push(c);
            }
            at += 4 + if flags & 1 != 0 { 4 } else { 2 };
            at += if flags & 0x08 != 0 {
                2
            } else if flags & 0x40 != 0 {
                4
            } else if flags & 0x80 != 0 {
                8
            } else {
                0
            };
            if flags & 0x20 == 0 {
                break;
            }
        }
    }
    let mut out = Vec::new();
    let mut offsets = Vec::with_capacity(usize::from(num_glyphs) + 1);
    for g in 0..num_glyphs {
        offsets.push(out.len() as u32);
        if keep.contains(&g) {
            out.extend_from_slice(data(g).unwrap_or(&[]));
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }
    }
    offsets.push(out.len() as u32);
    let loca = offsets.iter().flat_map(|o| o.to_be_bytes()).collect();
    Some((out, loca))
}

/// The bytes of an INDEX's elements: their ranges in `d`, and the end of
/// the INDEX.
fn index(d: &[u8], at: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let count = usize::from(u16_at(d, at)?);
    if count == 0 {
        return Some((Vec::new(), at + 2));
    }
    let size = usize::from(*d.get(at + 2)?);
    if !(1..=4).contains(&size) {
        return None;
    }
    let off = |i: usize| -> Option<usize> {
        let p = at + 3 + i * size;
        let b = d.get(p..p + size)?;
        Some(b.iter().fold(0usize, |v, &x| (v << 8) | usize::from(x)))
    };
    let base = at + 3 + (count + 1) * size - 1;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let (s, e) = (off(i)?, off(i + 1)?);
        if e < s || base + e > d.len() {
            return None;
        }
        out.push((base + s, base + e));
    }
    let end = base + off(count)?;
    Some((out, end))
}

/// The operand of operator `op` (one byte) in DICT data `d`, an integer.
fn dict_int(d: &[u8], op: u8) -> Option<i64> {
    let mut stack: Vec<i64> = Vec::new();
    let mut i = 0;
    while i < d.len() {
        let b = d[i];
        match b {
            0..=21 => {
                let code = if b == 12 {
                    i += 1;
                    None
                } else {
                    Some(b)
                };
                if code == Some(op) {
                    return stack.last().copied();
                }
                stack.clear();
                i += 1;
            }
            28 => {
                stack.push(i64::from(u16_at(d, i + 1)? as i16));
                i += 3;
            }
            29 => {
                stack.push(i64::from(u32_at(d, i + 1)? as i32));
                i += 5;
            }
            30 => {
                // A real: nibbles to the one that ends it.
                i += 1;
                while i < d.len() && d[i] & 0x0f != 0x0f && d[i] >> 4 != 0x0f {
                    i += 1;
                }
                i += 1;
                stack.push(0);
            }
            32..=246 => {
                stack.push(i64::from(b) - 139);
                i += 1;
            }
            247..=250 => {
                stack.push((i64::from(b) - 247) * 256 + i64::from(*d.get(i + 1)?) + 108);
                i += 2;
            }
            251..=254 => {
                stack.push(-(i64::from(b) - 251) * 256 - i64::from(*d.get(i + 1)?) - 108);
                i += 2;
            }
            _ => return None,
        }
    }
    None
}

/// A Type 2 charstring of `len` bytes that draws nothing: moves, then
/// `endchar`.
fn empty_charstring(len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut n = len.saturating_sub(1);
    if n == 1 {
        // The width, then endchar.
        return vec![139, 14];
    }
    let twos = match n % 3 {
        0 => 0,
        1 => 2,
        _ => 1,
    };
    for _ in 0..twos {
        out.extend_from_slice(&[139, 22]); // 0 hmoveto
        n -= 2;
    }
    while n >= 3 {
        out.extend_from_slice(&[139, 139, 21]); // 0 0 rmoveto
        n -= 3;
    }
    if len > 0 {
        out.push(14);
    }
    out
}

/// The `CFF ` table with the charstrings of the glyphs not in `keep`
/// drawing nothing.
fn hollow_cff(cff: &[u8], keep: &BTreeSet<u16>) -> Option<Vec<u8>> {
    let header = usize::from(*cff.get(2)?);
    let (_, names_end) = index(cff, header)?;
    let (top, _) = index(cff, names_end)?;
    let &(s, e) = top.first()?;
    let at = usize::try_from(dict_int(&cff[s..e], 17)?).ok()?;
    let (glyphs, _) = index(cff, at)?;
    let mut out = cff.to_vec();
    for (g, &(s, e)) in glyphs.iter().enumerate() {
        if keep.contains(&u16::try_from(g).ok()?) || e - s < 2 {
            continue;
        }
        out[s..e].copy_from_slice(&empty_charstring(e - s));
    }
    Some(out)
}

/// The checksum of an sfnt table.
fn checksum(d: &[u8]) -> u32 {
    d.chunks(4).fold(0u32, |sum, c| {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(w))
    })
}

/// An sfnt file of version `version` with `tables`, in tag order, its
/// `head`'s checksum adjustment set.
fn sfnt(version: &[u8; 4], mut tables: Vec<(Tag, Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|t| t.0.0);
    let n = tables.len() as u16;
    let mut pow = 1u16;
    let mut log = 0u16;
    while pow * 2 <= n {
        pow *= 2;
        log += 1;
    }
    let mut out = Vec::new();
    out.extend_from_slice(version);
    for v in [n, pow * 16, log, n * 16 - pow * 16] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    let mut offset = 12 + 16 * tables.len();
    for (tag, d) in &tables {
        let mut d = d.clone();
        if tag.0 == *b"head" && d.len() >= 12 {
            d[8..12].fill(0);
        }
        out.extend_from_slice(&tag.0);
        out.extend_from_slice(&checksum(&d).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(d.len() as u32).to_be_bytes());
        offset += d.len().div_ceil(4) * 4;
    }
    let mut head_at = None;
    for (tag, d) in &tables {
        if tag.0 == *b"head" {
            head_at = Some(out.len());
        }
        out.extend_from_slice(d);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    if let Some(h) = head_at
        && out.len() >= h + 12
    {
        out[h + 8..h + 12].fill(0);
        let adjust = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out[h + 8..h + 12].copy_from_slice(&adjust.to_be_bytes());
    }
    out
}

/// The sfnt font `data` as WOFF 1.0.
pub fn woff(data: &[u8]) -> Option<Vec<u8>> {
    let dir = TableDirectory::parse(data, 0).ok()?;
    let mut tables: Vec<(Tag, &[u8])> = dir
        .tables
        .iter()
        .filter_map(|t| Some((t.tag, dir.table(data, t.tag).ok()??)))
        .collect();
    tables.sort_by_key(|t| t.0.0);
    let sfnt_size: usize = 12
        + 16 * tables.len()
        + tables
            .iter()
            .map(|t| t.1.len().div_ceil(4) * 4)
            .sum::<usize>();
    let mut body = Vec::new();
    let mut entries = Vec::new();
    let start = 44 + 20 * tables.len();
    for (tag, d) in &tables {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(d).ok()?;
        let z = z.finish().ok()?;
        let stored: &[u8] = if z.len() < d.len() { &z } else { d };
        // The checksum of `head` is that of its data without the
        // adjustment.
        let sum = if tag.0 == *b"head" && d.len() >= 12 {
            let mut h = d.to_vec();
            h[8..12].fill(0);
            checksum(&h)
        } else {
            checksum(d)
        };
        entries.push((tag.0, start + body.len(), stored.len(), d.len(), sum));
        body.extend_from_slice(stored);
        while body.len() % 4 != 0 {
            body.push(0);
        }
    }
    let mut out = Vec::with_capacity(start + body.len());
    out.extend_from_slice(b"wOFF");
    out.extend_from_slice(&dir.version.0);
    out.extend_from_slice(&((start + body.len()) as u32).to_be_bytes());
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(sfnt_size as u32).to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&[0; 20]);
    for (tag, offset, comp, orig, sum) in entries {
        out.extend_from_slice(&tag);
        for v in [offset as u32, comp as u32, orig as u32, sum] {
            out.extend_from_slice(&v.to_be_bytes());
        }
    }
    out.extend_from_slice(&body);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_charstrings_have_their_length() {
        for len in 1..40 {
            let c = empty_charstring(len);
            assert_eq!(c.len(), len, "{c:?}");
            assert_eq!(c.last(), Some(&14));
        }
    }

    /// A CFF font of the repository's samples: the glyphs of the text
    /// and the `fi` ligature `GSUB` makes of them keep their
    /// charstrings, the others are empty; the WOFF file has the font's
    /// tables.
    #[test]
    fn a_cff_font_keeps_the_glyphs_of_its_text() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../samples/magazine/fonts/SourceSerif4-Regular.otf"
        );
        let Ok(data) = std::fs::read(path) else {
            return;
        };
        let chars: BTreeSet<char> = "fish".chars().collect();
        let small = subset(&data, &chars).expect("a subset");
        assert_eq!(small.len(), data.len());
        let charstrings = |font: &[u8]| {
            let dir = TableDirectory::parse(font, 0).unwrap();
            let cff = dir.table(font, Tag::new("CFF ")).unwrap().unwrap().to_vec();
            let header = usize::from(cff[2]);
            let (_, names) = index(&cff, header).unwrap();
            let (top, _) = index(&cff, names).unwrap();
            let at = dict_int(&cff[top[0].0..top[0].1], 17).unwrap() as usize;
            let (glyphs, _) = index(&cff, at).unwrap();
            glyphs
                .iter()
                .map(|&(s, e)| cff[s..e].to_vec())
                .collect::<Vec<_>>()
        };
        let (old, new) = (charstrings(&data), charstrings(&small));
        let dir = TableDirectory::parse(&data, 0).unwrap();
        let cmap = Cmap::parse(dir.table(&data, Tag::new("cmap")).unwrap().unwrap()).unwrap();
        let g = |c: char| usize::from(cmap.glyph(u32::from(c)).unwrap());
        assert_eq!(old[g('f')], new[g('f')]);
        assert_ne!(old[g('x')], new[g('x')]);
        assert_eq!(new[g('x')].last(), Some(&14));
        // The ligature fi: a glyph no character maps to, kept.
        let kept: Vec<usize> = (0..old.len()).filter(|&k| old[k] == new[k]).collect();
        assert!(kept.len() > 5 && kept.len() < 40, "{kept:?}");
        let w = woff(&small).expect("WOFF");
        assert_eq!(&w[..4], b"wOFF");
        assert_eq!(u32_at(&w, 8), Some(w.len() as u32));
        assert_eq!(usize::from(u16_at(&w, 12).unwrap()), dir.tables.len());
        assert!(w.len() < data.len() / 2, "{} {}", w.len(), data.len());
    }

    #[test]
    fn dict_operands() {
        // 500 17 (CharStrings), as a two-byte integer.
        assert_eq!(dict_int(&[28, 1, 244, 17], 17), Some(500));
        assert_eq!(dict_int(&[139, 15, 247, 0, 17], 17), Some(108));
        assert_eq!(dict_int(&[139, 15], 17), None);
    }
}
