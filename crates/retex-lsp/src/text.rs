//! Open documents: their text, edits, and positions in the encoding the
//! client chose. retex's records count columns in characters; LSP counts
//! UTF-16 code units unless UTF-8 or UTF-32 is negotiated.

/// How LSP positions count the characters of a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    /// Bytes of UTF-8.
    Utf8,
    /// UTF-16 code units (LSP's default).
    #[default]
    Utf16,
    /// Characters.
    Utf32,
}

impl Encoding {
    /// The encoding's name in the protocol.
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "utf-8",
            Encoding::Utf16 => "utf-16",
            Encoding::Utf32 => "utf-32",
        }
    }

    fn width(self, c: char) -> u32 {
        match self {
            Encoding::Utf8 => c.len_utf8() as u32,
            Encoding::Utf16 => c.len_utf16() as u32,
            Encoding::Utf32 => 1,
        }
    }

    /// Character offset `chars` of `line` in this encoding's units (past
    /// the end: the end of the line).
    pub fn units(self, line: &str, chars: usize) -> u32 {
        line.chars().take(chars).map(|c| self.width(c)).sum()
    }

    /// The character offset of `units` of this encoding in `line` (inside
    /// a character: that character; past the end: the end).
    pub fn chars(self, line: &str, units: u32) -> usize {
        let mut n = 0;
        let mut at = 0;
        for c in line.chars() {
            if n >= units {
                break;
            }
            n += self.width(c);
            at += 1;
        }
        at
    }
}

/// An open document.
#[derive(Clone, Debug, Default)]
pub struct Document {
    /// The text.
    pub text: String,
    /// The version the client gave.
    pub version: i32,
}

impl Document {
    /// Line `n` (0-based) without its line ending; empty past the end.
    pub fn line(&self, n: usize) -> &str {
        self.text
            .split('\n')
            .nth(n)
            .map_or("", |l| l.strip_suffix('\r').unwrap_or(l))
    }

    /// The byte offset of position (`line`, `units`).
    fn offset(&self, line: usize, units: u32, enc: Encoding) -> usize {
        let mut start = 0;
        for _ in 0..line {
            match self.text[start..].find('\n') {
                Some(i) => start += i + 1,
                None => return self.text.len(),
            }
        }
        let l = self.line(line);
        let chars = enc.chars(l, units);
        start + l.char_indices().nth(chars).map_or(l.len(), |(i, _)| i)
    }

    /// Replaces the text between two positions by `new`. Returns the
    /// lines replaced (first, last) and how many lines `new` has more
    /// than those (negative: fewer).
    pub fn edit(
        &mut self,
        (l0, c0): (u32, u32),
        (l1, c1): (u32, u32),
        new: &str,
        enc: Encoding,
    ) -> (u32, u32, i64) {
        let a = self.offset(l0 as usize, c0, enc);
        let b = self.offset(l1 as usize, c1, enc).max(a);
        self.text.replace_range(a..b, new);
        let added = new.matches('\n').count() as i64;
        (l0, l1, added - i64::from(l1.saturating_sub(l0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_and_edits() {
        let line = "a é 𝔸 b";
        assert_eq!(Encoding::Utf16.units(line, 5), 6);
        assert_eq!(Encoding::Utf8.units(line, 3), 4);
        assert_eq!(Encoding::Utf32.units(line, 99), 7);
        assert_eq!(Encoding::Utf16.chars(line, 6), 5);
        let mut d = Document {
            text: "one\r\ntwo 𝔸 x\nthree\n".into(),
            version: 1,
        };
        assert_eq!(d.line(0), "one");
        assert_eq!(d.line(1), "two 𝔸 x");
        // Replace "x" (after a surrogate pair) by two lines.
        let r = d.edit((1, 7), (1, 8), "y\nz", Encoding::Utf16);
        assert_eq!(r, (1, 1, 1));
        assert_eq!(d.text, "one\r\ntwo 𝔸 y\nz\nthree\n");
        // Join lines 0 to 2.
        let r = d.edit((0, 3), (2, 0), " ", Encoding::Utf16);
        assert_eq!(r, (0, 2, -2));
        assert_eq!(d.text, "one z\nthree\n");
    }
}
