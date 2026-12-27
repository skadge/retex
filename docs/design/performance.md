# Design: faster macro execution (P3)

The goal is 10× lualatex on real documents. This note holds the profiles,
the staged plan and the native-macro work; the ROADMAP keeps the summary.

## Where the time goes

Measured before the native macros, on `bench/docs/report.tex`: retex was
about 2.4× faster than lualatex (2.55 s against 6.25 s for one pass) and
about 0.7× on an expl3-heavy real-world document. A callgrind profile of
`report.tex` (7.3 G instructions):

| inclusive | where |
|---|---|
| 90% | expansion (`expand`): everything below is mostly inside it |
| 32% | `macro_call`: matching parameters, building argument lists, pushing the replacement |
| 30% | `scan_toks`: `\def`, `\edef` and `\xdef` bodies (expl3 `\tl_set:Nx`, `\cs_set:Npx`) |
| 18% | `conv_toks`: `\string`, `\detokenize`, `\meaning` and similar conversions |
| 14% | conditionals |
| 11% | Lua calls; about 8% of the total is in mlua's `scope` and call overhead, not in Lua code |
| 12% | shipout; 6% is deflate compression |
| 6.5% | line breaking |

In self time: `macro_call` and its argument handling take about 15%,
`get_next` about 10%, and allocation plus memcpy/memset about 6%. Most of
that is per-call `Vec` allocation and moving of token lists.

### ProfCollege (2026-10-30)

ProfCollege's manual (619 pages: luamplib, TikZ, xint, datatool,
listofitems, tcolorbox, nicematrix) is the slowest corpus document. Its
full build in compat mode, four passes: lualatex 1197 s; retex
1.6.0-beta.6 931 s (1.29×); 1.6.0-beta.7 775 s (1.54×).

The gain came from a bug: native state (`native/deps.rs`, the pgfmath
evaluator) kept control-sequence ids in thread-local state, which outlived
the engine of a pass. In the next pass, on the same thread, the ids no
longer matched, the natives' checks failed and the macros ran instead:
pass 1 took 186 s, passes 2–4 about 247 s. Each engine now has a unique
`instance`, and native state is renewed when it changes; every pass takes
about 195 s. On the corpus, pgfmanual went from 1.52× to 2.11×, the total
from 1.83× to 2.00×; single-pass documents did not change.

One full pass (≈194 s), sampled, inclusive time by the package that owns
the expanding macro:

| share | package |
|---|---|
| 23.8% | Lua, of which mplib ≈17% (the MetaPost interpreter is ≈7% of a MetaPost-heavy test; the rest is luamplib's TeX and Lua work around it) |
| 18.9% | pgf/TikZ |
| 15.8% | xint |
| 10.6% | other |
| 5.8% | datatool |
| 5.5% | listofitems |
| 4.5% | listings |
| 4.1% | tcolorbox |
| 4.0% | l3fp |
| 3.6% | simplekv |
| 2.7% | nicematrix |

On a microbenchmark of one ProfCollege macro, retex expands about 1.85×
faster than LuaTeX per step. Three changes to the core were measured and
reverted: zero-copy argument slices with an in-list fast path (slower),
a pool of argument buffers and an inlined end-of-list path in `get_next`
(no measurable change). 2× on ProfCollege (600 s) needs about −23%:
native xint arithmetic (9–12% expected), native list and key-value
parsing for listofitems, simplekv and datatool (7–10%), luamplib's glue
in Rust (5–8%), more pgf natives (4–7%). 3× needs more than natives: a
change to how macros are expanded: stage 1 below (precompiled macro
bodies) and after it.

## Staged plan

A JIT that compiles macros to machine code is the end of a path, not the
start. TeX's semantics leave little to compile statically:
- the meaning of every control sequence can change at any assignment;
- catcodes change how text becomes tokens;
- a macro can read tokens beyond its own arguments (`\futurelet`, delimited
  parameters, `\afterassignment`);
- `\tracingmacros` and errors must reproduce LuaTeX's log exactly.

So the plan is staged, and each stage is measured before the next one starts:

1. **Precompiled macro bodies (bytecode)**: at `\def` time, a macro is
   stored as a parameter-matching program and a replacement text with
   argument slots.
   - The matching program covers undelimited arguments, delimiters with the
     precomputed backtracking table of TeX §392, and the `\par` checks for
     non-`\long` macros.
   - Arguments become slices of one per-expansion arena instead of separate
     `Vec`s.
   - The replacement is pushed as a reference to the shared body plus the
     argument slices, with no copy.

   This targets the 15% in `macro_call` and most of the allocation, with
   no change in semantics. It is the "bytecode" the rest builds on.
2. **Inline caches and superinstructions**: each call site in a stored
   body caches the meaning it last resolved, guarded by a per-entry version
   number that every `eqtb` assignment to that entry increments.
   - Frequent primitive sequences get one fused operation. Candidates come
     from a profile of expl3 and LaTeX kernel code: `\expandafter` chains,
     `\csname…\endcsname`, `\ifx` and `\if…` tests followed by `\fi`/`\else`
     skipping, and the expl3 conditional and `\exp_args:N…` idioms.
   - A guard failure falls back to the general path.
3. **Expansion traces (tracing JIT)**: for hot macros, record what one
   expansion did, as long as it was *pure*: only expansion, no
   assignments, no input-file reads, no Lua, no tracing or error output.
   - The record is the sequence of primitive steps and the resulting token
     list, keyed by the macro and the shape of its arguments, and guarded
     by the versions of every control sequence it consulted and by the
     catcode regime if it ran `\string`/`\detokenize`.
   - Later calls with matching guards replay the trace, or reuse its result
     when the arguments are identical; any mismatch, active tracing or
     error falls back to the interpreter.
   - This is where most of expl3's cost is: deep chains of expandable
     macros whose definitions never change after the preamble.
4. **Native code**: only if traces still leave a significant share of the time in
   their replay loop. Compile hot traces with Cranelift, keeping the same
   guards and fallback.

## Native libraries

**Native libraries come before the stages.** The macro profiler (now
`retex profile`, see `profiling.md`) shows two
different situations:
- **No dominant library.** In an ordinary LaTeX document (`report.tex`), the
  cost is spread flat over thousands of tiny expl3 and LaTeX kernel macros
  (`\use_none:n`, `\use_i:nn`, `\__prg_TF_true:w`, `\exp_args:N…`). Only
  the generic stages help there.
- **One dominant library.** When a document uses a heavy TeX-coded library,
  that library dominates, and a native implementation of it is the
  largest single win. These libraries are LaTeX package files, readable
  under the clean-room rules, so their algorithms and rounding can be
  reproduced exactly. No relaxation of output is needed.

The mechanism is in `retex-engine/src/native.rs`:
- one specific *definition* is replaced, recognized by a fingerprint of its
  tokens;
- an implementation can decline before changing anything, so the TeX code
  runs;
- assignments only happen where main control would execute the body;
- expandable ones do not run under a single expansion step
  (`\expandafter`), where the body itself would be visible;
- nothing runs while tracing;
- `RETEX_NO_NATIVE=1` gives the reference for differential tests.

Candidates, by measured benefit (share of macro calls, and of input-stack
samples, a lower bound for the inclusive cost):

| library | where it dominates | measured | difficulty |
|---|---|---|---|
| `pgfmath` (`\pgfmathparse`, `\pgfmathsetlength`, functions) | TikZ plots, decorations, any computed coordinate | 45% of calls, ≥40% inclusive (`tikz-plots.tex`) | parser and TeX-dimension arithmetic; exact by construction |
| `l3fp` (`\fp_eval:n`, `\fpeval`, `\fp_set:Nn`) | siunitx rounding, l3draw, documents computing with `\fpeval` | 49% of calls, ≥57% inclusive (fp-heavy test) | 16-digit decimal, specified; transcendental functions follow l3fp's algorithms |
| pgf transformations (`\pgf@process`, `\pgftransformcm`, `\pgfpoint…`) | every TikZ picture | ≥13% inclusive (`tikz-plots.tex`) | small fixed set of dimension operations |
| `pgfkeys` | every TikZ option list | 10% of calls | handlers and search paths; medium |
| `l3keys`, `keyval` | package options, `\includegraphics`, siunitx and tcolorbox options | a few % in ordinary documents | medium to hard (many handlers) |
| siunitx number parsing and formatting | tables with `S` columns | not yet measured | medium |
| expl3 kernel micro-macros (`\use_i:nn`, `\exp_args:N…`, conditional endings) | everywhere | 2–3% of calls each | better served by stage 1 (generic) |

**Priorities from real documents.** One pass of each of four real-world
documents, profiled with natives on (the macro profiler, `perf`):
- a 30-page EU project proposal (35 G instructions);
- two ACM articles (acmart, biblatex, fontspec, unicode-math; 38 G and 57 G);
- an 82-slide beamer deck with TikZ (95 G).

Self time (`perf`) of the proposal and the first article: expansion 65% and
77%, memory allocation 12% and 7% (mostly token lists of macro arguments),
typesetting 8% and 5%, Lua 2–3%, fonts 2%, PDF writing 0–1%. So macro
processing is roughly three quarters or more of the time. In order:

| # | macros | measured | where | difficulty |
|---|---|---|---|---|
| 1 | hyperxmp `\hyxmp@add@to@xml`: a `\loop` setting `\lccode` of all 65536 characters on each of ~130 calls | **62%** of the article (38.2 → 14.3 G without the loop), **37%** of the other ACM article | every document loading hyperxmp (acmart and other publisher classes) | simple: the same assignments done in one engine operation, then `\lowercase` and the two `\xdef`s |
| 2 | xcolor colour handling: `\colorlet` (`\XC@col@rlet`), `\XC@splitcolor`, `\XC@edef` with `\in@` and `\@onelevel@sanitize` (over a million helper calls) | **36%** inclusive of the beamer deck; 2–4% of the others | beamer (colour themes re-set colours constantly), TikZ | medium: xcolor's colour models and expressions |
| 3 | pgf lengths and points: `\pgfmathsetlength` (beyond `\pgfmathparse`), `\pgf@process`, `\pgfpoint` | **28%**, 22%, 19% inclusive of the beamer deck; 10% and 10% of the proposal; 4–5% of the article | every TikZ picture, beamer's TikZ themes | medium; builds on the pgfmath native |
| 4 | key-value processing: `\__keys_set:nnn`, `\keyval_parse:NNn` (l3keys), `\XKV@setkeys` (xkeyval), `\setkeys` (keyval) | 21% + 16% inclusive of the article; 8% + 6% of the other ACM article; 4% + 4% of the proposal | package options, fontspec, `\includegraphics`, almost every modern package | medium (the parsing) to hard (l3keys' handlers) |
| 5 | fontspec font family setup (`\__fontspec_set_family:NnnN`, mostly via #4) and unicode-math `\setmathfont` | 32% and 19% of the article, 13% and 8% of the other | documents with `\setmainfont` and the like (preamble: once per build with snapshots) | hard; mostly through #4 and expl3 `prop`/`clist` mapping |
| 6 | pgfmath functions (`sin`, `veclen`, `atan2`, …) and pgf's direct calls into them | 8% of the beamer deck's calls, 3% of the proposal's | TikZ | medium (in progress) |
| 7 | biblatex internals: `\blx@listloop`, etoolbox `\etb@forlistloop`, `\ifblank` (105–124k calls), l3text `\text_titlecase`/sentence case | 15%, 12%, 3%, 9% inclusive (ACM articles, proposal) | documents with biblatex | `\ifblank` simple; the loops medium; l3text case mapping medium |
| 8 | microtype `\MT@setupfont` | 6% of both ACM articles | documents with microtype | medium |
| 9 | expl3 and LaTeX kernel micro-macros (`\use_i:nn`, `\@firstoftwo`, `\@gobble`, `\__prg_TF_true:w`, …) | 1–3% of calls each, everywhere | everywhere | generic: stage 1 (precompiled macro bodies) |

Status of #1 (`native/hyperxmp.rs`): `\hyxmp@add@to@xml` is native. The
loop's 65 536 `\lccode` assignments are one engine operation
(`Engine::define_codes_identity`, one save-stack entry that restores the
changed characters as the individual entries would, global assignments in
the group included); `\lowercase` and the two `\xdef`s still run as TeX.
The ACM article drops from 38.2 to 14.7 G instructions per pass, the other
from 57.4 to 36.6 G; PDFs and logs are identical with and without natives.

Status of #2 (`native/xcolor.rs`): `\colorlet{<name>}{<colour>}` with a
plain colour name (the `\XC@col@rlet` fast path: a `\let` of the two colour
macros, `\xglobal@` reset, `\lastnamedcs`) is native; colour expressions
(`red!50`, `.`), models and types still run as TeX. The beamer deck drops
from 94.4 to 74.2 G instructions per pass, with identical PDF and log. Next
there: `\colorlet{…}{.}` (8 900 calls, through `\extractcolorspec` and
`\XC@definecolor`). The native `\pgfmathparse` now also runs with
ragged2e's code in the `selectfont` hook (beamer): 74.2 to 52.8 G. `\colorlet`
itself (its two `\@testopt`s, with the `\reserved@…` and `\@let@token`
state they leave) is native too: 50.1 G. Colour expressions are native too
(`native/xcolormix.rs`): `\XC@split` mixing (`red!50!blue`, `.`,
`black!25`) in the rgb, gray and cmyk models with xcolor's dimension
arithmetic, `\XC@definecolor`'s normalization and driver text, `\color` of
names and expressions, `\colorlet[named]`, and pgf's colour mixins
(xxcolor's `\XC@mcolor`): 34.9 G (94.3 G without natives). Complements,
functions, model lists and conversions other than from gray still run as
TeX.

Status of #4 (`native/l3keyval.rs`): expl3's `\keyval_parse:nnn` (behind
`\keys_set:nn`, `\SetKeys`, package options) is native: commas and equals
signs of category 12 and 13, trimming and brace stripping as l3keyval does;
errors and blank keys decline. The ACM articles drop from 14.7 to 14.2 G and
from 36.6 to 36.1 G; the proposal is at 35.0 G (38.5 G without natives).
Next: l3keys' `\__keys_set_keyval:nn` and the key handlers, xkeyval.
expl3's `\__tl_trim_spaces:nn` (behind `\tl_trim_spaces:n`, l3clist and
l3keyval; `native/l3tl.rs`) is native too: the ACM articles 14.3 to 14.1 G
and 35.4 to 35.2 G, the proposal 33.1 to 33.0 G; 5 000 random lists
identical (`RETEX_TRIM_CASES=5000`).

Status of #3, first part (`native/pgfsys.rs`): pgf's PDF protocol, the
`\pgf@sys@bp` and `\pgfsysprotocol@literal` behind every path element, is
native: beamer deck 34.9 to 31.8 G, m5 samples 7–21% fewer instructions than
without natives. `\pgfmathsetlength` and `\pgfmathaddtolength` with a parsed
expression (`native/pgflength.rs`: the `\pgfmath@onquick` test, the native
`\pgfmathparse`, the register assignment) are native too: beamer deck 31.9
to 31.5 G; 5 000 random cases identical (`RETEX_PGFLENGTH_CASES=5000`).

Status of #7, first part (`native/etoolbox.rs`): etoolbox's `\ifblank` and
`\notblank` are native (expandable; 5 000 random arguments identical,
`RETEX_IFBLANK_CASES=5000`): the second ACM article 36.0 to 35.4 G, the
proposal 33.9 to 33.1 G.

**Lua functions.** Under LuaTeX, expl3's intarrays are Lua functions
(`expl3.lua`) called through `\luafunction`; l3regex keeps its matcher
state in them, so regex-heavy documents (mhchem, tabularray) make
millions of calls per pass. Calling a function directly instead of
compiling a chunk, and keeping the lent engine in the Lua state's app
data, made the calls cheap; the functions themselves now run natively
(`retex-lua/src/intarray.rs`: recognised by their stripped bytecode and
the library functions they captured, on expl3's own tables, with the
same `RETEX_NO_NATIVE` and `RETEX_NATIVE_DEBUG`). User time per pass,
before and after the natives (lualatex): tabularray's documentation
158 s to 101 s (91 s), arXiv 2207.01162 (mhchem) 7.7 s to 4.9 s
(5.8 s), an l3regex benchmark 5.1 s to 2.7 s (3.5 s). What remains is
TeX macro work in l3regex.

**l3regex.** That macro work is native now (`native/l3regex.rs`, see
`native-l3regex.md`): l3regex's compiler, automaton and matcher
transcribed step by step, with the state they leave. User time per pass
(on a loaded machine), before and after (lualatex): tabularray's
documentation 91 s to 26 s (120 s), arXiv 2207.01162 4.1 s to 1.1 s
(6.0 s), the l3regex benchmark 3.0 s to 0.05 s (3.4 s). In tabularray's
documentation l3regex is now under 1% of the time; codehigh's Lua
highlighting and tabularray's own code remain.

**Older TeX Live versions.** The natives also know the definitions of TeX
Live 2022, 2023 and 2024 (LaTeX 2022-11 to 2024-11, expl3 2023-02 to
2025-01, pgf 3.1.10, xcolor 2.14 to 3.02): pgf 3.1.10's parser, the older
`\selectfont` and `selectfont` hook, `\__fp_parse:n` without
`\group_align_safe_…`, and the one-argument `\__tl_trim_spaces:nn` (a
different calling convention, handled separately). Everything else binds
unchanged, except xcolor's colour expressions with xcolor before 3.02
(TeX Live 2022 and 2023: `\XC@getmod` leaves other state), which run as
TeX. The differential tests run against another year with
`RETEX_TEST_TL=<dir>` (a tree of that year's runtime archives and a format
retex built from it, see `crates/retex-cli/tests/common`), and
`RETEX_NATIVE_DEBUG=2` prints each dependency's fingerprint to compare
versions. With TeX Live 2026 (LaTeX 2026-06, expl3 2026-09, pgf 3.1.12)
the natives bind too, and their differential tests pass (see `docs/manual/chapters/testing.tex`).

Two costs that look large in the profiles are not native targets: graphicx's
`\Gscale@box@dd` and biblatex's `\blx@cite@footcite` show high inclusive
counts because the content they wrap (a scaled figure, a footnote) is
typeset inside them. Beamer's navigation bar (`\insertnavigation`,
`\slideentry`), quadratic in the number of slides, is 60–70% inclusive in
the deck, but its cost is #2 and #3 inside it.

The first prototypes are the arithmetic core of `\pgfmathparse` and the basic
operations of `\fp_eval:n`. Both fall back to TeX for anything outside
their subset.

Status of pgfmath (`native/pgfmath.rs`, `native/pgffunc.rs`):
`\pgfmathparse` runs natively for numbers, units, registers, all operators
(comparisons, `&&`, `||`, `!`, `?:`, postfix `!` and `r`), lists, scientific
notation and the functions sin, cos, tan, atan, asin, acos, atan2, veclen,
sqrt, abs, min, max, mod, round, floor, ceil, exp, ln, pow, deg, rad,
factorial, pi, e, rnd and rand (pgf's own generator), in degrees and
radians, with exactly the digits of the TeX code: the functions are
transcribed with TeX dimension arithmetic and pgf's tables. The function
macros pgf calls directly (`\pgfmathsin@`, `\pgfmathveclen@`,
`\pgfmathatan2@`, `\pgfmathdivide@`, … 19 of them) are natives too.
Differential tests: 5 428 random expressions and 4 000 direct calls
identical (`RETEX_PGFMATH_CASES=4000`). The m5 samples now take 70–93% of
the instructions they take without natives (`tikz-plots.tex` 0.70). Next:
`\pgfmathsetlength` and `\pgfpoint`, and the preamble, where LaTeX's hook
initialization makes `\pgfmathparse` decline.

`l3fp` status (`native/l3fp.rs`): `\__fp_parse:n` evaluates literals,
`+ - * /`, signs, parentheses, `abs`, `min`, `max`, `round` and `sqrt`
natively (correctly rounded, as l3fp), and `\__fp_to_decimal_dispatch:w`
formats the result: `\fp_eval:n` takes 4 macro calls instead of about 300,
and a document of basic `\fpeval`s runs 7× faster. Variables and constants
(`\l_..._fp`, `\c_pi_fp`), comparisons (`<`, `=`, `>`, `!`, combined and
chained), `&&`, `||`, `?:` and `!` are native too, with l3fp's precedences,
so `\fp_compare:nTF` and `\fp_compare:nNnTF` run natively; differential
test: 5 000 random expressions identical (`RETEX_L3FP_CASES=5000`). Next:
the transcendental functions. On
random arguments `exp` and `ln` (3000 values) agree with correct rounding,
but `sin` differs once in 1500: exact results need l3fp's own fixed-point
algorithms (`l3fp-extended`, `l3fp-expo`, `l3fp-trig`) reproduced step by
step.

## Japanese documents (2026-12-27)

The manual of luatexja-ruby (20 pages, one pass, warm caches) took 8.1 s
against 5.9 s in lualatex. Medians of five runs on the same two cores:

| document (one pass) | before | after | lualatex |
|---------------------|-------:|------:|---------:|
| luatexja-ruby       |  8.1 s | 5.9 s | 5.9 s |
| ltjclasses          |  3.8 s | 3.2 s | 3.6 s |
| ltjsclasses         |  5.1 s | 4.6 s | 4.5 s |

With the machine's memory more fragmented, luatexja-ruby took 10.4 s before
and 6.7 s after (lualatex 7.3 s).

- **Huge pages** (1 to 3 s of luatexja-ruby). mimalloc asks for transparent
  huge pages. On a machine whose free memory is fragmented the kernel tries
  to compact it at each fault: 0.9 to 1.5 s per gigabyte, against 0.27 s
  with pages of 4 KB. Small documents are 5 to 10% faster with huge pages,
  so they stay on until the time spent in the kernel exceeds 0.5 s per
  gigabyte (`alloc::limit_huge_pages`).
- **Font tables** (1 s). luatexja reads the tables of each of its 70 or so
  fonts. In luaotfload `resources` and `shared.rawdata` are one table for
  all node-mode fonts of a file, and now are here (`otfdata::of_file`); the
  file was read again for each font to find its vertical metrics. The
  tables of the `characters` are made by one call each.
- **End of the pass** (0.5 s). mlua collected all garbage before
  `lua_close`, which frees everything and calls the finalisers itself.
- **Calls into the engine**. These documents call the `node.direct`
  functions about 10 million times in a pass. A call takes 60 to 70 ns,
  against 10 to 15 ns in LuaTeX; about 10 ns were saved by keeping the
  engine's reference in a thread-local. The rest is mlua's.

## Independent of the stages

- **Lua calls**: register engine access once instead of creating an mlua
  `scope` per call. This is about 8% of `report.tex`.
- **Parallel PDF work**: compress page streams and fonts on worker threads
  (deflate is 6%).
- **Preamble snapshots**: already done (`snapshot.rs`); they remove the
  preamble from every rerun.

## Gate for each stage

- every suite, sample and ini-log test stays identical (the CI's tests
  check this);
- `bench/` and the expl3-heavy samples get measurably faster: at least
  10% for stage 1, and progress towards 10× lualatex for the whole
  section.
