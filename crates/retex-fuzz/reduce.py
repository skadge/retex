"""reduce.py TARGET IN OUT [PATTERN]: shrink an input of a parser target
(`retex-fuzz parsers`) while `retex-fuzz repro TARGET` still fails the
same way: its output matches PATTERN (a regular expression; by default
the panic location of the first run), or it is killed by the same signal,
or it runs longer than TIMEOUT seconds (default 10) when the input hangs.
Removes chunks of lines, then of bytes. RETEX_FUZZ selects the binary
(default target/fuzz/retex-fuzz)."""
import os, re, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
EXE = os.environ.get("RETEX_FUZZ", os.path.join(HERE, "../../target/fuzz/retex-fuzz"))
TIMEOUT = float(os.environ.get("TIMEOUT", 10))
target, src, dst = sys.argv[1:4]
data = open(src, "rb").read()


def run(d):
    with tempfile.NamedTemporaryFile(suffix=".bin", delete=False) as f:
        f.write(d)
        name = f.name
    try:
        p = subprocess.run(["prlimit", "--as=4294967296", "--core=0", EXE, "repro", target, name],
                           capture_output=True, timeout=TIMEOUT, env={**os.environ, "RUST_BACKTRACE": "0"})
        return p.returncode, (p.stdout + p.stderr).decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return "hang", ""
    finally:
        os.unlink(name)


code, out = run(data)
if len(sys.argv) > 4:
    pattern = re.compile(sys.argv[4])
else:
    m = re.search(r"panicked at ([^\n]*?:\d+):", out)
    pattern = re.compile(re.escape(m.group(1))) if m else None
print(f"first run: {code} {out.strip().splitlines()[-1:] if out.strip() else ''}")


def same(d):
    c, o = run(d)
    if c == "hang" or code == "hang":
        return c == code
    if pattern is not None:
        return bool(pattern.search(o))
    return c == code and c != 0


assert same(data), "the input does not fail"


def shrink(units, join):
    n = max(len(units) // 2, 1)
    while n >= 1:
        i, changed = 0, False
        while i < len(units):
            cand = units[:i] + units[i + n:]
            if cand and same(join(cand)):
                units, changed = cand, True
                print(f"  {len(join(units))} bytes", flush=True)
            else:
                i += n
        if not changed:
            n //= 2
    return units


lines = shrink(data.split(b"\n"), b"\n".join)
data = b"\n".join(lines)
if len(data) < 20000:
    data = bytes(shrink(list(data), bytes))
open(dst, "wb").write(data)
print(f"{len(data)} bytes in {dst}")
