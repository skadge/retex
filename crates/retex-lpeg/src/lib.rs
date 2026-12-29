//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! LPeg, parsing expression grammars for Lua, as bundled with LuaTeX.
//!
//! LuaTeX 1.22 (TeX Live 2025) has LPeg 1.0.1 built in: the global `lpeg`
//! table, also in `package.loaded.lpeg`. LaTeX's `expl3.lua`, `lualibs`
//! (ConTeXt's `l-lpeg.lua` and friends) and many packages depend on it.
//! This crate is a clean-room reimplementation from the LPeg reference
//! manual, the LPeg paper (Ierusalimschy, *A Text Pattern-Matching Tool
//! based on Parsing Expression Grammars*, 2009) and black-box tests of the
//! `lpeg` in `texlua`. The differential tests in `tests/` compare it with
//! `texlua`.
//!
//! # Version
//!
//! LuaTeX's LPeg is 1.0.1, not the 1.1 the current manual describes:
//! `lpeg.version` is a *function* returning `"1.0.1"`, there is no
//! `lpeg.utfR`, no `%` (accumulator) operator, and `lpeg.Cf` is not
//! deprecated. The library also has the debugging functions `lpeg.ptree`
//! and `lpeg.pcode`, which print a pattern's tree or code (their output
//! format is not reproduced). LuaTeX does *not* preload the `re` module;
//! [`install_re`] provides one for embedders that want it.
//!
//! # Structure
//!
//! * [`tree`]: pattern trees, constructors, static analyses and grammars;
//! * [`compile`]: code generation for the matching machine;
//! * [`vm`]: the backtracking matcher;
//! * [`capture`]: capture evaluation;
//! * `api`: the Lua functions (argument conversion and checks).
//!
//! # Errors
//!
//! LPeg reports errors like any C library built on the Lua auxiliary
//! library: `luaL_error` messages carry the position of the calling Lua
//! code, argument errors read `bad argument #n to 'name' (...)` with the
//! name the caller used, and errors raised by Lua functions inside
//! captures propagate unchanged. Errors raised from `mlua` callbacks are
//! userdata, not strings, so the public functions are small Lua wrappers
//! (`glue.lua`): the Rust function returns an error sentinel, the message
//! and a level, and the wrapper calls `error`. Argument errors look up the
//! wrapper's name in the debug information of the call, as
//! `luaL_argerror` does.

#![forbid(unsafe_code)]

mod api;
pub(crate) mod capture;
pub(crate) mod compile;
pub(crate) mod tree;
pub(crate) mod vm;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

use mlua::{Function, LightUserData, Lua, MultiValue, Table, Value};

pub use api::VERSION;

const GLUE: &str = include_str!("glue.lua");
const RE: &str = include_str!("re.lua");

/// Address of this static identifies the error sentinel.
static SENTINEL: u8 = 0;

/// Errors raised by the library.
pub(crate) enum LpErr {
    /// A `luaL_error` message (position of the caller added).
    Msg(String),
    /// A `luaL_argerror` for argument `n` (1-based).
    Arg(u32, String),
    /// A Lua error value, propagated unchanged.
    Raw(Value),
    /// An internal `mlua` failure.
    Lua(mlua::Error),
}

impl From<mlua::Error> for LpErr {
    fn from(e: mlua::Error) -> Self {
        LpErr::Lua(e)
    }
}

/// Shared state of one Lua state's `lpeg`.
pub(crate) struct State {
    /// The original `pcall`, used to call Lua functions so that their
    /// error values survive unchanged.
    pub pcall: Function,
    /// `function(t, k) return t[k] end`, for query captures on tables
    /// with metatables.
    pub index: Function,
    /// Value set by `lpeg.setmaxstack`.
    pub max_stack: Cell<usize>,
    /// Reusable match buffers.
    pub pool: RefCell<Vec<vm::Buffers>>,
    /// Lua helper giving `luaL_typeerror`'s type name.
    tname: RefCell<Option<Function>>,
    err: Value,
}

impl State {
    /// Type name for `luaL_typeerror` (honours `__name`).
    pub fn type_name_of(&self, _lua: &Lua, v: &Value) -> String {
        if let Some(f) = self.tname.borrow().as_ref()
            && let Ok(s) = f.call::<mlua::LuaString>(v.clone())
        {
            return s.to_string_lossy();
        }
        type_name(v).into()
    }

    /// Turns an error into the values the Lua glue raises.
    fn error_values(&self, lua: &Lua, e: LpErr) -> mlua::Result<MultiValue> {
        let (v, level) = match e {
            LpErr::Msg(m) => (Value::String(lua.create_string(&m)?), 2),
            LpErr::Arg(n, m) => (Value::String(lua.create_string(arg_error(lua, n, &m))?), 2),
            LpErr::Raw(v) => (v, 0),
            LpErr::Lua(e) => (Value::String(lua.create_string(mlua_message(&e))?), 2),
        };
        Ok(MultiValue::from_vec(vec![
            self.err.clone(),
            v,
            Value::Integer(level),
        ]))
    }
}

/// The message of an `mlua` error without its decorations.
fn mlua_message(e: &mlua::Error) -> String {
    match e {
        mlua::Error::RuntimeError(s) | mlua::Error::SyntaxError { message: s, .. } => s.clone(),
        mlua::Error::MemoryError(s) => s.clone(),
        mlua::Error::CallbackError { cause, .. } => mlua_message(cause),
        other => other.to_string(),
    }
}

/// Formats a `luaL_argerror` message for argument `n` of the function
/// running at stack level 1 (the Lua wrapper).
fn arg_error(lua: &Lua, n: u32, extra: &str) -> String {
    let info = lua.inspect_stack(1, |d| {
        let names = d.names();
        (
            names.name.map(|s| s.into_owned()),
            names.name_what,
            d.function(),
        )
    });
    let (mut name, what, func) = match info {
        Some((name, what, func)) => (name, what, Some(func)),
        None => (None, None, None),
    };
    let mut n = n;
    if what == Some("method") {
        n -= 1;
        if n == 0 {
            let name = name.unwrap_or_else(|| "?".into());
            return format!("calling '{name}' on bad self ({extra})");
        }
    }
    if name.is_none() {
        name = func.and_then(|f| global_func_name(lua, &f));
    }
    let name = name.unwrap_or_else(|| "?".into());
    format!("bad argument #{n} to '{name}' ({extra})")
}

/// Searches `package.loaded` for a function, like `pushglobalfuncname`.
fn global_func_name(lua: &Lua, f: &Function) -> Option<String> {
    let loaded: Table = lua
        .globals()
        .get::<Table>("package")
        .ok()?
        .get("loaded")
        .ok()?;
    for pair in loaded.pairs::<Value, Value>() {
        let Ok((Value::String(k), v)) = pair else {
            continue;
        };
        match v {
            Value::Function(g) if &g == f => return Some(k.to_string_lossy()),
            Value::Table(t) => {
                for pair in t.pairs::<Value, Value>() {
                    if let Ok((Value::String(k2), Value::Function(g))) = pair
                        && &g == f
                    {
                        return Some(format!("{}.{}", k.to_string_lossy(), k2.to_string_lossy()));
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// `luaL_typename`.
pub(crate) fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Nil => "nil",
        Value::Boolean(_) => "boolean",
        Value::Integer(_) | Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Table(_) => "table",
        Value::Function(_) => "function",
        Value::Thread(_) => "thread",
        _ => "userdata",
    }
}

fn number_string(lua: &Lua, v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.to_string_lossy()),
        Value::Integer(_) | Value::Number(_) => lua
            .coerce_string(v.clone())
            .ok()
            .flatten()
            .map(|s| s.to_string_lossy()),
        _ => None,
    }
}

/// Display form of a grammar rule key in error messages.
pub(crate) fn rule_name(lua: &Lua, v: &Value) -> String {
    number_string(lua, v).unwrap_or_else(|| format!("(a {})", type_name(v)))
}

/// Display form of a group key in error messages.
pub(crate) fn key_name(lua: &Lua, v: &Value) -> String {
    number_string(lua, v).unwrap_or_else(|| "(null)".into())
}

thread_local! {
    /// Stack address at the outermost library call on this thread.
    static STACK_BASE: Cell<usize> = const { Cell::new(0) };
}

/// Stack space the recursive algorithms (analyses, code generation,
/// capture evaluation) may use, measured from the outermost library call.
/// Deeper patterns raise "pattern too complex" instead of overflowing.
const STACK_BUDGET: usize = 1 << 20;

fn stack_addr() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// Whether the stack budget still allows recursion.
pub(crate) fn stack_ok() -> bool {
    let here = stack_addr();
    STACK_BASE.with(|b| {
        let base = b.get();
        base == 0 || base.abs_diff(here) < STACK_BUDGET
    })
}

/// Marks the outermost library call on this thread.
struct StackScope(bool);

impl StackScope {
    fn enter() -> StackScope {
        STACK_BASE.with(|b| {
            if b.get() == 0 {
                b.set(stack_addr());
                StackScope(true)
            } else {
                StackScope(false)
            }
        })
    }
}

impl Drop for StackScope {
    fn drop(&mut self) {
        if self.0 {
            STACK_BASE.with(|b| b.set(0));
        }
    }
}

/// Calls a Lua function through `pcall`, keeping its error value.
pub(crate) fn call_function(
    pcall: &Function,
    f: &Value,
    mut args: MultiValue,
) -> Result<MultiValue, LpErr> {
    args.push_front(f.clone());
    let mut r: MultiValue = pcall.call(args)?;
    match r.pop_front() {
        Some(Value::Boolean(true)) => Ok(r),
        _ => Err(LpErr::Raw(r.pop_front().unwrap_or(Value::Nil))),
    }
}

/// Installs `lpeg` into a Lua state: sets the global `lpeg` and
/// `package.loaded.lpeg`, as LuaTeX does.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let pcall: Function = lua.globals().get("pcall")?;
    let err = Value::LightUserData(LightUserData(&SENTINEL as *const u8 as *mut c_void));
    let index: Function = lua
        .load("local t, k = ... return t[k]")
        .set_name("=lpeg")
        .into_function()?;
    let st = Rc::new(State {
        pcall,
        index,
        max_stack: Cell::new(vm::MIN_STACK),
        pool: RefCell::new(Vec::new()),
        tname: RefCell::new(None),
        err: err.clone(),
    });
    let raw = lua.create_table()?;
    for (name, f) in api::functions() {
        let st2 = st.clone();
        let func = lua.create_function(move |lua, args: MultiValue| {
            let _scope = StackScope::enter();
            match f(lua, &st2, args) {
                Ok(v) => Ok(v),
                Err(e) => st2.error_values(lua, e),
            }
        })?;
        raw.raw_set(name, func)?;
    }
    let (lpeg, mt, tname): (Table, Table, Function) =
        lua.load(GLUE).set_name("=lpeg").call((raw, err))?;
    *st.tname.borrow_mut() = Some(tname);
    lua.set_named_registry_value(api::LPEG_KEY, &lpeg)?;
    lua.set_named_registry_value(api::MT_KEY, mt)?;
    lua.globals().set("lpeg", &lpeg)?;
    if let Ok(pkg) = lua.globals().get::<Table>("package")
        && let Ok(loaded) = pkg.get::<Table>("loaded")
    {
        loaded.set("lpeg", &lpeg)?;
    }
    Ok(())
}

/// Installs the `re` module (`package.loaded.re`), which builds patterns
/// from a regex-like syntax. Requires [`install`] first. LuaTeX itself
/// does not ship `re`.
pub fn install_re(lua: &Lua) -> mlua::Result<()> {
    let lpeg: Table = lua.named_registry_value(api::LPEG_KEY)?;
    let re: Table = lua.load(RE).set_name("=re").call(lpeg)?;
    if let Ok(pkg) = lua.globals().get::<Table>("package")
        && let Ok(loaded) = pkg.get::<Table>("loaded")
    {
        loaded.set("re", &re)?;
    }
    Ok(())
}
