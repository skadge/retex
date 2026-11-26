# Licensing of retex-data

The crate's own files (`build.rs`, `src/`, `Cargo.toml`, the list
`core.txt`, its documents in `core/` and this text) are under CC0-1.0,
as retex.

The archive `retex-core-YEAR.tar.xz` holds unmodified files of TeX Live
packages. Each keeps the licence its package has in TeX Live:

- the LaTeX Project Public License (1.3c, 1.3 and 1.2) for most macro
  packages;
- the GNU General Public License (version 2 for luaotfload and lualibs,
  version 3 for preview, either for pdftex, mptopdf and fontname), whose
  packages' source containers are in the archive's `sources/`;
- the GNU Lesser General Public License 2.1 (kpathsea's `texmf.cnf`);
- the SIL Open Font License 1.1 (the AMS fonts);
- the GUST Font License (Latin Modern);
- Knuth's terms (Computer Modern, plain TeX's files, BibTeX's styles);
- public domain (graphics-cfg, tex-ini-files), and the terms in the
  file headers of hyphen-base, hyphen-english and latexconfig, which
  have no catalogue entry;
- Unicode's licence for the data of unicode-data.

The archive's `MANIFEST.toml` gives each package's licence identifiers
and the licence files that apply to it, which are in its `LICENSES/`
directory. Of `lm` (Latin Modern), the archive leaves out the Type 1
fonts and the TFM and AFM metrics; the complete package is in TeX Live's
repository, which the manifest names.
