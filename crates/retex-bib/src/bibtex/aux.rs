//! The `.aux` file: `\citation`, `\bibdata`, `\bibstyle` and `\@input`.
//!
//! A command is recognized at the start of a line only: the line up to
//! its first `{` must be one of the four names. The rest of a line after
//! a command's argument is ignored.

use super::{Bibtex, Cite, Scanner, Stop, is_white};
use crate::FileKind;

/// Why an argument could not be scanned.
enum ArgEnd {
    /// The delimiter it ends with.
    Delim(u8),
    /// White space inside it.
    White,
    /// The end of the line, with no `}`.
    Eol,
}

impl Bibtex<'_> {
    /// Reads the `.aux` file and the files it includes. `Err` when the
    /// run cannot go on (no style).
    pub(super) fn read_aux(&mut self, name: &str, data: Vec<u8>) -> Result<(), Stop> {
        let mut stack = vec![Scanner::new(name, data)];
        let (mut citation_seen, mut bibdata_seen, mut bibstyle_seen) = (false, false, false);
        loop {
            let depth = stack.len();
            let Some(sc) = stack.last_mut() else {
                break;
            };
            if !sc.next_line() {
                stack.pop();
                continue;
            }
            let Some(lb) = sc.buf.iter().position(|&c| c == b'{') else {
                continue;
            };
            sc.pos = lb;
            let cmd = sc.buf[..lb].to_vec();
            match cmd.as_slice() {
                b"\\citation" => {
                    citation_seen = true;
                    self.aux_citation(sc);
                }
                b"\\bibdata" => {
                    if bibdata_seen {
                        self.aux_err(sc, "Illegal, another \\bibdata command");
                        continue;
                    }
                    bibdata_seen = true;
                    self.aux_bibdata(sc);
                }
                b"\\bibstyle" => {
                    if bibstyle_seen {
                        self.aux_err(sc, "Illegal, another \\bibstyle command");
                        continue;
                    }
                    bibstyle_seen = true;
                    self.aux_bibstyle(sc);
                }
                b"\\@input" => {
                    if let Some(next) = self.aux_input(sc, depth) {
                        stack.push(next);
                    }
                }
                _ => {}
            }
        }
        let end_err = |bt: &mut Self, msg: &str| {
            bt.log.print(msg);
            bt.log.println(format!("---while reading file {name}"));
            bt.log.mark_error();
        };
        if !citation_seen {
            end_err(self, "I found no \\citation commands");
        }
        if !bibdata_seen {
            end_err(self, "I found no \\bibdata command");
        }
        if !bibstyle_seen {
            end_err(self, "I found no \\bibstyle command");
        } else if self.bst_data.is_none() {
            end_err(self, "I found no style file");
        }
        if self.bst_data.is_none() {
            return Err(Stop::BstDone);
        }
        Ok(())
    }

    /// An error in an `.aux` command; the rest of the command is skipped.
    fn aux_err(&mut self, sc: &Scanner, msg: &str) {
        self.log.print(msg);
        self.aux_err_tail(sc);
    }

    fn aux_err_tail(&mut self, sc: &Scanner) {
        self.log
            .println(format!("---line {} of file {}", sc.line, sc.name));
        Self::print_bad_line(&mut self.log, sc);
        self.log
            .println("I'm skipping whatever remains of this command");
        self.log.mark_error();
    }

    /// Scans an argument up to one of `delims` (from `sc.pos`).
    fn aux_arg(sc: &mut Scanner, delims: &[u8]) -> (Vec<u8>, ArgEnd) {
        let start = sc.pos;
        while let Some(c) = sc.peek() {
            if delims.contains(&c) {
                return (sc.buf[start..sc.pos].to_vec(), ArgEnd::Delim(c));
            }
            if is_white(c) {
                return (sc.buf[start..sc.pos].to_vec(), ArgEnd::White);
            }
            sc.pos += 1;
        }
        (sc.buf[start..].to_vec(), ArgEnd::Eol)
    }

    /// Reports a bad argument end; true if the argument is fine.
    fn aux_arg_ok(&mut self, sc: &Scanner, end: &ArgEnd) -> bool {
        match end {
            ArgEnd::Delim(_) => true,
            ArgEnd::White => {
                self.aux_err(sc, "White space in argument");
                false
            }
            ArgEnd::Eol => {
                self.aux_err(sc, "No \"}\"");
                false
            }
        }
    }

    fn aux_citation(&mut self, sc: &mut Scanner) {
        sc.pos += 1;
        loop {
            let (key, end) = Self::aux_arg(sc, b"},");
            if !self.aux_arg_ok(sc, &end) {
                return;
            }
            if !self.add_citation(sc, key) {
                return;
            }
            if matches!(end, ArgEnd::Delim(b'}')) {
                return;
            }
            sc.pos += 1;
        }
    }

    /// Adds a cited key; false after an error.
    fn add_citation(&mut self, sc: &Scanner, key: Vec<u8>) -> bool {
        if key == b"*" {
            if self.all_entries {
                self.aux_err(sc, "Multiple inclusions of entire database");
                return false;
            }
            self.all_entries = true;
            self.all_marker = self.cites.len();
            return true;
        }
        let lc = key.to_ascii_lowercase();
        if let Some(&i) = self.cite_index.get(&lc) {
            if self.cites[i].key != key {
                self.log.print("Case mismatch error between cite keys ");
                self.log.print(&key);
                self.log.print(" and ");
                let other = self.cites[i].key.clone();
                self.log.print(other);
                self.log.newline();
                self.aux_err_tail(sc);
                return false;
            }
            return true;
        }
        self.cite_index.insert(lc, self.cites.len());
        self.cites.push(Cite {
            key,
            entry: None,
            xrefs: 0,
            by_xref: false,
        });
        true
    }

    fn aux_bibdata(&mut self, sc: &mut Scanner) {
        sc.pos += 1;
        loop {
            let (name, end) = Self::aux_arg(sc, b"},");
            if !self.aux_arg_ok(sc, &end) {
                return;
            }
            let mut file = String::from_utf8_lossy(&name).into_owned();
            if !file.ends_with(".bib") {
                file.push_str(".bib");
            }
            match self.files.read(&file, FileKind::Bib) {
                Some((_, data)) => {
                    self.bib_names.push(file);
                    self.bib_data.push(Some(data));
                }
                None => {
                    self.log
                        .println(format!("I couldn't open database file {file}"));
                    self.aux_err_tail(sc);
                    return;
                }
            }
            if matches!(end, ArgEnd::Delim(b'}')) {
                return;
            }
            sc.pos += 1;
        }
    }

    fn aux_bibstyle(&mut self, sc: &mut Scanner) {
        sc.pos += 1;
        let (name, end) = Self::aux_arg(sc, b"}");
        if !self.aux_arg_ok(sc, &end) {
            return;
        }
        let base = String::from_utf8_lossy(&name).into_owned();
        let file = format!("{base}.bst");
        let found = self.files.read(&file, FileKind::Bst).or_else(|| {
            if base.ends_with(".bst") {
                self.files.read(&base, FileKind::Bst)
            } else {
                None
            }
        });
        match found {
            Some((_, data)) => {
                self.log.println(format!("The style file: {file}"));
                self.log.info_done();
                self.bst_name = Some(file);
                self.bst_data = Some(data);
            }
            None => {
                self.log
                    .println(format!("I couldn't open style file {file}"));
                self.aux_err_tail(sc);
            }
        }
    }

    /// `\@input{file}`: the scanner of the included file, which is at
    /// level `depth`.
    fn aux_input(&mut self, sc: &mut Scanner, depth: usize) -> Option<Scanner> {
        sc.pos += 1;
        let (name, end) = Self::aux_arg(sc, b"}");
        if !self.aux_arg_ok(sc, &end) {
            return None;
        }
        let file = String::from_utf8_lossy(&name).into_owned();
        match self.files.read(&file, FileKind::Aux) {
            Some((_, data)) => {
                self.log
                    .println(format!("A level-{depth} auxiliary file: {file}"));
                self.log.info_done();
                Some(Scanner::new(&file, data))
            }
            None => {
                self.log
                    .println(format!("I couldn't open auxiliary file {file}"));
                self.aux_err_tail(sc);
                None
            }
        }
    }
}
