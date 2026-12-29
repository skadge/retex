//! What a diagnostic is about ([`Category`]), for programs that group
//! them. The rule that recognises a message (`explain`) knows it; for the
//! others it comes from TeX's or LaTeX's own words, or from the tool.

use retex_engine::diag::{CATEGORY, Diagnostic, Severity};

use crate::Category;

/// Notes that `d` is about `category`.
pub(crate) fn set(d: &mut Diagnostic, category: Category) {
    d.facts
        .push((CATEGORY.to_owned(), category.id().to_owned()));
}

/// What `d` is about, if retex knows.
pub(crate) fn of(d: &Diagnostic) -> Option<Category> {
    if let Some(id) = d.fact(CATEGORY) {
        return Category::from_id(id);
    }
    match d.origin.as_deref()? {
        "accessibility" => Some(Category::Accessibility),
        "print" | "PDF/X" => Some(Category::Print),
        "BibTeX" | "bibtex" | "biber" => Some(Category::Citations),
        // Fonts that the PDF cannot draw (`pdfout`).
        "PDF" => Some(Category::Fonts),
        _ => None,
    }
}

/// What a message of TeX, LaTeX or a package is about, from its words
/// before retex changes them.
pub(crate) fn of_tex_message(d: &Diagnostic) -> Option<Category> {
    if d.severity == Severity::Note {
        return None;
    }
    let m = d.message.as_str();
    let starts = |words: &[&str]| words.iter().any(|w| m.starts_with(w));
    if starts(&["Overfull \\", "Underfull \\"]) {
        return Some(Category::Layout);
    }
    if starts(&[
        "Citation",
        "Empty bibliography",
        "There were undefined citations",
        "Please (re)run Bi",
        "Please rerun BibTeX",
    ]) || (m.starts_with("No file ") && m.contains(".bbl"))
    {
        return Some(Category::Citations);
    }
    if starts(&[
        "Reference `",
        "Hyper reference `",
        "Label `",
        "Label(s) may have changed",
        "There were undefined references",
        "There were multiply-defined labels",
    ]) {
        return Some(Category::References);
    }
    if starts(&["No file ", "I can't find file `"])
        || (m.starts_with("File `") && m.contains("not found"))
    {
        return Some(Category::Files);
    }
    if starts(&[
        "Missing $ inserted",
        "Missing { inserted",
        "Missing } inserted",
        "Missing \\",
        "Extra }",
        "Extra \\right",
        "Extra alignment tab",
        "Too many }'s",
        "Display math should end",
    ]) {
        return Some(Category::Structure);
    }
    match d.origin.as_deref()? {
        "LaTeX Font" | "Package fontspec" => Some(Category::Fonts),
        "Package biblatex" | "Package natbib" => Some(Category::Citations),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_of_messages_that_no_rule_rewords() {
        let of = |origin: Option<&str>, m: &str| {
            let mut d = Diagnostic::new(Severity::Warning, m);
            d.origin = origin.map(str::to_owned);
            of_tex_message(&d).or(super::of(&d)).map(Category::id)
        };
        let latex = Some("LaTeX");
        for (origin, message, category) in [
            (None, "Underfull \\vbox (badness 10000)", Some("layout")),
            (
                latex,
                "Label(s) may have changed. Rerun to get cross-references right.",
                Some("references"),
            ),
            (latex, "No file main.bbl.", Some("citations")),
            (latex, "No file main.toc.", Some("files")),
            (
                Some("LaTeX Font"),
                "Some font shapes were not available, defaults substituted.",
                Some("fonts"),
            ),
            (
                Some("Package biblatex"),
                "Using fall-back BibTeX backend",
                Some("citations"),
            ),
            (Some("BibTeX"), "empty journal in knuth", Some("citations")),
            (
                Some("accessibility"),
                "no document title",
                Some("accessibility"),
            ),
            (Some("PDF/X"), "not a PDF/X-4", Some("print")),
            (Some("print"), "page 1: a thin line", Some("print")),
            (None, "Missing \\cr inserted", Some("structure")),
            (
                Some("Package hyperref"),
                "Token not allowed in a PDF string",
                None,
            ),
            (None, "Undefined references are fun", None),
        ] {
            assert_eq!(of(origin, message), category, "{message}");
        }
    }

    #[test]
    fn names_of_categories() {
        for c in Category::ALL {
            assert_eq!(Category::from_id(c.id()), Some(*c));
        }
        assert_eq!(Category::from_id("other"), None);
    }
}
