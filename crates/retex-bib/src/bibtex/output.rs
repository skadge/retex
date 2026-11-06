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
    /// Where the search for white space after column 80 resumes: the
    /// line holds none before (a long word written in pieces is not
    /// searched again for each piece).
    searched: usize,
}

impl Bbl {
    /// The bytes written so far.
    pub(super) fn len(&self) -> usize {
        self.out.len() + self.buf.len()
    }

    /// `write$`.
    pub(super) fn write(&mut self, s: &[u8]) {
        self.buf.extend_from_slice(s);
        // The lines are cut from `st` on and the buffer drained once, so
        // that a long buffer broken into many lines is not copied for each.
        let mut st = 0;
        while self.buf.len() - st > MAX_PRINT_LINE {
            let line = &self.buf[st..];
            let mut p = MAX_PRINT_LINE;
            while p >= MIN_PRINT_LINE && !is_white(line[p]) {
                p -= 1;
            }
            if p < MIN_PRINT_LINE {
                let from = (MAX_PRINT_LINE + 1).max(self.searched.saturating_sub(st));
                match line[from..].iter().position(|&c| is_white(c)) {
                    Some(q) => p = from + q,
                    None => {
                        self.searched = line.len();
                        break;
                    }
                }
            }
            self.searched = 0;
            self.emit_line(st, st + p);
            // The next line: two spaces, then what follows the break (the
            // two bytes before it are written out already).
            st += p - 1;
            self.buf[st] = b' ';
            self.buf[st + 1] = b' ';
        }
        if st > 0 {
            self.buf.drain(..st);
            self.searched = self.searched.saturating_sub(st);
        }
    }

    /// Writes `buf[a..b]` without its trailing white space and a line end,
    /// unless it is white space only.
    fn emit_line(&mut self, a: usize, mut b: usize) {
        while b > a && is_white(self.buf[b - 1]) {
            b -= 1;
        }
        if b > a {
            self.out.extend_from_slice(&self.buf[a..b]);
            self.out.push(b'\n');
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
        self.searched = 0;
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

    /// The former `write$`, which copied the rest of the buffer at each
    /// break and searched a long word again for each piece.
    fn write_simple(buf: &mut Vec<u8>, out: &mut Vec<u8>, s: &[u8]) {
        let line_out = |buf: &mut Vec<u8>, out: &mut Vec<u8>| {
            if !buf.is_empty() {
                while buf.last().is_some_and(|&c| is_white(c)) {
                    buf.pop();
                }
                if buf.is_empty() {
                    return;
                }
                out.append(buf);
            }
            out.push(b'\n');
        };
        buf.extend_from_slice(s);
        while buf.len() > MAX_PRINT_LINE {
            let mut p = MAX_PRINT_LINE;
            while p >= MIN_PRINT_LINE && !is_white(buf[p]) {
                p -= 1;
            }
            if p < MIN_PRINT_LINE {
                match buf[MAX_PRINT_LINE + 1..].iter().position(|&c| is_white(c)) {
                    Some(q) => p = MAX_PRINT_LINE + 1 + q,
                    None => return,
                }
            }
            let rest = buf.split_off(p + 1);
            buf.truncate(p);
            line_out(buf, out);
            buf.extend_from_slice(b"  ");
            buf.extend_from_slice(&rest);
        }
    }

    #[test]
    fn write_breaks_as_before() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for run in 0..300 {
            // Some runs with long words (white space rare).
            let sparse = if run % 2 == 0 { 9 } else { 150 };
            let mut bbl = Bbl::default();
            let (mut buf, mut out) = (Vec::new(), Vec::new());
            for _ in 0..next(60) {
                let piece: Vec<u8> = (0..next(200))
                    .map(|_| match next(sparse) {
                        0 => b' ',
                        1 => b'\t',
                        2 if next(4) == 0 => b'\n',
                        _ => b'a' + next(26) as u8,
                    })
                    .collect();
                if next(10) == 0 {
                    bbl.newline();
                    if !buf.is_empty() {
                        while buf.last().is_some_and(|&c| is_white(c)) {
                            buf.pop();
                        }
                        if buf.is_empty() {
                            continue;
                        }
                        out.append(&mut buf);
                    }
                    out.push(b'\n');
                } else {
                    bbl.write(&piece);
                    write_simple(&mut buf, &mut out, &piece);
                }
                assert_eq!(bbl.len(), out.len() + buf.len());
            }
            bbl.flush();
            if !buf.is_empty() {
                while buf.last().is_some_and(|&c| is_white(c)) {
                    buf.pop();
                }
                if !buf.is_empty() {
                    out.append(&mut buf);
                    out.push(b'\n');
                }
            }
            assert_eq!(bbl.into_bytes(), out);
        }
    }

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
