# retex-lsp

The retex language server, written as a state machine without I/O. It takes
LSP messages and build records and returns LSP messages and build requests. `retex lsp` runs it
over stdio; the browser editor runs it in a worker. It also holds the hints
about the document's source (the lint).

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
