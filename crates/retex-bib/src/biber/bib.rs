//! BibTeX-format data sources, as biber reads them (through the btparse
//! library): `@string` macros, `#` concatenation, `@comment` skipping its
//! braced text, white space collapsed in values, a syntax error skipping
//! to the next `@` or ending the source. The reading is
//! [`crate::syntax`]'s; this module takes from it what biber uses.

use std::collections::HashMap;

use crate::syntax::{self, Item};

/// An entry as read: its type (lower case), key, fields (names lower
/// case) in order, and line.
#[derive(Debug, Clone)]
pub(crate) struct RawEntry {
    pub ty: String,
    pub key: String,
    pub fields: Vec<(String, String)>,
    pub line: u32,
}

pub(crate) use crate::syntax::Message;

/// What a data source holds.
#[derive(Debug, Default)]
pub(crate) struct BibData {
    pub entries: Vec<RawEntry>,
    pub preambles: Vec<String>,
    pub messages: Vec<Message>,
    /// Keys of entries that did not parse.
    pub bad_entries: Vec<String>,
}

/// The month macros biber predefines.
pub(crate) fn month_macros() -> HashMap<String, String> {
    [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .enumerate()
    .map(|(i, m)| (m.to_string(), (i + 1).to_string()))
    .collect()
}

/// Reads a data source. `macros` holds the `@string` definitions, which
/// carry over between the sources of a section.
pub(crate) fn parse(text: &str, macros: &mut HashMap<String, String>) -> BibData {
    let read = syntax::read(text, macros, false);
    let mut out = BibData {
        messages: read.messages,
        bad_entries: read.bad_entries,
        ..BibData::default()
    };
    for item in &read.file.items {
        match item {
            Item::Entry(e) if e.error.is_none() => {
                let Some(key) = &e.key else { continue };
                let mut fields: Vec<(String, String)> = Vec::with_capacity(e.fields.len());
                for f in &e.fields {
                    // A repeated field: the last value counts.
                    fields.retain(|(k, _)| *k != f.name_lower);
                    fields.push((f.name_lower.clone(), f.value.text.clone()));
                }
                out.entries.push(RawEntry {
                    ty: e.ty_lower.clone(),
                    key: key.text.clone(),
                    fields,
                    line: read.file.position(text, key.span.start).line,
                });
            }
            Item::Preamble(p) if p.error.is_none() => {
                if let Some(v) = &p.value {
                    out.preambles.push(v.text.clone());
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macros_and_concatenation() {
        let mut m = month_macros();
        let d = parse(
            "@string{foo = \"Foo\"}\n@book{a, title = \"a \" # foo # {  b   c } # 1984, month = jan}",
            &mut m,
        );
        let e = &d.entries[0];
        assert_eq!(e.key, "a");
        assert_eq!(e.fields[0], ("title".into(), "a Foo b c 1984".into()));
        assert_eq!(e.fields[1], ("month".into(), "1".into()));
    }

    /// Unbraced values that are not numbers are macro names, undefined
    /// ones a warning (biber: `undefined macro "5230.24"`).
    #[test]
    fn unbraced_values_not_numbers_are_macro_names() {
        let mut m = month_macros();
        let d = parse(
            "@manual{a, number = 5230.24, pages = 257--268, year = 2018, volume = 7 # foo}",
            &mut m,
        );
        let e = &d.entries[0];
        assert_eq!(e.key, "a");
        assert!(
            e.fields.contains(&("year".into(), "2018".into())),
            "{:?}",
            e.fields
        );
        let warnings: Vec<_> = d.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(
            warnings,
            [
                "warning: undefined macro \"5230.24\"",
                "warning: undefined macro \"257--268\"",
                "warning: undefined macro \"foo\"",
            ]
        );
        assert!(d.messages.iter().all(|m| !m.error));
    }
}
