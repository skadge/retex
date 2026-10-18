# Changelog

## Unreleased

* Every `luatex` command-line option is accepted, parsed as luatex parses
  them (values as the next argument, abbreviations, unknown options
  reported and skipped). New: `-halt-on-error`, `-draftmode`,
  `-output-format`, `-output-comment`, `-recorder` (`.fls` files for
  latexmk), `-lua`, `-safer`, `-progname`, `-cnf-line`, `--luaonly`,
  `--luaconly`.
* SyncTeX: `-synctex=1` (or `\synctex=1` in the document) writes
  `<job>.synctex.gz` next to the PDF, with the records lualatex writes
  (byte-identical on the samples, paths aside), so forward and inverse
  search give the same results. A negative `-synctex` value gives an
  uncompressed `<job>.synctex`; `-synctex=0` forbids SyncTeX. With
  automatic passes the file comes from the last pass. `node.direct`'s
  `get_synctex_fields` and `set_synctex_fields`. `tools/synctex-compare.py`
  compares retex's file with lualatex's through the `synctex` tool.
* Math: the kern above a radical's rule is the default rule thickness, as
  in LuaTeX, also where the sign's height differs from it (newtxmath);
  the parts of OpenType extensible delimiters are as high as their glyphs
  (Libertinus Math).
* OpenType fonts loaded in base mode (fontspec's `Renderer=Basic`, as
  with acmart's Libertine) kern in math too, as luaotfload's lig/kern
  program makes them do (not OpenType math fonts).
* Hyphenation: a word next to an explicit hyphen that stays a hyphen
  (`--word` after a space, `word--`) is not hyphenated, as in LuaTeX.
* The `start_page_number` and `stop_page_number` callbacks.
* `os.setenv` sets variables for `os.getenv` and the commands run;
  `os.tmpdir` follows LuaTeX's manual.
* Subset-tag normalisation in the l3build suites (`pass-tags`).
* Crash fixes from fuzzing (`crates/retex-fuzz`).

## 0.9.0 — beta (2026-10-17)

First public release. Complex LaTeX documents compile to PDFs that are
raster-identical to lualatex's at 300 dpi: text, mathematics (TFM and
OpenType, amsmath, unicode-math), graphics (PNG, JPEG, PDF inclusion),
hyperref, microtype, TikZ/pgf, virtual and Type 1 fonts, OpenType fonts of
any units per em, biblatex/BibTeX bibliographies. See ROADMAP.md for the
milestone gates and the conformance suites (pgf, LaTeX kernel, expl3).

* Readable default output (compiler-style errors and warnings);
  `--compat=lualatex` for LuaTeX's exact terminal output.
* Automatic multi-pass compilation, with BibTeX and biber.
* Pass driver: later passes resume from a snapshot of the process taken at
  `\begin{document}`, so the preamble runs once per build.
* `--watch`: rebuild when an input file changes, from the preamble snapshot.
* Auxiliary files go to `.retex/<job>-<hash>/` in the default mode; only
  the PDF is written next to the document (`--no-aux-dir` to opt out).
* Math typesetting, microtype (protrusion and expansion), graphicx and
  hyperref structures.
* Faster macro expansion, font loading and PDF output; mimalloc allocator;
  cache of decoded images between runs.
* Shell escape (restricted by default, `-shell-escape`), with
  `TEXMF_OUTPUT_DIRECTORY` for the commands it runs.
* Known gaps: TrueType (glyf) font embedding, font subset tags differ from
  LuaTeX's (bytes only).

## 0.1.0 — M0 (2026-10-16)

`samples/m0.tex` (article class, "Hello World") compiles to a PDF that is
raster-identical to lualatex's at 300 dpi.

* Workspace scaffold, roadmap, architecture and contribution docs; `xtask`
  (ci, oracle, bench, pgf).
* `retex-arith`: TeX-exact scaled arithmetic (TeX82 §99–§108, e-TeX expression routines).
* `retex-kpath`: native kpathsea (texmf.cnf, variable and brace expansion,
  ls-R databases, cached index).
* `retex-engine`: TeX82 + e-TeX + LuaTeX macro processor, typesetting
  (boxes, paragraphs, line breaking, page builder, alignments), DVI and
  PDF shipout, format dump/load, interactive error recovery.
* `retex-lua`: embedded Lua 5.3 with the LuaTeX API subset LaTeX needs,
  `sio`/`fio`, Lua 5.1/5.2 compatibility functions, native luaotfload.
* `retex-lpeg`: clean-room LPeg 1.0.1.
* `retex-hyph`, `retex-font` (OpenType/CFF, TFM), `retex-pdf` (CID-keyed
  CFF subsetting, ToUnicode).
* Automatic multi-pass compilation; formats are built on first use and
  cached.

Known limits: m0 takes about 80 ms (lualatex: about 0.45 s), short of the
10x target, which is revisited with larger documents in M1. LuaTeX's `pdf`
Lua library is still missing, so m0's log shows two errors that do not
affect the output.
