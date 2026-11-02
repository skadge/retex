#!/usr/bin/env python3
"""The TL2026 sweep's results (results.jsonl) as a report: counts, the
documents that fail with retex but not with lualatex grouped by their
first error, panics and timeouts, and why lualatex fails too.

    summarize.py results.jsonl > REPORT.md
"""

import collections
import json
import re
import sys
from pathlib import Path

src = Path(sys.argv[1])
rs = [json.loads(l) for l in src.read_text().splitlines() if l.strip()]


def first_error(errs):
    for l in errs or []:
        l = l.strip()
        if l.startswith(("error", "!", "thread")):
            return l
    return (errs or ["(no message)"])[0].strip()


def norm(msg: str) -> str:
    """An error message with its particulars taken out, for grouping."""
    m = msg
    m = re.sub(r"thread '[^']*' \(\d+\)", "thread", m)
    m = re.sub(r"`[^`]*`", "`…`", m)
    m = re.sub(r"'[^']*'", "'…'", m)
    m = re.sub(r"\\[A-Za-z@_:]+", r"\\CS", m)
    m = re.sub(r"\d+(\.\d+)?", "N", m)
    m = re.sub(r"\(in [^)]*\)", "", m)
    return m[:140]


def name(r):
    return f"{r['pkg']}: `{r['source'].rsplit('/', 1)[-1]}`"


total = len(rs)
ok = [r for r in rs if r["retex"] == "ok"]
only = [r for r in rs if r["retex"] != "ok" and r.get("lualatex") == "ok"]
both = [r for r in rs if r["retex"] != "ok" and r.get("lualatex") in ("fail", "timeout")]
panics = [r for r in rs if r.get("panic")]
timeouts = [r for r in rs if r["retex"] == "timeout"]
pkgs = {r["pkg"] for r in rs}
pkgs_only = {r["pkg"] for r in only}

out = ["# TeX Live 2026 sweep", ""]
out += [
    f"{total} documents (documentation and examples with their source) of {len(pkgs)} packages, "
    "compiled by retex (default mode, TeX Live 2026's tree); those that failed compiled by "
    "TeX Live 2026's lualatex too (one pass, nonstopmode).", "",
    "| | documents |", "|---|---|",
    f"| compile with retex | {len(ok)} ({100 * len(ok) / max(total, 1):.1f}%) |",
    f"| fail with retex and lualatex | {len(both)} |",
    f"| **fail with retex only** | **{len(only)}** ({len(pkgs_only)} packages) |",
    f"| of all failures: retex panicked | {len(panics)} |",
    f"| of all failures: retex timed out (600 s) | {len(timeouts)} |",
    "",
]

groups = collections.defaultdict(list)
for r in only:
    e = "panic: " + first_error(r.get("retex_errors")) if r.get("panic") else first_error(r.get("retex_errors"))
    groups[norm(e)].append((r, e))
out += ["## Fail with retex, compile with lualatex", "",
        "Grouped by retex's first error (particulars taken out); largest groups first.", ""]
for g, items in sorted(groups.items(), key=lambda kv: -len(kv[1])):
    out.append(f"### {len(items)} × {g}")
    out.append("")
    for r, e in items[:25]:
        pdf = " (PDF written)" if r.get("retex_pdf") else ""
        out.append(f"- {name(r)}{pdf}: {e[:200]}")
    if len(items) > 25:
        out.append(f"- … and {len(items) - 25} more")
    out.append("")

out += ["## Panics", ""]
for r in panics:
    out.append(f"- {name(r)} (lualatex: {r.get('lualatex', '-')}): {first_error(r.get('retex_errors'))[:200]}")
out += ["", "## Timeouts", ""]
for r in timeouts:
    out.append(f"- {name(r)} (lualatex: {r.get('lualatex', '-')})")

lgroups = collections.Counter(norm(first_error(r.get("lualatex_errors"))) for r in both)
out += ["", "## Why lualatex fails too (largest groups)", ""]
for g, n in lgroups.most_common(30):
    out.append(f"- {n} × {g}")
print("\n".join(out))
