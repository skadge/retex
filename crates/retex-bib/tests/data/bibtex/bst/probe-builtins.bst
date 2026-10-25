% probe-builtins.bst: the remaining built-in functions and the stack
% machine: integer arithmetic and comparison, int.to.chr$, int.to.str$,
% swap$, duplicate$, quote$, global.max$, entry.max$, call.type$, type$,
% while$, warning$, top$, stack$, SORT with sort.key$, REVERSE, MACRO (a
% macro for the databases).
% Written for retex's test suite (CC0).

ENTRY { title year } { count } { label }

INTEGERS { i n total }
STRINGS { s acc }

FUNCTION {not}
{ { #0 } { #1 } if$ }

MACRO {myjournal} {"My Journal Macro"}

FUNCTION {out}
{ write$ newline$ }

FUNCTION {article}
{ "  call.type$ article for " cite$ * out }

FUNCTION {book}
{ "  call.type$ book for " cite$ * out }

FUNCTION {default.type}
{ "  call.type$ default.type for " cite$ * " (" * type$ * ")" * out }

FUNCTION {arith}
{ "\arith" out
  "  3+4 = " #3 #4 + int.to.str$ * out
  "  3-10 = " #3 #10 - int.to.str$ * out
  "  -5+2 = " #-5 #2 + int.to.str$ * out
  "  3>2 = " #3 #2 > int.to.str$ * out
  "  2>3 = " #2 #3 > int.to.str$ * out
  "  2<3 = " #2 #3 < int.to.str$ * out
  "  3=3 = " #3 #3 = int.to.str$ * out
  "  a=a = " "a" "a" = int.to.str$ * out
  "  a=b = " "a" "b" = int.to.str$ * out
  "  ab*cd = " "ab" "cd" * * out
  "  swap$ = " "x" "y" swap$ * * out
  "  duplicate$ = " "z" duplicate$ * * out
  "  quote$ = [" quote$ * "]" * out
  "  int.to.chr$ 65 = " #65 int.to.chr$ * out
  "  chr.to.int$ A = " "A" chr.to.int$ int.to.str$ * out
  "  int.to.str$ -42 = " #-42 int.to.str$ * out
  "  global.max$ = " global.max$ int.to.str$ * out
  "  entry.max$ = " entry.max$ int.to.str$ * out
  "  empty$ space = " " " empty$ int.to.str$ * out
  "  'x' char = " "'x'" * out
  #0 'total :=
  #1 'i :=
  { i #10 > not }
  { total i + 'total :=
    i #1 + 'i := }
  while$
  "  sum 1..10 = " total int.to.str$ * out
  "" 'acc :=
  #33 'i :=
  { i #127 < }
  { acc i int.to.chr$ * 'acc :=
    i #1 + 'i := }
  while$
  "  ascii = " acc * out
  "a warning from the style" warning$
  "on the stack" top$
  "first" "second" stack$
}

FUNCTION {presort}
{ title missing$
    { "zzz" }
    { title purify$ "l" change.case$ }
  if$
  " " *
  year missing$ { "0000" } { year } if$
  *
  #1 entry.max$ substring$
  'sort.key$ :=
  cite$ #3 text.prefix$ 'label :=
}

FUNCTION {list}
{ "\entry{" cite$ * "}{" * label * "}{" * sort.key$ * "}" * out
  call.type$
}

READ

EXECUTE {arith}

ITERATE {presort}

SORT

ITERATE {list}

REVERSE {list}
