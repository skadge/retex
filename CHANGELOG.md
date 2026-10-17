# Changelog

## Unreleased

* Pass driver: later passes resume from a snapshot of the process taken at
  `\begin{document}`, so the preamble runs once per build.
* `--watch`: rebuild when an input file changes, from the preamble snapshot.
* Auxiliary files go to `.retex/<job>-<hash>/` in the default mode; only
  the PDF is written next to the document (`--no-aux-dir` to opt out).
* Math typesetting, microtype (protrusion and expansion), graphicx and
  hyperref structures.
* Faster macro expansion, font loading and PDF output.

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
