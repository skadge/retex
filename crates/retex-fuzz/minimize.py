"""minimize.py IN.tex OUT.tex: shrink a TeX input from `retex-fuzz tex` or
`retex-fuzz latex` while retex still fails the same way: a panic at the
same place, the same signal, or a hang where luatex (lualatex) finishes.
A first line `% format: latex` selects the LaTeX format (no `-ini`).
RETEX selects the binary (default: target/fuzz/retex, else
target/release/retex); TIMEOUT the time limit in seconds (default: 4, or
30 for LaTeX)."""
import os, re, subprocess, sys, tempfile
HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT = next((p for p in (os.path.join(HERE, "../../target", b, "retex") for b in ("fuzz", "release"))
                if os.path.exists(p)), "retex")
RETEX = os.path.abspath(os.environ.get("RETEX", DEFAULT))
src = open(sys.argv[1], encoding="utf-8", errors="surrogateescape").read()
LATEX = src.startswith("% format: latex")
TIMEOUT = float(os.environ.get("TIMEOUT", 30 if LATEX else 4))
if LATEX:
    # The first line and the preamble stay; the body is shrunk.
    PRE_END = src.index("\\begin{document}") + len("\\begin{document}")
else:
    PRE_END = src.index("\\output={\\shipout\\box255}\n") + len("\\output={\\shipout\\box255}\n")
pre, body = src[:PRE_END], src[PRE_END:]

def run(cmd, text):
    with tempfile.TemporaryDirectory() as d:
        open(os.path.join(d, "fuzz.tex"), "w", encoding="utf-8", errors="surrogateescape").write(text)
        args = [cmd] + ([] if LATEX else ["-ini"]) + ["-interaction=batchmode", "fuzz.tex"]
        try:
            return subprocess.run(args, cwd=d, capture_output=True, timeout=TIMEOUT,
                                  env={**os.environ, "RETEX_NO_SNAPSHOT": "1"}, stdin=subprocess.DEVNULL)
        except subprocess.TimeoutExpired:
            return None

def site(text):
    r = run(RETEX, text)
    if r is None:
        reference = "lualatex" if LATEX else "luatex"
        return "hang" if run(reference, text) is not None else None
    err = r.stderr.decode(errors="replace")
    # The panic hook's message (`internal error: ... (FILE:LINE)`), or
    # Rust's own.
    m = re.search(r"internal error: .*\(([^()\n]+?:\d+)\)", err) or re.search(
        r"panicked at ([^\n]+?:\d+):", err)
    if m:
        return m.group(1)
    if r.returncode < 0:
        return "signal %d" % -r.returncode
    return None

target = site(src)
if not target:
    sys.exit("no failure")
print("failure:", target, flush=True)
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
# Try dropping preamble lines too (but not the format line).
lines = pre.splitlines(keepends=True)
i = 1 if LATEX else 0
while i < len(lines):
    trial = lines[:i] + lines[i + 1:]
    if site("".join(trial) + "".join(chunks)) == target:
        lines = trial
    else:
        i += 1
out = "".join(lines) + "".join(chunks)
open(sys.argv[2], "w", encoding="utf-8", errors="surrogateescape").write(out)
print(target, len(src), "->", len(out))
