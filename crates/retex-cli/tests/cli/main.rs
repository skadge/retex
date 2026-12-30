//! The `retex` program: its options, files, terminal and exit codes. Tests
//! that build with the library have programs of their own, because a build
//! changes the directory of its process.

#[path = "../common/mod.rs"]
mod common;

mod accessible;
mod date;
mod dir_attributes;
mod explain;
mod interactive;
mod json;
mod letterspacing;
mod line_length;
mod log_file;
mod loops;
mod minted;
mod profile;
mod safe_names;
mod shell;
mod svg;
mod svg_output;
mod synctex;
mod underfull;
mod written_files;
