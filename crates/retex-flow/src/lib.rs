//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! The model of a text document that the conversions of `retex-odf`
//! share: headings, paragraphs and their roles, lists, tables, sections
//! of columns, and in the lines text in its styles, links, pictures,
//! footnotes and anchors. `docs/design/flow.md` describes it, and the
//! model it is to become. The crate knows no file format.

mod check;
mod json;
pub mod math;
#[allow(missing_docs)] // the fields as described with their types
mod model;

pub use model::*;
