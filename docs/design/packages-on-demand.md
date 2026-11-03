# Design: missing packages fetched on demand (P2)

The full design, which settles what these notes leave open (system
installations, TeX Live years, reproducibility, the user interface), is
`docs/design/package-download.md`. Where the two differ, that one holds.

When the document needs a file that is not installed, retex fetches the TeX
Live package that contains it, caches it, and goes on. A plain
`cargo install retex` is then enough to compile most documents.

- **Source**: TeX Live's per-package archives (`<package>.tar.xz` on a CTAN
  mirror's `systems/texlive/tlnet/archive/`), not CTAN's `.dtx` sources.
  The index `texlive.tlpdb` maps every runtime file to its package and
  gives checksums.
- **Version pinning**: one dated TeX Live snapshot (the yearly frozen
  release, or a dated tlnet archive) per retex release. Mixing kernel and
  package versions breaks LaTeX, and pinning keeps output reproducible,
  which pixel-identity needs anyway.
- **Bootstrap**: on first use, a core set (latex-base, l3kernel,
  l3backend, Latin Modern, hyph-utf8, graphics, tools, about 30–50 MB),
  then the format, built and cached as today.
- **On demand**: a failed lookup in `retex-kpath` asks the package index.
  The archive is downloaded, verified against the index's checksum and
  unpacked into `~/.cache/retex/texlive-<year>/`. Then the lookup is retried in
  the same run, so no rerun is needed. Font requests by family name (fontspec)
  need a family-to-file index, generated from TeX Live and shipped with
  retex.
- **Control**: `--offline` (never fetch), `retex fetch <package>`
  (prefetch), and clear errors without network. A system TeX Live, when
  present, keeps precedence, and the two trees are never mixed within one
  document unless asked.
- **Out of scope**: programs that packages call (Pygments for minted,
  Inkscape, gnuplot); BibTeX and biber are already built in.
