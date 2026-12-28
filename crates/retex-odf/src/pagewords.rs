//! The words around the page number of a cross-reference (`see p. 12 et
//! seq.`), by language, for the formats whose pages have no numbers.

/// What a language says around the number of a page, in lower case.
pub struct PageWords {
    /// What stands in place of a page and its number.
    pub here: &'static str,
    /// The words after which it can.
    pub see: &'static [&'static str],
    /// What may be between these and the page (`see also p. 1`).
    pub also: &'static [&'static str],
    /// What says where the place is, without the page (`above, p. 1`).
    pub place: &'static [&'static str],
    /// Articles and prepositions of the page (`on page 1`).
    pub lead: &'static [&'static str],
    /// The page itself.
    pub page: &'static [&'static str],
    /// The words between the first and last page of a range.
    pub to: &'static [&'static str],
    /// The words between pages.
    pub and: &'static [&'static str],
    /// The words for the pages that follow.
    pub following: &'static [&'static str],
}

/// The abbreviations for the pages that follow, in any language.
pub const FOLLOWING: &[&str] = &[
    "et seq.", "et seqq.", "et sq.", "et sqq.", "sq.", "sqq.", "seq.", "seqq.", "f.", "ff.", "f",
    "ff",
];

const ENGLISH: PageWords = PageWords {
    here: "here",
    see: &["see", "cf.", "cf"],
    also: &["also", "again", "especially", "esp.", "e.g.", "for example"],
    place: &["above", "below", "supra", "infra"],
    lead: &["on", "at", "from", "the"],
    page: &["p.", "pp.", "pg.", "pgs.", "page", "pages"],
    to: &["to", "through"],
    and: &["and", "or", "&"],
    following: &[
        "and following",
        "and the following",
        "and following pages",
        "and the following pages",
    ],
};

const FRENCH: PageWords = PageWords {
    here: "ici",
    see: &["voir", "voyez", "cf.", "cf", "v."],
    also: &[
        "aussi",
        "également",
        "encore",
        "notamment",
        "par exemple",
        "p. ex.",
    ],
    place: &[
        "ci-dessus",
        "ci-dessous",
        "ci-après",
        "plus haut",
        "plus bas",
        "plus loin",
        "supra",
        "infra",
    ],
    lead: &["à", "à la", "aux", "la", "les", "de la", "des", "en"],
    page: &["p.", "pp.", "page", "pages"],
    to: &["à"],
    and: &["et", "ou", "&"],
    following: &[
        "et s.",
        "et ss.",
        "et suiv.",
        "et suivante",
        "et suivantes",
        "et la suivante",
        "et les suivantes",
        "et pages suivantes",
        "et les pages suivantes",
    ],
};

const GERMAN: PageWords = PageWords {
    here: "hier",
    see: &["siehe", "s.", "vgl.", "vergleiche", "cf."],
    also: &[
        "auch",
        "dazu",
        "hierzu",
        "insbesondere",
        "insb.",
        "etwa",
        "z. b.",
        "z.b.",
    ],
    place: &[
        "oben",
        "unten",
        "weiter oben",
        "weiter unten",
        "supra",
        "infra",
    ],
    lead: &["auf", "auf der", "auf den", "von", "die"],
    page: &["s.", "seite", "seiten"],
    to: &["bis"],
    and: &["und", "oder", "sowie", "&"],
    following: &[
        "und folgende",
        "und die folgenden",
        "und die folgenden seiten",
        "und folgende seiten",
    ],
};

const SPANISH: PageWords = PageWords {
    here: "aquí",
    see: &["véase", "véanse", "vea", "ver", "cf.", "cfr.", "cf", "v."],
    also: &["también", "asimismo", "además", "por ejemplo", "p. ej."],
    place: &[
        "arriba",
        "abajo",
        "más arriba",
        "más abajo",
        "más adelante",
        "supra",
        "infra",
    ],
    lead: &["la", "las", "en", "en la", "en las", "a la", "de la"],
    page: &["p.", "pp.", "pág.", "págs.", "página", "páginas"],
    to: &["a", "al", "hasta"],
    and: &["y", "e", "o", "&"],
    following: &[
        "y s.",
        "y ss.",
        "y sig.",
        "y sigs.",
        "y siguiente",
        "y siguientes",
        "y las siguientes",
    ],
};

const ITALIAN: PageWords = PageWords {
    here: "qui",
    see: &[
        "vedi",
        "vedere",
        "si veda",
        "si vedano",
        "cfr.",
        "cf.",
        "cfr",
        "v.",
    ],
    also: &["anche", "inoltre", "ad esempio", "per esempio", "ad es."],
    place: &[
        "sopra",
        "sotto",
        "più sopra",
        "più sotto",
        "più avanti",
        "supra",
        "infra",
    ],
    lead: &["a", "alla", "alle", "da", "in", "la", "le"],
    page: &["p.", "pp.", "pag.", "pagg.", "pagina", "pagine"],
    to: &["a", "alla", "fino a"],
    and: &["e", "ed", "o", "&"],
    following: &[
        "e s.",
        "e ss.",
        "e seg.",
        "e segg.",
        "e seguente",
        "e seguenti",
        "e le seguenti",
    ],
};

impl PageWords {
    /// The words of the language of tag `tag` (`fr-FR`), if they are known.
    pub fn of(tag: &str) -> Option<&'static PageWords> {
        Some(match tag.split('-').next()? {
            "en" => &ENGLISH,
            "fr" => &FRENCH,
            "de" => &GERMAN,
            "es" => &SPANISH,
            "it" => &ITALIAN,
            _ => return None,
        })
    }
}
