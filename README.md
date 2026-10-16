# retex

A TeX engine written in Rust, designed as a drop-in replacement for
`lualatex`: the same output (pixel-identical PDFs), at least 10× faster, and
with automatic multi-pass compilation, so you never rerun by hand to get
cross-references right.

**Status:** early development, Milestone 0. See [ROADMAP.md](ROADMAP.md).

## Building

```sh
cargo build --release
```

Requires Rust ≥ 1.93 and an installed TeX Live tree (retex reads the LaTeX
macro files and fonts from it).

## Documentation

* [ROADMAP.md](ROADMAP.md): milestones and status
* [ARCHITECTURE.md](ARCHITECTURE.md): crate layout and design
* [CONTRIBUTING.md](CONTRIBUTING.md): engineering rules, provenance, testing
* [DEPENDENCIES.md](DEPENDENCIES.md): why each external crate is used

## License

CC0-1.0. See [LICENSE](LICENSE).
