//! The `tex` library (LuaTeX manual §10.3).

mod codes;
mod linebreak;
mod params;
mod registers;

pub(crate) use params::MATH_STYLE_NAMES;
pub(crate) use registers::not_a_node;

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value, Variadic};
use retex_engine::cmd::Cmd;
use retex_engine::eqtb::{Loc, Val};
use retex_engine::input::{CatMode, LuaItem, LuaLineKind};
use retex_engine::primitives_gen::Group;
use retex_engine::scan::REG_OFFSET;

use crate::{create_function_caller_errors, create_function_plain_errors, push_print, with_engine};
use codes::lua_int;
use linebreak::line_break;
use params::{get_math, get_param, set_math, set_param};
use registers::{Reg, install_glue_registers, install_registers, reg_index, val_to_lua};

/// Installs `tex` into the globals.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let tex = lua.create_table()?;
    crate::nestlib::install(lua, &tex)?;

    install_primitives(lua, &tex)?;
    install_more(lua, &tex)?;
    install_shipout(lua, &tex)?;

    install_printing(lua, &tex)?;

    install_registers(lua, &tex)?;

    install_running(lua, &tex)?;
    install_random(lua, &tex)?;
    install_numbers(lua, &tex)?;

    // tex.<parameter> reads and writes parameters.
    let mt = lua.create_table()?;
    mt.set(
        "__index",
        lua.create_function(|lua, (_t, k): (Table, Value)| match &k {
            // Observed: nil for a name that is not a parameter, so that
            // `if tex.name then` tells whether it exists; any other key
            // comes back.
            Value::String(name) => get_param(lua, &name.to_str()?, None, Value::Nil),
            _ => Ok(MultiValue::from_iter([k])),
        })?,
    )?;
    mt.set(
        "__newindex",
        lua.create_function(|lua, (_t, k, v): (Table, String, Value)| {
            set_param(lua, false, &k, v)
        })?,
    )?;
    tex.set_metatable(Some(mt))?;
    // tex.hashtokens() is called by ltluatex on every run but its result
    // is rarely read, so the table is filled on first access.
    let lazy: mlua::Function = lua
        .load(
            r#"
local build = ...
local mt = {}
local function fill(t)
  setmetatable(t, nil)
  for i, n in ipairs(build()) do rawset(t, i, n) end
end
mt.__index = function(t, k) fill(t); return rawget(t, k) end
mt.__len = function(t) fill(t); return rawlen(t) end
mt.__pairs = function(t) fill(t); return next, t, nil end
return function() return setmetatable({}, mt) end
"#,
        )
        .set_name("=tex.hashtokens")
        .call(tex.get::<mlua::Function>("hashtokens")?)?;
    tex.set("hashtokens", lazy)?;
    lua.globals().set("tex", tex)?;
    let _ = Rc::new(());
    Ok(())
}

/// Primitives, math parameters, box resources, the page builder and the line
/// breaker.
fn install_primitives(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    tex.set(
        "enableprimitives",
        lua.create_function(|lua, (prefix, names): (mlua::LuaString, Table)| {
            let prefix = prefix.as_bytes().to_vec();
            let mut list: Vec<Vec<u8>> = Vec::new();
            for v in names.sequence_values::<mlua::LuaString>() {
                list.push(v?.as_bytes().to_vec());
            }
            with_engine(lua, |e| {
                for name in list {
                    // The prefix is dropped if the name already starts with it.
                    let p: &[u8] = if !prefix.is_empty() && name.starts_with(&prefix) {
                        b""
                    } else {
                        &prefix
                    };
                    e.define_primitive(p, &name);
                }
            })
        })?,
    )?;

    tex.set(
        "extraprimitives",
        lua.create_function(|lua, groups: Variadic<String>| {
            let t = lua.create_table()?;
            // Observed: without arguments, the e-TeX and LuaTeX ones (not
            // TeX's own, nor \directlua).
            let all = groups.is_empty();
            let wanted = |g: Group| {
                (all && matches!(g, Group::Etex | Group::Luatex))
                    || groups.iter().any(|s| match s.as_str() {
                        "tex" => g == Group::Tex,
                        "core" => g == Group::Core,
                        "etex" => g == Group::Etex,
                        "luatex" => g == Group::Luatex,
                        _ => false,
                    })
            };
            let mut i = 1;
            for p in retex_engine::primitives_gen::PRIMITIVES {
                if p.group != Group::None && wanted(p.group) {
                    t.set(i, p.name)?;
                    i += 1;
                }
            }
            Ok(t)
        })?,
    )?;

    tex.set("getmath", create_function_caller_errors(lua, get_math)?)?;
    tex.set("saveboxresource", lua.create_function(save_box_resource)?)?;
    tex.set("useboxresource", lua.create_function(use_box_resource)?)?;
    // Width, height, depth and margin.
    tex.set(
        "getboxresourcedimensions",
        lua.create_function(|lua, n: i64| {
            let (_, (w, h, d)) = box_resource(lua, n)?;
            Ok((w, h, d, 0))
        })?,
    )?;
    tex.set(
        "getboxresourcebox",
        lua.create_function(|lua, n: i64| {
            let (list, _) = box_resource(lua, n)?;
            val_to_lua(lua, Val::Node(list))
        })?,
    )?;
    tex.set("setmath", create_function_caller_errors(lua, set_math)?)?;
    // Observed: runs the page builder, without `buildpage_filter`.
    tex.set(
        "triggerbuildpage",
        lua.create_function(|lua, ()| with_engine(lua, |e| e.build_page()))?,
    )?;
    tex.set("linebreak", create_function_plain_errors(lua, line_break)?)?;
    Ok(())
}

/// Shipping out, and the primitives' names.
fn install_shipout(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    // tex.shipout(n): ships out box register n and empties it (a void
    // box is LuaTeX's fatal error, see `ship_out`).
    tex.set(
        "shipout",
        lua.create_function(|lua, n: Value| {
            // Observed: a number that is no register (1e30) means box 0.
            let n = match n {
                Value::Integer(n) if (0..=65535).contains(&n) => n as usize,
                Value::Number(x) if (0.0..=65535.0).contains(&x) => x as usize,
                _ => 0,
            };
            with_engine(lua, |e| {
                let b = e.eqtb.boxes[n].val;
                e.eqtb.boxes[n].val = retex_engine::nodes::NodeRef::NULL;
                e.ship_out(b);
            })
        })?,
    )?;

    tex.set(
        "primitives",
        lua.create_function(|lua, ()| {
            let t = lua.create_table()?;
            for (i, p) in retex_engine::primitives_gen::PRIMITIVES.iter().enumerate() {
                t.set(i + 1, p.name)?;
            }
            Ok(t)
        })?,
    )?;
    Ok(())
}

/// Printing into TeX's input, and writing to the terminal and the log.
fn install_printing(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    // Printing into TeX's input.
    tex.set(
        "print",
        lua.create_function(|lua, args: MultiValue| print_items(lua, args, LuaLineKind::Print))?,
    )?;
    tex.set(
        "sprint",
        lua.create_function(|lua, args: MultiValue| print_items(lua, args, LuaLineKind::Sprint))?,
    )?;
    tex.set(
        "tprint",
        lua.create_function(|lua, args: Variadic<Table>| {
            for t in args {
                let mut v: Vec<Value> = Vec::new();
                for x in t.sequence_values::<Value>() {
                    v.push(x?);
                }
                print_items(lua, MultiValue::from_iter(v), LuaLineKind::Sprint)?;
            }
            Ok(())
        })?,
    )?;
    tex.set(
        "cprint",
        lua.create_function(|lua, args: MultiValue| {
            let mut it = args.into_iter();
            // A category outside 0..15 makes other characters, and a
            // number with a fraction is 0 (observed).
            let cat = match it.next() {
                Some(Value::Integer(n)) => n,
                Some(Value::Number(n)) if n.fract() == 0.0 => n as i64,
                Some(Value::Number(_)) => 0,
                _ => 12,
            };
            let cat = u8::try_from(cat).ok().filter(|&c| c <= 15).unwrap_or(12);
            // Token userdata are injected directly, as with `tex.sprint`
            // (luamml closes a `\tagpdfsetup` argument with brace tokens).
            let args: Vec<Value> = it.collect();
            let items: Vec<Value> = match args.first() {
                Some(Value::Table(t)) => t
                    .clone()
                    .sequence_values::<Value>()
                    .collect::<Result<_, _>>()?,
                _ => args,
            };
            for item in items {
                if let Value::UserData(u) = &item
                    && let Ok(t) = u.borrow::<crate::tokenlib::LToken>()
                {
                    push_print(lua, LuaItem::Tokens(vec![retex_engine::token::Token(t.0)]));
                    continue;
                }
                for s in strings_of(lua, vec![item])? {
                    push_print(
                        lua,
                        LuaItem::Text {
                            text: s,
                            kind: LuaLineKind::Sprint,
                            catmode: CatMode::Single(cat),
                        },
                    );
                }
            }
            Ok(())
        })?,
    )?;
    tex.set(
        "write",
        lua.create_function(|lua, args: MultiValue| {
            // Token userdata are injected as they are (xint's string
            // comparison writes `token.new` tokens).
            for item in args {
                if let Value::UserData(u) = &item
                    && let Ok(t) = u.borrow::<crate::tokenlib::LToken>()
                {
                    push_print(lua, LuaItem::Tokens(vec![retex_engine::token::Token(t.0)]));
                    continue;
                }
                for s in strings_of(lua, vec![item])? {
                    push_print(
                        lua,
                        LuaItem::Text {
                            text: s,
                            kind: LuaLineKind::Sprint,
                            catmode: CatMode::String,
                        },
                    );
                }
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

/// Starting a paragraph, and running TeX code at once.
fn install_running(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    // Starts a paragraph in vertical mode, indented unless the argument is
    // false; nothing in the other modes (observed; the LaTeX kernel's
    // \remove@tlig calls it). \everypar runs after the Lua code.
    tex.set(
        "forcehmode",
        lua.create_function(|lua, indented: Option<bool>| {
            with_engine(lua, |e| {
                if e.mode.abs_kind() == retex_engine::maincontrol::ModeKind::Vertical {
                    e.new_graf(indented != Some(false));
                }
            })
        })?,
    )?;

    tex.set(
        "runtoks",
        lua.create_function(|lua, args: MultiValue| {
            let v: Vec<Value> = args.into_iter().collect();
            let saved = with_engine(lua, |e| e.enter_runtoks_mode())?;
            let r: mlua::Result<()> = (|| match v.first() {
                Some(Value::Function(f)) => {
                    // Observed: what was printed before the call and not
                    // read yet is executed first, before the function
                    // runs; then the function's output. That output is a
                    // level of its own: its lines count from 1 for
                    // `\inputlineno` (observed).
                    let before = crate::take_printed(lua);
                    if !before.is_empty() {
                        with_engine(lua, |e| {
                            e.push_local_marker();
                            e.push_lua_output(before);
                            e.run_local_loop();
                        })?;
                    }
                    // The end marker is in place while the function
                    // runs: it can read it (observed, l3backend reads it
                    // and puts its own \endlocalcontrol first).
                    with_engine(lua, |e| e.push_local_marker())?;
                    let r = f.call::<()>(());
                    let items = crate::take_printed(lua);
                    with_engine(lua, |e| {
                        e.push_lua_output(items);
                        e.run_local_loop();
                    })?;
                    r
                }
                Some(Value::Integer(n)) => {
                    let n = *n as usize;
                    with_engine(lua, |e| {
                        let l = e.eqtb.toks[n.min(65535)].val.clone();
                        e.run_local(Some(l));
                    })
                }
                Some(Value::String(s)) => {
                    let name = s.as_bytes().to_vec();
                    with_engine(lua, |e| {
                        let l = e.hash.lookup(&name).and_then(|cs| {
                            let m = e.eqtb.meaning(cs);
                            if m.cmd == Cmd::AssignToks && m.chr >= REG_OFFSET {
                                Some(e.eqtb.toks[(m.chr - REG_OFFSET) as usize].val.clone())
                            } else {
                                None
                            }
                        });
                        e.run_local(l);
                    })
                }
                _ => Ok(()),
            })();
            with_engine(lua, |e| e.leave_runtoks_mode(saved))?;
            r
        })?,
    )?;
    Ok(())
}

/// The randomizers (manual §10.3.18), on the engine's generator.
fn install_random(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    // Randomizers (manual §10.3.18), on the engine's generator.
    let init_rand = create_function_plain_errors(lua, |lua, v: Value| {
        let seed = rand_arg(&v)?;
        with_engine(lua, |e| e.randoms.init(seed))
    })?;
    tex.set("init_rand", init_rand.clone())?;
    tex.set("lua_math_randomseed", init_rand)?;
    tex.set(
        "uniform_rand",
        create_function_plain_errors(lua, |lua, v: Value| {
            let n = rand_arg(&v)?;
            with_engine(lua, |e| e.randoms.unif_rand(n))
        })?,
    )?;
    tex.set(
        "uniformdeviate",
        lua.create_function(|lua, v: Value| {
            // lua_tointeger: integral numbers and numeric strings, else 0;
            // the integer is then cut to 32 bits.
            let n = lua.coerce_integer(v)?.unwrap_or(0) as i32;
            with_engine(lua, |e| e.randoms.unif_rand(n).to_string())
        })?,
    )?;
    tex.set(
        "normal_rand",
        lua.create_function(|lua, _: MultiValue| with_engine(lua, |e| e.randoms.norm_rand()))?,
    )?;
    tex.set(
        "lua_math_random",
        create_function_plain_errors(lua, |lua, args: MultiValue| lua_math_random(lua, &args))?,
    )?;
    Ok(())
}

/// Rounding, scaling and lengths, errors, and the hash table.
fn install_numbers(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    tex.set("round", lua.create_function(|_, x: f64| Ok(round_tex(x)))?)?;
    tex.set(
        "scale",
        lua.create_function(|_, (x, d): (f64, f64)| Ok(round_tex(x * d)))?,
    )?;
    tex.set(
        "sp",
        lua.create_function(|lua, v: Value| match v {
            Value::Integer(n) => Ok(n),
            Value::Number(n) => Ok(n.round() as i64),
            Value::String(s) => {
                let s = s.to_str()?.to_owned();
                with_engine(lua, |e| e.dimen_from_string(&s))
            }
            _ => Ok(0),
        })?,
    )?;
    tex.set(
        "error",
        lua.create_function(|lua, (msg, help): (String, Option<Table>)| {
            let mut lines: Vec<String> = Vec::new();
            if let Some(t) = help {
                for l in t.sequence_values::<String>() {
                    lines.push(l?);
                }
            }
            with_engine(lua, |e| {
                e.print_err(&msg);
                e.help_owned(lines);
                e.error();
            })
        })?,
    )?;
    tex.set(
        "hashtokens",
        lua.create_function(|lua, ()| {
            // Build the strings while the engine is lent, without copying
            // the names first; ltluatex calls this on every run.
            with_engine(lua, |e| {
                let t = lua.create_table_with_capacity(e.hash.len(), 0)?;
                for (i, (n, _)) in e.hash.iter_named().enumerate() {
                    t.raw_set(i + 1, lua.create_string(n)?)?;
                }
                Ok::<_, mlua::Error>(t)
            })?
        })?,
    )?;
    Ok(())
}

/// Lua numbers to TeX integers, rounded and clamped as `tex.round` does.
fn round_tex(x: f64) -> i64 {
    let r = x.round();
    r.clamp(-2147483647.0, 2147483647.0) as i64
}

/// C's conversion of a double to `int` as LuaTeX's randomizers do it on
/// x86-64: truncation, and `INT_MIN` for NaN and values out of range.
fn c_int(x: f64) -> i32 {
    if x > -2_147_483_649.0 && x < 2_147_483_648.0 {
        x as i32
    } else {
        i32::MIN
    }
}

/// The argument of `tex.init_rand` and `tex.uniform_rand`: a number (not a
/// numeric string) rounded with ⌊x + ½⌋. Out of range it becomes
/// `INT_MIN`, which LuaTeX then mishandles in ways not reproduced here.
fn rand_arg(v: &Value) -> mlua::Result<i32> {
    let x = match *v {
        Value::Integer(i) => i as f64,
        Value::Number(x) => x,
        _ => return Err(mlua::Error::runtime("argument must be a number")),
    };
    Ok(c_int((x + 0.5).floor()))
}

/// `tex.lua_math_random`: Lua 5.1's `math.random` interface on LuaTeX's
/// generator. The random number is r = `unif_rand(el_gordo)`/`el_gordo`;
/// `(m)` gives ⌊r·m⌋ + 1 and `(m, n)` gives ⌊r·(n − m + 1)⌋ + m, as
/// floats, with the floor converted to a C `int` (see [`c_int`]) and the
/// bounds kept as given (`(1.5, 4.7)` can give 4.5). The number is drawn
/// before the arguments are checked, also when they are wrong.
fn lua_math_random(lua: &Lua, args: &MultiValue) -> mlua::Result<f64> {
    const NAME: &str = "tex.lua_math_random";
    let el_gordo = i32::MAX; // METAFONT's el_gordo
    let r = f64::from(with_engine(lua, |e| e.randoms.unif_rand(el_gordo))?) / f64::from(el_gordo);
    let check = |i: usize| -> mlua::Result<f64> {
        let v = args.get(i).cloned().unwrap_or(Value::Nil);
        match lua.coerce_number(v.clone())? {
            Some(x) => Ok(x),
            None => {
                let got = if i < args.len() {
                    v.type_name()
                } else {
                    "no value"
                };
                Err(mlua::Error::runtime(format!(
                    "bad argument #{} to '{NAME}' (number expected, got {got})",
                    i + 1
                )))
            }
        }
    };
    let empty = |i: usize| {
        Err(mlua::Error::runtime(format!(
            "bad argument #{i} to '{NAME}' (interval is empty)"
        )))
    };
    let bounds = match args.len() {
        0 => None,
        1 => {
            let u = check(0)?;
            if u.is_nan() || u < 1.0 {
                return empty(1);
            }
            Some((1.0, u))
        }
        2 => {
            let (l, u) = (check(0)?, check(1)?);
            if l.is_nan() || u.is_nan() || l > u {
                return empty(2);
            }
            Some((l, u))
        }
        _ => return Err(mlua::Error::runtime("wrong number of arguments")),
    };
    Ok(match bounds {
        None => r,
        Some((l, u)) => f64::from(c_int((r * (u - l + 1.0)).floor())) + l,
    })
}

/// Collects the strings of a print call (strings, numbers or one table).
fn strings_of(_lua: &Lua, args: Vec<Value>) -> mlua::Result<Vec<Vec<u8>>> {
    let mut out = Vec::new();
    let mut push = |v: &Value| -> bool {
        match v {
            Value::String(s) => {
                out.push(s.as_bytes().to_vec());
                true
            }
            Value::Integer(n) => {
                out.push(n.to_string().into_bytes());
                true
            }
            Value::Number(n) => {
                out.push(lua_number_string(*n).into_bytes());
                true
            }
            _ => false,
        }
    };
    if let Some(Value::Table(t)) = args.first() {
        for v in t.clone().sequence_values::<Value>() {
            if !push(&v?) {
                break;
            }
        }
    } else {
        for v in &args {
            push(v);
        }
    }
    Ok(out)
}

/// Formats a Lua float as Lua's `tostring` does (`%.14g`).
pub fn lua_number_string(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.1}")
    } else {
        let s = format!("{n:.14e}");
        // Fall back to Rust's shortest representation, which matches %.14g
        // for the common cases.
        let _ = s;
        format!("{n}")
    }
}

fn print_items(lua: &Lua, args: MultiValue, kind: LuaLineKind) -> mlua::Result<()> {
    let mut v: Vec<Value> = args.into_iter().collect();
    let mut catmode = CatMode::Current;
    if let Some(first) = v.first() {
        let n = match first {
            Value::Integer(n) => Some(*n),
            Value::Number(n) if v.len() > 1 => Some(*n as i64),
            _ => None,
        };
        if let Some(n) = n
            && v.len() > 1
        {
            catmode = match n {
                -1 => CatMode::Current,
                -2 => CatMode::String,
                n if n >= 0 => {
                    let exists =
                        with_engine(lua, |e| e.eqtb.catcode_tables.contains_key(&(n as u32)))?;
                    if exists {
                        CatMode::Table(n as u32)
                    } else {
                        CatMode::Current
                    }
                }
                _ => CatMode::Current,
            };
            v.remove(0);
        }
    }
    // Token userdata are injected directly (LuaTeX manual, `tex.sprint`):
    // a space token keeps its character code, for example.
    let (items, table): (Vec<Value>, bool) = match v.first() {
        Some(Value::Table(t)) => (
            t.clone()
                .sequence_values::<Value>()
                .collect::<Result<_, _>>()?,
            true,
        ),
        _ => (v, false),
    };
    for item in items {
        if let Value::UserData(u) = &item
            && let Ok(t) = u.borrow::<crate::tokenlib::LToken>()
        {
            push_print(lua, LuaItem::Tokens(vec![retex_engine::token::Token(t.0)]));
            continue;
        }
        let Some(s) = strings_of(lua, vec![item])?.pop() else {
            // A table ends at its first item that is not printable.
            if table {
                break;
            }
            continue;
        };
        push_print(
            lua,
            LuaItem::Text {
                text: s,
                kind,
                catmode,
            },
        );
    }
    Ok(())
}

/// `tex.saveboxresource(n | box, attributes, resources, immediate, type,
/// margin)`: the index of the resource made of a box register or of a
/// list. Type and margin are read but have no use here.
fn save_box_resource(lua: &Lua, args: MultiValue) -> mlua::Result<i32> {
    use retex_engine::nodes::{NodeRef, id};
    let mut args = args.into_iter();
    let list = match args.next() {
        Some(Value::UserData(u)) if u.is::<crate::nodelib::LNode>() => {
            NodeRef(u.borrow::<crate::nodelib::LNode>()?.0)
        }
        Some(v @ (Value::Integer(_) | Value::Number(_))) => with_engine(lua, |e| {
            usize::try_from(lua_int(&v))
                .ok()
                .and_then(|n| e.eqtb.boxes.get_mut(n))
                .map_or(NodeRef::NULL, |b| {
                    std::mem::replace(&mut b.val, NodeRef::NULL)
                })
        })?,
        other => return Err(not_a_node(lua, &other.unwrap_or(Value::Nil))),
    };
    let mut text = || match args.next() {
        Some(Value::String(s)) => s.as_bytes().to_vec(),
        _ => Vec::new(),
    };
    let (attr, resources) = (text(), text());
    let immediate = matches!(args.next(), Some(Value::Boolean(true)));
    with_engine(lua, |e| {
        if list.is_null() || !matches!(e.nodes.id(list), id::HLIST | id::VLIST) {
            e.luatex_fatal(
                "pdf backend",
                "xforms cannot be used with a void box or empty [h|v]list",
            );
        }
        e.store_box_resource(list, attr, resources, immediate)
    })
}

/// `tex.useboxresource(n, width, height, depth)`: a rule node that places
/// box resource `n`, and its three dimensions; the dimensions that are not
/// numbers follow from the others.
fn use_box_resource(lua: &Lua, args: MultiValue) -> mlua::Result<MultiValue> {
    let args: Vec<Value> = args.into_iter().collect();
    let num = |i: usize| match args.get(i) {
        Some(v @ (Value::Integer(_) | Value::Number(_))) => Some(lua_int(v) as i32),
        _ => None,
    };
    let Some(n) = num(0) else {
        // Observed: four values.
        return Ok(MultiValue::from_iter(vec![Value::Nil; 4]));
    };
    let dims = retex_engine::image::Dims {
        width: num(1),
        height: num(2),
        depth: num(3),
    };
    let (p, (w, h, d)) = with_engine(lua, |e| match e.box_resource_node(n, dims) {
        Some(r) => r,
        None => e.luatex_fatal("pdf backend", "cannot find referenced object"),
    })?;
    let int = |x: i32| Value::Integer(x.into());
    Ok(MultiValue::from_iter([
        val_to_lua(lua, Val::Node(p))?,
        int(w),
        int(h),
        int(d),
    ]))
}

/// The list and the dimensions of box resource `n`.
fn box_resource(
    lua: &Lua,
    n: i64,
) -> mlua::Result<(retex_engine::nodes::NodeRef, (i32, i32, i32))> {
    with_engine(lua, |e| {
        let found = u32::try_from(n).ok().and_then(|n| e.box_resource(n));
        match found.map(|(r, _)| (r.list, r.size)) {
            Some(r) => r,
            None => e.luatex_fatal("pdf backend", "cannot find referenced object"),
        }
    })
}

/// Functions of the `tex` library that were missing (each compared with
/// luatex): register glue, register tests, conversions, font names, the
/// page lists, marks, `tex.splitbox` and `tex.definefont`.
fn install_more(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    install_glue_registers(lua, tex)?;
    install_names(lua, tex)?;
    install_state(lua, tex)?;
    install_definefont(lua, tex)?;
    Ok(())
}

/// The integer at position `i` of the arguments `v`.
fn int_at(v: &[Value], i: usize) -> i32 {
    match v.get(i) {
        Some(Value::Integer(n)) => *n as i32,
        Some(Value::Number(x)) => x.round() as i32,
        _ => 0,
    }
}

/// The registers that names stand for, numbers and fonts as text.
fn install_names(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    // tex.iscount("name") and friends: the register number of a
    // \countdef'd name, or false. Observed: a register number comes back,
    // `true` for a box.
    for (name, cmd) in [
        ("iscount", Cmd::AssignInt),
        ("isdimen", Cmd::AssignDimen),
        ("isskip", Cmd::AssignGlue),
        ("isglue", Cmd::AssignGlue),
        ("ismuskip", Cmd::AssignMuGlue),
        ("ismuglue", Cmd::AssignMuGlue),
        ("istoks", Cmd::AssignToks),
        ("isattribute", Cmd::AssignAttr),
        ("isbox", Cmd::CharGiven),
    ] {
        tex.set(
            name,
            create_function_caller_errors(lua, move |lua, args: MultiValue| {
                let is_box = cmd == Cmd::CharGiven;
                // Observed: the last argument counts.
                let v = args.into_iter().next_back();
                let number = match &v {
                    Some(Value::Integer(n)) => Some(*n),
                    Some(Value::Number(n)) if is_box || n.fract() == 0.0 => Some(*n as i64),
                    _ => None,
                };
                if let Some(n) = number {
                    return Ok(match n {
                        0..=0xFFFF if is_box => Value::Boolean(true),
                        0..=0xFFFF => Value::Integer(n),
                        _ => Value::Boolean(false),
                    });
                }
                let s = match v {
                    Some(Value::String(s)) => s,
                    None => return Ok(Value::Boolean(false)),
                    _ if is_box => return Ok(Value::Boolean(false)),
                    Some(Value::Number(_)) => {
                        return Err(mlua::Error::runtime(format!(
                            "bad argument #1 to '{name}' \
                             (number has no integer representation)"
                        )));
                    }
                    _ => {
                        return Err(mlua::Error::runtime(
                            "argument must be a string or a number",
                        ));
                    }
                };
                let name = s.as_bytes().to_vec();
                let r = with_engine(lua, |e| {
                    let cs = e.hash.lookup(&name)?;
                    let m = e.eqtb.meaning(cs);
                    if m.cmd != cmd || m.mac.is_some() {
                        return None;
                    }
                    if cmd == Cmd::CharGiven {
                        return Some(m.chr);
                    }
                    m.chr.checked_sub(REG_OFFSET)
                })?;
                Ok(match r {
                    Some(n) => Value::Integer(i64::from(n)),
                    None => Value::Boolean(false),
                })
            })?,
        )?;
    }
    tex.set(
        "romannumeral",
        lua.create_function(|lua, n: i64| {
            let s = with_engine(lua, |e| e.print_to_string(|e| e.printer.print_roman_int(n)))?;
            lua.create_string(&s)
        })?,
    )?;
    tex.set(
        "number",
        lua.create_function(|lua, n: i64| lua.create_string(n.to_string()))?,
    )?;
    tex.set(
        "fontname",
        lua.create_function(|lua, f: i64| {
            let s = with_engine(lua, |e| {
                let f = u32::try_from(f)
                    .ok()
                    .filter(|&f| (f as usize) < e.fonts.fonts.len());
                f.map(|f| e.print_to_string(|e| e.print_font_name_and_size(f)))
            })?;
            match s {
                Some(s) => Ok(Value::String(lua.create_string(&s)?)),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    tex.set(
        "fontidentifier",
        lua.create_function(|lua, f: i64| {
            let s = with_engine(lua, |e| {
                let f = u32::try_from(f)
                    .ok()
                    .filter(|&f| (f as usize) < e.fonts.fonts.len());
                f.map(|f| e.print_to_string(|e| e.print_font_id(f)))
            })?;
            match s {
                Some(s) => Ok(Value::String(lua.create_string(&s)?)),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    tex.set(
        "badness",
        lua.create_function(|_, (t, s): (i64, i64)| {
            // TeX's badness (tex.web §108).
            let (t, s) = (t.max(0), s.max(0));
            Ok(if t == 0 {
                0
            } else if s <= 0 {
                10000
            } else {
                let r = if t <= 7_230_584 {
                    (t * 297) / s
                } else if s >= 1_663_497 {
                    t / (s / 297)
                } else {
                    t
                };
                if r > 1290 {
                    10000
                } else {
                    (r * r * r + 0x20000) / 0x40000
                }
            })
        })?,
    )?;
    Ok(())
}

/// The state of the engine: levels, marks and lists, and splitting a box.
fn install_state(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    use retex_engine::nodes::NodeRef;
    tex.set(
        "getlocallevel",
        lua.create_function(|lua, ()| with_engine(lua, |e| i64::from(e.local_level)))?,
    )?;
    tex.set(
        "getpagestate",
        lua.create_function(|lua, ()| with_engine(lua, |e| e.page.contents as i64))?,
    )?;
    // tex.getmark(): the largest mark class used; tex.getmark(name
    // [, class]): the text of \topmark (top), \firstmark (first), ...
    tex.set(
        "getmark",
        lua.create_function(move |lua, args: MultiValue| {
            let v: Vec<Value> = args.into_iter().collect();
            if v.is_empty() {
                let m = with_engine(lua, |e| e.marks.classes.keys().copied().max().unwrap_or(0))?;
                return Ok(Value::Integer(i64::from(m)));
            }
            let code = match v.first() {
                Some(Value::String(s)) => match &*s.to_str()? {
                    "top" => 0,
                    "first" => 1,
                    "bottom" => 2,
                    "splitfirst" => 3,
                    "splitbottom" => 4,
                    _ => return Ok(Value::Nil),
                },
                _ => return Ok(Value::Nil),
            };
            let class = int_at(&v, 1).max(0) as u32;
            let s = with_engine(lua, |e| {
                let t = e.marks.get(class, code)?;
                Some(e.print_to_string(|e| e.show_token_list(&t, 0, t.len(), i64::MAX)))
            })?;
            match s {
                Some(s) => Ok(Value::String(lua.create_string(&s)?)),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    // tex.getlist(name) and tex.setlist(name, value): the page builder's
    // lists (a node, or nil when empty) and numbers.
    tex.set(
        "getlist",
        lua.create_function(|lua, name: String| get_list(lua, &name))?,
    )?;
    tex.set(
        "setlist",
        lua.create_function(|lua, (name, v): (String, Value)| set_list(lua, &name, v))?,
    )?;
    let lists = lua.create_table()?;
    let mt = lua.create_table()?;
    mt.set(
        "__index",
        lua.create_function(|lua, (_t, name): (Table, String)| get_list(lua, &name))?,
    )?;
    mt.set(
        "__newindex",
        lua.create_function(|lua, (_t, name, v): (Table, String, Value)| set_list(lua, &name, v))?,
    )?;
    lists.set_metatable(Some(mt))?;
    tex.set("lists", lists)?;
    // tex.splitbox(n, height, mode): \vsplit n to height.
    tex.set(
        "splitbox",
        lua.create_function(|lua, (n, h, _mode): (i64, i64, Option<String>)| {
            let n = reg_index(lua, Reg::Box, &Value::Integer(n), true)?;
            let b = with_engine(lua, |e| e.vsplit(n, h as i32))?;
            if b.is_null() {
                return Ok(Value::Nil);
            }
            crate::nodelib::wrap(lua, NodeRef(b.0), false)
        })?,
    )?;
    Ok(())
}

/// Naming a font.
fn install_definefont(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    // tex.definefont([global,] name, id): \name selects font id.
    tex.set(
        "definefont",
        lua.create_function(move |lua, args: MultiValue| {
            let mut v: Vec<Value> = args.into_iter().collect();
            let global = matches!(v.first(), Some(Value::Boolean(true)));
            if matches!(v.first(), Some(Value::Boolean(_))) {
                v.remove(0);
            }
            let Some(Value::String(name)) = v.first() else {
                return Ok(());
            };
            let name = name.as_bytes().to_vec();
            let f = int_at(&v, 1).max(0) as u32;
            with_engine(lua, |e| {
                let f = if (f as usize) < e.fonts.fonts.len() {
                    f
                } else {
                    0
                };
                let cs = e.hash.lookup_or_insert(&name);
                e.define(
                    global,
                    Loc::Cs(cs),
                    Val::Meaning(retex_engine::eqtb::Meaning::prim(Cmd::SetFont, f)),
                );
            })
        })?,
    )?;
    Ok(())
}

/// `tex.getlist(name)`.
fn get_list(lua: &Lua, name: &str) -> mlua::Result<Value> {
    use retex_engine::nodes::NodeRef;
    enum L {
        Node(NodeRef),
        Int(i32),
        None,
    }
    let r = with_engine(lua, |e| match name {
        "page_head" => {
            // An empty page list points back to its head.
            let p = e.nodes.next(e.page.page_head);
            L::Node(if p == e.page.page_head {
                NodeRef::NULL
            } else {
                p
            })
        }
        "contrib_head" => L::Node(e.nodes.next(e.page.contrib_head)),
        // The preamble of the alignment being built (luamml reads it).
        "align_head" => L::Node(e.align_preamble_list()),
        "page_disc" => L::Node(e.ts.disc_ptr[2]),
        "split_disc" => L::Node(e.ts.disc_ptr[3]),
        "adjust_head" => L::Node(e.nodes.next(e.ts.adjust_head)),
        "pre_adjust_head" => L::Node(e.nodes.next(e.ts.pre_adjust_head)),
        "best_page_break" => L::Node(e.page.best_break),
        "least_page_cost" => L::Int(e.page.least_cost),
        "best_size" => L::Int(e.page.best_size),
        _ => L::None,
    })?;
    Ok(match r {
        L::Node(p) if !p.is_null() => crate::nodelib::wrap(lua, p, false)?,
        L::Int(n) => Value::Integer(i64::from(n)),
        _ => Value::Nil,
    })
}

/// `tex.setlist(name, value)`: a node (or nil) for the lists, a number
/// for the others; anything else for a list is LuaTeX's fatal error.
fn set_list(lua: &Lua, name: &str, v: Value) -> mlua::Result<()> {
    use retex_engine::nodes::NodeRef;
    let is_list = matches!(
        name,
        "page_head" | "contrib_head" | "adjust_head" | "pre_adjust_head" | "best_page_break"
    );
    if is_list {
        let p = match &v {
            Value::Nil => NodeRef::NULL,
            Value::UserData(u) if u.is::<crate::nodelib::LNode>() => {
                NodeRef(u.borrow::<crate::nodelib::LNode>()?.0)
            }
            other => return Err(not_a_node(lua, other)),
        };
        return with_engine(lua, |e| {
            let head = match name {
                "page_head" => e.page.page_head,
                "contrib_head" => e.page.contrib_head,
                "adjust_head" => e.ts.adjust_head,
                "pre_adjust_head" => e.ts.pre_adjust_head,
                _ => {
                    e.page.best_break = p;
                    return;
                }
            };
            e.nodes.set_next(head, NodeRef::NULL);
            let tail = if p.is_null() {
                head
            } else {
                e.nodes.link(head, p);
                e.nodes.tail_of(p)
            };
            match name {
                "page_head" => e.page.page_tail = tail,
                "contrib_head" => {
                    if let Some(l) = e.nest.first_mut() {
                        l.tail = tail;
                    }
                }
                _ => {}
            }
        });
    }
    let n = match v {
        Value::Integer(n) => n as i32,
        Value::Number(x) => x.round() as i32,
        _ => return Ok(()),
    };
    with_engine(lua, |e| match name {
        "least_page_cost" => e.page.least_cost = n,
        "best_size" => e.page.best_size = n,
        _ => {}
    })
}
