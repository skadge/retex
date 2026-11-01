# lualatex baseline

Measured on the reference machine (8 cores), LuaHBTeX 1.22.0 (TeX Live 2025/Debian),
warm caches (luaotfload font cache and names database already built), five runs.

| input | wall time (s) | max RSS |
|---|---|---|
| `tests/gate/m0.tex` | 0.42–0.46, median 0.44 | ~110 MB |

Target for retex: ≤ 0.044 s on `tests/gate/m0.tex`.

Machine-readable timings: `bench/baseline.json` (written by
`cargo xtask bench FILE --engine lualatex --save-baseline`; the m0 entry
measured 0.46 s median, xtask included).

## pgf suite baseline (real luatex)

`cargo xtask pgf --baseline` at pgf `f8665b68` (see `xtask/pgf.lock`) with
the installed l3build 2025-12-24 program, the `regression-test.tex` harness
of l3build 2026-09-09 (pinned in `xtask/pgf.lock`, put first on `TEXINPUTS`)
and LuaHBTeX 1.22.0 (TeX Live 2025/Debian). Per-test results are in
`bench/pgf-baseline.json`. A full run takes about 2 min 15 s with `-j 8`.

| config | pass | fail |
|---|---|---|
| `config-regression` | 18 | 2 |
| `config-examples` | 86 | 8 |
| `config-examples-pdf` | 7 | 1 |
| total | 111 | 11 |

Without the newer harness, all 94 `config-examples` tests and six regression
tests fail on the undefined `\BEGINBOXTEST`.

Why the remaining tests fail with the installed luatex:

* **gnuplot not installed**: regression gh-1397, `pgfmanual-en-main-body` and
  `pgfmanual-en-tikz-plots`. Plot data files (`*.table`) are missing.
* **Missing font**: regression gh-1436 needs the Hebrew font DavidCLM
  (fontspec error).
* **Newer TeX Live behind the references**: these box dumps differ slightly,
  with no error:
  * `pgfmanual-en-library-circuits` and `pgfmanual-en-library-petri`: the
    references have italic-correction kerns (`\kern... (italic)`) in node
    labels that this installation does not insert, so the box widths differ.
  * `pgfmanual-en-pgfkeys`, `pgfmanual-en-tikz-shapes` and
    `pgfmanual-en-xxcolor`: this installation adds `\mathon`/`\mathoff`
    nodes around arrays in math, and the references have none.
  * `pgfmanual-en-pgfcalendar`: the references have two glues of ±0.00002pt
    where this installation has one glue of 0.0pt.
* **PDF difference**: `config-examples-pdf/pgfmanual-en-tikz-transparency`.
  The reference has `/ToUnicode` CMaps for the 8r-encoded Type 1
  NimbusRomNo9L fonts, and this installation does not write them. That is a
  TeX Live version or configuration difference.

The gate for the candidate is: every test that passes here must pass.

## LaTeX team suites baseline (real luatex)

`cargo xtask latex2e --baseline` and `cargo xtask l3 --baseline` with the
installed l3build 2025-12-24 and LuaHBTeX 1.22.0 (TeX Live 2025/Debian),
whose lualatex banner reads `LaTeX2e <2025-11-01>` and
`L3 programming layer <2026-01-19>`. The repositories are pinned to these
releases (see `xtask/latex2e.lock`, `xtask/l3.lock`):

* latex3/latex2e at `c5afb829` (tag `latex-lab-2025-11-01a`, the 2025-11-01
  release plus the latex-lab/firstaid hotfix of 2025-11-03, which the
  installed latex-lab files carry). Both repositories build their own
  format from their sources in the sandbox, so the kernel under test is
  the pinned one; the installed tree supplies the other packages and
  fonts.
* latex3/latex3 at `3a56fdb5` (tag `2026-01-19`).

Per-test results are in `bench/latex2e-baseline.json` and
`bench/l3-baseline.json`. Only the configurations whose `checkengines`
include luatex are run.

| suite | tests | pass | fail | wall time |
|---|---|---|---|---|
| latex2e | 1114 | 1108 | 6 | 24.6 min with `-j 7` |
| l3 | 257 | 255 | 2 | 3.5 min with `-j 6` |

(The machine was shared with other jobs; a format build and unpacking
per chunk of tests is a large part of the time.)

Why the remaining tests fail with the installed TeX Live:

* **Missing packages or fonts**: `required/firstaid/build/firstaid-songs`
  (`songs.sty`), `firstaid-marks-smfclasses` (`smfbook.cls`),
  `required/latex-lab/config-bib/bib-010-natbib` (babel's `ngerman`),
  `base/build/github-0879` (`ecssdc10`, the EC sans semibold condensed
  font).
* **Newer packages than the references**:
  `required/firstaid/build/firstaid-listings` (listings 1.11b installed,
  1.10c in the reference) and `required/tools/config-search/tlb2968` (the
  installed tree has an `OMS/cmtt` font substitution that the reference
  does not).
* **l3build not usable**: `l3kernel/config-context/m3context001` needs
  ConTeXt (`context` is not installed) and
  `l3kernel/config-backend/m3graphics001` converts EPS with `repstopdf`,
  which is not installed (no `epstopdf` package).

`required/tools/build/github-1682` failed once (calc not taking effect) and
passed when run again; it is recorded as passing.

## babel suite baseline (real luatex)

`cargo xtask babel --baseline -j 12` at latex3/babel `86cfdbba` (babel
26.1 of 2026-01-18, the installed release; see `xtask/babel.lock`) with the
installed l3build 2025-12-24 and LuaHBTeX 1.22.0. Per-test results are in
`bench/babel-baseline.json`. A full run takes about 70 s with `-j 12`.

| config | tests | pass | fail |
|---|---|---|---|
| `config-luatex` (`testfiles`, references made with pdftex) | 145 | 16 | 129 |
| `config-lua` (`testfiles-lua`) | 2 | 0 | 2 |

Most failures are expected with luatex and this installation:

* **References made with pdftex** (58 tests): the log differs (font names,
  box dimensions, `\pdfoutput`, invalid UTF-8 in 8-bit sources), and 13
  more stop because `inputenc` or `xypdf` refuse luatex.
* **Language definitions not installed** (46 tests): `spanish`, `dutch`,
  `catalan`, `russian`, `esperanto`, `latin`, `danish`, `welsh`, ... are
  separate TeX Live packages that this installation lacks (`Unknown option`
  errors), and four tests need `t2aenc.def`.
* `config-lua/bbl-calendars` inputs the author's `localtest.tex`, which is
  not in the repository; `config-lua/bbl-340` measures box dimensions that
  depend on the installed fonts.

## Text document benchmark (2026-10-17)

An article with three sections of `\lipsum[1-150]` each (82 pages, no
math), built with `--passes=1`, pixel-identical to lualatex on all pages:

| engine | wall | user CPU |
|---|---|---|
| lualatex (LuaHBTeX 1.22) | 1.80 s | about 2.6 s |
| retex at 3db48c5 | 0.65 s | — |
| retex at 6dc159d | 0.42 s | 0.45 s |

Measured on a loaded machine (other builds running), so treat the ratios
(about 4× wall, 6× CPU) rather than the absolute numbers as meaningful.
What changed in between: direct glyph lookup for low character codes, page
content streams compressed on worker threads, cached shaping results and
GPOS pair kerns, a faster hash for control-sequence names.

Profile at 6dc159d (`tools/profile.py`): macro expansion about 36%, line
breaking about 16% (node processing for OpenType fonts about 9% of it),
shipout about 13%, format loading about 3%; allocation and node freeing are
spread throughout.

## Benchmark documents (`bench/docs/`)

lualatex, same machine, one pass after the auxiliary files have settled
(three passes are needed from scratch):

| input | pages | wall time per pass (s) |
|---|---|---|
| `bench/docs/report.tex` | 127 | 2.9 |
| `bench/docs/article.tex` | 62 | 4.0 |

Both need math mode (`tabular`, the table of contents and `\maketitle` use
it), so retex can run them once math typesetting lands.
