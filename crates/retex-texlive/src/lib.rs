//! TeX Live as retex sees it: which year a run uses, and what TeX Live's
//! package database (`texlive.tlpdb`) says about the files of that year.
//!
//! The design is `docs/design/package-download.md`. This crate holds the
//! parts that need no network: [`year`] selects the TeX Live year of a
//! run (section 5 of the design), [`tlpdb`] reads the package database
//! into an index from files to packages (section 3), and [`system`]
//! says how the system installs a package (section 6).

#![forbid(unsafe_code)]

pub mod system;
pub mod tlpdb;
pub mod year;

pub use system::System;
pub use tlpdb::Index;
pub use year::{DEFAULT_YEAR, Installed, OLDEST_SUPPORTED_YEAR, Reason, Request, Selection};
