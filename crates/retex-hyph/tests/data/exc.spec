# Exception syntax and precedence. Every letter boundary is a pattern
# break, so exceptions are visible as the absence of breaks.
hj abcdefghijklmnopqrstuvwxyz
hjmap Q q
patterns 1a 1b 1c 1d 1e 1f 1g 1h 1i 1j 1k 1l 1m 1n 1o 1p 1q 1r 1s 1t 1u 1v 1w 1x 1y 1z
exceptions ta-ble ba{k-}{}{c}ken foo{}{}{x}bar fooq{}{}{}bar x{a-}{-b}{}x y{a-}{-b}{}y{a-}{-b}{}[3]y z{a-}{-b}{z}{a-}{-b}{z}z
exceptions ab--cd -ef- gh{}{}{} {}{}{}ij kl{m}{n}{o}-p qr-{s}{t}{u}v present
exceptions pro-ject
exceptions proj-ect
exceptions dupe-a dup-ea Qq-qq a-b-c-d-e-f-g
test 1 1 table backen bakken fooxbar foobar fooqbar xx yyy zzzz zzz abcd ef gh ij klop qrsuv present project dupea qqqq abcdefg
test 2 3 table backen abcdefg present project
test 3 3 abcdefg
test 0 1 table abcdefg
test 1 0 table abcdefg
