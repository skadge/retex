# Licensing of retex-data

The crate's own files (`build.rs`, `src/`, `Cargo.toml`, the list
`core.txt`, its documents in `core/` and this text) are under CC0-1.0,
as retex.

The archive `retex-core-YEAR.tar.xz` holds unmodified files of TeX Live
packages. Each keeps the licence its package has in TeX Live:

- the LaTeX Project Public License (1.3c, 1.3 and 1.2) for most macro
  packages;
- the GNU General Public License (version 2 for luaotfload, version 3
  for preview, either for pdftex and mptopdf; pgf is under version 2
  and the LPPL). The source containers of luaotfload and preview are in
  the archive's `sources/`; the files of the others are their own
  source;
- the GNU Lesser General Public License 2.1 (kpathsea's `texmf.cnf`, and
  algorithms, whose source container is in `sources/`);
- the first LaTeX Project Public License or any later version (float and
  natbib, whose files may not be distributed without their source: their
  source containers are in `sources/`);
- the terms in its header (ulem), in `LICENSES/ulem.txt`;
- the SIL Open Font License 1.1 (the AMS fonts);
- the GUST Font License (Latin Modern);
- Knuth's terms (Computer Modern, plain TeX's files, BibTeX's styles);
- the MIT licence (enumitem, titlesec);
- public domain (graphics-cfg, placeins, tex-ini-files);
- Unicode's licence for the data of unicode-data.

TeX Live's database had no licence for babel and changepage when the
archive was made; they are under the LaTeX Project Public License 1.3 and
1.3c, as their files state. It gives none for three packages, hyphen-base,
hyphen-english and latexconfig. Their files are recorded one by one,
from the terms in their headers:

- latexconfig, and `language.us` and `language.dat` of hyphen-base:
  public domain;
- `hyphen.tex`: Knuth's terms; `hypht1.tex`: the LaTeX Project Public
  License;
- the British English patterns: the MIT licence; the American English
  patterns and the loaders of both: the permissions quoted in
  `LICENSES/Hyphenation.txt`.

Six files of hyphen-base state no terms: `language.def`,
`language.us.def`, `language.dat.lua`, `language.us.lua`,
`dumyhyph.tex` and `zerohyph.tex`. They are recorded as public domain on
the answer of Karl Berry, for TeX Live, that in his view nothing in them can be
copyrighted and that TeX Live will add statements to them
(<https://tug.org/pipermail/tex-live/2027-January/052906.html>,
quoted in `LICENSES/Public-Domain.txt`). The copies of `language.dat`,
`language.def` and `language.dat.lua` in `texmf-var/`, to which
`retex bundle` adds TeX Live's list of languages, are recorded as the
files they start with.

The archive's `MANIFEST.toml` gives each package's licence identifiers
and the licence files that apply to it, which are in its `LICENSES/`
directory, and in its `[[files]]` tables the licence of the files of the
five packages above. Of `lm` (Latin Modern), the archive leaves out the Type 1
fonts and the TFM and AFM metrics; the complete package is in TeX Live's
repository, which the manifest names.
