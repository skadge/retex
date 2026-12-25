//! The notation of a transcribed math list.
//!
//! A transcription is `D` or `T` (display style or not) and a list. The
//! elements of a list follow each other, with spaces where they please:
//!
//! | Element | Meaning |
//! |---|---|
//! | `cNAME:N` | character N of the TFM font NAME |
//! | `uN` | the Unicode character N, of an OpenType font; `uBN`, `uIN`, `uXN`: of a bold, italic or bold italic text font |
//! | `nK{nucleus}{sub}{sup}` | a noad of LuaTeX's subtype K; the operators with `\displaylimits` have the subtype for their style, `\limits` or `\nolimits` |
//! | `f0{num}{denom}{left}{right}`, `f1…` | a fraction without and with a rule, its delimiters |
//! | `rK{nucleus}{sub}{sup}{left}{degree}` | a radical of subtype K |
//! | `a{nucleus}{sub}{sup}{top}{bottom}{overlay}` | accents |
//! | `dK{delimiter}` | `\left` (1), `\middle` (2), `\right` (3) |
//! | `sN` | a space of N thousandths of an em |
//! | `b{…}` | a horizontal box: characters, `_` for a space between them, boxes |
//! | `mD{list}`, `mT{list}` | a formula in a box |
//! | `t{o{kS{…}…}…}` | an alignment: rows (`o`) of cells (`k`), whose content is as in a box, at the side S: `l`, `c` or `r` |
//! | `y{…}` | an alignment whose rows are on each other (`\\ooalign`) |
//! | `hN` | after a box with a period: raised by N thousandths of an em |
//! | `?` | something that has no transcription |
//!
//! The support code has decided between the four versions of a
//! `\mathchoice`: they are not in the transcription.

use super::{Side, Variant};

/// An element of a transcription.
#[derive(Clone, Debug, PartialEq)]
pub enum Raw {
    Char(Glyph),
    Noad {
        kind: u8,
        fields: [Vec<Raw>; 3],
    },
    Fraction {
        rule: bool,
        fields: [Vec<Raw>; 4],
    },
    Radical {
        kind: u8,
        fields: [Vec<Raw>; 5],
    },
    Accent([Vec<Raw>; 6]),
    Fence {
        kind: u8,
        delimiter: Vec<Raw>,
    },
    Space(i64),
    Box(Vec<Raw>),
    Blank,
    /// A formula, and whether it is in display style.
    Formula(bool, Vec<Raw>),
    /// An alignment's rows, and a row's cells.
    Table(Vec<Raw>),
    /// The same, whose rows are on each other.
    Overlay(Vec<Raw>),
    Row(Vec<Raw>),
    Cell(Side, Vec<Raw>),
    Raised(i64),
    Unknown,
}

/// A character of a font.
#[derive(Clone, Debug, PartialEq)]
pub enum Glyph {
    Tfm(String, u32),
    Unicode(u32, Variant),
}

/// Lists in lists, at most (a damaged file's have no end).
const DEPTH: usize = 100;

/// The list of transcription `s`, and whether it is in display style.
pub fn parse(s: &str) -> Option<(bool, Vec<Raw>)> {
    let mut p = Parser {
        rest: s.trim(),
        depth: 0,
    };
    let display = p.style()?;
    let list = p.list()?;
    p.rest.is_empty().then_some((display, list))
}

struct Parser<'a> {
    rest: &'a str,
    depth: usize,
}

impl Parser<'_> {
    fn byte(&mut self) -> Option<u8> {
        let b = *self.rest.as_bytes().first()?;
        self.rest = self.rest.get(1..)?;
        Some(b)
    }

    fn style(&mut self) -> Option<bool> {
        match self.byte()? {
            b'D' => Some(true),
            b'T' => Some(false),
            _ => None,
        }
    }

    fn number(&mut self) -> Option<i64> {
        let end = self
            .rest
            .find(|c: char| !(c.is_ascii_digit() || c == '-'))
            .unwrap_or(self.rest.len());
        let (n, rest) = self.rest.split_at(end);
        self.rest = rest;
        n.parse().ok()
    }

    fn kind(&mut self) -> Option<u8> {
        self.number()?.try_into().ok()
    }

    /// `N` lists in braces.
    fn fields<const N: usize>(&mut self) -> Option<[Vec<Raw>; N]> {
        let mut out = [const { Vec::new() }; N];
        for f in &mut out {
            *f = self.braces()?;
        }
        Some(out)
    }

    fn braces(&mut self) -> Option<Vec<Raw>> {
        self.rest = self.rest.strip_prefix('{')?;
        self.depth += 1;
        if self.depth > DEPTH {
            return None;
        }
        let l = self.list()?;
        self.depth -= 1;
        self.rest = self.rest.strip_prefix('}')?;
        Some(l)
    }

    /// The elements up to a closing brace or the end.
    fn list(&mut self) -> Option<Vec<Raw>> {
        let mut out = Vec::new();
        loop {
            self.rest = self.rest.trim_start_matches(' ');
            if self.rest.is_empty() || self.rest.starts_with('}') {
                return Some(out);
            }
            out.push(match self.byte()? {
                b'c' => {
                    let (name, rest) = self.rest.split_once(':')?;
                    self.rest = rest;
                    let code = self.number()?.try_into().ok()?;
                    Raw::Char(Glyph::Tfm(name.to_owned(), code))
                }
                b'u' => {
                    let variant = match self.rest.as_bytes().first()? {
                        b'B' => Variant::Bold,
                        b'I' => Variant::Italic,
                        b'X' => Variant::BoldItalic,
                        _ => Variant::Upright,
                    };
                    if variant != Variant::Upright {
                        self.byte();
                    }
                    Raw::Char(Glyph::Unicode(self.number()?.try_into().ok()?, variant))
                }
                b'n' => Raw::Noad {
                    kind: self.kind()?,
                    fields: self.fields()?,
                },
                b'f' => Raw::Fraction {
                    rule: self.number()? != 0,
                    fields: self.fields()?,
                },
                b'r' => Raw::Radical {
                    kind: self.kind()?,
                    fields: self.fields()?,
                },
                b'a' => Raw::Accent(self.fields()?),
                b'd' => Raw::Fence {
                    kind: self.kind()?,
                    delimiter: self.braces()?,
                },
                b's' => Raw::Space(self.number()?),
                b'b' => Raw::Box(self.braces()?),
                b'_' => Raw::Blank,
                b'm' => {
                    let display = self.style()?;
                    Raw::Formula(display, self.braces()?)
                }
                b't' => Raw::Table(self.braces()?),
                b'y' => Raw::Overlay(self.braces()?),
                b'o' => Raw::Row(self.braces()?),
                b'k' => {
                    let side = match self.byte()? {
                        b'l' => Side::Left,
                        b'c' => Side::Center,
                        b'r' => Side::Right,
                        _ => return None,
                    };
                    Raw::Cell(side, self.braces()?)
                }
                b'h' => Raw::Raised(self.number()?),
                b'?' => Raw::Unknown,
                _ => return None,
            });
        }
    }
}
