//! The `pdfscanner` library of LuaTeX: calls Lua functions for the
//! operators of a PDF content stream (show-pdf-tags).
//!
//! `pdfscanner.scan(content, operators, info)` reads a string, a stream or
//! an array of streams. For each operator that `operators` has a function
//! for, the function is called with the scanner and `info`; the scanner's
//! methods take the operands, last first. Observed with TeX Live 2025:
//!
//! * `pop` gives `{type, value}`; the items of arrays and dictionaries are
//!   such pairs too. Numbers are floats, names are as written.
//! * A method for another type than the last operand's returns nil and
//!   leaves the operand.
//! * Operands no function takes are dropped with the operator.
//!
//! LuaTeX misreads some strings and numbers (an escaped end of line,
//! `1-2`); here they are read as the PDF standard says. Inline images are
//! skipped.

use std::cell::Cell;
use std::rc::Rc;

use mlua::{AnyUserData, Function, IntoLua, Lua, Table, UserData, UserDataMethods, Value};
use retex_pdf_reader::object::{Lexer, Object};

/// Operands beyond this number are dropped.
const MAX_OPERANDS: usize = 1000;

/// What the operators' functions are given.
struct Scanner {
    operands: Vec<Object>,
    done: Rc<Cell<bool>>,
}

impl Scanner {
    /// Takes the last operand if `kind` accepts it.
    fn take(&mut self, kind: impl Fn(&Object) -> bool) -> Option<Object> {
        self.operands.pop_if(|o| kind(o))
    }
}

/// The content of a string object as written.
fn string(raw: &[u8]) -> Vec<u8> {
    retex_pdf_reader::string::bytes(raw)
}

/// The value of `o`, without its type.
fn value(lua: &Lua, o: &Object) -> mlua::Result<Value> {
    match o {
        Object::Bool(b) => Ok(Value::Boolean(*b)),
        Object::Int(n) => Ok(Value::Number(*n as f64)),
        Object::Real(x) => Ok(Value::Number(*x)),
        Object::Name(n) => lua.create_string(n)?.into_lua(lua),
        Object::String(s) => lua.create_string(string(s))?.into_lua(lua),
        Object::Array(a) => {
            let t = lua.create_table_with_capacity(a.len(), 0)?;
            for o in a {
                t.push(typed(lua, o)?)?;
            }
            t.into_lua(lua)
        }
        Object::Dict(d) => {
            let t = lua.create_table()?;
            for (k, o) in &d.0 {
                t.set(lua.create_string(k)?, typed(lua, o)?)?;
            }
            t.into_lua(lua)
        }
        Object::Null | Object::Ref(..) | Object::Stream(_) => Ok(Value::Nil),
    }
}

/// `{type, value}`.
fn typed(lua: &Lua, o: &Object) -> mlua::Result<Table> {
    let kind = match o {
        Object::Null => "null",
        Object::Bool(_) => "boolean",
        Object::Int(_) => "integer",
        Object::Real(_) => "real",
        Object::Name(_) => "name",
        Object::String(_) => "string",
        Object::Array(_) => "array",
        Object::Dict(_) => "dict",
        Object::Ref(..) | Object::Stream(_) => "reference",
    };
    let t = lua.create_table_with_capacity(2, 0)?;
    t.push(kind)?;
    t.push(value(lua, o)?)?;
    Ok(t)
}

/// Whether a method takes an operand.
type Accepts = fn(&Object) -> bool;

/// The methods' names, and what they take.
const METHODS: [(&[&str], Accepts); 6] = [
    (&["popstring", "popString"], |o| {
        matches!(o, Object::String(_))
    }),
    (&["popname", "popName"], |o| matches!(o, Object::Name(_))),
    (&["popnumber", "popNumber"], |o| {
        matches!(o, Object::Int(_) | Object::Real(_))
    }),
    (&["popboolean", "popBool"], |o| matches!(o, Object::Bool(_))),
    (&["poparray", "popArray"], |o| matches!(o, Object::Array(_))),
    (&["popdictionary", "popDict"], |o| {
        matches!(o, Object::Dict(_))
    }),
];

impl UserData for Scanner {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method_mut("pop", |lua, this, ()| {
            this.operands.pop().map(|o| typed(lua, &o)).transpose()
        });
        for (names, accepts) in METHODS {
            for name in names {
                m.add_method_mut(*name, move |lua, this, ()| match this.take(accepts) {
                    Some(o) => value(lua, &o),
                    None => Ok(Value::Nil),
                });
            }
        }
        m.add_method_mut("done", |_, this, ()| {
            this.done.set(true);
            Ok(())
        });
    }
}

/// Moves past an inline image, whose operator `BI` was just read.
fn skip_inline_image<'a>(lexer: &mut Lexer<'a>, data: &'a [u8]) {
    let white = |i: usize| data.get(i).is_none_or(|b| b.is_ascii_whitespace());
    let end = (lexer.pos..data.len()).find(|&i| {
        i > 0 && white(i - 1) && data.get(i..i + 2) == Some(b"EI".as_slice()) && white(i + 2)
    });
    *lexer = Lexer::new(data, end.map_or(data.len(), |i| i + 2));
}

fn scan(lua: &Lua, (content, operators, info): (Value, Option<Table>, Value)) -> mlua::Result<()> {
    let Some(operators) = operators else {
        return Ok(());
    };
    let data = match &content {
        Value::String(s) => s.as_bytes().to_vec(),
        _ => crate::pdfelib::content(&content).ok_or_else(|| {
            mlua::Error::runtime("pdfscanner.scan needs a string, a stream or an array of streams")
        })?,
    };
    let done = Rc::new(Cell::new(false));
    let scanner: AnyUserData = lua.create_userdata(Scanner {
        operands: Vec::new(),
        done: done.clone(),
    })?;
    let mut lexer = Lexer::new(&data, 0);
    while !done.get() {
        lexer.skip_ws();
        let start = lexer.pos;
        if start >= data.len() {
            break;
        }
        if let Ok(o) = lexer.object() {
            let mut s = scanner.borrow_mut::<Scanner>()?;
            if s.operands.len() < MAX_OPERANDS {
                s.operands.push(o);
            }
            continue;
        }
        lexer = Lexer::new(&data, start);
        let name = lexer.token();
        if name.is_empty() {
            // A delimiter out of place.
            lexer = Lexer::new(&data, start + 1);
            continue;
        }
        if name == b"BI" {
            skip_inline_image(&mut lexer, &data);
        } else if let Value::Function(f) = operators.get::<Value>(lua.create_string(name)?)? {
            Function::call::<()>(&f, (&scanner, &info))?;
        }
        scanner.borrow_mut::<Scanner>()?.operands.clear();
    }
    Ok(())
}

/// Installs `pdfscanner`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    t.set("scan", lua.create_function(scan)?)?;
    lua.globals().set("pdfscanner", t)
}
