# Corpus runs: arXiv papers and CTAN documentation

`cargo xtask corpus` compiles real-world documents with the reference
`lualatex` and the candidate engine and compares the results. The l3build
suites test packages one feature at a time; the corpus tests what users
compile: papers with their own macros, publisher classes, shipped
bibliographies and many figures, and the documentation of popular packages.
It serves conformance testing and profiling: any engine command can be the
candidate.

```sh
cargo build --release -p retex
cargo xtask corpus fetch                   # download what is not cached yet
cargo xtask corpus run -j 4                # everything; see the table and summary
cargo xtask corpus run --tag beamer        # entries with a tag
cargo xtask corpus run '2104.*' siunitx    # entries by name (wildcards)
cargo xtask corpus run --engine lualatex   # self-test: all must be identical
cargo xtask corpus run --engine "target/release/retex profile"
cargo xtask corpus run '24*' --prelude '\DocumentMetadata{tagging=on}'  # both engines, tagged
cargo xtask corpus list --tag tikz-heavy
```

## The manifest

`corpus/manifest.toml` lists the entries, in a subset of TOML (one-line
strings, integers and string arrays):

```toml
[[entry]]
name = "1706.03762v7"
title = "Attention Is All You Need (cs.CL, 2017)"
source = "arxiv:1706.03762v7"
sha256 = "2e7a7d9ee2520d22eb23dae0cb148e167be02a30d6cb3f11b1c67723194339c6"
main = "ms.tex"
tags = ["arxiv", "cs", "article", "natbib", "microtype", "hyperref", "xcolor"]
```

* **`source`**: `arxiv:ID` with a version, downloaded from
  `https://arxiv.org/e-print/ID`; `texlive:PKG.doc` or `texlive:PKG.source`,
  an archive of the frozen TeX Live 2025 repository (`tlnet-final` on the
  TeX Live historic archive; `RETEX_CORPUS_TLNET` selects another mirror of
  it), which is how CTAN package documentation is pinned: CTAN itself keeps
  only the current version of a package; or `url:URL` for anything else.
  Entries may share a source (several examples of one package).
* **`sha256`**: of the downloaded archive. `fetch` refuses an archive whose
  hash differs.
* **`main`**: the main file, relative to the archive's root. The engines
  run in its directory, on a copy of the whole tree.
* **`tags`**: the source (`arxiv`, `ctan`), the arXiv field (`math`, `cs`,
  `physics`, `stat`, `q-bio`, ...), the document class (`article`,
  `revtex4-2`, `ieeetran`, `acmart`, `amsart`, `llncs`, `beamer`,
  `ltxdoc`, ...), notable packages (`tikz`, `pgfplots`, `biblatex`,
  `natbib`, `fontspec`, `unicode-math`, `siunitx`, `tcolorbox`, ...), and
  `tikz-heavy` (15 or more pictures), `expl3`, `figures` (10 or more
  `\includegraphics`), `bbl` (a shipped `.bbl` file), `dtx` and `large`
  (50 pages or more).
* **`exclude`**: why the entry is not run (lualatex fails on it, for
  example). Such entries document the attempt; `--all` includes them.
* **`timeout`**: limit of each engine run in seconds (default 600).
* **`prepare`**: jobs each engine runs before the document, in its
  directory, each `JOB=CODE` (`-jobname=JOB` with `CODE` as the first
  line), for files the document's own build makes first: the beamer user
  guide's pictures of the themes, one small deck each. They are not
  timed, and only the document's PDF is compared.

The documents are not in the repository: their licenses vary.

## The cache

Archives are unpacked into `$RETEX_CORPUS_DIR`, by default
`~/.cache/retex-corpus` (`$XDG_CACHE_HOME/retex-corpus`;
`~/Library/Caches/retex-corpus` on macOS). It is outside the checkout, so
that `cargo clean` and worktrees do not download everything again (each
arXiv download costs the arXiv servers), and it is not tied to a retex
version, unlike retex's own cache. With every source fetched and the
references made, it takes about 700 MB; point `RETEX_CORPUS_DIR` at
another disk if the home directory is short of space
(`export RETEX_CORPUS_DIR=/mnt/data/retex-corpus`).

* `src/<source>/`: the unpacked tree of each source (symbolic links are
  removed), with `src/<source>.sha256` recording the archive's hash. The
  archive itself is deleted after unpacking.
* `reference/<entry>/`: lualatex's PDF, log and terminal output, with
  `reference.json` (exit status, runs, time, pages, first error). It is
  reused while the archive hash, the main file and `lualatex --version`
  are the same; `--fresh-reference` recompiles it.

Downloads use `curl` with a descriptive User-Agent. Requests to arXiv
(sources and the API) are at least 3 seconds apart, also across xtask
processes (the time of the last one is kept in the cache), as arXiv's
terms of use ask.

## `run`

For each selected entry that is not excluded (fetching what is missing):

1. **Reference.** `lualatex -interaction=nonstopmode` is rerun until no
   file other than the log and the PDF changes (at most 5 runs), like the
   oracle does. Between runs, the tools of a build driver run when their
   inputs changed: biber (biblatex's `.bcf` file), BibTeX (the `.aux`
   file's `\citation`, `\bibdata` and `\bibstyle` lines) and makeindex
   (the `.idx` file, unless the document made the `.ind` file itself). A
   `.bbl` file shipped with the source, as arXiv requires, is only
   regenerated when every database it came from is present. The result is
   cached (see above).
2. **Candidate.** The candidate compiles a fresh copy of the tree once,
   with `--compat=lualatex` so that its log is LuaTeX's (`--no-compat`
   leaves it out, for a command that does not accept it). A candidate whose
   program name starts with `lua` is driven like the reference.
3. **Comparison.** Exit status, normalized log (as the oracle normalizes
   it), page count and rasters (`pdftoppm`, `--dpi`, default 150; the
   oracle's 300 dpi makes large documents slow).

Each entry gets a status: `identical` (same exit status and rasters),
`exit` (same rasters, other exit status), `differs` (some pages differ),
`pages` (another page count), `no-pdf`, `crash` (killed by a signal, or
exit code 100 or more, such as a panic's 101) or `timeout`; `ref-fail` if
lualatex wrote no PDF. The table shows both engines' exit status and time,
the page count, the speedup (lualatex's time, all runs and tools included,
over the candidate's) and whether the logs match; the summary counts the
statuses, gives the median and total speedups, and lists the first error
of each candidate failure.

* `target/corpus/results.json` (or `--results FILE`) holds every entry's
  status, times, pages, differing pages and first errors. A run with a
  selection only updates its entries.
* `target/corpus/out/<entry>/` keeps, for entries that are not identical,
  the candidate's log and terminal output, the log difference and up to
  three raster difference images (red: ink only in lualatex's output,
  blue: only in the candidate's).
* `bench/corpus-baseline.json` (written by `--save-baseline`) records each
  entry's status and number of differing pages. Every run is compared with
  it (or with `--compare FILE`, any results file): an entry whose status
  gets worse, or which has more differing pages, is a regression, and the
  command fails.

Other options: `-j N` runs N entries at a time (times are noisier: use
`-j 1` for speedups), `--timeout SECS` (default 600, or the entry's own),
`--keep` keeps the candidate's directories. Times of a cached reference
come from the run that made it.

Both engines compile in a copy of the tree under the temporary directory
(`TMPDIR`). epstopdf converts EPS figures with `repstopdf`, that is
Ghostscript, and Ubuntu's AppArmor profile for `gs` only lets it write in
the home directory, `/tmp`, `/mnt` and `/media`: with `TMPDIR` elsewhere
(under `/run/media`, say) the figures are left out, pages get shorter and
the page counts differ. `run` warns when `gs` cannot write there.

## Adding entries

```sh
cargo xtask corpus search 'cat:math.AG AND submittedDate:[201801010000 TO 201812312359]'
cargo xtask corpus add 1706.03762 2104.01234v2 -j 4
cargo xtask corpus add texlive:siunitx.doc --main doc/latex/siunitx/siunitx.tex
cargo xtask corpus add texlive:biblatex.doc --name biblatex-ex-01 \
    --main doc/latex/biblatex/examples/01-introduction.tex
```

`search` queries the arXiv API (its query syntax: `cat:`, `ti:`, `co:`
for comments, `submittedDate:[... TO ...]`). `add` takes arXiv ids (the
latest version when none is given), `texlive:` or `url:` sources. For each
it downloads the archive, computes its hash, finds the main file (arXiv's
`00README.json` or `00README.XXX` when present, otherwise a `.tex` or
`.dtx` file with `\documentclass` and `\begin{document}`: the shallowest,
then the usual names `main`, `ms`, `paper`, ..., then the largest), derives
the tags, takes the title and category from the arXiv API, and compiles it
with lualatex (the cached reference run; `--no-check` skips it). Entries
that lualatex compiles with exit status 0 are appended to the manifest, and
so are those whose first error is an undefined pdfTeX primitive
(`\pdfoutput=1` heads many arXiv papers; LuaTeX reports it, goes on and
writes the PDF), tagged `pdftex-primitives`. The others are appended with
`exclude` set to the reason, and their trees are deleted. When the arXiv
API refuses to answer (it rate-limits bursts), entries given with a
version are added without title and field.

`cargo xtask corpus recheck [NAME...]` compiles the excluded entries again
(after installing missing TeX Live packages, for example) and removes
`exclude` from those that now pass. `--tags A,B` adds tags, `--main`, `--name` and `--title`
apply to a single source. Commit the manifest (and, after a run, the
baseline).

The excluded entries record the machine they were tried on: with the
Debian TeX Live 2025 of the reference machine, which lacks
`texlive-publishers` (revtex, IEEEtran, llncs, elsarticle, acmart are
only available when a paper ships them), `texlive-pstricks`,
`texlive-lang-cyrillic` and `epstopdf`, most exclusions are missing
files. After installing more of TeX Live, `recheck` brings them in.

Most arXiv papers are written for pdflatex; those that lualatex cannot
compile (`\pdfoutput`-only code, `inputenc` encodings, fonts without
OpenType or Type 1 versions) are excluded rather than patched, since a
patched source would no longer be a real-world document.
