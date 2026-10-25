# Indexes: makeindex

retex runs makeindex between its passes when a document has an index
(see the automatic multi-pass compilation). `crates/retex-index` is
makeindex in process: no external program, the same `.ind` files byte for
byte, and indexes in the browser, where no program can be started.

This page is the design, the clean-room rules of the area, the
differential test harness (`cargo xtask index`), its test corpus and the
results.

## Design

The API (`crates/retex-index/src/lib.rs`) has the shape of retex-bib's:

```rust
pub trait FileAccess {
    fn read(&self, name: &str, kind: FileKind) -> Option<(String, Vec<u8>)>;
}
pub fn run(files: &dyn FileAccess, options: &Options) -> Result<Output, Error>;
pub struct Options { inputs, style, output, transcript, start_page,
                     compress_blanks, german, letter_ordering, no_ranges, quiet }
pub struct Output { ind: Option<(String, Vec<u8>)>, ilg: (String, Vec<u8>),
                    terminal: Vec<u8>, diagnostics: Vec<Diagnostic>, status: Status }
pub struct Invocation { options: Options, stdin: bool }  // a makeindex command line
```

`MemFiles` (files in memory) and `DirFiles` (directories searched in
order) implement `FileAccess`; retex passes one over its kpathsea search
(styles in the `ist` format, `INDEXSTYLE`). The processor does no I/O of
its own. `Invocation::parse` reads a makeindex command line (`-c`, `-g`,
`-i`, `-l`, `-q`, `-r`, `-s`, `-o`, `-t`, `-p`; `-L` and `-T` are
accepted and do nothing). The `makeindex` example runs it as a program,
which is what the harness runs.

The target is makeindex 2.17 as TeX Live 2025 ships it: the `.ind` file
byte for byte, the transcript (`.ilg`) line for line but for its banner,
the terminal output and the exit status. The modules follow makeindex's
phases:

* `style`: the style file. Its parameters, defaults and errors, with
  makeindex's line numbers (some messages report the line before, the
  `line_max` message has no line end).
* `scan`: the entries. The keyword, the arguments (braces balanced unless
  quoted or escaped; the page number at most 98 characters, blanks only
  at its ends), the levels, actual keys, encapsulators and ranges, the
  quote and escape characters, `-c` (blanks compressed as the argument is
  read: positions in messages count what is left) and `-g` (`"a` sorts as
  `ae`, the key keeps its form as its actual text).
* `page`: page numbers: up to ten fields, arabic, roman or alphabetic by
  the first character, laid out on one scale for the comparison
  (`Style::page_offset`).
* `sort`: makeindex's order of keys and its sort algorithm, a quicksort
  with a median of three and a final insertion sort, identified from the
  number of comparisons makeindex reports: the transcript's comparison
  count and progress dots are reproduced, and so is the order of entries
  that compare equal or inconsistently.
* `write`: items, groups and headings, the merging of page numbers into
  lists and ranges (implicit and explicit, their warnings), the line
  wrapping, the transcript's warnings with makeindex's output line
  numbers.

Much of this is not in makeindex's documentation and was found by running
it (each such rule is marked "Observed" in the code). Some of it:

* Without a style file, the page types sort as lowercase roman, uppercase
  roman, arabic, lowercase alphabetic, uppercase alphabetic, but with the
  sizes of the documented order `rnaRA` position by position: an arabic
  page number of 26 or more sorts with (or as) the letters. With a style
  file the documented order holds.
* A single `c`, `d`, `l` or `m` is an alphabetic page number, a single
  `i`, `v` or `x` a roman one, unless the previous page number was
  alphabetic or roman of the same case, whose type it takes.
* `item_01` (and `item_12`) follows an item of a single entry only; after
  an item of several entries, `item_1`.
* An explicit range (`|(`, `|)`) is broken by a page of another type or
  chapter (`Illegal range formation`), goes on from there, and swallows
  the pages of other encapsulators while it is open (`Inconsistent page
  encapsulator`); entries of the same page keep their input order when
  one opens or closes a range.
* The lines makeindex counts (in "N lines written" and in its warnings)
  are not all the line ends: those of the delimiters, the encapsulators,
  the page suffixes and the group headings are not counted, nor do they
  end a line for the wrapping.

### How retex runs it

After a pass that wrote index entries, the pass driver runs makeindex in
process on `<job>.idx` when the entries changed (`crates/retex-cli/src/index.rs`):
with doc's style (`gind.ist`) for documentation made with the doc
package, whose change history (`<job>.glo`) it also makes into
`<job>.gls` with `gglo.ist` (transcript `<job>.glg`). `RETEX_MAKEINDEX=external`
runs the installed `makeindex` instead.

Documents that run makeindex themselves through the shell escape
(imakeidx, for its several indexes, runs `makeindex -s style name.idx`
with `\ShellEscape`, which is `os.execute` under LuaTeX) get it in
process too: in the default output mode, `os.execute` and `io.popen` of
a `makeindex` command line run retex-index, as the shell escape mode
allows (in the default restricted mode, makeindex is one of the allowed
commands), and its terminal output goes to the log. In the compatibility
mode the installed program runs, as with lualatex, but where no program
can be started (the WebAssembly build). `RETEX_MAKEINDEX=external`
leaves every command to the installed program.

Not done: `-L` (sorting by the locale) and `-T` (Thai), which TeX Live's
makeindex has as build options; mendex, upmendex and xindy (documents
asking for them get the installed programs).

## Clean-room rules for this area

The general rule is in [CONTRIBUTING.md](../CONTRIBUTING.md#provenance-and-licensing-clean-room-rule).
For indexes in particular:

* **Not read:** the source code of makeindex (any copy), xindy, texindy,
  mendex, upmendex, and of any other index processor.
* **Allowed:** the makeindex manual page, the papers that document it
  (*MakeIndex: An Index Processor for LaTeX*, Lamport, `makeindex.pdf`;
  *Index Preparation and Processing*, Chen and Harrison, `ind.pdf`),
  `.ist` style files and `.sty`/`.dtx` files as inputs (and reading them
  to see what they ask of the processor), and running the installed
  makeindex on test inputs, as often as needed.

The sort algorithm was identified by matching the comparison counts
makeindex reports against candidate quicksorts (a median of three from six
entries, partitions under four left to an insertion sort with the
smallest of the first partition as sentinel): a textbook design, written
here from that description.

## The harness

```sh
cargo xtask index sets                       # the sets of cases
cargo xtask index list --set index-unit      # the cases of a set
cargo xtask index prepare --set index-corpus # compile the corpus documents
cargo xtask index ref -j 3                   # reference outputs of makeindex
cargo xtask index run -j 3                   # the candidate, compared
cargo xtask index run --self                 # self-test: makeindex against itself
cargo xtask index run 'index-unit/order*'    # cases by id (wildcards)
cargo xtask index run --candidate "path/to/prog --opt"
```

Each case is a makeindex command line and its input files. A run happens
in a fresh directory with the inputs, `LC_ALL=C.UTF-8` and no
`INDEXSTYLE`. `ref` runs the installed `makeindex`; its outputs are cached
in the cache's `ref/` directory, keyed by its banner and a hash of the
inputs and arguments, and run again only when one changes or with
`--fresh`. `run` also runs the candidate: by default the `makeindex`
example of retex-index, built in release mode; `--candidate CMD` runs
another program as `CMD ARGS`; `--self` runs makeindex as the candidate.

A case **passes** when the files written are the same byte for byte (the
transcript without its banner line), and so are the terminal outputs
(without the banner) and the exit statuses.

The table gives, per set, the cases, those where makeindex stops with an
error (`fatal`, many on purpose), and for `run` the passes and the
failures by kind. Results go to `target/index/results.json` (`--results
FILE`). The gate: no case passing in the baseline
(`bench/index-baseline.json`, or `--compare FILE`) fails;
`--save-baseline` writes the results as the baseline. `--keep` keeps the
run directories of failing cases (`work/run/ID` in the cache).

The cache is `$RETEX_INDEX_DIR`, else `index/` in the corpus cache
(`$RETEX_CORPUS_DIR`, see [corpus.md](corpus.md)): `build/` (the files of
the corpus documents), `ref/` and `work/`.

Required tools: `kpsewhich`, `makeindex`, `lualatex` (corpus cases).

## The test corpus

| set | cases | inputs | covers |
|---|---|---|---|
| `index-unit` | 68 | `crates/retex-index/tests/data` | targeted cases, below |
| `index-fuzz` | 400 | generated | random entries, below |
| `index-styles` | 46 | TeX Live | every installed `.ist` file (44) on `rich.idx`; `gind.ist` and `gglo.ist` on doc's entries |
| `index-corpus` | 35 | the corpus | the `.idx` and `.glo` files of 29 corpus documents |

### Unit cases

`cases.txt` lists the cases, one per line: a name and the makeindex
command line, whose files are taken from the directory (else from the
installation). The areas:

* **Reading entries** (`input.idx`, `quote.idx`, `levels.idx`): the
  keyword and its arguments, blanks, nested and unbalanced braces, every
  error message of the reading phase, the quote and escape characters,
  levels and actual keys, empty fields, the progress dots and the blank
  lines between messages (`dots.idx`, 2300 entries).
* **Order of keys** (`order.idx`, `order8.idx`, `numbers.idx`, `german.idx`):
  symbols, numbers, strings, case, spaces, control characters and bytes
  above 127; `-l`, `-c`, `-g`.
* **Page numbers** (`pages.idx`, `pageerr.idx`, `context.idx`): types,
  composite page numbers, `page_precedence` (five orders), the page
  number errors, the context rule of single letters.
* **Ranges and encapsulators** (`ranges.idx`, `encap.idx`, `suffix.idx`):
  implicit and explicit ranges, `-r`, every warning of the output phase,
  `suffix_2p`, `suffix_3p`, `suffix_mp`.
* **Output styles** (`out-*.ist`, `in-chars.ist`, `troff.ist`): every
  output parameter, headings, wrapping (`wrap.idx`), a style that changes
  the input characters and the keyword, the troff example of the manual
  page, style errors (`style-errors.ist`), doc's styles on doc's entries.
* **Command line**: `-p` (a number, `any`, `odd`, `even` from the log),
  `-o`, `-t`, several inputs, the default `.mst` style, a missing input
  or style, grouped and unknown options.

### Generated cases

`index-fuzz` makes 400 inputs from a vocabulary of keys (letters, case,
symbols, numbers, spaces, TeX commands, UTF-8), levels, actual keys,
encapsulators, range openings and closings and page numbers of every
type, half of them with malformed entries, quotes and odd page numbers,
some with `-r` or `-c`, a third with a style that sets every output
string apart. The generator is deterministic.

### Corpus cases

For each corpus entry tagged `makeidx`, `imakeidx`, `dtx`, `ltxdoc` or
`l3doc` (and not excluded), the document is compiled once with
`lualatex -draftmode -recorder` and its `.idx` and `.glo` files become
cases: with `gind.ist` and `gglo.ist` for documentation made with the doc
package (`doc.sty` in the recorder's file list), with the style the
glossaries package writes for its `.glo` files, with the `-s` of
imakeidx's `options` for its indexes.

### Provenance and licenses

The committed inputs, `crates/retex-index/tests/data/`, were written for
retex's test suite and are CC0 like the rest of the repository. The
troff case follows the example of makeindex's manual page. Third-party
inputs are read where they are installed or fetched, never committed: the
`.ist` files of TeX Live (various licenses, mostly LPPL) and the corpus
documents (their licenses vary, see [corpus.md](corpus.md)).

## Results

`makeindex` (retex-index) against makeindex 2.17, TeX Live 2025:

| set | cases | makeindex fails | pass |
|---|---|---|---|
| `index-unit` | 68 | 6 | 66 |
| `index-fuzz` | 400 | 0 | 400 |
| `index-styles` | 46 | 0 | 45 |
| `index-corpus` | 35 | 0 | 35 |
| total | 549 | 6 | 546 |

The self-test (`--self`) passes every case. The cases that fail are the
known differences below (`forest-doc.ist` on `rich.idx` has the keys `10`
and `010`).

The baseline, `bench/index-baseline.json`, holds these results: a change
that makes a passing case fail fails the gate.

### Known differences

* Keys whose numbers are equal but are written differently (`1`, `01`,
  `4294967297`), and numbers of 2^31 or more: makeindex compares numbers
  as differences of 32-bit integers, which overflow, and decides which of
  equal entries is kept in a way not reproduced (`index-unit/numbers-collide`).
* Page numbers that collide on makeindex's scale (an arabic 26 and a
  letter `a` without a style file, `index-unit/pages-collide`), likewise.
* `-l` with keys that end in a space: makeindex's comparison then reads
  past the key.
