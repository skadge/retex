//! The stack machine: function execution, the 37 built-in functions,
//! and the commands that run functions on entries (`EXECUTE`, `ITERATE`,
//! `REVERSE`, `SORT`).
//!
//! A built-in function given a literal of the wrong type complains and
//! pushes the integer 0 or the empty string, whichever it would push.

use std::rc::Rc;

use super::{Bibtex, Sym, Tok, limits, names, text};
use crate::{Severity, Status};

/// The built-in functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Builtin {
    Eq,
    Gt,
    Lt,
    Plus,
    Minus,
    Concat,
    Assign,
    AddPeriod,
    CallType,
    ChangeCase,
    ChrToInt,
    Cite,
    Duplicate,
    Empty,
    FormatName,
    If,
    IntToChr,
    IntToStr,
    Missing,
    Newline,
    NumNames,
    Pop,
    Preamble,
    Purify,
    Quote,
    Skip,
    Stack,
    Substring,
    Swap,
    TextLength,
    TextPrefix,
    Top,
    Type,
    Warning,
    While,
    Width,
    Write,
}

/// The built-in functions by name.
pub(super) const BUILTINS: &[(&str, Builtin)] = &[
    ("=", Builtin::Eq),
    (">", Builtin::Gt),
    ("<", Builtin::Lt),
    ("+", Builtin::Plus),
    ("-", Builtin::Minus),
    ("*", Builtin::Concat),
    (":=", Builtin::Assign),
    ("add.period$", Builtin::AddPeriod),
    ("call.type$", Builtin::CallType),
    ("change.case$", Builtin::ChangeCase),
    ("chr.to.int$", Builtin::ChrToInt),
    ("cite$", Builtin::Cite),
    ("duplicate$", Builtin::Duplicate),
    ("empty$", Builtin::Empty),
    ("format.name$", Builtin::FormatName),
    ("if$", Builtin::If),
    ("int.to.chr$", Builtin::IntToChr),
    ("int.to.str$", Builtin::IntToStr),
    ("missing$", Builtin::Missing),
    ("newline$", Builtin::Newline),
    ("num.names$", Builtin::NumNames),
    ("pop$", Builtin::Pop),
    ("preamble$", Builtin::Preamble),
    ("purify$", Builtin::Purify),
    ("quote$", Builtin::Quote),
    ("skip$", Builtin::Skip),
    ("stack$", Builtin::Stack),
    ("substring$", Builtin::Substring),
    ("swap$", Builtin::Swap),
    ("text.length$", Builtin::TextLength),
    ("text.prefix$", Builtin::TextPrefix),
    ("top$", Builtin::Top),
    ("type$", Builtin::Type),
    ("warning$", Builtin::Warning),
    ("while$", Builtin::While),
    ("width$", Builtin::Width),
    ("write$", Builtin::Write),
];

/// A literal of the stack.
#[derive(Debug, Clone)]
pub(super) enum Lit {
    Int(i32),
    Str(Rc<[u8]>),
    Fn(Sym),
    /// A missing field (its number).
    Missing(usize),
    /// What popping an empty stack gives.
    Empty,
}

/// The type a built-in function expects.
#[derive(Clone, Copy)]
enum Expect {
    Int,
    Str,
    Fn,
}

fn empty_str() -> Rc<[u8]> {
    Rc::from(&b""[..])
}

impl Bibtex<'_> {
    /// The name of a symbol, for messages.
    fn sym_name(&self, sym: Sym) -> Vec<u8> {
        match sym {
            Sym::Builtin(b) => BUILTINS
                .iter()
                .find(|(_, x)| *x == b)
                .map(|(n, _)| n.as_bytes().to_vec())
                .unwrap_or_default(),
            Sym::Wizard(f) => self.functions[f].name.clone(),
            Sym::Field(i) => self.field_names[i].clone(),
            Sym::IntEntry(i) => self.int_entry_names[i].clone(),
            Sym::StrEntry(i) => self.str_entry_names[i].clone(),
            Sym::IntGlobal(_) | Sym::StrGlobal(_) => self
                .syms
                .iter()
                .find(|(_, s)| **s == sym)
                .map(|(n, _)| n.clone())
                .unwrap_or_default(),
        }
    }

    /// Ends a run-time error message: the entry, the command's line.
    fn ex_warn_print(&mut self) {
        if self.cur.is_some() {
            self.log.print(" for entry ");
            let key = self.cur_key();
            self.log.print(key);
        }
        self.log.newline();
        self.log.print("while executing-");
        self.ex_line_print();
        self.log.mark_error();
    }

    fn ex_line_print(&mut self) {
        let name = self.bst_name.clone().unwrap_or_default();
        self.log
            .println(format!("--line {} of file {}", self.cmd_line, name));
    }

    fn ex_warn(&mut self, msg: impl AsRef<[u8]>) {
        self.log.print(msg);
        self.ex_warn_print();
    }

    /// `X is a T literal` (or `` `f' is a missing field``).
    fn print_lit_desc(&mut self, lit: &Lit) {
        match lit {
            Lit::Int(n) => self.log.print(format!("{n} is an integer literal")),
            Lit::Str(s) => {
                self.log.print("\"");
                self.log.print(s);
                self.log.print("\" is a string literal");
            }
            Lit::Fn(sym) => {
                let name = self.sym_name(*sym);
                self.log.print("`");
                self.log.print(name);
                self.log.print("' is a function literal");
            }
            Lit::Missing(f) => {
                let name = self.field_names[*f].clone();
                self.log.print("`");
                self.log.print(name);
                self.log.print("' is a missing field");
            }
            Lit::Empty => {}
        }
    }

    fn wrong_type(&mut self, lit: &Lit, expect: Expect) {
        if matches!(lit, Lit::Empty) {
            return;
        }
        self.print_lit_desc(lit);
        self.log.print(match expect {
            Expect::Int => ", not an integer,",
            Expect::Str => ", not a string,",
            Expect::Fn => ", not a function,",
        });
        self.ex_warn_print();
    }

    /// A literal as `top$` and `stack$` print it.
    fn print_lit(&mut self, lit: &Lit) {
        match lit {
            Lit::Int(n) => self.log.println(n.to_string()),
            Lit::Str(s) => self.log.println(s),
            Lit::Fn(sym) => {
                let name = self.sym_name(*sym);
                self.log.println(name);
            }
            Lit::Missing(f) => {
                let name = self.field_names[*f].clone();
                self.log.println(name);
            }
            Lit::Empty => self.log.println("Empty literal"),
        }
    }

    fn push(&mut self, lit: Lit) {
        self.stack.push(lit);
    }

    fn push_str(&mut self, s: impl Into<Rc<[u8]>>) {
        self.stack.push(Lit::Str(s.into()));
    }

    fn pop(&mut self) -> Lit {
        match self.stack.pop() {
            Some(l) => l,
            None => {
                self.ex_warn("You can't pop an empty literal stack");
                Lit::Empty
            }
        }
    }

    fn as_int(&mut self, lit: &Lit) -> Option<i32> {
        match lit {
            Lit::Int(n) => Some(*n),
            _ => {
                self.wrong_type(lit, Expect::Int);
                None
            }
        }
    }

    fn as_str(&mut self, lit: &Lit) -> Option<Rc<[u8]>> {
        match lit {
            Lit::Str(s) => Some(s.clone()),
            _ => {
                self.wrong_type(lit, Expect::Str);
                None
            }
        }
    }

    fn as_fn(&mut self, lit: &Lit) -> Option<Sym> {
        match lit {
            Lit::Fn(s) => Some(*s),
            _ => {
                self.wrong_type(lit, Expect::Fn);
                None
            }
        }
    }

    /// The current entry's index in `entries`.
    fn cur_entry(&self) -> Option<usize> {
        self.cur.and_then(|c| self.cites[c].entry)
    }

    fn cant_mess(&mut self) {
        self.ex_warn("You can't mess with entries here");
    }

    /// Stops the style: a limit of [`limits`] is exceeded.
    fn exceed(&mut self, what: &str, n: u64) {
        self.halted = true;
        self.log.info_done();
        self.log
            .println(format!("Sorry---you've exceeded BibTeX's {what} {n}"));
        self.log.history = Status::Fatal;
        self.log.diagnostic(Severity::Error);
    }

    /// Whether the style may go on: false once a limit is exceeded.
    fn within_limits(&mut self) -> bool {
        if self.halted {
            return false;
        }
        self.calls += 1;
        if self.calls > limits::CALLS {
            self.exceed("number of function calls", limits::CALLS);
        } else if self.stack.len() > limits::STACK {
            self.exceed("literal-stack size", limits::STACK as u64);
        } else if self.bbl.len() + self.log.text.len() > limits::OUTPUT {
            self.exceed("output size (bytes)", limits::OUTPUT as u64);
        } else if self.depth > limits::DEPTH {
            self.exceed("depth of nested function calls", limits::DEPTH as u64);
        }
        !self.halted
    }

    /// Executes a function.
    pub(super) fn execute(&mut self, sym: Sym) {
        if !self.within_limits() {
            return;
        }
        match sym {
            Sym::Builtin(b) => self.builtin(b),
            Sym::Wizard(f) => {
                let body = self.functions[f].body.clone();
                self.depth += 1;
                for tok in body.iter() {
                    if self.halted {
                        break;
                    }
                    match tok {
                        Tok::Int(n) => self.push(Lit::Int(*n)),
                        Tok::Str(s) => self.push(Lit::Str(s.clone())),
                        Tok::Quote(s) => self.push(Lit::Fn(*s)),
                        Tok::Call(s) => self.execute(*s),
                    }
                }
                self.depth -= 1;
            }
            Sym::Field(f) => match self.cur_entry() {
                Some(e) => match &self.entries[e].fields[f] {
                    Some(v) => {
                        let v = v.clone();
                        self.push(Lit::Str(v));
                    }
                    None => self.push(Lit::Missing(f)),
                },
                None => self.cant_mess(),
            },
            Sym::IntEntry(i) => match self.cur_entry() {
                Some(e) => self.push(Lit::Int(self.entries[e].ints[i])),
                None => self.cant_mess(),
            },
            Sym::StrEntry(i) => match self.cur_entry() {
                Some(e) => {
                    let s = self.entries[e].strs[i].clone();
                    self.push(Lit::Str(s));
                }
                None => self.cant_mess(),
            },
            Sym::IntGlobal(i) => self.push(Lit::Int(self.int_globals[i])),
            Sym::StrGlobal(i) => {
                let s = self.str_globals[i].clone();
                self.push(Lit::Str(s));
            }
        }
    }

    /// After a function run by a command: the stack must be empty.
    fn check_stack_empty(&mut self) {
        if self.stack.is_empty() {
            return;
        }
        self.log
            .println(format!("ptr={}, stack=", self.stack.len()));
        while let Some(lit) = self.stack.pop() {
            self.print_lit(&lit);
        }
        self.ex_warn("---the literal stack isn't empty");
    }

    /// `EXECUTE`.
    pub(super) fn cmd_execute(&mut self, sym: Sym) {
        self.cur = None;
        self.execute(sym);
        self.check_stack_empty();
    }

    /// `ITERATE` and `REVERSE`.
    pub(super) fn cmd_iterate(&mut self, sym: Sym, reverse: bool) {
        let mut order = self.order.clone();
        if reverse {
            order.reverse();
        }
        for c in order {
            if self.halted {
                break;
            }
            self.cur = Some(c);
            self.execute(sym);
            self.check_stack_empty();
        }
        self.cur = None;
    }

    /// `SORT`: on the bytes of `sort.key$`, equal keys in citation
    /// order (not in the current order).
    pub(super) fn cmd_sort(&mut self) {
        let mut order = std::mem::take(&mut self.order);
        let key = |c: &usize| -> (Rc<[u8]>, usize) {
            let e = self.cites[*c].entry.unwrap_or(0);
            (self.entries[e].strs[0].clone(), *c)
        };
        order.sort_by_cached_key(key);
        self.order = order;
    }

    /// Assigns to a string variable, cut to its size limit.
    fn cut_string(&mut self, s: Rc<[u8]>, limit: usize, what: &str) -> Rc<[u8]> {
        if s.len() <= limit {
            return s;
        }
        self.log
            .print(format!("Warning--you've exceeded {limit}, the {what},"));
        if self.cur.is_some() {
            self.log.print(" for entry ");
            let key = self.cur_key();
            self.log.print(key);
        }
        self.log.newline();
        self.log.print("while executing");
        self.ex_line_print();
        self.log.println("*Please notify the bibstyle designer*");
        self.log.mark_warning();
        Rc::from(&s[..limit])
    }

    fn builtin(&mut self, b: Builtin) {
        match b {
            Builtin::Eq => {
                let l1 = self.pop();
                let l2 = self.pop();
                let r = match (&l1, &l2) {
                    (Lit::Int(a), Lit::Int(b)) => i32::from(a == b),
                    (Lit::Str(a), Lit::Str(b)) => i32::from(a == b),
                    (Lit::Empty, _) | (_, Lit::Empty) => 0,
                    _ if std::mem::discriminant(&l1) != std::mem::discriminant(&l2) => {
                        self.print_lit_desc(&l1);
                        self.log.print(", ");
                        self.print_lit_desc(&l2);
                        self.log.newline();
                        self.ex_warn("---they aren't the same literal types");
                        0
                    }
                    _ => {
                        self.print_lit_desc(&l1);
                        self.ex_warn(", not an integer or a string,");
                        0
                    }
                };
                self.push(Lit::Int(r));
            }
            Builtin::Gt | Builtin::Lt | Builtin::Plus | Builtin::Minus => {
                let l1 = self.pop();
                let l2 = self.pop();
                let r = match self.as_int(&l1) {
                    Some(a) => match self.as_int(&l2) {
                        Some(b2) => match b {
                            Builtin::Gt => i32::from(b2 > a),
                            Builtin::Lt => i32::from(b2 < a),
                            Builtin::Plus => b2.wrapping_add(a),
                            _ => b2.wrapping_sub(a),
                        },
                        None => 0,
                    },
                    None => 0,
                };
                self.push(Lit::Int(r));
            }
            Builtin::Concat => {
                let l1 = self.pop();
                let l2 = self.pop();
                let r = match self.as_str(&l1) {
                    Some(a) => match self.as_str(&l2) {
                        Some(b) => {
                            // A string that grows in a loop is copied each
                            // time: a call per 64 bytes, and a size limit.
                            let n = a.len() + b.len();
                            self.calls += (n >> 6) as u64;
                            if n > limits::STRING {
                                self.exceed("buffer size", limits::STRING as u64);
                                return;
                            }
                            let mut v = b.to_vec();
                            v.extend_from_slice(&a);
                            Rc::from(v)
                        }
                        None => empty_str(),
                    },
                    None => empty_str(),
                };
                self.push(Lit::Str(r));
            }
            Builtin::Assign => self.assign(),
            Builtin::AddPeriod => {
                let l = self.pop();
                let r = match self.as_str(&l) {
                    Some(s) => Rc::from(text::add_period(&s)),
                    None => empty_str(),
                };
                self.push(Lit::Str(r));
            }
            Builtin::CallType => {
                let Some(e) = self.cur_entry() else {
                    self.cant_mess();
                    return;
                };
                match self.entries[e].ty {
                    Some(f) => self.execute(Sym::Wizard(f)),
                    None => {
                        if let Some(sym) = self.syms.get(&b"default.type"[..]).copied() {
                            self.execute(sym);
                        }
                    }
                }
            }
            Builtin::ChangeCase => {
                let l1 = self.pop();
                let l2 = self.pop();
                let r = match self.as_str(&l1) {
                    Some(spec) => match self.as_str(&l2) {
                        Some(s) => {
                            let mode = match &spec[..] {
                                [c] => match c.to_ascii_lowercase() {
                                    b't' => Some(text::Case::Title),
                                    b'l' => Some(text::Case::Lower),
                                    b'u' => Some(text::Case::Upper),
                                    _ => None,
                                },
                                _ => None,
                            };
                            match mode {
                                Some(m) => Rc::from(text::change_case(&s, m)),
                                None => {
                                    self.log.print(&spec);
                                    self.ex_warn(" is an illegal case-conversion string");
                                    s
                                }
                            }
                        }
                        None => empty_str(),
                    },
                    None => empty_str(),
                };
                self.push(Lit::Str(r));
            }
            Builtin::ChrToInt => {
                let l = self.pop();
                let r = match self.as_str(&l) {
                    Some(s) if s.len() == 1 => i32::from(s[0]),
                    Some(s) => {
                        self.log.print("\"");
                        self.log.print(&s);
                        self.ex_warn("\" isn't a single character");
                        0
                    }
                    None => 0,
                };
                self.push(Lit::Int(r));
            }
            Builtin::Cite => match self.cur {
                Some(c) => {
                    let key = self.cites[c].key.clone();
                    self.push_str(key);
                }
                None => self.cant_mess(),
            },
            Builtin::Duplicate => {
                let l = self.pop();
                self.push(l.clone());
                self.push(l);
            }
            Builtin::Empty => {
                let l = self.pop();
                let r = match &l {
                    Lit::Str(s) => i32::from(s.iter().all(|&c| super::is_white(c))),
                    Lit::Missing(_) => 1,
                    Lit::Empty => 0,
                    _ => {
                        self.print_lit_desc(&l);
                        self.ex_warn(", not a string or missing field,");
                        0
                    }
                };
                self.push(Lit::Int(r));
            }
            Builtin::FormatName => {
                let l1 = self.pop();
                let l2 = self.pop();
                let l3 = self.pop();
                let r = match self.as_str(&l1) {
                    Some(fmt) => match self.as_int(&l2) {
                        Some(n) => match self.as_str(&l3) {
                            Some(list) => {
                                let mut errs = Vec::new();
                                let r = names::format_name(&list, n, &fmt, &mut errs);
                                for e in errs {
                                    self.ex_warn(e);
                                }
                                Rc::from(r)
                            }
                            None => empty_str(),
                        },
                        None => empty_str(),
                    },
                    None => empty_str(),
                };
                self.push(Lit::Str(r));
            }
            Builtin::If => {
                let l1 = self.pop();
                let l2 = self.pop();
                let l3 = self.pop();
                let Some(f_else) = self.as_fn(&l1) else {
                    return;
                };
                let Some(f_then) = self.as_fn(&l2) else {
                    return;
                };
                let Some(n) = self.as_int(&l3) else {
                    return;
                };
                self.execute(if n > 0 { f_then } else { f_else });
            }
            Builtin::IntToChr => {
                let l = self.pop();
                let r = match self.as_int(&l) {
                    Some(n) if (0..128).contains(&n) => Rc::from(vec![n as u8]),
                    Some(n) => {
                        self.ex_warn(format!("{n} isn't valid ASCII"));
                        empty_str()
                    }
                    None => empty_str(),
                };
                self.push(Lit::Str(r));
            }
            Builtin::IntToStr => {
                let l = self.pop();
                let r = match self.as_int(&l) {
                    Some(n) => Rc::from(n.to_string().into_bytes()),
                    None => empty_str(),
                };
                self.push(Lit::Str(r));
            }
            Builtin::Missing => {
                let l = self.pop();
                let r = i32::from(matches!(l, Lit::Missing(_)));
                self.push(Lit::Int(r));
            }
            Builtin::Newline => self.bbl.newline(),
            Builtin::NumNames => {
                let l = self.pop();
                let r = match self.as_str(&l) {
                    Some(s) => names::num_names(&s),
                    None => 0,
                };
                self.push(Lit::Int(r));
            }
            Builtin::Pop => {
                self.pop();
            }
            Builtin::Preamble => {
                let p = self.preamble.clone();
                self.push_str(p);
            }
            Builtin::Purify => {
                let l = self.pop();
                let r = match self.as_str(&l) {
                    Some(s) => Rc::from(text::purify(&s)),
                    None => empty_str(),
                };
                self.push(Lit::Str(r));
            }
            Builtin::Quote => self.push_str(&b"\""[..]),
            Builtin::Skip => {}
            Builtin::Stack => {
                while let Some(lit) = self.stack.pop() {
                    self.print_lit(&lit);
                }
            }
            Builtin::Substring => {
                let l1 = self.pop();
                let l2 = self.pop();
                let l3 = self.pop();
                let r = match self.as_int(&l1) {
                    Some(len) => match self.as_int(&l2) {
                        Some(start) => match self.as_str(&l3) {
                            Some(s) => Rc::from(text::substring(&s, start, len)),
                            None => empty_str(),
                        },
                        None => empty_str(),
                    },
                    None => empty_str(),
                };
                self.push(Lit::Str(r));
            }
            Builtin::Swap => {
                let l1 = self.pop();
                let l2 = self.pop();
                self.push(l1);
                self.push(l2);
            }
            Builtin::TextLength => {
                let l = self.pop();
                // BibTeX pushes the empty string after a wrong type.
                match self.as_str(&l) {
                    Some(s) => self.push(Lit::Int(text::text_length(&s))),
                    None => self.push(Lit::Str(empty_str())),
                }
            }
            Builtin::TextPrefix => {
                let l1 = self.pop();
                let l2 = self.pop();
                let r = match self.as_int(&l1) {
                    Some(n) => match self.as_str(&l2) {
                        Some(s) => Rc::from(text::text_prefix(&s, n)),
                        None => empty_str(),
                    },
                    None => empty_str(),
                };
                self.push(Lit::Str(r));
            }
            Builtin::Top => {
                let l = self.pop();
                self.print_lit(&l);
            }
            Builtin::Type => match self.cur_entry() {
                Some(e) => {
                    let ty = if self.entries[e].ty.is_some() {
                        self.entries[e].type_name.clone()
                    } else {
                        Vec::new()
                    };
                    self.push_str(ty);
                }
                None => self.cant_mess(),
            },
            Builtin::Warning => {
                let l = self.pop();
                if let Some(s) = self.as_str(&l) {
                    self.log.print("Warning--");
                    self.log.println(&s);
                    self.log.mark_warning();
                }
            }
            Builtin::While => {
                let l1 = self.pop();
                let l2 = self.pop();
                let Some(body) = self.as_fn(&l1) else {
                    return;
                };
                let Some(cond) = self.as_fn(&l2) else {
                    return;
                };
                while !self.halted {
                    self.execute(cond);
                    let l = self.pop();
                    match self.as_int(&l) {
                        Some(n) if n > 0 => self.execute(body),
                        _ => break,
                    }
                }
            }
            Builtin::Width => {
                let l = self.pop();
                let r = match self.as_str(&l) {
                    Some(s) => text::width(&s),
                    None => 0,
                };
                self.push(Lit::Int(r));
            }
            Builtin::Write => {
                let l = self.pop();
                if let Some(s) = self.as_str(&l) {
                    self.bbl.write(&s);
                }
            }
        }
    }

    /// `:=`: the variable is popped first, then the value.
    fn assign(&mut self) {
        let l1 = self.pop();
        let l2 = self.pop();
        let Some(var) = self.as_fn(&l1) else {
            return;
        };
        match var {
            Sym::IntEntry(i) | Sym::StrEntry(i) => {
                let Some(e) = self.cur_entry() else {
                    self.cant_mess();
                    return;
                };
                if let Sym::IntEntry(_) = var {
                    if let Some(n) = self.as_int(&l2) {
                        self.entries[e].ints[i] = n;
                    }
                } else if let Some(s) = self.as_str(&l2) {
                    let s = self.cut_string(s, super::ENT_STR_SIZE, "entry-string-size");
                    self.entries[e].strs[i] = s;
                }
            }
            Sym::IntGlobal(i) => {
                if let Some(n) = self.as_int(&l2) {
                    self.int_globals[i] = n;
                }
            }
            Sym::StrGlobal(i) => {
                if let Some(s) = self.as_str(&l2) {
                    let s = self.cut_string(s, super::GLOB_STR_SIZE, "global-string-size");
                    self.str_globals[i] = s;
                }
            }
            _ => {
                let class = var.class_name();
                self.ex_warn(format!(
                    "You can't assign to type {class}, a nonvariable function class"
                ));
            }
        }
    }
}
