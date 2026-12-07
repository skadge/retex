//! The fields of each entry type: those it requires and the optional ones,
//! for BibTeX's standard styles and for biblatex's default data model.
//!
//! biber takes the types and fields from the document's `.bcf` file at
//! run time; this table gives an editor the same information without a
//! document. The BibTeX lists are those of the BibTeX documentation
//! ("BibTeXing", section 3.1); the biblatex lists those of the biblatex
//! manual (section 2.1). A requirement is a list of alternatives, any of
//! which fills it (`author` or `editor`, `year` or `date`). For biblatex,
//! the field aliases resolved when biber reads a file are alternatives too
//! (`journal` for `journaltitle`, `school` for `institution`).
//!
//! The items of this module are part of the API kept for editors: they
//! change only in a minor release of retex, noted in its change log.

/// The bibliography processor whose fields apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// BibTeX with the standard styles (`plain`, `alpha` and their
    /// relatives).
    Bibtex,
    /// biblatex with its default data model (biber).
    Biblatex,
}

/// An entry type and its fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryType {
    /// Its name, in lower case.
    pub name: &'static str,
    /// The type it is an alias for: for biblatex, a type that biber
    /// replaces (`phdthesis` is a `thesis`) or that the standard styles
    /// print as another (`software` as `misc`); for BibTeX, `conference`.
    pub alias_of: Option<&'static str>,
    /// The required fields: each a list of alternatives.
    pub required: &'static [&'static [&'static str]],
    /// The optional fields, in the order of the documentation.
    pub optional: &'static [&'static str],
}

impl EntryType {
    /// The requirements that the fields of an entry do not fill: `has`
    /// tells whether the entry has a field (its name in lower case).
    pub fn missing(&self, has: impl Fn(&str) -> bool) -> Vec<&'static [&'static str]> {
        self.required
            .iter()
            .filter(|alts| !alts.iter().any(|f| has(f)))
            .copied()
            .collect()
    }

    /// Whether a field (in lower case) is listed, required or optional.
    pub fn lists(&self, field: &str) -> bool {
        self.required.iter().any(|alts| alts.contains(&field)) || self.optional.contains(&field)
    }
}

/// The types of a dialect.
pub fn entry_types(dialect: Dialect) -> &'static [EntryType] {
    match dialect {
        Dialect::Bibtex => BIBTEX,
        Dialect::Biblatex => BIBLATEX,
    }
}

/// The type of a name (any case), if the dialect has it.
pub fn entry_type(name: &str, dialect: Dialect) -> Option<&'static EntryType> {
    entry_types(dialect)
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(name))
}

const fn t(
    name: &'static str,
    alias_of: Option<&'static str>,
    required: &'static [&'static [&'static str]],
    optional: &'static [&'static str],
) -> EntryType {
    EntryType {
        name,
        alias_of,
        required,
        optional,
    }
}

const AUTHOR: &[&str] = &["author"];
const AUTHOR_EDITOR: &[&str] = &["author", "editor"];
const EDITOR: &[&str] = &["editor"];
const TITLE: &[&str] = &["title"];
const YEAR: &[&str] = &["year"];
const PUBLISHER: &[&str] = &["publisher"];
const BOOKTITLE: &[&str] = &["booktitle"];
const NOTE: &[&str] = &["note"];

const BIBTEX: &[EntryType] = &[
    t(
        "article",
        None,
        &[AUTHOR, TITLE, &["journal"], YEAR],
        &["volume", "number", "pages", "month", "note"],
    ),
    t(
        "book",
        None,
        &[AUTHOR_EDITOR, TITLE, PUBLISHER, YEAR],
        &[
            "volume", "number", "series", "address", "edition", "month", "note",
        ],
    ),
    t(
        "booklet",
        None,
        &[TITLE],
        &["author", "howpublished", "address", "month", "year", "note"],
    ),
    t(
        "conference",
        Some("inproceedings"),
        &[AUTHOR, TITLE, BOOKTITLE, YEAR],
        BIBTEX_INPROCEEDINGS,
    ),
    t(
        "inbook",
        None,
        &[AUTHOR_EDITOR, TITLE, &["chapter", "pages"], PUBLISHER, YEAR],
        &[
            "volume", "number", "series", "type", "address", "edition", "month", "note",
        ],
    ),
    t(
        "incollection",
        None,
        &[AUTHOR, TITLE, BOOKTITLE, PUBLISHER, YEAR],
        &[
            "editor", "volume", "number", "series", "type", "chapter", "pages", "address",
            "edition", "month", "note",
        ],
    ),
    t(
        "inproceedings",
        None,
        &[AUTHOR, TITLE, BOOKTITLE, YEAR],
        BIBTEX_INPROCEEDINGS,
    ),
    t(
        "manual",
        None,
        &[TITLE],
        &[
            "author",
            "organization",
            "address",
            "edition",
            "month",
            "year",
            "note",
        ],
    ),
    t(
        "mastersthesis",
        None,
        &[AUTHOR, TITLE, &["school"], YEAR],
        &["type", "address", "month", "note"],
    ),
    t(
        "misc",
        None,
        &[],
        &["author", "title", "howpublished", "month", "year", "note"],
    ),
    t(
        "phdthesis",
        None,
        &[AUTHOR, TITLE, &["school"], YEAR],
        &["type", "address", "month", "note"],
    ),
    t(
        "proceedings",
        None,
        &[TITLE, YEAR],
        &[
            "editor",
            "volume",
            "number",
            "series",
            "address",
            "month",
            "organization",
            "publisher",
            "note",
        ],
    ),
    t(
        "techreport",
        None,
        &[AUTHOR, TITLE, &["institution"], YEAR],
        &["type", "number", "address", "month", "note"],
    ),
    t(
        "unpublished",
        None,
        &[AUTHOR, TITLE, NOTE],
        &["month", "year"],
    ),
];

const BIBTEX_INPROCEEDINGS: &[&str] = &[
    "editor",
    "volume",
    "number",
    "series",
    "pages",
    "address",
    "month",
    "organization",
    "publisher",
    "note",
];

// biblatex: the requirements with the field aliases as alternatives.
const DATE: &[&str] = &["year", "date"];
const JOURNALTITLE: &[&str] = &["journaltitle", "journal"];
const INSTITUTION: &[&str] = &["institution", "school"];

const BL_ARTICLE: &[&str] = &[
    "translator",
    "annotator",
    "commentator",
    "subtitle",
    "titleaddon",
    "editor",
    "editora",
    "editorb",
    "editorc",
    "journalsubtitle",
    "journaltitleaddon",
    "issuetitle",
    "issuesubtitle",
    "issuetitleaddon",
    "language",
    "origlanguage",
    "series",
    "volume",
    "number",
    "eid",
    "issue",
    "month",
    "pages",
    "version",
    "note",
    "issn",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_BOOK: &[&str] = &[
    "editor",
    "editora",
    "editorb",
    "editorc",
    "translator",
    "annotator",
    "commentator",
    "introduction",
    "foreword",
    "afterword",
    "subtitle",
    "titleaddon",
    "maintitle",
    "mainsubtitle",
    "maintitleaddon",
    "language",
    "origlanguage",
    "volume",
    "part",
    "edition",
    "volumes",
    "series",
    "number",
    "note",
    "publisher",
    "location",
    "isbn",
    "eid",
    "chapter",
    "pages",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_MVBOOK: &[&str] = &[
    "editor",
    "editora",
    "editorb",
    "editorc",
    "translator",
    "annotator",
    "commentator",
    "introduction",
    "foreword",
    "afterword",
    "subtitle",
    "titleaddon",
    "language",
    "origlanguage",
    "edition",
    "volumes",
    "series",
    "number",
    "note",
    "publisher",
    "location",
    "isbn",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_INBOOK: &[&str] = &[
    "bookauthor",
    "editor",
    "editora",
    "editorb",
    "editorc",
    "translator",
    "annotator",
    "commentator",
    "introduction",
    "foreword",
    "afterword",
    "subtitle",
    "titleaddon",
    "maintitle",
    "mainsubtitle",
    "maintitleaddon",
    "booksubtitle",
    "booktitleaddon",
    "language",
    "origlanguage",
    "volume",
    "part",
    "edition",
    "volumes",
    "series",
    "number",
    "note",
    "publisher",
    "location",
    "isbn",
    "eid",
    "chapter",
    "pages",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_BOOKLET: &[&str] = &[
    "subtitle",
    "titleaddon",
    "language",
    "howpublished",
    "type",
    "note",
    "location",
    "eid",
    "chapter",
    "pages",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_COLLECTION: &[&str] = &[
    "editora",
    "editorb",
    "editorc",
    "translator",
    "annotator",
    "commentator",
    "introduction",
    "foreword",
    "afterword",
    "subtitle",
    "titleaddon",
    "maintitle",
    "mainsubtitle",
    "maintitleaddon",
    "language",
    "origlanguage",
    "volume",
    "part",
    "edition",
    "volumes",
    "series",
    "number",
    "note",
    "publisher",
    "location",
    "isbn",
    "eid",
    "chapter",
    "pages",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_MVCOLLECTION: &[&str] = &[
    "editora",
    "editorb",
    "editorc",
    "translator",
    "annotator",
    "commentator",
    "introduction",
    "foreword",
    "afterword",
    "subtitle",
    "titleaddon",
    "language",
    "origlanguage",
    "edition",
    "volumes",
    "series",
    "number",
    "note",
    "publisher",
    "location",
    "isbn",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_INCOLLECTION: &[&str] = &[
    "editora",
    "editorb",
    "editorc",
    "translator",
    "annotator",
    "commentator",
    "introduction",
    "foreword",
    "afterword",
    "subtitle",
    "titleaddon",
    "maintitle",
    "mainsubtitle",
    "maintitleaddon",
    "booksubtitle",
    "booktitleaddon",
    "language",
    "origlanguage",
    "volume",
    "part",
    "edition",
    "volumes",
    "series",
    "number",
    "note",
    "publisher",
    "location",
    "isbn",
    "eid",
    "chapter",
    "pages",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_DATASET: &[&str] = &[
    "subtitle",
    "titleaddon",
    "language",
    "edition",
    "type",
    "series",
    "number",
    "version",
    "note",
    "organization",
    "publisher",
    "location",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_MANUAL: &[&str] = &[
    "subtitle",
    "titleaddon",
    "language",
    "edition",
    "type",
    "series",
    "number",
    "version",
    "note",
    "organization",
    "publisher",
    "location",
    "isbn",
    "eid",
    "chapter",
    "pages",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_MISC: &[&str] = &[
    "subtitle",
    "titleaddon",
    "language",
    "howpublished",
    "type",
    "version",
    "note",
    "organization",
    "location",
    "month",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_ONLINE: &[&str] = &[
    "subtitle",
    "titleaddon",
    "language",
    "version",
    "note",
    "organization",
    "month",
    "addendum",
    "pubstate",
    "eprintclass",
    "eprinttype",
    "urldate",
];

const BL_PATENT: &[&str] = &[
    "holder",
    "subtitle",
    "titleaddon",
    "type",
    "version",
    "location",
    "note",
    "month",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_PERIODICAL: &[&str] = &[
    "editora",
    "editorb",
    "editorc",
    "subtitle",
    "titleaddon",
    "issuetitle",
    "issuesubtitle",
    "issuetitleaddon",
    "language",
    "series",
    "volume",
    "number",
    "issue",
    "month",
    "note",
    "issn",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_PROCEEDINGS: &[&str] = &[
    "editor",
    "subtitle",
    "titleaddon",
    "maintitle",
    "mainsubtitle",
    "maintitleaddon",
    "eventtitle",
    "eventtitleaddon",
    "eventdate",
    "venue",
    "language",
    "volume",
    "part",
    "volumes",
    "series",
    "number",
    "note",
    "organization",
    "publisher",
    "location",
    "month",
    "isbn",
    "eid",
    "chapter",
    "pages",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_MVPROCEEDINGS: &[&str] = &[
    "editor",
    "subtitle",
    "titleaddon",
    "eventtitle",
    "eventtitleaddon",
    "eventdate",
    "venue",
    "language",
    "volumes",
    "series",
    "number",
    "note",
    "organization",
    "publisher",
    "location",
    "month",
    "isbn",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_INPROCEEDINGS: &[&str] = &[
    "editor",
    "subtitle",
    "titleaddon",
    "maintitle",
    "mainsubtitle",
    "maintitleaddon",
    "booksubtitle",
    "booktitleaddon",
    "eventtitle",
    "eventtitleaddon",
    "eventdate",
    "venue",
    "language",
    "volume",
    "part",
    "volumes",
    "series",
    "number",
    "note",
    "organization",
    "publisher",
    "location",
    "month",
    "isbn",
    "eid",
    "chapter",
    "pages",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_REPORT: &[&str] = &[
    "subtitle",
    "titleaddon",
    "language",
    "number",
    "version",
    "note",
    "location",
    "month",
    "isrn",
    "eid",
    "chapter",
    "pages",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_THESIS: &[&str] = &[
    "subtitle",
    "titleaddon",
    "language",
    "note",
    "location",
    "month",
    "isbn",
    "eid",
    "chapter",
    "pages",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

/// The thesis fields with `type` optional (`phdthesis`,
/// `mastersthesis`).
const BL_THESIS_TYPED: &[&str] = &[
    "type",
    "subtitle",
    "titleaddon",
    "language",
    "note",
    "location",
    "month",
    "isbn",
    "eid",
    "chapter",
    "pages",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

/// The report fields with `type` optional (`techreport`).
const BL_REPORT_TYPED: &[&str] = &[
    "type",
    "subtitle",
    "titleaddon",
    "language",
    "number",
    "version",
    "note",
    "location",
    "month",
    "isrn",
    "eid",
    "chapter",
    "pages",
    "pagetotal",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const BL_UNPUBLISHED: &[&str] = &[
    "subtitle",
    "titleaddon",
    "type",
    "eventtitle",
    "eventtitleaddon",
    "eventdate",
    "venue",
    "language",
    "howpublished",
    "note",
    "location",
    "isbn",
    "month",
    "addendum",
    "pubstate",
    "doi",
    "eprint",
    "eprintclass",
    "eprinttype",
    "url",
    "urldate",
];

const R_ARTICLE: &[&[&str]] = &[AUTHOR, TITLE, JOURNALTITLE, DATE];
const R_BOOK: &[&[&str]] = &[AUTHOR, TITLE, DATE];
const R_INBOOK: &[&[&str]] = &[AUTHOR, TITLE, BOOKTITLE, DATE];
const R_COLLECTION: &[&[&str]] = &[EDITOR, TITLE, DATE];
const R_INCOLLECTION: &[&[&str]] = &[AUTHOR, TITLE, EDITOR, BOOKTITLE, DATE];
const R_MISC: &[&[&str]] = &[AUTHOR_EDITOR, TITLE, DATE];
const R_ONLINE: &[&[&str]] = &[AUTHOR_EDITOR, TITLE, DATE, &["doi", "eprint", "url"]];
const R_PROCEEDINGS: &[&[&str]] = &[TITLE, DATE];
const R_INPROCEEDINGS: &[&[&str]] = &[AUTHOR, TITLE, BOOKTITLE, DATE];
const R_REPORT: &[&[&str]] = &[AUTHOR, TITLE, &["type"], INSTITUTION, DATE];
const R_REPORT_TYPED: &[&[&str]] = &[AUTHOR, TITLE, INSTITUTION, DATE];
const R_UNPUBLISHED: &[&[&str]] = &[AUTHOR, TITLE, DATE];

const BIBLATEX: &[EntryType] = &[
    t("article", None, R_ARTICLE, BL_ARTICLE),
    t("book", None, R_BOOK, BL_BOOK),
    t("mvbook", None, R_BOOK, BL_MVBOOK),
    t("inbook", None, R_INBOOK, BL_INBOOK),
    t("bookinbook", Some("inbook"), R_INBOOK, BL_INBOOK),
    t("suppbook", Some("inbook"), R_INBOOK, BL_INBOOK),
    t("booklet", None, R_MISC, BL_BOOKLET),
    t("collection", None, R_COLLECTION, BL_COLLECTION),
    t("mvcollection", None, R_COLLECTION, BL_MVCOLLECTION),
    t("incollection", None, R_INCOLLECTION, BL_INCOLLECTION),
    t(
        "suppcollection",
        Some("incollection"),
        R_INCOLLECTION,
        BL_INCOLLECTION,
    ),
    t("dataset", None, R_MISC, BL_DATASET),
    t("manual", None, R_MISC, BL_MANUAL),
    t("misc", None, R_MISC, BL_MISC),
    t("online", None, R_ONLINE, BL_ONLINE),
    t(
        "patent",
        None,
        &[AUTHOR, TITLE, &["number"], DATE],
        BL_PATENT,
    ),
    t("periodical", None, R_COLLECTION, BL_PERIODICAL),
    t("suppperiodical", Some("article"), R_ARTICLE, BL_ARTICLE),
    t("proceedings", None, R_PROCEEDINGS, BL_PROCEEDINGS),
    t("mvproceedings", None, R_PROCEEDINGS, BL_MVPROCEEDINGS),
    t("inproceedings", None, R_INPROCEEDINGS, BL_INPROCEEDINGS),
    t("reference", Some("collection"), R_COLLECTION, BL_COLLECTION),
    t(
        "mvreference",
        Some("mvcollection"),
        R_COLLECTION,
        BL_MVCOLLECTION,
    ),
    t(
        "inreference",
        Some("incollection"),
        R_INCOLLECTION,
        BL_INCOLLECTION,
    ),
    t("report", None, R_REPORT, BL_REPORT),
    t("set", None, &[&["entryset"]], &[]),
    t("software", Some("misc"), R_MISC, BL_MISC),
    t(
        "thesis",
        None,
        &[AUTHOR, TITLE, &["type"], INSTITUTION, DATE],
        BL_THESIS,
    ),
    t("unpublished", None, R_UNPUBLISHED, BL_UNPUBLISHED),
    t("xdata", None, &[], &[]),
    // The type aliases that biber resolves.
    t(
        "conference",
        Some("inproceedings"),
        R_INPROCEEDINGS,
        BL_INPROCEEDINGS,
    ),
    t("electronic", Some("online"), R_ONLINE, BL_ONLINE),
    t(
        "mastersthesis",
        Some("thesis"),
        R_REPORT_TYPED,
        BL_THESIS_TYPED,
    ),
    t("phdthesis", Some("thesis"), R_REPORT_TYPED, BL_THESIS_TYPED),
    t(
        "techreport",
        Some("report"),
        R_REPORT_TYPED,
        BL_REPORT_TYPED,
    ),
    t("www", Some("online"), R_ONLINE, BL_ONLINE),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookups() {
        let a = entry_type("Article", Dialect::Biblatex).unwrap();
        let has = |f: &str| ["author", "title", "journal"].contains(&f);
        assert_eq!(a.missing(has), [DATE]);
        let b = entry_type("inbook", Dialect::Bibtex).unwrap();
        let has = |f: &str| ["editor", "title", "pages", "publisher", "year"].contains(&f);
        assert!(b.missing(has).is_empty());
        assert!(entry_type("online", Dialect::Bibtex).is_none());
        let p = entry_type("phdthesis", Dialect::Biblatex).unwrap();
        assert_eq!(p.alias_of, Some("thesis"));
        assert!(p.lists("school") && p.lists("type") && !p.lists("journal"));
    }

    /// Names are lower case and unique; no field is both required and
    /// optional.
    #[test]
    fn tables_are_consistent() {
        for d in [Dialect::Bibtex, Dialect::Biblatex] {
            let types = entry_types(d);
            for (i, ty) in types.iter().enumerate() {
                assert_eq!(ty.name, ty.name.to_lowercase());
                assert!(types[..i].iter().all(|o| o.name != ty.name), "{}", ty.name);
                if let Some(a) = ty.alias_of {
                    assert!(entry_type(a, d).is_some(), "{a}");
                }
                for f in ty.optional {
                    assert!(
                        !ty.required.iter().any(|alts| alts.contains(f)),
                        "{}: {f}",
                        ty.name
                    );
                }
            }
        }
    }
}
