# TeX Live 2026 sweep

Every package of TeX Live 2026 whose documentation (or examples) ships
with its source, compiled by retex; what fails with retex compiled by
TeX Live 2026's `lualatex` as well, to tell retex's failures from the
documents' own. Run in November 2026 on main at `aed9192`
(1.7.0-beta.2), with the scripts of `tools/tlsweep/`.

## How

The scripts work in a directory of their own (`TLSWEEP_DIR`; the TeX
Live tree is `TLSWEEP_TEXLIVE`), here on the backup drive.

- `fetch.sh FILE`, run from that directory for each `*.doc.tar.xz` and
  `*.source.tar.xz` of tlnet's archive (6833 files): unpacks the
  package's documentation and sources under `src/<package>/` (5.5 GB).
- `sweep.py`: for each PDF of a package's `doc/` tree whose source is
  found (a `.tex`/`.ltx`/`.dtx`/`.fdd` of the same name next to it, else
  in the package's source tree), the doc and source directories are
  copied into a fresh directory and the source compiled by retex
  (default mode, 600 s, 16 GB address space). A document retex fails on
  is compiled by `lualatex -interaction=nonstopmode -halt-on-error`,
  one pass. Results go to `results.jsonl`, one line per document; a
  run resumes where it stopped.
- `summarize.py`: the report, the retex-only failures grouped by their
  first error.
- `recheck.py`: compiles again, with another retex, the retex-only
  failures whose first error matches a pattern (to confirm fixes).

Caveat: the lualatex comparison is one pass and runs no index or
bibliography tool, while retex runs makeindex, BibTeX and biber itself.
A document whose index or bibliography is broken fails with retex but
"compiles" with one-pass lualatex; see the false positives below.

## Results (`aed9192`)

| | documents |
|---|---|
| documents (of 4049 packages) | 8130 |
| compile with retex | 4314 (53.1%) |
| fail with retex and lualatex | 3205 |
| **fail with retex only** | **611** (451 packages) |
| retex panicked | 0 |
| retex timed out (600 s) | 121 (52 time out with lualatex too; 22 compile with it) |

Most documents that fail with both need XeLaTeX or pdfLaTeX (fontspec
fonts, `\pdf…` primitives, Ghostscript), files missing from the
package's tree, or other tools.

## Fixed for 1.7

| problem | documents | commit |
|---|---|---|
| makeindex rejecting entries (doc + hyperref) was an error, not a warning | 172 | `9e5f9c0` |
| `token.new(nil, …)` (lua-unicode-math, 3 groups of packages) | 129 | `e7cbe8f` |
| minted 3.8 asks for latexminted 0.7.0 | 73 | `862d08d` |
| luatexja's `psft:` fonts (`fonts.definers.analyze`) | 56 | `dfcaa5e` |

Rechecked with these: 390 of those 430 documents compile; the others
fail on the next problem (below).

Then, each a few documents:

- `\pdfextension obj file` of a file the document just wrote in
  `.retex/` (pdfx, xmpincl, zugferd, tagpdf: 7);
- writes in retex's own `.retex/<job>` directory refused for its dot
  (markdown's cache: 5);
- `\directlua <number> {…}` (texosquery, tex-locale, datetime2: 6);
- `tex.sp("1in")` leaving a `\relax` in the input after a used-up macro
  (lua-widow-control loaded by expl3's `\lua_load_module:n`: 5);
- `token.unchecked_put_next` (luabidi, reledmac, na-cover: 4);
- lualibs' `table.getn` (piton, nicematrix, witharrows, cartonaugh,
  lualinalg: 8);
- `\csname ^^^^ffff<char>\endcsname` as the active character
  (lua-unicode-math's operators: 6);
- `\inputminted` of a file in the TeX tree (3);
- biber: unbraced values that are not numbers are macro names (2);
- `tex.setmathcode` / `tex.setdelcode` with the parts as separate
  arguments (correctness).

## After the fixes (`a3a5163`)

The 594 retex-only failures with an error message, compiled again:
441 compile, 152 fail, 1 times out. Of the 152, 51 are the false
positives below, so about 100 documents remain retex's to fix
(17 timeouts without a message were not rechecked).

## False positives

Byte-identical to what TeX Live's makeindex writes; `lualatex`,
`makeindex`, `lualatex` fails the same way (checked by hand):

- the 39 datetime2 language modules (`\hdclindex{…}{…}{…}` in their
  `.ind`: "Use of `\hyper@link@` doesn't match its definition");
- glossaries of answers, babel-greek, eledmac, ledmac, pracjourn,
  vmargin, revtex's ltxdocext ("`\verb` ended by end of line").

The same with BibTeX: translation-europecv's four CV templates
("`\item` outside a list" from their `.bbl`, as with `bibtex`).

## The list for 1.8, after 2.13.0

48 documents of 32 packages, all those named below included, were run once
with each engine of TeX Live 2025 and compared page by page. The groups
found by this sweep, and what became of them:

- **Fixed**: the functions of lualibs (loaded when first used), the
  patterns of `unicode.utf8`, the libraries `pdfe`, `img`, `pdfscanner`
  and `zip`, `font.setfont`, `fontloader.open`, `kpse.lookup`, the "attempt
  to double-free" of luatexja and ctex, `token.create(name).mode`, sf298,
  Lua names with bytes from 0x80 on (rewritten before the code is
  compiled, `crates/retex-lua/src/names.rs`), and the timeouts
  (circuitikz, datatool, spath3, tocloft, zref).
- **luatexko** defines its font features in Lua. Its three test documents
  are identical; six of the eleven pages of its manual differ, where fonts
  that are not installed print `.notdef`.
- **typewriter** draws random numbers without a seed: lualatex's own runs
  differ.
- **chinesechess** and **selnolig.dtx** stop with the same error in both.
- **luaquotes** (2 pages of 21) and **ukbill** (2 of 20) differ where the
  italic of TeX Gyre PagellaX is requested by family name: lualatex takes
  the slanted font of the family, retex the italic. In lualatex the choice
  depends on the order of the files on the disk (observed with copies of
  the fonts under other names), and is not reproduced.
  Of the 1015 font families of TeX Live, each requested in four styles,
  82 of 4060 requests give another font than in lualatex, most of them in
  families with several fonts for the style.
- **Open**: minted's `rangeregex`; the `initializers` and `processors` of
  font features defined in Lua; the objects of the HarfBuzz library
  (`luaharfbuzz`).
- Accessibility checks of documents that tag themselves were not a
  problem. Their "no title" error came after the document's first real
  error (tagpdf's `ex-AF-file`, babel-french's `frenchb3`, both fixed);
  on its own it is reported but the build succeeds, and `--compat` does
  not run the checks.
