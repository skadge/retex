//! OpenType layout tables: `GSUB`, `GPOS` and `GDEF`.
//!
//! Lookups are parsed into owned structures once, when the font is loaded,
//! so that shaping does not re-decode the binary tables.

pub mod common;
pub mod gpos;
pub mod gsub;

pub use common::{
    ClassDef, Context, Coverage, Feature, Gdef, LangSys, LayoutTable, Lookup, Script,
};
pub use gpos::{Anchor, GposSubtable, ValueRecord};
pub use gsub::{GsubSubtable, Ligature};

/// A parsed `GSUB` table.
pub type Gsub = LayoutTable<GsubSubtable>;
/// A parsed `GPOS` table.
pub type Gpos = LayoutTable<GposSubtable>;

/// The parsing work allowed for a table of `len` bytes (see
/// [`crate::reader::with_budget`]): real fonts share subtables, but they
/// need far less than this (at most a few units per byte).
pub(crate) fn budget(len: usize) -> usize {
    len.saturating_mul(8).saturating_add(1 << 18)
}

/// Parses a `GSUB` table.
pub fn parse_gsub(data: &[u8]) -> Result<Gsub, crate::Error> {
    crate::reader::with_budget(budget(data.len()), || {
        LayoutTable::parse(data, 7, gsub::parse)
    })
}

/// Parses a `GPOS` table.
pub fn parse_gpos(data: &[u8]) -> Result<Gpos, crate::Error> {
    crate::reader::with_budget(budget(data.len()), || {
        LayoutTable::parse(data, 9, gpos::parse)
    })
}

#[cfg(test)]
mod tests {
    /// A `GSUB` with a script but no lookup list (null offset), as in
    /// several Noto fonts (NotoSansTagalog): it parses, with no lookups.
    #[test]
    fn null_lookup_list() {
        let data = [
            0x00, 0x01, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x1c, 0x00, 0x00, 0x00, 0x01, 0x74, 0x67,
            0x6c, 0x67, 0x00, 0x08, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00,
            0x00, 0x00,
        ];
        let gsub = super::parse_gsub(&data).expect("parses");
        assert!(gsub.lookups.is_empty());
        assert_eq!(gsub.scripts.len(), 1);
    }

    /// A subtable that cannot be read (here a coverage table of unknown
    /// format, as reached through the overflowed offsets of
    /// chandas1-2.ttf) is left out of its lookup; the table still parses.
    #[test]
    fn broken_subtable_is_skipped() {
        let data = [
            0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0a, // header
            0x00, 0x01, 0x00, 0x04, // lookup list
            0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0x0a, 0x00, 0x1c, // lookup
            0x00, 0x01, 0x00, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // broken pair pos
            0x00, 0x98, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // its coverage
            0x00, 0x01, 0x00, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // pair pos
            0x00, 0x01, 0x00, 0x00, // its coverage
        ];
        let gpos = super::parse_gpos(&data).expect("parses");
        assert_eq!(gpos.lookups.len(), 1);
        assert_eq!(gpos.lookups[0].subtables.len(), 1);
    }

    /// A null class definition offset in a context subtable is an empty
    /// definition, not the subtable itself read as one.
    #[test]
    fn null_class_def_offset() {
        let data = [0x00, 0x02, 0x00, 0x00];
        assert!(matches!(
            super::common::ClassDef::parse_at(&data, 2, 0),
            Ok(super::common::ClassDef::Empty)
        ));
    }

    /// A `GSUB` table whose scripts all share one script table, whose
    /// languages all share one language system of `n` features.
    fn shared_gsub(n: u16) -> Vec<u8> {
        let mut t = Vec::new();
        let be = |t: &mut Vec<u8>, v: u16| t.extend_from_slice(&v.to_be_bytes());
        // Header: version 1.0, script list at 10, no features or lookups.
        for v in [1, 0, 10, 0, 0] {
            be(&mut t, v);
        }
        let script = 2 + 6 * n;
        be(&mut t, n);
        for _ in 0..n {
            t.extend_from_slice(b"latn");
            be(&mut t, script);
        }
        // The script table: no default, n languages, all the same.
        let lang = 4 + 6 * n;
        be(&mut t, 0);
        be(&mut t, n);
        for _ in 0..n {
            t.extend_from_slice(b"DEU ");
            be(&mut t, lang);
        }
        // The language system: n features.
        be(&mut t, 0);
        be(&mut t, 0xFFFF);
        be(&mut t, n);
        for i in 0..n {
            be(&mut t, i);
        }
        // An empty lookup list.
        let lookups = t.len() as u16;
        t[8..10].copy_from_slice(&lookups.to_be_bytes());
        be(&mut t, 0);
        t
    }

    #[test]
    fn shared_subtables_have_a_budget() {
        // 3000 scripts × 3000 languages × 3000 features: 2.7e10 copies
        // without the budget.
        let start = std::time::Instant::now();
        assert!(matches!(
            super::parse_gsub(&shared_gsub(3000)),
            Err(crate::Error::Malformed(_))
        ));
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        // A little sharing is fine.
        let gsub = super::parse_gsub(&shared_gsub(10)).unwrap();
        assert_eq!(gsub.scripts.len(), 10);
    }
}
