//! Glyph substitution (`GSUB`) subtables.

use super::common::{Context, Coverage};
use crate::Error;
use crate::reader::Reader;

/// A ligature: the glyph that replaces a component sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ligature {
    /// The ligature glyph.
    pub glyph: u16,
    /// Components after the first one.
    pub components: Vec<u16>,
}

/// A `GSUB` subtable.
#[derive(Debug, Clone, PartialEq)]
pub enum GsubSubtable {
    /// Type 1 format 1: add a delta to the glyph id.
    SingleDelta {
        /// Covered glyphs.
        coverage: Coverage,
        /// Delta (modulo 65536).
        delta: i16,
    },
    /// Type 1 format 2: one substitute per covered glyph.
    SingleList {
        /// Covered glyphs.
        coverage: Coverage,
        /// Substitutes by coverage index.
        substitutes: Vec<u16>,
    },
    /// Type 2: replace a glyph by a sequence.
    Multiple {
        /// Covered glyphs.
        coverage: Coverage,
        /// Sequences by coverage index.
        sequences: Vec<Vec<u16>>,
    },
    /// Type 3: choose one of several alternates.
    Alternate {
        /// Covered glyphs.
        coverage: Coverage,
        /// Alternate sets by coverage index.
        alternates: Vec<Vec<u16>>,
    },
    /// Type 4: replace a sequence by a ligature.
    Ligature {
        /// Coverage of first components.
        coverage: Coverage,
        /// Ligature sets by coverage index, in preference order.
        sets: Vec<Vec<Ligature>>,
    },
    /// Types 5 and 6: contextual substitution.
    Context(Context),
    /// Type 8: reverse chaining single substitution.
    ReverseChain {
        /// Covered glyphs.
        coverage: Coverage,
        /// Backtrack coverages, nearest first.
        backtrack: Vec<Coverage>,
        /// Lookahead coverages.
        lookahead: Vec<Coverage>,
        /// Substitutes by coverage index.
        substitutes: Vec<u16>,
    },
    /// A subtable type this crate does not handle.
    Unsupported(u16),
}

fn arrays_at(data: &[u8], base: usize, r: &mut Reader<'_>) -> Result<Vec<Vec<u16>>, Error> {
    let n = r.u16()?;
    let mut out = Vec::with_capacity(n as usize);
    crate::reader::charge(n)?;
    for _ in 0..n {
        let o = base + r.u16()? as usize;
        let mut s = Reader::at(data, o)?;
        let m = s.u16()?;
        let mut v = Vec::with_capacity(m as usize);
        crate::reader::charge(m)?;
        for _ in 0..m {
            v.push(s.u16()?);
        }
        out.push(v);
    }
    Ok(out)
}

/// Parses a `GSUB` subtable of lookup type `kind` at `offset`.
pub(crate) fn parse(data: &[u8], offset: usize, kind: u16) -> Result<GsubSubtable, Error> {
    let mut r = Reader::at(data, offset)?;
    match kind {
        1 => {
            let format = r.u16()?;
            let coverage = Coverage::parse(data, offset + r.u16()? as usize)?;
            match format {
                1 => Ok(GsubSubtable::SingleDelta {
                    coverage,
                    delta: r.i16()?,
                }),
                2 => {
                    let n = r.u16()?;
                    let mut substitutes = Vec::with_capacity(n as usize);
                    crate::reader::charge(n)?;
                    for _ in 0..n {
                        substitutes.push(r.u16()?);
                    }
                    Ok(GsubSubtable::SingleList {
                        coverage,
                        substitutes,
                    })
                }
                _ => Err(Error::Malformed("unknown single substitution format")),
            }
        }
        2 | 3 => {
            let _format = r.u16()?;
            let coverage = Coverage::parse(data, offset + r.u16()? as usize)?;
            let arrays = arrays_at(data, offset, &mut r)?;
            Ok(if kind == 2 {
                GsubSubtable::Multiple {
                    coverage,
                    sequences: arrays,
                }
            } else {
                GsubSubtable::Alternate {
                    coverage,
                    alternates: arrays,
                }
            })
        }
        4 => {
            let _format = r.u16()?;
            let coverage = Coverage::parse(data, offset + r.u16()? as usize)?;
            let n = r.u16()?;
            let mut sets = Vec::with_capacity(n as usize);
            crate::reader::charge(n)?;
            for _ in 0..n {
                let so = offset + r.u16()? as usize;
                let mut s = Reader::at(data, so)?;
                let m = s.u16()?;
                let mut set = Vec::with_capacity(m as usize);
                crate::reader::charge(m)?;
                for _ in 0..m {
                    let lo = so + s.u16()? as usize;
                    let mut l = Reader::at(data, lo)?;
                    let glyph = l.u16()?;
                    let count = l.u16()? as usize;
                    crate::reader::charge(count)?;
                    let mut components = Vec::with_capacity(count.saturating_sub(1));
                    for _ in 1..count {
                        components.push(l.u16()?);
                    }
                    set.push(Ligature { glyph, components });
                }
                sets.push(set);
            }
            Ok(GsubSubtable::Ligature { coverage, sets })
        }
        5 => Ok(GsubSubtable::Context(Context::parse_plain(data, offset)?)),
        6 => Ok(GsubSubtable::Context(Context::parse_chained(data, offset)?)),
        8 => {
            let _format = r.u16()?;
            let coverage = Coverage::parse(data, offset + r.u16()? as usize)?;
            let nb = r.u16()?;
            let mut backtrack = Vec::new();
            crate::reader::charge(nb)?;
            for _ in 0..nb {
                backtrack.push(Coverage::parse(data, offset + r.u16()? as usize)?);
            }
            let na = r.u16()?;
            let mut lookahead = Vec::new();
            crate::reader::charge(na)?;
            for _ in 0..na {
                lookahead.push(Coverage::parse(data, offset + r.u16()? as usize)?);
            }
            let n = r.u16()?;
            let mut substitutes = Vec::with_capacity(n as usize);
            crate::reader::charge(n)?;
            for _ in 0..n {
                substitutes.push(r.u16()?);
            }
            Ok(GsubSubtable::ReverseChain {
                coverage,
                backtrack,
                lookahead,
                substitutes,
            })
        }
        k => Ok(GsubSubtable::Unsupported(k)),
    }
}
