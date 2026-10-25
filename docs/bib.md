# Bibliographies: BibTeX and biber

retex runs BibTeX or biber between its passes when a document needs them
(see the automatic multi-pass compilation). Today it starts the installed
programs. `crates/retex-bib` is to replace both with an implementation in
process: no external program, the same `.bbl` files byte for byte, and
bibliographies in the browser, where no program can be started.

This page is the plan, the clean-room rules of the area, the differential
test harness (`cargo xtask bib`) and its test corpus.

## Plan

One crate for the two programs, which share much: the `.bib` parser and
its macros, name parsing, case changes and purification of strings, the
`.bbl` writer, the file access. The API (`crates/retex-bib/src/lib.rs`):

```rust
pub trait FileAccess {
    fn read(&self, name: &str, kind: FileKind) -> Option<(String, Vec<u8>)>;
}
pub fn bibtex::run(job: &str, files: &dyn FileAccess, options: &bibtex::Options)
    -> Result<Output, Error>;
pub fn biber::run(job: &str, files: &dyn FileAccess, options: &biber::Options)
    -> Result<Output, Error>;
pub struct Output { bbl: Option<Vec<u8>>, blg: String, diagnostics: Vec<Diagnostic>, status: Status }
```

`MemFiles` (files in memory) and `DirFiles` (directories searched in order)
implement `FileAccess`; retex passes one over its kpathsea search. The
processors do no I/O of their own. Both are done (phases 1 and 2); biber
returns `Error::Unsupported` for data sources it does not read (retex
then runs the installed program). The `bibtool` example runs them as programs
(`bibtool bibtex [-min-crossrefs=N] JOB`, `bibtool biber [--sortlocale=L]
JOB`), which is what the harness runs.

Phases:

1. **BibTeX**, complete: the `.aux` reader, the `.bib` parser (macros,
   concatenation, `@preamble`, `@comment`, error recovery), the `.bst`
   interpreter with its 37 built-in functions, cross-references and
   `-min-crossrefs`, sorting, the `.bbl` writer with BibTeX's line
   breaking, and the warning and error messages. The target is BibTeX 0.99d
   as TeX Live ships it. It works on bytes: UTF-8 is passed through but
   measured, cut (`text.prefix$`, `substring$`) and purified as bytes, so a
   label can end in half a character; it sorts on the bytes of `sort.key$`,
   equal keys in citation order (not in the order before the sort, which
   matters for a style that sorts twice); it breaks `.bbl` lines longer
   than 79 characters.
   The capacities of TeX Live's BibTeX (`max_strings` and so on) are not
   reproduced as limits. bibtex8 and bibtexu are not targets.
2. **biber**, the subset that documents use: the `.bcf` control file
   (XML, described by biber's `bcf.rng` schema), BibTeX-format data sources
   in UTF-8 (then other encodings), LaTeX-to-Unicode decoding, names (the
   BibTeX format and the extended `family=...` format) and their hashes
   (MD5), dates (ISO 8601 and the EDTF extensions biblatex supports),
   sorting templates, labels (`labelalpha`, `extradate`, `extraalpha`),
   uniqueness (`uniquename`, `uniquelist`, `singletitle`...), inheritance
   (`crossref`, `xref`, `xdata`, sets), source maps, and the `.bbl` writer
   (format 3.3 of biblatex 3.21, as biber 2.21 writes it). Not planned:
   the tool mode, other data source formats (biblatexml, RIS, Zotero RDF,
   EndNote XML), remote data sources, validation of the data model
   (`--validate-datamodel`).

The exit statuses are BibTeX's: 0 (spotless), 1 (warnings), 2 (errors),
3 (fatal); biber's are what biber returns.

### Collation

biber sorts with Perl's `Unicode::Collate` (the Unicode Collation
Algorithm with the DUCET of Unicode 13.0 in biber 2.21, and CLDR
tailorings per locale, `sortlocale`). Decided: our own implementation of
the UCA, with the DUCET of Unicode 13.0 and the CLDR tailorings of the
locales the corpus uses, as compact data files generated from the Unicode
and CLDR data (`cargo xtask bib collation-data`, provenance in
`crates/retex-bib/data/README.md`). A byte-identical `.bbl` file needs
biber's exact order, which a newer collation table (ICU4X's
`icu_collator`) does not give, and our tables keep the WebAssembly module
small (about 80 KB).

## Clean-room rules for this area

The general rule is in [CONTRIBUTING.md](../CONTRIBUTING.md#provenance-and-licensing-clean-room-rule).
For bibliographies in particular:

* **Not read:** the source code of BibTeX (`bibtex.web` and its change
  files), bibtex8 and bibtexu (`bibtex-x`), biber (its Perl modules,
  including `Biber/LaTeX/recode_data.xml`, the LaTeX-to-Unicode table:
  ours is built from the Unicode data and the LaTeX documentation), and of
  any other implementation (citeproc, hayagriva, the `biblatex` crate,
  tectonic's port of BibTeX, pybtex, ...).
* **Allowed:** the documentation (*BibTeXing* `btxdoc`, *Designing BibTeX
  Styles* `btxhak`, the biblatex manual, the biber manual), biber's
  `bcf.rng` schema of the control file (part of its specification),
  `.bst` files, biblatex's `.sty`, `.def`, `.bbx`, `.cbx` and `.lbx` files
  (inputs, as macro packages are for the engine), the Unicode
  specifications and data (UCA, DUCET, CLDR), and running the installed
  programs on test inputs and comparing their outputs.

## The harness

```sh
cargo xtask bib sets                         # the sets of cases
cargo xtask bib list --set bibtex-unit       # the cases of a set
cargo xtask bib prepare -j 3                 # materialize the cases (lualatex for biber)
cargo xtask bib ref -j 3                     # reference outputs of bibtex and biber
cargo xtask bib run -j 3                     # the candidate (bibtool), compared
cargo xtask bib run --self -j 3              # self-test: the programs against themselves
cargo xtask bib run 'bibtex-unit/names-*'    # cases by id (wildcards)
cargo xtask bib run --tool biber --biber "path/to/biber --some-option"
```

Each case is a run of one program on one job. `prepare` writes it into a
directory of the cache with every input the run reads: the `.aux` file,
the style and the databases for BibTeX; for biber, the document is first
compiled with `lualatex -draftmode`, and the case keeps the `.bcf` file
and the data sources it names. Styles and databases taken from the TeX
installation are copied too, so the reference program and the candidate
read the same files. Every run happens in a hard-linked copy of the case's
directory, with a fixed environment: `SOURCE_DATE_EPOCH` and
`FORCE_SOURCE_DATE=1`, the `C.UTF-8` locale, `TZ=UTC`, and for biber an
empty home directory (no user `biber.conf`). A run is killed after the
time limit or when it writes more than 64 MB (a style that loops writes
until the disk is full).

`ref` runs the installed `bibtex` and `biber`; their outputs are cached
in the cache's `ref/` directory, keyed by the program's version and a
hash of the case's inputs (which include lualatex's version and
`biblatex.sty` for biber cases), and run again only when one changes or
with `--fresh`. `run` also runs the candidate: by default the `bibtool`
example of retex-bib, built in release mode; `--bibtex CMD` and `--biber
CMD` choose another program, run as `CMD [OPTIONS] JOB` in the run
directory, which must write `JOB.bbl` and `JOB.blg` there; `--self` runs
the reference programs as the candidate.

A case **passes** when:

* the `.bbl` files are identical byte for byte (or neither program wrote
  one),
* the exit statuses are equal,
* the logs are equal once normalized. For BibTeX: the whole `.blg` file
  but its banner, the capacity line, the "Reallocated" notes of TeX
  Live's dynamic arrays, and the statistics at the end ("You've used N
  entries" and the counts of function calls). For biber: the `WARN` and
  `ERROR` messages, without their time stamps and source locations, with
  file paths reduced to their base names (biber names its temporary
  copies of the databases in parse errors), and sorted: biber writes its
  warnings in an order that varies from run to run (Perl's hash order),
  while its `.bbl` file is stable. Exact log statistics and biber's
  informational messages are a non-goal.

The table gives, per set, the cases, those that could not be prepared,
the reference runs that are **tool errors** (BibTeX's exit status 2 or 3,
biber's non-zero status, time-outs: many are intended, in the error
cases), those without a `.bbl` file, and for `run` the passes and the
failures by kind (`.bbl` differs, only the log differs, only the exit
status differs, the candidate did not run to its end). Results go to
`target/bib/results.json` (`--results FILE`). The gate: no case passing
in the baseline (`bench/bib-baseline.json`, or `--compare FILE`) fails;
`--save-baseline` writes the results as the baseline. `--keep` keeps the
run directories of failing cases (`work/run/ID` in the cache).

The cache is `$RETEX_BIB_DIR`, else `bib/` in the corpus cache
(`$RETEX_CORPUS_DIR`, see [corpus.md](corpus.md)): `cases/`, `ref/`,
`work/`, `build/` (lualatex runs) and `home/`.

Required tools: `kpsewhich`, `bibtex`, `biber`, `lualatex` (biber cases),
`gzip` (some biblatex examples are compressed).

## The test corpus

| set | cases | inputs | covers |
|---|---|---|---|
| `bibtex-unit` | 101 | `crates/retex-bib/tests/data/bibtex` | targeted cases, below |
| `bibtex-styles` | 1083 | TeX Live | every installed `.bst` file (361) on `xampl.bib`, `rich.bib` and `biblatex-examples.bib`, citing everything |
| `bibtex-corpus` | 65 | the corpus | the databases and styles of 33 corpus documents |
| `biber-unit` | 33 | `crates/retex-bib/tests/data/biber` | targeted cases, below |
| `biber-examples` | 52 | TeX Live | the example documents of biblatex, on `biblatex-examples.bib` |
| `biber-sweep` | 66 | generated | biblatex's options on `biblatex-examples.bib` |

The case lists of `bibtex-styles` and `biber-examples` depend on the TeX
installation (TeX Live 2025 here), those of `bibtex-corpus` on the fetched
corpus entries.

### BibTeX unit cases

`cases.txt` lists runs of a style on databases: one line `NAME STYLE BIBS
CITATIONS [OPTIONS]`, from which the harness writes the `.aux` file;
styles and databases are taken from `bst/` and `bib/`, else from the
installation. The `.aux` files of `aux/` are run as they are (with the
files of `aux/include/` they read). The areas:

* **Names** (`names.bib`, `names-errors.bib`): First von Last, von Last,
  First, von Last, Jr, First; braces, accents (`{\"o}`, `{\relax Ch}`),
  hyphens, ties, "and" in any case and inside words, "and others",
  corporate names, UTF-8 and Latin-1 names; with `probe-names.bst`, which
  prints `num.names$` and `format.name$` with 28 patterns for every name,
  and with the standard styles.
* **String functions** (`strings.bib`, `probe-strings.bst`): `purify$`,
  `change.case$` (t, l, u), `text.length$`, `width$`, `text.prefix$`,
  `substring$` (negative and out-of-range arguments), `add.period$`,
  `chr.to.int$` on special characters, braces, math, control sequences,
  UTF-8 and Latin-1.
* **The database parser** (`macros.bib`, `probe-fields.bst`): `@string`
  (redefinition, nesting), concatenation, `@preamble`, `@comment`, text
  outside entries, parentheses as delimiters, quotes, numbers, white space
  collapsing, upper-case types and fields, month macros.
* **The stack machine** (`probe-builtins.bst`): arithmetic, comparisons,
  `int.to.chr$`, `swap$`, `duplicate$`, `quote$`, `while$`, `call.type$`,
  `warning$`, `top$`, `stack$`, `global.max$`, `entry.max$`, `SORT`,
  `REVERSE`, `MACRO`.
* **Cross-references** (`crossref.bib`, `crossref-errors.bib`):
  inheritance, `-min-crossrefs` (1, 2, 3), targets cited or not, before or
  after their referrers, chains, a missing target, a case mismatch, an
  entry referring to itself.
* **Sorting** (`sorting.bib`): equal keys (the sort is stable), case,
  accents, `\noopsort`, von parts, labels with suffixes (alpha), citation
  order (`unsrt`), `\citation{*}` after keys.
* **8-bit input** (`utf8.bib`, `latin1.bib`): UTF-8 (2-, 3- and 4-byte
  sequences, CJK, combining characters) and Latin-1 through the standard
  styles.
* **Line wrapping** (`wrap.bib`): long words, ties, tabs and newlines in
  fields, UTF-8 near the break, braces.
* **Errors and warnings**: `errors-*.bib` (a missing comma, equals sign
  or value, an undefined macro, duplicate keys, repeated fields, an empty
  key, an unknown entry type, unbalanced braces and quotes, an entry left
  open at the end of the file), `fields-missing.bib` (the "empty field"
  warnings of the standard styles), `error-stack.bst` and
  `error-parse.bst` (errors at run time and in the style), and `.aux`
  files (nested `\@input`, two `\bibdata` or `\bibstyle`, none, no
  citation, a missing database or style, several databases with a
  repeated entry, citation lists with empty items and spaces, file names
  with extensions, commands on one line, undefined citations and case
  mismatches).
* **`rich.bib`** with the standard styles: every entry type with the
  fields modern styles read (`url`, `doi`, `isbn`, `eprint`).

### biber unit cases

Each `.tex` file of `tex/` is a document on databases of `bib/`; a line
`% biber-options: ...` gives biber command-line options. They cover dates
(ranges, open ranges, uncertain and approximate dates, unspecified digits,
eras, seasons, times and zones, legacy `year` and `month`, invalid dates;
with the ISO formats and EDTF options of biblatex, and a custom label
date), names (parsing, the extended format, `useprefix`, `giveninits`,
`maxnames`), uniqueness (`uniquename` init, full, allfull, mininit,
minfull; `uniquelist` true and minyear; single and unique titles;
alphabetic labels and `extraalpha`), relations (crossref, xref, xdata
whole and granular, `@set`, `related`, `mincrossrefs`), LaTeX decoding
(and `--output-safechars`, `texencoding=ascii`), a Latin-1 database,
sorting (nty, ydnt, anyvt, none, case-insensitive; German, Swedish and
Danish locales; a custom sorting template with `\DeclareNosort` and
`\DeclareNoinit`), a custom label template, source maps, refsections and
reference contexts, and database errors.

### Provenance and licenses

The committed inputs, `crates/retex-bib/tests/data/`, were written for
retex's test suite and are CC0 like the rest of the repository; the
entries are invented or are common bibliographic facts. Third-party
inputs are read where they are installed or fetched, never committed:
the `.bst` files and `xampl.bib` of TeX Live (various licenses, mostly
LPPL and permissive notices), biblatex's examples and
`biblatex-examples.bib` (LPPL), and the corpus documents (their licenses
vary, see [corpus.md](corpus.md)).

### Corpus cases

For each corpus entry whose main document (with the files it `\input`s)
calls `\bibliographystyle` and `\bibliography`, and whose databases and
style are found (beside the document, else installed; kpathsea's
case-insensitive fallback is followed), two cases: `cited`, the citations
of the document's `\cite` commands (all variants, `\nocite`) in order of
first appearance, which approximates the `.aux` file of a LaTeX run; and
`all`, `\citation{*}`. Documents using biblatex are left out.

## Self-test

`cargo xtask bib run --self` must pass every case: given the fixed
environment, the programs are deterministic, but for the order of
biber's warnings (sorted, see above) and for the keys biber makes up for
the entries a source map creates, which are random: the biblatex example
that does that (`95-customlists`) is skipped. Result with TeX Live 2025
(BibTeX 0.99d, biber 2.21, biblatex 3.21):

| set | cases | skipped | tool errors | pass |
|---|---|---|---|---|
| `bibtex-unit` | 101 | 0 | 25 | 101 |
| `bibtex-styles` | 1083 | 0 | 261 | 1083 |
| `bibtex-corpus` | 65 | 0 | 7 | 65 |
| `biber-unit` | 33 | 0 | 1 | 33 |
| `biber-examples` | 52 | 2 | 0 | 50 |
| `biber-sweep` | 66 | 0 | 0 | 66 |
| total | 1400 | 2 | 294 | 1398 |

`biber-examples/93-nameparts` cannot be prepared without `xeCJK.sty`.
The tool errors of `bibtex-styles` are styles that fail on some entries
of the three databases (fields they expect, unusual entry types), kept
as cases of error recovery; those of `bibtex-unit` are its error cases.

## Results

`bibtool` (retex-bib) against the reference programs, TeX Live 2025:

| set | cases | pass |
|---|---|---|
| `bibtex-unit` | 101 | 101 |
| `bibtex-styles` | 1083 | 1083 |
| `bibtex-corpus` | 65 | 65 |
| `biber-unit` | 33 | 32 |
| `biber-examples` | 50 | 50 |
| `biber-sweep` | 66 | 66 |

(`biber-examples` without its two skipped cases.) The one failure,
`biber-unit/sorting-template`, is a `uniquename` value biber gives the
name `smith, adam` (written in lower case) that retex-bib does not
reproduce.

Beyond the corpus, biber and retex-bib were run on the `.bib` files of
`bibtex-corpus` with every entry cited (the `authoryear` control file of
`biber-sweep`): on 55 of 71 runs the `.bbl` files are identical. The
differences left are uniqueness values in rarer configurations
(`uniquename` levels where given names differ only in initials or
punctuation, `uniquelist` against lists of other lengths), and a few
name hashes of names with unusual LaTeX.

The baseline, `bench/bib-baseline.json`, holds these results: a change
that makes a passing case fail fails the gate.
