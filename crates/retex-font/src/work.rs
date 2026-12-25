//! A limit on the work done for the outlines of a font.
//!
//! Charstrings call subroutines, and composite glyphs other glyphs, up to
//! some depth. In a damaged or malicious font each level can use the next
//! one many times, which takes a time (and makes an outline) exponential
//! in the depth. The interpreters charge the data they read to a [`Work`],
//! each time they read it, and stop when none is left.

use crate::Error;

/// The limit for one glyph. The most complex glyph of some 17000 fonts
/// (TeX Live and Noto) takes 72000.
const GLYPH: usize = 4_000_000;

/// The limit for the glyphs of a font together. The largest of these
/// fonts, with 65535 glyphs, takes 38 million.
const FONT: usize = 400_000_000;

/// The work left, in bytes of charstrings, or bytes and points of `glyf`
/// glyphs.
#[derive(Debug)]
pub struct Work {
    /// `None` once more was asked for than was left.
    left: Option<usize>,
}

impl Work {
    /// The work allowed for drawing one glyph.
    pub fn glyph() -> Work {
        Work { left: Some(GLYPH) }
    }

    /// The work allowed for converting glyphs of a font.
    pub fn font() -> Work {
        Work { left: Some(FONT) }
    }

    /// Charges the visit of a piece of data of `n` units.
    pub fn charge(&mut self, n: usize) -> Result<(), Error> {
        self.left = self
            .left
            .and_then(|left| left.checked_sub(n.saturating_add(1)));
        match self.left {
            Some(_) => Ok(()),
            None => Err(Error::Malformed(
                "glyphs too complex (nested subroutines or components)",
            )),
        }
    }

    /// Whether the limit was exceeded.
    pub fn exceeded(&self) -> bool {
        self.left.is_none()
    }
}
