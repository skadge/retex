% probe-names.bst: format.name$ and num.names$ on every name of the author
% and editor fields, with many patterns. Entries are written in citation
% order. Written for retex's test suite (CC0).

ENTRY { author editor } {} {}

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

INTEGERS { nameptr numnames }
STRINGS { s pat }

FUNCTION {fmt}
{ "  " pat * " => [" * s nameptr pat format.name$ * "]" * write$ newline$ }

FUNCTION {probe.names}
{ 's :=
  s num.names$ 'numnames :=
  "  num.names$ = " numnames int.to.str$ * write$ newline$
  #1 'nameptr :=
  s empty$ { #0 'numnames := } 'skip$ if$
  { nameptr numnames > not }
  { "  name " nameptr int.to.str$ * write$ newline$
    "{ff~}{vv~}{ll}{, jj}" 'pat := fmt
    "{vv~}{ll}{, jj}{, ff}" 'pat := fmt
    "{f.~}{vv~}{ll}{, jj}" 'pat := fmt
    "{vv~}{ll}{, f.}{, jj}" 'pat := fmt
    "{ff}" 'pat := fmt
    "{vv}" 'pat := fmt
    "{ll}" 'pat := fmt
    "{jj}" 'pat := fmt
    "{f}" 'pat := fmt
    "{v}" 'pat := fmt
    "{l}" 'pat := fmt
    "{j}" 'pat := fmt
    "{f.}" 'pat := fmt
    "{ff{ }}" 'pat := fmt
    "{ff{}}" 'pat := fmt
    "{f{~}}" 'pat := fmt
    "{f{-}}" 'pat := fmt
    "{f{.}.}" 'pat := fmt
    "{f{}~}" 'pat := fmt
    "{vv{ }}{ll{}}" 'pat := fmt
    "{ll{~}}" 'pat := fmt
    "{ll~}{ff~}{vv}" 'pat := fmt
    "<{ff}|{vv}|{ll}|{jj}>" 'pat := fmt
    "{ff }{ll}" 'pat := fmt
    "{ff~~}{ll}" 'pat := fmt
    "{  vv  }{ll}" 'pat := fmt
    "{{\bf ff}}{ll}" 'pat := fmt
    "plain text" 'pat := fmt
    "" 'pat := fmt
    nameptr #1 + 'nameptr :=
  }
  while$
}

FUNCTION {probe}
{ "\entry{" cite$ * "}" * write$ newline$
  author missing$
    { "  author missing" write$ newline$ }
    { "  author" write$ newline$ author probe.names }
  if$
  editor missing$
    'skip$
    { "  editor" write$ newline$ editor probe.names }
  if$
}

READ

ITERATE {probe}
