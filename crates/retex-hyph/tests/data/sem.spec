# Pattern semantics: duplicates across and within calls, multi-digit
# values, word boundaries, literal letters, minima and \hyphenationmin.
hj abcdefghijklmnopqrstuvwxyz.AB
patterns 2b x3yz
patterns a1bc x2yz
patterns a3bc x1yz
patterns p1q p3q 2q
patterns m12n o21p 1 12 .
patterns .st1u u1v. w1w1w
patterns A1B
patterns g1.h
test 1 1 abc xyz pq mn op stuv uv wwwww ABAB abab g.h gh
test 2 2 abc stuv wwwww
patterns 1c 1d 1e 1f 1g 1h 1i 1j 1k 1l
test 1 1 cdefghijkl
test 1 2 cdefghijkl
test 4 3 cdefghijkl
test 5 5 cdefghijkl
test 9 1 cdefghijkl
test 1 9 cdefghijkl
test 10 10 cdefghijkl
test 200 1 cdefghijkl
test 1 1 cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd
hmin 6
test 1 1 cdefg cdefgh cdefghi
hmin 0
test 1 1 cdefg
