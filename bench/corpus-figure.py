"""Draws docs/corpus.svg from the results of a corpus run.

    cargo xtask corpus run -j 3 --results target/corpus/results.json
    python3 bench/corpus-figure.py target/corpus/results.json

Two panels: how the pages of each document compare with lualatex's, by
source (arXiv papers, CTAN documentation, other documents), and the
distribution of the speed-up of a full build (lualatex rerun as LaTeX
asks, against one retex run). The entries whose engine is pdflatex
(corpus/manifest.toml) are compared with pdflatex's pages (retex in
--compat=pdflatex). They have a bar of their own and are left out of the
headline and the speed-ups.
Light and dark colours follow the reader's setting.
"""

import json
import math
import tomllib
import pathlib
import statistics
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

STYLE = """
  .surface { fill: #fcfcfb; }
  .t1 { fill: #0b0b0b; } .t2 { fill: #52514e; } .t3 { fill: #6f6e69; }
  .grid { stroke: #e4e3df; } .axis { stroke: #b9b8b2; }
  .s1 { fill: #2a78d6; } .s2 { fill: #eb6834; } .s3 { fill: #1baf7a; }
  .median { stroke: #0b0b0b; }
  text { font-family: system-ui, -apple-system, 'Segoe UI', sans-serif; }
  @media (prefers-color-scheme: dark) {
    .surface { fill: #1a1a19; }
    .t1 { fill: #f0efec; } .t2 { fill: #c3c2b7; } .t3 { fill: #9d9c94; }
    .grid { stroke: #34332f; } .axis { stroke: #57564f; }
    .s1 { fill: #3987e5; } .s2 { fill: #d95926; } .s3 { fill: #199e70; }
    .median { stroke: #f0efec; }
  }
"""

# Speed-up bins: lower bounds (the last is open-ended).
BINS = [0, 1, 1.5, 2, 3, 4, 6, 8, 12]


def bin_label(i):
    lo = BINS[i]
    if i == 0:
        return "&lt;1×"
    if i == len(BINS) - 1:
        return f"≥{lo:g}×"
    return f"{lo:g}–{BINS[i + 1]:g}×"


def main():
    results = json.load(open(sys.argv[1]))["entries"]
    manifest = tomllib.loads((ROOT / "corpus/manifest.toml").read_text())
    pdftex = {e["name"] for e in manifest["entry"] if e.get("engine") == "pdflatex"}
    PDF = "Documents for pdflatex"
    groups = {"arXiv papers": [], "CTAN documentation": [], "Other documents": [], PDF: []}
    speedups = []
    for name, e in results.items():
        tags = e.get("tags", [])
        if name in pdftex:
            groups[PDF].append(e["status"])
            continue
        group = ("arXiv papers" if "arxiv" in tags
                 else "CTAN documentation" if "ctan" in tags else "Other documents")
        groups[group].append(e["status"])
        if e.get("speedup"):
            speedups.append(e["speedup"])
    for g in ("Other documents", PDF):
        if not groups[g]:
            del groups[g]

    def counts(st):
        identical = st.count("identical")
        differs = st.count("differs") + st.count("pages")
        return identical, differs, len(st) - identical - differs

    lua = [v for k, v in groups.items() if k != PDF]
    total = sum(len(v) for v in lua)
    identical_all = sum(counts(v)[0] for v in lua)

    W, PAD = 760, 24
    out = []
    y = 40
    out.append(f'<text class="t1" x="{PAD}" y="{y}" font-size="18" font-weight="600">'
               f'retex on {total} documents that lualatex compiles</text>')
    y += 22
    out.append(f'<text class="t2" x="{PAD}" y="{y}" font-size="13">'
               f'{identical_all} ({100 * identical_all / total:.0f}%) have every page identical '
               f'to lualatex\'s, compared as 150 dpi images</text>')

    # Panel 1: stacked bars by source.
    y += 34
    present = [any(counts(v)[k] for v in groups.values()) for k in range(3)]
    legend = [
        item
        for item, shown in zip(
            [("s1", "every page identical"), ("s2", "some pages differ"), ("s3", "no PDF")],
            present,
        )
        if shown
    ]
    x = PAD
    for cls, label in legend:
        out.append(f'<rect class="{cls}" x="{x}" y="{y - 10}" width="12" height="12" rx="3"/>')
        out.append(f'<text class="t2" x="{x + 18}" y="{y}" font-size="12">{label}</text>')
        x += 18 + 6.4 * len(label) + 20
    y += 16
    label_w = 210
    bar_w = W - PAD * 2 - label_w - 40
    biggest = max(len(v) for v in groups.values())
    for name, st in groups.items():
        n = len(st)
        out.append(f'<text class="t1" x="{PAD}" y="{y + 15}" font-size="13">{name}</text>')
        out.append(f'<text class="t3" x="{PAD}" y="{y + 30}" font-size="11">{n} documents'
                   f'{", against pdflatex" if name == PDF else ""}</text>')
        x = PAD + label_w
        for value, cls in zip(counts(st), ("s1", "s2", "s3")):
            if value == 0:
                continue
            w = bar_w * value / biggest
            out.append(f'<rect class="{cls}" x="{x:.1f}" y="{y}" width="{max(w - 2, 1):.1f}" height="24" rx="4"/>')
            # The count beside its segment when the segment is narrow.
            if w > 34:
                out.append(f'<text x="{x + 8:.1f}" y="{y + 16}" font-size="12" fill="#fff" '
                           f'font-weight="600">{value}</text>')
            else:
                out.append(f'<text class="t2" x="{x + w + 4:.1f}" y="{y + 16}" font-size="12">{value}</text>')
            x += w
        y += 46

    # Panel 2: speed-up histogram.
    y += 18
    med = statistics.median(speedups)
    out.append(f'<text class="t1" x="{PAD}" y="{y}" font-size="14" font-weight="600">'
               f'Speed-up of a full build over lualatex</text>')
    y += 18
    out.append(f'<text class="t2" x="{PAD}" y="{y}" font-size="12">'
               f'documents per range, median {med:.1f}×: lualatex rerun as LaTeX asks, '
               f'against one retex run (three documents at a time on 8 cores)</text>')
    hist = [0] * len(BINS)
    for s in speedups:
        i = max(k for k, lo in enumerate(BINS) if s >= lo)
        hist[i] += 1
    top, chart_h = y + 26, 170
    base = top + chart_h
    left, right = PAD + 34, W - PAD
    peak = max(hist)
    step = 10 ** math.floor(math.log10(peak))
    if peak / step < 3:
        step /= 2
    tick = 0
    while tick <= peak:
        ty = base - chart_h * tick / peak
        out.append(f'<line class="grid" x1="{left}" x2="{right}" y1="{ty:.1f}" y2="{ty:.1f}"/>')
        out.append(f'<text class="t3" x="{left - 6}" y="{ty + 4:.1f}" font-size="11" text-anchor="end">{tick:g}</text>')
        tick += step
    col = (right - left) / len(BINS)
    for i, c in enumerate(hist):
        h = chart_h * c / peak
        cx = left + i * col
        out.append(f'<rect class="s1" x="{cx + 6:.1f}" y="{base - h:.1f}" width="{col - 12:.1f}" height="{h:.1f}" rx="4"/>')
        out.append(f'<rect class="s1" x="{cx + 6:.1f}" y="{base - min(h, 4):.1f}" width="{col - 12:.1f}" height="{min(h, 4):.1f}"/>')
        if c:
            out.append(f'<text class="t2" x="{cx + col / 2:.1f}" y="{base - h - 6:.1f}" font-size="11" text-anchor="middle">{c}</text>')
        out.append(f'<text class="t2" x="{cx + col / 2:.1f}" y="{base + 16}" font-size="11" text-anchor="middle">{bin_label(i)}</text>')
    out.append(f'<line class="axis" x1="{left}" x2="{right}" y1="{base}" y2="{base}"/>')
    height = base + 34

    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {height}" width="{W}" '
           f'height="{height}" role="img" aria-label="retex corpus results: {identical_all} of {total} '
           f'documents identical to lualatex; median speed-up {med:.1f}×">\n'
           f'<style>{STYLE}</style>\n'
           f'<rect class="surface" width="{W}" height="{height}" rx="8"/>\n'
           + "\n".join(out) + "\n</svg>\n")
    (ROOT / "docs" / "corpus.svg").write_text(svg)
    print(f"docs/corpus.svg: {total} documents, {identical_all} identical, median {med:.2f}x")


if __name__ == "__main__":
    main()
