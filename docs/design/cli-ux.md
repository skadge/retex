# Design: the command line experience

How `retex paper.tex` and `retex --watch paper.tex` should look and behave
in the default output mode. `--compat=lualatex` and the `lua*` program
names are out of scope: they keep LuaTeX's exact output.

The note starts from what retex does today (1.2.0, measured on the samples
and on small documents with typical mistakes, on a pseudo-terminal and
through pipes), lists the problems found, then proposes changes, ranked,
each small enough to land on its own.

## Principles

1. **The product is the PDF.** Messages about building it go to stderr;
   stdout carries only what was asked for as output: `--help`,
   `--version`, the report of `retex profile`, the answer of
   `retex explain`, and machine-readable messages when requested. So
   `retex profile doc.tex > report.txt` and `retex explain '\foo' | less`
   work, and `retex doc.tex >/dev/null` loses nothing.
2. **Never wait for the user.** A build runs to its end and reports
   everything it found. TeX's `?` prompt is opt-in (`--interactive`,
   `-interaction=errorstopmode`).
3. **One screen, most important first.** Errors before warnings before
   hints; the first error in full; noise (box warnings, repeated
   warnings, unchanged state in `--watch`) compact or counted, with the
   way to see it all.
4. **A terminal gets more, a pipe gets plain text.** Colours, the progress
   line, hyperlinks and Unicode only when stderr is a terminal that can
   take them; never escape sequences in a pipe or a file unless forced.
   The same facts in both: nothing important exists only as a colour or a
   spinner.
5. **Stable, parseable locations.** Every diagnostic has one
   `file:line:col` that editors and terminals recognize; a one-line
   format and a JSON format for tools.
6. **Quiet success.** A clean build prints one line.

## What retex does today

Measured with `target/release/retex` 1.2.0 (TeX Live 2025), on a
pseudo-terminal (stdin, stdout and stderr on a pty, `COLUMNS=100`) and
with `</dev/null 2>&1 | cat`.

**A clean build, piped** (`tests/gate/m0.tex`, and 30 of the 31 samples
the same way):

```text
retex 1.2.0 · m0.tex
retex: rerunning (pass 2) because m0.aux changed
retex: wrote m0.pdf (1 page, 4 KB) in 0.09 s, 2 passes; 0 errors, 0 warnings (details in .retex/m0-71a7bc5d/m0.log)
```

Three lines where one would do: the banner, a rerun line that every
LaTeX document prints on its first build, and zero counts with a log
path nobody needs after a clean build.

**Errors on a terminal** (stops at each error; Enter answered each time):

```text
retex 1.2.0 · errs.tex
error: undefined command \textbff
  --> ./errs.tex:5:6
  |
5 | Some \textbff{bold} text and $x^2$.
  |      ^^^^^^^^
  │ help: did you mean \textbf or \textbar or \textsf?

  = press Enter to continue, X to stop, H for TeX's own help, I<text> to insert <text>

warning: undefined reference `sec:result`
  ...
error: `_` outside a formula
  ...
  = press Enter to continue, X to stop, H for TeX's own help, I<text> to insert <text>
  ... (two more errors, two more prompts)
warning: undefined reference `sec:result`        <- the same warnings again
  ...
retex: wrote errs.pdf (1 page, 25 KB) in 0.17 s, 1 pass; 3 errors, 4 warnings (details in .retex/errs-47c8fd65/errs.log)
retex: not rerunning after an interactive error; run again once it is fixed
```

Problems seen in this and the other runs:

- **`--watch` hangs on the first error.** On a terminal the rebuild stops
  at TeX's `?` prompt; the edit that fixes the error, and every edit after
  it, is ignored until someone presses Enter in the terminal (observed:
  three further edits, no rebuild). The editor and the PDF viewer are in
  front, so nobody sees the prompt.
- **The prompt cannot do what it promises.** `\read` from the terminal
  is not implemented (`files.rs`, "Interactive terminal reading is not
  supported"), so LaTeX's "enter new name" for a missing package or file
  is fatal even on a terminal, and the friendly message then says to "run
  retex in a terminal to answer it", which does not help. Real lualatex
  accepts a new name there.
- **An interactive error costs a second run.** The driver does not rerun
  after a pass that prompted, so references stay undefined and the user
  has to start again.
- **Interactive runs report twice and miscount.** Warnings shown at a
  prompt are shown again in the final report; the summary said 3 errors
  after showing 4 (the "formula not closed" follow-on, dropped by
  `explain` in the final report, was shown live).
- **The same applies wherever stdin is a terminal but nobody watches it**:
  vim's `:make`, Emacs `M-x compile` (a pty, `TERM=dumb`), VS Code tasks.
  The build silently waits.
- **Messages a document prints are invisible.** `\typeout`, `\message`
  and `\show` go to the log only; a document with `\show\section` ends
  with "0 errors, 0 warnings" and exit status 1.
- **BibTeX failures are dumped raw, once per pass, and ignored.** A `.bib`
  syntax error printed BibTeX's whole transcript three times (BibTeX is
  rerun after every pass because a failed run forgets its input hash,
  `bib.rs`), the build reported "0 errors" and exited 0.
- **The first run is silent for seconds**: with an empty cache a
  one-page document took 4.4 s (the format about 2 s of it, the rest the
  other caches), shown only as `pass 1 · 4.0 s` on the progress line.
- **Terminal width comes from `COLUMNS` only**, which shells do not
  export: help text wraps at 100 columns and the progress line is cut at
  80 whatever the window, and on a narrower window the progress line
  wraps, after which `\r` no longer erases it.
- **Colour and Unicode policy.** Colour ignores `TERM=dumb`, treats an
  empty `NO_COLOR` as set, and cannot be forced into a pipe
  (`| less -R`). The notes' `│`, the banner's `·` and the quotes `“…”`
  are written to pipes and non-UTF-8 terminals, next to an ASCII gutter
  (`|`, `-->`).
- **`--watch` lines** print the changed file's absolute path
  (`retex: /tmp/…/w/doc.tex changed; rebuilding`) and "watching 10 files",
  and repeat every warning in full on every rebuild. After a preamble
  edit the restarted program prints its banner after the old progress
  line without clearing it (`⠦ pass 1 · 0.0 sretex 1.2.0 · doc.tex`).
- **Smaller ones**: errors come after warnings that precede them in the
  source; long source lines are not cut to the window; `-h` is rejected as
  ambiguous (`--halt-on-error`, `--help`); a failed run that keeps the old
  PDF says "no output"; "file `nothere.tex' not found" quotes in TeX's
  style, other messages with backticks; a missing image is followed by a
  warning that "an image or box is 37.2pt wider than the line".

What already works well and should stay: the rewritten messages
(`explain.rs`), the source excerpt with a marker, the hints, the progress
line's content, everything on stderr, exit status 0/1/2, and the speed
that makes a rerun cheaper than a dialog.

## Prior art

- **rustc/cargo**: headline, ` --> file:line:col`, excerpt, `= help:`;
  `--message-format=human|short|json` (JSON on stdout, one object per
  line, with a final "build finished" record); `--color=auto|always|never`
  with `CARGO_TERM_COLOR`; `term.hyperlinks`, `term.unicode` and
  `term.progress.term-integration` (OSC 9;4), each auto-detected with an
  override.
- **typst**: `typst watch` clears the screen, shows the file watched and
  the output, then one status line per build with a timestamp
  ("compiled successfully in …" / "compiled with errors"), followed by the
  diagnostics; `--diagnostic-format=human|short`; `--open` starts the
  viewer.
- **tectonic**: no interactive mode at all; TeX errors are fatal unless
  `-Z continue-on-errors`; `--print` shows the engine's chatter, which is
  hidden by default; logs are kept only on request.
- **latexmk**: runs TeX as configured; with `-pvc` the usual advice, and
  LaTeX Workshop's default recipe, is `-interaction=nonstopmode
  -file-line-error`.
- **GNU coding standards**: error messages as
  `program: message` or `sourcefile:lineno:column: message`, which vim's
  default `errorformat`, Emacs's compilation mode and VS Code problem
  matchers (`$gcc`) parse. TeX's own `-file-line-error` produces that.
- **clig.dev**: stdout for output, stderr for messages; colour only on a
  terminal, honour `NO_COLOR` and `TERM=dumb`; show progress within
  100 ms; `-q`; machine-readable output on request; suggest the next
  command in errors.
- **ruff, eslint**: `--output-format` with `concise`, `full`, `json`,
  `github` (Actions annotations), `gitlab`, `sarif`.
- **ripgrep** `--hyperlink-format` (presets `default`, `vscode`,
  `kitty`, `textmate`, …) and **GNU ls** `--hyperlink=auto`: OSC 8 links
  to files, with the editor URL configurable. GCC links option names to
  their documentation the same way (`-fdiagnostics-urls`).
- **vite, deno, esbuild** watch modes: vite and deno clear the screen per
  rebuild (deno: `--no-clear-screen`), esbuild prints one line per build
  ("build finished"); vite prints timestamps.

## Proposals

Ranked by value for cost. Each has today's output, the proposed one
(mock-up), what happens in a pipe, and the cost.

### 1. Never stop at an error by default

**Proposal.** In the default mode, TeX runs in nonstopmode whether or
not stdin is a terminal. `--interactive` (an alias of
`-interaction=errorstopmode`) brings back the `?` dialog. An explicit
`-interaction=` is always honoured. Compatibility mode keeps LuaTeX's
default (errorstopmode on a terminal).

**What users lose:** answering Enter (nonstopmode does exactly that,
automatically); `X` (Ctrl-C does it); `E` to open the editor at the line
(replaced by clickable locations, §6); `H` (the diagnostics explain
more); `I<text>` and deleting tokens to patch the run in memory, which
fixes nothing in the file and is the only thing a dialog can do that a
rerun cannot; typing a new name for a missing file, which retex cannot do
today anyway. **What they gain:** every error of the run at once, in
order, without fifteen Enters; the rest of the passes, so references are
resolved in the same run; `--watch` that never hangs; editors and
`:make`/`M-x compile` that never wait on an invisible prompt.

Every modern tool chooses this: rustc, typst, tectonic (which goes
further and stops at the first error), editors' latexmk recipes, online
LaTeX editors.

**Error floods.** TeX itself stops after 100 errors in one paragraph.
Show the first 10 errors in full and count the rest (§4); do not stop
TeX early by default: the PDF of a document with errors is still useful
to look at, and with incremental rebuilds the time is not lost. Keep
`-halt-on-error` for "stop at the first one".

**Interactions.**

- *Passes*: with nonstop by default, `result.prompted` is false and the
  driver reruns as usual. With `--interactive`, keep the current refusal
  to rerun, but say why in one line ("pass 1 stopped for questions; the
  references may be undefined until the next run").
- *`--watch`*: always nonstop, even with `--interactive` (a rebuild must
  not wait); prototyped on this branch (see the end).
- *`\read` from the terminal* (`\typein`): fatal in nonstopmode, as
  today; the diagnostic should say "this document asks for input on the
  terminal (`\typein`); run it with `--interactive`" once `\read -1` is
  implemented, and until then "retex cannot answer questions a document
  asks on the terminal".
- *Ctrl-C*: without a dialog, TeX's interrupt prompt is gone too; Ctrl-C
  ends the run, clears the progress line and exits with 130.

Before (`pkg.tex`, `\usepackage{nonexistentpkg}`, on a terminal or not):

```text
error: package `nonexistentpkg` not found
  ...
retex: the run stopped after the last error, where TeX asked a question on the terminal; fix the error, or run retex in a terminal to answer it
retex: no output in 0.04 s, 1 pass; 1 error, 0 warnings (details in .retex/pkg-eb2f73ff/pkg.log)
```

After:

```text
error: package `nonexistentpkg` not found
  ...
✗ stopped: LaTeX cannot go on without nonexistentpkg.sty · no PDF written · 0.04 s
```

**Cost**: one line in `run_main` (the default), the `--interactive`
alias in `cmdline.rs`, README/man page/`--help`, a test. The prompt
plumbing (`report::before_prompt`, `live`, the shown-errors set sent
between processes) stays for `--interactive`; it can be simplified later.

### 2. Quiet, honest summaries

**Proposal.**

- No banner line. On a terminal the progress line names the document;
  in a pipe the final line does.
- Rerun lines (`rerunning (pass 2) because m0.aux changed`) only with
  `--verbose`; the summary says how many passes ran. In the progress
  line, name the reason in words: `.aux` → cross-references, `.toc` →
  table of contents, `.lof`/`.lot` → lists of figures/tables, `.bbl` →
  bibliography, `.ind` → index, `.out` → PDF bookmarks.
- The final line leaves out zero counts, and the log path when there is
  nothing in it to look at; says "not updated (the previous PDF is kept)"
  instead of "no output" when a PDF exists from an earlier build.
- One glyph of status on a UTF-8 terminal (`✓`/`✗`, green/red); in a
  pipe the `retex:` prefix of the GNU convention instead.

Before (terminal, after the spinner):

```text
retex 1.2.0 · m0.tex
retex: wrote m0.pdf (1 page, 4 KB) in 0.09 s, 2 passes; 0 errors, 0 warnings (details in .retex/m0-71a7bc5d/m0.log)
```

After (terminal):

```text
✓ m0.pdf · 1 page · 4 KB · 0.09 s (2 passes)
```

After (pipe):

```text
retex: wrote m0.pdf (1 page, 4 KB) in 0.09 s, 2 passes
```

With problems (terminal, then pipe):

```text
✗ errs.pdf · 1 page · 0.26 s (2 passes) · 3 errors, 4 warnings · log .retex/errs-47c8fd65/errs.log
retex: wrote errs.pdf with 3 errors and 4 warnings (1 page, 25 KB) in 0.26 s, 2 passes; log in .retex/errs-47c8fd65/errs.log
```

A failed run that keeps an older PDF:

```text
✗ flip.pdf not updated (the previous one is kept) · 1 error · 0.04 s · log .retex/flip-d0550666/flip.log
```

**Cost**: small, in `report::present`, `report::preamble` and
`Driver::after_pass`. The README example changes.

### 3. Terminal capabilities, detected once

A `console::Caps` computed at start, used by every writer:

| capability | on when | override |
|---|---|---|
| colour (SGR, 16 colours, bold) | stderr is a terminal, `TERM` ≠ `dumb`, `NO_COLOR` unset or empty, Windows VT enabled | `--color=always\|never`, `CLICOLOR_FORCE=1` (always), `NO_COLOR=1` |
| line rewriting (`\r`, `ESC[2K`), progress | colour's conditions without the overrides, and not `-q` | `--progress=never` (rarely needed) |
| width | `TIOCGWINSZ` on the terminal (Windows: `GetConsoleScreenBufferInfo`), re-read at each redraw, so resizes need no signal handler; else `COLUMNS`; else 80 | `COLUMNS` |
| Unicode symbols (`✓ ✗ ⚠ │ · …`) | the locale is UTF-8 (`LC_ALL`, `LC_CTYPE`, `LANG`), or Windows Terminal (`WT_SESSION`) | ASCII otherwise: `ok`, `error`, `|`, `-`, `...` |
| hyperlinks (OSC 8) | §6 | `--hyperlinks=…` |
| progress report (OSC 9;4) | §9 | |

The width serves three things: the progress line never wraps (it is cut
to `width - 1`), notes and help wrap at `min(width, 100)`, and source
excerpts longer than the window are cut around the marker with `…`.

Plain 16-colour SGR works everywhere VT100 does; 256 or true colours buy
nothing for diagnostics. In a pipe nothing changes except with
`--color=always`. Under `TERM=dumb` (Emacs compilation buffers use a pty
with `TERM=dumb`): no progress line and no colour; Emacs 28 and later
interpret colours in compilation buffers, so `--color=always` is the
user's choice there.

**Cost**: small; the width needs an `ioctl` in the audited unsafe site
`console.rs` (libc is already a dependency; `windows-sys` already has
the console feature). Prototyped on this branch (colour policy and
width).

### 4. Order and volume of diagnostics

**Proposal.**

- Errors first, in source order; then warnings; then hints. The first
  error is the one to fix; later ones are often its consequences.
- At most 10 errors in full; then one line each for the next 10
  (`error: … --> file:line`), then a count. Same for warnings, at most 10
  in full.
- Layout warnings (overfull and underfull boxes, page badness, float
  specifiers changed) in short form by default: one line with the
  location, the amount and the excerpt, because nothing is wrong with the
  document's code and there are often dozens. `--verbose` (or
  `RETEX_WARNINGS=full`) shows them in full with their help.
- Messages written by the document's own files (`\typeout`, `\message`
  in files under the project directory, and `\show`, `\showthe`,
  `\showbox`) shown as `note:` lines with their location, in the order
  they came. Package chatter stays in the log. `\show` stops counting as
  an error for the exit status (it does today: "0 errors" and status 1).
- The tool steps (BibTeX, biber, makeindex) report through the same
  channel: their errors parsed into diagnostics with the `.bib` location
  (BibTeX prints `---line 2 of file refs.bib`), counted, shown once per
  build, exit status 1. Their transcript stays in a log file next to the
  `.bbl`, named in the diagnostic. A failed run records its input hash
  too, so it is not rerun after every pass.

Before (the BibTeX case, piped; the block came three times):

```text
retex: running bibtex bib
retex: bibliography tool failed:
This is BibTeX, Version 0.99d (TeX Live 2025/Debian)
The top-level auxiliary file: bib.aux
...
I was expecting a `,' or a `}'---line 2 of file refs.bib
 :
 : @article{broken, author={X}, title={Y}
(Error may have been on previous line)
I'm skipping whatever remains of this entry
Warning--I didn't find a database entry for "nokey"
(There was 1 error message)
retex: rerunning (pass 2) because bib.aux changed
... (twice more)
retex: wrote bib.pdf (1 page, 11 KB) in 0.39 s, 3 passes; 0 errors, 1 warning (details in .retex/bib-4bc9c09c/bib.log)
```

After:

```text
error (BibTeX): expected `,` or `}` in the entry before this line
 --> refs.bib:2:1
  |
1 | @book{knuth84, author={Donald E. Knuth}, title={The {\TeX}book}, publisher={Addison-Wesley}, year=1984
2 | @article{broken, author={X}, title={Y}
  | ^
  = note: the entry `knuth84` on line 1 is not closed: its `}` is missing
  = note: BibTeX skipped the rest of that entry; its transcript is in .retex/bib-4bc9c09c/bib.blg

warning: undefined citation `nokey`
 --> bib.tex:3:35
  ...

✗ bib.pdf · 1 page · 0.39 s (3 passes) · 1 error, 1 warning · log .retex/bib-4bc9c09c/bib.log
```

The `\show` case, before and after:

```text
retex: wrote show.pdf (1 page, 3 KB) in 0.10 s, 2 passes; 0 errors, 0 warnings (details in .retex/show-47e17980/show.log)
```

```text
note: DEBUG: typeout here
 --> show.tex:3
note: DEBUG: message here
 --> show.tex:4
note: \showthe\textwidth = 345.0pt
 --> show.tex:5
note: \section=macro:->\@startsection {section}{1}{\z@ }{-3.5ex \@plus -1ex \@minus -.2ex}{2.3ex \@plus .2ex}{\normalfont \Large \bfseries }
 --> show.tex:6
✓ show.pdf · 1 page · 3 KB · 0.10 s (2 passes)
```

**Cost**: medium, in pieces: the ordering and caps in `report.rs`
(small); layout short form (small, `explain::boxes` already knows the
kind); document messages need the engine to record `\message`/`\write`
to the terminal with the file being read (small–medium); the BibTeX
parser for its handful of message shapes (medium; biber's messages are
already `ERROR - …` lines with file names).

### 5. A one-line format for editors and scripts

**Proposal.** `--message-format=short`: one line per diagnostic, GNU
style, help appended, no excerpt:

```text
errs.tex:5:6: error: undefined command \textbff (did you mean \textbf or \textbar or \textsf?)
errs.tex:7:12: error: `_` outside a formula (write \_ for an underscore in text)
errs.tex:8:32: error: image `missing-figure` not found
errs.tex:6:27: warning: undefined reference `sec:result`
errs.tex:6:46: warning: undefined citation `knuth84`
errs.tex:9:29: warning: line sticks 163.6pt into the margin
retex: wrote errs.pdf with 3 errors and 4 warnings (1 page, 25 KB) in 0.26 s, 2 passes; log in .retex/errs-47c8fd65/errs.log
```

vim (`:make`, default `errorformat`), Emacs (`compilation-mode`), VS Code
(a problem matcher with `$gcc`'s pattern), Sublime, Kate and `grep`-style
scripts parse this without configuration. In the default mode,
luatex's `-file-line-error` option, which editors' recipes pass
already, selects it: the user asked for `file:line:` messages, and this
is retex's version of them. Same stream (stderr); colours as usual.

Today's human format puts the location on its own line
(`  --> ./errs.tex:5:6`), which vim's default `errorformat` does not
match (no trailing `:`). Keep it for humans (terminals such as VS Code's,
iTerm2, kitty and WezTerm make `path:line:col` clickable by themselves),
but drop the `./` prefix.

**Cost**: small: another renderer in `report.rs`, option parsing, tests.

### 6. Hyperlinks (OSC 8)

**Proposal.** On terminals that support OSC 8, link:

- the PDF in the final line (`file:///abs/paper.pdf`: a click opens the
  viewer), and the log path;
- each diagnostic's location. Terminals open a `file://` URL with the
  system's handler, which ignores the line number, so the URL is
  configurable as in ripgrep: `RETEX_HYPERLINK_FORMAT` (or
  `--hyperlink-format`) with presets `file` (default),
  `vscode` (`vscode://file{path}:{line}:{column}`), `vscodium`,
  `cursor`, `textmate`, `macvim`, `kitty` (`file://{host}{path}#{line}`,
  which kitty's open-actions understand), or a template.

The visible text does not change, so a terminal without OSC 8 support,
or a copy-paste, shows exactly the plain output.

**Support and detection.** Supported by iTerm2, GNOME Terminal and other
VTE terminals (VTE 0.50+), Konsole, Windows Terminal, kitty, WezTerm,
foot, Ghostty, Alacritty (0.11+), VS Code's terminal, tmux 3.4+ (with
`hyperlinks` in `terminal-features`). Unsupported terminals are supposed
to ignore OSC sequences, but some old ones print them. So: on only when
colour is on and the terminal is known (`TERM_PROGRAM` = `iTerm.app`,
`WezTerm`, `vscode`, `ghostty`; `WT_SESSION`; `VTE_VERSION` ≥ 5000;
`KONSOLE_VERSION`; `TERM` = `xterm-kitty`, `foot*`, `alacritty`,
`xterm-ghostty`); `--hyperlinks=always|never` overrides; never inside
`screen`, and in tmux only if `TERM_PROGRAM=tmux` and the user forces it.

**Cost**: small–medium (the detection table, URL percent-encoding of
paths, the presets).

### 7. `--watch` that shows the current state

**Proposal (terminal).** Each rebuild clears the screen (`ESC[H ESC[2J`,
not `ESC[3J`, so the scrollback keeps the previous builds), inside a
synchronized update (`ESC[?2026h` … `ESC[?2026l`) so the screen does not
flicker; then a header, the diagnostics of the build, and a status line
with the time, what changed and where the rebuild resumed (the work of
P4 deserves to be seen). `--no-clear` keeps everything in the
scrollback.

Before (after editing line 6 of `doc.tex`, which introduces an error):

```text
retex: /tmp/claude-1001/…/scratchpad/w/doc.tex changed; rebuilding
warning (Package lipsum): Unknown language 'latin'
  ...
warning: `scelerisque` sticks 3.2pt into the margin
  ...
error: undefined command \textbff
  --> ./doc.tex:6:35
  ...
  = press Enter to continue, X to stop, H for TeX's own help, I<text> to insert <text>

?
```

(and then nothing, whatever is edited, until Enter is pressed).

After:

```text
retex --watch doc.tex                                   Ctrl-C to stop
error: undefined command \textbff
 --> doc.tex:6:35
  |
6 | See Section~\ref{sec:intro}. Some \textbff{bold}.
  |                                   ^^^^^^^^
  = help: did you mean \textbf or \textbar or \textsf?

warning: line sticks 3.2pt into the margin   doc.tex:6  “…nulla nec eros scelerisque”
warning: line sticks 5.4pt into the margin   doc.tex:8  “…molestie egestas. Quisque”
warning (lipsum): unknown language 'latin'   doc.tex:6

✗ 22:14:05 doc.pdf · 8 pages · 0.18 s (from page 3) · 1 error, 3 warnings
  doc.tex changed · watching 10 files
```

Then, after the fix:

```text
retex --watch doc.tex                                   Ctrl-C to stop
warning: line sticks 3.2pt into the margin   doc.tex:6  “…nulla nec eros scelerisque”
warning: line sticks 5.4pt into the margin   doc.tex:8  “…molestie egestas. Quisque”
warning (lipsum): unknown language 'latin'   doc.tex:6

✓ 22:14:11 doc.pdf · 8 pages · 0.07 s (from page 3) · fixed 1 error · 3 warnings
  doc.tex changed · watching 10 files
```

While rebuilding, the progress line replaces the status line
(`⠹ doc.tex changed · rebuilding from page 3 · 0.1 s`). A preamble edit
restarts the program (as today) and says so in the status line
("preamble changed: full rebuild") instead of printing the banner again.
The status line's glyph and colour say "is the document OK now" at a
glance: the one question one asks the terminal in watch mode.

**Proposal (pipe or `--no-clear`).** No clearing; each build starts with
a rule line with the time and the cause, so `retex --watch doc.tex 2>&1 |
tee build.log` reads well:

```text
-- 22:14:05 doc.tex changed -----------------------------------------
doc.tex:6:35: error: undefined command \textbff
...
retex: wrote doc.pdf with 1 error and 3 warnings (8 pages) in 0.18 s, resumed from page 3
```

**Also:** paths relative to the current directory; the changed file
named, the count of watched files only in `--verbose` (where the list
can be printed); a failed rebuild leaves the last good PDF in place (it
does today; say it). Optional, later: Enter forces a full rebuild (line
input, no raw mode, so still not a TUI); `--open` starts the PDF viewer
after the first successful build, as typst does.

**Cost**: medium (a `watch` presenter around `report::present`, the
time of day from `retex_engine::clock`, the status of the previous
build kept in the snapshot holder, which already outlives builds).

### 8. JSON messages for tools

**Proposal.** `--message-format=json`: JSON Lines on **stdout**, one
object per event, nothing else on stdout; human messages are not
written. Records:

```json
{"type":"diagnostic","severity":"error","message":"undefined command \\textbff","origin":null,"file":"errs.tex","line":5,"column":6,"end_column":14,"source":"Some \\textbff{bold} text and $x^2$.","notes":[],"help":["did you mean \\textbf or \\textbar or \\textsf?"],"code":"undefined-command"}
{"type":"pass","pass":2,"reason":["errs.aux"]}
{"type":"tool","tool":"bibtex","status":"failed","log":".retex/bib-4bc9c09c/bib.blg"}
{"type":"finished","status":"errors","output":"errs.pdf","pages":1,"bytes":25600,"seconds":0.26,"passes":2,"errors":3,"warnings":4,"log":".retex/errs-47c8fd65/errs.log","version":1}
```

With `--watch`, a `{"type":"build-started","changed":["doc.tex"]}` record
starts each build: a stream an editor extension or the future language
server (P7) can consume without parsing text. A stable `code` per
diagnostic kind (the `explain.rs` rule that produced it) lets tools
filter and lets users silence a kind later. `retex profile` and
`retex explain` emit their result as one more record type in the same
stream, so one flag serves every command.

Worth it: retex knows more than any log parser can recover (columns,
rewritten messages, help), and the cost is a renderer. Version the
schema (`"version":1` in `finished`), document it in the man page, and
call it unstable until P7 uses it. JSON escaping is a dozen lines; no
new dependency.

**Cost**: small–medium.

Not proposed: SARIF, JUnit, GitLab code-quality formats. A
`--message-format=github` (Actions `::error file=…,line=…::…` lines) is
a ten-line variant of the short format if someone asks.

### 9. Progress in the tab and the taskbar (OSC 9;4)

**Proposal.** While a build runs longer than 0.5 s, report progress with
`ESC]9;4;3;ST` (indeterminate), or `ESC]9;4;1;<percent>ST` when the
page count is known (passes after the first, and rebuilds in `--watch`,
know the previous count: "page 7 of 12"); at the end `ESC]9;4;0;ST`, or
`ESC]9;4;2;100ST` (error, red) for a second after a failed build.

**Support.** ConEmu (origin of the sequence), Windows Terminal, Ghostty
1.2+, WezTerm; reported for recent Konsole and VTE terminals. **Danger:**
iTerm2 and kitty implement OSC 9 as a desktop notification, so a
progress report there pops notifications. Only on an allowlist:
`WT_SESSION`, `ConEmuANSI=ON`, `TERM_PROGRAM` = `ghostty` or `WezTerm`
(cargo also auto-detects and has an override:
`term.progress.term-integration`). Needs a Ctrl-C handler that clears it
(below).

**Worth it?** Modest: most builds take under two seconds. It helps for
the first run (format building), long documents and Windows users, whose
terminal shows it in the taskbar. Low cost, so worth doing after the
rest.

**Cost**: small, plus the shared Ctrl-C handler: a `SIGINT` handler
(Windows: `SetConsoleCtrlHandler`) in `console.rs` that writes the
reset sequences (clear line, end progress, restore title) with
`write(2)`, then re-raises the signal. The same handler fixes today's
half-drawn progress line after Ctrl-C.

### 10. The first run

**Proposal.** Say what takes time when it is a one-time cost: building
the format (about 2 s here) and the other caches of a first run, and building the font name database for
`fontspec` lookups. A line that stays (not only the progress line), on
a terminal and in pipes, because it explains a slow CI build too:

```text
retex: building the lualatex format for retex 1.2.0 (once per version, a few seconds)
retex: format built in 1.8 s
✓ ok.pdf · 1 page · 6 KB · 2.01 s
```

If the TeX Live tree cannot be found, say that first, with where retex
looked and `kpsewhich` as the check, instead of a missing `latex.ltx`.

**Cost**: tiny for the format (prototyped on this branch); small for the
font database.

### 11. Options: `-q`, `--verbose`, `-h`, `--help`, `--version`

- `-q`/`--quiet`: only errors, and the final line only if the build
  failed; no progress line. (`-q` is free: no luatex option starts with
  `q`.)
- `--verbose`: rerun reasons, tool commands and their run time, every
  warning in full, the watched files. Not `-v`: by luatex's
  abbreviation rules `-v` is `--version` today, which TeX users type;
  keep it. `--verbose` makes `--ver` ambiguous, which nobody types.
- `-h` means `--help` in the default mode (today it is "ambiguous"),
  since `-h` for help is what everyone tries; `--halt-on-error` keeps
  its full name and longer prefixes.
- `--help` grouped, short, with examples first; the full list of luatex
  options stays in the man page:

```text
retex 1.2.0: compile LaTeX documents to PDF, a drop-in for lualatex

Usage: retex [options] file.tex
       retex profile file.tex      where the time goes
       retex explain '\cmd' [file.tex]   what a command is, where it is defined

Examples:
  retex paper.tex                 compile, with as many passes as needed
  retex --watch paper.tex         rebuild on every change
  retex -file-line-error paper.tex   one line per message, for editors

Build:
  --watch                rebuild when a file the document uses changes
  --passes=N             at most N passes (1: a single run, as lualatex)
  -halt-on-error         stop at the first error
  --interactive          stop at errors and ask, as TeX does on a terminal
  -shell-escape          allow \write18 (default: restricted)
  -synctex=1             write paper.synctex.gz for editor/viewer sync
  -output-format=FMT     pdf (default), dvi, svg
Files:
  -output-directory=DIR  write all output files to DIR
  -jobname=NAME          name of the output files
  --no-aux-dir           auxiliary files next to the document
                         (default: .retex/<job>-<hash>/)
Messages:
  -q, --quiet            only errors
  --verbose              passes, tools, every warning in full
  --message-format=FMT   human (default), short (file:line: lines), json
  --color=WHEN           auto (default), always, never
Compatibility:
  --compat=lualatex      behave as lualatex: one pass, LuaTeX's output
                         (also when run under the name lualatex or luatex)
  every luatex option is accepted: see `man retex`

Environment: NO_COLOR, RETEX_HINTS=0|all, RETEX_HYPERLINK_FORMAT,
RETEX_CACHE, SOURCE_DATE_EPOCH; TeX Live's variables (TEXINPUTS, ...).
```

- `--version`: add the TeX Live year and format in use, which is what a
  bug report needs (`retex 1.2.0 (TeX Live 2025, LaTeX 2025-11-01,
  luatex 1.22 compatible)`); one line, on stdout.

**Subcommands** (`profile`, `explain`, landing now): recognized only as
the first argument and only by exact name; a document called
`profile.tex` is compiled with `retex profile.tex` (or `./profile`).
They take the same message options (`-q`, `--color`,
`--message-format`). Their product goes to stdout, the build's report
to stderr, so `retex profile doc.tex > profile.txt` works; with
`--message-format=json` the product is a record in the JSON stream.
`retex explain` exits 0 when it found the command, 1 when it is not
defined, 2 for a bad command line, like `type` and `which`.

**Cost**: small, in `cmdline.rs` and `USAGE`; the man page follows.

### 12. Exit status

Keep 0 (PDF written, no errors), 1 (errors, whether or not a PDF was
written), 2 (bad command line). Document: warnings never change the
status; `\show` does not count as an error (§4); BibTeX, biber and
makeindex errors do; `--watch` exits 130 on Ctrl-C. Add a panic hook
that prints "internal error in retex: …; please report it with the log
at …" and exits 101 instead of Rust's raw panic message. A
`--deny-warnings` for CI can come when asked.

### 13. Notifications and the terminal title (`--watch`)

- **Title**: `ESC]2;✓ doc.tex — retex ST` after each build, so a
  background tab shows the state. Saved and restored with `ESC[22;0t` /
  `ESC[23;0t` (xterm, VTE, kitty, WezTerm, foot, iTerm2 honour them;
  others ignore them), restored by the Ctrl-C handler. Only in
  `--watch` on a terminal. Low value, low cost; after §9's handler.
- **Notifications** when a build's state changes (OK → errors, errors →
  OK), never on every build: `--notify`, opt-in, because support is
  fragmented (OSC 9 in iTerm2, WezTerm, Ghostty, kitty; OSC 777 in foot,
  urxvt, Ghostty; OSC 99 in kitty; nothing in Windows Terminal) and tmux
  needs passthrough. A plain BEL is the fallback most terminals turn
  into an urgency hint. Low value: the PDF viewer is usually what one
  looks at.

### 14. Runs that do not end

A TeX run that loops prints nothing, so a hang must be stopped by
retex and leave a log. In place (the pdftex incident of
`docs/design/bundles.md` was a format whose `\everyjob` expanded
`\q_no_value` forever):

- **Self-expanding macros** (`retex_engine::loops`). In `macro_call`,
  a parameterless macro whose replacement text is one control sequence
  that leads back to it through at most 8 such macros (none
  `\protected` after the first, since an `\edef` stops there) is an
  error, unless the expansion is a single step (`\expandafter`, Lua's
  `token.expand`, the `one_step` flag): every other caller reads the
  result and expands it again, so the expansion provably repeats. The
  macro is ignored. The help names an expl3 quark (`q_` names) and the
  variable that holds it, and the token list or macro it was read from.
  The test costs a length comparison per macro call.
- **The watchdog.** A counter of macro calls, and the count at the last
  progress: a command of main control (`main_loop` after `get_x_token`;
  assignments, boxes and characters all go through it) or a line read.
  The check runs every 2^20 calls, or at the limit
  (`--max-expansions`, `RETEX_MAX_EXPANSIONS`, 10^8 by default); then
  the next 100 000 calls (fewer for a lower limit) are counted by macro
  and the pass ends with a fatal error naming the five most frequent.
  The check also writes the log to its file.
- **Calibration.** `RETEX_DEBUG_EXPANSIONS=1` prints each run's macro
  expansions and its longest stretch without progress (measured at the
  checks, so within 2^20). On 640 corpus documents that lualatex
  typesets (all passes, the default mode; the pgf manual, pgfplots'
  example, l3kernel's and tabularray's documentation among them; 3.6
  billion expansions in all, 549 million for the pgf manual), the
  largest stretch a check saw was 58 487 expansions: no stretch reached
  2^20 + 58 487, about 1.11 million, so the limit is about 90 times
  above it. A loop of macro calls alone runs 10^8 of them in about 5
  seconds; one with conditionals and arguments takes longer.
- **Overhead.** On a loop of three macro calls and an assignment per
  iteration (9 million calls), 1.71 s of user time against 1.68 s
  without the safeguards (the least of 10 runs each), about 2 %; on
  documents the difference is within the noise of the measurement
  (l3styleguide, one pass: 0.94 s against 1.00 s, least of 10, on a
  loaded machine).
- **The format.** When a format is dumped, the token lists a job
  starts with are searched for a macro whose single-token chain ends at
  a self-expanding one, and IniTeX records the files it looked for and
  did not find (`\input`, `\openin`, `\filesize`, `kpse.find_file`).
  A finding is a warning in the format's log and, for the formats
  retex builds, a warning diagnostic with the missing files.
- **The log** is flushed every 32 lines, at every error and at every
  check of the watchdog. Ctrl-C and `SIGTERM` set the interrupt flag (a
  pass checks it at the end of each token list), arm a 3-second alarm,
  and the program ends with the signal once the log is written; a
  second signal or the alarm ends it at once. Outside a build
  (`--watch` waiting) a signal ends the program at once. The worker's
  child keeps its own `SIGUSR1` cancel.
- **Time limits** are the host's: `Retex::timeout` (a thread of the
  build sets its cancel flag at the deadline), the worker's
  `timeout_ms` (its main loop cancels the build, then ends the child
  after its 4-second grace). No default for the CLI or for `Retex`: a
  long document may take many minutes, and the two checks above stop
  the loops TeX cannot leave. `Worker::fragments` has 60 seconds by
  default, since an interface waits for it.

### Not proposed

- A TUI, alternate screen, or raw-mode keyboard shortcuts.
- Hiding the cursor during progress: if the process dies the cursor
  stays hidden, and the progress line is one line.
- Page thumbnails in the terminal (sixel, kitty graphics): fun, but the
  PDF viewer does it better.
- Auto-switching formats on `CI`, `GITHUB_ACTIONS` or `INSIDE_EMACS`: a
  pipe already gets plain text, and silent mode changes surprise.

## Recommendations

- **Interactive mode**: nonstop by default everywhere (§1), errorstop
  only with `--interactive` or `-interaction=errorstopmode`, never in
  `--watch`. Keep LuaTeX's default in compatibility mode.
- **Streams**: diagnostics and status on stderr; stdout only for
  requested output (help, version, subcommand products, JSON). This is
  what retex does today; keep it and write it down.
- **Machine-readable**: `--message-format=short` (also selected by
  `-file-line-error`) now, `--message-format=json` (JSON Lines on stdout)
  next; no auto-detection.
- **Watch**: never blocks, clears the screen on a terminal, one status
  line with the time, the cause, the resume point and whether the
  document is OK; plain separators in pipes.
- **Terminal features**: worth it: colour with a correct policy, real
  width, line rewriting, UTF-8 symbols with ASCII fallback, OSC 8 links
  (PDF and locations), synchronized output with screen clearing. Worth
  it later, on an allowlist: OSC 9;4. Opt-in only: notifications.
  Watch only: the title.

## Steps

Each step is one or two commits that pass `cargo xtask ci`, in this
order (value for cost):

| # | step | value | cost |
|---|---|---|---|
| 1 | `--watch` never stops at an error (nonstop unless `-interaction=` given) | high (a hang) | tiny, prototyped |
| 2 | Nonstop by default; `--interactive`; fix the "run retex in a terminal" message | high | small |
| 3 | `console::Caps`: colour policy (`--color`, `CLICOLOR_FORCE`, `TERM=dumb`, empty `NO_COLOR`), real width for progress, wrapping | high | small, prototyped (without `--color`) |
| 4 | First-run notice for the format | medium | tiny, prototyped |
| 5 | Quiet summaries: no banner, rerun lines in `--verbose`, no zero counts, "not updated", reasons in words | high | small |
| 6 | Errors first, caps (10 in full), layout warnings in short form | high | small |
| 7 | BibTeX/biber/makeindex failures as diagnostics, once, counted; failed runs keep their hash | high | medium |
| 8 | `--message-format=short`, `-file-line-error` selects it; drop `./` | high for editor users | small |
| 9 | `-q`, `--verbose`, `-h`; `--help` regrouped; `--version` with TeX Live year; man page | medium | small |
| 10 | Document messages (`\typeout`, `\message`, `\show*`) as notes; `\show` not an error | medium | small–medium |
| 11 | Watch presenter: clear + synchronized output, header, timed status with resume point and state change; pipe separators; relative paths | high for `--watch` | medium |
| 12 | UTF-8 detection and ASCII fallback; long source lines cut to the window | medium | small |
| 13 | OSC 8 links (PDF, log, locations) with `--hyperlink-format` presets | medium | small–medium |
| 14 | `--message-format=json` | medium now, high with P7 | small–medium |
| 15 | Ctrl-C handler, OSC 9;4 on the allowlist, page fraction in the progress line | low–medium | small |
| 16 | Panic hook, exit 130/101 documented | low | tiny |
| 17 | `--watch` title; `--notify`; `--open`; Enter to rebuild | low | small each |

Steps 2, 5, 6 and 11 change what users see most and should be reviewed
on real documents together (the README's example output changes with
them). Steps 3, 4 and 12 are invisible plumbing. The JSON schema (14)
should wait for 6 and 10, which decide what a diagnostic contains.

## Status

All seventeen steps are implemented on the `cli-ux` branch, one commit
each, with these differences from the proposals above:

- Layout warnings are shown in full when there are at most three (their
  help is the point of the explanations), on one line each beyond that;
  BibTeX's remarks on entries (empty fields) count as such minor
  warnings.
- Notes (§4) are listed first, before the errors: they are output the
  document asked for, in the order it asked. A note counts as the
  document's when it is located in the document's files and was not
  written by a package's hook run from `\begin{document}` or `\end{…}`.
- `--watch` restarts the program for Enter (a full rebuild) as for a
  preamble edit; stdin is polled, since a thread waiting on it would
  keep the process from forking its passes.
- Not done: a stable `code` per diagnostic kind in the JSON records; the
  notice for the first build of the font name database; saying first
  that the TeX Live tree cannot be found; mapping biber's messages to
  the `.bib` line when there are several data sources.

## Prototyped (before the implementation)

Three uncontroversial steps, each a commit that passes `cargo xtask ci`:

- step 1: `--watch` runs in nonstopmode unless `-interaction` is given
  (`default_interaction` in `main.rs`, with a unit test). Checked on a
  pseudo-terminal: the build with `\textbff` reports the error and goes
  on watching, and the fix is picked up 0.25 s later.
- step 4: the first run says it builds the format, and how long it took
  (1.8 s here); the progress line names it meanwhile.
- step 3, without `--color`: `console::width()` from the terminal
  (`TIOCGWINSZ`, Windows `GetConsoleScreenBufferInfo`), `console::color()`
  with `TERM=dumb`, non-empty `NO_COLOR` and `CLICOLOR_FORCE`;
  checked with a 50-column pty, `NO_COLOR=1`, `TERM=dumb` and
  `CLICOLOR_FORCE=1` into a pipe, and with `cargo xtask cross`.
