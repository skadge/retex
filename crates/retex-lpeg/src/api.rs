//! The raw library functions behind the `lpeg` table.
//!
//! Each function returns its results normally, or the error sentinel
//! followed by the error value and a level, which the Lua glue turns into
//! a Lua error (see the crate docs). Argument checks follow the Lua
//! auxiliary library conventions (`luaL_checkinteger`, `luaL_checklstring`,
//! `luaL_argerror`), because LPeg is a C library built on them and its
//! error messages come from there.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Table, UserData, UserDataFields, Value};

use crate::capture::Eval;
use crate::compile::{self, Program};
use crate::tree::{self, Cap, CharSet, Grammar, GrammarErr, MAX_BEHIND, MAX_RULES, Node, P, Rule};
use crate::vm::{self, MatchInput};
use crate::{LpErr, State, rule_name};

/// Version string reported by `lpeg.version()`.
pub const VERSION: &str = "1.0.1";

/// Largest value accepted by `lpeg.setmaxstack`.
const MAX_STACK_LIMIT: i64 = 21_474_836;

/// Largest index of `lpeg.Carg` and of numbered captures.
const MAX_INDEX: i64 = 32767;

/// Number of values above which a match reports a Lua stack overflow.
pub(crate) const MAX_RESULTS: usize = 999_000;

/// A pattern userdata.
pub(crate) struct Pattern {
    pub tree: P,
    prog: RefCell<Option<Rc<Program>>>,
}

impl Pattern {
    fn new(tree: P) -> Pattern {
        Pattern {
            tree,
            prog: RefCell::new(None),
        }
    }
}

/// Registry key of the `lpeg` table.
pub(crate) const LPEG_KEY: &str = "retex.lpeg";
/// Registry key of the table of metamethod wrappers.
pub(crate) const MT_KEY: &str = "retex.lpeg.mt";

const OPERATORS: [&str; 7] = [
    "__add", "__sub", "__mul", "__div", "__pow", "__unm", "__len",
];

impl UserData for Pattern {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_meta_field("__name", "lpeg-pattern");
        fields.add_meta_field_with("__index", |lua| lua.named_registry_value::<Table>(LPEG_KEY));
        for op in OPERATORS {
            fields.add_meta_field_with(op, move |lua| {
                let mt: Table = lua.named_registry_value(MT_KEY)?;
                mt.get::<Function>(op)
            });
        }
    }
}

type RawFn = fn(&Lua, &State, MultiValue) -> Result<MultiValue, LpErr>;

/// The raw functions, by name.
pub(crate) fn functions() -> Vec<(&'static str, RawFn)> {
    vec![
        ("P", lp_p),
        ("R", lp_r),
        ("S", lp_s),
        ("V", lp_v),
        ("B", lp_b),
        ("C", |l, s, a| simple_capture(l, s, a, Cap::Simple)),
        ("Ct", |l, s, a| simple_capture(l, s, a, Cap::Table)),
        ("Cs", |l, s, a| simple_capture(l, s, a, Cap::Subst)),
        ("Carg", lp_carg),
        ("Cb", lp_cb),
        ("Cc", lp_cc),
        ("Cf", |l, s, a| func_capture(l, s, a, true)),
        ("Cmt", |l, s, a| func_capture(l, s, a, false)),
        ("Cg", lp_cg),
        ("Cp", |l, _, _| {
            new_pattern(
                l,
                Rc::new(Node::Capture(Cap::Position, Rc::new(Node::True))),
            )
        }),
        ("match", lp_match),
        ("type", lp_type),
        ("setmaxstack", lp_setmaxstack),
        ("locale", lp_locale),
        ("version", |l, _, _| {
            one(Value::String(l.create_string(VERSION)?))
        }),
        ("pcode", lp_pcode),
        ("ptree", lp_ptree),
        ("__add", |l, s, a| binop(l, s, a, tree::choice)),
        ("__sub", |l, s, a| binop(l, s, a, tree::diff)),
        ("__mul", |l, s, a| binop(l, s, a, tree::seq)),
        ("__div", lp_div),
        ("__pow", lp_pow),
        ("__unm", |l, s, a| {
            let p = to_tree(l, s, a.front(), 1)?;
            new_pattern(l, Rc::new(Node::Not(p)))
        }),
        ("__len", |l, s, a| {
            let p = to_tree(l, s, a.front(), 1)?;
            new_pattern(l, Rc::new(Node::And(p)))
        }),
    ]
}

fn one(v: Value) -> Result<MultiValue, LpErr> {
    let mut m = MultiValue::new();
    m.push_back(v);
    Ok(m)
}

fn new_pattern(lua: &Lua, tree: P) -> Result<MultiValue, LpErr> {
    let ud = lua.create_userdata(Pattern::new(tree))?;
    one(Value::UserData(ud))
}

/// The type name used by `luaL_typeerror`.
fn arg_type_name(lua: &Lua, st: &State, v: Option<&Value>) -> String {
    match v {
        None => "no value".into(),
        Some(Value::LightUserData(_)) => "light userdata".into(),
        Some(v) => st.type_name_of(lua, v),
    }
}

fn type_error(lua: &Lua, st: &State, v: Option<&Value>, n: u32, expected: &str) -> LpErr {
    LpErr::Arg(
        n,
        format!("{expected} expected, got {}", arg_type_name(lua, st, v)),
    )
}

fn pattern_of(v: &Value) -> Option<P> {
    match v {
        Value::UserData(ud) => ud.borrow::<Pattern>().ok().map(|p| p.tree.clone()),
        _ => None,
    }
}

/// `luaL_checkinteger`.
fn check_integer(lua: &Lua, st: &State, v: Option<&Value>, n: u32) -> Result<i64, LpErr> {
    if let Some(v) = v {
        if let Some(i) = lua.coerce_integer(v.clone())? {
            return Ok(i);
        }
        if lua.coerce_number(v.clone())?.is_some() {
            return Err(LpErr::Arg(n, "number has no integer representation".into()));
        }
    }
    Err(type_error(lua, st, v, n, "number"))
}

/// `luaL_checklstring`.
fn check_string(
    lua: &Lua,
    st: &State,
    v: Option<&Value>,
    n: u32,
) -> Result<mlua::LuaString, LpErr> {
    match v {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(v @ (Value::Integer(_) | Value::Number(_))) => match lua.coerce_string(v.clone())? {
            Some(s) => Ok(s),
            None => Err(type_error(lua, st, Some(v), n, "string")),
        },
        v => Err(type_error(lua, st, v, n, "string")),
    }
}

/// Converts a value to a pattern tree (`getpatt` in the manual's terms).
pub(crate) fn to_tree(lua: &Lua, st: &State, v: Option<&Value>, n: u32) -> Result<P, LpErr> {
    let Some(v) = v else {
        return Err(type_error(lua, st, None, n, "lpeg-pattern"));
    };
    Ok(match v {
        Value::UserData(ud) => match ud.borrow::<Pattern>() {
            Ok(p) => p.tree.clone(),
            Err(_) => return Err(type_error(lua, st, Some(v), n, "lpeg-pattern")),
        },
        Value::String(s) => tree::literal(&s.as_bytes()),
        Value::Integer(_) | Value::Number(_) => {
            let i = lua.coerce_integer(v.clone())?.unwrap_or(0);
            // LPeg converts the count to a C int.
            tree::any_n(i as i32 as i64)
        }
        Value::Boolean(true) => Rc::new(Node::True),
        Value::Boolean(false) => Rc::new(Node::False),
        Value::Table(t) => grammar(lua, t, n)?,
        Value::Function(_) => Rc::new(Node::Capture(Cap::RunTime(v.clone()), Rc::new(Node::True))),
        _ => return Err(type_error(lua, st, Some(v), n, "lpeg-pattern")),
    })
}

/// Builds a grammar from a table.
fn grammar(lua: &Lua, t: &Table, argn: u32) -> Result<P, LpErr> {
    // A string or number at index 1 names the initial rule; anything
    // else means that index 1 is the initial rule itself.
    let first: Value = t.raw_get(1)?;
    let named = matches!(
        first,
        Value::String(_) | Value::Integer(_) | Value::Number(_)
    );
    let init_key = if named {
        first.clone()
    } else {
        Value::Integer(1)
    };
    let init: Value = t.raw_get(init_key.clone())?;
    if init.is_nil() {
        return Err(LpErr::Msg("grammar has no initial rule".into()));
    }
    let Some(body) = pattern_of(&init) else {
        return Err(LpErr::Msg(format!(
            "initial rule '{}' is not a pattern",
            rule_name(lua, &init_key)
        )));
    };
    let mut keys = vec![init_key.clone()];
    let mut bodies = vec![body];
    for pair in t.pairs::<Value, Value>() {
        let (k, v) = pair?;
        if tree::key_eq(&k, &init_key) || (named && k == Value::Integer(1)) {
            continue;
        }
        let Some(body) = pattern_of(&v) else {
            return Err(LpErr::Msg(format!(
                "rule '{}' is not a pattern",
                rule_name(lua, &k)
            )));
        };
        keys.push(k);
        bodies.push(body);
        if keys.len() > MAX_RULES {
            return Err(LpErr::Arg(argn, "grammar has too many rules".into()));
        }
    }
    let err = |e: GrammarErr, keys: &[Value]| match e {
        GrammarErr::Undefined(k) => LpErr::Msg(format!(
            "rule '{}' undefined in given grammar",
            rule_name(lua, &k)
        )),
        GrammarErr::LeftRec(i) => LpErr::Msg(format!(
            "rule '{}' may be left recursive",
            rule_name(lua, &keys[i as usize])
        )),
        GrammarErr::EmptyLoop(i) => LpErr::Msg(format!(
            "empty loop in rule '{}'",
            rule_name(lua, &keys[i as usize])
        )),
        GrammarErr::Other(e) => e,
    };
    let mut memo = HashMap::new();
    let mut rules = Vec::with_capacity(keys.len());
    for (k, b) in keys.iter().zip(&bodies) {
        let body = tree::resolve(b, &keys, &mut memo, 0).map_err(|e| err(e, &keys))?;
        rules.push(Rule {
            name: rule_name(lua, k),
            body,
        });
    }
    let nullable = tree::rules_nullable(&rules)?;
    let g = Grammar { rules, nullable };
    tree::check_left_recursion(&g).map_err(|e| err(e, &keys))?;
    tree::check_loops(&g).map_err(|e| err(e, &keys))?;
    Ok(Rc::new(Node::Grammar(Rc::new(g))))
}

fn lp_p(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    if a.is_empty() {
        return Err(LpErr::Arg(1, "value expected".into()));
    }
    if let Some(v @ Value::UserData(ud)) = a.front()
        && ud.is::<Pattern>()
    {
        return one(v.clone());
    }
    let t = to_tree(lua, st, a.front(), 1)?;
    new_pattern(lua, t)
}

fn lp_r(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let mut set = CharSet::EMPTY;
    for (i, v) in a.iter().enumerate() {
        let s = check_string(lua, st, Some(v), i as u32 + 1)?;
        let b = s.as_bytes();
        if b.len() != 2 {
            return Err(LpErr::Arg(
                i as u32 + 1,
                "range must have two characters".into(),
            ));
        }
        if b[0] <= b[1] {
            set = set.union(&CharSet::range(b[0], b[1]));
        }
    }
    new_pattern(lua, tree::set_node(set))
}

fn lp_s(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let s = check_string(lua, st, a.front(), 1)?;
    let mut set = CharSet::EMPTY;
    for &c in s.as_bytes().iter() {
        set.insert(c);
    }
    new_pattern(lua, tree::set_node(set))
}

fn lp_v(lua: &Lua, _st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let key = match a.front() {
        Some(Value::Nil) => return Err(LpErr::Arg(1, "non-nil value expected".into())),
        Some(v) => v.clone(),
        // `lpeg.V()` makes a reference nothing can define.
        None => Value::LightUserData(mlua::LightUserData(std::ptr::null_mut())),
    };
    new_pattern(lua, Rc::new(Node::Open(key)))
}

fn lp_b(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let p = to_tree(lua, st, a.front(), 1)?;
    let Some(n) = tree::fixed_len(&p, None, &mut Vec::new(), 0)? else {
        return Err(LpErr::Arg(1, "pattern may not have fixed length".into()));
    };
    if tree::has_captures(&p, None, &mut Vec::new(), 0)? {
        return Err(LpErr::Arg(1, "pattern have captures".into()));
    }
    if n > MAX_BEHIND {
        return Err(LpErr::Arg(1, "pattern too long to look behind".into()));
    }
    new_pattern(lua, Rc::new(Node::Behind(p, n)))
}

fn simple_capture(lua: &Lua, st: &State, a: MultiValue, cap: Cap) -> Result<MultiValue, LpErr> {
    let p = to_tree(lua, st, a.front(), 1)?;
    new_pattern(lua, Rc::new(Node::Capture(cap, p)))
}

fn func_capture(lua: &Lua, st: &State, a: MultiValue, fold: bool) -> Result<MultiValue, LpErr> {
    let p = to_tree(lua, st, a.front(), 1)?;
    let f = match a.get(1) {
        Some(f @ Value::Function(_)) => f.clone(),
        v => return Err(type_error(lua, st, v, 2, "function")),
    };
    let cap = if fold { Cap::Fold(f) } else { Cap::RunTime(f) };
    new_pattern(lua, Rc::new(Node::Capture(cap, p)))
}

fn lp_carg(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let n = check_integer(lua, st, a.front(), 1)?;
    if !(1..=MAX_INDEX).contains(&n) {
        return Err(LpErr::Arg(1, "invalid argument index".into()));
    }
    new_pattern(
        lua,
        Rc::new(Node::Capture(Cap::Arg(n as u32), Rc::new(Node::True))),
    )
}

fn lp_cb(lua: &Lua, _st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let Some(k) = a.front() else {
        return Err(LpErr::Arg(1, "value expected".into()));
    };
    new_pattern(
        lua,
        Rc::new(Node::Capture(Cap::Back(k.clone()), Rc::new(Node::True))),
    )
}

fn lp_cc(lua: &Lua, _st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    if a.is_empty() {
        return new_pattern(lua, Rc::new(Node::True));
    }
    let vals: Rc<[Value]> = a.iter().cloned().collect();
    new_pattern(
        lua,
        Rc::new(Node::Capture(Cap::Const(vals), Rc::new(Node::True))),
    )
}

fn lp_cg(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let p = to_tree(lua, st, a.front(), 1)?;
    let key = match a.get(1) {
        None | Some(Value::Nil) => None,
        Some(v) => Some(v.clone()),
    };
    new_pattern(lua, Rc::new(Node::Capture(Cap::Group(key), p)))
}

fn binop(lua: &Lua, st: &State, a: MultiValue, f: fn(P, P) -> P) -> Result<MultiValue, LpErr> {
    let x = to_tree(lua, st, a.front(), 1)?;
    let y = to_tree(lua, st, a.get(1), 2)?;
    new_pattern(lua, f(x, y))
}

fn lp_pow(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let p = to_tree(lua, st, a.front(), 1)?;
    let n = check_integer(lua, st, a.get(1), 2)?;
    new_pattern(lua, tree::repeat(p, n)?)
}

fn lp_div(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let p = to_tree(lua, st, a.front(), 1)?;
    let v = a.get(1).cloned().unwrap_or(Value::Nil);
    let cap = match &v {
        Value::Integer(_) | Value::Number(_) => {
            let n = lua.coerce_integer(v.clone())?.unwrap_or(0);
            if !(0..=MAX_INDEX).contains(&n) {
                return Err(LpErr::Arg(1, "invalid number".into()));
            }
            Cap::Num(n as u32)
        }
        Value::String(s) => Cap::Str(s.as_bytes().to_vec().into()),
        Value::Table(_) => Cap::Query(v.clone()),
        Value::Function(_) => Cap::Func(v.clone()),
        _ => return Err(LpErr::Arg(2, "invalid replacement value".into())),
    };
    new_pattern(lua, Rc::new(Node::Capture(cap, p)))
}

fn lp_type(lua: &Lua, _st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    match a.front() {
        Some(Value::UserData(ud)) if ud.is::<Pattern>() => {
            one(Value::String(lua.create_string("pattern")?))
        }
        _ => one(Value::Nil),
    }
}

fn lp_setmaxstack(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let n = check_integer(lua, st, a.front(), 1)?;
    if !(1..=MAX_STACK_LIMIT).contains(&n) {
        return Err(LpErr::Arg(1, "out of range".into()));
    }
    st.max_stack.set(n as usize);
    Ok(MultiValue::new())
}

fn lp_locale(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let t = match a.front() {
        None | Some(Value::Nil) => lua.create_table()?,
        Some(Value::Table(t)) => t.clone(),
        v => return Err(type_error(lua, st, v, 1, "table")),
    };
    let class = |f: fn(u8) -> bool| {
        let mut s = CharSet::EMPTY;
        for c in 0..=255u8 {
            if f(c) {
                s.insert(c);
            }
        }
        tree::set_node(s)
    };
    type Class = (&'static str, fn(u8) -> bool);
    let classes: [Class; 11] = [
        ("alnum", |c| c.is_ascii_alphanumeric()),
        ("alpha", |c| c.is_ascii_alphabetic()),
        ("cntrl", |c| c.is_ascii_control()),
        ("digit", |c| c.is_ascii_digit()),
        ("graph", |c| c.is_ascii_graphic()),
        ("lower", |c| c.is_ascii_lowercase()),
        ("print", |c| c == b' ' || c.is_ascii_graphic()),
        ("punct", |c| c.is_ascii_punctuation()),
        ("space", |c| {
            matches!(c, b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | b' ')
        }),
        ("upper", |c| c.is_ascii_uppercase()),
        ("xdigit", |c| c.is_ascii_hexdigit()),
    ];
    for (name, f) in classes {
        let ud = lua.create_userdata(Pattern::new(class(f)))?;
        t.set(name, ud)?;
    }
    one(Value::Table(t))
}

/// The compiled program of a pattern argument, cached in the userdata.
fn program(lua: &Lua, st: &State, v: Option<&Value>) -> Result<Rc<Program>, LpErr> {
    if let Some(Value::UserData(ud)) = v
        && let Ok(p) = ud.borrow::<Pattern>()
    {
        if let Some(prog) = p.prog.borrow().as_ref() {
            return Ok(prog.clone());
        }
        let prog = Rc::new(compile::compile(lua, &p.tree)?);
        *p.prog.borrow_mut() = Some(prog.clone());
        return Ok(prog);
    }
    let t = to_tree(lua, st, v, 1)?;
    Ok(Rc::new(compile::compile(lua, &t)?))
}

fn lp_match(lua: &Lua, st: &State, mut a: MultiValue) -> Result<MultiValue, LpErr> {
    let prog = program(lua, st, a.front())?;
    let subject = check_string(lua, st, a.get(1), 2)?;
    let init = match a.get(2) {
        None | Some(Value::Nil) => 1,
        v => check_integer(lua, st, v, 3)?,
    };
    let extra: Vec<Value> = if a.len() > 3 {
        a.iter().skip(3).cloned().collect()
    } else {
        Vec::new()
    };
    // The argument list becomes the result list (saves an allocation).
    a.clear();
    let bytes = subject.as_bytes();
    let len = bytes.len();
    let start = if init > 0 {
        ((init - 1) as u64).min(len as u64) as usize
    } else if init.unsigned_abs() <= len as u64 {
        len - init.unsigned_abs() as usize
    } else {
        0
    };
    let mut buf = st.pool.borrow_mut().pop().unwrap_or_default();
    let inp = MatchInput {
        lua,
        st,
        subject: &subject,
        bytes: &bytes,
        args: &extra,
        max_stack: st.max_stack.get(),
    };
    let result = match vm::run(&prog, &inp, start, &mut buf) {
        Ok(Some(end)) => {
            if buf.caps.is_empty() {
                a.push_back(Value::Integer(end as i64 + 1));
                Ok(a)
            } else {
                let mut ev = Eval::new(lua, st, &buf.caps, &bytes, &prog, &buf.dynvals, &extra);
                ev.out = std::mem::take(&mut buf.out);
                let r = match ev.eval_range(0, buf.caps.len()) {
                    Ok(()) if ev.out.is_empty() => {
                        a.push_back(Value::Integer(end as i64 + 1));
                        Ok(a)
                    }
                    Ok(()) if ev.out.len() > MAX_RESULTS => Err(LpErr::Raw(Value::String(
                        lua.create_string("stack overflow")?,
                    ))),
                    Ok(()) => {
                        a.extend(ev.out.drain(..));
                        Ok(a)
                    }
                    Err(e) => Err(e),
                };
                ev.out.clear();
                buf.out = ev.out;
                r
            }
        }
        Ok(None) => {
            a.push_back(Value::Nil);
            Ok(a)
        }
        Err(e) => Err(e),
    };
    buf.reset();
    st.pool.borrow_mut().push(buf);
    result
}

fn print_out(s: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(s.as_bytes());
    let _ = out.flush();
}

fn lp_ptree(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let p = to_tree(lua, st, a.front(), 1)?;
    let mut s = String::from("[]\n");
    dump_tree(lua, &p, 0, &mut s);
    s.push('\n');
    print_out(&s);
    Ok(MultiValue::new())
}

fn lp_pcode(lua: &Lua, st: &State, a: MultiValue) -> Result<MultiValue, LpErr> {
    let prog = program(lua, st, a.front())?;
    let mut s = String::from("[]\n");
    for (i, inst) in prog.code.iter().enumerate() {
        s.push_str(&format!("{i:02}: {inst:?}\n"));
    }
    s.push('\n');
    print_out(&s);
    Ok(MultiValue::new())
}

fn dump_tree(lua: &Lua, p: &Node, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    let line = |out: &mut String, s: &str| {
        out.push_str(&pad);
        out.push_str(s);
        out.push('\n');
    };
    match p {
        Node::True => line(out, "true"),
        Node::False => line(out, "false"),
        Node::Any(n) => line(out, &format!("any {n}")),
        Node::Set(s) => match s.single_char() {
            Some(c) => line(out, &format!("char '{}'", c as char)),
            None => line(out, "set"),
        },
        Node::Str(s) => line(out, &format!("string '{}'", String::from_utf8_lossy(s))),
        Node::Seq(a, b) | Node::Choice(a, b) => {
            line(
                out,
                if matches!(p, Node::Seq(..)) {
                    "seq"
                } else {
                    "choice"
                },
            );
            dump_tree(lua, a, indent + 2, out);
            dump_tree(lua, b, indent + 2, out);
        }
        Node::Rep(b) => {
            line(out, "rep");
            dump_tree(lua, b, indent + 2, out);
        }
        Node::RepMax(b, n) => {
            line(out, &format!("repmax {n}"));
            dump_tree(lua, b, indent + 2, out);
        }
        Node::Not(b) | Node::And(b) | Node::Behind(b, _) => {
            line(
                out,
                match p {
                    Node::Not(_) => "not",
                    Node::And(_) => "and",
                    _ => "behind",
                },
            );
            dump_tree(lua, b, indent + 2, out);
        }
        Node::Capture(_, b) => {
            line(out, "capture");
            dump_tree(lua, b, indent + 2, out);
        }
        Node::Open(k) => line(out, &format!("open '{}'", rule_name(lua, k))),
        Node::Call(i) => line(out, &format!("call {i}")),
        Node::Grammar(g) => {
            line(out, &format!("grammar {}", g.rules.len()));
            for r in &g.rules {
                line(out, &format!("rule '{}'", r.name));
                dump_tree(lua, &r.body, indent + 2, out);
            }
        }
    }
}
