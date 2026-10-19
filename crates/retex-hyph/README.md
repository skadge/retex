# retex-hyph

Liang hyphenation with LuaTeX semantics.

Unicode patterns and exceptions, `\hyphenation` dictionaries, LuaTeX's
per-word rules (minimum lengths, explicit hyphens, `\hjcode`), checked
against `luatex` 1.22 by black-box tests.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
