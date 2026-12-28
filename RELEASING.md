# Releasing retex

The checklist for a release (`X.Y.Z`) or a pre-release (`X.Y.Z-alpha.N`,
`-beta.N`, `-rc.N`). Work on a clean tree, on the release's branch:
`main`, or the branch of an older series (`1.6`) for its releases.
Pushing, tagging for real and publishing happen only once the maintainer
has said so for this release.

## 1. Content

- [ ] **Changelog** (`CHANGELOG.md`): a section `## X.Y.Z (YYYY-MM-DD)`
  (the release job copies exactly this section into the GitLab release).
  It opens with a short paragraph, then a list headed
  `Highlights since X.Y.Z:` (the previous release) that summarises the
  main user-facing changes in a few items, one per feature or fix a
  user would notice; then the changes in detail, user visible first.
  Fold an "Unreleased" section in, if there is one. For a final release,
  the highlights cover its pre-releases too (see the 1.8.0 section).
- [ ] **New features documented in the manual** (`docs/manual/chapters/`):
  every new option in `command-line.tex` (and its exit status, if it
  changes it), new outputs in `outputs.tex`, library and Python API in
  `embedding.tex`, lualatex differences in `lualatex.tex`.
- [ ] **History** (`docs/manual/chapters/history.tex`): an item for a
  final release (pre-releases are named in their release's item) with
  its date and what it adds, in a few lines.
- [ ] **Man page** (`crates/retex-cli/retex.1`): new and changed options,
  their defaults, values and exit status; the `.TH` line's month and
  version. `cargo test -p retex --test options` checks only that every
  option of `--help` appears in it, so read the page (`man -l
  crates/retex-cli/retex.1`).
- [ ] **README**: the Status line's version; Highlights and the
  Python/Rust section if a feature changes them; the links to the
  sample PDFs (`samples/*/*.pdf`, rebuilt with this version if their
  output changed).
- [ ] **Python package** (`crates/retex-python/README.md`, the PyPI page):
  new API, examples still right.
- [ ] **ROADMAP.md**: the version's row (dates of the pre-releases).
- [ ] **The default TeX Live year**: once TeX Live has released a new
  year, `DEFAULT_YEAR` in `crates/retex-texlive/src/year.rs` names it
  (and `OLDEST_SUPPORTED_YEAR` the oldest year still tested), with the
  manual (`command-line.tex`, `--tl`) and the man page (`--tl`).

## 2. Version numbers

- [ ] `Cargo.toml`: `[workspace.package] version` and every
  `retex-* = { path = …, version = … }` of `[workspace.dependencies]`
  (the Python package takes the workspace's version through maturin).
- [ ] `docs/manual/retex-manual.sty`: `\retexversion`.
- [ ] `docs/manual/chapters/installing.tex`: the `retex --version` sample.
- [ ] `crates/retex-cli/retex.1`: `.TH`.
- [ ] `README.md`: Status.
- [ ] `debian/changelog`: an entry `retex (X.Y.Z-1)` (`dch -v X.Y.Z-1`;
  a pre-release has a tilde, `retex (2.0.0~beta.2-1)`),
  whose line is the release's highlights. Without one, the pipeline's
  "deb" job adds a bare entry to the package it builds.
- [ ] A build (`cargo build`), so that `Cargo.lock` takes the new version.
- [ ] `git grep -n 'OLD-VERSION'` finds only the changelog and history.

## 3. Gates

- [ ] `cargo xtask ci --full`: the slow tests, the minimum Rust version
  (1.88), the Python package's tests (needs `maturin` and `uv`).
- [ ] `cargo xtask cross --wine`: Windows and macOS (clippy), the tests
  and the samples under Wine.
- [ ] The gate documents and the samples against lualatex:
  `cargo xtask oracle 'tests/gate/**/*.tex'` and `cargo xtask oracle samples/`
  (CONTRIBUTING.md, *Oracle*); the corpus has no new failures.
- [ ] The Debian source package passes Lintian as in the pipeline's "deb"
  job (`dpkg-buildpackage -S -us -uc -d`, then `lintian`), above all
  after files were added: a tag that is not overridden stops the release.
- [ ] The manual builds with this retex (`retex docs/manual/retex-manual.tex`)
  without errors.

## 4. Commit and tag

- [ ] `git status`: stage everything, **`Cargo.lock` included** (the
  tag's binaries build with `--locked`). Commit "Release X.Y.Z".
- [ ] Annotated tag `X.Y.Z`, without a `v`: `git tag -a X.Y.Z -m "retex X.Y.Z"`.

## 5. Publish (with the maintainer's go-ahead)

- [ ] Push the branch and the tag: `git push origin <branch> X.Y.Z`. The tag
  pipeline builds the four binaries, typesets the manual with the Linux
  one (`manual` job), and creates the GitLab release with the changelog
  section. Watch it finish, and check the release page's downloads (the
  manual's front page shows the version). The pipeline then copies the
  release and its files to https://github.com/skadge/retex
  (`github-release` job).
- [ ] GitLab Pages: the pipeline of the tag publishes the
  browser editor and the manual, as a PDF and in HTML (`cargo xtask wasm
  --site`); check that https://severin-lemaignan.gitlab.io/retex/retex-manual.pdf
  and https://severin-lemaignan.gitlab.io/retex/retex-manual.html show the
  new version.
- [ ] **crates.io**: `cargo publish --workspace --exclude retex-data` (it
  orders the crates itself; retex-data has its own releases, below, and
  its version must be on crates.io before retex's). It refuses a dirty tree. If there is work since the tag, publish
  from a temporary worktree at the tag, with a target directory of its
  own.
- [ ] **PyPI** (main's releases only; the `1.6` series has no Python
  package):
  ```sh
  cd crates/retex-python
  maturin build --release --zig --compatibility manylinux_2_28   # needs zig on PATH
  uv publish ../../target/wheels/retex-*.whl                     # maturin upload is deprecated
  ```
  Empty `target/wheels` first, or older wheels are uploaded too. A
  pre-release's wheel has the Python spelling of its version
  (`1.7.0b2` for `1.7.0-beta.2`).
  Then, in a fresh virtual environment, `pip install retex==X.Y.Z` and
  run an example of `crates/retex-python/examples`.

- [ ] **The browser build** (main's releases): the tag pipeline's `wasm`
  job uploaded `retex-wasm-X.Y.Z.tar.gz` (the release's link "Browser
  build"); download it, `sha256sum -c SHA256SUMS` in it, and check that
  `retex-wasm.json` has the release's version. A change of the host ABI
  (`web/package/ABI.md`: imports, exports, exit codes, variables, the
  accepted arguments) raises its version in the file's title, only in a
  minor or major release, with a CHANGELOG heading "Browser host".
  There is no npm package yet (`docs/design/web-embedding.md`, phase 6).

## The bundle of TeX Live packages (retex-data)

retex-data has its own versions, by TeX Live year (2026.0.0, 2026.1.0
for a refresh, 2027.0.0 for the next year), independent of retex's
(`docs/design/bundles.md`).

- [ ] A refresh: `retex bundle crates/retex-data/core.txt --out DIR`
  (it records the documents in retex's own tree of the year, checks the
  archive by typesetting them with it alone, and writes a new
  `core.lock` only if they all pass), then `cargo xtask bundle-check`
  without an argument: it makes the archive of the lock from tlnet
  (`retex bundle --locked`) and checks that one. An archive made
  `--from installed` is not the lock's and may hold files the lock's
  lacks (the `pdftex` package was missed this way); bundle-check
  refuses it unless `--any-archive` is given. When only the licence
  texts or the manifest change, `retex bundle --relock --containers DIR`
  keeps the locked revisions; DIR has the containers of the last release
  (`.containers/` in the artefacts of its `bundle` job, kept for a
  year). Then the version in
  `crates/retex-data/Cargo.toml`, `crates/retex-data/python/pyproject.toml`
  and retex's dependency (`crates/retex-cli/Cargo.toml`); a new year
  also in `crates/retex-data/python/retex_data/__init__.py` and in the
  optional dependency `bundled` of `crates/retex-python/pyproject.toml`.
- [ ] Tag `retex-data-VERSION` and push it: the `bundle` job makes the
  archive from the lock, checks it, and uploads the archive, its
  `.sha256` and the wheel to the package registry under
  `retex-data/VERSION`.
- [ ] crates.io: from a checkout of the tag, with the job's archive in
  `crates/retex-data/`, `cargo package -p retex-data --list --allow-dirty`
  shows `retex-core-YEAR.tar.xz`; then `cargo publish -p retex-data
  --allow-dirty` (the archive is not in Git, which makes the tree dirty).
- [ ] PyPI: `uv publish` the job's wheel `retex_data-VERSION-py3-none-any.whl`.

## 6. After

- [ ] Fixes for an older series: cherry-pick them onto its branch.
