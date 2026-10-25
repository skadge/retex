% probe-strings.bst: the string functions on the title field: purify$,
% change.case$, text.length$, width$, text.prefix$, substring$,
% add.period$, chr.to.int$, empty$. Entries are written in citation order.
% Written for retex's test suite (CC0).

ENTRY { title } {} {}

% BibTeX has no `not`; and the standard entry types are defined so that
% READ does not warn about them.
FUNCTION {not}
{ { #0 } { #1 } if$ }

FUNCTION {article} {}
FUNCTION {book} {}
FUNCTION {booklet} {}
FUNCTION {inbook} {}
FUNCTION {incollection} {}
FUNCTION {inproceedings} {}
FUNCTION {manual} {}
FUNCTION {mastersthesis} {}
FUNCTION {misc} {}
FUNCTION {phdthesis} {}
FUNCTION {proceedings} {}
FUNCTION {techreport} {}
FUNCTION {unpublished} {}

STRINGS { s }

FUNCTION {show}
{ "]" * write$ newline$ }

FUNCTION {probe.string}
{ 's :=
  "  raw [" s * show
  "  purify$ [" s purify$ * show
  "  change.case$ t [" s "t" change.case$ * show
  "  change.case$ T [" s "T" change.case$ * show
  "  change.case$ l [" s "l" change.case$ * show
  "  change.case$ L [" s "L" change.case$ * show
  "  change.case$ u [" s "u" change.case$ * show
  "  change.case$ U [" s "U" change.case$ * show
  "  purify$ l [" s purify$ "l" change.case$ * show
  "  text.length$ [" s text.length$ int.to.str$ * show
  "  width$ [" s width$ int.to.str$ * show
  "  text.prefix$ 1 [" s #1 text.prefix$ * show
  "  text.prefix$ 3 [" s #3 text.prefix$ * show
  "  text.prefix$ 6 [" s #6 text.prefix$ * show
  "  text.prefix$ 12 [" s #12 text.prefix$ * show
  "  text.prefix$ 0 [" s #0 text.prefix$ * show
  "  substring$ 1 3 [" s #1 #3 substring$ * show
  "  substring$ 2 5 [" s #2 #5 substring$ * show
  "  substring$ -1 3 [" s #-1 #3 substring$ * show
  "  substring$ -3 2 [" s #-3 #2 substring$ * show
  "  substring$ 5 100 [" s #5 #100 substring$ * show
  "  substring$ 1 0 [" s #1 #0 substring$ * show
  "  substring$ 0 3 [" s #0 #3 substring$ * show
  "  substring$ 100 3 [" s #100 #3 substring$ * show
  "  add.period$ [" s add.period$ * show
  "  empty$ [" s empty$ int.to.str$ * show
  "  num.names$ [" s num.names$ int.to.str$ * show
  s empty$
    'skip$
    { "  chr.to.int$ first [" s #1 #1 substring$ chr.to.int$ int.to.str$ * show
      "  chr.to.int$ last [" s #-1 #1 substring$ chr.to.int$ int.to.str$ * show }
  if$
}

FUNCTION {probe}
{ "\entry{" cite$ * "}" * write$ newline$
  title missing$
    { "  title missing" write$ newline$ }
    { title probe.string }
  if$
}

READ

ITERATE {probe}
