//! The engine a document's source is written for, and its tests for the
//! engine, for the hints that apply to one engine only.

use super::{Line, package_loads};

/// Whether `text` is written for LuaLaTeX (or XeLaTeX): it loads fontspec
/// or a package built on it.
pub(super) fn written_for_lua(text: &str) -> bool {
    package_loads(text).iter().any(|p| {
        matches!(
            p.name.as_str(),
            "fontspec" | "unicode-math" | "polyglossia" | "luacode" | "luatexja-fontspec"
        )
    })
}

/// The tests for the engine (`\ifluatex … \else … \fi`) that the source
/// is in: their branches are written for different engines, and advice for
/// one engine does not apply to them.
#[derive(Default)]
pub(super) struct EngineTests {
    /// The conditionals open since the outermost test for the engine,
    /// that one included.
    depth: usize,
}

impl EngineTests {
    pub(super) fn inside(&self) -> bool {
        self.depth > 0
    }

    /// Reads characters `from..to` of the code of `line`.
    pub(super) fn read(&mut self, line: &Line, from: usize, to: usize) {
        let mut i = from;
        while let Some((name, end)) = control_word(line, i, to) {
            i = end;
            match name.as_str() {
                // `\newif\ifluatex` defines a conditional.
                "newif" => i = control_word(line, i, to).map_or(i, |w| w.1),
                "fi" => self.depth = self.depth.saturating_sub(1),
                // Not closed by \fi.
                "ifthenelse" | "iff" => {}
                _ if name.starts_with("if")
                    && (self.inside() || tests_engine(line, &name, end)) =>
                {
                    self.depth += 1;
                }
                _ => {}
            }
        }
    }
}

/// The first control word in characters `from..to` of `line`, and where
/// it ends.
fn control_word(line: &Line, from: usize, to: usize) -> Option<(String, usize)> {
    let mut i = from;
    while i < to {
        if line.chars[i] != '\\' {
            i += 1;
            continue;
        }
        let name: String = line.chars[i + 1..to]
            .iter()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        if !name.is_empty() {
            let end = i + 1 + name.len();
            return Some((name, end));
        }
        i += 2;
    }
    None
}

/// Whether the conditional `name`, which ends at character `end`, tests
/// for the engine: iftex's (`\ifluatex`, `\ifPDFTeX`, `\iftutex`) and
/// those named like them, `\ifpdf`, and `\ifdefined` or `\ifx` with a
/// primitive that some engines lack.
fn tests_engine(line: &Line, name: &str, end: usize) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == "ifpdf"
        || ["luatex", "luahbtex", "pdftex", "xetex", "tutex"]
            .iter()
            .any(|e| lower.contains(e))
    {
        return true;
    }
    let operands = match name {
        "ifdefined" => 1,
        "ifx" => 2,
        _ => return false,
    };
    let mut i = end;
    for _ in 0..operands {
        let Some((word, next)) = control_word(line, i, line.code) else {
            break;
        };
        if matches!(
            word.as_str(),
            "directlua"
                | "luatexversion"
                | "pdfoutput"
                | "pdftexversion"
                | "XeTeXversion"
                | "XeTeXrevision"
        ) {
            return true;
        }
        i = next;
    }
    false
}

#[cfg(test)]
mod tests {
    fn messages(text: &str) -> Vec<String> {
        super::super::file_hints("./t.tex", text, false, &[])
            .into_iter()
            .map(|h| h.message)
            .collect()
    }

    /// Issue #122: the encodings in the branches of a test for the engine.
    #[test]
    fn encodings_in_tests_for_the_engine() {
        let enc = "\\usepackage[utf8]{inputenc}\n\\usepackage[T1]{fontenc}\n";
        for test in [
            "\\ifluatex",
            "\\ifLuaTeX",
            "\\iftutex",
            "\\ifxetexorluatex",
            "\\ifdefined\\directlua",
            "\\ifx\\directlua\\undefined",
            "\\ifx\\undefined\\pdfoutput",
        ] {
            let text = format!("{test}\n\\usepackage{{fontspec}}\n\\else\n{enc}\\fi\n");
            assert!(messages(&text).is_empty(), "{test}");
            // The lines after the \fi have their hints.
            assert_eq!(messages(&format!("{text}{enc}")).len(), 2, "{test}");
        }
        // Conditionals inside the test, and all on one line.
        let nested = "\\ifluatex\\usepackage{fontspec}\\else\n\\ifdraft x\\fi\n";
        assert!(messages(&format!("{nested}{enc}\\fi\n")).is_empty());
        assert_eq!(
            messages("\\ifpdftex\\usepackage[utf8]{inputenc}\\fi \\usepackage[utf8]{inputenc}\n")
                .len(),
            1
        );
        // Other conditionals, a definition, and a test in a comment.
        for other in ["\\ifdraft", "\\newif\\ifluatex", "% \\ifluatex"] {
            assert_eq!(
                messages(&format!("{other}\n\\usepackage[utf8]{{inputenc}}\n")).len(),
                1,
                "{other}"
            );
        }
    }
}
