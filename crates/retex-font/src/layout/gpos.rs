//! Glyph positioning (`GPOS`) subtables.

use super::common::{ClassDef, Context, Coverage};
use crate::Error;
use crate::reader::Reader;

/// A value record (device tables are ignored).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValueRecord {
    /// Horizontal placement.
    pub x_placement: i16,
    /// Vertical placement.
    pub y_placement: i16,
    /// Horizontal advance adjustment.
    pub x_advance: i16,
    /// Vertical advance adjustment.
    pub y_advance: i16,
}

impl ValueRecord {
    /// Whether all fields are zero.
    pub fn is_zero(&self) -> bool {
        *self == ValueRecord::default()
    }

    fn parse(r: &mut Reader<'_>, format: u16) -> Result<ValueRecord, Error> {
        let mut v = ValueRecord::default();
        if format & 1 != 0 {
            v.x_placement = r.i16()?;
        }
        if format & 2 != 0 {
            v.y_placement = r.i16()?;
        }
        if format & 4 != 0 {
            v.x_advance = r.i16()?;
        }
        if format & 8 != 0 {
            v.y_advance = r.i16()?;
        }
        // Device / variation table offsets.
        for bit in [0x10, 0x20, 0x40, 0x80] {
            if format & bit != 0 {
                r.u16()?;
            }
        }
        Ok(v)
    }
}

/// An anchor point.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Anchor {
    /// X coordinate in font units.
    pub x: i16,
    /// Y coordinate in font units.
    pub y: i16,
}

fn anchor(data: &[u8], offset: usize) -> Result<Option<Anchor>, Error> {
    let mut r = Reader::at(data, offset)?;
    let _format = r.u16()?;
    Ok(Some(Anchor {
        x: r.i16()?,
        y: r.i16()?,
    }))
}

/// A mark record: the mark's class and anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkRecord {
    /// The mark class.
    pub class: u16,
    /// The mark anchor.
    pub anchor: Anchor,
}

/// A `GPOS` subtable.
#[derive(Debug, Clone, PartialEq)]
pub enum GposSubtable {
    /// Type 1: adjust single glyphs.
    Single {
        /// Covered glyphs.
        coverage: Coverage,
        /// One value (format 1) or one per coverage index (format 2).
        values: Vec<ValueRecord>,
    },
    /// Type 2 format 1: adjust specific glyph pairs.
    PairGlyphs {
        /// Coverage of first glyphs.
        coverage: Coverage,
        /// Pair sets by coverage index, as `(start, length)` ranges of
        /// `pairs`.
        sets: Vec<(u32, u32)>,
        /// All pairs: `(second glyph, first value, second value)`, sorted
        /// by second glyph within each set.
        pairs: Vec<(u16, ValueRecord, ValueRecord)>,
    },
    /// Type 2 format 2: adjust glyph pairs by class.
    PairClasses {
        /// Coverage of first glyphs.
        coverage: Coverage,
        /// Classes of first glyphs.
        class1: ClassDef,
        /// Classes of second glyphs.
        class2: ClassDef,
        /// Number of second classes.
        class2_count: u16,
        /// `class1 × class2` matrix of value pairs.
        values: Vec<(ValueRecord, ValueRecord)>,
    },
    /// Type 3: cursive attachment (`(entry, exit)` per coverage index).
    Cursive {
        /// Covered glyphs.
        coverage: Coverage,
        /// Entry and exit anchors.
        anchors: Vec<(Option<Anchor>, Option<Anchor>)>,
    },
    /// Types 4 and 6: attach marks to bases (or to marks).
    MarkToBase {
        /// Mark coverage.
        marks: Coverage,
        /// Base coverage.
        bases: Coverage,
        /// Mark records by mark coverage index.
        mark_records: Vec<MarkRecord>,
        /// Base anchors by base coverage index, then mark class.
        base_anchors: Vec<Vec<Option<Anchor>>>,
    },
    /// Type 5: attach marks to ligature components.
    MarkToLigature {
        /// Mark coverage.
        marks: Coverage,
        /// Ligature coverage.
        ligatures: Coverage,
        /// Mark records by mark coverage index.
        mark_records: Vec<MarkRecord>,
        /// Anchors by ligature coverage index, component, mark class.
        lig_anchors: Vec<Vec<Vec<Option<Anchor>>>>,
    },
    /// Types 7 and 8: contextual positioning.
    Context(Context),
    /// A subtable type this crate does not handle.
    Unsupported(u16),
}

fn mark_array(data: &[u8], offset: usize) -> Result<Vec<MarkRecord>, Error> {
    let mut r = Reader::at(data, offset)?;
    let n = r.u16()?;
    let mut out = Vec::with_capacity(n as usize);
    crate::reader::charge(n)?;
    for _ in 0..n {
        let class = r.u16()?;
        let ao = r.u16()? as usize;
        let anchor = anchor(data, offset + ao)?.unwrap_or_default();
        out.push(MarkRecord { class, anchor });
    }
    Ok(out)
}

fn anchor_matrix(
    data: &[u8],
    offset: usize,
    classes: usize,
    r: &mut Reader<'_>,
) -> Result<Vec<Option<Anchor>>, Error> {
    let mut row = Vec::with_capacity(classes);
    crate::reader::charge(classes)?;
    for _ in 0..classes {
        let o = r.u16()? as usize;
        row.push(if o == 0 {
            None
        } else {
            anchor(data, offset + o)?
        });
    }
    Ok(row)
}

/// Parses a `GPOS` subtable of lookup type `kind` at `offset`.
pub(crate) fn parse(data: &[u8], offset: usize, kind: u16) -> Result<GposSubtable, Error> {
    let mut r = Reader::at(data, offset)?;
    match kind {
        1 => {
            let format = r.u16()?;
            let coverage = Coverage::parse(data, offset + r.u16()? as usize)?;
            let vf = r.u16()?;
            let values = match format {
                1 => vec![ValueRecord::parse(&mut r, vf)?],
                2 => {
                    let n = r.u16()?;
                    let mut v = Vec::with_capacity(n as usize);
                    crate::reader::charge(n)?;
                    for _ in 0..n {
                        v.push(ValueRecord::parse(&mut r, vf)?);
                    }
                    v
                }
                _ => return Err(Error::Malformed("unknown single positioning format")),
            };
            Ok(GposSubtable::Single { coverage, values })
        }
        2 => {
            let format = r.u16()?;
            let coverage = Coverage::parse(data, offset + r.u16()? as usize)?;
            let vf1 = r.u16()?;
            let vf2 = r.u16()?;
            match format {
                1 => {
                    let n = r.u16()?;
                    let mut sets = Vec::with_capacity(n as usize);
                    let mut pairs = Vec::new();
                    crate::reader::charge(n)?;
                    for _ in 0..n {
                        let so = offset + r.u16()? as usize;
                        let mut s = Reader::at(data, so)?;
                        let m = s.u16()?;
                        let start = pairs.len() as u32;
                        if vf1 == 4 && vf2 == 0 {
                            // The common case: first glyph's advance only.
                            let b = s.bytes(4 * m as usize)?;
                            pairs.extend(b.chunks_exact(4).map(|c| {
                                let v = ValueRecord {
                                    x_advance: i16::from_be_bytes([c[2], c[3]]),
                                    ..ValueRecord::default()
                                };
                                (u16::from_be_bytes([c[0], c[1]]), v, ValueRecord::default())
                            }));
                        } else {
                            crate::reader::charge(m)?;
                            for _ in 0..m {
                                let g = s.u16()?;
                                let v1 = ValueRecord::parse(&mut s, vf1)?;
                                let v2 = ValueRecord::parse(&mut s, vf2)?;
                                pairs.push((g, v1, v2));
                            }
                        }
                        sets.push((start, u32::from(m)));
                    }
                    Ok(GposSubtable::PairGlyphs {
                        coverage,
                        sets,
                        pairs,
                    })
                }
                2 => {
                    let class1 = ClassDef::parse(data, offset + r.u16()? as usize)?;
                    let class2 = ClassDef::parse(data, offset + r.u16()? as usize)?;
                    let c1 = r.u16()?;
                    let class2_count = r.u16()?;
                    let total = c1 as usize * class2_count as usize;
                    let mut values = Vec::with_capacity(total);
                    crate::reader::charge(total)?;
                    for _ in 0..total {
                        let v1 = ValueRecord::parse(&mut r, vf1)?;
                        let v2 = ValueRecord::parse(&mut r, vf2)?;
                        values.push((v1, v2));
                    }
                    Ok(GposSubtable::PairClasses {
                        coverage,
                        class1,
                        class2,
                        class2_count,
                        values,
                    })
                }
                _ => Err(Error::Malformed("unknown pair positioning format")),
            }
        }
        3 => {
            let _format = r.u16()?;
            let coverage = Coverage::parse(data, offset + r.u16()? as usize)?;
            let n = r.u16()?;
            let mut anchors = Vec::with_capacity(n as usize);
            crate::reader::charge(n)?;
            for _ in 0..n {
                let en = r.u16()? as usize;
                let ex = r.u16()? as usize;
                let en = if en == 0 {
                    None
                } else {
                    anchor(data, offset + en)?
                };
                let ex = if ex == 0 {
                    None
                } else {
                    anchor(data, offset + ex)?
                };
                anchors.push((en, ex));
            }
            Ok(GposSubtable::Cursive { coverage, anchors })
        }
        4 | 6 => {
            let _format = r.u16()?;
            let marks = Coverage::parse(data, offset + r.u16()? as usize)?;
            let bases = Coverage::parse(data, offset + r.u16()? as usize)?;
            let classes = r.u16()? as usize;
            let mark_records = mark_array(data, offset + r.u16()? as usize)?;
            let bo = offset + r.u16()? as usize;
            let mut b = Reader::at(data, bo)?;
            let n = b.u16()?;
            let mut base_anchors = Vec::with_capacity(n as usize);
            crate::reader::charge(n)?;
            for _ in 0..n {
                base_anchors.push(anchor_matrix(data, bo, classes, &mut b)?);
            }
            Ok(GposSubtable::MarkToBase {
                marks,
                bases,
                mark_records,
                base_anchors,
            })
        }
        5 => {
            let _format = r.u16()?;
            let marks = Coverage::parse(data, offset + r.u16()? as usize)?;
            let ligatures = Coverage::parse(data, offset + r.u16()? as usize)?;
            let classes = r.u16()? as usize;
            let mark_records = mark_array(data, offset + r.u16()? as usize)?;
            let lo = offset + r.u16()? as usize;
            let mut l = Reader::at(data, lo)?;
            let n = l.u16()?;
            let mut lig_anchors = Vec::with_capacity(n as usize);
            crate::reader::charge(n)?;
            for _ in 0..n {
                let ao = lo + l.u16()? as usize;
                let mut a = Reader::at(data, ao)?;
                let comps = a.u16()?;
                let mut lig = Vec::with_capacity(comps as usize);
                crate::reader::charge(comps)?;
                for _ in 0..comps {
                    lig.push(anchor_matrix(data, ao, classes, &mut a)?);
                }
                lig_anchors.push(lig);
            }
            Ok(GposSubtable::MarkToLigature {
                marks,
                ligatures,
                mark_records,
                lig_anchors,
            })
        }
        7 => Ok(GposSubtable::Context(Context::parse_plain(data, offset)?)),
        8 => Ok(GposSubtable::Context(Context::parse_chained(data, offset)?)),
        k => Ok(GposSubtable::Unsupported(k)),
    }
}
