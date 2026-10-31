"""Builds every document of a directory and reports its errors: a check for CI."""

import pathlib
import sys

import retex

tex = retex.Retex()
failed = 0
for path in sorted(pathlib.Path(sys.argv[1]).rglob("*.tex")):
    if r"\documentclass" not in path.read_text(errors="replace"):
        continue  # a chapter, \input by another file
    try:
        doc = tex.compile_file(path)
        problems = doc.errors + doc.warnings
    except retex.RetexError as e:
        problems = e.diagnostics
    for d in problems:
        print(d)
    failed += any(d.severity == "error" for d in problems)
    print(f"{path}: {len(problems)} problem(s)")
sys.exit(1 if failed else 0)
