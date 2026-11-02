//! The lexers, and the names of Pygments' lexers.
//!
//! A lexer splits code into tokens whose texts, put together, are the
//! code. Each one reproduces the tokens of a Pygments lexer, as observed
//! (`tools/minted/tok.py` shows Pygments' tokens of a file).

use crate::Token;

mod bash;
mod c;
mod go;
mod java;
mod javascript;
mod json;
mod julia;
mod markdown;
mod matlab;
mod python;
mod r;
mod rust;
mod tex;
mod text;
mod typescript;
mod xml;
mod yaml;

/// A lexer: pushes the tokens of the code.
pub type Lex = for<'a> fn(&'a str, &mut Vec<Token<'a>>);

/// The lexers retex has, by the first name of their Pygments lexer.
const LEXERS: &[(&str, Lex)] = &[
    ("bash", bash::lex),
    ("c", c::lex_c),
    ("cpp", c::lex_cpp),
    ("cuda", c::lex_cuda),
    ("go", go::lex),
    ("java", java::lex),
    ("javascript", javascript::lex),
    ("json", json::lex),
    ("julia", julia::lex),
    ("markdown", markdown::lex),
    ("matlab", matlab::lex),
    ("python", python::lex),
    ("rust", rust::lex),
    ("splus", r::lex),
    ("tex", tex::lex),
    ("text", text::lex),
    ("typescript", typescript::lex),
    ("xml", xml::lex),
    ("yaml", yaml::lex),
];

/// Every lexer's names (aliases), one lexer per line, first the name
/// this crate knows it by.
const NAMES: &str = include_str!("../../data/lexers.txt");

/// The first name of the Pygments lexer of name `name`.
fn canonical(name: &str) -> Option<&'static str> {
    let name = name.to_lowercase();
    NAMES
        .lines()
        .filter(|l| !l.starts_with('#'))
        .find(|l| l.split(' ').any(|a| a == name))
        .and_then(|l| l.split(' ').next())
}

/// The lexer of name `name` (any of the Pygments lexer's names).
pub fn find(name: &str) -> Option<Lex> {
    let first = canonical(name)?;
    LEXERS.iter().find(|(n, _)| *n == first).map(|(_, l)| *l)
}

/// The names (aliases) of the lexers retex has.
pub fn names() -> impl Iterator<Item = &'static str> {
    NAMES
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter(|l| {
            let first = l.split(' ').next().unwrap_or("");
            LEXERS.iter().any(|(n, _)| *n == first)
        })
        .flat_map(|l| l.split(' '))
}

/// Whether retex has a lexer for Pygments' lexer `name`.
pub fn has_lexer(name: &str) -> bool {
    find(name).is_some()
}

/// Whether Pygments has a lexer of name `name`.
pub fn is_pygments_lexer(name: &str) -> bool {
    canonical(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_lexers() {
        let n: Vec<_> = super::names().collect();
        assert!(n.contains(&"python") && n.contains(&"py") && n.contains(&"rust"));
        assert!(!n.contains(&"ruby"));
    }

    #[test]
    fn names() {
        assert!(is_pygments_lexer("Python3"));
        assert!(is_pygments_lexer("text"));
        assert!(!is_pygments_lexer("nosuchlang"));
        assert_eq!(canonical("py"), Some("python"));
        assert!(has_lexer("text"));
    }

    /// Every lexer gives back its code, for any code.
    #[test]
    fn lossless() {
        let samples = [
            "",
            "\n",
            "x = 1\n",
            "/* unterminated\n",
            "\"unterminated\n'\\",
            "#include <a>\n#define X \\\n  1\n",
            "fn é() { «ü» }\r\n\t\0\x7f",
            "<?php ?> <a href='x'>&amp;</a> ${x} `y` $(z) @{w}",
            "1e 0x 0b2 1.2.3 1__2 'a' '\\u{1F600}' r#\"x\"# b'\\x00'",
        ];
        for (name, lex) in LEXERS {
            for s in samples {
                let mut out = Vec::new();
                lex(s, &mut out);
                let back: String = out.iter().map(|t| &*t.text).collect();
                assert_eq!(back, s, "lexer {name}");
            }
        }
    }
}
