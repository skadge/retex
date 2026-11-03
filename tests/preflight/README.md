# Preflight ground truth

What a printer's preflight says about PDFs made by retex: small documents
(`cases/`), each with one kind of problem a press cares about, checked by
a commercial preflight tool with its PDF/X, GWG 2022 and prepress
profiles. The reports are
the ground truth retex's own PDF/X checks and messages are measured
against.

- `cases/NAME.tex`: the documents; the first line says what is wrong
  with each. `control-*` are documents a printer should accept as they
  are (once they are PDF/X).
- `results/NAME.json`: for each case, built three ways by retex (the plain
  PDF, `-output-format=pdf-x1a`, `-output-format=pdf-x4`), what retex said
  and, for each profile, the checks that fired: the check, its severity,
  the number of hits, their pages and the kinds of objects.
- `checks.json`: the checks, each described in our own words. The tool's
  rules are mapped to them by a local file that is not in the repository
  (`--local`, `tools/preflight/run.py`); nothing the tool writes is kept.
- `SUMMARY.md`: the table of cases and the checks that fired.

The profiles, run in analysis mode (`-a`: profiles with fixups, GWG's,
check the file as it is instead of correcting it first):

| Name | Profile |
|---|---|
| `pdfx-1a`, `pdfx-4` | compliance with PDF/X-1a, PDF/X-4 |
| `gwg-sheet-cmyk`, `gwg-sheet-cmyk-rgb` | GWG 2022: sheet-fed offset in CMYK, in CMYK and RGB |
| `gwg-digital` | GWG 2022: digital print |
| `printing-problems`, `font-problems`, `rich-black`, `hairlines`, `overprint-problems`, `spot-colors`, `non-embedded-fonts` | prepress analyses: printing, fonts, rich black, hairlines, overprint, spot colours, font embedding |

`tools/preflight/run.py` builds the cases (the pictures they include are
made by ImageMagick) and runs the profiles; it needs the preflight tool's
command-line program (`--tool` or `$PREFLIGHT_TOOL`) and its profiles
(`--profiles` or `$PREFLIGHT_PROFILES`), and the local file of the tool's
names (`--local` or `$PREFLIGHT_LOCAL`). The tool is used as a black box:
its profiles are run and their reports read, nothing more.
