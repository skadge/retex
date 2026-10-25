% error-stack.bst: run-time errors of a style: popping an empty stack,
% wrong argument types, an illegal case conversion, int.to.chr$ of 300 and
% of 233 (not ASCII), chr.to.int$ of two characters, missing$ on a literal.
% An undefined function is a parse error, see error-parse.bst. Written for
% retex's test suite (CC0).

ENTRY { title } {} {}

FUNCTION {probe}
{ "\entry{" cite$ * "}" * write$ newline$
  pop$
  #1 "a" +
  "a" "x" change.case$ write$ newline$
  #300 int.to.chr$ pop$
  #233 int.to.chr$ pop$
  "x" missing$ pop$
  "ab" chr.to.int$ pop$
  "left on the stack"
}

READ

ITERATE {probe}
