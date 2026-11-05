//! The `.bbl` file: `write$` fills a line buffer, broken into lines of at
//! most 79 characters at white space when it can be; `newline$` ends the
//! line.
//!
//! A line too long is broken at its last space or tab at most at column
//! 80 (but not in its first three characters), else at its first one
//! after; the next line starts with two spaces. A line without white
//! space stays whole. Trailing white space is dropped, and a line of white
//! space only is not written.

use super::is_white;

const MAX_PRINT_LINE: usize = 79;
const MIN_PRINT_LINE: usize = 3;

/// The output and the current line.
#[derive(Default)]
pub(super) struct Bbl {
    out: Vec<u8>,
    buf: Vec<u8>,
}

impl Bbl {
    /// The bytes written so far.
    pub(super) fn len(&self) -> usize {
        self.out.len() + self.buf.len()
    }

    /// `write$`.
    pub(super) fn write(&mut self, s: &[u8]) {
        self.buf.extend_from_slice(s);
        while self.buf.len() > MAX_PRINT_LINE {
            let mut p = MAX_PRINT_LINE;
            while p >= MIN_PRINT_LINE && !is_white(self.buf[p]) {
                p -= 1;
            }
            if p < MIN_PRINT_LINE {
                match self.buf[MAX_PRINT_LINE + 1..]
                    .iter()
                    .position(|&c| is_white(c))
                {
                    Some(q) => p = MAX_PRINT_LINE + 1 + q,
                    None => return,
                }
            }
            let rest = self.buf.split_off(p + 1);
            self.buf.truncate(p);
            self.output_line();
            self.buf.extend_from_slice(b"  ");
            self.buf.extend_from_slice(&rest);
        }
    }

    /// Writes the line buffer and a line end.
    fn output_line(&mut self) {
        if !self.buf.is_empty() {
            while self.buf.last().is_some_and(|&c| is_white(c)) {
                self.buf.pop();
            }
            if self.buf.is_empty() {
                return;
            }
            self.out.append(&mut self.buf);
        }
        self.out.push(b'\n');
    }

    /// `newline$`.
    pub(super) fn newline(&mut self) {
        self.output_line();
    }

    /// At the end of the run, what is left in the line buffer.
    pub(super) fn flush(&mut self) {
        if !self.buf.is_empty() {
            self.output_line();
        }
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_break_at_spaces() {
        let mut bbl = Bbl::default();
        let words = "word ".repeat(20);
        bbl.write(words.as_bytes());
        bbl.newline();
        let out = String::from_utf8(bbl.into_bytes()).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].len() <= 79);
        assert!(lines[1].starts_with("  word"));
    }
}
