# retex-font

OpenType and TFM font loading for retex. It replaces luaotfload with
native code.

It reads TFM and VF files, Type 1 fonts and the font map, parses OpenType files (sfnt, `cmap`, CFF and
TrueType outlines, GSUB/GPOS, MATH),
understands luaotfload's font request syntax (`[file]:+feature;`,
`name:Family:mode=node`), builds the font metrics LuaTeX would see, applies
OpenType features to glyph lists, keeps a font name database, and produces
subset fonts for embedding in PDF.

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
