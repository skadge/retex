//! `unicode.utf8.find`, `match`, `gmatch` and `gsub` (slnunicode, as
//! LuaTeX has it): Lua's patterns over UTF-8 characters. Implemented from
//! the Lua 5.1 reference manual's description of patterns and from
//! observations of `texlua`:
//!
//! * a pattern item matches a whole character (`.` matches `é`), but the
//!   positions given and returned are byte positions (`find("éaé_b", "_")`
//!   is 6);
//! * the classes are Unicode's: `%a` letters, `%l` and `%u` lower and upper
//!   case, `%d` numbers (`٣`), `%s` white space (the no-break space), `%c`
//!   controls, `%p` other graphic characters (`«`), `%w` letters and
//!   numbers; `%x` is ASCII's hexadecimal digits;
//! * there is no frontier pattern: `%f` is a literal `f`, as in Lua 5.1.

use mlua::{Lua, MultiValue, Value};

/// A subject or pattern: its characters and their byte offsets (with the
/// length of the string at the end).
struct Chars {
    c: Vec<u32>,
    off: Vec<usize>,
}

/// Decodes UTF-8; a byte that does not start a valid sequence is a
/// character of its own.
fn decode(b: &[u8]) -> Chars {
    let mut c = Vec::with_capacity(b.len());
    let mut off = Vec::with_capacity(b.len() + 1);
    let mut i = 0;
    while i < b.len() {
        off.push(i);
        let x = b[i];
        let (n, init) = match x {
            0x00..=0x7f => (1, u32::from(x)),
            0xc2..=0xdf => (2, u32::from(x & 0x1f)),
            0xe0..=0xef => (3, u32::from(x & 0x0f)),
            0xf0..=0xf4 => (4, u32::from(x & 0x07)),
            _ => (1, u32::from(x)),
        };
        if n > 1 && i + n <= b.len() && b[i + 1..i + n].iter().all(|&y| y & 0xc0 == 0x80) {
            let v = b[i + 1..i + n]
                .iter()
                .fold(init, |a, &y| (a << 6) | u32::from(y & 0x3f));
            c.push(v);
            i += n;
        } else {
            c.push(u32::from(x));
            i += 1;
        }
    }
    off.push(b.len());
    Chars { c, off }
}

const MAX_CAPTURES: usize = 32;
const CAP_UNFINISHED: isize = -1;
const CAP_POSITION: isize = -2;

struct Matcher<'a> {
    s: &'a [u32],
    p: &'a [u32],
    level: usize,
    /// Start (character index) and length (or a `CAP_*` marker).
    capture: [(usize, isize); MAX_CAPTURES],
    depth: usize,
}

fn ch(c: char) -> u32 {
    c as u32
}

fn class_matches(c: u32, cl: u32) -> bool {
    let Some(x) = char::from_u32(c) else {
        return false;
    };
    let lower = char::from_u32(cl).map_or(cl, |k| k.to_ascii_lowercase() as u32);
    let res = match char::from_u32(lower) {
        Some('a') => x.is_alphabetic(),
        Some('c') => x.is_control(),
        Some('d') => x.is_numeric(),
        Some('l') => x.is_lowercase(),
        Some('p') => !x.is_alphanumeric() && !x.is_whitespace() && !x.is_control() && c > 0x20,
        Some('s') => x.is_whitespace(),
        Some('u') => x.is_uppercase(),
        Some('w') => x.is_alphanumeric(),
        Some('x') => x.is_ascii_hexdigit(),
        _ => return cl == c,
    };
    if char::from_u32(cl).is_some_and(|k| k.is_ascii_uppercase()) {
        !res
    } else {
        res
    }
}

impl Matcher<'_> {
    /// The index after the single-character class at `pi`.
    fn class_end(&self, mut pi: usize) -> Result<usize, String> {
        let p = self.p;
        let c = p[pi];
        pi += 1;
        if c == ch('%') {
            if pi >= p.len() {
                return Err("malformed pattern (ends with '%')".into());
            }
            return Ok(pi + 1);
        }
        if c == ch('[') {
            if pi < p.len() && p[pi] == ch('^') {
                pi += 1;
            }
            // Look for a ']'; the first character is never the end.
            loop {
                if pi >= p.len() {
                    return Err("malformed pattern (missing ']')".into());
                }
                let cc = p[pi];
                pi += 1;
                if cc == ch('%') {
                    if pi >= p.len() {
                        return Err("malformed pattern (missing ']')".into());
                    }
                    pi += 1;
                }
                if pi < p.len() && p[pi] == ch(']') {
                    return Ok(pi + 1);
                }
                if pi >= p.len() {
                    return Err("malformed pattern (missing ']')".into());
                }
            }
        }
        Ok(pi)
    }

    /// Whether character `c` is in the set `[...]` from `pi` (at `[`) to
    /// `ec` (at `]`).
    fn match_bracket(&self, c: u32, mut pi: usize, ec: usize) -> bool {
        let p = self.p;
        let mut sig = true;
        if p[pi + 1] == ch('^') {
            sig = false;
            pi += 1;
        }
        pi += 1;
        while pi < ec {
            if p[pi] == ch('%') && pi + 1 < ec {
                pi += 1;
                if class_matches(c, p[pi]) {
                    return sig;
                }
                pi += 1;
            } else if pi + 2 < ec && p[pi + 1] == ch('-') {
                if p[pi] <= c && c <= p[pi + 2] {
                    return sig;
                }
                pi += 3;
            } else {
                if p[pi] == c {
                    return sig;
                }
                pi += 1;
            }
        }
        !sig
    }

    fn single_match(&self, si: usize, pi: usize, ep: usize) -> bool {
        if si >= self.s.len() {
            return false;
        }
        let c = self.s[si];
        let pc = self.p[pi];
        if pc == ch('.') {
            true
        } else if pc == ch('%') {
            class_matches(c, self.p[pi + 1])
        } else if pc == ch('[') {
            self.match_bracket(c, pi, ep - 1)
        } else {
            pc == c
        }
    }

    fn do_match(&mut self, mut si: usize, mut pi: usize) -> Result<Option<usize>, String> {
        self.depth += 1;
        if self.depth > 200 {
            self.depth -= 1;
            return Err("pattern too complex".into());
        }
        let r = loop {
            if pi >= self.p.len() {
                break Ok(Some(si));
            }
            let pc = self.p[pi];
            if pc == ch('(') {
                break if pi + 1 < self.p.len() && self.p[pi + 1] == ch(')') {
                    self.start_capture(si, pi + 2, CAP_POSITION)
                } else {
                    self.start_capture(si, pi + 1, CAP_UNFINISHED)
                };
            }
            if pc == ch(')') {
                break self.end_capture(si, pi + 1);
            }
            if pc == ch('$') && pi + 1 == self.p.len() {
                break Ok((si == self.s.len()).then_some(si));
            }
            if pc == ch('%') && pi + 1 < self.p.len() {
                let n = self.p[pi + 1];
                if n == ch('b') {
                    match self.match_balance(si, pi + 2)? {
                        Some(e) => {
                            si = e;
                            pi += 4;
                            continue;
                        }
                        None => break Ok(None),
                    }
                }
                if (ch('0')..=ch('9')).contains(&n) {
                    match self.match_capture(si, n)? {
                        Some(e) => {
                            si = e;
                            pi += 2;
                            continue;
                        }
                        None => break Ok(None),
                    }
                }
            }
            let ep = self.class_end(pi)?;
            let m = self.single_match(si, pi, ep);
            let next = self.p.get(ep).copied();
            if next == Some(ch('?')) {
                if m && let Some(r) = self.do_match(si + 1, ep + 1)? {
                    break Ok(Some(r));
                }
                pi = ep + 1;
                continue;
            }
            if next == Some(ch('*')) {
                break self.max_expand(si, pi, ep);
            }
            if next == Some(ch('+')) {
                break if m {
                    self.max_expand(si + 1, pi, ep)
                } else {
                    Ok(None)
                };
            }
            if next == Some(ch('-')) {
                break self.min_expand(si, pi, ep);
            }
            if !m {
                break Ok(None);
            }
            si += 1;
            pi = ep;
        };
        self.depth -= 1;
        r
    }

    fn max_expand(&mut self, si: usize, pi: usize, ep: usize) -> Result<Option<usize>, String> {
        let mut i = 0;
        while self.single_match(si + i, pi, ep) {
            i += 1;
        }
        loop {
            if let Some(r) = self.do_match(si + i, ep + 1)? {
                return Ok(Some(r));
            }
            if i == 0 {
                return Ok(None);
            }
            i -= 1;
        }
    }

    fn min_expand(&mut self, mut si: usize, pi: usize, ep: usize) -> Result<Option<usize>, String> {
        loop {
            if let Some(r) = self.do_match(si, ep + 1)? {
                return Ok(Some(r));
            }
            if self.single_match(si, pi, ep) {
                si += 1;
            } else {
                return Ok(None);
            }
        }
    }

    fn start_capture(
        &mut self,
        si: usize,
        pi: usize,
        what: isize,
    ) -> Result<Option<usize>, String> {
        if self.level >= MAX_CAPTURES {
            return Err("too many captures".into());
        }
        self.capture[self.level] = (si, what);
        self.level += 1;
        let r = self.do_match(si, pi)?;
        if r.is_none() {
            self.level -= 1;
        }
        Ok(r)
    }

    fn end_capture(&mut self, si: usize, pi: usize) -> Result<Option<usize>, String> {
        let l = (0..self.level)
            .rev()
            .find(|&i| self.capture[i].1 == CAP_UNFINISHED)
            .ok_or("invalid pattern capture")?;
        self.capture[l].1 = (si - self.capture[l].0) as isize;
        let r = self.do_match(si, pi)?;
        if r.is_none() {
            self.capture[l].1 = CAP_UNFINISHED;
        }
        Ok(r)
    }

    fn match_balance(&self, si: usize, pi: usize) -> Result<Option<usize>, String> {
        if pi + 1 >= self.p.len() {
            return Err("unbalanced pattern".into());
        }
        if si >= self.s.len() || self.s[si] != self.p[pi] {
            return Ok(None);
        }
        let (b, e) = (self.p[pi], self.p[pi + 1]);
        let mut cont = 1;
        let mut i = si + 1;
        while i < self.s.len() {
            let c = self.s[i];
            if c == e {
                cont -= 1;
                if cont == 0 {
                    return Ok(Some(i + 1));
                }
            } else if c == b {
                cont += 1;
            }
            i += 1;
        }
        Ok(None)
    }

    fn match_capture(&self, si: usize, n: u32) -> Result<Option<usize>, String> {
        let l = (n - ch('1')) as usize;
        if l >= self.level || self.capture[l].1 == CAP_UNFINISHED {
            return Err("invalid capture index".into());
        }
        let (st, len) = self.capture[l];
        let len = len.max(0) as usize;
        if self.s.len() - si >= len && self.s[st..st + len] == self.s[si..si + len] {
            Ok(Some(si + len))
        } else {
            Ok(None)
        }
    }
}

/// A capture (or the whole match when there are none), as a Lua value.
fn capture_value(
    lua: &Lua,
    m: &Matcher,
    s: &Chars,
    bytes: &[u8],
    i: usize,
    st: usize,
    e: usize,
) -> mlua::Result<Value> {
    if i >= m.level {
        if i == 0 {
            return Ok(Value::String(
                lua.create_string(&bytes[s.off[st]..s.off[e]])?,
            ));
        }
        return Err(mlua::Error::RuntimeError("invalid capture index".into()));
    }
    let (cs, len) = m.capture[i];
    if len == CAP_POSITION {
        return Ok(Value::Integer((s.off[cs] + 1) as i64));
    }
    let len = len.max(0) as usize;
    Ok(Value::String(
        lua.create_string(&bytes[s.off[cs]..s.off[cs + len]])?,
    ))
}

fn captures(
    lua: &Lua,
    m: &Matcher,
    s: &Chars,
    bytes: &[u8],
    st: usize,
    e: usize,
    whole: bool,
) -> mlua::Result<Vec<Value>> {
    let n = if m.level == 0 && whole { 1 } else { m.level };
    (0..n)
        .map(|i| capture_value(lua, m, s, bytes, i, st, e))
        .collect()
}

/// The character index of byte position `init` (1-based, negative from
/// the end), clamped to the string.
fn start_index(s: &Chars, init: Option<i64>) -> usize {
    let len = s.off[s.off.len() - 1] as i64;
    let mut i = init.unwrap_or(1);
    if i < 0 {
        i += len + 1;
    }
    let byte = (i.max(1) - 1).min(len) as usize;
    s.off.partition_point(|&o| o < byte)
}

fn has_specials(p: &[u8]) -> bool {
    p.iter().any(|b| b"^$*+?.([%-".contains(b))
}

fn err(e: String) -> mlua::Error {
    mlua::Error::RuntimeError(e)
}

fn find_aux(
    lua: &Lua,
    sv: mlua::LuaString,
    pv: mlua::LuaString,
    init: Option<i64>,
    plain: bool,
    find: bool,
) -> mlua::Result<MultiValue> {
    let bytes = sv.as_bytes().to_vec();
    let pb = pv.as_bytes().to_vec();
    let s = decode(&bytes);
    let st = start_index(&s, init);
    if find && (plain || !has_specials(&pb)) {
        let from = s.off[st];
        let found = if pb.is_empty() {
            Some(from)
        } else {
            bytes[from..]
                .windows(pb.len())
                .position(|w| w == &pb[..])
                .map(|k| k + from)
        };
        return Ok(match found {
            Some(k) => MultiValue::from_iter([
                Value::Integer(k as i64 + 1),
                Value::Integer((k + pb.len()) as i64),
            ]),
            None => MultiValue::from_iter([Value::Nil]),
        });
    }
    let p = decode(&pb);
    let (anchor, pstart) = match p.c.first() {
        Some(&c) if c == ch('^') => (true, 1),
        _ => (false, 0),
    };
    let mut si = st;
    loop {
        let mut m = Matcher {
            s: &s.c,
            p: &p.c[pstart..],
            level: 0,
            capture: [(0, 0); MAX_CAPTURES],
            depth: 0,
        };
        if let Some(e) = m.do_match(si, 0).map_err(err)? {
            let mut out = Vec::new();
            if find {
                out.push(Value::Integer(s.off[si] as i64 + 1));
                out.push(Value::Integer(s.off[e] as i64));
                out.extend(captures(lua, &m, &s, &bytes, si, e, false)?);
            } else {
                out.extend(captures(lua, &m, &s, &bytes, si, e, true)?);
            }
            return Ok(MultiValue::from_iter(out));
        }
        si += 1;
        if anchor || si > s.c.len() {
            return Ok(MultiValue::from_iter([Value::Nil]));
        }
    }
}

/// `unicode.utf8.find(s, pattern [, init [, plain]])`.
pub fn find(
    lua: &Lua,
    (s, p, init, plain): (mlua::LuaString, mlua::LuaString, Option<i64>, Option<Value>),
) -> mlua::Result<MultiValue> {
    let plain = plain.is_some_and(|v| !matches!(v, Value::Nil | Value::Boolean(false)));
    find_aux(lua, s, p, init, plain, true)
}

/// `unicode.utf8.match(s, pattern [, init])`.
pub fn match_(
    lua: &Lua,
    (s, p, init): (mlua::LuaString, mlua::LuaString, Option<i64>),
) -> mlua::Result<MultiValue> {
    find_aux(lua, s, p, init, false, false)
}

/// `unicode.utf8.gmatch(s, pattern)` (and `gfind`).
pub fn gmatch(
    lua: &Lua,
    (sv, pv): (mlua::LuaString, mlua::LuaString),
) -> mlua::Result<mlua::Function> {
    let bytes = sv.as_bytes().to_vec();
    let s = decode(&bytes);
    let p = decode(&pv.as_bytes());
    let mut pos = 0usize;
    lua.create_function_mut(move |lua, ()| {
        while pos <= s.c.len() {
            let mut m = Matcher {
                s: &s.c,
                p: &p.c,
                level: 0,
                capture: [(0, 0); MAX_CAPTURES],
                depth: 0,
            };
            if let Some(e) = m.do_match(pos, 0).map_err(err)? {
                let st = pos;
                pos = if e == st { e + 1 } else { e };
                return Ok(MultiValue::from_iter(captures(
                    lua, &m, &s, &bytes, st, e, true,
                )?));
            }
            pos += 1;
        }
        Ok(MultiValue::from_iter([Value::Nil]))
    })
}

/// `unicode.utf8.gsub(s, pattern, repl [, n])`.
pub fn gsub(
    lua: &Lua,
    (sv, pv, repl, max_n): (mlua::LuaString, mlua::LuaString, Value, Option<i64>),
) -> mlua::Result<(mlua::LuaString, i64)> {
    let bytes = sv.as_bytes().to_vec();
    let s = decode(&bytes);
    let pb = pv.as_bytes().to_vec();
    let p = decode(&pb);
    let (anchor, pstart) = match p.c.first() {
        Some(&c) if c == ch('^') => (true, 1),
        _ => (false, 0),
    };
    let max_n = max_n.unwrap_or(i64::MAX);
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut si = 0usize;
    let mut n = 0i64;
    while n < max_n {
        let mut m = Matcher {
            s: &s.c,
            p: &p.c[pstart..],
            level: 0,
            capture: [(0, 0); MAX_CAPTURES],
            depth: 0,
        };
        let e = m.do_match(si, 0).map_err(err)?;
        if let Some(e) = e {
            n += 1;
            let whole = &bytes[s.off[si]..s.off[e]];
            let replacement: Option<Vec<u8>> = match &repl {
                Value::String(r) => {
                    let r = r.as_bytes();
                    let mut v = Vec::new();
                    let mut i = 0;
                    while i < r.len() {
                        if r[i] == b'%' && i + 1 < r.len() {
                            i += 1;
                            let d = r[i];
                            if d == b'0' {
                                v.extend_from_slice(whole);
                            } else if d.is_ascii_digit() {
                                let val = capture_value(
                                    lua,
                                    &m,
                                    &s,
                                    &bytes,
                                    usize::from(d - b'1'),
                                    si,
                                    e,
                                )?;
                                match val {
                                    Value::String(x) => v.extend_from_slice(&x.as_bytes()),
                                    Value::Integer(k) => {
                                        v.extend_from_slice(k.to_string().as_bytes())
                                    }
                                    _ => {}
                                }
                            } else {
                                v.push(d);
                            }
                        } else {
                            v.push(r[i]);
                        }
                        i += 1;
                    }
                    Some(v)
                }
                Value::Integer(_) | Value::Number(_) => {
                    let st: mlua::LuaString = lua
                        .coerce_string(repl.clone())?
                        .ok_or_else(|| mlua::Error::RuntimeError("invalid replacement".into()))?;
                    Some(st.as_bytes().to_vec())
                }
                Value::Table(t) => {
                    let k = capture_value(lua, &m, &s, &bytes, 0, si, e)?;
                    to_bytes(lua, t.get::<Value>(k)?)?
                }
                Value::Function(f) => {
                    let args = captures(lua, &m, &s, &bytes, si, e, true)?;
                    to_bytes(lua, f.call::<Value>(MultiValue::from_iter(args))?)?
                }
                _ => {
                    return Err(mlua::Error::RuntimeError(
                        "bad argument #3 to 'gsub' (string/function/table expected)".into(),
                    ));
                }
            };
            match replacement {
                Some(r) => out.extend_from_slice(&r),
                None => out.extend_from_slice(whole),
            }
            if e > si {
                si = e;
            } else {
                if si < s.c.len() {
                    out.extend_from_slice(&bytes[s.off[si]..s.off[si + 1]]);
                }
                si += 1;
            }
        } else if si < s.c.len() {
            out.extend_from_slice(&bytes[s.off[si]..s.off[si + 1]]);
            si += 1;
        } else {
            break;
        }
        if si > s.c.len() || anchor {
            break;
        }
    }
    if si < s.c.len() {
        out.extend_from_slice(&bytes[s.off[si]..]);
    }
    Ok((lua.create_string(&out)?, n))
}

/// A replacement value: nil or false keeps the match.
fn to_bytes(lua: &Lua, v: Value) -> mlua::Result<Option<Vec<u8>>> {
    match v {
        Value::Nil | Value::Boolean(false) => Ok(None),
        Value::String(s) => Ok(Some(s.as_bytes().to_vec())),
        Value::Integer(_) | Value::Number(_) => {
            Ok(lua.coerce_string(v)?.map(|s| s.as_bytes().to_vec()))
        }
        _ => Err(mlua::Error::RuntimeError(
            "invalid replacement value (a table)".into(),
        )),
    }
}

/// `unicode.utf8.reverse(s)`: the characters in reverse order.
pub fn reverse(lua: &Lua, s: mlua::LuaString) -> mlua::Result<mlua::LuaString> {
    let b = s.as_bytes().to_vec();
    let d = decode(&b);
    let mut out = Vec::with_capacity(b.len());
    for i in (0..d.c.len()).rev() {
        out.extend_from_slice(&b[d.off[i]..d.off[i + 1]]);
    }
    lua.create_string(&out)
}
