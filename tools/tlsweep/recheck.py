#!/usr/bin/env python3
"""Recheck (a copy of sweep.py with --retex, --results and --pick): the
targets of a previous results file that match a pattern, again with
another binary. Original docstring follows.

TeX Live 2026 sweep: every package's documentation (and examples) that
ships with its source, compiled by retex; what fails with retex compiled
by TL2026's lualatex too.

A target is a PDF of a package's doc tree whose source is found: a
.tex/.ltx/.dtx/.fdd of the same name in the same directory, else a
.dtx/.tex of that name elsewhere in the package (its source tree). The
package's doc directory and the source's directory are copied into a
fresh working directory (on the root disk, deleted afterwards).

    sweep.py [--jobs N] [--only PKG...] [--limit N]

Results: results.jsonl (one line per target), appended; targets already
in it are skipped, so a run can be resumed.
"""

import argparse
import concurrent.futures as cf
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

# The sweep's directory: the packages' trees (src/, from TeX Live's
# archives), the retex binary (bin/retex) and the results.
HERE = Path(os.environ.get("TLSWEEP_DIR", "/run/media/severin/PInSoRo-backup2/tlsweep"))
SRC = HERE / "src"
RESULTS = HERE / "results.jsonl"
TL = Path(os.environ.get("TLSWEEP_TEXLIVE", "/run/media/severin/PInSoRo-backup2/texlive2026/2026"))
TLBIN = TL / "bin/x86_64-linux"
WORK = Path.home() / "tlsweep-work"
RETEX = HERE / "bin/retex"
CACHE = Path(os.environ.get("TLSWEEP_CACHE", "/run/media/severin/PInSoRo-backup2/retex-cache-tl2026"))
SOURCE_EXT = (".tex", ".ltx", ".dtx", ".fdd", ".drv")
TIMEOUT = 600
MAX_COPY = 300 * 1024 * 1024
lock = threading.Lock()


def targets(pkg: Path):
    """(doc dir, source file) for each PDF of the package that has one."""
    files = [p for p in pkg.rglob("*") if p.is_file()]
    by_name = {}
    for f in files:
        by_name.setdefault(f.name, []).append(f)
    out = []
    for pdf in files:
        if pdf.suffix != ".pdf" or "/doc/" not in str(pdf) or "/doc/context/" in str(pdf):
            continue
        src = None
        for ext in SOURCE_EXT:
            c = pdf.with_suffix(ext)
            if c.is_file():
                src = c
                break
        if src is None:
            for ext in (".dtx", ".tex", ".ltx"):
                cands = by_name.get(pdf.stem + ext, [])
                if cands:
                    src = sorted(cands, key=lambda p: len(str(p)))[0]
                    break
        if src is not None:
            out.append((pdf.parent, src))
    return out


def dir_size(d: Path) -> int:
    return sum(f.stat().st_size for f in d.rglob("*") if f.is_file())


def prepare(work: Path, docdir: Path, src: Path):
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True)
    for d in dict.fromkeys([docdir, src.parent]):
        if dir_size(d) > MAX_COPY:
            # Only the files at the top of a big directory.
            for f in d.iterdir():
                if f.is_file():
                    shutil.copy(f, work / f.name)
        else:
            shutil.copytree(d, work, dirs_exist_ok=True)
    # The PDF itself must not be mistaken for the output.
    out = work / (src.stem + ".pdf")
    if out.exists():
        out.unlink()


def env():
    e = dict(os.environ)
    e["PATH"] = f"{TLBIN}:{e['PATH']}"
    e["RETEX_CACHE"] = str(CACHE)
    e.pop("TEXINPUTS", None)
    e["max_print_line"] = "200"
    return e


def run(cmd, work: Path):
    t = time.time()
    # In a session of its own, so that a timeout kills the processes it
    # started too (retex runs passes in a child process).
    p = subprocess.Popen(
        ["prlimit", "--as=16000000000", *cmd], cwd=work, env=env(),
        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        start_new_session=True,
    )
    try:
        stdout, _ = p.communicate(timeout=TIMEOUT)
        status = p.returncode
    except subprocess.TimeoutExpired:
        os.killpg(p.pid, signal.SIGKILL)
        stdout, _ = p.communicate()
        status = "timeout"
    finally:
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    out = (stdout or b"").decode("utf-8", "replace")
    return status, out, round(time.time() - t, 1)


def first_errors(out: str, n=6):
    lines = out.splitlines()
    errs = [i for i, l in enumerate(lines) if re.match(r"^(error|!|thread .* panicked|retex: (error|fatal))", l)]
    pick = []
    for i in errs[:2]:
        pick += lines[i:i + 3]
    if not pick:
        pick = lines[-n:]
    return [l[:300] for l in pick[:n]]


def one(pkg: str, docdir: Path, src: Path):
    rel = str(src.relative_to(SRC / pkg))
    work = WORK / f"re-{pkg}__{src.stem}"
    rec = {"pkg": pkg, "source": rel}
    try:
        prepare(work, docdir, src)
        status, out, secs = run([str(RETEX), "--color=never", src.name], work)
        pdf = work / (src.stem + ".pdf")
        ok = status == 0 and pdf.is_file() and pdf.stat().st_size > 0
        panic = "panicked" in out
        rec.update(retex="ok" if ok else ("timeout" if status == "timeout" else "fail"),
                   retex_status=status, retex_secs=secs, panic=panic,
                   retex_pdf=pdf.is_file() and pdf.stat().st_size > 0)
        if not ok:
            rec["retex_errors"] = first_errors(out)
            prepare(work, docdir, src)
            ls, lout, lsecs = run([str(TLBIN / "lualatex"), "-interaction=nonstopmode",
                                   "-halt-on-error", src.name], work)
            lpdf = pdf.is_file() and pdf.stat().st_size > 0
            lok = ls == 0 and lpdf
            rec.update(lualatex="ok" if lok else ("timeout" if ls == "timeout" else "fail"),
                       lualatex_secs=lsecs, lualatex_pdf=lpdf)
            if not lok:
                rec["lualatex_errors"] = first_errors(lout)
    except Exception as e:  # noqa: BLE001
        rec.update(retex="sweep-error", error=str(e)[:300])
    finally:
        shutil.rmtree(work, ignore_errors=True)
    with lock:
        with RESULTS.open("a") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")
    return rec


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--jobs", type=int, default=5)
    ap.add_argument("--only", nargs="*")
    ap.add_argument("--limit", type=int)
    ap.add_argument("--retex")
    ap.add_argument("--results")
    ap.add_argument("--pick", help="regex on retex_errors of results.jsonl's retex-only failures")
    ap.add_argument("--all-fail", action="store_true", help="pick among all retex failures")
    a = ap.parse_args()
    global RETEX, RESULTS
    if a.retex:
        RETEX = Path(a.retex)
    picked = None
    if a.pick:
        picked = set()
        for l in RESULTS.read_text().splitlines():
            r = json.loads(l)
            if r["retex"] != "ok" and (a.all_fail or r.get("lualatex") == "ok") and \
                    re.search(a.pick, "\n".join(r.get("retex_errors") or [])):
                picked.add((r["pkg"], r["source"]))
    if a.results:
        RESULTS = Path(a.results)
    done = set()
    if RESULTS.exists():
        for l in RESULTS.read_text().splitlines():
            r = json.loads(l)
            done.add((r["pkg"], r["source"]))
    jobs = []
    for pkg in sorted(p.name for p in SRC.iterdir() if p.is_dir() and not p.name.startswith(".")):
        if a.only and pkg not in a.only:
            continue
        if picked is not None and pkg not in {p for p, _ in picked}:
            continue
        for docdir, src in targets(SRC / pkg):
            key = (pkg, str(src.relative_to(SRC / pkg)))
            if picked is not None and key not in picked:
                continue
            if key not in done:
                jobs.append((pkg, docdir, src))
    if a.limit:
        jobs = jobs[: a.limit]
    print(f"{len(jobs)} targets", file=sys.stderr, flush=True)
    WORK.mkdir(exist_ok=True)
    n = 0
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for r in ex.map(lambda j: one(*j), jobs):
            n += 1
            if n % 50 == 0:
                print(n, file=sys.stderr, flush=True)
            # Stop if the drive gets low (a nightly backup there needs 200 GB).
            if shutil.disk_usage(HERE).free < 230e9 or shutil.disk_usage(Path.home()).free < 8e9:
                print("disk low: stopping", file=sys.stderr, flush=True)
                os._exit(3)


if __name__ == "__main__":
    main()
