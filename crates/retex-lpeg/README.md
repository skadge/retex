# retex-lpeg

LPeg 1.0.1 (parsing expression grammars for Lua) and its `re` module,
as built into LuaTeX.

A clean-room reimplementation from the LPeg manual and paper, with
differential tests against the `lpeg` of `texlua`. LaTeX's `expl3.lua`,
lualibs and many packages depend on it.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
