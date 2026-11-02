//! TeX Live as retex sees it: which year a run uses, and what TeX Live's
//! package database (`texlive.tlpdb`) says about the files of that year.
//!
//! The design is `docs/design/package-download.md`. This crate holds the
//! parts that need no network: [`year`] selects the TeX Live year of a
//! run (section 5 of the design).

#![forbid(unsafe_code)]

pub mod year;

pub use year::{DEFAULT_YEAR, Installed, OLDEST_SUPPORTED_YEAR, Reason, Request, Selection};
