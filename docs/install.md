# Installing retex

retex needs an installed **TeX Live 2025** (or 2026) tree: it reads the
LaTeX macro files and fonts from it, and the environment variables and
`texmf.cnf` settings that kpathsea and LuaTeX use (`TEXINPUTS`,
`TEXFONTS`, `openout_any`, `shell_escape`, …).

## Release programs

Each release on GitLab has programs for Linux (x86_64, glibc 2.28 or
later), Windows (x86_64) and macOS (Apple silicon and Intel), built by
`.gitlab-ci.yml`:

* [Linux x86_64](https://gitlab.com/severin-lemaignan/retex/-/releases/permalink/latest/downloads/retex-x86_64-linux.tar.gz)
* [Windows x86_64](https://gitlab.com/severin-lemaignan/retex/-/releases/permalink/latest/downloads/retex-x86_64-windows.zip)
* [macOS Apple silicon](https://gitlab.com/severin-lemaignan/retex/-/releases/permalink/latest/downloads/retex-aarch64-macos.tar.gz)
* [macOS Intel](https://gitlab.com/severin-lemaignan/retex/-/releases/permalink/latest/downloads/retex-x86_64-macos.tar.gz)

The macOS programs are not notarized: macOS refuses to start a downloaded
one until its quarantine flag is removed (`xattr -d com.apple.quarantine
retex`).

## From crates.io

```sh
cargo install retex
```

## From the sources

```sh
cargo build --release
```

Requires Rust 1.88 or later. The program is `target/release/retex`.

## Platforms

retex is tested on Linux. **Windows and macOS support is experimental**:
the builds are checked from Linux only (`cargo xtask cross`). Both compile,
pass clippy and link; the Windows build passes the tests and typesets the
samples identically under Wine (except the two that need makeindex, a
Linux program there). Neither has been run on a real Windows or macOS
machine yet: reports of what works and what does not are welcome. On
Windows every pass runs from the start (the preamble snapshot and the
`--watch` page checkpoints need `fork`).
