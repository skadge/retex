//! `tex.linebreak`.

use std::rc::Rc;

use super::registers::not_a_node;
use crate::with_engine;
use mlua::{Lua, MultiValue, Table, Value};

/// `tex.linebreak(head, params)`: breaks a paragraph list into lines
/// (LuaTeX manual, "linebreak"). Parameters missing from `params` have
/// their current values.
pub(super) fn line_break(lua: &Lua, args: MultiValue) -> mlua::Result<(Value, Table)> {
    let mut args = args.into_iter();
    let head = match args.next() {
        Some(Value::UserData(u)) if u.is::<crate::nodelib::LNode>() => {
            retex_engine::nodes::NodeRef(u.borrow::<crate::nodelib::LNode>()?.0)
        }
        Some(v) => return Err(not_a_node(lua, &v)),
        None => {
            let msg = "lua <node> expected, not an object with type no value";
            return Err(
                match with_engine(lua, |e| e.luatex_fatal("node lib", msg)) {
                    Err(e) => e,
                },
            );
        }
    };
    let mut p = with_engine(lua, |e| {
        let w = e
            .eqtb
            .int(retex_engine::primitives_gen::assign_int::WIDOWPENALTY);
        e.par_params(w, false)
    })?;
    if let Some(Value::Table(t)) = args.next() {
        // Numbers are rounded; other values are ignored (observed).
        let int = |key: &str| -> mlua::Result<Option<i32>> {
            Ok(match t.raw_get::<Value>(key)? {
                Value::Integer(n) => Some(n as i32),
                Value::Number(x) => Some(x.round() as i32),
                _ => None,
            })
        };
        // A table is an array of values, like `\clubpenalties`; an empty
        // one means no penalties.
        let penalties = |key: &str, int_val: &mut i32, arr: &mut Option<Rc<[i32]>>| {
            match t.raw_get::<Value>(key)? {
                Value::Integer(n) => {
                    *int_val = n as i32;
                    *arr = None;
                }
                Value::Number(x) => {
                    *int_val = x.round() as i32;
                    *arr = None;
                }
                Value::Table(a) => {
                    let v: Vec<i32> = a
                        .sequence_values::<f64>()
                        .map(|x| x.map(|x| x.round() as i32))
                        .collect::<mlua::Result<_>>()?;
                    *int_val = 0;
                    *arr = if v.is_empty() { None } else { Some(v.into()) };
                }
                _ => {}
            }
            Ok::<(), mlua::Error>(())
        };
        let ints: [(&str, &mut i32); 18] = [
            ("pretolerance", &mut p.pretolerance),
            ("tolerance", &mut p.tolerance),
            ("looseness", &mut p.looseness),
            ("adjdemerits", &mut p.adj_demerits),
            ("linepenalty", &mut p.line_penalty),
            ("lastlinefit", &mut p.last_line_fit),
            ("doublehyphendemerits", &mut p.double_hyphen_demerits),
            ("finalhyphendemerits", &mut p.final_hyphen_demerits),
            ("hangafter", &mut p.hang_after),
            ("hangindent", &mut p.hang_indent),
            ("hsize", &mut p.hsize),
            ("emergencystretch", &mut p.emergency_stretch),
            ("brokenpenalty", &mut p.broken_penalty),
            ("pdfprotrudechars", &mut p.protrude_chars),
            ("pdfadjustspacing", &mut p.adjust_spacing),
            ("tracingparagraphs", &mut p.tracing_paragraphs),
            // Discretionaries carry their own penalties.
            ("hyphenpenalty", &mut 0),
            ("exhyphenpenalty", &mut 0),
        ];
        for (key, dst) in ints {
            if let Some(v) = int(key)? {
                *dst = v;
            }
        }
        // Observed: a table of interline penalties is not used, and the
        // `\interlinepenalty` is then 0.
        match t.raw_get::<Value>("interlinepenalty")? {
            Value::Table(_) => p.interline_penalty = 0,
            _ => {
                if let Some(v) = int("interlinepenalty")? {
                    p.interline_penalty = v;
                }
            }
        }
        penalties("clubpenalty", &mut p.club_penalty, &mut p.club_penalties)?;
        penalties("widowpenalty", &mut p.widow_penalty, &mut p.widow_penalties)?;
        for (key, dst) in [
            ("leftskip", &mut p.left_skip),
            ("rightskip", &mut p.right_skip),
        ] {
            match t.raw_get::<Value>(key)? {
                Value::Nil => {}
                Value::UserData(u) if u.is::<crate::nodelib::LNode>() => {
                    let n = retex_engine::nodes::NodeRef(u.borrow::<crate::nodelib::LNode>()?.0);
                    *dst = with_engine(lua, |e| e.nodes.glue_spec(n))?;
                }
                v => return Err(not_a_node(lua, &v)),
            }
        }
        if let Value::String(s) = t.raw_get::<Value>("pardir")? {
            p.par_dir = match s.as_bytes().as_ref() {
                b"TLT" => 0,
                b"TRT" => 1,
                b"LTL" => 2,
                b"RTT" => 3,
                _ => {
                    return Err(mlua::Error::runtime(format!(
                        "Bad direction specifier {}",
                        s.to_string_lossy()
                    )));
                }
            };
        }
        if let Value::Table(shape) = t.raw_get::<Value>("parshape")? {
            // Pairs of indentation and width.
            let mut v: Vec<i32> = Vec::new();
            for line in shape.sequence_values::<Value>() {
                if let Value::Table(line) = line? {
                    for i in 1..=2 {
                        v.push(match line.raw_get::<Value>(i)? {
                            Value::Integer(n) => n as i32,
                            Value::Number(x) => x.round() as i32,
                            _ => 0,
                        });
                    }
                }
            }
            p.par_shape = if v.is_empty() { None } else { Some(v.into()) };
        }
    }
    let (lines, info) = with_engine(lua, |e| e.lua_line_break(head, &p))?;
    let t = lua.create_table()?;
    t.set("prevdepth", info.prev_depth)?;
    t.set("prevgraf", info.prev_graf)?;
    t.set("looseness", info.looseness)?;
    t.set("demerits", info.demerits)?;
    Ok((crate::nodelib::wrap(lua, lines, false)?, t))
}
