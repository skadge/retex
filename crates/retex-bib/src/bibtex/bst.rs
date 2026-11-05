//! The style file: its ten commands, executed as they are parsed, and the
//! compilation of function bodies.
//!
//! An error in a command skips the rest of it up to the next blank line;
//! an error in a function body skips the token in error only. Identifiers
//! are lower-cased in the input line itself, which shows in the error
//! context lines.

use std::rc::Rc;

use super::{Bibtex, Function, Scanner, Stop, Sym, Tok, is_alpha, is_id_char, is_white};

/// How parsing a command failed.
pub(super) enum BstErr {
    /// The error was reported; go on with the next command.
    Skip,
    /// The end of the style (no blank line after an error).
    Done,
    /// A fatal error.
    Fatal,
}

type R<T> = Result<T, BstErr>;

impl Bibtex<'_> {
    /// Parses and executes the style.
    pub(super) fn run_bst(&mut self, name: &str, data: Vec<u8>) -> Result<(), Stop> {
        let mut sc = Scanner::new(name, data);
        loop {
            if !Self::eat_white(&mut sc) {
                break;
            }
            match self.bst_command(&mut sc) {
                Ok(()) | Err(BstErr::Skip) => {}
                Err(BstErr::Done) => break,
                Err(BstErr::Fatal) => return Err(Stop::Fatal),
            }
        }
        Ok(())
    }

    /// Skips white space and comments, across lines; false at the end of
    /// the file.
    fn eat_white(sc: &mut Scanner) -> bool {
        loop {
            while sc.peek().is_some_and(is_white) {
                sc.pos += 1;
            }
            match sc.peek() {
                Some(b'%') => sc.pos = sc.buf.len(),
                Some(_) => return true,
                None => {}
            }
            if !sc.next_line() {
                return false;
            }
        }
    }

    /// Reports an error in a command and skips to the next blank line.
    /// The message is already printed.
    fn bst_err(&mut self, sc: &mut Scanner) -> BstErr {
        self.log.print("-");
        self.bst_line_print(sc);
        Self::print_bad_line(&mut self.log, sc);
        self.log.mark_error();
        while !sc.buf.is_empty() {
            if !sc.next_line() {
                return BstErr::Done;
            }
        }
        sc.pos = sc.buf.len();
        BstErr::Skip
    }

    fn bst_err_msg(&mut self, sc: &mut Scanner, msg: impl AsRef<[u8]>) -> BstErr {
        self.log.print(msg);
        self.bst_err(sc)
    }

    /// `--line N of file F`.
    fn bst_line_print(&mut self, sc: &Scanner) {
        self.log
            .println(format!("--line {} of file {}", sc.line, sc.name));
    }

    fn bst_warn(&mut self, sc: &Scanner, msg: &str) {
        self.log.print(msg);
        self.bst_line_print(sc);
        self.log.mark_warning();
    }

    /// White space, which must not end the file inside a command.
    fn eat_white_in(&mut self, sc: &mut Scanner, cmd: &str) -> R<()> {
        if Self::eat_white(sc) {
            Ok(())
        } else {
            self.log
                .print(format!("Illegal end of style file in command: {cmd}"));
            Err(self.bst_err(sc))
        }
    }

    fn left_brace(&mut self, sc: &mut Scanner, cmd: &str) -> R<()> {
        self.eat_white_in(sc, cmd)?;
        if sc.peek() != Some(b'{') {
            return Err(self.bst_err_msg(sc, format!("\"{{\" is missing in command: {cmd}")));
        }
        sc.pos += 1;
        Ok(())
    }

    fn right_brace(&mut self, sc: &mut Scanner, cmd: &str) -> R<()> {
        self.eat_white_in(sc, cmd)?;
        if sc.peek() != Some(b'}') {
            return Err(self.bst_err_msg(sc, format!("\"}}\" is missing in command: {cmd}")));
        }
        sc.pos += 1;
        Ok(())
    }

    /// Scans an identifier and lower-cases it in the line. `None` if
    /// there is none at the position.
    fn scan_id(sc: &mut Scanner) -> Option<Vec<u8>> {
        let start = sc.pos;
        if sc.peek().is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        // `=` is a function name of the style, though not an identifier
        // character of databases.
        while sc.peek().is_some_and(|c| is_id_char(c) || c == b'=') {
            sc.pos += 1;
        }
        if sc.pos == start {
            return None;
        }
        sc.buf[start..sc.pos].make_ascii_lowercase();
        Some(sc.buf[start..sc.pos].to_vec())
    }

    /// An identifier argument of a command, which must be followed by
    /// white space, `}` or a comment.
    fn bst_id(&mut self, sc: &mut Scanner, cmd: &str) -> R<Vec<u8>> {
        self.eat_white_in(sc, cmd)?;
        let c = sc.peek().unwrap_or(b' ');
        let Some(id) = Self::scan_id(sc) else {
            let mut msg = vec![b'"', c];
            msg.extend_from_slice(format!("\" begins identifier, command: {cmd}").as_bytes());
            return Err(self.bst_err_msg(sc, msg));
        };
        match sc.peek() {
            None | Some(b'}') | Some(b'%') => {}
            Some(c) if is_white(c) => {}
            Some(c) => {
                let mut msg = vec![b'"', c];
                msg.extend_from_slice(
                    format!("\" immediately follows identifier, command: {cmd}").as_bytes(),
                );
                return Err(self.bst_err_msg(sc, msg));
            }
        }
        Ok(id)
    }

    /// Reports a name already defined.
    fn already_seen(&mut self, sc: &mut Scanner, name: &[u8], sym: Sym) -> BstErr {
        self.log.print(name);
        self.log.println(format!(
            " is already a type \"{}\" function name",
            sym.class_name()
        ));
        self.bst_err(sc)
    }

    /// A new name for the style: `Err` if it is already one.
    fn new_name(&mut self, sc: &mut Scanner, name: &[u8]) -> R<()> {
        if let Some(&sym) = self.syms.get(name) {
            return Err(self.already_seen(sc, name, sym));
        }
        Ok(())
    }

    fn bst_command(&mut self, sc: &mut Scanner) -> R<()> {
        let c = sc.peek().unwrap_or(b' ');
        let cmd = if is_alpha(c) { Self::scan_id(sc) } else { None };
        let Some(cmd) = cmd else {
            let msg = [b'"', c, b'"'];
            self.log.print(msg);
            return Err(self.bst_err_msg(sc, " can't start a style-file command"));
        };
        self.cmd_line = sc.line;
        match cmd.as_slice() {
            b"entry" => self.cmd_entry(sc),
            b"execute" | b"iterate" | b"reverse" => {
                let name = String::from_utf8_lossy(&cmd).into_owned();
                if !self.read_seen {
                    return Err(self
                        .bst_err_msg(sc, format!("Illegal, {name} command before read command")));
                }
                self.left_brace(sc, &name)?;
                let f = self.bst_id(sc, &name)?;
                let Some(&sym) = self.syms.get(&f) else {
                    self.log.print(&f);
                    return Err(self.bst_err_msg(sc, " is an unknown function"));
                };
                self.right_brace(sc, &name)?;
                self.cmd_line = sc.line;
                match cmd.as_slice() {
                    b"execute" => self.cmd_execute(sym),
                    b"iterate" => self.cmd_iterate(sym, false),
                    _ => self.cmd_iterate(sym, true),
                }
                if self.halted {
                    return Err(BstErr::Fatal);
                }
                Ok(())
            }
            b"function" => self.cmd_function(sc),
            b"integers" | b"strings" => {
                let name = String::from_utf8_lossy(&cmd).into_owned();
                self.left_brace(sc, &name)?;
                self.eat_white_in(sc, &name)?;
                while sc.peek() != Some(b'}') {
                    let id = self.bst_id(sc, &name)?;
                    self.new_name(sc, &id)?;
                    if cmd == b"integers" {
                        let sym = Sym::IntGlobal(self.int_globals.len());
                        self.int_globals.push(0);
                        self.define(&id, sym);
                    } else {
                        let sym = Sym::StrGlobal(self.str_globals.len());
                        self.str_globals.push(Rc::from(&b""[..]));
                        self.define(&id, sym);
                    }
                    self.eat_white_in(sc, &name)?;
                }
                sc.pos += 1;
                Ok(())
            }
            b"macro" => self.cmd_macro(sc),
            b"read" => {
                if self.read_seen {
                    return Err(self.bst_err_msg(sc, "Illegal, another read command"));
                }
                if !self.entry_seen {
                    return Err(self.bst_err_msg(sc, "Illegal, read command before entry command"));
                }
                self.read_seen = true;
                self.read_databases().map_err(|_| BstErr::Fatal)
            }
            b"sort" => {
                if !self.read_seen {
                    return Err(self.bst_err_msg(sc, "Illegal, sort command before read command"));
                }
                self.cmd_sort();
                Ok(())
            }
            _ => {
                self.log.print(&cmd);
                Err(self.bst_err_msg(sc, " is an illegal style-file command"))
            }
        }
    }

    fn cmd_entry(&mut self, sc: &mut Scanner) -> R<()> {
        if self.entry_seen {
            return Err(self.bst_err_msg(sc, "Illegal, another entry command"));
        }
        self.entry_seen = true;
        for list in 0..3 {
            self.left_brace(sc, "entry")?;
            self.eat_white_in(sc, "entry")?;
            while sc.peek() != Some(b'}') {
                let id = self.bst_id(sc, "entry")?;
                self.new_name(sc, &id)?;
                let sym = match list {
                    0 => {
                        self.field_names.push(id.clone());
                        Sym::Field(self.field_names.len() - 1)
                    }
                    1 => {
                        self.int_entry_names.push(id.clone());
                        Sym::IntEntry(self.int_entry_names.len() - 1)
                    }
                    _ => {
                        self.str_entry_names.push(id.clone());
                        Sym::StrEntry(self.str_entry_names.len() - 1)
                    }
                };
                self.define(&id, sym);
                self.eat_white_in(sc, "entry")?;
            }
            sc.pos += 1;
            if list == 0 && self.field_names.len() == 1 {
                self.bst_warn(sc, "Warning--I didn't find any fields");
            }
        }
        Ok(())
    }

    fn cmd_function(&mut self, sc: &mut Scanner) -> R<()> {
        self.left_brace(sc, "function")?;
        let name = self.bst_id(sc, "function")?;
        self.new_name(sc, &name)?;
        let f = self.functions.len();
        self.functions.push(Function {
            name: name.clone(),
            body: Rc::from(Vec::new()),
        });
        self.define(&name, Sym::Wizard(f));
        self.right_brace(sc, "function")?;
        self.left_brace(sc, "function")?;
        self.scan_fn_def(sc, f, &name)
    }

    /// Compiles a function body up to its `}` into function `f`; `outer`
    /// is the name being defined (a function cannot call itself).
    fn scan_fn_def(&mut self, sc: &mut Scanner, f: usize, outer: &[u8]) -> R<()> {
        let mut body = Vec::new();
        let result = self.scan_fn_tokens(sc, outer, &mut body);
        // A body cut short by an error keeps what was compiled.
        self.functions[f].body = Rc::from(body);
        result
    }

    fn scan_fn_tokens(&mut self, sc: &mut Scanner, outer: &[u8], body: &mut Vec<Tok>) -> R<()> {
        self.eat_white_in(sc, "function")?;
        while sc.peek() != Some(b'}') {
            match sc.peek() {
                Some(b'#') => {
                    sc.pos += 1;
                    match Self::scan_int(sc) {
                        Some(n) => {
                            body.push(Tok::Int(n));
                            self.after_literal(sc);
                        }
                        None => {
                            self.log.print("Illegal integer in integer literal");
                            self.skip_token(sc);
                        }
                    }
                }
                Some(b'"') => {
                    sc.pos += 1;
                    match sc.buf[sc.pos..].iter().position(|&c| c == b'"') {
                        Some(len) => {
                            let s = sc.buf[sc.pos..sc.pos + len].to_vec();
                            sc.pos += len + 1;
                            body.push(Tok::Str(Rc::from(s)));
                            self.after_literal(sc);
                        }
                        None => {
                            self.log.print("No `\"' to end string literal");
                            self.skip_token(sc);
                            sc.pos = sc.buf.len();
                        }
                    }
                }
                Some(b'\'') => {
                    sc.pos += 1;
                    if let Some(sym) = self.fn_token(sc, outer) {
                        body.push(Tok::Quote(sym));
                    }
                }
                Some(b'{') => {
                    sc.pos += 1;
                    let inner = self.functions.len();
                    let name = format!("'{}", self.inline_count).into_bytes();
                    self.inline_count += 1;
                    self.functions.push(Function {
                        name,
                        body: Rc::from(Vec::new()),
                    });
                    self.scan_fn_def(sc, inner, outer)?;
                    body.push(Tok::Quote(Sym::Wizard(inner)));
                }
                _ => {
                    if let Some(sym) = self.fn_token(sc, outer) {
                        body.push(Tok::Call(sym));
                    }
                }
            }
            self.eat_white_in(sc, "function")?;
        }
        sc.pos += 1;
        Ok(())
    }

    /// `#` integer literal digits, with an optional sign.
    fn scan_int(sc: &mut Scanner) -> Option<i32> {
        let start = sc.pos;
        let neg = sc.peek() == Some(b'-');
        if neg {
            sc.pos += 1;
        }
        let digits = sc.pos;
        let mut n: i32 = 0;
        while let Some(c) = sc.peek().filter(u8::is_ascii_digit) {
            n = n.wrapping_mul(10).wrapping_add(i32::from(c - b'0'));
            sc.pos += 1;
        }
        if sc.pos == digits {
            sc.pos = start;
            return None;
        }
        Some(if neg { n.wrapping_neg() } else { n })
    }

    /// A literal must be followed by white space, `}` or a comment.
    fn after_literal(&mut self, sc: &mut Scanner) {
        match sc.peek() {
            None | Some(b'}') | Some(b'%') => {}
            Some(c) if is_white(c) => {}
            Some(c) => {
                self.log.print([b'"', c, b'"']);
                self.log.print(" can't follow a literal");
                self.skip_token(sc);
            }
        }
    }

    /// Ends the message of an error in a function body and skips the
    /// rest of the token.
    fn skip_token(&mut self, sc: &mut Scanner) {
        self.log.print("-");
        self.bst_line_print(sc);
        self.log.mark_error();
        while let Some(c) = sc.peek() {
            if c == b'}' || c == b'%' || is_white(c) {
                break;
            }
            sc.pos += 1;
        }
    }

    /// A function name in a body (called or quoted).
    fn fn_token(&mut self, sc: &mut Scanner, outer: &[u8]) -> Option<Sym> {
        let c = sc.peek().unwrap_or(b' ');
        let Some(id) = Self::scan_id(sc) else {
            self.log.print([b'"', c, b'"']);
            self.log.print(" can't start a function token");
            self.skip_token(sc);
            return None;
        };
        match sc.peek() {
            None | Some(b'}') | Some(b'%') => {}
            Some(c) if is_white(c) => {}
            Some(c) => {
                self.log.print([b'"', c, b'"']);
                self.log.print(" immediately follows a function token");
                self.skip_token(sc);
                return None;
            }
        }
        if id == outer {
            self.log
                .println("Curse you, wizard, before you recurse me:");
            self.log.print("function ");
            self.log.print(&id);
            self.log.print(" is illegal in its own definition");
            self.skip_token(sc);
            return None;
        }
        match self.syms.get(&id) {
            Some(&sym) => Some(sym),
            None => {
                self.log.print(&id);
                self.log.print(" is an unknown function");
                self.skip_token(sc);
                None
            }
        }
    }

    fn cmd_macro(&mut self, sc: &mut Scanner) -> R<()> {
        if self.read_seen {
            return Err(self.bst_err_msg(sc, "Illegal, macro command after read command"));
        }
        self.left_brace(sc, "macro")?;
        let name = self.bst_id(sc, "macro")?;
        self.right_brace(sc, "macro")?;
        self.left_brace(sc, "macro")?;
        self.eat_white_in(sc, "macro")?;
        if sc.peek() != Some(b'"') {
            return Err(self.bst_err_msg(sc, "A macro definition must be \"-delimited"));
        }
        sc.pos += 1;
        let Some(len) = sc.buf[sc.pos..].iter().position(|&c| c == b'"') else {
            return Err(self.bst_err_msg(sc, "There's no `\"' to end macro definition"));
        };
        let value = sc.buf[sc.pos..sc.pos + len].to_vec();
        sc.pos += len + 1;
        self.right_brace(sc, "macro")?;
        self.macros.insert(name, Rc::from(value));
        Ok(())
    }
}
