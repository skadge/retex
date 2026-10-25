//! Page numbers: their fields and types, as makeindex parses and orders
//! them.
//!
//! A page number is one or more fields separated by `page_compositor`
//! (`II-12`), at most ten. A field's type is decided by its first
//! character: a digit makes an arabic number, a roman digit (`ivxlcdm`,
//! either case) a roman number, another letter an alphabetic one (whose
//! value is that letter's; the characters after it are ignored).
//!
//! Observed: a field starting with a roman digit takes the type of the
//! previous page number's first field when that was roman or alphabetic
//! of the same case (alphabetic only for a single letter or what is not a
//! roman number); otherwise a single `c`, `d`, `l` or `m` is alphabetic,
//! anything else roman.

use crate::style::Style;

/// The type of a page number field, by its letter in `page_precedence`.
pub type Kind = u8;

/// A parsed page number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// As written, for the output.
    pub text: Vec<u8>,
    /// Each field's place on the scale they are compared on, and its
    /// value.
    pub fields: Vec<(i32, i32)>,
    /// Each field's type (`r`, `R`, `n`, `a`, `A`).
    pub kinds: Vec<Kind>,
}

/// The value of a roman digit.
fn roman_value(c: u8) -> Option<i32> {
    Some(match c.to_ascii_lowercase() {
        b'i' => 1,
        b'v' => 5,
        b'x' => 10,
        b'l' => 50,
        b'c' => 100,
        b'd' => 500,
        b'm' => 1000,
        _ => return None,
    })
}

/// The parser of page numbers, which remembers the type of the last one.
#[derive(Default)]
pub struct Parser {
    last: Option<Kind>,
}

impl Parser {
    /// Parses `text` with the style's compositor and precedence, or gives
    /// the error message.
    pub fn parse(&mut self, text: &[u8], style: &Style) -> Result<Page, String> {
        let comp = &style.page_compositor;
        let mut fields = Vec::new();
        let mut kinds = Vec::new();
        let mut pos = 0;
        loop {
            let rest = &text[pos..];
            let end = if comp.is_empty() {
                None
            } else {
                rest.windows(comp.len()).position(|w| w == comp.as_slice())
            };
            let field = &rest[..end.unwrap_or(rest.len())];
            if fields.len() == 10 {
                return Err(format!(
                    "Page number {} has too many fields (max. 10).",
                    String::from_utf8_lossy(rest)
                ));
            }
            let (kind, value) = self.field(field, rest, fields.is_empty(), style)?;
            let base = style.page_offset(kind).unwrap_or(0);
            let key = if kind == b'a' || kind == b'A' {
                base.wrapping_add(value - 1)
            } else {
                base.wrapping_add(value)
            };
            fields.push((key, value));
            kinds.push(kind);
            match end {
                Some(e) => pos += e + comp.len(),
                None => break,
            }
        }
        Ok(Page {
            text: text.to_vec(),
            fields,
            kinds,
        })
    }

    /// One field; `rest` is the page number from this field on, for the
    /// messages.
    fn field(
        &mut self,
        field: &[u8],
        rest: &[u8],
        first_field: bool,
        style: &Style,
    ) -> Result<(Kind, i32), String> {
        let illegal = || {
            format!(
                "Illegal page number {} or page_precedence {}.",
                String::from_utf8_lossy(rest),
                String::from_utf8_lossy(&style.page_precedence)
            )
        };
        // The context of the next page number is the type of this one's
        // first field, set as soon as it is known (a field rejected later
        // keeps it; one without a type clears it).
        let Some(&first) = field.first() else {
            if first_field {
                self.last = None;
            }
            return Err(illegal());
        };
        let kind = if first.is_ascii_digit() {
            b'n'
        } else if roman_value(first).is_some() {
            let upper = first.is_ascii_uppercase();
            let (alpha, roman) = if upper { (b'A', b'R') } else { (b'a', b'r') };
            let all_roman = field
                .iter()
                .all(|&c| roman_value(c).is_some() && c.is_ascii_uppercase() == upper);
            let roman_ok = style.page_offset(roman).is_some();
            let alpha_ok = style.page_offset(alpha).is_some();
            let is_alpha = match self.last {
                _ if roman_ok != alpha_ok => alpha_ok,
                Some(k) if k == alpha => field.len() == 1 || !all_roman,
                Some(k) if k == roman => false,
                _ => field.len() == 1 && !b"ivx".contains(&first.to_ascii_lowercase()),
            };
            if is_alpha { alpha } else { roman }
        } else if first.is_ascii_lowercase() {
            b'a'
        } else if first.is_ascii_uppercase() {
            b'A'
        } else {
            if first_field {
                self.last = None;
            }
            return Err(illegal());
        };
        if first_field {
            self.last = Some(kind);
        }
        if style.page_offset(kind).is_none() {
            return Err(illegal());
        }
        let value = match kind {
            b'n' => {
                let mut v: i32 = 0;
                for (i, &c) in field.iter().enumerate() {
                    if !c.is_ascii_digit() {
                        return Err(format!(
                            "Illegal Arabic digit: position {} in {}.",
                            i + 1,
                            String::from_utf8_lossy(rest)
                        ));
                    }
                    v = v.wrapping_mul(10).wrapping_add(i32::from(c - b'0'));
                }
                v
            }
            b'r' | b'R' => {
                let upper = kind == b'R';
                let mut v: i32 = 0;
                let mut prev = 0;
                for (i, &c) in field.iter().enumerate() {
                    let d = roman_value(c).filter(|_| c.is_ascii_uppercase() == upper);
                    let Some(d) = d else {
                        return Err(format!(
                            "Illegal Roman number: position {} in {}.",
                            i + 1,
                            String::from_utf8_lossy(rest)
                        ));
                    };
                    if prev != 0 && d > prev {
                        v = v.wrapping_add(d - 2 * prev);
                    } else {
                        v = v.wrapping_add(d);
                    }
                    prev = d;
                }
                v
            }
            _ => i32::from(first.to_ascii_lowercase() - b'a' + 1),
        };
        Ok((kind, value))
    }
}
