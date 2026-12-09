# Design: downloading missing TeX Live packages

Status: proposal, 2026-11-02. Extends `docs/design/packages-on-demand.md`
(P2 in ROADMAP.md), which fixed the source (TeX Live's per-package
archives) and the general idea (fetch on a lookup miss, verify, cache,
retry the lookup). This document settles the parts that design left
open: system installations, several TeX Live years, reproducibility,
the format, fonts, and the user interface.

Implementation (branch `auto-download`): section 5 (`--tl`, `RETEX_TL`,
the year's reporting); phase 1 (the signed tlpdb fetched and cached,
its index with a binary form, the missing-file messages); and phase 2's
top-up mode: install on a lookup miss into `texlive/<system year>/`,
searched after the system tree, atomic installs under a lock file,
`--offline`, `RETEX_OFFLINE` and the setting `packages.download` in
`retex.toml` (`retex config`), `retex packages list/which/install/update/prune`,
in both output modes (the user's decision of 2026-11-03: the output
mode and the files available are separate questions), `texlive.year`
in `retex.toml` after `--tl` and `RETEX_TL`, and a 10-minute pause of
downloads after a network that does not answer (3 s limits on the
name lookup and the connection; `network-down` beside the trees). All of the network code is behind the cargo
feature `download`. The signature check is retex's own
(`retex-texlive/src/openpgp.rs`): TeX Live signs with a version 4 RSA
subkey, SHA-512, in a text-mode signature. Not done yet: refreshing the
current year's tlpdb daily and updating installed packages with it
(`update` refreshes the tlpdb only), the first-download paragraph, the
library and Python options, the JSON `package`/`install` fields of the
missing-file diagnostic.

Phase 3, own-tree mode (branch `own-tree`), is implemented for a run
without an installed TeX Live and for a `--tl`/`RETEX_TL`/`texlive.year`
year other than the installed one. The tree is `texlive/<year>/`; its
first use fetches the tlpdb and installs `kpathsea` (the year's
`texmf.cnf`) and `hyphen-base`, then writes `language.dat`,
`language.def`, `language.dat.lua` (from every `AddHyphen` line),
`pdftex.map` (from the `addMap`/`addMixedMap` lines of the installed
packages, rewritten after each install of a package with map lines) in
`texmf-var/`, and `ls-R` for `texmf-dist` and `texmf-var` (rewritten
after each install). `retex-kpath::set_tree` points every kpathsea of
the process at the tree: `texmf.cnf` only from
`<tree>/texmf-dist/web2c`, `$SELFAUTOLOC` = `<tree>/bin/retex`, so
that `TEXMFROOT` = `$SELFAUTOPARENT` = `<tree>` as in a TUG
installation. Everything else, the format's files included, comes
through the miss hook, which is also set for the format build in this
mode; the format lives in `<cache>/texlive-<year>/`. A TFM font without
a map line looks up the Type 1 font of the same name, which installs
its package and so its map lines. Not done: the gate comparison against
a system TL of the same year, the font-name index (section 3), the
first-download paragraph.

Sources used: the tlmgr manual, the TeX Live guide, the layout of tlnet
and of the historic archive (observed with HEAD requests on 2026-11-02),
the TL2026 `texlive.tlpdb` installed at
`/run/media/severin/PInSoRo-backup2/texlive2026/2026/tlpkg/`, the
`texmf.cnf` files of Debian's TL2025 and of TL2026, MiKTeX's manual
page on automatic package installation, and Tectonic's published
documentation. No third-party implementation source was read.

## 1. Facts this design rests on

- **tlnet** (`<mirror>/systems/texlive/tlnet/`) is the current year's
  repository. `tlpkg/texlive.tlpdb.xz` is 2.8 MB (17 MB unpacked, 5257
  entries for TL2026). `tlpkg/texlive.tlpdb.sha512` holds its SHA-512,
  and `texlive.tlpdb.sha512.asc` is a detached OpenPGP signature of
  that file by the TeX Live key. Packages are
  `archive/<name>.tar.xz` (runfiles), `<name>.doc.tar.xz`,
  `<name>.source.tar.xz`. Since recent years a revision-named alias
  exists too: `archive/pgf.r79866.tar.xz` answers with the same bytes as
  `pgf.tar.xz`, but only for the current revision (`pgf.r79000` is a 404).
  tlnet changes daily; old revisions disappear.
- **The historic archive** (`ftp.math.utah.edu/pub/tex/historic/systems/texlive/<year>/tlnet-final/`,
  mirrored, e.g. on tu-chemnitz) is the frozen final state of a year:
  same layout, its own signed tlpdb (TL2025's dated 2026-03-01).
- **Daily snapshots** of tlnet exist at
  `www.texlive.info/tlnet-archive/YYYY/MM/DD/tlnet/`. This is a
  third-party service, not part of TeX Live.
- **A tlpdb entry** gives, per package: `revision`, `depend` (packages,
  collections), `containersize` and `containerchecksum` (SHA-512 of the
  `.tar.xz`), `runfiles` (one path per line, `texmf-dist/...` in an
  installed tlpdb, `RELOC/...` in the repository one), and `execute`
  lines for tlmgr's post-install steps: in TL2026, 341 `addMap`, 46
  `addMixedMap`, 11 `addKanjiMap`, 88 `AddHyphen`, 56 `AddFormat`.
  `00texlive.config` carries `depend release/2026`. TL2026 lists 184 000
  runfiles under `tex/`, `fonts/`, `scripts/`, `bibtex/`, `makeindex/`;
  580 basenames occur in more than one package.
- **Generated files are in no package**: `language.dat`,
  `language.def`, `language.dat.lua` (from `AddHyphen`), `pdftex.map`
  and friends (from `addMap`), and the `ls-R` files. tlmgr writes them
  after installing. A tree made by unpacking archives alone lacks them.
- **Sizes**: all runfile containers of TL2026 total about 1.7 GB
  compressed (4.3 GB installed without docs). A LuaLaTeX core
  (latex-base, l3kernel, l3backend, l3packages, lm, lm-math, hyph-utf8,
  hyphen-base, graphics*, tools, luaotfload, lualibs, babel,
  babel-english, amsmath, amsfonts, cm, hyperref, xcolor, url, iftex and
  a few small ones) is about 18 MB compressed; `lm` alone is 12 MB.
- **Search order** (`texmf.cnf`, both years):
  `TEXMF = {$TEXMFAUXTREES$TEXMFCONFIG,$TEXMFVAR,$TEXMFHOME,!!$TEXMFLOCAL,...,!!$TEXMFDIST}`
  (Debian adds `!!$TEXMFDEBIAN`). `TEXMFAUXTREES` is empty by default
  and comes first.
- **Debian** ships no `texlive.tlpdb`; its `tlmgr` only works in user
  mode. Its packages are snapshots of tlnet (TL2025 here is
  `2025.20260124`, between the TL2025 release and tlnet-final).
  `release-texlive.txt` is present, which is how `retex --version`
  already reads the year.
- **retex today**: `retex-kpath` reproduces kpathsea from `texmf.cnf`
  and `ls-R`, with parsed databases cached in `<cache>/kpse`.
  `<cache>` is `RETEX_CACHE` or `$XDG_CACHE_HOME/retex/<version>`.
  `lualatex.fmt` is rebuilt when `format_key` (path, size and mtime of
  `latex.ltx`, `expl3.ltx`, `language.dat`, `lualatex.ini`) changes. A
  missing `.sty` prints a hint naming `tlmgr search --global --file`.
  The browser version serves a 185 MB subset tree from the site, because
  CTAN mirrors send no CORS headers.
- **MiKTeX** installs missing packages on the fly and asks first by
  default, with a checkbox to stop asking. **Tectonic** downloads files
  on demand from one prebuilt bundle per format version, served from a
  single relay host; its documented weak points are the dependence on
  that host and bundles that follow TeX Live slowly.

## 2. Where packages come from

**Recommendation: TeX Live's own repositories, nothing else by
default.** The current year from tlnet through the `mirrors.ctan.org`
redirector; past years from `historic/.../<year>/tlnet-final/`. The
repository is configurable (`packages.repository`, `RETEX_REPOSITORY`)
and may be any URL or local directory with the tlnet layout: a private
rsync mirror, a CI cache, or a mounted TeX Live ISO (it has the same
`archive/` and `tlpkg/` layout).

Alternatives considered:

- *CTAN package sources* (`.dtx`/`.ins`): would need running docstrip
  and sometimes more; layout and versions differ from TeX Live. Rejected.
- *A retex-maintained bundle* (Tectonic's approach): one artefact per
  retex release, simple to pin, but retex then hosts gigabytes, becomes
  a single point of failure, and lags TeX Live. Rejected for native use;
  kept only for the browser (section 9).
- *Daily snapshots from texlive.info*: useful for reproducing an old
  state of the current year, but third-party. Supported as an
  explicitly configured fallback source for locked revisions, not used
  by default.

**Integrity.** On each tlpdb fetch: verify `texlive.tlpdb.sha512.asc`
against the TeX Live public key embedded in retex (the key is published
in `tlpkg/gpg/` of every installation; rotation is rare and would ship
with a retex release), then the tlpdb against the `.sha512`. Each
archive is checked against its `containerchecksum` before unpacking.
This chain makes the mirror untrusted, as with tlmgr. If the OpenPGP
dependency is refused (open question 2), the fallback is to fetch the
`.sha512` from the primary TUG host over HTTPS and only the archives
from mirrors; weaker, but still not trusting arbitrary mirrors.

**Mirror pinning.** `mirrors.ctan.org` answers each request with a
redirect (307) to a mirror chosen at random, and mirrors synchronise at
different times. Two requests through it may therefore reach mirrors at
different states, so that a `.sha512` and its `.sha512.asc`, or the
tlpdb and an archive, do not belong together. retex resolves the
redirector once: the first request of a repository is sent without
following redirects, the `Location` it receives minus the requested
relative path (`tlpkg/texlive.tlpdb.sha512`) is the repository's base
on that mirror, and the later requests of the process (signature,
tlpdb, archives, bundle containers) go there directly. The tree keeps
the redirector's address in `tlpdb/repository`, not the mirror's, so a
later run resolves it again. A configured repository that does not
redirect, and a local directory, are used as before; a configured one
that does redirect is pinned in the same way.

**Retries.** A request is tried again up to 3 times, after 0.5, 1 and
2 s, on a timeout, a failed connection to a mirror, a server error
(5xx) or a body cut short; before each retry the pinned mirror is
dropped, so that the redirector names another one. The same holds for
data that fails its check: a signature that does not match the
`.sha512` (all three tlpdb files are fetched again), a tlpdb whose
checksum is not the signed one, and an archive or bundle container
whose checksum is not the tlpdb's. A local repository is not retried.
Two failures are not retried: a 404 (the historic fallback for a year
missing from tlnet works as before), and a repository whose own name or
server cannot be reached (no network; retrying would only delay the
pause of section 8). When all attempts fail, the message names the
mirror of the last one and the number of attempts:
`.../archive/amsmath.tar.xz: timeout: receive response (from the mirror
https://ctan.example.org/systems/texlive/tlnet, the last of 4 attempts)`.

A container that a `--locked` bundle build needs at a revision the
tlpdb no longer has is not a mirror inconsistency: tlnet keeps only the
latest revision of each package. The build compares the lock's
revisions and container checksums with the tlpdb before it fetches any
container and fails at once, naming each package that differs (`lock
r123, repository r130`), unless the directory of kept containers
(`--containers`) has the locked one (`docs/design/bundles.md`).

**Politeness.** The tlpdb is fetched at most once a day per year, and
only when needed (an index miss, see 3, or an explicit update). Archives
are fetched once and kept.

## 3. Detecting a miss and mapping it to a package

The index of files that are not installed is built from the tlpdb as a
**virtual tree**: an `ls-R`-like database whose entries are the
runfiles of every package, each tagged with its package name. It is
consulted by `retex-kpath` exactly like a real `ls-R`, after every real
path element has failed, with the same search path (`TEXINPUTS.lualatex`,
`OPENTYPEFONTS`, `LUAINPUTS`, `BSTINPUTS`...) mapped onto it. This
gives the right answer for free in the cases that matter:

- A `\input{t-tikz}` does not fetch pgf for its ConTeXt file, because
  `tex/context/` is not in the LaTeX search path.
- Duplicate basenames (580 in TL2026) resolve as kpathsea would in a
  full installation.
- Names that no package holds (`.aux`, the document's own files, most
  `\IfFileExists` probes) cost one hash lookup and never touch the
  network.

On a hit, the package is installed (section 4) and the lookup returns
the real path, within the same lookup call. TeX never sees a miss, so
no rerun is needed and LaTeX's missing-file error path is not involved.
This works from every caller of `find_file`: `\input`, `\openin`, Lua's
`kpse.find_file`, the font loader (TFM, OTF, PFB, enc, map, vf),
BibTeX styles, makeindex styles, and the format build.

**Probes.** `\IfFileExists` and Lua probes look up files that a
document may not need (a `.cfg`, an optional package). With this design
a probe of a name that exists in TeX Live fetches it. That is the
intended semantics: retex then behaves as lualatex on a scheme-full
installation of that year, which is well defined and reproducible. The
cost is some extra downloads. A per-run size limit (default 200 MB)
stops runaway cases and reports what was skipped.

**Dependencies.** Lazy: `depend` lines are not followed. Each file is
fetched when it is looked up. Eager fetching of dependencies would
download a lot (most packages depend on large ones) and is not needed
for correctness, since every runfile is reachable through the index.
`depend` is used only by `retex packages install --deps` and for the
bootstrap set.

**Font names.** `\setmainfont{TeX Gyre Pagella}` is a name lookup, not
a file lookup, and the tlpdb has no font names. retex matches the name
against the tlpdb's OpenType and TrueType files under `fonts/opentype/`
and `fonts/truetype/` (`Index::font_package`): a file matches when its
name, without spaces, dashes and case, is the family's alone
(`DejaVuSansMono.ttf`) or followed by style words
(`texgyrepagella-regular.otf`, `FiraSans-LightItalic.otf`); of the
packages with matches, the one with the most. After a pass in which
fontspec reported a family it could not find, the driver downloads
the package of a matching file, forgets the process's font name
database and starts the build again (once per package and build).
Checked on TeX Live 2026 with the families of the browser demo and
others (TeX Gyre, DejaVu, Fira, Libertinus, Inconsolata, Noto, EB
Garamond, STIX Two, XITS). Families whose files are named otherwise
(Latin Modern's `lmroman10-regular.otf`, Linux Libertine's
`LinLibertine_R.otf`) are not found; a family-to-file index per year,
read from the fonts' `name` tables by a CI job, would cover them.

**Lookup cost.** The index is loaded only on the first miss of a run,
from a compact binary form cached next to the tree (the same
serialization as the `kpse` databases). Parsing 184 000 entries should
stay in the low milliseconds; to measure.

## 4. Where downloaded files go

Packages are not tied to a retex version, so they live beside the
version directories, not inside them:

```
<cache-root>/texlive/2026/
  tlpdb/texlive.tlpdb.xz  .sha512  .asc  fetched-at
  index.bin               virtual tree built from the tlpdb
  texmf-dist/...          unpacked runfiles (RELOC/ -> texmf-dist/)
  texmf-var/              generated files (below), ls-R
  installed.tsv           package, revision, checksum, installed, last used
  lock                    advisory file lock
<cache-root>/<retex-version>/fmt/<tree-key>/lualatex.fmt
```

`<cache-root>` is the platform cache directory without the version
(`~/.cache/retex`; with `RETEX_CACHE` set, a `texlive/` directory
inside it). Packages can always be fetched again, so a cache
directory is correct; if locked revisions of the current year should
survive a cache wipe, a data directory would be better (open question 4).

**Installation is atomic.** Under the file lock: download to a temporary
file in the tree, verify, unpack into a temporary directory on the same
file system, rename the files into place, append to `installed.tsv`,
update `ls-R`. Two retex processes (an editor and `--watch`, parallel CI
jobs) wait on the lock instead of racing. Only runfiles are unpacked:
never `bin/`, never architecture-specific packages, so nothing
executable arrives except TeX and Lua code.

**Generated files.** retex generates them itself from the tlpdb of the
year, not from what is installed: `language.dat`, `language.def` and
`language.dat.lua` from all `AddHyphen` lines, and the font map from all
`addMap`/`addMixedMap` lines. Generating from the full tlpdb makes them
independent of the order in which packages arrived (so the format does
not change as packages are added), and a pattern or map file referenced
there is fetched on demand like any other file. pdfTeX's format, which
loads every listed language when it is built, is made from a copy with
only the languages of installed packages (`docs/design/bundles.md`,
"Hyphenation patterns per language"). `AddFormat` lines are
ignored (retex builds its own formats); `postaction` lines (shortcuts,
file associations) are ignored.

**Precedence.** Two modes, chosen per run:

- *Top-up* (a system TeX Live of the selected year exists): the retex
  tree is searched **after** the whole system search path. It can never
  shadow a system file, a TEXMFHOME file or a document file. Once the
  user installs the package through tlmgr or apt, the system copy wins
  automatically, and `retex packages prune` can drop the retex copy.
  The system's `pdftex.map` does not list the map files of downloaded
  packages, so the retex tree has a `pdftex.map` of its own, written
  from their `addMap` and `addMixedMap` lines after each install (and
  again when `installed.tsv` is newer than it); a Type 1 font without a
  line in the system map takes its line from there, as beside a bundle.
- *Own tree* (no system TeX Live, or `--tl`/`RETEX_TL` selecting a year
  other than the installed one): the retex tree is the only
  TeX Live tree. `texmf.cnf` comes from the year's `kpathsea` package,
  with `SELFAUTO*` pointing into the retex tree (`retex-kpath` already
  takes `selfautoloc`). TEXMFHOME is still searched first, as users
  expect; a TEXMFHOME holding kernel files (`latex.ltx`, `expl3.sty`)
  gets a warning.

Never mixing years in one run is the rule that avoids version skew: a
package from TL2026 can require a kernel newer than TL2025's
(`\NeedsTeXFormat{LaTeX2e}[2026-06-01]`, or simply new l3 functions). In
top-up mode the download year is always the system's year, from its
`release-texlive.txt`. Within a year, a Debian snapshot and tlnet-final
differ by weeks, with the same LaTeX kernel release; the risk is small.
As a guard, when a fetched `.sty`/`.cls` declares a `\NeedsTeXFormat`
date newer than the format's `\fmtversion`, retex warns and names both.

When the system has its own `texlive.tlpdb` (a TUG installation,
MacTeX, BasicTeX), retex reads it: packages it lists are never
downloaded, and its `release` gives the year.

**Within-year consistency.** All packages of a tree come from one tlpdb
state, recorded in the tree (its SHA-512). When the tlpdb is refreshed
(explicit `retex packages update`, or a miss on a name absent from the
cached index, which may be a package added since), installed packages
whose revision changed are updated in the same locked operation, so a
new pgf never meets an old l3kernel. For a frozen year this never
happens after the first fetch.

**The format.** The tree key in the format path is the tree's identity
(system root, or `texlive/<year>`) and `format_key` stays as it is: it
hashes the files that went into the format, wherever they are. In
own-tree mode, the first run fetches the bootstrap set, then builds the
format as today. In top-up mode the format comes from system files and
downloads do not affect it, with one exception: hyphenation of a
language the system lacks (open question 6).

**Font databases.** The luaotfload-style name database (retex-font's
`NameDatabase`) gets the retex tree's font directories as one more
source, and is updated incrementally when a font package is installed
(add the new files) instead of being rebuilt.

## 5. Selecting a TeX Live year

Decided by the maintainer (2026-11-02). The year is chosen once per run,
first match wins:

1. **`--tl=YEAR`** on the command line (`retex --tl=2026 paper.tex`),
   or `RETEX_TL=YEAR` in the environment for programs that run retex
   without passing it flags (editors, latexmk, the language server, CI
   wrappers). The flag wins over the variable. The Rust and Python APIs
   take the same value as an option.
2. **The installed TeX Live's year**: retex reads `release-texlive.txt`
   in the root of the TeX Live it already uses (`TEXMFROOT`, the tree
   `retex-kpath` finds, not a fixed path). Ubuntu 26.04's `texlive-base`
   ships `/usr/share/texlive/release-texlive.txt` ("TeX Live
   (https://tug.org/texlive) version 2025"); a TUG installation has it
   in `<root>/<year>/`. If a TeX tree exists but the file does not
   (a distribution that leaves it out, a hand-made tree), the year comes
   from the LaTeX kernel's release date in that tree's `latex.ltx`.
3. **The built-in default**: a constant in retex's source, currently
   2026, used when no TeX Live is installed. It is bumped when a new TeX
   Live is released (a RELEASING.md item).

What follows from the year:

| situation | year | tree |
|---|---|---|
| `--tl=2026` on a TL2025 system | 2026 | own TL2026 tree (asked for explicitly) |
| `--tl=2025` on a TL2025 system | 2025 | system tree, top-up from 2025's `tlnet-final` |
| no flag, `release-texlive.txt` says 2025 | 2025 | system tree, top-up |
| no flag, no TeX Live installed | 2026 (default) | own tree |

retex therefore never duplicates what the system already has unless the
user asks for another year. A system year older than the oldest year the
retex release supports (Debian 12 ships TL2022) is used anyway, with a
warning that names it and suggests `--tl=<default>`; retex does not
switch to its own tree silently, as that would start a download the user
did not ask for.

There are no magic comments, project files or user configuration for the
year. A document that must build with a given year says so in its build
script or CI configuration (`--tl=2025`).

**Saying which TeX Live is used, and why.** A wrong year explains many
failures, so retex states it plainly:

- `retex --version` names the year, the tree and the reason:
  ```
  retex 1.8.0 (LuaTeX 1.22 compatible)
  TeX Live 2025: /usr/share/texlive (from /usr/share/texlive/release-texlive.txt)
  packages downloaded for TeX Live 2025: ~/.cache/retex/texlive/2025 (12 packages, 3.4 MB)
  ```
  with the reason one of: `from --tl`, `from RETEX_TL`, `from
  <path>/release-texlive.txt`, `from the LaTeX kernel of <path>
  (no release-texlive.txt)`, `no TeX Live installed` (followed by
  `: retex's own tree` in own-tree mode, as is any reason there).
- `--verbose` prints the same lines at the start of every build, with
  the mode (top-up or own tree), the repository downloads come from
  (`historic/2025/tlnet-final`, or tlnet for the current year), and
  whether downloads are on (off with `--offline`).
- The log file's header and the JSON messages (`--message-format=json`)
  carry the year, the tree and the reason, so a bug report shows them
  without being asked.
- A warning, once per run and also without `--verbose`, when the choice
  is unusual: a system year retex does not support, a `--tl` year that
  differs from the installed TeX Live ("using an own TL2026 tree; the
  installed TeX Live 2025 is ignored"), or a year taken from the kernel
  date because `release-texlive.txt` is missing.

A year is fetched from tlnet while it is the current one (the tlpdb's
`release` equals the year) and from `tlnet-final` afterwards. Between
TeX Live's freeze and the end of the year (and in the pretest period)
retex keeps using the year's tlnet until `tlnet-final` exists.

Trees of different years coexist under `texlive/<year>/`. Nothing is
shared between years, even identical files; hard links could deduplicate
later if disk use matters.

## 6. System package managers

retex never writes into system trees, TEXMFLOCAL or TEXMFHOME, and
never calls `sudo`, `apt`, `tlmgr` or `mpm`. What it does is say what
the user could install instead, because a system install is shared,
updated by the distribution and works with other engines:

- **Debian/Ubuntu**: map the TL package to its collection (from the
  tlpdb's `collection-*` `depend` lines), then to Debian's binary
  package, which is mostly `texlive-<collection suffix>` with a small
  exception table (`collection-basic` to `texlive-base`,
  `collection-latex` to `texlive-latex-base`, ...). Debian moves some
  packages between binary packages, so the message says "probably" and
  adds `apt-file search <file>`.
- **Fedora**: one RPM per TL package; the message is
  `sudo dnf install 'tex(<file>)'`, which Fedora's TeX packaging provides.
- **Arch**: collection-named packages (`texlive-latexextra`, ...), mapped
  as for Debian.
- **TUG TeX Live, MacTeX, BasicTeX**: `tlmgr install <package>` (with
  `sudo` when the tree is not writable by the user).
- **MiKTeX**: retex does not use MiKTeX's trees today (no `texmf.cnf`).
  On Windows with MiKTeX, retex runs in own-tree mode; the message can
  mention `miktex packages install <package>` (open question 7).

On a terminal, with a distribution's TeX Live (Debian, Fedora, Arch),
the question for a missing package names this command first, and Enter
declines retex's own download ("or download it for retex only?
(Enter: no)"); builds that cannot ask still download.

The distribution is identified from the TL root (`/usr/share/texlive`
means a distribution package) and `/etc/os-release` (`ID`, `ID_LIKE`).

**Security.** Only packages listed in a verified tlpdb are fetched, by
name; a document can choose the year but not the repository, which
comes only from the user's configuration or environment. TeX Live
accepts only free software, and the downloaded code is what a
scheme-full installation would hold, so `-shell-escape` and the
restricted shell-escape list mean what they mean on a full system.
One new property: a document can make retex fetch any TL package, which
a mirror operator can observe. In the sandboxed mode (manual chapter
"sandbox"), downloads should be off unless enabled explicitly.

**Proxies and air gaps.** HTTPS through `HTTPS_PROXY`/`NO_PROXY`, with
the platform's certificate store (corporate interception CAs) in
addition to the built-in roots. Air-gapped machines point
`packages.repository` at a local mirror or the ISO, or copy a populated
`texlive/<year>/` directory, which is self-contained.

## 7. Reproducibility and the lockfile

Three levels:

- **A past year** (`tlnet-final`) is frozen; selecting the year
  (`--tl=2025`) is enough. This is the recommended pin for documents that must build the
  same in five years.
- **The current year** moves daily. `retex packages lock` writes
  `retex.lock` next to the document: the year, the tlpdb SHA-512, and
  for each package retex installed for this document its revision and
  container checksum. With `--locked`, retex installs exactly these:
  from the local tree if present, from tlnet if the revision is still
  current, else from a configured snapshot source
  (`<snapshot>/YYYY/MM/DD/tlnet/archive/<pkg>.r<rev>.tar.xz`), else it
  fails naming the package and revision.
- **With a system tree**, the lock cannot describe the system's files.
  It records the system year and LaTeX kernel date as information, and
  `--locked` warns when they differ. Full reproducibility needs
  own-tree mode, with a `--tl` year other than the system's or no
  system TeX Live.

Which packages a document uses is known from the recorder data retex
already collects (`-recorder`), so `lock` needs no extra bookkeeping.

## 8. When to download, and the user interface

**Default: on, with a notice** (revised below: `ask`). When a file is missing and present in
the index, retex downloads it and says so on stderr, like cargo
fetching crates:

```
fetching pgf (TeX Live 2025, 0.7 MB) for tikz.sty
```

The first download ever on a machine adds one paragraph saying where
packages come from, where they go, and how to turn this off. In top-up
mode the message also gives the system command (section 6).

Alternatives considered: *opt-in* (nothing works out of the box for
`cargo install retex` or `pip install retex`, the main audiences of
own-tree mode); *a prompt per package*, as MiKTeX does (it blocks
editors, CI, the library and the multi-pass driver, and retex's default
is not to stop at errors).

**Revised (1.8): `ask` is the default.** A build whose stdin and stderr
are terminals asks once before its first download: `yes` and `no` hold
for the rest of the run (the passes forked from a preamble snapshot
share the answer through an anonymous shared mapping, and a restarted
`--watch` gets it in `RETEX_DOWNLOAD_ANSWER`); `always` and `never`
also write `packages.download` to the configuration file. Where no one
can answer (no terminal, `--message-format=json`, an `-interaction`
mode other than `errorstopmode`, the compatibility mode, `retex
packages`, the language server, the library, the browser), `ask`
downloads, as the default did before, so that scripts and CI keep
working. `auto`, the old value, reads as `always`.

**Exceptions:**

- `--compat=lualatex` (and running as `lualatex`/`luatex`): first
  planned off, since lualatex does not download and test suites may
  rely on missing files staying missing. Decided otherwise: downloads
  follow `--offline`, `RETEX_OFFLINE` and `packages.download` in both
  modes; a test suite that needs missing files to stay missing sets
  `RETEX_OFFLINE=1`.
- `--offline` / `packages.download = "never"`: misses are errors, with
  the package name and the commands above.
- The language server never downloads on a keystroke; it offers a code
  action "install package X" on an unresolved `\usepackage`.

**Multi-pass and `--watch`.** Downloads happen inside the first pass's
lookups; later passes find the files locally. Preamble snapshots stay
valid because a downloaded file was found, not missed, when the
snapshot was taken. The watcher adds installed files to its watch list
as it does for any file read.

**Subcommand** `retex packages`:

- `list [--year Y]`: installed packages, size, last use, origin;
- `which <file>`: which package holds a file, and whether it is installed
  (system, retex tree, or not);
- `install <pkg|file>... [--deps]`: prefetch (CI warm-up);
- `fetch <doc.tex>`: run the document's preamble offline-first and
  install everything it needs, without typesetting;
- `update [--year Y]`: refresh the tlpdb and update changed packages;
- `lock`, `--locked`: section 7;
- `prune [--unused-for 90d] [--year Y|--all-years]`: remove packages
  not used for a while, shadowed by a system copy, or whole years;
- `du`: disk use per year.

`last used` is updated at most once a day per package, from the
recorder data, to avoid writes on every run. A soft size limit
(`packages.max-size`, default none) only triggers a warning suggesting
`prune`; automatic eviction during a build would surprise users.

**CI.** Cache `<cache-root>/texlive/<year>` keyed on `retex.lock` (or on
the year). With the lock, `retex packages install --locked` warms the
cache in one step.

**JSON messages** gain `package-download` events (package, year, bytes,
reason file) and the `missing-file` diagnostic gains `package` and
`install` suggestions, so editors can show them.

**Library and Python.** The `Retex` builder gets `texlive(year|System)`,
`packages(Download | Offline | Ask(callback))` and a progress callback;
Python gets `texlive=`, `download=` keyword arguments. Downloads go
through the same lock, so parallel compilations in one process or many
are safe. The Python wheel is the case where own-tree mode matters most:
a `pip install` user has no TeX Live.

## 9. The browser version

The browser cannot reach CTAN mirrors (no CORS) and GitLab Pages caps a
site at 1 GB, so the current per-site subset tree remains the default.
The same code should run there: put the package manager in its own crate
with I/O injected (HTTP, file system, lock), compiled to wasm, with the
tlpdb index and font-name index served by the site and archives fetched
from a CORS-enabled mirror of tlnet runfile archives (about 1.7 GB per
year) hosted outside GitLab Pages, unpacked in the worker and stored in
the origin private file system, per year. The site's subset tree then
becomes a prefetch list rather than the whole universe. Hosting is open
question 5.

In 2.5.0 (TeXCraft's R14), the module is built with `download` and
runs the native code of sections 3 and 4: its repository is a directory,
`RETEX_REPOSITORY`, that the host serves by fetching each file the
module opens from a mirror, and the module checks, unpacks and installs
as natively. Without `RETEX_REPOSITORY` it downloads nothing. The
interface for hosts is in `docs/design/embedding.md` ("API changes
in 2.5.0"); the site does not serve such a directory yet.

## 10. Phased plan

1. **Index and messages.** Fetch and verify the tlpdb (or read an
   installed one), build the virtual-tree index, and replace the
   `tlmgr search` hint with "`tikz.sty` is in TeX Live package `pgf`
   (Debian: probably `texlive-pictures`)". No installation yet. Small,
   immediately useful, and it exercises the HTTP, xz, signature and
   index code.
2. **Top-up mode.** Install on miss into `texlive/<system year>/`,
   searched after the system tree; locking, atomic installs,
   `--offline`, `retex packages list/which/install/prune`, compat-mode
   default off. Native only.
3. **Own-tree mode.** Bootstrap set, generated files (`language.dat*`,
   map), `texmf.cnf` from `kpathsea`, formats per tree, `--tl` and
   `RETEX_TL`, several years side by side; the year, tree and reason in
   `--version`, `--verbose`, the log header and the JSON messages (this
   reporting comes with phase 2 for the system year). Test: the gate samples raster-identical in own-tree mode
   against the system TL of the same year. Done except the gate
   comparison (see the status at the top).
4. **Fonts and reproducibility.** The per-year font-name index (CI job,
   published artefact), `lock`/`--locked`, snapshot source, CI
   documentation in the manual.
5. **Browser.** The shared crate in wasm, the archive host.
6. **Polish.** Distribution mapping tables, MiKTeX, `ask` mode, the LSP
   code action.

## 11. Risks

- **New dependencies**: an HTTPS client (with rustls), xz and tar
  decoding, SHA-512, OpenPGP verification. All must fit the "only
  well-established crates" policy and MSRV 1.88; pure-Rust options are
  preferable for the Windows/macOS cross builds and wasm. Behind a cargo
  feature, on by default in the CLI and the Python wheel.
- **Generated files**: hyphenation and font maps are the place where an
  own tree could differ from a tlmgr-made one. The gate comparison in
  phase 3 is meant to catch this.
- **Load on TeX Live's infrastructure**: many retex users without a TeX
  Live would all fetch through CTAN mirrors. Daily tlpdb caching and
  lazy fetching keep this close to what tlmgr users already cause; the
  project should tell the TeX Live team before phase 3 ships.
- **Probes** may fetch more than a document needs. The size limit and
  the `fetching ... for <file>` message make it visible; measure on the
  corpus.
- **Current-year reproducibility** depends on a third-party snapshot
  service or on the user's cache.
- **Format churn** if the generated files change with each tlpdb refresh
  of the current year (new `AddHyphen` lines): rare, and only a format
  rebuild.

## 12. Open questions for the maintainer

1. Default on even when a system TeX Live exists (proposed), or on only
   in own-tree mode, with top-up as opt-in?
2. Accept an OpenPGP crate for the tlpdb signature, or rely on HTTPS to
   the primary TUG host for the `.sha512`?
3. Use texlive.info's daily snapshots for locked current-year revisions,
   or tell users that exact current-year pins live only in their cache?
4. Cache directory (re-downloadable, may be wiped) or data directory
   (survives cache cleaners) for the trees?
5. Where to host a CORS-enabled archive mirror for the browser, and
   whether it is worth ~1.7 GB per year.
6. Top-up mode and hyphenation: when a document needs patterns for a
   language the system's `language.dat.lua` lacks, should retex add the
   language from its own tree (changing the system-built format's
   behaviour), or only report it?
7. MiKTeX on Windows: support its trees in `retex-kpath` and suggest
   `miktex packages install`, or always use own-tree mode there?
8. Should a user be able to override a system file with a newer retex
   copy (a front tree through `TEXMFAUXTREES`) for a package with a bug
   in the distribution's version? Proposed: not in the first phases.
9. Which years a retex release supports in own-tree mode (2025 and 2026
   today), and what `--tl` does with a year the release has dropped.
