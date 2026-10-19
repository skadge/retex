# A sampling profiler for systems where `perf` is not available: run the
# program under gdb, interrupt it every few milliseconds (a separate process
# sends SIGINT) and count the functions on the stack (SELF = innermost,
# TOTAL = anywhere on the stack).
#
#   SAMPLES=300 INTERVAL=0.002 gdb -batch -x tools/profile.py \
#       --args target/release/retex --passes=1 doc.tex
#
# TARGET=name also lists the engine callers of the outermost frame matching
# `name` (INNER=1: the innermost one). Stops may land in worker threads.
import collections, gdb, os, subprocess

N = int(os.environ.get("SAMPLES", "300"))
INTERVAL = float(os.environ.get("INTERVAL", "0.003"))
gdb.execute("set pagination off")
gdb.execute("set confirm off")
gdb.execute("handle SIGINT stop print nopass")
gdb.execute("starti")
pid = gdb.selected_inferior().pid
selfc, total = collections.Counter(), collections.Counter()
TARGET = os.environ.get("TARGET")
callers = collections.Counter()
n = 0
while n < N:
    # A separate process sends the signal: Python threads cannot run
    # while gdb.execute blocks.
    k = subprocess.Popen(["sh", "-c", f"sleep {INTERVAL}; kill -INT {pid} 2>/dev/null"])
    try:
        gdb.execute("continue", to_string=True)
    except gdb.error:
        break
    k.wait()
    if not gdb.selected_inferior().pid:
        break
    # The engine runs on its own thread, named "main" (the process's first
    # thread only waits for it).
    for t in gdb.selected_inferior().threads():
        if t.name == os.environ.get("THREAD", "main"):
            t.switch()
            break
    try:
        f = gdb.newest_frame()
    except gdb.error:
        break
    names = []
    while f is not None and len(names) < 80:
        names.append((f.name() or "?").split("<")[0])
        f = f.older()
    if TARGET:
        # The outermost frame matching TARGET, and its callers.
        order = range(len(names)) if os.environ.get("INNER") else range(len(names) - 1, -1, -1)
        for i in order:
            if TARGET in names[i]:
                rest = [x for x in names[i + 1:] if "retex" in x][:3]
                callers[" <- ".join(rest)] += 1
                break
    if names:
        selfc[names[0]] += 1
        for x in set(names):
            total[x] += 1
        n += 1
print(f"SAMPLES {n}")
for name, c in callers.most_common(15):
    print(f"CALLER {c:5d} {name}")
for name, c in selfc.most_common(30):
    print(f"SELF {c:5d} {name}")
for name, c in total.most_common(200):
    print(f"TOTAL {c:5d} {name}")
if gdb.selected_inferior().pid:
    gdb.execute("kill")
