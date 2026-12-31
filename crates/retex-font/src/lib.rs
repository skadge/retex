//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! OpenType font loading for retex: a native replacement for luaotfload.
//!
//! LuaTeX itself only knows TFM fonts and fonts handed to it as Lua tables
//! through the `define_font` callback. LuaLaTeX installs luaotfload in that
//! callback, which reads OpenType files and builds those tables, and in the
//! node-list callbacks, where it applies OpenType features (ligatures,
//! kerning) to the glyph nodes. This crate does both natively:
//!
//! * [`OpenTypeFont`] parses the font file: the sfnt directory
//!   ([`sfnt`]), `cmap` ([`cmap`]), CFF outlines ([`cff`]) and the layout
//!   tables ([`layout`]).
//! * [`FontRequest`] parses luaotfload's font request syntax
//!   (`[lmroman10-regular]:+tlig;`, `name:Latin Modern Roman:mode=node`).
//! * [`TexFont`] is the font as TeX sees it, with the metrics and font
//!   parameters luaotfload would produce, rounded exactly as LuaTeX does.
//! * [`Shaper`] applies the node-mode features to a run of characters
//!   and returns glyphs and font kerns.
//! * [`cff::subset`] writes the CID-keyed CFF subset that LuaTeX embeds.
//! * [`type1`] reads and subsets Type 1 font programs, and [`fontmap`]
//!   reads the font map and the encoding files that lead to them.
//! * [`FontLoader`] ties it together like luaotfload's `define_font`:
//!   it finds files (kpathsea, or the [`names`] database for `name:`
//!   requests), caches parsed files, and shares fonts between equivalent
//!   requests.
//!
//! Not implemented yet: `mode=base` (TeX ligature/kern programs),
//! `mode=harf`, discretionaries in the shaper input, letterspacing,
//! colour, font options other than `extend`, `slant` and `embolden`,
//! and the math font parameters.
//!
//! The behaviour of luaotfload is reproduced from black-box observation of
//! `luatex` runs (see `tests/gen/`), not from its sources.

#![forbid(unsafe_code)]

pub mod added;
pub mod cbdt;
pub mod cff;
pub mod cff2;
pub mod cmap;
pub mod colr;
pub mod colrv1;
pub mod font;
mod fontconfig;
pub mod fontmap;
pub mod glyf;
pub mod glyf_subset;
pub mod harf;
pub mod layout;
pub mod loader;
pub mod math;
pub mod names;
pub mod normalize;
pub mod otsvg;
mod reader;
pub mod request;
pub mod sbix;
pub mod sfnt;
pub mod shape;
pub mod texfont;
pub mod tfm;
mod threads;
pub mod type1;
mod unicode_tables;
pub mod variations;
pub mod vf;
pub mod vmetrics;
pub mod work;

pub use added::{
    AddedFeature, AddedLookup, AddedStep, AddedSystems, ChainAction, ChainRule, added_index,
    applies_to, builtin_after,
};
pub use font::OpenTypeFont;
pub use loader::{FontLoader, GlyphKey, KernPair, LoadedFont};
pub use request::{FeatureValue, FontRequest, FontSource, Mode, Style};
pub use sfnt::Tag;
pub use shape::{ShapeInput, ShapedGlyph, ShapedItem, Shaper};
pub use texfont::{CharMetrics, TexFont};

/// Errors raised while reading or using a font.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The data ended before a structure was complete.
    #[error("font data is truncated")]
    Truncated,
    /// The data is inconsistent.
    #[error("malformed font: {0}")]
    Malformed(&'static str),
    /// A required table is missing.
    #[error("missing table {0}")]
    MissingTable(Tag),
    /// A valid but unsupported construct.
    #[error("unsupported font feature: {0}")]
    Unsupported(&'static str),
    /// A font request could not be parsed.
    #[error("invalid font request: {0}")]
    Request(String),
    /// The font file was not found.
    #[error("font not found: {0}")]
    NotFound(String),
    /// An I/O error.
    #[error("reading {path}: {source}")]
    Io {
        /// The file being read.
        path: std::path::PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
}
