# External dependencies

Only well-established, stable crates are allowed. Each needs a
justification here.

| crate | used by | why |
|---|---|---|
| `thiserror` | libraries | Derives typed error enums; de-facto standard, no runtime cost. |
| `mlua` (features `lua53`, `vendored`) | `retex-lua` | Embeds the reference Lua 5.3 interpreter that LuaTeX uses; needed for `\directlua` and Lua packages (pgf graph drawing). |
| `flate2` | `retex-pdf`, `retex-font` | zlib compression of PDF streams; de-facto standard. |
| `memmap2` | `retex-format` | Memory-maps the format file for zero-copy startup. |

Development only:

| crate | why |
|---|---|
| `proptest` | Property tests for TeX-exact arithmetic and parsers. |

Deliberately *not* used: font parsing and subsetting crates, PDF writer
crates, and CLI parsers. The first two need exact LuaTeX semantics. The
command line must parse exactly like `luatex`'s (single-dash long options,
`&format`, a first argument starting with a backslash), which generic CLI
parsers don't support.
