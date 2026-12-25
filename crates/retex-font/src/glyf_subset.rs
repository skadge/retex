//! TrueType (`glyf` outline) subsetting for PDF embedding.
//!
//! LuaTeX embeds fonts with TrueType outlines as a `CIDFontType2` with
//! `/CIDToGIDMap /Identity` and the subset font in a `FontFile2` stream.
//! The subset written here follows LuaTeX's output (observed with DejaVu,
//! Liberation, Tinos, Open Sans, Gentium and Lato), byte for byte:
//!
//! * **Glyph ids are kept.** Text is shown with the original glyph ids as
//!   CIDs, so every used glyph stays at its index; glyph 0 is always
//!   included. The font has as many glyphs as the largest index in the
//!   subset plus one; unused glyphs are empty.
//! * **Composite components are moved.** A component of a composite glyph
//!   that is not used itself is placed in the lowest free glyph index
//!   (above 0, not used and not yet given to another component), and the
//!   composite's component reference is rewritten. Components are
//!   collected breadth first: the used glyphs in increasing order, then the
//!   moved glyphs in the order they were placed (a moved composite's own
//!   components come after the components of all used glyphs). For
//!   `ǟ ȭ` in DejaVu Sans (`ǟ` = `adieresis` + `macron`, `adieresis` = `a` +
//!   `dieresis`; `ȭ` = `o` + `tilde_macron`, `tilde_macron` = `tilde` +
//!   `macron`), the glyphs 1–7 are `adieresis`, `macron`, `o`,
//!   `tilde_macron`, `a`, `dieresis`, `tilde`.
//! * **Tables:** `OS/2`, `cmap`, `cvt `, `fpgm`, `glyf`, `head`, `hhea`,
//!   `hmtx`, `loca`, `maxp`, `name` and `prep`, those the font has, in tag
//!   order (which is also the order of their data). `cmap`, `name`, `OS/2`
//!   and the hinting tables are copied unchanged; all other tables (`post`,
//!   `kern`, `GSUB`, `gasp`, `hdmx`, …) are dropped.
//! * `glyf` holds each glyph's data padded with zeros to a multiple of
//!   four bytes. `loca` uses the short format when the offsets fit.
//! * `head` gets a zero `checkSumAdjustment` and the new `indexToLocFormat`;
//!   `maxp` the new glyph count; `hhea` the new `numberOfHMetrics`.
//! * `hmtx` keeps the metrics of the glyphs in the subset; the others are
//!   0. The long metrics stop at the start of the trailing run of glyphs
//!   whose advance is the last glyph's, where glyphs outside the subset
//!   count as having any advance: for DejaVu Sans with glyphs ..., 184
//!   (advance 1253) and 5042 (advance 1290) the table has 186 long
//!   metrics, the last being (1290, 0).
//! * **Fonts with a `STAT` or `fvar` table** (variable fonts, and static
//!   instances that kept `STAT`, such as Lexend Bold) get rewritten glyphs,
//!   as found by adding or removing these tables in otherwise unchanged
//!   fonts: the glyph placement and all tables are as above, but the glyph
//!   in slot *n* is the original glyph *n* decomposed into a simple glyph
//!   (composites flattened, so the moved components are not referenced),
//!   with the original bounding box, no instructions, and the flags
//!   re-encoded (`OVERLAP_SIMPLE` dropped; a repeat count only for runs of
//!   three or more equal flags; coordinate deltas as "same", one byte when
//!   below 256, else two). An empty glyph in the subset becomes a glyph
//!   with no contours (12 zero bytes).
//! * Table records carry the checksum of the table and its unpadded
//!   length; every table starts on a four-byte boundary. The last table is
//!   not padded.

use std::collections::{BTreeSet, HashMap};

use crate::Error;
use crate::glyf::{Components, REPEAT, SimpleGlyph, loca_offsets};
use crate::reader::Reader;
use crate::sfnt::{TableDirectory, Tag};
use crate::work::Work;

/// The tables kept in the subset, in tag order.
const KEPT_TABLES: [&str; 12] = [
    "OS/2", "cmap", "cvt ", "fpgm", "glyf", "head", "hhea", "hmtx", "loca", "maxp", "name", "prep",
];

/// A TrueType subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyfSubset {
    /// The font program (the `FontFile2` stream content).
    pub data: Vec<u8>,
    /// The original glyph of each glyph index of the subset (`None` for
    /// empty slots).
    pub glyphs: Vec<Option<u16>>,
}

/// Writes the subset of font number `index` of `data` (an sfnt file or
/// collection) with the glyphs `used` (original glyph ids).
pub fn subset_glyf(data: &[u8], index: u32, used: &BTreeSet<u16>) -> Result<GlyfSubset, Error> {
    let dir = TableDirectory::parse(data, index)?;
    let req = |t: &str| -> Result<&[u8], Error> {
        dir.table(data, Tag::new(t))?
            .ok_or(Error::MissingTable(Tag::new(t)))
    };
    let head = req("head")?;
    let maxp = req("maxp")?;
    let hhea = req("hhea")?;
    let hmtx = req("hmtx")?;
    let loca = req("loca")?;
    let glyf = req("glyf")?;
    if head.len() < 54 || maxp.len() < 6 || hhea.len() < 36 {
        return Err(Error::Truncated);
    }
    let num_glyphs = crate::sfnt::parse_maxp(maxp)?;
    let long_loca = Reader::at(head, 50)?.i16()? != 0;
    let num_metrics = Reader::at(hhea, 34)?.u16()?;
    let metrics = crate::sfnt::Hmtx::parse(hmtx, num_metrics, num_glyphs)?;

    let offsets = loca_offsets(loca, long_loca, num_glyphs)?;
    let glyph_data = |g: u16| -> &[u8] {
        let (s, e) = (offsets[g as usize], offsets[g as usize + 1]);
        if e > s {
            glyf.get(s..e).unwrap_or(&[])
        } else {
            &[]
        }
    };

    // The glyph placement: used glyphs keep their index, components go to
    // free slots, breadth first.
    let mut new_of: HashMap<u16, u16> = HashMap::new();
    let mut occupied: BTreeSet<u16> = BTreeSet::new();
    let mut queue: Vec<u16> = Vec::new();
    for &g in std::iter::once(&0).chain(used.iter()) {
        if g < num_glyphs && occupied.insert(g) {
            new_of.insert(g, g);
            queue.push(g);
        }
    }
    queue.sort_unstable();
    let mut next_free: u16 = 1;
    let mut out_glyphs: HashMap<u16, Vec<u8>> = HashMap::new();
    let mut i = 0;
    while i < queue.len() {
        let g = queue[i];
        i += 1;
        let mut bytes = glyph_data(g).to_vec();
        if let Some(components) = Components::of(glyph_data(g)) {
            for component in components {
                let component = component?;
                let (c, pos) = (component.glyph, component.glyph_at);
                if c >= num_glyphs {
                    return Err(Error::Malformed("composite glyph component out of range"));
                }
                let n = match new_of.get(&c) {
                    Some(&n) => n,
                    None => {
                        while occupied.contains(&next_free) {
                            next_free = next_free
                                .checked_add(1)
                                .ok_or(Error::Malformed("too many glyphs in subset"))?;
                        }
                        let n = next_free;
                        occupied.insert(n);
                        new_of.insert(c, n);
                        queue.push(c);
                        n
                    }
                };
                bytes[pos..pos + 2].copy_from_slice(&n.to_be_bytes());
            }
        }
        out_glyphs.insert(new_of[&g], bytes);
    }
    if rewritten_glyphs(&dir) {
        // Each glyph of the subset is the decomposed glyph with the same
        // index in the original font (see the module documentation).
        let mut work = Work::font();
        for &n in &occupied {
            out_glyphs.insert(n, rewrite_glyph(&glyph_data, n, num_glyphs, &mut work)?);
        }
    }
    let count = occupied.iter().next_back().map_or(1, |&m| m as usize + 1);
    let mut glyphs = vec![None; count];
    for (&o, &n) in &new_of {
        glyphs[n as usize] = Some(o);
    }

    // glyf and loca.
    let mut new_glyf = Vec::new();
    let mut new_offsets = Vec::with_capacity(count + 1);
    for n in 0..count {
        new_offsets.push(new_glyf.len());
        if let Some(b) = out_glyphs.get(&(n as u16)) {
            new_glyf.extend_from_slice(b);
            new_glyf.resize(new_glyf.len().next_multiple_of(4), 0);
        }
    }
    new_offsets.push(new_glyf.len());
    let short = new_glyf.len() <= 0x1FFFE;
    let mut new_loca = Vec::with_capacity((count + 1) * if short { 2 } else { 4 });
    for &o in &new_offsets {
        if short {
            new_loca.extend_from_slice(&((o / 2) as u16).to_be_bytes());
        } else {
            new_loca.extend_from_slice(&(o as u32).to_be_bytes());
        }
    }

    // hmtx.
    let metric = |n: usize| -> Option<(u16, i16)> {
        glyphs[n].map(|o| {
            (
                metrics.advances.get(o as usize).copied().unwrap_or(0),
                metrics.lsbs.get(o as usize).copied().unwrap_or(0),
            )
        })
    };
    let last_advance = metric(count - 1).map_or(0, |m| m.0);
    // The first index of the trailing run with the last advance.
    let mut run_start = count - 1;
    while run_start > 0 {
        match metric(run_start - 1) {
            Some((a, _)) if a != last_advance => break,
            _ => run_start -= 1,
        }
    }
    let long = run_start + 1;
    let mut new_hmtx = Vec::with_capacity(long * 4 + (count - long) * 2);
    for n in 0..count {
        let m = metric(n);
        if n < long {
            let (a, l) = m.unwrap_or(if n + 1 == long {
                (last_advance, 0)
            } else {
                (0, 0)
            });
            new_hmtx.extend_from_slice(&a.to_be_bytes());
            new_hmtx.extend_from_slice(&l.to_be_bytes());
        } else {
            new_hmtx.extend_from_slice(&m.map_or(0, |m| m.1).to_be_bytes());
        }
    }

    let mut new_head = head.to_vec();
    new_head[8..12].copy_from_slice(&[0; 4]);
    new_head[50..52].copy_from_slice(&(if short { 0i16 } else { 1 }).to_be_bytes());
    let mut new_maxp = maxp.to_vec();
    new_maxp[4..6].copy_from_slice(&(count as u16).to_be_bytes());
    let mut new_hhea = hhea.to_vec();
    new_hhea[34..36].copy_from_slice(&(long as u16).to_be_bytes());

    let mut tables: Vec<(&str, &[u8])> = Vec::new();
    for t in KEPT_TABLES {
        let d: &[u8] = match t {
            "glyf" => &new_glyf,
            "loca" => &new_loca,
            "hmtx" => &new_hmtx,
            "head" => &new_head,
            "maxp" => &new_maxp,
            "hhea" => &new_hhea,
            _ => match dir.table(data, Tag::new(t))? {
                Some(d) => d,
                None => continue,
            },
        };
        tables.push((t, d));
    }
    Ok(GlyfSubset {
        data: write_sfnt(dir.version.0, &tables),
        glyphs,
    })
}

/// Whether the glyphs of the subset are rewritten: for fonts with a `STAT`
/// or an `fvar` table (see the module documentation).
fn rewritten_glyphs(dir: &TableDirectory) -> bool {
    dir.tables
        .iter()
        .any(|t| t.tag == Tag::new("STAT") || t.tag == Tag::new("fvar"))
}

/// Decodes glyph `g`, resolving composite glyphs into their components'
/// contours.
fn decode_outline<'a>(
    glyph_data: &impl Fn(u16) -> &'a [u8],
    g: u16,
    num_glyphs: u16,
    depth: u8,
    work: &mut Work,
) -> Result<SimpleGlyph<'a>, Error> {
    if depth > 16 || g >= num_glyphs {
        return Err(Error::Malformed("composite glyph nesting"));
    }
    let data = glyph_data(g);
    work.charge(data.len())?;
    let mut out = SimpleGlyph::default();
    if data.len() < 10 {
        return Ok(out);
    }
    let Some(components) = Components::of(data) else {
        return SimpleGlyph::parse(data);
    };
    for c in components {
        let c = c?;
        let mut part = decode_outline(glyph_data, c.glyph, num_glyphs, depth + 1, work)?;
        work.charge(part.points.len())?;
        let m = c.matrix();
        let scaled = |[xx, xy, yx, yy]: [f64; 4], x: i32, y: i32| {
            let (x, y) = (f64::from(x), f64::from(y));
            (
                (xx * x + yx * y).round() as i32,
                (xy * x + yy * y).round() as i32,
            )
        };
        if let Some(m) = m {
            for p in &mut part.points {
                (p.0, p.1) = scaled(m, p.0, p.1);
            }
        }
        let (dx, dy) = match (c.offset(), m) {
            (Some((x, y)), Some(m)) if c.scales_offset() => scaled(m, x, y),
            (Some(d), _) => d,
            (None, _) => {
                // Point matching: the component's point goes onto the
                // parent's.
                let parent = out.points.get(c.args.0 as usize);
                let child = part.points.get(c.args.1 as usize);
                match (parent, child) {
                    (Some(p), Some(q)) => (p.0 - q.0, p.1 - q.1),
                    _ => (0, 0),
                }
            }
        };
        let base = out.points.len();
        out.points
            .extend(part.points.iter().map(|&(x, y, on)| (x + dx, y + dy, on)));
        out.ends.extend(part.ends.iter().map(|&e| e + base));
    }
    Ok(out)
}

/// The glyph `g` as a simple glyph without instructions: composite glyphs
/// are decomposed, the flags re-encoded (dropping `OVERLAP_SIMPLE`), and an
/// empty glyph becomes a glyph with no contours (12 zero bytes).
fn rewrite_glyph<'a>(
    glyph_data: &impl Fn(u16) -> &'a [u8],
    g: u16,
    num_glyphs: u16,
    work: &mut Work,
) -> Result<Vec<u8>, Error> {
    let o = decode_outline(glyph_data, g, num_glyphs, 0, work)?;
    let mut out = Vec::new();
    out.extend_from_slice(&(o.ends.len() as i16).to_be_bytes());
    // The bounding box stored in the original glyph (for Lexend Bold's
    // composite "b" + "acute", one unit below the topmost control point).
    match glyph_data(g).get(2..10) {
        Some(b) => out.extend_from_slice(b),
        None => out.extend_from_slice(&[0; 8]),
    }
    for &e in &o.ends {
        out.extend_from_slice(&(e as u16).to_be_bytes());
    }
    out.extend_from_slice(&[0, 0]);
    let (flags, xs, ys) = o.point_data();
    let mut i = 0;
    while i < flags.len() {
        let f = flags[i];
        let mut run = 0;
        while run < 255 && i + 1 + run < flags.len() && flags[i + 1 + run] == f {
            run += 1;
        }
        // Two equal flags are written out; three or more use a repeat.
        if run >= 2 {
            out.push(f | REPEAT);
            out.push(run as u8);
            i += 1 + run;
        } else {
            out.push(f);
            i += 1;
        }
    }
    out.extend_from_slice(&xs);
    out.extend_from_slice(&ys);
    Ok(out)
}

/// The sfnt checksum of a table: the sum of its big-endian 32-bit words,
/// zero-padded.
fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |s, c| {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        s.wrapping_add(u32::from_be_bytes(w))
    })
}

/// Writes an sfnt file with `tables` (tag, data), in the given order.
pub(crate) fn write_sfnt(version: [u8; 4], tables: &[(&str, &[u8])]) -> Vec<u8> {
    let n = tables.len() as u16;
    let entry_selector = if n == 0 {
        0
    } else {
        15 - n.leading_zeros() as u16
    };
    let search_range = 16u16 << entry_selector;
    let mut out = Vec::new();
    out.extend_from_slice(&version);
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&(n * 16).wrapping_sub(search_range).to_be_bytes());
    let mut offset = 12 + 16 * tables.len();
    for (tag, d) in tables {
        out.extend_from_slice(&Tag::new(tag).0);
        out.extend_from_slice(&checksum(d).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(d.len() as u32).to_be_bytes());
        offset += d.len().next_multiple_of(4);
    }
    for (i, (_, d)) in tables.iter().enumerate() {
        out.extend_from_slice(d);
        if i + 1 < tables.len() {
            out.resize(out.len().next_multiple_of(4), 0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal TrueType font: glyph 0 (simple), 1 (simple, 6 bytes),
    /// 2 = composite of 1, 3 = composite of 2 and 1.
    fn font() -> Vec<u8> {
        let simple0 = [0u8, 1, 0, 0, 0, 0, 0, 10, 0, 10, 0, 0, 0, 0, 0, 1, 0, 0];
        let simple1 = [0u8, 0, 0, 0, 0, 0, 0, 5, 0, 5];
        let comp2 = [0xffu8, 0xff, 0, 0, 0, 0, 0, 5, 0, 5, 0x00, 0x02, 0, 1, 3, 4];
        let comp3 = [
            0xffu8, 0xff, 0, 0, 0, 0, 0, 5, 0, 5, 0x00, 0x23, 0, 2, 0, 1, 0, 2, 0x00, 0x02, 0, 1,
            0, 0,
        ];
        let mut glyf = Vec::new();
        let mut loca = Vec::new();
        for g in [&simple0[..], &simple1[..], &comp2[..], &comp3[..]] {
            loca.extend_from_slice(&((glyf.len() / 2) as u16).to_be_bytes());
            glyf.extend_from_slice(g);
        }
        loca.extend_from_slice(&((glyf.len() / 2) as u16).to_be_bytes());
        let mut head = vec![0u8; 54];
        head[8..12].copy_from_slice(&[1, 2, 3, 4]);
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        let mut maxp = vec![0u8, 0, 0x50, 0];
        maxp.extend_from_slice(&4u16.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[34..36].copy_from_slice(&4u16.to_be_bytes());
        let mut hmtx = Vec::new();
        for (a, l) in [(500u16, 1i16), (600, 2), (700, 3), (800, 4)] {
            hmtx.extend_from_slice(&a.to_be_bytes());
            hmtx.extend_from_slice(&l.to_be_bytes());
        }
        let post = vec![0u8; 32];
        write_sfnt(
            [0, 1, 0, 0],
            &[
                ("glyf", &glyf),
                ("head", &head),
                ("hhea", &hhea),
                ("hmtx", &hmtx),
                ("loca", &loca),
                ("maxp", &maxp),
                ("post", &post),
            ],
        )
    }

    /// Glyph k uses glyph k + 1 twenty times, up to glyph 12.
    #[test]
    fn nested_components_are_limited() {
        let glyphs: Vec<Vec<u8>> = (1..13u8)
            .map(|next| {
                let mut g = vec![0xff, 0xff, 0, 0, 0, 0, 0, 5, 0, 5];
                for more in (0..20u8).rev() {
                    let flags = if more > 0 { 0x22 } else { 2 };
                    g.extend([0, flags, 0, next, 0, 0]);
                }
                g
            })
            .collect();
        let data = |g: u16| glyphs.get(usize::from(g)).map_or(&[][..], Vec::as_slice);
        let mut work = Work::glyph();
        assert!(decode_outline(&data, 10, 13, 0, &mut work).is_ok());
        assert!(decode_outline(&data, 0, 13, 0, &mut work).is_err());
    }

    #[test]
    fn components_move_to_free_slots_breadth_first() {
        let data = font();
        let used: BTreeSet<u16> = [3].into_iter().collect();
        let sub = subset_glyf(&data, 0, &used).unwrap();
        // 3 uses 2 and 1: 2 -> slot 1, 1 -> slot 2.
        assert_eq!(sub.glyphs, vec![Some(0), Some(2), Some(1), Some(3)]);
        let f = crate::OpenTypeFont::parse(&sub.data, 0).unwrap();
        assert_eq!(f.num_glyphs, 4);
        assert_eq!(f.head.index_to_loc_format, 0);
        assert_eq!(f.hmtx.advances, vec![500, 700, 600, 800]);
        let dir = TableDirectory::parse(&sub.data, 0).unwrap();
        let tags: Vec<String> = dir.tables.iter().map(|t| t.tag.as_str()).collect();
        assert_eq!(tags, ["glyf", "head", "hhea", "hmtx", "loca", "maxp"]);
        let glyf = dir.table(&sub.data, Tag::new("glyf")).unwrap().unwrap();
        // Glyph 3's components now point at 1 (was 2) and 2 (was 1).
        let loca = dir.table(&sub.data, Tag::new("loca")).unwrap().unwrap();
        let o3 = u16::from_be_bytes([loca[6], loca[7]]) as usize * 2;
        assert_eq!(&glyf[o3 + 12..o3 + 14], &[0, 1]);
        assert_eq!(&glyf[o3 + 18..o3 + 20], &[0, 2]);
        // Glyph 2 (in slot 1) points at slot 2.
        let o1 = u16::from_be_bytes([loca[2], loca[3]]) as usize * 2;
        assert_eq!(&glyf[o1 + 12..o1 + 14], &[0, 2]);
        // Padding to four bytes: glyph 0 (18 bytes) takes 20.
        assert_eq!(u16::from_be_bytes([loca[2], loca[3]]), 10);
        let head = dir.table(&sub.data, Tag::new("head")).unwrap().unwrap();
        assert_eq!(&head[8..12], &[0; 4]);
        for t in &dir.tables {
            let d = dir.table(&sub.data, t.tag).unwrap().unwrap();
            assert_eq!(t.offset % 4, 0);
            let rec = &sub.data[12..];
            let i = dir.tables.iter().position(|x| x.tag == t.tag).unwrap();
            let cs = u32::from_be_bytes(rec[16 * i + 4..16 * i + 8].try_into().unwrap());
            assert_eq!(cs, checksum(d));
        }
    }

    #[test]
    fn unused_glyphs_are_empty_and_metrics_compressed() {
        let data = font();
        let used: BTreeSet<u16> = [1].into_iter().collect();
        let sub = subset_glyf(&data, 0, &used).unwrap();
        assert_eq!(sub.glyphs, vec![Some(0), Some(1)]);
        let dir = TableDirectory::parse(&sub.data, 0).unwrap();
        let hhea = dir.table(&sub.data, Tag::new("hhea")).unwrap().unwrap();
        assert_eq!(&hhea[34..36], &[0, 2]);
        // Glyph 0 alone, then a gap and glyph 3 with glyph 0's advance:
        // the trailing run starts right after glyph 0.
        let used: BTreeSet<u16> = [3].into_iter().collect();
        let sub = subset_glyf(&data, 0, &used).unwrap();
        let f = crate::OpenTypeFont::parse(&sub.data, 0).unwrap();
        assert_eq!(f.hhea.number_of_h_metrics, 4);
    }

    #[test]
    fn checksums() {
        assert_eq!(checksum(&[0, 0, 0, 1, 0, 0, 0, 2]), 3);
        assert_eq!(checksum(&[1]), 0x0100_0000);
    }
}
