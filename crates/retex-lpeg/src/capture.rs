//! Capture evaluation.
//!
//! During a match the machine only records captures in a flat list: an
//! *open* entry when a capture starts, a *close* entry when it ends, or a
//! single *full* entry for a capture whose extent is known when it is
//! recorded. Backtracking truncates the list. After a successful match (or
//! when a match-time capture closes) the list is walked to produce values.
//!
//! Semantics, from the LPeg manual and black-box tests of LPeg 1.0.1:
//!
//! * a capture that needs "the values of `patt`" (anonymous group,
//!   function, query and numbered captures, back references) uses the
//!   whole match when `patt` produced no value;
//! * a named group produces no value where it stands; its values are used
//!   by table captures (first value only) and back references;
//! * a back reference finds the last complete group with its key that is
//!   not inside another complete capture (re-evaluating the group);
//! * a string capture numbers the nested captures in order, descending
//!   into simple captures only; `%0` is the whole match, `%` followed by a
//!   non-digit is that character;
//! * a substitution capture replaces the match of each nested capture that
//!   has a value by its first value, which must be a string or a number;
//! * a fold capture starts from the first value of its first nested
//!   capture and calls the function with the accumulator and the values of
//!   each following capture.

use mlua::{Lua, MultiValue, Table, Value};

use crate::compile::Program;
use crate::tree::Cap;
use crate::{LpErr, State, call_function, type_name};

/// Maximum nesting of captures during evaluation.
const MAX_NEST: u32 = 2000;

/// Kind of a capture-list entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// Start of a capture with nested entries (`idx` is its definition).
    Open,
    /// End of the innermost open capture.
    Close,
    /// A capture without nested entries (`idx` is its definition).
    Full,
    /// Values produced by a match-time capture (`idx..idx+n` in the
    /// dynamic value list).
    Dyn,
}

/// A capture-list entry.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub kind: Kind,
    /// Start position (0-based); for `Close`, the end position.
    pub pos: usize,
    /// Length of the match for `Full` and `Dyn` entries.
    pub len: usize,
    pub idx: u32,
    pub n: u32,
}

/// Evaluates captures.
pub(crate) struct Eval<'a> {
    pub lua: &'a Lua,
    pub st: &'a State,
    pub caps: &'a [Entry],
    pub subject: &'a [u8],
    pub prog: &'a Program,
    pub dynvals: &'a [Value],
    pub args: &'a [Value],
    pub out: Vec<Value>,
    depth: u32,
}

/// One entry of a string capture's index.
#[derive(Clone, Copy)]
struct StrCap {
    idx: usize,
    start: usize,
    end: usize,
    simple: bool,
}

impl<'a> Eval<'a> {
    pub fn new(
        lua: &'a Lua,
        st: &'a State,
        caps: &'a [Entry],
        subject: &'a [u8],
        prog: &'a Program,
        dynvals: &'a [Value],
        args: &'a [Value],
    ) -> Eval<'a> {
        Eval {
            lua,
            st,
            caps,
            subject,
            prog,
            dynvals,
            args,
            out: Vec::new(),
            depth: 0,
        }
    }

    /// Evaluates the captures in `from..to` (complete captures at the
    /// same level), appending their values to `out`.
    pub fn eval_range(&mut self, from: usize, to: usize) -> Result<(), LpErr> {
        let mut i = from;
        while i < to {
            self.push_capture(&mut i)?;
        }
        Ok(())
    }

    fn sub(&self, start: usize, end: usize) -> Result<Value, LpErr> {
        let s = &self.subject[start.min(self.subject.len())..end.min(self.subject.len())];
        Ok(Value::String(self.lua.create_string(s)?))
    }

    fn cap_def(&self, e: &Entry) -> &'a Cap {
        &self.prog.caps[e.idx as usize]
    }

    /// Skips the capture at `*i`; returns its end position.
    fn skip(&self, i: &mut usize) -> usize {
        let e = self.caps[*i];
        match e.kind {
            Kind::Full | Kind::Dyn => {
                *i += 1;
                e.pos + e.len
            }
            Kind::Close => {
                *i += 1;
                e.pos
            }
            Kind::Open => {
                let mut depth = 0usize;
                loop {
                    *i += 1;
                    let c = self.caps[*i];
                    match c.kind {
                        Kind::Open => depth += 1,
                        Kind::Close => {
                            if depth == 0 {
                                *i += 1;
                                return c.pos;
                            }
                            depth -= 1;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Evaluates the nested captures of the capture at `*i`, advancing past
    /// it. Returns the number of values pushed and the end position.
    fn push_nested(&mut self, i: &mut usize) -> Result<(usize, usize), LpErr> {
        let e = self.caps[*i];
        *i += 1;
        if e.kind != Kind::Open {
            return Ok((0, e.pos + e.len));
        }
        let mut n = 0;
        while self.caps[*i].kind != Kind::Close {
            n += self.push_capture(i)?.0;
        }
        let end = self.caps[*i].pos;
        *i += 1;
        Ok((n, end))
    }

    /// Like [`push_nested`](Self::push_nested), but pushes the whole match
    /// when there are no nested values.
    fn push_nested_or_match(&mut self, i: &mut usize) -> Result<(usize, usize), LpErr> {
        let start = self.caps[*i].pos;
        let (n, end) = self.push_nested(i)?;
        if n == 0 {
            let v = self.sub(start, end)?;
            self.out.push(v);
            return Ok((1, end));
        }
        Ok((n, end))
    }

    /// Pushes the values of the capture at `*i` and advances past it.
    /// Returns the number of values and the end position.
    pub fn push_capture(&mut self, i: &mut usize) -> Result<(usize, usize), LpErr> {
        if self.depth >= MAX_NEST || !crate::stack_ok() {
            return Err(LpErr::Msg("too many nested captures".into()));
        }
        // Before mlua runs out of slots for the values' references (a
        // panic past about 10^6): the Lua stack would overflow anyway.
        if self.out.len() > crate::api::MAX_RESULTS {
            return Err(LpErr::Raw(Value::String(
                self.lua.create_string("stack overflow")?,
            )));
        }
        self.depth += 1;
        let r = self.push_capture_inner(i);
        self.depth -= 1;
        r
    }

    fn push_capture_inner(&mut self, i: &mut usize) -> Result<(usize, usize), LpErr> {
        let e = self.caps[*i];
        match e.kind {
            Kind::Dyn => {
                *i += 1;
                let (a, b) = (e.idx as usize, e.idx as usize + e.n as usize);
                self.out.extend_from_slice(&self.dynvals[a..b]);
                return Ok((e.n as usize, e.pos + e.len));
            }
            Kind::Close => {
                *i += 1;
                return Ok((0, e.pos));
            }
            _ => {}
        }
        match self.cap_def(&e) {
            Cap::Simple => {
                let slot = self.out.len();
                self.out.push(Value::Nil);
                let (n, end) = self.push_nested(i)?;
                self.out[slot] = self.sub(e.pos, end)?;
                Ok((n + 1, end))
            }
            Cap::Position => {
                let end = self.skip(i);
                self.out.push(Value::Integer(e.pos as i64 + 1));
                Ok((1, end))
            }
            Cap::Const(vals) => {
                let end = self.skip(i);
                self.out.extend(vals.iter().cloned());
                Ok((vals.len(), end))
            }
            Cap::Arg(k) => {
                let end = self.skip(i);
                let k = *k as usize;
                match self.args.get(k - 1) {
                    Some(v) => self.out.push(v.clone()),
                    None => {
                        return Err(LpErr::Msg(format!(
                            "reference to absent extra argument #{k}"
                        )));
                    }
                }
                Ok((1, end))
            }
            Cap::Back(key) => {
                let g = self.find_back(*i, key)?;
                let end = self.skip(i);
                let mut j = g;
                let (n, _) = self.push_nested_or_match(&mut j)?;
                Ok((n, end))
            }
            Cap::Group(None) | Cap::RunTime(_) => self.push_nested_or_match(i),
            Cap::Group(Some(_)) => {
                let end = self.skip(i);
                Ok((0, end))
            }
            Cap::Table => self.table(i),
            Cap::Subst => self.subst(i),
            Cap::Fold(f) => self.fold(i, f),
            Cap::Num(k) => {
                let k = *k as usize;
                if k == 0 {
                    let end = self.skip(i);
                    return Ok((0, end));
                }
                let base = self.out.len();
                let (n, end) = self.push_nested_or_match(i)?;
                if k > n {
                    return Err(LpErr::Msg(format!("no capture '{k}'")));
                }
                let v = self.out[base + k - 1].clone();
                self.out.truncate(base);
                self.out.push(v);
                Ok((1, end))
            }
            Cap::Str(fmt) => self.string(i, fmt),
            Cap::Query(t) => {
                let base = self.out.len();
                let (_, end) = self.push_nested_or_match(i)?;
                let key = self.out[base].clone();
                self.out.truncate(base);
                let v: Value = match t {
                    Value::Table(t) if t.metatable().is_none() => t.raw_get(key)?,
                    _ => {
                        let mut args = MultiValue::new();
                        args.push_back(t.clone());
                        args.push_back(key);
                        let r = call_function(
                            &self.st.pcall,
                            &Value::Function(self.st.index.clone()),
                            args,
                        )?;
                        r.into_iter().next().unwrap_or(Value::Nil)
                    }
                };
                if v.is_nil() {
                    return Ok((0, end));
                }
                self.out.push(v);
                Ok((1, end))
            }
            Cap::Func(f) => {
                let base = self.out.len();
                let (_, end) = self.push_nested_or_match(i)?;
                let args: MultiValue = self.out.drain(base..).collect();
                let res = call_function(&self.st.pcall, f, args)?;
                let n = res.len();
                self.out.extend(res);
                Ok((n, end))
            }
        }
    }

    fn is_group_named(&self, e: &Entry, key: &Value) -> bool {
        matches!(e.kind, Kind::Open | Kind::Full)
            && matches!(self.cap_def(e), Cap::Group(Some(k)) if k == key)
    }

    /// Finds the group a back reference at `i` refers to.
    fn find_back(&self, i: usize, key: &Value) -> Result<usize, LpErr> {
        let mut j = i;
        while j > 0 {
            j -= 1;
            let e = self.caps[j];
            match e.kind {
                Kind::Close => {
                    // Find the matching open entry.
                    let mut depth = 0usize;
                    let mut k = j;
                    loop {
                        k -= 1;
                        match self.caps[k].kind {
                            Kind::Close => depth += 1,
                            Kind::Open => {
                                if depth == 0 {
                                    break;
                                }
                                depth -= 1;
                            }
                            _ => {}
                        }
                    }
                    if self.is_group_named(&self.caps[k], key) {
                        return Ok(k);
                    }
                    j = k;
                }
                Kind::Full => {
                    if self.is_group_named(&e, key) {
                        return Ok(j);
                    }
                }
                // An open entry here encloses the reference.
                Kind::Open | Kind::Dyn => {}
            }
        }
        let name = crate::key_name(self.lua, key);
        Err(LpErr::Msg(format!("back reference '{name}' not found")))
    }

    fn table(&mut self, i: &mut usize) -> Result<(usize, usize), LpErr> {
        let e = self.caps[*i];
        let t: Table = self.lua.create_table()?;
        *i += 1;
        if e.kind != Kind::Open {
            self.out.push(Value::Table(t));
            return Ok((1, e.pos + e.len));
        }
        let mut k: i64 = 1;
        while self.caps[*i].kind != Kind::Close {
            let c = self.caps[*i];
            let base = self.out.len();
            if c.kind != Kind::Dyn
                && let Cap::Group(Some(key)) = self.cap_def(&c)
            {
                let (n, _) = self.push_nested_or_match(i)?;
                if n > 0 {
                    let v = self.out[base].clone();
                    t.raw_set(key.clone(), v)?;
                }
                self.out.truncate(base);
            } else {
                self.push_capture(i)?;
                for v in self.out.drain(base..) {
                    t.raw_set(k, v)?;
                    k += 1;
                }
            }
        }
        *i += 1;
        self.out.push(Value::Table(t));
        Ok((1, self.caps[*i - 1].pos))
    }

    /// Appends the string form of a capture value (strings and numbers).
    fn append_value(&self, buf: &mut Vec<u8>, v: &Value, what: &str) -> Result<(), LpErr> {
        match v {
            Value::String(s) => buf.extend_from_slice(&s.as_bytes()),
            Value::Integer(_) | Value::Number(_) => {
                if let Some(s) = self.lua.coerce_string(v.clone())? {
                    buf.extend_from_slice(&s.as_bytes());
                }
            }
            _ => {
                return Err(LpErr::Msg(format!(
                    "invalid {what} value (a {})",
                    type_name(v)
                )));
            }
        }
        Ok(())
    }

    fn subst(&mut self, i: &mut usize) -> Result<(usize, usize), LpErr> {
        let e = self.caps[*i];
        *i += 1;
        if e.kind != Kind::Open {
            let end = e.pos + e.len;
            let v = self.sub(e.pos, end)?;
            self.out.push(v);
            return Ok((1, end));
        }
        let mut buf = Vec::new();
        let mut cur = e.pos;
        while self.caps[*i].kind != Kind::Close {
            let start = self.caps[*i].pos;
            let base = self.out.len();
            let (n, end) = self.push_capture(i)?;
            if start > cur {
                buf.extend_from_slice(&self.subject[cur..start]);
                cur = start;
            }
            if n > 0 {
                let v = self.out[base].clone();
                self.append_value(&mut buf, &v, "replacement")?;
                cur = cur.max(end);
            }
            self.out.truncate(base);
        }
        let end = self.caps[*i].pos;
        *i += 1;
        if end > cur {
            buf.extend_from_slice(&self.subject[cur..end]);
        }
        self.out.push(Value::String(self.lua.create_string(&buf)?));
        Ok((1, end))
    }

    fn fold(&mut self, i: &mut usize, f: &Value) -> Result<(usize, usize), LpErr> {
        let e = self.caps[*i];
        *i += 1;
        let no_init = || LpErr::Msg("no initial value for fold capture".into());
        if e.kind != Kind::Open || self.caps[*i].kind == Kind::Close {
            return Err(no_init());
        }
        let base = self.out.len();
        let (n, _) = self.push_capture(i)?;
        if n == 0 {
            return Err(no_init());
        }
        self.out.truncate(base + 1);
        let mut acc = self.out.pop().unwrap_or(Value::Nil);
        while self.caps[*i].kind != Kind::Close {
            let b = self.out.len();
            self.push_capture(i)?;
            let mut args: MultiValue = self.out.drain(b..).collect();
            args.push_front(acc);
            let res = call_function(&self.st.pcall, f, args)?;
            acc = res.into_iter().next().unwrap_or(Value::Nil);
        }
        let end = self.caps[*i].pos;
        *i += 1;
        self.out.push(acc);
        Ok((1, end))
    }

    /// Collects the nested captures a string capture can refer to.
    fn collect_strcaps(&self, i: &mut usize, list: &mut Vec<StrCap>) -> Result<(), LpErr> {
        if !crate::stack_ok() {
            return Err(LpErr::Msg("too many nested captures".into()));
        }
        // `*i` is the first nested entry; stop at the closing entry.
        while self.caps[*i].kind != Kind::Close {
            let c = self.caps[*i];
            let idx = *i;
            let simple = c.kind != Kind::Dyn && matches!(self.cap_def(&c), Cap::Simple);
            let slot = list.len();
            if slot < 10 {
                list.push(StrCap {
                    idx,
                    start: c.pos,
                    end: c.pos,
                    simple,
                });
            }
            let end = if simple && c.kind == Kind::Open {
                *i += 1;
                self.collect_strcaps(i, list)?;
                let end = self.caps[*i].pos;
                *i += 1;
                end
            } else {
                self.skip(i)
            };
            if slot < 10 {
                list[slot].end = end;
            }
        }
        Ok(())
    }

    fn string(&mut self, i: &mut usize, fmt: &[u8]) -> Result<(usize, usize), LpErr> {
        let e = self.caps[*i];
        let mut list = vec![StrCap {
            idx: *i,
            start: e.pos,
            end: e.pos,
            simple: true,
        }];
        *i += 1;
        let end = if e.kind == Kind::Open {
            self.collect_strcaps(i, &mut list)?;
            let end = self.caps[*i].pos;
            *i += 1;
            end
        } else {
            e.pos + e.len
        };
        list[0].end = end;
        let mut buf = Vec::with_capacity(fmt.len());
        let mut k = 0;
        while k < fmt.len() {
            let c = fmt[k];
            k += 1;
            if c != b'%' {
                buf.push(c);
                continue;
            }
            let Some(&d) = fmt.get(k) else {
                // A trailing '%' stands for the string's terminating zero.
                buf.push(0);
                break;
            };
            k += 1;
            if !d.is_ascii_digit() {
                buf.push(d);
                continue;
            }
            let l = (d - b'0') as usize;
            if l >= list.len() {
                return Err(LpErr::Msg(format!("invalid capture index ({l})")));
            }
            let sc = list[l];
            if l == 0 || sc.simple {
                buf.extend_from_slice(&self.subject[sc.start..sc.end]);
            } else {
                let base = self.out.len();
                let mut j = sc.idx;
                let (n, _) = self.push_capture(&mut j)?;
                if n == 0 {
                    return Err(LpErr::Msg(format!("no values in capture index {l}")));
                }
                let v = self.out[base].clone();
                self.out.truncate(base);
                self.append_value(&mut buf, &v, "capture")?;
            }
        }
        self.out.push(Value::String(self.lua.create_string(&buf)?));
        Ok((1, end))
    }
}
