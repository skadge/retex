# hj codes 1-31 as character lengths: "a" counts as 2, "g" as 1 (which
# still switches off the right-hand minimum). The left-hand rule is
# exact for lengths up to 2.
hj bcdefhijk
hjlen a 2
hjlen g 1
patterns 1a 1b 1c 1d 1e 1f 1g 1h
test 1 1 abcdef aabcdef bcadef bcdefa gbcdef bcdefg
test 2 1 abcdef aabcdef bcadef bcdefa gbcdef bcdefg babcd
test 3 1 abcdef aabcdef bcadef bcdefa gbcdef bcdefg babcd
test 4 1 abcdef aabcdef bcadef bcdefa gbcdef bcdefg babcd
test 5 1 abcdef aabcdef bcadef bcdefa gbcdef bcdefg babcd
test 1 3 abcdef aabcdef bcadef bcdefa gbcdef bcdefg bcdef
test 1 5 abcdef aabcdef bcadef bcdefa gbcdef bcdefg bcdef
hmin 8
test 1 1 abcdef abcdefa bcdefh bcdefhb
