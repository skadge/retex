# lualatex baseline

Measured on the reference machine (8 cores), LuaHBTeX 1.22.0 (TeX Live 2025/Debian),
warm caches (luaotfload font cache and names database already built), five runs.

| input | wall time (s) | max RSS |
|---|---|---|
| `samples/m0.tex` | 0.42–0.46, median 0.44 | ~110 MB |

Target for retex: ≤ 0.044 s on `samples/m0.tex`.

Machine-readable timings: `bench/baseline.json` (written by
`cargo xtask bench FILE --engine lualatex --save-baseline`; the m0 entry
measured 0.46 s median, xtask included).

## pgf suite baseline (real luatex)

`cargo xtask pgf --baseline` at pgf `f8665b68` (see `xtask/pgf.lock`),
l3build 2025-12-24, LuaHBTeX 1.22.0 (TeX Live 2025/Debian). Per-test results
are in `bench/pgf-baseline.json`. A full run takes about 90 s with `-j 8`. A
plain sequential `l3build check -e luatex` takes 5.5 min.

| config | pass | fail |
|---|---|---|
| `config-regression` | 12 | 8 |
| `config-examples` | 0 | 94 |
| `config-examples-pdf` | 7 | 1 |

Why tests fail with the installed luatex:

* **`\BEGINBOXTEST` undefined** (all 94 `config-examples`, plus regression
  gh-1205, gh-1358, gh-1405, gh-1467, gh-666-pgf, gh-666-tikz): the tests use
  box-test macros from a newer `regression-test.tex` than the one in TeX Live
  2025's l3build.
* **gnuplot not installed**: regression gh-1397 (plot data file
  `gh-1397.normal.table` not found). `pgfmanual-en-main-body` and
  `pgfmanual-en-tikz-plots` also call gnuplot, but they fail on
  `\BEGINBOXTEST` anyway.
* **Missing font**: regression gh-1436 needs the Hebrew font DavidCLM
  (fontspec error).
* **PDF difference**: `config-examples-pdf/pgfmanual-en-tikz-transparency`.
  The reference has `/ToUnicode` CMaps for the 8r-encoded Type 1
  NimbusRomNo9L fonts, and this installation does not write them. That is a
  TeX Live version or configuration difference.

The gate for the candidate is: every test that passes here must pass.
