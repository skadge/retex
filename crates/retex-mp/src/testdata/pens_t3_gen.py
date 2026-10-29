import random
random.seed(20261029)
def pt(r, dec=1):
    return (round(random.uniform(-r, r), dec), round(random.uniform(-r, r), dec))
def fmt(p): return "(%g,%g)" % p
lines = ["tracingonline:=1; tracingspecs:=1;"]
for i in range(60):
    kind = random.random()
    n = random.randint(2, 7)
    if kind < 0.1:
        pen = [(0,0),(round(random.uniform(1,4),1),round(random.uniform(-1,1),1))]  # razor
    else:
        pen = [pt(3) for _ in range(n)]
    nseg = random.randint(1, 4)
    z = [pt(20) for _ in range(nseg + 1)]
    cyc = random.random() < 0.4
    segs = []
    for k in range(nseg):
        a, b = z[k], z[k+1] if (k < nseg-1 or not cyc) else z[0]
        r = random.random()
        if r < 0.15:
            c1, c2 = a, b   # straight, dead handles
        elif r < 0.25:
            c1 = c2 = a     # degenerate start
        elif r < 0.35:
            c1, c2 = b, a   # cusp-like
        else:
            c1, c2 = pt(25), pt(25)
        segs.append((c1, c2, b))
    s = fmt(z[0])
    for (c1, c2, b) in segs[:-1] if cyc else segs:
        s += "..controls %s and %s..%s" % (fmt(c1), fmt(c2), fmt(b))
    if cyc:
        c1, c2, b = segs[-1]
        s += "..controls %s and %s..cycle" % (fmt(c1), fmt(c2))
    if random.random() < 0.08:
        s = fmt(z[0]) + "..controls %s and %s..%s" % (fmt(z[0]), fmt(z[0]), fmt(z[0]))
    j = random.choice([0, 1, 2]); c = random.choice([0, 1, 2]); m = random.choice([1, 1.5, 2, 4, 10])
    lines.append("linejoin:=%d; linecap:=%d; miterlimit:=%g; show envelope makepen(%s) of (%s);" % (j, c, m, "--".join(map(fmt, pen)) + "--cycle", s))
lines.append("end")
open("t3.mp", "w").write("\n".join(lines) + "\n")
