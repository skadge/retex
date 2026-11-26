//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! Liang hyphenation with LuaTeX semantics.
//!
//! TeX finds hyphenation points with Frank Liang's patterns (Liang, *Word
//! Hy-phen-a-tion by Com-put-er*, 1983; *TeX: The Program* §919–§965): every
//! pattern is a substring with values between its letters; the values of
//! all patterns matching inside `.word.` are combined by taking maxima, and
//! odd values mark hyphenation points. An exception dictionary
//! (`\hyphenation`) overrides the patterns for whole words.
//!
//! LuaTeX keeps that algorithm but changes much around it. This crate
//! implements the per-word part with LuaTeX's behaviour, as given by the
//! LuaTeX manual (chapter *Languages, characters, fonts and glyphs*) and by
//! black-box tests against `luatex` 1.22 (see `tests/`):
//!
//! * Patterns and exceptions are Unicode, and patterns can be added at any
//!   time ([`Language::add_patterns`]). Patterns added in several calls
//!   interact in a specific way ([`trie`] module docs).
//! * Words are matched after hj-code mapping (`\hjcode`, per language),
//!   which the caller does; patterns are taken literally.
//! * Exceptions support `-`, `=` and `{pre}{post}{replace}[n]`
//!   ([`exception`] module docs), and are *not* subject to
//!   `\lefthyphenmin`/`\righthyphenmin`.
//! * A minimum of 0 disables hyphenation, a word shorter than both minima
//!   together is never hyphenated, `\hyphenationmin` sets a minimum word
//!   length per language, and hj codes 1–32 act as character lengths
//!   ([`hyphenate`] module docs).
//!
//! Languages serialize to a compact, position-independent byte layout
//! ([`Language::to_bytes`]) that [`LanguageView`] reads in place, for
//! zero-copy loading from a memory-mapped format file. The [`files`] module
//! parses `language.dat`, `language.dat.lua` and TeX pattern files, and
//! documents how `lualatex` sets up its languages.
//!
//! ## Notes for the engine
//!
//! Word *gathering* and the construction of discretionary nodes belong to
//! the engine. Observations from `luatex` 1.22, with `lang.hyphenate` on
//! character glyph nodes and with `\hbox`es at the TeX level:
//!
//! * The word handed to this crate is made of hj-mapped characters: the
//!   language's hj codes if it has any (`\hjcode`, `lang.sethjcode`, or
//!   `\savinghyphcodes` > 0 when its patterns were loaded), otherwise the
//!   `\lccode`s. Setting one `\hjcode` gives the language its own set,
//!   which then contains only that code: the `\lccode`s are no longer
//!   used for it. Formats store the hj codes.
//! * A character whose hj code is 0 is not part of a word: leading ones are
//!   skipped, and one inside splits the text into separately hyphenated
//!   words (`Abab` with no code for `A` hyphenates as `bab`).
//! * With `\uchyph=0` (stored in each glyph node), a word whose first
//!   letter's hj code differs from the letter is not hyphenated, as in
//!   TeX82 (§897). LaTeX sets `\uchyph=1`.
//! * An explicit hyphen (`\exhyphenchar`) becomes a discretionary
//!   `{-}{}{-}`, and with `\automatichyphenmode=0` (LaTeX's setting) the
//!   parts of a compound word such as `multi-word` are *not* hyphenated by
//!   the patterns. An exception for the whole compound, written with
//!   `{-}{}{-}` or `=` for its hyphens, still applies (LuaTeX manual:
//!   `multi{-}{}{-}word{-}{}{-}boun-daries`).
//! * A word whose first glyph's font has a negative `\hyphenchar` is not
//!   hyphenated (LuaTeX manual). Glyphs in `\nullfont` are never
//!   hyphenated, even after `\hyphenchar\nullfont=45`; with a real (TFM)
//!   font the characters need not exist in the font.
//! * At the TeX level, `\patterns` letters are taken literally (`A1B`
//!   matches only words mapped to `A` and `B`), while `\hyphenation` keys
//!   are mapped through the hj codes or `\lccode`s, at definition time.
//!   Control sequences inside `\hyphenation` are dropped and separate
//!   entries.
//! * An exception discretionary with `[n]` gets the penalty
//!   n × `\exceptionpenalty` when hyphenating a paragraph or box
//!   (`[3]` with `\exceptionpenalty=7` gives 21); `lang.hyphenate` gives it
//!   `\hyphenpenalty` instead.
//! * Words of at least 260 characters are still hyphenated by
//!   `lang.hyphenate` (the manual mentions a limit of 256).

#![forbid(unsafe_code)]

pub mod exception;
pub mod files;
pub mod hyphenate;
mod language;
mod pattern;
pub mod serial;
pub mod trie;
mod words;

pub use exception::{Break, BreakKind, Chars, ExceptionRef, clean, clean_with};
pub use hyphenate::Outcome;
pub use language::{Language, Settings};
pub use serial::LanguageView;

/// Errors of this crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Malformed exception entries (LuaTeX: `! exception syntax error.`).
    /// The other entries of the same call were added.
    #[error("exception syntax error in {0:?}")]
    ExceptionSyntax(Vec<String>),
    /// Serialized language data that is not valid.
    #[error("invalid hyphenation data: {0}")]
    Format(&'static str),
    /// A configuration file that could not be parsed.
    #[error("{what}:{line}: {msg}")]
    Parse {
        /// The kind of file.
        what: &'static str,
        /// The 1-based line number.
        line: usize,
        /// What went wrong.
        msg: String,
    },
}
