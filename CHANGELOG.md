# Changelog

## 0.9.9 — release candidate 1 for 1.0 (2026-10-19)

The first release candidate for 1.0. Of the 1.0 gates (ROADMAP.md), the
command line and SyncTeX are done; conformance stands at 1016 of the
1114 LaTeX kernel tests (luatex passes 1108; 92 left, mostly latex-lab
tagging), 255 of 257 expl3 tests (all that luatex passes) and 110 of 122
pgf tests (one left of those luatex passes). TeX Live 2025 is the
reference; TeX Live 2026 comes after 1.0 (ROADMAP.md, P14).

* Default output mode:
  * Errors and warnings say what is wrong and how to fix it: unknown
    commands and environments (with the package that defines them or a
    close name), unescaped special characters, missing braces located in
    the source, environment mismatches, missing files, images, themes and
    fonts found elsewhere in the project (with the search path to set),
    option clashes, undefined references and citations (close labels and
    `.bib` keys), lines that stick into the margin (URLs, unhyphenatable
    words, tables, images), stretched lines grouped by paragraph, slides
    that are too tall. Follow-on errors are dropped and repeated ones
    counted. `crates/retex-cli/tests/errors/` holds a document per common
    mistake.
  * Hints about common pitfalls in the document's source (`$$`,
    `eqnarray`, `\bf`, straight quotes, `x^10`, `sin(x)`, hard-coded
    section numbers, `\label` before `\caption`, …); `RETEX_HINTS=all`
    or `0`.
  * On a terminal: errorstopmode, as LuaTeX (the error is shown as a
    diagnostic before TeX's dialog), a progress line (pass, pages, time),
    and errors as they happen. Not on a terminal: nonstopmode.
  * The banner and what shell commands print go to the log only.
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
* Crash fixes from fuzzing (`crates/retex-fuzz`), and LuaTeX's fatal
  errors where it has them (node functions given no node, invalid
  `\pdffeedback` arguments, nesting limits).
* TrueType fonts are embedded (CIDFontType2 with FontFile2).
* Environment and texmf.cnf, as kpathsea and LuaTeX use them:
  `TEXFONTS` and the other fallback variables of each format (the
  environment before texmf.cnf), `openout_any`/`openin_any`,
  `TEXMFOUTPUT`, `TEXMF_OUTPUT_DIRECTORY`, `shell_escape`,
  `texmf_casefold_search`, `TEXEDIT`, `LUATEXDIR`, `TEXMFCACHE`, the
  fontconfig font directories luaotfload indexes. Font names prefer the
  TeX tree's copy of a font, as luaotfload.
* Tagged PDF (latex-lab): the nodes of formulas carry their attributes,
  alignment rows go through the pack filters, `tex.lists`,
  `\mathflattenmode`, OpenType display operators and horizontal
  variants: 30 of the 32 math tagging tests now match.
* Faster: fewer allocations for backed-up tokens, macro arguments scanned
  in place, skipped conditional branches read without a call per token
  (about 9% fewer instructions on a large beamer document).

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
