#!/usr/bin/env python3
"""Ground truth for PDF/X: a commercial preflight tool's checks of the documents
in tests/preflight/cases, each built three ways by retex (the plain PDF,
-output-format=pdf-x1a, -output-format=pdf-x4).

The tool is a black box here: its profiles are run and their reports
read; nothing of their inside is looked at. Each report is reduced to the
rules that fired (the rule's key, name and explanation, its severity, how
many times, on which pages, on what kind of object, and the conditions
that triggered it), written to tests/preflight/results/CASE.json; the
rules each profile checks go to tests/preflight/rules.json, and a table of
cases and rules to tests/preflight/SUMMARY.md.

    tools/preflight/run.py [--jobs N] [--retex PATH] [--tool PATH]
                           [--profiles DIR] [--work DIR] [CASE...]

--tool (or $PREFLIGHT_TOOL) is the tool's command-line program;
--profiles (or $PREFLIGHT_PROFILES) the directory of its profiles,
by default var/Profiles next to the program.
"""

import argparse
import concurrent.futures as cf
import json
import os
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CASES = ROOT / "tests/preflight/cases"
RESULTS = ROOT / "tests/preflight/results"

# Profiles, by short name: (folder, file).
# The profiles, by short name. Where the tool keeps each, the tool's rule
# keys and its kinds of objects are in a local file (--local or
# $PREFLIGHT_LOCAL, JSON): {"profiles": {NAME: [FOLDER, FILE]}, "rules":
# {TOOL_KEY: CHECK}, "kinds": {TOOL_TYPE: KIND}}, CHECK being a key of
# tests/preflight/checks.json. Nothing the tool writes goes into the
# repository: its rules become checks, described in our own words.
PROFILES = [
    "pdfx-1a", "pdfx-4", "gwg-sheet-cmyk", "gwg-sheet-cmyk-rgb", "gwg-digital",
    "printing-problems", "font-problems", "rich-black", "hairlines",
    "overprint-problems", "spot-colors", "non-embedded-fonts",
]

# The builds of each case and the profiles each is checked with.
BUILDS = {
    "plain": ([], list(PROFILES)),
    "pdf-x1a": (["--output-format=pdf-x1a"], ["pdfx-1a", "gwg-sheet-cmyk"]),
    "pdf-x4": (["--output-format=pdf-x4"], ["pdfx-4", "gwg-sheet-cmyk-rgb"]),
}


def make_assets(d: Path) -> None:
    """The pictures the cases include, made with ImageMagick."""
    d.mkdir(parents=True, exist_ok=True)
    m = lambda *a: subprocess.run(["magick", *a], cwd=d, check=True, capture_output=True)
    m("-size", "300x200", "-seed", "7", "plasma:red-blue", "rgb.png")
    m("rgb.png", "-quality", "90", "rgb.jpg")
    m("rgb.png", "-colorspace", "CMYK", "-quality", "90", "cmyk.jpg")
    m("-size", "200x150", "xc:black", "-colorspace", "CMYK", "-quality", "95", "cmyk400.jpg")
    m("rgb.png", "-colorspace", "Gray", "gray.png")
    m("rgb.png", "-colorspace", "Gray", "-threshold", "50%", "-type", "Bilevel", "bw.png")
    m("rgb.png", "-depth", "16", "PNG48:rgb16.png")
    m("-size", "50x30", "-seed", "3", "plasma:green-yellow", "lowres.png")
    m("-size", "2000x2000", "-seed", "5", "plasma:", "hires.png")
    m("rgb.png", "rgb.jp2")
    m("-size", "300x200", "xc:none", "-fill", "rgba(200,30,60,0.6)", "-draw",
      "circle 150,100 150,10", "PNG32:alpha.png")
    adobe = Path("/usr/share/color/icc/colord/AdobeRGB1998.icc")
    if adobe.is_file():
        m("rgb.jpg", "-profile", str(adobe), "adobergb.jpg")
    else:
        shutil.copy(d / "rgb.jpg", d / "adobergb.jpg")
    (d / "shade.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="300" height="120" viewBox="0 0 300 120">'
        '<defs><linearGradient id="g"><stop offset="0" stop-color="#e03030"/>'
        '<stop offset="1" stop-color="#3050e0" stop-opacity="0.2"/></linearGradient></defs>'
        '<rect width="300" height="120" fill="url(#g)"/>'
        '<circle cx="150" cy="60" r="40" fill="#20a040" fill-opacity="0.5"/></svg>'
    )


def build(retex: Path, case: Path, assets: Path, d: Path, args: list) -> dict:
    """Builds `case` in directory `d` with retex `args`: what retex said."""
    if d.exists():
        shutil.rmtree(d)
    d.mkdir(parents=True)
    for a in assets.iterdir():
        shutil.copy(a, d / a.name)
    shutil.copy(case, d / case.name)
    p = subprocess.run(
        [str(retex), "--color=never", *args, case.name],
        cwd=d, capture_output=True, text=True, timeout=600,
        env={**os.environ, "RETEX_CACHE": str(d.parent.parent / "cache")},
    )
    out = p.stdout + p.stderr
    lines = [l for l in out.splitlines() if l.startswith(("error", "warning", "note", "retex:"))]
    return {"status": p.returncode, "messages": lines}


def preflight(opts, profile: str, pdf: Path) -> dict:
    """Runs `profile` on `pdf`: the checks that fired."""
    folder, name = opts.local["profiles"][profile]
    report = pdf.with_name(f"{pdf.stem}.{profile}.xml")
    subprocess.run(
        # `-a`: analyse only; profiles with fixups (GWG's) would otherwise
        # correct the file and check the corrected one.
        [str(opts.tool), "-a", str(opts.profiles / folder / name),
         str(pdf), f"--report=XML,PATH={report}"],
        capture_output=True, timeout=600,
    )
    if not report.is_file():
        return {"error": "no report"}
    root = ET.parse(report).getroot()
    # The report's elements are in the tool's namespace: plain tags here.
    for e in root.iter():
        e.tag = e.tag.rpartition("}")[2]
    keys = {r.get("id"): r.get("custom_id") or r.get("dict_key")
            for r in root.iter("rule") if r.get("dict_key") is not None}
    order = {"Info": 0, "Warning": 1, "Error": 2}
    hits = {}
    for hs in root.iter("hits"):
        key = keys.get(hs.get("rule_id"), hs.get("rule_id"))
        check = opts.local["rules"].get(key)
        if check is None:
            opts.unmapped.add(key)
            check = "unclassified"
        h = hits.setdefault(check, {"severity": hs.get("severity"), "count": 0,
                                    "pages": set(), "kinds": set()})
        if order.get(hs.get("severity"), 0) > order.get(h["severity"], 0):
            h["severity"] = hs.get("severity")
        for hit in hs.iter("hit"):
            h["count"] += 1
            if hit.get("page"):
                h["pages"].add(int(hit.get("page").removeprefix("PAG")))
            if hit.get("type"):
                h["kinds"].add(opts.local["kinds"].get(hit.get("type"), "other"))
    for h in hits.values():
        for k in ("pages", "kinds"):
            h[k] = sorted(h[k])
    return {"hits": hits}


def run_case(case: Path, opts, assets: Path) -> dict:
    name = case.stem
    first = case.read_text().splitlines()[0]
    out = {"case": name, "description": first.removeprefix("% "), "builds": {}}
    for b, (args, profiles) in BUILDS.items():
        d = opts.work / "cases" / name / b
        r = build(opts.retex, case, assets, d, args)
        pdf = d / f"{name}.pdf"
        r["profiles"] = {}
        if pdf.is_file():
            for p in profiles:
                r["profiles"][p] = preflight(opts, p, pdf)
        out["builds"][b] = r
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("cases", nargs="*")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--retex", type=Path, default=Path(
        os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release/retex")
    ap.add_argument("--tool", type=Path, default=os.environ.get("PREFLIGHT_TOOL"))
    ap.add_argument("--profiles", type=Path, default=os.environ.get("PREFLIGHT_PROFILES"))
    ap.add_argument("--local", type=Path, default=os.environ.get("PREFLIGHT_LOCAL"))
    ap.add_argument("--work", type=Path, default=Path(os.environ.get("TMPDIR", "/tmp")) / "retex-preflight")
    opts = ap.parse_args()
    if opts.tool is None:
        sys.exit("run.py: the preflight tool's program is needed: --tool or $PREFLIGHT_TOOL")
    if opts.profiles is None:
        opts.profiles = opts.tool.parent / "var/Profiles"
    if opts.local is None:
        sys.exit("run.py: the tool's names are needed: --local or $PREFLIGHT_LOCAL")
    opts.local = json.loads(opts.local.read_text())
    opts.unmapped = set()
    assets = opts.work / "assets"
    make_assets(assets)
    cases = sorted(CASES.glob("*.tex"))
    if opts.cases:
        cases = [c for c in cases if c.stem in opts.cases]
    RESULTS.mkdir(parents=True, exist_ok=True)
    with cf.ThreadPoolExecutor(opts.jobs) as ex:
        for r in ex.map(lambda c: run_case(c, opts, assets), cases):
            (RESULTS / f"{r['case']}.json").write_text(json.dumps(r, indent=1, ensure_ascii=False) + "\n")
            print(r["case"], file=sys.stderr)
    if opts.unmapped:
        print("run.py: rules without a check (add them to the local file and to checks.json):",
              *sorted(opts.unmapped), sep="\n  ", file=sys.stderr)
    summary()


def summary() -> None:
    """tests/preflight/SUMMARY.md, from the results."""
    rows = []
    for f in sorted(RESULTS.glob("*.json")):
        r = json.loads(f.read_text())
        line = [f"**{r['case']}**", r["description"]]
        for b in BUILDS:
            build = r["builds"].get(b, {})
            cells = []
            for p, rep in build.get("profiles", {}).items():
                for key, h in rep.get("hits", {}).items():
                    sev = (h["severity"] or "")[:1]
                    cells.append(f"{p}: {key} ({sev}{h['count']})")
            failed = build.get("status")
            if failed:
                cells.insert(0, f"retex exit {failed}")
            line.append("<br>".join(cells) if cells else "—")
        rows.append(line)
    out = ["# Preflight results", "",
           "A commercial preflight tool's PDF/X, GWG 2022 and prepress profiles on the cases of `cases/`, built by retex (tools/preflight/run.py).",
           "Each cell lists the checks that fired (`checks.json` describes them), by profile;",
           "severity: E error, W warning, I info; then the number of hits.", "",
           "| Case | What | Plain PDF | pdf-x1a | pdf-x4 |", "|---|---|---|---|---|"]
    out += ["| " + " | ".join(c.replace("|", "\\|") for c in l) + " |" for l in rows]
    (ROOT / "tests/preflight/SUMMARY.md").write_text("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
