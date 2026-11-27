//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! TeX Live as retex sees it: which year a run uses, and what TeX Live's
//! package database (`texlive.tlpdb`) says about the files of that year.
//!
//! The design is `docs/design/package-download.md`. This crate holds the
//! parts that need no network: [`year`] selects the TeX Live year of a
//! run (section 5 of the design), [`tlpdb`] reads the package database
//! into an index from files to packages (section 3), and [`system`]
//! says how the system installs a package (section 6); [`tree`] is
//! retex's own tree for a year, where packages are installed. With the
//! feature `download`, [`repo`] fetches from TeX Live's repositories and
//! [`openpgp`] checks the package database's signature. [`bundle`] reads
//! (feature `archive`) and makes (feature `download`) the bundles of
//! packages that retex ships for use without a TeX Live installation.

#![forbid(unsafe_code)]

pub mod bundle;
pub mod generated;
#[cfg(feature = "download")]
pub mod openpgp;
#[cfg(feature = "download")]
pub mod repo;
pub mod system;
#[cfg(all(test, feature = "download", not(target_family = "wasm")))]
mod testserver;
pub mod tlpdb;
pub mod tree;
pub mod year;

pub use system::System;
pub use tlpdb::Index;
pub use tree::Tree;
pub use year::{DEFAULT_YEAR, Installed, OLDEST_SUPPORTED_YEAR, Reason, Request, Selection};
