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

/// Parses a `GSUB` table.
pub fn parse_gsub(data: &[u8]) -> Result<Gsub, crate::Error> {
    LayoutTable::parse(data, 7, gsub::parse)
}

/// Parses a `GPOS` table.
pub fn parse_gpos(data: &[u8]) -> Result<Gpos, crate::Error> {
    LayoutTable::parse(data, 9, gpos::parse)
}
