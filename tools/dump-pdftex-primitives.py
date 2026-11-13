#!/usr/bin/env python3
"""List pdfTeX's primitives by observing `pdftex -ini -etex`.

pdfTeX has no Lua, so its primitives cannot be listed from inside as
LuaTeX's are (tools/dump-primitives.tex). Instead, candidate names are
collected from the TeX macro files of the TeX Live installation (every
control sequence name they mention) and from LuaTeX's primitive list
(crates/retex-engine/data/luatex-primitives.txt); `pdftex -ini -etex`
then shows the \\meaning of each. With no format loaded, every name that
is defined is a primitive: most mean themselves, but `\\topmark` means
`\\topmark:` and its mark, and `\\nullfont` "select font nullfont". No
pdfTeX source is read.

Writes crates/retex-engine/data/pdftex-primitives.txt: one name per line,
sorted, after a header with pdfTeX's banner.

usage: python3 -I tools/dump-pdftex-primitives.py
"""
import pathlib
import re
import subprocess
import tempfile

root = pathlib.Path(__file__).resolve().parent.parent
data = root / "crates/retex-engine/data"
texmf = pathlib.Path(subprocess.run(["kpsewhich", "-var-value", "TEXMFDIST"],
                                    capture_output=True, text=True, check=True).stdout.strip())

names = set()
cs = re.compile(rb"\\([A-Za-z]+)")
for path in (texmf / "tex").rglob("*"):
    if path.suffix in (".tex", ".sty", ".cls", ".def", ".ltx", ".cfg", ".fd", ".ini", ".dtx"):
        try:
            names.update(m.decode() for m in cs.findall(path.read_bytes()))
        except OSError:
            pass
for line in (data / "luatex-primitives.txt").read_text().splitlines():
    if line.startswith(" ") and re.fullmatch(r"[A-Za-z]+", line.strip()):
        names.add(line.strip())

# One \meaning per line, between markers; \escapechar=-1 is not used, so
# a primitive prints as \name.
lines = [r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6", r"\immediate\write16{BANNER \pdftexbanner}"]
for n in sorted(names):
    lines.append(r"\immediate\write16{PRIM %s \meaning\%s}" % (n, n))
lines.append(r"\csname end\endcsname")
with tempfile.TemporaryDirectory() as tmp:
    src = pathlib.Path(tmp) / "dump.tex"
    src.write_text("\n".join(lines) + "\n")
    out = subprocess.run(["pdftex", "-ini", "-etex", "-interaction=batchmode", "*dump.tex"],
                         cwd=tmp, capture_output=True, text=True)
    log = (pathlib.Path(tmp) / "dump.log").read_text(errors="replace")

# The log breaks lines at 79 characters; join the PRIM records first.
log = re.sub(r"\n(?!PRIM |BANNER |\Z)", "", log)
banner = next((l[7:] for l in log.splitlines() if l.startswith("BANNER ")), "?")
prims = []
meaning = {}
for line in log.splitlines():
    m = re.match(r"PRIM (\S+) (.*)$", line)
    if m and not m.group(2).strip().startswith("undefined"):
        prims.append(m.group(1))
        meaning[m.group(1)] = m.group(2).strip()
prims.sort()
with open(data / "pdftex-primitives.txt", "w") as f:
    f.write(f"# pdfTeX primitives, observed with pdftex -ini -etex ({banner})\n")
    f.write(f"# {len(prims)} names; see tools/dump-pdftex-primitives.py\n")
    for p in prims:
        f.write(p + "\n")

# Each primitive against retex's table: `same` (a primitive of that name
# exists, from TeX, e-TeX or LuaTeX), `luatex X` (LuaTeX's counterpart, as
# luatex85.sty defines the pdfTeX name: `\let` to a primitive, or a macro
# expanding to \pdfextension, \pdfvariable or \pdffeedback), or `new`.
gen = (root / "crates/retex-engine/src/primitives_gen.rs").read_text()
retex = set(re.findall(r'name:\s*"([^"]*)"', gen))
lua85 = pathlib.Path(subprocess.run(["kpsewhich", "luatex85.sty"], capture_output=True,
                                    text=True, check=True).stdout.strip()).read_text()
alias = {}
for m in re.finditer(r"\\let\\(pdf\w+)\s*\\(\w+)", lua85):
    alias[m.group(1)] = "\\" + m.group(2)
for m in re.finditer(r"\\(?:protected\\)?(?:edef|def)\\(pdf\w+)\s*\{([^}]*)\}", lua85):
    alias.setdefault(m.group(1), m.group(2).strip().removesuffix("\\relax").strip())
counts = {"same": 0, "luatex": 0, "new": 0}
with open(data / "pdftex-primitives-retex.txt", "w") as f:
    f.write("# pdfTeX primitives against retex's primitive table and luatex85.sty;\n")
    f.write("# see tools/dump-pdftex-primitives.py\n")
    def classify(p):
        if p in retex:
            return "same"
        if p in alias:
            return "luatex " + alias[p]
        # Another name of a primitive (`\pdfoptionpdfminorversion` means
        # `\pdfminorversion`): that primitive's class.
        target = meaning.get(p, "")[1:]
        if target != p and target in meaning:
            return classify(target)
        return "new"
    for p in prims:
        cls = classify(p)
        counts[cls.split()[0]] += 1
        f.write(f"{p} {cls}\n")
print(f"{len(names)} candidates, {len(prims)} primitives ({banner}); {counts}")
