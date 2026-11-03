# External dependencies

Only well-established, stable crates are allowed. Each needs a
justification here.

| crate | used by | why |
|---|---|---|
| `thiserror` | libraries | Derives typed error enums; de-facto standard, no runtime cost. |
| `mlua` (features `lua53`, `vendored`) | `retex-lua` | Embeds the reference Lua 5.3 interpreter that LuaTeX uses; needed for `\directlua` and Lua packages (pgf graph drawing). |
| `flate2` | `retex-pdf`, `retex-font`, `retex-image`, `retex-engine` | zlib compression of PDF streams and of SyncTeX files (gzip), and decompression of the cross-reference, object and content streams of included PDF files; de-facto standard. |
| `libmimalloc-sys` (no default features) | `retex-cli` | The mimalloc memory allocator (C library and its Rust binding), used as the global allocator (`retex-cli/src/alloc.rs`). TeX allocates and frees many small objects (macro arguments, token lists, nodes); mimalloc (Microsoft's allocator, widely used) makes `bench/docs/report.tex` about 14% faster than the system allocator. |
| `harfrust` | `retex-font` | HarfBuzz's shaping (the HarfBuzz project's own Rust port; MIT, no `unsafe`) for what luaotfload's `mode=harf` shapes with luahbtex's HarfBuzz: complex scripts (Arabic, Hebrew, the Indic scripts) and right-to-left text, and Arabic in node mode too (`retex-font/src/harf.rs`). Writing these shapers from the script specifications would take long and match HarfBuzz less well. Brings `read-fonts` (with `font-types`), `bytemuck`, `bitflags` and `smallvec`. Used through its public API only, under the clean-room rule. |
| `usvg` (features `text`, `svgz`) | `retex-image` | Parses SVG images for `\includegraphics{figure.svg}` (the resvg project's SVG simplifier; MIT/Apache): resolves CSS, `use`, units, inheritance and the text layout, and gives a tree of groups, paths, images and glyph outlines that `retex-image/src/svg.rs` writes as a PDF page. SVG's rules are large and subtle, and usvg is the de facto Rust parser, tested against browsers on resvg's 1700-file suite. Brings `roxmltree`, `svgtypes`, `simplecss`, `fontdb`, `tiny-skia-path`, `kurbo` and `skrifa`, and HarfRust 0.12 for shaping SVG text (retex uses 0.14, so two versions are built until usvg updates). Fonts are loaded on demand from retex's font name database, not from usvg's system font scan. |
| `gif` (feature `std` only), `image-webp`, `tiff` (features `deflate`, `fax`, `jpeg`, `lzw`) | `retex-image` | Decode GIF, WebP and TIFF images for `\includegraphics`, formats LuaTeX does not read and PDF cannot embed as they are (`retex-image/src/raster.rs`). The image-rs project's decoders, pure Rust (they build for the browser too) and the most used in Rust; WebP's lossy and lossless codecs, TIFF's compressions (LZW, Deflate, CCITT fax, JPEG) and GIF's LZW are each a format of their own to write and test. They bring `weezl` (LZW), `fax`, `zune-jpeg` (JPEG in TIFF), `byteorder-lite`, `quick-error` and `half` (for 16-bit float samples, with `crunchy` and `zerocopy`, whose derive macros use `syn` 2). |
| `serde_json` | `retex-lsp`, `retex-cli`, `xtask` | Reads and writes the language server's JSON-RPC messages and reads the builds' JSON records (`retex lsp`); in xtask, `bench/*.json` and arXiv's `00README.json`. The standard JSON crate, used through `serde_json::Value` only, without derive macros. The JSON the command line writes (`--message-format=json`) stays hand-written. |
| `ureq` (no default features; `rustls`, which brings `rustls`, `ring`, `webpki-roots`) | `retex-texlive` (feature `download`; not for WebAssembly) | Fetches TeX Live's package database and package archives over HTTPS for downloading missing packages (`docs/design/package-download.md`). A small blocking client, the most used one without an async runtime; it follows redirects (`mirrors.ctan.org`) and reads the proxy from `HTTPS_PROXY`/`NO_PROXY`. rustls with ring and Mozilla's root certificates (`webpki-roots`, CDLA-Permissive-2.0) are pure data and Rust plus ring's C and assembly, which cross-compile with zig; the platform verifier would need the macOS frameworks at link time. MIT/Apache-2.0. |
| `lzma-rust2` (features `std`, `xz`) | `retex-texlive` (feature `download`) | Decompresses the `.xz` files of TeX Live's repositories (`texlive.tlpdb.xz`, `<package>.tar.xz`). Pure Rust (a port of XZ for Java), so it builds for every target without a C library; Apache-2.0. Brings `sha2` (below) for xz's SHA-256 check. |
| `tar` (no default features) | `retex-texlive` (feature `download`) | Reads the tar archives of TeX Live's packages; the standard Rust tar reader (the Rust project's own, used by cargo). Only regular files that the package database lists as run-time files are written. MIT/Apache-2.0; brings `filetime`. |
| `sha2` | `retex-texlive` (feature `download`) | SHA-512 and SHA-256: the checksums of TeX Live's package database and archives, and the digest of its OpenPGP signature, which `retex-texlive/src/openpgp.rs` checks itself (RSA PKCS #1 v1.5, from RFC 4880/9580 and RFC 8017). The RustCrypto implementation, the standard one; MIT/Apache-2.0. |
| `moxcms` | `retex-pdfx` | Colour conversion through ICC profiles for PDF/X output: sRGB and ICC-based colour to the output intent's CMYK, relative colorimetric (`retex-pdfx/src/cmyk.rs`). A colour management engine in pure Rust (no LittleCMS, so it cross-compiles and builds for WebAssembly); BSD-3-Clause/Apache-2.0. Held at 0.8 because 0.9 needs Rust 1.89 (the MSRV is 1.88); the converted colours are the same. |
| `resvg` (no default features; `raster-images`) | `retex-pdfx` | Rasterizes the areas of a page covered by transparency when a PDF/X-1a is flattened (`retex-pdfx/src/flatten.rs`): the page is drawn as SVG by `retex-svg` and rendered at 400 dpi. From the resvg project, as `usvg` above, whose renderer (`tiny-skia`) it brings; MIT/Apache-2.0. |
| `zune-jpeg`, `zune-core` | `retex-pdfx` | Decode JPEG images to convert their pixels to CMYK for PDF/X-1a. Pure Rust, already used by `tiff` (above); MIT/Apache-2.0/Zlib. |
| `jpeg-encoder` | `retex-pdfx` | Writes the converted CMYK images of a PDF/X-1a as JPEG (Adobe's inverted CMYK). Pure Rust, no dependencies; (MIT or Apache-2.0) and IJG. |
| `libc` | `retex-cli` | `fork`, `pipe` and `waitpid` for preamble snapshots, and the terminal's width (`ioctl`) for the progress line and the diagnostics (the standard binding to the C library; the Rust standard library has neither). |
| `windows-sys` (feature `Win32_System_Console`; Windows only) | `retex-cli` | Turns on the console's processing of ANSI escape sequences (`SetConsoleMode`), for the colours and the progress line, and gives the console's width (`retex-cli/src/console.rs`). Microsoft's official bindings; the Rust standard library has no console API. |

Development only:

| crate | why |
|---|---|
| `proptest` | Property tests for TeX-exact arithmetic and parsers. |
| `png` (`retex-image`, `xtask`, dev-dependency of `retex-pdf`) | Decodes PNG images that cannot be embedded as is (transparency, interlacing); decodes the `pdftoppm` rasters and writes diff images for `cargo xtask oracle`. The reference pure-Rust PNG codec. |
| `regex` (`xtask`) | Log normalization patterns and `cargo xtask pgf --filter`. The standard regex engine. |

Deliberately *not* used: font parsing and subsetting crates (beyond
HarfRust's own parsing, for its shaping), PDF writer crates, and CLI
parsers. The first two need exact LuaTeX semantics. The
command line must parse exactly like `luatex`'s (single-dash long options,
`&format`, a first argument starting with a backslash), which generic CLI
parsers don't support.
