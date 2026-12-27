# The host ABI of retex.wasm, version 1

`retex.wasm` is retex compiled to WebAssembly for WASI preview 1
(`wasm32-wasip1`). A *host* is the program that instantiates it: a
page's Web Worker, Node, or a WASI implementation of another language.
This file lists what the module expects of a host and what it gives back.
`retex-wasm.json` names the ABI version a module follows (`abi`).

A change that can break a host (an import added, an export removed or
renamed, an exit code or an environment variable given another meaning,
an argument listed below no longer accepted) takes a new ABI version. It
happens only in a minor or major release of retex, and the CHANGELOG
says so under a heading "Browser host". Additions that a host can ignore
(a new optional variable, a new export, a new record field) keep the
version.

`wasi.js` in this package is a host's WASI layer (an in-memory file
system), and `test/conformance.mjs` runs the module through it as a host
does, with the checks of this file. A host of its own can run the same
cases.

## The module

- WebAssembly 1.0 with the first ("legacy") encoding of exception
  handling, which Chrome 95, Firefox 100, Safari 15.2 and Node 22 run.
  The `exnref` encoding is not used.
- Its stack is 128 MiB, inside its memory.
- Each run is a new instance. What a build leaves for the next is in
  the file system, and in the memory image of a snapshot.

## Imports

| Module | Functions |
|---|---|
| `wasi_snapshot_preview1` | `args_get`, `args_sizes_get`, `environ_get`, `environ_sizes_get`, `clock_time_get`, `random_get`, `fd_close`, `fd_fdstat_get`, `fd_fdstat_set_flags`, `fd_filestat_get`, `fd_filestat_set_size`, `fd_filestat_set_times`, `fd_prestat_get`, `fd_prestat_dir_name`, `fd_read`, `fd_readdir`, `fd_renumber`, `fd_seek`, `fd_write`, `path_create_directory`, `path_filestat_get`, `path_link`, `path_open`, `path_readlink`, `path_remove_directory`, `path_rename`, `path_unlink_file`, `poll_oneoff`, `proc_exit`, `sched_yield` |
| `retex` | `snapshot()` (no arguments, no result) |

A WebAssembly import cannot be left out: a host that keeps no snapshots
gives `retex.snapshot` as a function that does nothing. The module does
not rely on links: `wasi.js` refuses `path_link` (`ENOTSUP`, 58) and
answers `path_readlink` with `EINVAL` (28), as for a file that is not a
link.

## Exports

| Export | |
|---|---|
| `memory` | the module's memory |
| `_start` | runs retex with the arguments and environment (a WASI command) |
| `retex_resume` | continues a build from a snapshot (below) |

`__main_void` is the C library's and is not for hosts.

## Arguments

The first argument is the program's name (`retex`); the main file comes
last. Every option of the command line works (`retex --help`, the
manual's "Command line" section). These are the ones known hosts pass,
which the module keeps accepting within an ABI version:

| Argument | |
|---|---|
| `--message-format=json` | records on stdout, one JSON object per line (below) |
| `--compat=lualatex`, `--compat=pdflatex` | the engine, whatever the document asks for; with `--message-format=json` the records are written as without it (from 2.14.2) |
| `--symbols` | a `symbols` record with the document's labels, commands and environments |
| `-synctex=-1` | an uncompressed `<job>.synctex` beside the PDF |
| `--output-format=FORMAT` | another output (`html`, `md`, `odt`, `docx`, `pptx`, `svg`, ...) |
| `--shell-in-process` | the shell escape runs only the commands retex answers itself (minted's `latexminted`, `makeindex`) |
| `--color=never` | no colours in the text on stderr |
| `--version` | prints the version, then a line `TeX Live <year>: ...` and the download policy, and exits |

An option the module does not know is not an error: it says
`retex: unrecognized option '...'` on stderr, as text, and goes on with
the default. A host should keep stderr, at least for its developers.

## Environment

| Variable | | |
|---|---|---|
| `HOME` | required | the user's directory; `$HOME/texmf` is searched for fonts and files |
| `RETEX_CACHE` | required | retex's own TeX tree, formats and indexes (`$RETEX_CACHE/texlive/<year>/`) |
| `RETEX_CONFIG` | optional | retex's settings file (TOML); `packages.download = "always"` downloads without asking |
| `RETEX_TL` | optional | the TeX Live year of retex's tree (the module's default otherwise, `texlive_year` in `retex-wasm.json`) |
| `RETEX_REPOSITORY` | optional | the package repository, a directory (below); without it, no package is downloaded |
| `PWD` | optional | the directory relative paths start from; `/` without it |
| `RETEX_NO_SNAPSHOT` | optional | `1`: no call of `retex.snapshot` |
| `TMPDIR` | optional | where temporary files go (`/tmp` otherwise) |
| `PATH` | not needed | read only by some packages' Lua code; `/usr/bin:/bin` when not set |

## File system

- One preopened directory, `/`, as descriptor 3. Every path the module
  uses is under it.
- The project's files are in the directory of `PWD` (or `/`). The PDF is
  `<job>.pdf` there, with `<job>.synctex` and the files of another output
  format (`<job>.html`, `<job>.md` and `<job>_files/`, ...). The log and
  the auxiliary files are in `.retex/<job>-<hash>/` below it.
- A host may keep all of `$RETEX_CACHE` between visits and must keep the
  modification times of its files: a format or an index is used again
  only while the files it was made from have their times.
- What a host may use under `$RETEX_CACHE`: the file
  `texlive/<year>/tlpdb/repository` (the repository directory of the
  database the tree was installed from, read), and the directory
  `texlive/<year>/tlpdb/` (removed, to fetch the database again).
  Everything else there may change between releases.
- A run resumed from a snapshot that calls for another pass leaves
  `/.retex-resume`; the host removes it once the build is over.

## The package repository

Without a TeX Live in the file system, retex makes its own tree under
`$RETEX_CACHE/texlive/<year>/` from TeX Live packages. In the module it
reads them from the directory `RETEX_REPOSITORY`, which has the layout
of TeX Live's `tlnet`:

- `tlpkg/texlive.tlpdb.xz`, `tlpkg/texlive.tlpdb.sha512` and
  `tlpkg/texlive.tlpdb.sha512.asc`: the database, checked against TeX
  Live's signing key;
- `archive/<package>.tar.xz`: the packages, each checked against the
  database's checksum.

The host makes these files appear when the module opens them, fetching
them from a mirror. Since everything is checked, the mirror is not
trusted. A file the server does not have is a file that does not exist.

The archives must be those of the database retex keeps. A mirror that
keeps dated snapshots of `tlnet` (a folder per snapshot, and a file
`current` naming the newest) allows that: the host gives
`RETEX_REPOSITORY=/tlnet/<snapshot>`, and the database retex installed
names its snapshot in `texlive/<year>/tlpdb/repository` (as
`/tlnet/<snapshot>`). When the server no longer has that snapshot, the
host removes the directory `texlive/<year>/tlpdb/`, and the next build
fetches the database of the snapshot it is given.

The module asks for one file at a time, at an `path_open` or
`path_filestat_get` call. A host that cannot fetch synchronously there
may end the run instead (throw from the import), fetch the file, and run
the same arguments again from `_start`: what the module installed stays
in the file system, and the next run goes further.

## Snapshots

The first pass of a build calls `retex.snapshot()` once, when the
document's preamble is done (at `\begin{document}`). The host copies the
module's memory (`memory.buffer`) and the number of the next file
descriptor its WASI layer would hand out; the pass goes on.

For a later build with the same module, arguments and environment, the
host instantiates the module again, grows its memory to the image's
size, copies the image into it, keeps file descriptors below the saved
number unused, and calls `retex_resume` instead of `_start`. The module
checks that the files read before the snapshot are unchanged, then goes
on from `\begin{document}` with the current text. Its exit status:

| Status | |
|---|---|
| 0, 1 | as `_start`'s: the build is done |
| 75 | the snapshot no longer fits (the preamble or a file read before it changed): run the build from `_start`, which takes a new snapshot |
| 76 | the pass calls for another: call `retex_resume` on a fresh instance with the same image again (the module left its state in `/.retex-resume`) |

An image is valid only for the module bytes that made it, and for the
arguments and environment it was taken with: a host keys it by all
three. Builds of another output format can run without snapshots
(`RETEX_NO_SNAPSHOT=1`, or by ignoring the call).

## Exit statuses of `_start`

| Status | |
|---|---|
| 0 | the document was typeset without errors |
| 1 | errors (TeX's, or those of BibTeX, biber and makeindex) |
| 2 | the command line was wrong |
| 101 | an internal error of retex (a bug), said on stderr |

The module ends with `proc_exit`, which a host turns into an exception
to leave `_start`; returning from `_start` is status 0.

## Records

With `--message-format=json`, stdout carries one JSON object per line,
each with a `type`: `progress` (a pass, its pages, the file read),
`pass` (a pass ended; its PDF is complete if another follows),
`diagnostic` (an error, a warning or a note, with its place in the
source, notes, help and fixes), `check` (the checks of a PDF/X or a
tagged PDF), `symbols` (with `--symbols`) and last `finished`
(`status`: `ok`, `errors` or `failed`; `output`, `pages`, `passes`,
`errors`, `warnings`, `log`; `texlive`: the year and tree; `version`:
the schema version, 2). The fields of each record are described at the
top of `crates/retex-cli/src/json.rs` in retex's repository. Fields are
only added within a schema version. `retex-wasm.json` names the schema
version (`records`).
