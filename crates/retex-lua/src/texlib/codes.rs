//! The tables of character codes (`tex.catcode`, `tex.delcode`...).

use super::registers::split_global;
use crate::with_engine;
use mlua::{Lua, MultiValue, Table, Value};
use retex_engine::Engine;
use retex_engine::eqtb::{CodeKind, Loc, Val};

/// Character code tables.
#[derive(Clone, Copy)]
pub(super) enum CodeT {
    Cat,
    Code(CodeKind),
}

fn code_loc(e: &Engine, kind: CodeT, table: Option<u32>, c: u32) -> Loc {
    match kind {
        CodeT::Cat => Loc::Cat {
            table: table.unwrap_or_else(|| e.eqtb.cur_cat_table()),
            ch: c,
        },
        CodeT::Code(k) => Loc::Code(k, c),
    }
}

pub(super) fn lua_int(v: &Value) -> i64 {
    match v {
        Value::Integer(n) => *n,
        Value::Number(n) => *n as i64,
        _ => 0,
    }
}

/// A code value: an integer, or a float with an integer value (LuaTeX
/// rejects other numbers).
fn code_int(v: &Value, name: &str) -> mlua::Result<i64> {
    match v {
        Value::Number(n) if n.fract() != 0.0 || n.abs() >= 9.2e18 => Err(mlua::Error::runtime(
            format!("bad argument #3 to '{name}' (number has no integer representation)"),
        )),
        v => Ok(lua_int(v)),
    }
}

/// LuaTeX's error for a character code (or a code value) out of range, as
/// observed: "incorrect character value N for tex.NAME()".
fn check_char(n: i64, max: i64, name: &str) -> mlua::Result<u32> {
    if (0..=max).contains(&n) {
        Ok(n as u32)
    } else {
        Err(mlua::Error::runtime(format!(
            "incorrect character value {n} for tex.{name}()"
        )))
    }
}

/// The parts of a code as LuaTeX's Lua interface shows them: `{class,
/// family, character}` for math codes, `{small family, small character,
/// large family, large character}` for delimiter codes, else the number.
fn code_parts(kind: CodeT, v: i64) -> Vec<i64> {
    use retex_engine::codes;
    match kind {
        CodeT::Code(CodeKind::Math) if v == codes::MATH_ACTIVE => vec![8, 0, 0],
        CodeT::Code(CodeKind::Math) => vec![
            i64::from(codes::math_class(v)),
            i64::from(codes::math_fam(v)),
            i64::from(codes::math_char(v)),
        ],
        CodeT::Code(CodeKind::Del) => {
            if v < 0 {
                vec![-1, 0, 0, 0]
            } else if v & (1 << 62) != 0 {
                vec![
                    (v >> 53) & 0xFF,
                    (v >> 32) & 0x1F_FFFF,
                    (v >> 21) & 0xFF,
                    v & 0x1F_FFFF,
                ]
            } else {
                // \Udelcode: the small variant only.
                vec![(v >> 21) & 0xFF, v & 0x1F_FFFF, 0, 0]
            }
        }
        _ => vec![v],
    }
}

/// The value of a code given as a table of parts (see [`code_parts`]).
fn code_from_parts(kind: CodeT, t: &Table) -> mlua::Result<i64> {
    let p = |i: i64| -> mlua::Result<i64> { Ok(lua_int(&t.get::<Value>(i)?)) };
    Ok(match kind {
        CodeT::Code(CodeKind::Math) => {
            retex_engine::codes::math_code(p(1)? as u32, p(2)? as u32, p(3)? as u32)
        }
        CodeT::Code(CodeKind::Del) => {
            if p(1)? < 0 {
                -1
            } else {
                (p(1)? << 53) | (p(2)? << 32) | (p(3)? << 21) | p(4)? | (1 << 62)
            }
        }
        _ => p(1)?,
    })
}

fn code_value(lua: &Lua, kind: CodeT, v: i64) -> mlua::Result<Value> {
    Ok(match kind {
        CodeT::Code(CodeKind::Math | CodeKind::Del) => {
            Value::Table(lua.create_sequence_from(code_parts(kind, v))?)
        }
        _ => Value::Integer(v),
    })
}

fn read_code(lua: &Lua, kind: CodeT, table: Option<u32>, c: u32) -> mlua::Result<i64> {
    with_engine(lua, |e| match e.eqtb.get(code_loc(e, kind, table, c)) {
        Val::Int(i) => i,
        _ => 0,
    })
}

/// `tex.get<name>(c)` (`tex.getcatcode([table,] c)`). With `parts`
/// (`getmathcodes`, `getdelcodes`), the parts as separate values.
pub(super) fn get_code(
    lua: &Lua,
    kind: CodeT,
    name: &str,
    parts: bool,
    args: MultiValue,
) -> mlua::Result<MultiValue> {
    let v: Vec<Value> = args.into_iter().collect();
    let (table, c) = if v.len() >= 2 && matches!(kind, CodeT::Cat) {
        (Some(lua_int(&v[0]) as u32), lua_int(&v[1]))
    } else {
        (None, v.first().map(lua_int).unwrap_or(0))
    };
    let c = check_char(c, 0x10_FFFF, name)?;
    let code = read_code(lua, kind, table, c)?;
    if parts {
        return Ok(code_parts(kind, code)
            .into_iter()
            .map(Value::Integer)
            .collect());
    }
    Ok(MultiValue::from_iter([code_value(lua, kind, code)?]))
}

pub(super) fn set_code(lua: &Lua, kind: CodeT, name: &str, args: MultiValue) -> mlua::Result<()> {
    let (global, v) = split_global(args);
    let (table, c, val) = if v.len() >= 3 && matches!(kind, CodeT::Cat) {
        (Some(lua_int(&v[0]) as u32), lua_int(&v[1]), &v[2])
    } else if v.len() >= 2 {
        (None, lua_int(&v[0]), &v[1])
    } else {
        return Err(mlua::Error::runtime("character and value expected"));
    };
    let c = check_char(c, 0x10_FFFF, name)?;
    // `setmathcode(c, class, family, char)`, `setdelcode(c, small family,
    // small char, large family, large char)`: the parts as values.
    let parts = match kind {
        CodeT::Code(CodeKind::Math) => 3,
        CodeT::Code(CodeKind::Del) => 4,
        _ => 0,
    };
    if parts > 0 && v.len() > parts {
        let t = lua.create_sequence_from(v[1..=parts].iter().cloned())?;
        let val = code_from_parts(kind, &t)?;
        return with_engine(lua, |e| {
            let loc = code_loc(e, kind, None, c);
            e.define(global, loc, Val::Int(val));
        });
    }
    let val = match val {
        Value::Table(t) => code_from_parts(kind, t)?,
        v => {
            let n = code_int(v, name)?;
            match kind {
                CodeT::Cat => i64::from(check_char(n, 15, name)?),
                CodeT::Code(CodeKind::Lc | CodeKind::Uc) => {
                    i64::from(check_char(n, 0x10_FFFF, name)?)
                }
                _ => n,
            }
        }
    };
    with_engine(lua, |e| {
        let loc = code_loc(e, kind, table, c);
        e.define(global, loc, Val::Int(val));
    })
}

pub(super) fn code_table(lua: &Lua, kind: CodeT, name: &'static str) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let mt = lua.create_table()?;
    mt.set(
        "__index",
        lua.create_function(move |lua, (_t, k): (Table, i64)| {
            let code = read_code(lua, kind, None, k as u32)?;
            code_value(lua, kind, code)
        })?,
    )?;
    mt.set(
        "__newindex",
        lua.create_function(move |lua, (_t, k, v): (Table, Value, Value)| {
            // As tex.set<name>(k, v), with its checks.
            set_code(
                lua,
                kind,
                &format!("set{name}"),
                MultiValue::from_iter([k, v]),
            )
        })?,
    )?;
    t.set_metatable(Some(mt))?;
    Ok(t)
}
