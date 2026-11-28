Where a build's TeX Live comes from: the installed TeX Live, a bundle
of TeX Live packages, downloads, and the choice of the year.

# The choice

The first build of a process chooses its TeX Live, as the `retex`
program does at its start, from these sources in this order:

1. [`Retex::texlive`], else `RETEX_TL`, else `texlive.year` in retex's
   configuration file: a year asked for;
2. the TeX Live that kpathsea finds (`kpsewhich` on the `PATH`, the
   usual places), with its year from `release-texlive.txt`;
3. a bundle of TeX Live packages: an archive `retex-NAME-YEAR.tar.xz`
   or its extracted tree, from [`Retex::bundle`], `RETEX_BUNDLE`, the
   archive compiled in with the cargo feature `bundled`, the
   executable's directory (or `../share/retex/` beside it), or
   `/usr/share/retex/texlive-YEAR/`.

| installed | bundle | the build's TeX Live |
|---|---|---|
| TeX Live of year Y | of year Y | the installed one, then the bundle, then downloads |
| TeX Live of year Y | of another year | the installed one, then downloads (the bundle is not used) |
| none | of year B | the bundle (year B), then downloads |
| none, or another year than the one asked for | of the year asked for | the bundle, then downloads |
| none | none | retex's own tree, made from downloads |

An archive is extracted once, into `bundle/<checksum>/` of retex's
cache (about 1.5 s for the bundle `core`), and its format is built
once from it; [`Retex::prepare`] does both before the first build.
`RETEX_BUNDLE=none` turns bundles off.

The choice is the process's: kpathsea's tree is set for the whole
process. A later build with another [`Retex::texlive`],
[`Retex::downloads`] or [`Retex::bundle`] fails with
[`Error::InvalidArgument`]; a host that needs two years runs builds in
[`Worker`](crate::Worker) processes, one per year.

```no_run
let tex = retex::Retex::new()
    .bundle("/opt/retex/retex-core-2026.tar.xz")
    .downloads(retex::Downloads::Never);
let doc = tex.compile(r"\documentclass{article}\begin{document}Hi\end{document}")?;
std::fs::write("hi.pdf", doc.pdf())?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

# Downloads

With the cargo feature `download` (on by default), a file that the
tree lacks is looked up in the year's TeX Live package database and
its package installed into `texlive/<year>/` of the cache, searched
after the other trees. [`Retex::downloads`] takes a [`Downloads`]:

* [`Downloads::Settings`](crate::Downloads::Settings), the default:
  as `packages.download` and `RETEX_OFFLINE` say; a library build
  never asks, so the default setting, `ask`, downloads;
* [`Downloads::Always`](crate::Downloads::Always): downloads, whatever
  the settings;
* [`Downloads::Never`](crate::Downloads::Never): never, as `--offline`.

A build that lacks a file which a bundle leaves out (the bundle `core`
has Latin Modern's OpenType fonts, not its Type 1 fonts) names the
package in its diagnostic; with downloads on, the package is
downloaded and the build goes on.

# The bundled feature

`retex = { version = "…", features = ["bundled"] }` compiles the
bundle `core` (the crate `retex-data`, about 9.5 MB) into the program,
so that documents within its packages typeset with no TeX Live and no
network: the article class with the AMS packages, graphics, xcolor,
hyperref, babel's English, TikZ, standalone, preview, fontspec and
unicode-math with Latin Modern. The archive's `MANIFEST.toml` lists its
packages and their licences.

[`Retex::texlive`]: crate::Retex::texlive
[`Retex::prepare`]: crate::Retex::prepare
[`Retex::downloads`]: crate::Retex::downloads
[`Retex::bundle`]: crate::Retex::bundle
[`Error::InvalidArgument`]: crate::Error::InvalidArgument
[`Downloads`]: crate::Downloads
