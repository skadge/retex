#!/usr/bin/env python3
"""Compare retex's SyncTeX output with lualatex's.

For each document, compiles it with lualatex (rerun until the auxiliary
files settle, with BibTeX or biber when needed) and with retex, both with
-synctex=1, each into its own temporary output directory. Then:

* forward search: `synctex view -i LINE:0:FILE -o PDF` for every line of
  every input file of the document that is not part of the TeX
  installation;
* inverse search: `synctex edit -o PAGE:X:Y:PDF` for a grid of points on
  each page;

and reports the queries whose answers differ (paths normalized). With
--bytes, also compares the uncompressed files, after replacing the output
directories by a placeholder.

usage: tools/synctex-compare.py [--engine RETEX] [--grid NxM] [--bytes]
                                [--keep] [--max-lines N] [--env VAR=VALUE]
                                FILE.tex...
"""

import argparse
import concurrent.futures
import gzip
import os
import re
import shutil
import subprocess
import sys
import tempfile

# The environment of the TeX runs (see --env).
ENV = dict(os.environ)

TEXMF_PREFIXES = ("/usr/share/", "/usr/local/texlive/", "/var/lib/texmf", "/opt/")


def run(cmd, cwd, timeout=900):
    return subprocess.run(
        cmd,
        cwd=cwd,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        stdin=subprocess.DEVNULL,
        timeout=timeout,
        env=ENV,
    )


def read_synctex(path):
    if os.path.exists(path + ".gz"):
        with gzip.open(path + ".gz", "rb") as f:
            return f.read()
    if os.path.exists(path):
        with open(path, "rb") as f:
            return f.read()
    return None


def lualatex(src, job, out):
    """Runs lualatex until the .aux file settles (at most 5 runs)."""
    cwd = os.path.dirname(src) or "."
    name = os.path.basename(src)
    cmd = ["lualatex", "-synctex=1", "-interaction=nonstopmode",
           "-output-directory=" + out, name]
    prev = None
    for i in range(5):
        run(cmd, cwd)
        aux = os.path.join(out, job + ".aux")
        if i == 0:
            bcf = os.path.join(out, job + ".bcf")
            if os.path.exists(bcf):
                run(["biber", "--input-directory", out, "--output-directory", out,
                     job], cwd)
            elif os.path.exists(aux) and "\\bibdata" in open(aux, errors="replace").read():
                env = dict(os.environ, BIBINPUTS=cwd + ":", BSTINPUTS=cwd + ":")
                subprocess.run(["bibtex", job], cwd=out, env=env,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        cur = open(aux, "rb").read() if os.path.exists(aux) else None
        if i > 0 and cur == prev:
            break
        prev = cur


def retex(engine, src, out):
    cwd = os.path.dirname(src) or "."
    name = os.path.basename(src)
    run([engine, "-synctex=1", "--output-directory=" + out, name], cwd)


def inputs(data):
    """The Input: names of a SyncTeX file."""
    names = []
    for line in data.decode("utf-8", "replace").split("\n"):
        m = re.match(r"Input:\d+:(.*)", line)
        if m and m.group(1) not in names:
            names.append(m.group(1))
    return names


def pages(data):
    return len(re.findall(rb"^\{\d+$", data, re.M))


def query(args, cwd):
    r = subprocess.run(["synctex"] + args, cwd=cwd, stdout=subprocess.PIPE,
                       stderr=subprocess.DEVNULL, timeout=120)
    text = r.stdout.decode("utf-8", "replace")
    m = re.search(r"SyncTeX result begin\n(.*)SyncTeX result end", text, re.S)
    return m.group(1) if m else "(no result)\n"


def normalize(text, out, placeholder):
    text = text.replace(out + "/", placeholder + "/").replace(out, placeholder)
    # The output line names the PDF given on the command line.
    return re.sub(r"^Output:.*$", "Output:PDF", text, flags=re.M)


def page_size(pdf):
    """Width and height of the first page in big points."""
    try:
        r = subprocess.run(["pdfinfo", pdf], stdout=subprocess.PIPE,
                           stderr=subprocess.DEVNULL)
        m = re.search(rb"Page size:\s+([\d.]+) x ([\d.]+)", r.stdout)
        if m:
            return float(m.group(1)), float(m.group(2))
    except FileNotFoundError:
        pass
    return 612.0, 792.0


def compare(src, opts):
    src = os.path.abspath(src)
    job = os.path.splitext(os.path.basename(src))[0]
    cwd = os.path.dirname(src)
    tmp = tempfile.mkdtemp(prefix="synctex-cmp-")
    ref_out = os.path.join(tmp, "lua")  # same length as "rtx":
    cand_out = os.path.join(tmp, "rtx")  # "!" offsets compare
    os.makedirs(ref_out)
    os.makedirs(cand_out)
    try:
        lualatex(src, job, ref_out)
        retex(opts.engine, src, cand_out)
        ref = read_synctex(os.path.join(ref_out, job + ".synctex"))
        cand = read_synctex(os.path.join(cand_out, job + ".synctex"))
        if ref is None or cand is None:
            print(f"{src}: no SyncTeX file from "
                  f"{'lualatex' if ref is None else 'retex'}")
            return False
        ok = True
        if opts.bytes:
            a = ref.replace(ref_out.encode(), b"OUT")
            b = cand.replace(cand_out.encode(), b"OUT")
            if a != b:
                ok = False
                al, bl = a.split(b"\n"), b.split(b"\n")
                n = next((i for i, (x, y) in enumerate(zip(al, bl)) if x != y),
                         min(len(al), len(bl)))
                print(f"{src}: files differ from line {n + 1}:")
                print(f"  lualatex: {al[n] if n < len(al) else b'(end)'}")
                print(f"  retex:    {bl[n] if n < len(bl) else b'(end)'}")
            else:
                print(f"{src}: files identical")
        names = [n for n in inputs(ref)
                 if not n.startswith(TEXMF_PREFIXES) and not n.startswith(ref_out)
                 and os.path.exists(n)]
        jobs = []
        for name in names:
            with open(name, "rb") as f:
                nlines = f.read().count(b"\n") + 1
            for line in range(1, min(nlines, opts.max_lines) + 1):
                jobs.append(("view", ["view", "-i", f"{line}:0:{name}"]))
        ref_pdf = os.path.join(ref_out, job + ".pdf")
        cand_pdf = os.path.join(cand_out, job + ".pdf")
        w, h = page_size(ref_pdf)
        gx, gy = opts.grid
        for page in range(1, pages(ref) + 1):
            for i in range(gx):
                for j in range(gy):
                    x = (i + 0.5) * w / gx
                    y = (j + 0.5) * h / gy
                    jobs.append(("edit", ["edit", "-o", f"{page}:{x:.2f}:{y:.2f}:PDF"]))

        def both(job_):
            kind, args = job_
            ra = [a.replace("PDF", ref_pdf) if a.endswith("PDF") else a for a in args]
            ca = [a.replace("PDF", cand_pdf) if a.endswith("PDF") else a for a in args]
            if kind == "view":
                ra = ra + ["-o", ref_pdf]
                ca = ca + ["-o", cand_pdf]
            r = normalize(query(ra, cwd), ref_out, "OUT")
            c = normalize(query(ca, cwd), cand_out, "OUT")
            return kind, args, r, c

        mismatches = {"view": 0, "edit": 0}
        totals = {"view": 0, "edit": 0}
        shown = 0
        with concurrent.futures.ThreadPoolExecutor(opts.jobs) as ex:
            for kind, args, r, c in ex.map(both, jobs):
                totals[kind] += 1
                if r != c:
                    mismatches[kind] += 1
                    ok = False
                    if shown < opts.show:
                        shown += 1
                        print(f"  {kind} {' '.join(args[1:])}:")
                        print("    lualatex: " + r.strip().replace("\n", " | "))
                        print("    retex:    " + c.strip().replace("\n", " | "))
        print(f"{src}: view {mismatches['view']}/{totals['view']} mismatches, "
              f"edit {mismatches['edit']}/{totals['edit']} mismatches")
        return ok
    finally:
        if opts.keep:
            print(f"  kept {tmp}")
        else:
            shutil.rmtree(tmp, ignore_errors=True)


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("files", nargs="+")
    ap.add_argument("--engine", default=os.path.join(here, "..", "target", "release", "retex"))
    ap.add_argument("--grid", default="12x16",
                    type=lambda s: tuple(int(x) for x in s.split("x")))
    ap.add_argument("--bytes", action="store_true")
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--max-lines", type=int, default=100000)
    ap.add_argument("--show", type=int, default=10)
    ap.add_argument("--jobs", type=int, default=os.cpu_count() or 4)
    ap.add_argument("--env", action="append", default=[], metavar="VAR=VALUE",
                    help="environment of both engines (e.g. TEXINPUTS=./style//:)")
    opts = ap.parse_args()
    opts.engine = os.path.abspath(opts.engine)
    for kv in opts.env:
        k, _, v = kv.partition("=")
        ENV[k] = v
    ok = True
    for f in opts.files:
        ok &= compare(f, opts)
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
