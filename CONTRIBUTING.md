# Contributing to retex

## Ground rules

* **Gate.** Every commit passes `cargo xtask ci`, which runs
  `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace` (except the tests marked
  `#[ignore = "slow: ..."]`; the doctests of the library's guide
  included), `cargo rustdoc -p retex -- -D warnings` (the documentation
  that docs.rs shows, without broken links) and
  `cargo clippy -p retex --no-default-features` (retex without package
  downloads). It also checks the length of the Rust files
  (`cargo xtask file-sizes`): 2000 lines at most, or the file's own limit
  in `xtask/file-sizes.txt`. Before a release, `cargo xtask ci --full` runs
  those too, and checks the minimum Rust version (`cargo +1.88 check`).
* **Releases.** A tag `X.Y.Z` (the version of `Cargo.toml`, without a `v`)
  starts the GitLab pipeline of `.gitlab-ci.yml`: the programs for Linux, Windows and
  macOS are cross-compiled on Linux, as `cargo xtask cross` does, and the
  release is created with them and the version's changelog section. The
  pipeline does not run the tests, so run the gates above before tagging.
  The whole checklist (documentation, version numbers, crates.io, PyPI)
  is in `RELEASING.md`.
  In a pipeline run from the web UI, the same build is started by hand
  (the `build` job). Pushes start no pipeline.
* **Tests with every change.** Unit tests live next to the code. Behaviour
  observable from TeX gets a differential test against the system `luatex`
  (see *Oracle* below). Every bug fix adds a regression case.
  The integration tests of the `retex` crate are grouped by subject
  (`tests/native/`, `tests/office/`, `tests/lua/`, `tests/cli/`), one
  program for each group, with shared helpers in `tests/common/`. A test
  that builds with the library goes in a file of its own, because a build
  changes the directory of its process.
* **No `unsafe`** outside the audited sites listed in `ARCHITECTURE.md`. Each
  crate starts with `#![forbid(unsafe_code)]` unless it is one of those sites.
* **No panics on user input.** Malformed TeX, fonts, images or format files
  produce diagnostics, never panics. Internal invariant violations may use
  `debug_assert!` or `unreachable!` with a comment.
* **Errors.** Libraries return typed errors (`thiserror`). TeX-level errors
  are printed exactly the way LuaTeX prints them, because the log is an API
  that l3build test suites diff byte for byte.
* **Dependencies.** Only well-established, stable crates, each justified in
  `DEPENDENCIES.md`. Adding one requires an entry there.
* **MSRV.** Rust 1.88 (`rust-version` in the workspace manifest).
* **Package downloads are a cargo feature.** `download` (on by default in
  the `retex` crate, which passes it to `retex-texlive`) brings the HTTP
  client, xz, tar and the signature check. Without it
  (`cargo build -p retex --no-default-features`, and always for the
  browser's WebAssembly build) retex must build and pass its tests;
  `cargo xtask ci` lints that build. Code that downloads goes under
  `#[cfg(feature = "download")]`.
* **Tests never use the network.** `.cargo/config.toml` sets
  `RETEX_OFFLINE=1` for `cargo test` and `cargo run`; the tests of
  downloads set it to 0 and use the local repository of
  `crates/retex-texlive/testdata/` (TeX Live's layout, signed with a
  test key; `make-repo.sh` remakes it).
* **Style.** `rustfmt` defaults; doc comments on every public item; module
  docs explain the TeX concepts involved and cite *TeX: The Program* (§ numbers)
  or the LuaTeX manual where relevant.

## Provenance and licensing: clean-room rule

retex is released under CC0-1.0 and is a **strict clean-room
reimplementation**.

**Never read the source code of any third-party implementation**, whatever
its license (GPL, MIT, Apache, …). That includes LuaTeX, pdfTeX, luaotfload,
ConTeXt's fontloader, HarfBuzz, FreeType, fontTools, l3build's Lua code, PDF
libraries (qpdf, poppler, pdf.js, …) and any Rust, Python or C library
implementing the same things.

Allowed sources:

1. **Output of running lualatex/luatex** on test documents we write: PDFs,
   `.log` files and terminal output.
2. **Values returned by the documented Lua API** of LuaTeX, called from our
   own test documents (e.g. `tex.primitives()`, `token.create(name).cmdname`,
   `token.commands()`). `crates/retex-engine/data/` holds data obtained this
   way; each file documents how it was produced.
3. **Published documentation and specifications:** the LuaTeX reference
   manual, the TeXbook, the e-TeX manual, user documentation of LaTeX
   packages and tools, and the OpenType, CFF, Type 2 charstring and PDF
   specifications.
4. ***TeX: The Program*** (`tex.web`, D. E. Knuth) and the e-TeX change file
   (`etex.ch`). Both are permissively licensed published programs and may be
   used as references for TeX82 and e-TeX semantics.
   ***METAFONT: The Program*** (`mf.web`, D. E. Knuth), under the same
   terms as `tex.web`, may be used the same way: for the algorithms LuaTeX
   shares with it (the random number generator behind `math.random` and
   `tex.uniform_rand`) and for MetaPost, which is built on METAFONT.
   **MetaPost's source** (`mp.w` and the other CWEB files of `mplibdir`,
   by John Hobby and Taco Hoekwater; in the public domain) may be used as
   a reference for MetaPost and its `mplib` library. The libraries
   MetaPost links (MPFR, GMP, decNumber) and LuaTeX's Lua binding of
   mplib (`lmplib.c`) are not public domain and must not be read.
5. **TeX macro files and data files** (`latex.ltx`, packages, pattern files,
   fonts). These are inputs that retex reads at run time. They are never
   vendored into the repository.

Anything learned from a forbidden source must not be used. If that happens by
accident, report it and rewrite the affected code from allowed sources.

## Developer commands

Each command takes the candidate engine as `--engine CMD` (default
`target/release/retex`). `CMD` may include arguments, for example
`--engine "target/release/retex --passes=1"`. Relative paths resolve against
the current directory. Every engine run sets `SOURCE_DATE_EPOCH`,
`FORCE_SOURCE_DATE=1` and `MKTEXFMT=0`; the last one stops kpathsea from
building formats into the user's TeX tree. To self-test a change to the
tooling, use `lualatex` (or `luahbtex` for `pgf`) as the candidate. The result
must be "identical".

Required tools: `lualatex`, `kpsewhich`, and poppler's `pdftoppm`, `pdffonts`
and `pdfinfo`. `pgf` also needs `git`, `l3build`, `texlua`, `curl`, `unzip`,
and coreutils' `timeout` and `sha256sum`. `latex2e` and `l3` need `git`,
`l3build`, `texlua`, `luatex`, `luahbtex` and `timeout`.

### Oracle

```sh
cargo xtask oracle tests/gate/m0.tex
cargo xtask oracle tests/gate/text/        # every document below a directory
cargo xtask oracle 'tests/gate/**/*.tex'  # glob (quoted; *, ?, **)
cargo xtask oracle samples/paper/          # the showcase documents too
cargo xtask oracle tests/gate/m0.tex --engine lualatex   # self-test
```

The oracle copies the input's directory into two temporary directories,
leaving out generated files and the document's own PDF. It runs
`lualatex -interaction=nonstopmode` in one and the candidate in the other, at
the same time, then compares:

1. **exit status**;
2. **log**: physical lines are rejoined where they break at 79/80 bytes, then
   normalized. Normalization removes the banner line, TeX tree, home and
   work-directory paths, luaotfload cache and name-database messages, memory
   and PDF statistics, the PDF byte size and memory addresses. The first
   differences are shown as a unified diff;
3. **PDF**: page count (`pdfinfo`) and `pdffonts` rows (name without the
   subset tag, type, encoding, emb/sub/uni);
4. **rasters**: `pdftoppm -r 300 -png`, compared pixel by pixel. The oracle
   prints the number of differing pixels per page and writes
   `target/oracle/<stem>/<stem>-page-N-diff.png`. The image shows a faded
   reference, with ink only in the reference in red and ink only in the
   candidate in blue.

The exit code is 0 only if everything matches. With several inputs, a summary
table follows.

retex reaches the auxiliary-file fixed point by itself. To match, the
reference `lualatex` is rerun until no file other than the log and PDF
changes (at most 5 runs). A candidate whose program name starts with `lua` is
driven the same way, and so is any candidate given `--external-passes`.
`--single-pass` runs both engines once. `--keep` keeps the temporary
directories and prints their paths. `--timeout SECS` (default 600) limits
each run.

### SyncTeX

```sh
tools/synctex-compare.py tests/gate/text/*.tex          # forward and inverse search
tools/synctex-compare.py --bytes tests/gate/text/basic-math.tex   # and the files
```

The script compiles each document with `lualatex -synctex=1` (rerun until
the `.aux` file settles, with BibTeX or biber) and with
`target/release/retex -synctex=1`, then runs `synctex view` for every line
of the document's own input files and `synctex edit` for a grid of points
(`--grid 12x16`) on each page, with both files, and reports the queries
whose answers differ. `--bytes` also compares the uncompressed files (the
output directories, which have names of the same length, replaced by a
placeholder). `--env VAR=VALUE` sets the environment of both engines,
`--keep` keeps the output directories.

### Benchmarks

```sh
cargo xtask bench tests/gate/m0.tex [--runs 5] [--min-speedup 10] [--engine CMD]
cargo xtask bench tests/gate/m0.tex --engine lualatex --save-baseline
```

Each engine compiles its own copy of the input directory: one warm-up run,
then `--runs` measured runs (default 5). The command prints the median and
minimum wall time of both engines and the speedup (ratio of medians). It fails
if the speedup is below `--min-speedup` (default 10) or if the candidate
produces no PDF.

`bench/baseline.json` holds lualatex timings from the reference machine, keyed
by input. When an entry exists, the current lualatex median is printed next to
it, which shows whether the machine is noisier than usual. `--save-baseline`
records the current lualatex timings. `bench/BASELINE.md` is the
human-readable summary.

### pgf/TikZ suite (litmus test)

```sh
cargo xtask pgf --baseline                 # real luatex -> bench/pgf-baseline.json
cargo xtask pgf                            # candidate   -> bench/pgf-results.json
cargo xtask pgf --engine luahbtex          # self-test: must match the baseline
cargo xtask pgf --filter 'regression/gh-14' -j 4
```

* **Checkout.** The command clones <https://github.com/pgf-tikz/pgf> into
  `target/pgf`, or reuses it, at the commit pinned in `xtask/pgf.lock`. To
  move the pin, edit the lock file, run `--baseline` and commit both files.
* **Test runs.** It runs `l3build check -c CONFIG -e luatex NAME` for every
  test of `config-regression`, `config-examples` and `config-examples-pdf`,
  spread over `-j N` workers (default: the number of CPUs). Each worker uses
  its own hard-linked mirror, `target/pgf-work/wK`. The clone itself is never
  modified.
* **Test harness.** pgf's references need a newer l3build `regression-test.tex`
  than TeX Live 2025 ships (`\BEGINBOXTEST`). The command downloads the
  l3build release pinned in `xtask/pgf.lock` (TDS archive, SHA-256 checked)
  and extracts only its TeX macro files into `target/l3build-<version>/`.
  That directory goes first on `TEXINPUTS` for the reference and the
  candidate alike. The installed TeX tree and the installed l3build program
  are not changed.
* **Engine override.** The `luatex` engine is replaced through l3build's
  documented `specialformats` table. A generated script,
  `target/pgf-work/l3build-engine.lua`, sets
  `specialformats.latex.luatex = {binary = "engine.sh", format = "lualatex"}`
  and then runs the installed `l3build.lua` with `texlua`. The generated
  `target/pgf-work/engine.sh` prepends the harness to `TEXINPUTS` (l3build
  sets it to `.:<pgf>/tex//:` itself) and runs the candidate, or `luahbtex`
  for `--baseline`. The candidate is called exactly like luatex:
  `CMD --fmt=lualatex -interaction=nonstopmode -shell-escape -utc
  -jobname=NAME "\input NAME.lvt"`. So the candidate must accept luatex's
  command line and run single-pass; the default candidate is
  `target/release/retex --compat=lualatex --passes=1`. l3build sets
  `max_print_line=9999` in the environment, which the engine reads through
  kpathsea like luatex.
* **Output.** The command prints a per-test table, including the baseline
  status when there is one. It writes JSON with each test's status, time and
  failure reason (first TeX error, missing gnuplot, size of the difference).
  The terminal output, log and `.diff` file of each test are kept in
  `target/pgf-work/out/CONFIG/`. With `--filter REGEX` (matched against
  `CONFIG/NAME`), only the matching tests run, and only their entries in the
  existing JSON file are updated.
* **Font subset tags.** A test whose difference file shows nothing but
  different font subset tags (the six letters in `/BaseFont /ABCDEF+Name`
  and their forms in ToUnicode CMaps) gets status `pass-tags`. It counts as
  passing, also for the gate, and the summary shows it separately. luatex's
  rule for choosing the tags is unknown; they do not affect rendering.
* **Exit code.** `--baseline` always succeeds. Otherwise the command fails if
  any test that passes in the baseline fails with the candidate (the gate in
  ROADMAP.md). `--timeout SECS` (default 1800) limits each test.
  `--list` prints the selected tests and stops.
* **Other TeX Live years.** `--tl YEAR` (all four suites) tests the
  revisions of `xtask/SUITE-tlYEAR.lock`, checked out into
  `target/SUITE-tlYEAR`, with results in `bench/SUITE-tlYEAR-*.json`. The
  reference is then that year's luahbtex put first on `PATH`, and the
  candidate a wrapper that gives retex that year's tree and format;
  `tools/tl-wrappers.sh` writes both (see `docs/manual/chapters/testing.tex`).

### LaTeX team suites (latex2e, expl3)

```sh
cargo xtask latex2e --baseline            # real luatex -> bench/latex2e-baseline.json
cargo xtask latex2e                       # candidate   -> bench/latex2e-results.json
cargo xtask l3 --baseline                 # real luatex -> bench/l3-baseline.json
cargo xtask l3 --filter 'l3kernel/build/m3fp' -j 4
```

These run the l3build regression suites of
<https://github.com/latex3/latex2e> (kernel and required packages) and
<https://github.com/latex3/latex3> (expl3, l3packages, l3experimental,
l3trial), cloned into `target/latex2e` and `target/l3` at the commits pinned
in `xtask/latex2e.lock` and `xtask/l3.lock`. The pins match the LaTeX and
expl3 releases of the installed TeX Live (see the lualatex banner). The lock
files also list the l3build modules to test. The options, outputs and gate
are those of `pgf`; test ids are `MODULE/CONFIG/NAME`, with `build` for a
module's own configuration.

* **Tests.** For each module, every configuration of its `checkconfigs`
  whose `checkengines` include luatex takes part, with the tests of its
  `testfiledir`. Each runs as `l3build check [-c CONFIG] -e luatex NAME` in
  the module's directory of a worker mirror (`target/SUITE-work/wK`). Tests
  are handed out in chunks of one module and configuration; within a chunk,
  later tests pass `--rerun`.
* **Engine override.** Both repositories build their own LaTeX formats in
  the sandbox (`luahbtex -ini` or `luatex -ini`) and then run the tests with
  `luahbtex --fmt=lualatex`. The engine is replaced through `PATH`: the
  generated `target/SUITE-work/bin/luahbtex` and `luatex` run the candidate
  (or the installed programs for `--baseline`) for both steps. retex loads
  a format of its own that it finds on the format search path (the test
  directory) and otherwise uses its format cache.

### babel suite

```sh
cargo xtask babel --baseline              # real luatex -> bench/babel-baseline.json
cargo xtask babel                         # candidate   -> bench/babel-results.json
cargo xtask babel --filter 'tlb18' -j 4
```

This runs the l3build regression tests of <https://github.com/latex3/babel>,
cloned into `target/babel` at the commit pinned in `xtask/babel.lock` (the
babel release of the installed TeX Live). The options, outputs and gate are
those of `pgf`; test ids are `CONFIG/NAME`.

* **Tests.** babel's `build` configuration only lists pdftex, and l3build
  skips the other engines. Every configuration without luatex gets a
  generated twin in the worker mirrors (never in the checkout):
  `config-luatex.lua` for `build`, with `checkengines = {"luatex"}`,
  `stdengine = "luatex"` and the same `testfiledir`. So all tests run with
  luatex: `config-luatex/NAME` (`testfiles`) and `config-lua/NAME`
  (`testfiles-lua`). Most references were made with pdftex, so most tests
  fail with the real luatex too; the baseline decides which tests count.
* **Engine override.** babel unpacks its sources with pdftex and builds no
  format; the tests run `luahbtex --fmt=lualatex`, replaced through `PATH`
  as for the LaTeX team's suites.

### DOCX schemas

```sh
cargo xtask ooxml --xsd DIR article.docx   # or RETEX_OOXML_XSD=DIR
cargo xtask ooxml --xsd DIR talk.pptx
```

This validates the WordprocessingML parts of DOCX files (the document,
its styles, numbering, footnotes and settings) and the PresentationML
and DrawingML parts of PPTX files (every XML part under `ppt/`: slides,
layouts, masters, notes, themes) against the transitional schemas of
ECMA-376 with `xmllint --schema`. Word and PowerPoint reject elements
out of the schemas' order that other readers accept, so a change of the
DOCX or PPTX writer is checked this way. The schemas are not in the repository:
`DIR` is the folder of `OfficeOpenXML-XMLSchema-Transitional.zip`, in
Part 4 of ECMA-376 (5th edition) on Ecma International's site.
`crates/retex-cli/tests/office/docx_output.rs` checks the order of the
elements Word reads as sequences without them;
`crates/retex-cli/tests/office/pptx_output.rs` checks the structure of the
PPTX packages.

### ODT layout

```sh
cargo xtask odt-check                     # the torture suite tests/odt/
cargo xtask odt-check tests/odt/footnotes/ samples/paper/
cargo xtask odt-check --format docx       # the DOCX output instead
cargo xtask odt-check --corpus --limit 30 -j 2   # cached corpus documents, ranked
```

The tests of `crates/retex-cli/tests/office/odt_output.rs` check the XML of
the ODT; this command checks the ODT as LibreOffice lays it out. For
each document, retex writes the PDF and the ODT (or DOCX), LibreOffice
(`soffice --headless --convert-to pdf`, a private profile for each of
the `-j` workers, 3 by default) converts the ODT to PDF, and the two
PDFs are compared at the scale of the page. The words come from
`pdftotext -raw -bbox`, the fonts from `pdftohtml -xml`, pictures and
rules from 40 dpi page images, and the text block from the lengths TeX
writes to the log (`\textwidth`, `\topmargin`, ...), which also place
each word in the head, the body, the footnote area or the foot. A
document fails when LibreOffice does not convert it, or on one of these
checks:

1. **pages**: the page count (the last page counted by how full it is)
   within a ratio of 0.75 to 1.34, and the page size;
2. **text**: the normalised words (ligatures expanded, lower case,
   hyphenation at line ends undone, mathematics left out) aligned as
   sequences; text missing, added or out of order beyond 2%, 2% and
   15%;
3. **zones**: running heads and feet on the same share of pages with
   the same words and page numbers, footnote text in the footnote area,
   pictures in the same zone;
4. **horizontal**: the text block on odd and even pages, then short
   lines and pictures within 5% of the text width of their place;
5. **vertical**: for documents of one or two pages, lines set off by
   space and pictures within 8% of the text height;
6. **footnotes**: the marks of the notes (raised, or on the line as
   with babel-french) and the raised marks in the text.

Head and foot rules are compared too, as warnings: the ODT output
documents them as lost. The tolerances are in
`xtask/src/odtcheck/tolerance.rs`. A soft score, the similarity of the
blurred page images, ranks the HTML report (`target/odt-check/report-odt/index.html`,
or `--report DIR`), which shows the verdicts and the pages side by side,
worst first. `tests/odt/expected-failures.txt` (`expected-failures-docx.txt`
for `--format docx`) lists the documents of the suite that fail at
present, with the reason; a document that fails without being listed
fails the run, and a listed document that passes is reported. `cargo
xtask ci --full` runs the suite. `ODTCHECK_DEBUG=1` writes each side's
words, zones, pictures and rules beside the thumbnails.

### SVG suite

```sh
cargo xtask svg                           # -> bench/svg-results.json
cargo xtask svg --save-baseline           # -> bench/svg-baseline.json
cargo xtask svg --filter pattern -j 4
```

This converts the SVG files of resvg's test suite
(<https://github.com/linebender/resvg>, a shallow sparse checkout in
`target/resvg` at the commit pinned in `xtask/svg.lock`, the release that
goes with retex's usvg) with `retex-image`'s `svg2pdf` example, renders
each PDF at the size of resvg's reference PNG with `pdftoppm` (and with
Ghostscript when that fails, because poppler leaves seams between pattern
tiles)
and compares the two. A pixel is wrong if no reference pixel within one
pixel of it is within 80 in every channel; a test passes with less than
1% wrong pixels. Filters are not converted, so their tests are counted
apart. The gate is that every test that passes in the baseline still
passes.

### Corpus (arXiv papers, CTAN documentation)

```sh
cargo xtask corpus run -j 4               # -> target/corpus/results.json
cargo xtask corpus run --tag beamer --engine "target/release/retex profile"
cargo xtask corpus add 2104.01234         # fetch, tag, check with lualatex
```

The corpus is a set of real-world documents pinned in
`corpus/manifest.toml` (downloaded into `~/.cache/retex-corpus`, never
committed), compiled with lualatex (cached) and the candidate. Exit
status, log, pages and rasters are compared, with times and speedups. `run` also needs `curl`, `tar`, `gzip`, `unzip`,
`sha256sum`, and `biber`, `bibtex` and `makeindex` for the reference. See
`docs/manual/chapters/testing.tex`.

### Bibliographies (BibTeX, biber)

```sh
cargo xtask bib run -j 3                  # -> target/bib/results.json
cargo xtask bib run --self --tool bibtex  # self-test: all must pass
cargo xtask bib run 'bibtex-unit/names-*'
```

This runs retex-bib's `bibtool` example and the installed `bibtex` and
`biber` (cached references) on targeted cases, every installed `.bst`
file, corpus databases, biblatex's examples and an option sweep, and
compares the `.bbl` files, exit statuses and normalized warnings. Also needs
`lualatex` and `gzip`. See `docs/manual/chapters/testing.tex`, and
`docs/manual/chapters/provenance.tex` for the clean-room rules of the
area.

### The Python package

```sh
cargo xtask python         # its wheel (maturin), tested in a new virtual environment (uv)
```

Needs `maturin` and `uv` on `PATH` (`uv tool install maturin`). The
tests are in `crates/retex-python/tests`: `test_retex.py`, a quick smoke
test, and the full suite, `test_outputs.py` (every output format and
`save`), `test_documents.py` (options, inputs, pictures, BibTeX, biber,
makeindex, Lua, fonts, TikZ, MetaPost, robustness), `test_diagnostics.py`
(errors, warnings, `RetexError`), `test_threads.py` (builds from several
threads, the GIL, many builds in a process) and `test_stubs.py` (the type
stubs against the module; `mypy --strict` or `pyright --strict` on a
typed example when installed). Tests needing a TeX Live package or font
that is not installed are skipped. `cargo xtask ci --full` runs them all
(and fails, saying how to install them, without `maturin` and `uv`); a
single module runs with `cargo xtask python --keep`, then
`<venv>/bin/python -m unittest -v test_outputs` in the tests directory.

Or manually:

```sh
cd crates/retex-python
maturin build --release --zig --compatibility manylinux_2_28   # needs zig on PATH
uv publish ../../target/wheels/retex-*.whl                     # maturin upload is deprecated
```

### Windows and macOS

```sh
cargo xtask cross          # clippy for x86_64-pc-windows-gnu and aarch64-apple-darwin
cargo xtask cross --wine   # and the tests and the samples under Wine
```

Both targets are cross-compiled with zig as the C compiler of the bundled
C code (Lua, mimalloc). Needed: `rustup target add x86_64-pc-windows-gnu
aarch64-apple-darwin`, `zig` on `PATH` (for example `uv tool install
ziglang` and a link to its `zig`), `cargo install cargo-zigbuild`, and for
`--wine` Wine and `pdftoppm`. Under Wine, the tests of the Windows build
run (tests that need Unix, such as snapshots or shell commands, are
compiled for Unix only), and retex.exe reads this machine's
TeX Live (its `texmf.cnf` directories are passed as `TEXMFCNF`), and each
document of `tests/gate/` and of the showcases of `samples/` is compared at 300 dpi with its
reference PDF. The two index samples cannot pass there: makeindex is a
Linux program on this machine, which retex.exe cannot start.

## Profiling

`RETEX_TIMING=1` prints phase timings (format load, Lua chunks, font
loading) and `RETEX_LUA_PROFILE=1` samples Lua code. For the engine itself,
`tools/profile.py` is a gdb-based sampling profiler (`perf` may not be
permitted). The comment at its top explains its usage.
