//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! MetaPost for retex: the MetaPost language and the `mplib` library that
//! LuaTeX embeds, ported from MetaPost 2.11 (`mp.w` and its number systems,
//! in the public domain).

mod api;
pub mod arc;
pub mod choices;
pub mod cmds;
pub mod codes;
pub mod decimal;
pub mod deps;
pub mod edges;
mod envelope;
pub mod expand;
pub mod export;
pub mod files;
pub mod fonts;
mod init;
pub mod input;
pub mod intersect;
pub mod knot;
mod mp;
pub mod node;
pub mod number;
pub mod ops;
pub mod parse;
pub mod pens;
pub mod scaled;
pub mod stmt;
pub mod sym;
pub mod values;
pub mod vars;

pub use init::{Options, RunResult};
pub use mp::*;
