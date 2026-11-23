//! The retex language server (`docs/design/lsp.md`): diagnostics, fixes,
//! hover, definitions and completion for LaTeX documents, from what retex
//! reports after building them.
//!
//! The server has no I/O: no threads, no clock, no file system, no
//! processes. LSP messages and build records go in, LSP messages and
//! build requests come out, so that the same code runs natively
//! (`retex lsp`, over stdio) and in the browser editor (in a worker).

pub mod bibhints;
mod features;
pub mod host;
pub mod index;
pub mod lint;
pub mod scan;
pub mod server;
pub mod text;
pub mod types;
pub mod uri;

pub use server::{BuildId, Input, Output, Server};
