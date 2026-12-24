//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! MetaPost for retex: the MetaPost language and the `mplib` library that
//! LuaTeX embeds, ported from MetaPost 2.11 (`mp.w` and its number systems,
//! in the public domain).

mod api;
mod arc;
mod choices;
mod cmds;
pub mod codes;
mod decimal;
mod deps;
mod edges;
mod envelope;
mod expand;
pub mod export;
pub mod files;
mod fonts;
mod init;
mod input;
mod intersect;
mod knot;
mod mp;
mod node;
pub mod number;
mod ops;
mod parse;
mod pens;
mod scaled;
mod stmt;
mod sym;
mod values;
mod vars;

pub use init::{Options, RunResult};
pub use mp::*;
