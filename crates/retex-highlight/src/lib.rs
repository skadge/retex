//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! Syntax highlighting for retex: minted's highlighting, natively.
//!
//! minted (version 3) highlights code with Pygments, through its
//! `latexminted` program run by the shell escape. This crate does the
//! same work in process, without Python: [`highlight`] gives the
//! `.highlight.minted` file of a piece of code (a `MintedVerbatim`
//! environment, in the format of Pygments' LaTeX formatter) and
//! [`style_defs`] the `.style.minted` file of a style.
//!
//! The target is the output of TeX Live's latexminted (which bundles
//! Pygments 2.19), byte for byte, for the languages this crate has lexers
//! for ([`has_lexer`]). It was written by comparing outputs, without
//! reading Pygments' source; `tools/minted/gen-data.py` writes the style
//! and lexer name tables from Pygments' public API (`data/`).

mod filter;
mod format;
mod lexers;
#[allow(dead_code)] // Until the lexers use all of it.
mod scan;
mod style;
pub mod token;

pub use lexers::{has_lexer, is_pygments_lexer, names as lexer_names};
pub use style::{has_style, style_defs};

use token::Tok;

/// One token: its type and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token<'a> {
    /// Its type.
    pub kind: Tok,
    /// Its text.
    pub text: std::borrow::Cow<'a, str>,
}

impl<'a> Token<'a> {
    /// A token of type `kind` with text `text`.
    pub fn new(kind: Tok, text: &'a str) -> Token<'a> {
        Token {
            kind,
            text: std::borrow::Cow::Borrowed(text),
        }
    }
}

/// The case `keywordcase` gives keywords.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Case {
    /// As it is.
    #[default]
    None,
    /// `lower`.
    Lower,
    /// `UPPER`.
    Upper,
    /// `Capitalize`.
    Capitalize,
}

/// The options of a piece of code: minted's `pyopt.*` values.
#[derive(Clone, Debug)]
pub struct Options {
    /// The name of the lexer (a Pygments alias: `python`, `c`, `rust`).
    pub lexer: String,
    /// The prefix of the macros (`PYG`: `\PYG{k}{def}`).
    pub commandprefix: String,
    /// The environment around the code (`MintedVerbatim`).
    pub literalenvname: String,
    /// Characters removed from the start of each line.
    pub gobble: usize,
    /// Characters removed from the start of each line, after `gobble`.
    pub gobblefilter: usize,
    /// Removes the indentation all lines share.
    pub autogobble: bool,
    /// Strips the newlines at the start and the end of the code.
    pub stripnl: bool,
    /// Strips the whitespace at the start and the end of the code.
    pub stripall: bool,
    /// `$...$` in comments is LaTeX math.
    pub mathescape: bool,
    /// Comments are LaTeX (after their first character).
    pub texcomments: bool,
    /// LaTeX between these two characters (outside strings).
    pub escapeinside: Option<(char, char)>,
    /// Merges consecutive tokens of the same type.
    pub tokenmerge: bool,
    /// Words of comments and docstrings that are special (`TODO`).
    pub codetagify: Vec<String>,
    /// The case of keywords.
    pub keywordcase: Case,
    /// Names made keywords of a type (`extrakeywordstype` and the others).
    pub extrakeywords: Vec<(Tok, Vec<String>)>,
    /// PHP: the code starts in PHP, without `<?php`.
    pub startinline: bool,
    /// The part of the code to highlight, between strings.
    pub range: Range,
    /// Pygments' LaTeX formatter's `linenos`: numbered lines
    /// (`numbers=left`), from `linenostart` by `linenostep` (no
    /// `stepnumber` if it is 0). minted 3 numbers lines itself.
    pub linenos: bool,
    /// The first line number with `linenos`.
    pub linenostart: i64,
    /// The step of line numbers with `linenos`.
    pub linenostep: i64,
    /// Pygments' LaTeX formatter's `verboptions`: more options of the
    /// environment, after the others.
    pub verboptions: String,
}

/// minted's `rangestartstring`, `rangestartafterstring`,
/// `rangestopstring` and `rangestopbeforestring`, and their `…line`
/// variants (minted 3.8), which take whole lines.
#[derive(Clone, Debug, Default)]
pub struct Range {
    /// `rangestartstring`: from the string.
    pub start: String,
    /// `rangestartafterstring`: from after the string.
    pub start_after: String,
    /// `rangestopstring`: up to the end of the string.
    pub stop: String,
    /// `rangestopbeforestring`: up to the string.
    pub stop_before: String,
    /// `rangestartstringline`: from the start of the line of the string.
    pub start_line: String,
    /// `rangestartafterstringline`: from the line after the string's.
    pub start_after_line: String,
    /// `rangestopstringline`: up to the end of the line of the string.
    pub stop_line: String,
    /// `rangestopbeforestringline`: up to the end of the line before the
    /// string's.
    pub stop_before_line: String,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            lexer: String::new(),
            commandprefix: "PYG".to_owned(),
            literalenvname: "MintedVerbatim".to_owned(),
            gobble: 0,
            gobblefilter: 0,
            autogobble: false,
            stripnl: false,
            stripall: false,
            mathescape: false,
            texcomments: false,
            escapeinside: None,
            tokenmerge: true,
            codetagify: Vec::new(),
            keywordcase: Case::None,
            extrakeywords: Vec::new(),
            startinline: false,
            range: Range::default(),
            linenos: false,
            linenostart: 1,
            linenostep: 1,
            verboptions: String::new(),
        }
    }
}

/// Why a piece of code could not be highlighted.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// Not a lexer of Pygments.
    #[error("Pygments lexer \"{0}\" is unknown")]
    UnknownLexer(String),
    /// A range option whose string is not in the code.
    #[error("Failed to find string for \"{0}\"")]
    Range(String),
    /// An option retex does not have.
    #[error("retex does not support option \"{0}\"")]
    Unsupported(String),
    /// An option with a value it cannot have.
    #[error("invalid value \"{value}\" for option \"{key}\"")]
    InvalidOption {
        /// The option.
        key: String,
        /// Its value.
        value: String,
    },
}

impl Options {
    /// Sets option `key` (a `pyopt.*` key, without the prefix) from
    /// minted's value. Options that make no difference here are
    /// accepted and ignored (`encoding`, `python3`, ...).
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), Error> {
        let invalid = || Error::InvalidOption {
            key: key.to_owned(),
            value: value.to_owned(),
        };
        let boolean = || match value {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(invalid()),
        };
        let words = || {
            value
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        match key {
            "lexer" => self.lexer = value.to_owned(),
            "commandprefix" => self.commandprefix = value.to_owned(),
            "literalenvname" => self.literalenvname = value.to_owned(),
            "gobble" => self.gobble = value.parse().map_err(|_| invalid())?,
            // Observed to remove characters as `gobble` does.
            "gobblefilter" => self.gobblefilter = value.parse().map_err(|_| invalid())?,
            "rangeregex" if !value.is_empty() => return Err(Error::Unsupported(key.to_owned())),
            "autogobble" => self.autogobble = boolean()?,
            "stripnl" => self.stripnl = boolean()?,
            "stripall" => self.stripall = boolean()?,
            "mathescape" => self.mathescape = boolean()?,
            "texcomments" => self.texcomments = boolean()?,
            "tokenmerge" => self.tokenmerge = boolean()?,
            "startinline" => self.startinline = boolean()?,
            "linenos" => self.linenos = boolean()?,
            "linenostart" => self.linenostart = value.parse().map_err(|_| invalid())?,
            "linenostep" => self.linenostep = value.parse().map_err(|_| invalid())?,
            "verboptions" => self.verboptions = value.to_owned(),
            "escapeinside" => {
                let mut c = value.chars();
                self.escapeinside = match (c.next(), c.next(), c.next()) {
                    (None, _, _) => None,
                    (Some(l), Some(r), None) => Some((l, r)),
                    _ => return Err(invalid()),
                };
            }
            "codetagify" => self.codetagify = words(),
            "keywordcase" => {
                self.keywordcase = match value {
                    "none" | "" => Case::None,
                    "lower" => Case::Lower,
                    "upper" => Case::Upper,
                    "capitalize" => Case::Capitalize,
                    _ => return Err(invalid()),
                }
            }
            "rangestartstring" => self.range.start = value.to_owned(),
            "rangestartafterstring" => self.range.start_after = value.to_owned(),
            "rangestopstring" => self.range.stop = value.to_owned(),
            "rangestopbeforestring" => self.range.stop_before = value.to_owned(),
            "rangestartstringline" => self.range.start_line = value.to_owned(),
            "rangestartafterstringline" => self.range.start_after_line = value.to_owned(),
            "rangestopstringline" => self.range.stop_line = value.to_owned(),
            "rangestopbeforestringline" => self.range.stop_before_line = value.to_owned(),
            k if k.starts_with("extrakeywords") => {
                let kind = match &k["extrakeywords".len()..] {
                    "" => token::KEYWORD,
                    "constant" => token::KEYWORD_CONSTANT,
                    "declaration" => token::KEYWORD_DECLARATION,
                    "namespace" => token::KEYWORD_NAMESPACE,
                    "pseudo" => token::KEYWORD_PSEUDO,
                    "reserved" => token::KEYWORD_RESERVED,
                    "type" => token::KEYWORD_TYPE,
                    _ => return Ok(()),
                };
                self.extrakeywords.retain(|(t, _)| *t != kind);
                let w = words();
                if !w.is_empty() {
                    self.extrakeywords.push((kind, w));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// The tokens of `code` with lexer `lexer` (before the options' filters).
pub fn tokens<'a>(lexer: &str, code: &'a str) -> Result<Vec<Token<'a>>, Error> {
    let lex = lexers::find(lexer).ok_or_else(|| Error::UnknownLexer(lexer.to_owned()))?;
    let mut out = Vec::new();
    lex(code, &mut out);
    Ok(out)
}

/// Highlights `code` with `opts`: the text of minted's
/// `.highlight.minted` file. A lexer of Pygments retex has no lexer for
/// highlights nothing (as Pygments' `text` lexer).
pub fn highlight(code: &str, opts: &Options) -> Result<String, Error> {
    let lex = match lexers::find(&opts.lexer) {
        Some(l) => l,
        None if is_pygments_lexer(&opts.lexer) => lexers::find("text").expect("text lexer"),
        None => return Err(Error::UnknownLexer(opts.lexer.clone())),
    };
    let mut code = filter::prepare(code, opts)?;
    // As Pygments' lexers do (`ensurenl`).
    if !code.ends_with('\n') {
        code.push('\n');
    }
    let toks = filter::lex(lex, &code, opts);
    Ok(format::latex(&toks, opts))
}
