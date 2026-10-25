% probe-fields.bst: the value of every field (crossref is predefined) as the database parser left
% it (macros expanded, concatenations done, white space collapsed), the
% entry type, the preamble and the cross-reference field. Entries are
% written in citation order. Written for retex's test suite (CC0).

ENTRY { address annote author booktitle chapter doi edition editor
        howpublished institution journal key month note number organization
        pages publisher school series title type url volume year } {} {}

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

% The month macros, as the standard styles define them.
MACRO {jan} {"January"}
MACRO {feb} {"February"}
MACRO {mar} {"March"}
MACRO {apr} {"April"}
MACRO {may} {"May"}
MACRO {jun} {"June"}
MACRO {jul} {"July"}
MACRO {aug} {"August"}
MACRO {sep} {"September"}
MACRO {oct} {"October"}
MACRO {nov} {"November"}
MACRO {dec} {"December"}

STRINGS { s }

FUNCTION {field}
{ duplicate$ missing$
    { pop$ " missing" * write$ newline$ }
    { 's := " = [" * s * "]" * write$ newline$ }
  if$
}

FUNCTION {probe}
{ "\entry{" cite$ * "}{" * type$ * "}" * write$ newline$
  "  address" address field
  "  annote" annote field
  "  author" author field
  "  booktitle" booktitle field
  "  chapter" chapter field
  "  crossref" crossref field
  "  doi" doi field
  "  edition" edition field
  "  editor" editor field
  "  howpublished" howpublished field
  "  institution" institution field
  "  journal" journal field
  "  key" key field
  "  month" month field
  "  note" note field
  "  number" number field
  "  organization" organization field
  "  pages" pages field
  "  publisher" publisher field
  "  school" school field
  "  series" series field
  "  title" title field
  "  type" type field
  "  url" url field
  "  volume" volume field
  "  year" year field
}

FUNCTION {begin.output}
{ "\preamble{" preamble$ * "}" * write$ newline$ }

READ

EXECUTE {begin.output}

ITERATE {probe}
