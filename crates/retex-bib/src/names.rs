//! Names as biber parses them, for editors: the BibTeX format ("First von
//! Last", "von Last, First", "von Last, Jr, First") and biblatex's
//! extended format (`family=Smith, given=John`).
//!
//! The parts are split at white space at brace level 0 and keep their
//! LaTeX as written (`{\"O}zg{\"u}r`, `{Barnes and Noble}`): to read a
//! value as biber does, decode it first with [`crate::latex::decode`],
//! and show the parts with [`crate::latex::plain`].
//!
//! The items of this module are part of the API kept for editors: they
//! change only in a minor release of retex, noted in its change log.

use crate::biber::names as imp;

/// A name: its parts, each a list of words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Name {
    /// The given names (`Donald E.`).
    pub given: Vec<String>,
    /// The prefix, or "von" part (`van der`).
    pub prefix: Vec<String>,
    /// The family name (`Knuth`).
    pub family: Vec<String>,
    /// The suffix, or "Jr" part (`Jr.`).
    pub suffix: Vec<String>,
}

impl Name {
    /// The family name, its words joined by spaces.
    pub fn family_name(&self) -> String {
        self.family.join(" ")
    }

    /// The given names, their words joined by spaces.
    pub fn given_names(&self) -> String {
        self.given.join(" ")
    }

    fn from_imp(n: imp::Name) -> Name {
        let mut parts = n.parts;
        let mut take = |k: &str| parts.remove(k).unwrap_or_default();
        Name {
            given: take("given"),
            prefix: take("prefix"),
            family: take("family"),
            suffix: take("suffix"),
        }
    }
}

/// A name list (the value of `author` or `editor`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameList {
    /// The names, in order.
    pub names: Vec<Name>,
    /// Whether the list ends with "and others" (shown "et al.").
    pub others: bool,
}

/// A name that cannot be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameError {
    /// The name, as written in the list.
    pub name: String,
    /// What is wrong with it.
    pub kind: NameErrorKind,
}

/// What is wrong with a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameErrorKind {
    /// More than two commas (`a, b, c, d`).
    TooManyCommas,
    /// A comma after an empty part (`Smith, , John`).
    ConsecutiveCommas,
}

impl std::fmt::Display for NameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind {
            NameErrorKind::TooManyCommas => {
                write!(f, "name \"{}\" has too many commas", self.name)
            }
            NameErrorKind::ConsecutiveCommas => {
                write!(
                    f,
                    "name \"{}\" is malformed (consecutive commas)",
                    self.name
                )
            }
        }
    }
}

impl std::error::Error for NameError {}

fn kind(e: imp::NameError) -> NameErrorKind {
    match e {
        imp::NameError::TooManyCommas => NameErrorKind::TooManyCommas,
        imp::NameError::ConsecutiveCommas => NameErrorKind::ConsecutiveCommas,
    }
}

/// Parses a name list: names separated by the word "and" (any case) at
/// brace level 0, "and others" at its end.
pub fn parse_list(s: &str) -> Result<NameList, NameError> {
    let list = imp::parse_list_with(s, imp::DEFAULT_PARTS).map_err(|(name, e)| NameError {
        name,
        kind: kind(e),
    })?;
    Ok(NameList {
        names: list.names.into_iter().map(Name::from_imp).collect(),
        others: list.others,
    })
}

/// Parses one name.
pub fn parse_name(s: &str) -> Result<Name, NameError> {
    imp::parse_name(s)
        .map(Name::from_imp)
        .map_err(|e| NameError {
            name: s.to_owned(),
            kind: kind(e),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        let l = parse_list(
            "Holt, Jr., John and Anna {de la} Quelch and Ludwig van Beethoven and others",
        )
        .unwrap();
        assert!(l.others);
        assert_eq!(l.names.len(), 3);
        assert_eq!(l.names[0].family, ["Holt"]);
        assert_eq!(l.names[0].suffix, ["Jr."]);
        assert_eq!(l.names[0].given, ["John"]);
        assert_eq!(l.names[1].family_name(), "Quelch");
        assert_eq!(l.names[1].given_names(), "Anna {de la}");
        assert_eq!(l.names[2].prefix, ["van"]);
        assert_eq!(l.names[2].family, ["Beethoven"]);
        let n = parse_name("family=Smith, given={John Paul}").unwrap();
        assert_eq!(
            (n.family_name(), n.given_names()),
            ("Smith".into(), "John Paul".into())
        );
        let e = parse_list("A and a, b, c, d").unwrap_err();
        assert_eq!(e.kind, NameErrorKind::TooManyCommas);
        assert_eq!(e.name, "a, b, c, d");
        assert_eq!(
            parse_list("{Barnes and Noble}").unwrap().names[0].family,
            ["{Barnes and Noble}"]
        );
    }
}
