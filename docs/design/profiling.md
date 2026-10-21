# Design: profiling and explaining documents (P8)

Two commands answer the questions authors ask about a slow or surprising
document: where does the time go (`retex profile`), and what is this
command, where does it come from (`retex explain`). Both use what only the
engine knows: the input stack (which files and macros are being read) and
where each macro was defined.

## Command line

`retex profile [options] doc.tex` and `retex explain NAME… [doc.tex]` are
subcommands: the first argument is `profile` or `explain` and more
arguments follow, and retex runs under its own name in the default output
mode. Invoked as `luatex`/`lualatex`, with `--compat`, or with nothing
after the word, the word is the first input line as before (`lualatex
profile` reads `profile.tex`).

## `retex profile` (step 1, done)

One pass of the document, as the default mode runs it (the auxiliary
files of the last build under `.retex/`, the PDF written), with the
profiler on. After the usual report, a summary on the terminal:

- **Phases**: start (format and Lua), preamble, the pages, the end (the
  rest of the PDF), and the slowest pages.
- **Packages loaded**: for each package the document loads, the time while
  its files were read (with the packages it loads in turn).
- **Time by package**: every sample goes to the package that defined the
  macro being expanded (or the file being read): "your document", a
  package, the class, the LaTeX kernel.
- **Engine work**: Lua, font loading, line breaking, shipping pages out
  (PDF), images.
- **Macros**: the macros with the most time of their own, with the time
  including the macros they call and the number of calls.

`--stacks=FILE` also writes the samples as collapsed stacks (`a;b;c 123`,
microseconds), for flame graph tools (`inferno-flamegraph`, speedscope).

### Sampling

A timer thread adds the elapsed time to a global counter every
millisecond. The engine looks at the counter where it is cheap to do so,
at each macro call and each step of the main loop (one relaxed atomic
load: the counter stays zero when not profiling), and charges the time to
its current state: the input stack (files, macros) and the engine work
under way. Engine work is marked where it begins and ends (Lua is lent the
engine, a font is loaded, a paragraph broken, a page shipped, an image
read); the counter is looked at on both sides, so the time inside is
charged to the work and to the macro that started it. Work entered from
Lua (`tex.runtoks`) is charged to the macros it runs: each mark keeps the
depth of the input stack where it began.

A macro's time is a lower bound for the time including its callees: TeX
leaves a macro's level when it reads its last token, so callers through
tail calls are not on the stack. For the same reason, a sample taken as a
macro is called goes to that macro: its caller may be gone already.
`retex profile` replaces the `RETEX_MACRO_PROFILE` environment variable.

### Origins

Each macro definition records where it was made: the innermost file being
read and the line where `\def` starts (`Macro::origin`, an index in a
table of origins; it fits in padding, and equality and fingerprints ignore
it). Recording is on for `profile` and `explain` only. `\let` copies the
definition, so the origin follows it.

The formats retex builds into its cache record origins too, in an optional
`origins` section (files, places, and the origin of each control
sequence's macro: about 1% of the format). `profile` and `explain` load it;
other runs skip it, and formats without it (built with `retex -ini`) load
as before. The format's files belong to expl3 (`expl3-code.tex`) or to the
LaTeX kernel (`latex.ltx`: `\newcommand` is at `latex.ltx:1237`). Macros
without an origin belong to expl3 for expl3 names, else to the kernel.

A file belongs to the package the document loaded that brought it in: on
the input stack when the file is opened, the first file above the
document's own files (`.tex`, `.aux`, `.toc`, …) that is not one of them.
Loading `pgfcore.code.tex` under `tikz.sty` counts for tikz; a chapter
read with `\input` counts for the document.

## `retex explain` (step 2, done)

`retex explain '\section' doc.tex` runs the preamble of `doc.tex` with
origins recorded and, at `\begin{document}`, prints for each name:

- what it is (macro, `\protected`/`\long`, primitive, character, register,
  font, undefined with similar names), its parameters and meaning;
- where it was defined (file and line, package) and where earlier
  definitions were made during the run (each place once, with the
  number of definitions);
- the other names with the same definition (`\let`);
- the command behind a LaTeX robust command (`\protect\x␣`), a command
  with an optional argument (`\@protected@testopt\x\\x{default}`) or a
  document command (`\__cmd_start…{spec}`, code in `\x code`);
- whether retex runs it natively.

The definitions of the names (and of `\x␣`, `\\x`, `\x code`) are
recorded from the moment the format is loaded; the meaning of a macro
comes with its own origin, so a `\let` shows where the body was written.
The exit status is 1 if a name is undefined, as `which` does.

Without a document, the names are explained in a minimal `article`
document. A document without `\begin{document}` (plain TeX) is explained
at its end.

## Later steps

- `retex explain '\x' doc.tex:42`: the meaning at a line of the document,
  and what the command expands to there, one step at a time.
- Profiles of a whole build (every pass, BibTeX), and of `--watch`
  rebuilds.
- `retex profile --compare`: two profiles side by side, for P3's work.
