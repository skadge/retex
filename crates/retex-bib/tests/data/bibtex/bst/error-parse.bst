% error-parse.bst: errors in the style itself: an undefined function in a
% function body, a function defined twice, a command out of order.
% Written for retex's test suite (CC0).

ENTRY { title } {} {}

FUNCTION {probe}
{ "\entry{" cite$ * "}" * write$ newline$
  undefined.function
}

FUNCTION {probe}
{ "again" write$ newline$ }

ITERATE {probe}

READ

ITERATE {probe}
