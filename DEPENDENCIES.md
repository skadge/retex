# External dependencies

Only well-established, stable crates are allowed. Each needs a
justification here.

| crate | used by | why |
|---|---|---|
| `thiserror` | libraries | Derives typed error enums; de-facto standard, no runtime cost. |
| `mlua` (features `lua53`, `vendored`) | `retex-lua` | Embeds the reference Lua 5.3 interpreter that LuaTeX uses; needed for `\directlua` and Lua packages (pgf graph drawing). |
| `flate2` | `retex-pdf`, `retex-font`, `retex-image`, `retex-engine` | zlib compression of PDF streams and of SyncTeX files (gzip), and decompression of the cross-reference, object and content streams of included PDF files; de-facto standard. |
| `memmap2` | `retex-format` | Memory-maps the format file for zero-copy startup. |
| `libmimalloc-sys` (no default features) | `retex-cli` | The mimalloc memory allocator (C library and its Rust binding), used as the global allocator (`retex-cli/src/alloc.rs`). TeX allocates and frees many small objects (macro arguments, token lists, nodes); mimalloc (Microsoft's allocator, widely used) makes `bench/docs/report.tex` about 14% faster than the system allocator. |
| `libc` | `retex-cli` | `fork`, `pipe` and `waitpid` for preamble snapshots (the standard binding to the C library; the Rust standard library has no `fork`). |

Development only:

| crate | why |
|---|---|
| `proptest` | Property tests for TeX-exact arithmetic and parsers. |
| `png` (`retex-image`, `xtask`, dev-dependency of `retex-pdf`) | Decodes PNG images that cannot be embedded as is (transparency, interlacing); decodes the `pdftoppm` rasters and writes diff images for `cargo xtask oracle`. The reference pure-Rust PNG codec. |
| `regex` (`xtask`) | Log normalization patterns and `cargo xtask pgf --filter`. The standard regex engine. |
| `serde_json` (`xtask`) | Reads and writes `bench/*.json` (benchmark baseline, pgf results). Used through `serde_json::Value` only, without derive macros. |

Deliberately *not* used: font parsing and subsetting crates, PDF writer
crates, and CLI parsers. The first two need exact LuaTeX semantics. The
command line must parse exactly like `luatex`'s (single-dash long options,
`&format`, a first argument starting with a backslash), which generic CLI
parsers don't support.
