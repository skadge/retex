"""minimize.py IN.tex OUT.tex: shrink a TeX input from `retex-fuzz tex` while
retex still panics at the same place, or still hangs where luatex does not.
RETEX selects the binary (default: target/release/retex)."""
import os, re, subprocess, sys, tempfile
RETEX = os.environ.get("RETEX", os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../target/release/retex"))
src = open(sys.argv[1], encoding="utf-8", errors="surrogateescape").read()
PRE_END = src.index("\\output={\\shipout\\box255}\n") + len("\\output={\\shipout\\box255}\n")
pre, body = src[:PRE_END], src[PRE_END:]

def run(cmd, text, timeout):
    with tempfile.TemporaryDirectory() as d:
        open(os.path.join(d, "fuzz.tex"), "w", encoding="utf-8", errors="surrogateescape").write(text)
        try:
            return subprocess.run([cmd, "-ini", "-interaction=batchmode", "fuzz.tex"], cwd=d,
                                  capture_output=True, timeout=timeout,
                                  env={**os.environ, "RETEX_NO_SNAPSHOT": "1"}, stdin=subprocess.DEVNULL)
        except subprocess.TimeoutExpired:
            return None

def site(text):
    r = run(RETEX, text, 4)
    if r is None:
        return "hang" if run("luatex", text, 4) is not None else None
    if True:
        m = re.search(r"panicked at ([^\n]+?:\d+):", r.stderr.decode(errors="replace"))
        return m.group(1) if m else None

target = site(src)
if not target:
    sys.exit("no panic")
chunks = re.split(r"(?=\\)", body)
chunks = [c for c in chunks if c]
n = 2
while len(chunks) >= 2:
    size = max(1, len(chunks) // n)
    removed = False
    for i in range(0, len(chunks), size):
        trial = chunks[:i] + chunks[i + size:]
        if site(pre + "".join(trial)) == target:
            chunks = trial
            n = max(n - 1, 2)
            removed = True
            break
    if not removed:
        if size == 1:
            break
        n = min(n * 2, len(chunks))
# Try dropping preamble lines too.
lines = pre.splitlines(keepends=True)
i = 0
while i < len(lines):
    trial = lines[:i] + lines[i + 1:]
    if site("".join(trial) + "".join(chunks)) == target:
        lines = trial
    else:
        i += 1
out = "".join(lines) + "".join(chunks)
open(sys.argv[2], "w", encoding="utf-8", errors="surrogateescape").write(out)
print(target, len(src), "->", len(out))
