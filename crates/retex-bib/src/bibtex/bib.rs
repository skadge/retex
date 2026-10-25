//! The databases, read by the style's `READ` command, and what follows
//! it: cross-references, `-min-crossrefs`, the citations without entries.
//!
//! Only the fields of the entries that are stored (cited, or all of them
//! with `\citation{*}`) are evaluated: macros in other entries are not
//! even looked up. White space in field values is collapsed to single
//! spaces, and removed at the ends.

use std::rc::Rc;

use super::{Bibtex, Cite, Entry, Scanner, Stop, Sym, is_id_char, is_white};

/// An error that skips the rest of an entry or command (reported), or
/// the end of the file inside one (reported too).
enum BibErr {
    Skip,
    Eof,
}

type R<T> = Result<T, BibErr>;

/// Where a value being scanned goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Nowhere,
    Preamble,
    Macro,
    /// A field of an entry.
    Field,
}

impl Bibtex<'_> {
    /// `READ`: the databases, then cross-references and missing entries.
    pub(super) fn read_databases(&mut self) -> Result<(), Stop> {
        for i in 0..self.bib_names.len() {
            let name = self.bib_names[i].clone();
            self.log
                .println(format!("Database file #{}: {}", i + 1, name));
            self.log.info_done();
            let data = self.bib_data[i].take().unwrap_or_default();
            let mut sc = Scanner::new(&name, data);
            self.read_bib(&mut sc);
        }
        self.after_read();
        Ok(())
    }

    fn read_bib(&mut self, sc: &mut Scanner) {
        loop {
            // Up to the next `@`.
            loop {
                if let Some(p) = sc.buf[sc.pos..].iter().position(|&c| c == b'@') {
                    sc.pos += p;
                    break;
                }
                if !sc.next_line() {
                    return;
                }
            }
            sc.pos += 1;
            match self.bib_command_or_entry(sc) {
                Ok(()) | Err(BibErr::Skip) => {}
                Err(BibErr::Eof) => return,
            }
        }
    }

    /// Skips white space across lines; false at the end of the file.
    fn eat_bib_white(sc: &mut Scanner) -> bool {
        loop {
            while sc.peek().is_some_and(is_white) {
                sc.pos += 1;
            }
            if !sc.at_eol() {
                return true;
            }
            if !sc.next_line() {
                return false;
            }
        }
    }

    fn eat_white_eof(&mut self, sc: &mut Scanner) -> R<()> {
        if Self::eat_bib_white(sc) {
            Ok(())
        } else {
            self.log.print("Illegal end of database file");
            self.bib_err_print(sc, true);
            Err(BibErr::Eof)
        }
    }

    /// `---line N of file F`, the line, and the skip message; `entry`
    /// says what is skipped.
    fn bib_err_print(&mut self, sc: &Scanner, entry: bool) {
        self.log
            .println(format!("---line {} of file {}", sc.line, sc.name));
        Self::print_bad_line(&mut self.log, sc);
        if entry {
            self.log
                .println("I'm skipping whatever remains of this entry");
        } else {
            self.log
                .println("I'm skipping whatever remains of this command");
        }
        self.log.mark_error();
    }

    fn bib_err(&mut self, sc: &Scanner, entry: bool, msg: impl AsRef<[u8]>) -> BibErr {
        self.log.print(msg);
        self.bib_err_print(sc, entry);
        BibErr::Skip
    }

    fn bib_warn(&mut self, sc: &Scanner) {
        self.log
            .println(format!("--line {} of file {}", sc.line, sc.name));
        self.log.mark_warning();
    }

    /// Scans an identifier ended by white space, the end of the line or
    /// one of `delims`; reports `what` is missing otherwise.
    fn bib_id(&mut self, sc: &mut Scanner, delims: &[u8], what: &str, entry: bool) -> R<Vec<u8>> {
        let start = sc.pos;
        if !sc.peek().is_some_and(|c| c.is_ascii_digit()) {
            while sc.peek().is_some_and(is_id_char) {
                sc.pos += 1;
            }
        }
        if sc.pos == start {
            self.log.print("You're missing ");
            return Err(self.bib_err(sc, entry, what));
        }
        match sc.peek() {
            None => {}
            Some(c) if is_white(c) || delims.contains(&c) => {}
            Some(c) => {
                self.log.print([b'"', c, b'"']);
                self.log.print(" immediately follows ");
                return Err(self.bib_err(sc, entry, what));
            }
        }
        Ok(sc.buf[start..sc.pos].to_vec())
    }

    fn bib_command_or_entry(&mut self, sc: &mut Scanner) -> R<()> {
        self.eat_white_eof(sc)?;
        let mut ty = self.bib_id(sc, b"{(", "an entry type", true)?;
        ty.make_ascii_lowercase();
        let start = sc.pos - ty.len();
        sc.buf[start..sc.pos].make_ascii_lowercase();
        match ty.as_slice() {
            b"comment" => Ok(()),
            b"preamble" => {
                let close = self.open_delim(sc, false)?;
                self.eat_white_eof(sc)?;
                let value = self.field_value(sc, close, Target::Preamble, false)?;
                if let Some(v) = value {
                    self.preamble.extend_from_slice(&v);
                }
                if sc.peek() != Some(close) {
                    return Err(self.bib_err(
                        sc,
                        false,
                        format!("I was expecting a `{}'", close as char),
                    ));
                }
                sc.pos += 1;
                Ok(())
            }
            b"string" => {
                let close = self.open_delim(sc, false)?;
                self.eat_white_eof(sc)?;
                let mut name = self.bib_id(sc, b"=", "a string name", false)?;
                name.make_ascii_lowercase();
                let start = sc.pos - name.len();
                sc.buf[start..sc.pos].make_ascii_lowercase();
                self.eat_white_eof(sc)?;
                if sc.peek() != Some(b'=') {
                    return Err(self.bib_err(sc, false, "I was expecting an \"=\""));
                }
                sc.pos += 1;
                self.eat_white_eof(sc)?;
                let value = self.field_value(sc, close, Target::Macro, false)?;
                if let Some(v) = value {
                    self.macros.insert(name, Rc::from(v));
                }
                if sc.peek() != Some(close) {
                    return Err(self.bib_err(
                        sc,
                        false,
                        format!("I was expecting a `{}'", close as char),
                    ));
                }
                sc.pos += 1;
                Ok(())
            }
            _ => self.bib_entry(sc, ty),
        }
    }

    /// `{` or `(`: the matching closing delimiter.
    fn open_delim(&mut self, sc: &mut Scanner, entry: bool) -> R<u8> {
        self.eat_white_eof(sc)?;
        let close = match sc.peek() {
            Some(b'{') => b'}',
            Some(b'(') => b')',
            _ => return Err(self.bib_err(sc, entry, "I was expecting a `{' or a `('")),
        };
        sc.pos += 1;
        Ok(close)
    }

    fn bib_entry(&mut self, sc: &mut Scanner, ty: Vec<u8>) -> R<()> {
        let close = self.open_delim(sc, true)?;
        self.eat_white_eof(sc)?;
        let start = sc.pos;
        while let Some(c) = sc.peek() {
            if c == b',' || is_white(c) || (close == b'}' && c == b'}') {
                break;
            }
            sc.pos += 1;
        }
        let key = sc.buf[start..sc.pos].to_vec();
        let lc = key.to_ascii_lowercase();
        let cite = match self.cite_index.get(&lc) {
            Some(&c) => {
                if self.cites[c].entry.is_some() {
                    return Err(self.bib_err(sc, true, "Repeated entry"));
                }
                Some(c)
            }
            None if self.all_entries || self.xref_pending.contains(&lc) => {
                let c = self.cites.len();
                let by_xref = !self.all_entries;
                self.cite_index.insert(lc, c);
                self.cites.push(Cite {
                    key: key.clone(),
                    entry: None,
                    xrefs: 0,
                    by_xref,
                });
                Some(c)
            }
            None => None,
        };
        let entry = cite.map(|c| {
            let fn_ty = match self.syms.get(&ty) {
                Some(&Sym::Wizard(f)) => Some(f),
                _ => None,
            };
            let e = self.entries.len();
            self.entries.push(Entry {
                ty: fn_ty,
                type_name: ty.clone(),
                fields: vec![None; self.field_names.len()],
                ints: vec![0; self.int_entry_names.len()],
                strs: vec![Rc::from(&b""[..]); self.str_entry_names.len()],
            });
            self.cites[c].entry = Some(e);
            if fn_ty.is_none() {
                self.log.print("Warning--entry type for \"");
                self.log.print(&key);
                self.log.print("\" isn't style-file defined");
                self.log.newline();
                self.bib_warn(sc);
            }
            e
        });
        self.eat_white_eof(sc)?;
        while sc.peek() != Some(close) {
            if sc.peek() != Some(b',') {
                return Err(self.bib_err(
                    sc,
                    true,
                    format!("I was expecting a `,' or a `{}'", close as char),
                ));
            }
            sc.pos += 1;
            self.eat_white_eof(sc)?;
            if sc.peek() == Some(close) {
                break;
            }
            let field = self.bib_id(sc, b"=", "a field name", true)?;
            let mut target = Target::Nowhere;
            let mut field_num = None;
            if let Some(e) = entry {
                let start = sc.pos - field.len();
                sc.buf[start..sc.pos].make_ascii_lowercase();
                let lc = field.to_ascii_lowercase();
                if let Some(&Sym::Field(f)) = self.syms.get(&lc) {
                    if self.entries[e].fields[f].is_some() {
                        self.log.print("Warning--I'm ignoring ");
                        self.log.print(&key);
                        self.log.print("'s extra \"");
                        self.log.print(&lc);
                        self.log.println("\" field");
                        self.bib_warn(sc);
                    } else {
                        target = Target::Field;
                        field_num = Some(f);
                    }
                }
            }
            self.eat_white_eof(sc)?;
            if sc.peek() != Some(b'=') {
                return Err(self.bib_err(sc, true, "I was expecting an \"=\""));
            }
            sc.pos += 1;
            self.eat_white_eof(sc)?;
            let value = self.field_value(sc, close, target, true)?;
            if let (Some(e), Some(f), Some(v)) = (entry, field_num, value) {
                if f == 0 {
                    self.note_crossref(&v);
                }
                self.entries[e].fields[f] = Some(Rc::from(v));
            }
        }
        sc.pos += 1;
        Ok(())
    }

    /// A crossref field of a stored entry: its target, if not cited, is
    /// stored when the database has it after this entry.
    fn note_crossref(&mut self, target: &[u8]) {
        let lc = target.to_ascii_lowercase();
        if !self.cite_index.contains_key(&lc) && self.xref_pending.insert(lc) {
            self.xref_order.push(target.to_vec());
        }
    }

    /// A field value: tokens joined by `#`, then white space. `None`
    /// when not stored.
    fn field_value(
        &mut self,
        sc: &mut Scanner,
        close: u8,
        target: Target,
        entry: bool,
    ) -> R<Option<Vec<u8>>> {
        let mut value = Vec::new();
        let store = target != Target::Nowhere;
        self.field_token(sc, close, store, entry, &mut value)?;
        while sc.peek() == Some(b'#') {
            sc.pos += 1;
            self.eat_white_eof(sc)?;
            self.field_token(sc, close, store, entry, &mut value)?;
        }
        if !store {
            return Ok(None);
        }
        // Field values lose white space at their ends; macros and
        // preambles keep it.
        if target == Target::Field {
            if value.last() == Some(&b' ') {
                value.pop();
            }
            if value.first() == Some(&b' ') {
                value.remove(0);
            }
        }
        Ok(Some(value))
    }

    fn field_token(
        &mut self,
        sc: &mut Scanner,
        close: u8,
        store: bool,
        entry: bool,
        value: &mut Vec<u8>,
    ) -> R<()> {
        match sc.peek() {
            Some(b'{') => self.balanced(sc, b'}', store, entry, value)?,
            Some(b'"') => self.balanced(sc, b'"', store, entry, value)?,
            Some(c) if c.is_ascii_digit() => {
                while let Some(c) = sc.peek().filter(u8::is_ascii_digit) {
                    if store {
                        value.push(c);
                    }
                    sc.pos += 1;
                }
            }
            _ => {
                let name = self.bib_id(sc, &[b',', close, b'#'], "a field part", entry)?;
                if store {
                    let start = sc.pos - name.len();
                    sc.buf[start..sc.pos].make_ascii_lowercase();
                    let lc = name.to_ascii_lowercase();
                    match self.macros.get(&lc) {
                        Some(text) => {
                            let text = text.clone();
                            for &c in text.iter() {
                                Self::push_char(value, c);
                            }
                        }
                        None => {
                            self.log.print("Warning--string name \"");
                            self.log.print(&lc);
                            self.log.println("\" is undefined");
                            self.bib_warn(sc);
                        }
                    }
                }
            }
        }
        self.eat_white_eof(sc)
    }

    /// Adds a character to a value, collapsing white space.
    fn push_char(value: &mut Vec<u8>, c: u8) {
        if is_white(c) {
            if value.last() != Some(&b' ') {
                value.push(b' ');
            }
        } else {
            value.push(c);
        }
    }

    /// A string in braces or quotes, from its opening delimiter.
    fn balanced(
        &mut self,
        sc: &mut Scanner,
        delim: u8,
        store: bool,
        entry: bool,
        value: &mut Vec<u8>,
    ) -> R<()> {
        sc.pos += 1;
        let mut level = 0u32;
        loop {
            let Some(c) = sc.peek() else {
                // A line end is white space.
                if store {
                    Self::push_char(value, b' ');
                }
                if !sc.next_line() {
                    self.log.print("Illegal end of database file");
                    self.bib_err_print(sc, entry);
                    return Err(BibErr::Eof);
                }
                continue;
            };
            if level == 0 && c == delim {
                sc.pos += 1;
                return Ok(());
            }
            match c {
                b'{' => level += 1,
                b'}' => {
                    if level == 0 {
                        return Err(self.bib_err(sc, entry, "Unbalanced braces"));
                    }
                    level -= 1;
                }
                _ => {}
            }
            if store {
                Self::push_char(value, c);
            }
            sc.pos += 1;
        }
    }

    /// Cross-references, the entries included because of them, and the
    /// citations without entries.
    fn after_read(&mut self) {
        // Targets never found join the citations, to be reported.
        for target in std::mem::take(&mut self.xref_order) {
            let lc = target.to_ascii_lowercase();
            if !self.cite_index.contains_key(&lc) {
                self.cite_index.insert(lc, self.cites.len());
                self.cites.push(Cite {
                    key: target,
                    entry: None,
                    xrefs: 0,
                    by_xref: true,
                });
            }
        }
        let n = self.cites.len();
        // Resolve cross-references in citation order.
        for c in 0..n {
            let Some(e) = self.cites[c].entry else {
                continue;
            };
            let Some(target) = self.entries[e].fields[0].clone() else {
                continue;
            };
            let lc = target.to_ascii_lowercase();
            let t = self.cite_index.get(&lc).copied();
            match t.and_then(|t| self.cites[t].entry.map(|te| (t, te))) {
                None => {
                    self.log.print("A bad cross reference---entry \"");
                    let key = self.cites[c].key.clone();
                    self.log.print(key);
                    self.log.println("\"");
                    self.log.print("refers to entry \"");
                    self.log.print(&target);
                    self.log.println("\", which doesn't exist");
                    self.log.mark_error();
                    self.entries[e].fields[0] = None;
                }
                Some((t, te)) => {
                    self.cites[t].xrefs += 1;
                    let key = self.cites[t].key.clone();
                    self.entries[e].fields[0] = Some(Rc::from(key));
                    if self.entries[te].fields[0].is_some() {
                        self.log
                            .print("Warning--you've nested cross references--entry \"");
                        let key = self.cites[c].key.clone();
                        self.log.print(key);
                        self.log.println("\"");
                        self.log.print("refers to entry \"");
                        self.log.print(&target);
                        self.log.println("\", which also refers to something");
                        self.log.mark_warning();
                    }
                    // Inheritance of the missing fields.
                    for f in 1..self.field_names.len() {
                        if self.entries[e].fields[f].is_none() {
                            self.entries[e].fields[f] = self.entries[te].fields[f].clone();
                        }
                    }
                }
            }
        }
        // Citations without entries.
        for c in 0..n {
            if self.cites[c].entry.is_none() && (!self.all_entries || c < self.all_marker) {
                self.log
                    .print("Warning--I didn't find a database entry for \"");
                let key = self.cites[c].key.clone();
                self.log.print(key);
                self.log.println("\"");
                self.log.mark_warning();
            }
        }
        // Entries there only because of cross-references need enough of
        // them; referrers to entries left out lose their crossref field.
        let min = self.options.min_crossrefs;
        let keep: Vec<bool> = (0..n)
            .map(|c| {
                let cite = &self.cites[c];
                cite.entry.is_some() && (!cite.by_xref || self.all_entries || cite.xrefs >= min)
            })
            .collect();
        for c in 0..n {
            let Some(e) = self.cites[c].entry else {
                continue;
            };
            if let Some(target) = &self.entries[e].fields[0] {
                let lc = target.to_ascii_lowercase();
                if let Some(&t) = self.cite_index.get(&lc)
                    && !keep[t]
                {
                    self.entries[e].fields[0] = None;
                }
            }
        }
        self.order = (0..n).filter(|&c| keep[c]).collect();
    }
}
