//! The matching machine.
//!
//! A straightforward interpreter over [`Inst`]. The backtrack stack holds
//! choice points (resume address, position, capture-list length) and
//! return addresses. Its size is limited like LPeg's: the limit is the
//! value set by `lpeg.setmaxstack` (default 400), but never less than 400
//! entries, and the entry that ends the match counts.
//!
//! The stack, the capture list and the list of values produced by
//! match-time captures are reused between matches, so a match allocates
//! nothing per character.

use mlua::{Lua, MultiValue, Value};

use crate::capture::{Entry, Eval, Kind};
use crate::compile::{Inst, Program};
use crate::tree::Cap;
use crate::{LpErr, State, call_function};

/// Minimum capacity of the backtrack stack.
pub(crate) const MIN_STACK: usize = 400;

/// Marker for return-address frames.
const CALL: usize = usize::MAX;
/// Resume address of the bottom frame.
const GIVEUP: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Frame {
    pc: u32,
    caps: u32,
    pos: usize,
}

/// Reusable match buffers.
#[derive(Default)]
pub(crate) struct Buffers {
    stack: Vec<Frame>,
    pub caps: Vec<Entry>,
    pub dynvals: Vec<Value>,
    /// (capture-list index, end of its values in `dynvals`) for each `Dyn`
    /// entry, in list order.
    dynmarks: Vec<(usize, usize)>,
    /// Value stack for capture evaluation.
    pub out: Vec<Value>,
}

impl Buffers {
    /// Drops references to Lua values and shrinks oversized buffers.
    pub fn reset(&mut self) {
        self.dynvals.clear();
        self.dynmarks.clear();
        if self.stack.capacity() > 4096 {
            self.stack = Vec::new();
        }
        if self.caps.capacity() > 1 << 16 {
            self.caps = Vec::new();
        }
    }
}

/// Inputs of a match besides the program.
pub(crate) struct MatchInput<'a> {
    pub lua: &'a Lua,
    pub st: &'a State,
    /// The subject (passed to match-time captures).
    pub subject: &'a mlua::LuaString,
    pub bytes: &'a [u8],
    pub args: &'a [Value],
    pub max_stack: usize,
}

fn overflow(max: usize) -> LpErr {
    LpErr::Msg(format!("backtrack stack overflow (current limit is {max})"))
}

/// Runs `prog` from position `init`. Returns the end position of a
/// successful match; the captures are left in `buf.caps`.
pub(crate) fn run(
    prog: &Program,
    inp: &MatchInput,
    init: usize,
    buf: &mut Buffers,
) -> Result<Option<usize>, LpErr> {
    let code = &prog.code[..];
    let s = inp.bytes;
    let len = s.len();
    let limit = inp.max_stack.max(MIN_STACK);
    buf.stack.clear();
    buf.caps.clear();
    buf.dynvals.clear();
    buf.dynmarks.clear();
    buf.stack.push(Frame {
        pc: GIVEUP,
        caps: 0,
        pos: init,
    });
    let mut pc = 0usize;
    let mut pos = init;
    loop {
        // Each arm either continues with the next instruction or falls
        // through to the failure code below.
        match code[pc] {
            Inst::Any => {
                if pos < len {
                    pos += 1;
                    pc += 1;
                    continue;
                }
            }
            Inst::AnyN(n) => {
                if len - pos >= n as usize {
                    pos += n as usize;
                    pc += 1;
                    continue;
                }
            }
            Inst::Char(c) => {
                if pos < len && s[pos] == c {
                    pos += 1;
                    pc += 1;
                    continue;
                }
            }
            Inst::Set(i) => {
                if pos < len && prog.sets[i as usize].has(s[pos]) {
                    pos += 1;
                    pc += 1;
                    continue;
                }
            }
            Inst::Str(i) => {
                let lit = &prog.strs[i as usize];
                if s[pos..].starts_with(lit) {
                    pos += lit.len();
                    pc += 1;
                    continue;
                }
            }
            Inst::Span(i) => {
                let set = &prog.sets[i as usize];
                while pos < len && set.has(s[pos]) {
                    pos += 1;
                }
                pc += 1;
                continue;
            }
            Inst::TestAny(t) => {
                pc = if pos < len { pc + 1 } else { t as usize };
                continue;
            }
            Inst::TestChar(c, t) => {
                pc = if pos < len && s[pos] == c {
                    pc + 1
                } else {
                    t as usize
                };
                continue;
            }
            Inst::TestSet(i, t) => {
                pc = if pos < len && prog.sets[i as usize].has(s[pos]) {
                    pc + 1
                } else {
                    t as usize
                };
                continue;
            }
            Inst::Behind(n) => {
                if pos >= n as usize {
                    pos -= n as usize;
                    pc += 1;
                    continue;
                }
            }
            Inst::Ret => {
                let f = buf.stack.pop().unwrap_or(Frame {
                    pc: GIVEUP,
                    caps: 0,
                    pos: CALL,
                });
                pc = f.pc as usize;
                continue;
            }
            Inst::End => return Ok(Some(pos)),
            Inst::Choice(t) => {
                if buf.stack.len() >= limit {
                    return Err(overflow(inp.max_stack));
                }
                buf.stack.push(Frame {
                    pc: t,
                    caps: buf.caps.len() as u32,
                    pos,
                });
                pc += 1;
                continue;
            }
            Inst::Jmp(t) => {
                pc = t as usize;
                continue;
            }
            Inst::Call(t) => {
                if buf.stack.len() >= limit {
                    return Err(overflow(inp.max_stack));
                }
                buf.stack.push(Frame {
                    pc: pc as u32 + 1,
                    caps: 0,
                    pos: CALL,
                });
                pc = t as usize;
                continue;
            }
            Inst::Commit(t) => {
                buf.stack.pop();
                pc = t as usize;
                continue;
            }
            Inst::PartialCommit(t) => {
                if let Some(f) = buf.stack.last_mut() {
                    f.pos = pos;
                    f.caps = buf.caps.len() as u32;
                }
                pc = t as usize;
                continue;
            }
            Inst::BackCommit(t) => {
                if let Some(f) = buf.stack.pop() {
                    pos = f.pos;
                    buf.caps.truncate(f.caps as usize);
                }
                pc = t as usize;
                continue;
            }
            Inst::FailTwice => {
                buf.stack.pop();
            }
            Inst::Fail => {}
            Inst::OpenCap(d) => {
                buf.caps.push(Entry {
                    kind: Kind::Open,
                    pos,
                    len: 0,
                    idx: d,
                    n: 0,
                });
                pc += 1;
                continue;
            }
            Inst::CloseCap => {
                // An open entry without nested captures becomes full.
                match buf.caps.last_mut() {
                    Some(e) if e.kind == Kind::Open => {
                        e.kind = Kind::Full;
                        e.len = pos - e.pos;
                    }
                    _ => buf.caps.push(Entry {
                        kind: Kind::Close,
                        pos,
                        len: 0,
                        idx: 0,
                        n: 0,
                    }),
                }
                pc += 1;
                continue;
            }
            Inst::FullCap(d, l) => {
                let l = l as usize;
                buf.caps.push(Entry {
                    kind: Kind::Full,
                    pos: pos - l,
                    len: l,
                    idx: d,
                    n: 0,
                });
                pc += 1;
                continue;
            }
            Inst::CloseRunTime => {
                if let Some(np) = run_time(prog, inp, pos, buf)? {
                    pos = np;
                    pc += 1;
                    continue;
                }
            }
        }
        // Failure: pop frames until a choice point.
        loop {
            let Some(f) = buf.stack.pop() else {
                return Ok(None);
            };
            if f.pc == GIVEUP {
                return Ok(None);
            }
            if f.pos != CALL {
                pos = f.pos;
                buf.caps.truncate(f.caps as usize);
                pc = f.pc as usize;
                break;
            }
        }
    }
}

/// Closes a match-time capture: evaluates its nested captures, calls its
/// function and interprets the result. Returns the new position, or
/// `None` if the match fails here.
fn run_time(
    prog: &Program,
    inp: &MatchInput,
    pos: usize,
    buf: &mut Buffers,
) -> Result<Option<usize>, LpErr> {
    // Find the open entry.
    let mut depth = 0usize;
    let mut open = buf.caps.len();
    loop {
        if open == 0 {
            return Err(LpErr::Msg("internal error: unbalanced captures".into()));
        }
        open -= 1;
        match buf.caps[open].kind {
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
    let entry = buf.caps[open];
    let Cap::RunTime(f) = &prog.caps[entry.idx as usize] else {
        return Err(LpErr::Msg("internal error: bad match-time capture".into()));
    };
    let mut values = {
        let mut ev = Eval::new(
            inp.lua,
            inp.st,
            &buf.caps,
            inp.bytes,
            prog,
            &buf.dynvals,
            inp.args,
        );
        ev.eval_range(open + 1, buf.caps.len())?;
        ev.out
    };
    // Without nested values the function gets the whole match.
    if values.is_empty() {
        values.push(Value::String(
            inp.lua.create_string(&inp.bytes[entry.pos..pos])?,
        ));
    }
    let mut args = MultiValue::with_capacity(values.len() + 2);
    args.push_back(Value::String(inp.subject.clone()));
    args.push_back(Value::Integer(pos as i64 + 1));
    args.extend(values);
    let res = call_function(&inp.st.pcall, f, args)?;
    let mut it = res.into_iter();
    let first = it.next().unwrap_or(Value::Nil);
    let newpos = match first {
        Value::Nil | Value::Boolean(false) => return Ok(None),
        Value::Boolean(true) => pos,
        v => {
            let bad = || LpErr::Msg("invalid position returned by match-time capture".into());
            let Some(p) = inp.lua.coerce_integer(v)? else {
                return Err(bad());
            };
            if p <= pos as i64 || p > inp.bytes.len() as i64 + 1 {
                return Err(bad());
            }
            (p - 1) as usize
        }
    };
    buf.caps.truncate(open);
    while buf.dynmarks.last().is_some_and(|&(idx, _)| idx >= open) {
        buf.dynmarks.pop();
    }
    buf.dynvals
        .truncate(buf.dynmarks.last().map_or(0, |&(_, end)| end));
    let start = buf.dynvals.len();
    buf.dynvals.extend(it);
    let n = buf.dynvals.len() - start;
    if n > 0 {
        buf.caps.push(Entry {
            kind: Kind::Dyn,
            pos: entry.pos,
            len: newpos - entry.pos,
            idx: start as u32,
            n: n as u32,
        });
        buf.dynmarks.push((open, buf.dynvals.len()));
    }
    Ok(Some(newpos))
}
