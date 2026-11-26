# retex-data

TeX Live packages for [retex](https://gitlab.com/severin-lemaignan/retex)
without a TeX Live installation: the archive `retex-core-YEAR.tar.xz` of
retex's bundle `core`. Installed with `pip install retex[bundled]`, it
is passed to retex's builds, which extract it once into retex's cache
and use it when no TeX Live of its year is installed.

The version is the TeX Live year: 2026.0.0, 2026.1.0 for a refresh
within the year. The archive's `MANIFEST.toml` lists its packages and
their licences; see LICENSING.md.
