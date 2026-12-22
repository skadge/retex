//! The `tex` library (LuaTeX manual §10.3).

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value, Variadic};
use retex_engine::Engine;
use retex_engine::cmd::Cmd;
use retex_engine::eqtb::{CodeKind, Loc, MU_GLUE_OFFSET, Val};
use retex_engine::glue::Glue;
use retex_engine::input::{CatMode, LuaItem, LuaLineKind};
use retex_engine::primitives_gen::Group;
use retex_engine::scan::REG_OFFSET;

use crate::{create_function_caller_errors, create_function_plain_errors, push_print, with_engine};

/// Installs `tex` into the globals.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let tex = lua.create_table()?;
    crate::nestlib::install(lua, &tex)?;

    tex.set(
        "enableprimitives",
        lua.create_function(|lua, (prefix, names): (mlua::String, Table)| {
            let prefix = prefix.as_bytes().to_vec();
            let mut list: Vec<Vec<u8>> = Vec::new();
            for v in names.sequence_values::<mlua::String>() {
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
    tex.set("setmath", create_function_plain_errors(lua, set_math)?)?;
    // Observed: runs the page builder, without `buildpage_filter`.
    tex.set(
        "triggerbuildpage",
        lua.create_function(|lua, ()| with_engine(lua, |e| e.build_page()))?,
    )?;
    tex.set("linebreak", create_function_plain_errors(lua, line_break)?)?;
    install_more(lua, &tex)?;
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

    // Registers.
    for (name, kind) in [
        ("count", Reg::Count),
        ("dimen", Reg::Dimen),
        ("skip", Reg::Skip),
        ("muskip", Reg::MuSkip),
        ("toks", Reg::Toks),
        ("attribute", Reg::Attr),
        ("box", Reg::Box),
    ] {
        tex.set(name, register_table(lua, kind)?)?;
        tex.set(
            format!("set{name}"),
            lua.create_function(move |lua, args: MultiValue| set_register(lua, kind, args))?,
        )?;
        tex.set(
            format!("get{name}"),
            lua.create_function(move |lua, k: Value| get_register(lua, kind, k))?,
        )?;
    }

    // Character code tables.
    for (name, kind) in [
        ("catcode", CodeT::Cat),
        ("lccode", CodeT::Code(CodeKind::Lc)),
        ("uccode", CodeT::Code(CodeKind::Uc)),
        ("sfcode", CodeT::Code(CodeKind::Sf)),
        ("mathcode", CodeT::Code(CodeKind::Math)),
        ("delcode", CodeT::Code(CodeKind::Del)),
    ] {
        tex.set(name, code_table(lua, kind, name)?)?;
        let set = format!("set{name}");
        tex.set(
            set.clone(),
            create_function_caller_errors(lua, move |lua, args: MultiValue| {
                set_code(lua, kind, &set, args)
            })?,
        )?;
        let get = format!("get{name}");
        tex.set(
            get.clone(),
            create_function_caller_errors(lua, move |lua, args: MultiValue| {
                get_code(lua, kind, &get, false, args)
            })?,
        )?;
        if matches!(kind, CodeT::Code(CodeKind::Math | CodeKind::Del)) {
            let gets = format!("get{name}s");
            tex.set(
                gets.clone(),
                create_function_caller_errors(lua, move |lua, args: MultiValue| {
                    get_code(lua, kind, &gets, true, args)
                })?,
            )?;
        }
    }

    // Parameters: tex.get, tex.set and tex.<name>.
    tex.set(
        "get",
        lua.create_function(|lua, (name, all): (Value, Option<bool>)| {
            // Observed: anything but a name comes back unchanged (babel's
            // French writes tex.get(tex.spaceskip)).
            let Value::String(name) = name else {
                return Ok(MultiValue::from_iter([name]));
            };
            // Observed: a name that is not a parameter comes back too.
            let unknown = Value::String(name.clone());
            get_param(lua, &name.to_str()?, all, unknown)
        })?,
    )?;
    tex.set(
        "set",
        lua.create_function(|lua, args: MultiValue| {
            let (global, rest) = split_global(args);
            let mut it = rest.into_iter();
            let name = match it.next() {
                Some(Value::String(s)) => s.to_str()?.to_owned(),
                _ => return Err(mlua::Error::runtime("tex.set: parameter name expected")),
            };
            let v = it.next().unwrap_or(Value::Nil);
            set_param(lua, global, &name, v)
        })?,
    )?;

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

/// Register kinds of the `tex.count` style tables.
#[derive(Clone, Copy)]
enum Reg {
    Count,
    Dimen,
    Skip,
    MuSkip,
    Toks,
    Attr,
    Box,
}

/// The error for a register number out of range, as LuaTeX words it
/// (observed): "incorrect count index", "incorrect index specification
/// for tex.getbox()".
fn bad_reg_index(kind: Reg, set: bool) -> mlua::Error {
    let what = if set { "set" } else { "get" };
    mlua::Error::runtime(match kind {
        Reg::Count => "incorrect count index".to_owned(),
        Reg::Dimen => "incorrect dimen index".to_owned(),
        Reg::Skip => "incorrect skip index".to_owned(),
        Reg::MuSkip => "incorrect muskip index".to_owned(),
        Reg::Attr => "incorrect attribute index".to_owned(),
        Reg::Toks => format!("incorrect index specification for tex.{what}toks()"),
        Reg::Box => format!("incorrect index specification for tex.{what}box()"),
    })
}

/// Resolves a register key: a number (0 to 65535) or the name of a
/// `\countdef`-like control sequence. `set`: for an assignment.
fn reg_index(lua: &Lua, kind: Reg, k: &Value, set: bool) -> mlua::Result<u32> {
    let number = |n: i64| {
        u32::try_from(n)
            .ok()
            .filter(|&n| (n as usize) < retex_engine::eqtb::NUM_REGISTERS)
            .ok_or_else(|| bad_reg_index(kind, set))
    };
    match k {
        Value::Integer(n) => number(*n),
        Value::Number(n) => number(*n as i64),
        Value::String(s) => {
            let name = s.as_bytes().to_vec();
            let r = with_engine(lua, |e| {
                let cs = e.hash.lookup(&name)?;
                let m = e.eqtb.meaning(cs);
                let ok = matches!(
                    (kind, m.cmd),
                    (Reg::Count, Cmd::AssignInt)
                        | (Reg::Dimen, Cmd::AssignDimen)
                        | (Reg::Skip, Cmd::AssignGlue)
                        | (Reg::MuSkip, Cmd::AssignMuGlue)
                        | (Reg::Toks, Cmd::AssignToks)
                        | (Reg::Attr, Cmd::AssignAttr)
                        | (Reg::Box, Cmd::CharGiven)
                );
                if !ok {
                    return None;
                }
                Some(if matches!(kind, Reg::Box) {
                    m.chr
                } else {
                    m.chr.checked_sub(REG_OFFSET)?
                })
            })?;
            // Observed: LuaTeX's message names the kind, not the key.
            r.ok_or_else(|| {
                let what = match kind {
                    Reg::Count => "count",
                    Reg::Dimen => "dimen",
                    Reg::Skip => "skip",
                    Reg::MuSkip => "muskip",
                    Reg::Toks => "toks",
                    Reg::Attr => "attribute",
                    Reg::Box => "box",
                };
                mlua::Error::runtime(format!("incorrect {what} name"))
            })
        }
        _ => Err(mlua::Error::runtime("register index expected")),
    }
}

/// The location of glue parameter `k` (`"spaceskip"`, or a math glue
/// parameter for `MuSkip`), if `k` names one.
fn glue_param_loc(k: &Value, kind: Reg) -> Option<Loc> {
    let Value::String(s) = k else {
        return None;
    };
    let p = retex_engine::primitives::lookup(&s.as_bytes())?;
    match (kind, p.cmd) {
        (Reg::Skip, Cmd::AssignGlue) => Some(Loc::GluePar(p.chr)),
        (Reg::MuSkip, Cmd::AssignMuGlue) => Some(Loc::GluePar(p.chr + MU_GLUE_OFFSET)),
        _ => None,
    }
}

fn reg_loc(kind: Reg, n: u32) -> Loc {
    match kind {
        Reg::Count => Loc::Count(n),
        Reg::Dimen => Loc::Dimen(n),
        Reg::Skip => Loc::Skip(n),
        Reg::MuSkip => Loc::MuSkip(n),
        Reg::Toks => Loc::Toks(n),
        Reg::Attr => Loc::Attr(n),
        Reg::Box => Loc::Box(n),
    }
}

/// The parameter a register key names, if it names one of the table's
/// kind: LuaTeX's `tex.dimen.hoffset` or `tex.count.tolerance` are
/// `\hoffset` and `\tolerance` (observed; marginalia reads
/// `tex.dimen['hoffset']`), by the name's meaning.
fn param_loc(lua: &Lua, kind: Reg, k: &Value) -> mlua::Result<Option<Loc>> {
    let Value::String(s) = k else {
        return Ok(None);
    };
    let name = s.as_bytes().to_vec();
    with_engine(lua, |e| {
        let cs = e.hash.lookup(&name)?;
        let m = e.eqtb.meaning(cs);
        if m.mac.is_some() || m.chr >= REG_OFFSET {
            return None;
        }
        match (kind, m.cmd) {
            (Reg::Count, Cmd::AssignInt) => Some(Loc::IntPar(m.chr)),
            (Reg::Dimen, Cmd::AssignDimen) => Some(Loc::DimenPar(m.chr)),
            (Reg::Skip, Cmd::AssignGlue) => Some(Loc::GluePar(m.chr)),
            (Reg::MuSkip, Cmd::AssignMuGlue) => Some(Loc::GluePar(m.chr + MU_GLUE_OFFSET)),
            _ => None,
        }
    })
}

/// Assigns the parameter at `loc`.
fn store_param(e: &mut Engine, global: bool, loc: Loc, val: Val) {
    e.define(global, loc, val);
    if let Loc::IntPar(i) = loc {
        e.int_param_changed(i);
    }
}

fn get_register(lua: &Lua, kind: Reg, k: Value) -> mlua::Result<Value> {
    let loc = match param_loc(lua, kind, &k)? {
        Some(loc) => loc,
        None => reg_loc(kind, reg_index(lua, kind, &k, false)?),
    };
    let v = with_engine(lua, |e| e.eqtb.get(loc))?;
    val_to_lua(lua, v)
}

fn val_to_lua(lua: &Lua, v: Val) -> mlua::Result<Value> {
    Ok(match v {
        Val::Int(i) => Value::Integer(i),
        Val::Glue(g) => glue_node(lua, g)?,
        Val::Toks(t) => {
            let s = with_engine(lua, |e| {
                e.print_to_string(|e| e.show_token_list(&t, 0, t.len(), i64::MAX))
            })?;
            Value::String(lua.create_string(&s)?)
        }
        // tex.box[n] is a node (userdata), as in LuaTeX.
        Val::Node(n) => {
            if n.is_null() {
                Value::Nil
            } else {
                Value::UserData(lua.create_userdata(crate::nodelib::LNode(n.0))?)
            }
        }
        _ => Value::Nil,
    })
}

/// A new `glue_spec` node, as LuaTeX gives glue values (observed).
fn glue_node(lua: &Lua, spec: Glue) -> mlua::Result<Value> {
    let n = with_engine(lua, |e| {
        e.nodes.alloc(
            retex_engine::nodes::id::GLUE_SPEC,
            0,
            retex_engine::nodes::NodeData::Glue {
                spec,
                leader: retex_engine::nodes::NodeRef::NULL,
            },
        )
    })?;
    val_to_lua(lua, Val::Node(n))
}

/// A glue value: a number (a fixed width), a table of glue fields or a
/// node with a glue specification. Other values are a fatal error, as in
/// LuaTeX.
fn lua_to_glue(lua: &Lua, v: &Value) -> mlua::Result<Glue> {
    Ok(match v {
        Value::Integer(n) => Glue::fixed(*n as i32),
        Value::Number(n) => Glue::fixed(*n as i32),
        Value::Table(t) => Glue {
            width: t.get("width").unwrap_or(0),
            stretch: t.get("stretch").unwrap_or(0),
            shrink: t.get("shrink").unwrap_or(0),
            stretch_order: t.get("stretch_order").unwrap_or(0),
            shrink_order: t.get("shrink_order").unwrap_or(0),
        },
        Value::UserData(u) if u.is::<crate::nodelib::LNode>() => {
            let p = retex_engine::nodes::NodeRef(u.borrow::<crate::nodelib::LNode>()?.0);
            with_engine(lua, |e| e.nodes.glue_spec(p))?
        }
        other => return Err(not_a_node(lua, other)),
    })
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

/// Splits an optional leading `"global"` argument off.
fn split_global(args: MultiValue) -> (bool, Vec<Value>) {
    let mut v: Vec<Value> = args.into_iter().collect();
    let global = matches!(v.first(), Some(Value::String(s)) if s.as_bytes() == b"global");
    if global {
        v.remove(0);
    }
    (global, v)
}

/// Splits the prefix off arguments that are more than `n`: whatever the
/// first is, `"global"` making the assignment global (observed:
/// `tex.setattribute(nil, n, v)`, as luatexja calls it, and
/// `tex.setcount("local", n, v)` are local assignments).
fn split_prefix(args: MultiValue, n: usize) -> (bool, Vec<Value>) {
    let mut v: Vec<Value> = args.into_iter().collect();
    if v.len() <= n {
        return (false, v);
    }
    let first = v.remove(0);
    (
        matches!(first, Value::String(s) if s.as_bytes() == b"global"),
        v,
    )
}

fn lua_to_val(lua: &Lua, kind: Reg, v: &Value) -> mlua::Result<Val> {
    Ok(match kind {
        Reg::Count | Reg::Dimen | Reg::Attr => Val::Int(match v {
            Value::Integer(n) => *n,
            Value::Number(n) => n.round() as i64,
            Value::String(s) if matches!(kind, Reg::Dimen) => {
                let s = s.to_str()?.to_owned();
                with_engine(lua, |e| e.dimen_from_string(&s))?
            }
            _ => {
                return Err(mlua::Error::runtime(match kind {
                    Reg::Count => "unsupported count value type",
                    Reg::Dimen => "unsupported dimen value type",
                    _ => "unsupported attribute value type",
                }));
            }
        }),
        // Observed: skip registers take only glue nodes (a number or a
        // table is fatal, unlike for glue parameters).
        Reg::Skip | Reg::MuSkip => match v {
            Value::UserData(u) if u.is::<crate::nodelib::LNode>() => {
                let p = retex_engine::nodes::NodeRef(u.borrow::<crate::nodelib::LNode>()?.0);
                let t = with_engine(lua, |e| e.nodes.id(p))?;
                if t != retex_engine::nodes::id::GLUE_SPEC {
                    return Err(mlua::Error::runtime("glue_spec expected"));
                }
                Val::Glue(lua_to_glue(lua, v)?)
            }
            other => return Err(not_a_node(lua, other)),
        },
        Reg::Toks => {
            let Value::String(s) = v else {
                return Err(mlua::Error::runtime("unsupported value type"));
            };
            let toks = retex_engine::the::str_toks(&s.as_bytes());
            Val::Toks(Rc::from(toks))
        }
        Reg::Box => Val::Node(lua_to_box(lua, v)?),
    })
}

/// A box register's new value: a list node, or void for `nil` and
/// booleans (observed). Other nodes are a Lua error and other values a
/// fatal error, as in LuaTeX.
fn lua_to_box(lua: &Lua, v: &Value) -> mlua::Result<retex_engine::nodes::NodeRef> {
    use retex_engine::nodes::{NodeRef, id};
    match v {
        Value::Nil | Value::Boolean(_) => Ok(NodeRef::NULL),
        Value::UserData(u) if u.is::<crate::nodelib::LNode>() => {
            let p = NodeRef(u.borrow::<crate::nodelib::LNode>()?.0);
            let t = with_engine(lua, |e| e.nodes.id(p))?;
            if matches!(t, id::HLIST | id::VLIST) {
                Ok(p)
            } else {
                Err(mlua::Error::runtime(format!(
                    "setbox: incompatible node type ({})",
                    crate::nodelib::type_name(t)
                )))
            }
        }
        other => Err(not_a_node(lua, other)),
    }
}

/// LuaTeX's fatal error for a value that should have been a node; ends
/// the run.
pub(crate) fn not_a_node(lua: &Lua, v: &Value) -> mlua::Error {
    // Lua's own type name: integers are numbers.
    let ty = match v {
        Value::Integer(_) => "number",
        _ => v.type_name(),
    };
    let msg = format!("lua <node> expected, not an object with type {ty}");
    match with_engine(lua, |e| e.luatex_fatal("node lib", &msg)) {
        Err(e) => e,
    }
}

fn set_register(lua: &Lua, kind: Reg, args: MultiValue) -> mlua::Result<()> {
    let (global, v) = split_prefix(args, 2);
    if v.len() < 2 {
        return Err(mlua::Error::runtime("register and value expected"));
    }
    let val = lua_to_val(lua, kind, &v[1])?;
    if let Some(loc) = param_loc(lua, kind, &v[0])? {
        return with_engine(lua, |e| store_param(e, global, loc, val));
    }
    let n = reg_index(lua, kind, &v[0], true)?;
    with_engine(lua, |e| store_register(e, global, kind, n, val))
}

/// Assigns a register; a box register frees its old box unless it is
/// saved for restoration, as \setbox does.
fn store_register(e: &mut Engine, global: bool, kind: Reg, n: u32, val: Val) {
    match (kind, val) {
        (Reg::Box, Val::Node(b)) => e.set_box_register(n, global, b),
        (_, val) => e.define(global, reg_loc(kind, n), val),
    }
}

fn register_table(lua: &Lua, kind: Reg) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let mt = lua.create_table()?;
    mt.set(
        "__index",
        lua.create_function(move |lua, (_t, k): (Table, Value)| get_register(lua, kind, k))?,
    )?;
    mt.set(
        "__newindex",
        lua.create_function(move |lua, (_t, k, v): (Table, Value, Value)| {
            let val = lua_to_val(lua, kind, &v)?;
            if let Some(loc) = param_loc(lua, kind, &k)? {
                return with_engine(lua, |e| store_param(e, false, loc, val));
            }
            let n = reg_index(lua, kind, &k, true)?;
            with_engine(lua, |e| store_register(e, false, kind, n, val))
        })?,
    )?;
    t.set_metatable(Some(mt))?;
    Ok(t)
}

/// Character code tables.
#[derive(Clone, Copy)]
enum CodeT {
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

fn lua_int(v: &Value) -> i64 {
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
fn get_code(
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

fn set_code(lua: &Lua, kind: CodeT, name: &str, args: MultiValue) -> mlua::Result<()> {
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

fn code_table(lua: &Lua, kind: CodeT, name: &'static str) -> mlua::Result<Table> {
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

/// Reads a parameter by primitive name.
/// `all`: for glue, `Some(true)` gives the five fields, `Some(false)` the
/// width (observed), `None` the glue.
fn get_param(lua: &Lua, name: &str, all: Option<bool>, unknown: Value) -> mlua::Result<MultiValue> {
    // Read-only engine information.
    let fixed: Option<Value> = match name {
        "luatexversion" => Some(Value::Integer(
            with_engine(lua, |e| e.luatex_version).unwrap_or(122).into(),
        )),
        "luatexrevision" => Some(Value::String(lua.create_string("0")?)),
        "eTeXversion" => Some(Value::Integer(2)),
        "eTeXminorversion" => Some(Value::Integer(
            with_engine(lua, |e| e.etex_minor_version())?.into(),
        )),
        "eTeXrevision" | "eTeXVersion" => {
            let minor = with_engine(lua, |e| e.etex_minor_version())?;
            let major = if name == "eTeXVersion" { "2" } else { "" };
            Some(Value::String(
                lua.create_string(format!("{major}.{minor}"))?,
            ))
        }
        "luatexbanner" => {
            let b = with_engine(lua, |e| e.luatex_banner())?;
            Some(Value::String(lua.create_string(&b)?))
        }
        "mathstyle" => {
            let s = with_engine(lua, |e| e.cur_math_style())?;
            Some(Value::String(lua.create_string(s.to_string())?))
        }
        "nolocaldirs" | "nolocalwhatsits" => Some(Value::Integer(0)),
        // The primitives that read an argument give these whatever the
        // current font is (observed); all but \fontid are functions in
        // `tex`, so that only `tex.get` comes here for them.
        "fontid" => Some(Value::String(lua.create_string("-1")?)),
        "fontname" => Some(Value::String(lua.create_string("nullfont")?)),
        "number" | "uniformdeviate" => Some(Value::String(lua.create_string("0")?)),
        "romannumeral" => Some(Value::String(lua.create_string("")?)),
        "inputlineno" => Some(Value::Integer(with_engine(lua, |e| e.input.line())?.into())),
        "currentgrouplevel" => Some(Value::Integer(with_engine(lua, |e| {
            i64::from(e.save.cur_level) - 1
        })?)),
        "currentgrouptype" => Some(Value::Integer(with_engine(lua, |e| {
            e.save.cur_group as i64
        })?)),
        "jobname" => {
            let j = with_engine(lua, |e| e.shown_job_name())?;
            Some(Value::String(lua.create_string(&j)?))
        }
        "randomseed" => Some(Value::Integer(with_engine(lua, |e| e.random_seed)?.into())),
        // Reading the field draws a normal deviate, as a string (like
        // expanding the primitive).
        "normaldeviate" => {
            let v = with_engine(lua, |e| e.randoms.norm_rand())?;
            Some(Value::String(lua.create_string(v.to_string())?))
        }
        "formatname" => {
            let f = with_engine(lua, |e| e.format_name.clone())?;
            Some(Value::String(lua.create_string(&f)?))
        }
        // The lines of \parshape, {indent, length} each; nil without one
        // (observed).
        "parshape" => {
            let shape = with_engine(lua, |e| e.eqtb.par_shape.val.clone())?;
            match shape {
                Some(s) if !s.is_empty() => {
                    let t = lua.create_table()?;
                    for (i, line) in s.chunks(2).enumerate() {
                        let pair =
                            lua.create_sequence_from([i64::from(line[0]), i64::from(line[1])])?;
                        t.raw_set(i + 1, pair)?;
                    }
                    Some(Value::Table(t))
                }
                _ => Some(Value::Nil),
            }
        }
        _ => None,
    };
    if let Some(v) = fixed {
        return Ok(MultiValue::from_iter([v]));
    }
    let Some(p) = retex_engine::primitives::lookup(name.as_bytes()) else {
        return Ok(MultiValue::from_iter([unknown]));
    };
    let v = with_engine(lua, |e| match p.cmd {
        Cmd::AssignInt => Some(Val::Int(e.eqtb.int(p.chr).into())),
        Cmd::AssignDimen => Some(Val::Int(e.eqtb.dimen(p.chr).into())),
        Cmd::AssignGlue => Some(Val::Glue(e.eqtb.glue(p.chr))),
        Cmd::AssignMuGlue => Some(Val::Glue(e.eqtb.glue(p.chr + MU_GLUE_OFFSET))),
        Cmd::AssignToks => Some(Val::Toks(e.eqtb.toks_param(p.chr).clone())),
        Cmd::AssignDirection => Some(Val::Int(e.dir_param(p.chr).into())),
        Cmd::SetPageDimen => Some(Val::Int(e.page_so_far_value(p.chr).into())),
        Cmd::LastItem => e.last_item_value(p.chr),
        // Observed: readable in any mode, without an error.
        Cmd::SetAux => {
            let l = e.cur_list();
            Some(Val::Int(
                if p.chr == retex_engine::scan::SET_AUX_PREV_DEPTH {
                    l.prev_depth
                } else {
                    l.space_factor
                }
                .into(),
            ))
        }
        Cmd::SetPrevGraf => Some(Val::Int(e.fetch_prev_graf().into())),
        Cmd::SetPageInt => Some(Val::Int(
            match p.chr {
                0 => e.dead_cycles,
                1 => e.insert_penalties,
                _ => e.err.interaction as i32,
            }
            .into(),
        )),
        _ => None,
    })?;
    // tex.textdir and the like: the direction's name (observed).
    if p.cmd == Cmd::AssignDir {
        let d = with_engine(lua, |e| e.dir_param(p.chr))?;
        let name = retex_engine::showbox::DIR_NAMES[d.rem_euclid(4) as usize];
        return Ok(MultiValue::from_iter([Value::String(
            lua.create_string(name)?,
        )]));
    }
    let Some(v) = v else {
        return Ok(MultiValue::from_iter([Value::Nil]));
    };
    if let (Val::Glue(g), Some(false)) = (&v, all) {
        return Ok(MultiValue::from_iter([Value::Integer(g.width.into())]));
    }
    if let Val::Glue(g) = &v
        && all == Some(true)
    {
        return Ok(MultiValue::from_iter([
            Value::Integer(g.width.into()),
            Value::Integer(g.stretch.into()),
            Value::Integer(g.shrink.into()),
            Value::Integer(g.stretch_order.into()),
            Value::Integer(g.shrink_order.into()),
        ]));
    }
    Ok(MultiValue::from_iter([val_to_lua(lua, v)?]))
}

/// Sets a parameter by primitive name.
fn set_param(lua: &Lua, global: bool, name: &str, v: Value) -> mlua::Result<()> {
    // Observed: LuaTeX ignores names that are not parameters (also
    // \countdef-style register names).
    let Some(p) = retex_engine::primitives::lookup(name.as_bytes()) else {
        return Ok(());
    };
    let int = |v: &Value| match v {
        Value::Integer(n) => *n,
        Value::Number(n) => n.round() as i64,
        Value::Boolean(b) => i64::from(*b),
        _ => 0,
    };
    // Directions: a number or a name (tex.textdir = "TRT").
    if matches!(p.cmd, Cmd::AssignDir | Cmd::AssignDirection) {
        let d = match &v {
            Value::String(s) => retex_engine::showbox::DIR_NAMES
                .iter()
                .position(|n| n.as_bytes() == s.as_bytes().as_ref())
                .unwrap_or(0) as i32,
            other => int(other).clamp(0, 3) as i32,
        };
        return with_engine(lua, |e| {
            let prev = e.dir_param(p.chr);
            e.assign_dir_param(global, p.chr, d);
            if p.chr == retex_engine::primitives_gen::assign_dir::TEXTDIR {
                e.text_dir_assigned(d, prev);
            }
        });
    }
    let (loc, val) = match p.cmd {
        Cmd::AssignInt => (Loc::IntPar(p.chr), Val::Int(int(&v))),
        Cmd::AssignDimen => {
            let d = match &v {
                Value::String(s) => {
                    let s = s.to_str()?.to_owned();
                    with_engine(lua, |e| e.dimen_from_string(&s))?
                }
                other => int(other),
            };
            (Loc::DimenPar(p.chr), Val::Int(d))
        }
        Cmd::AssignGlue => (Loc::GluePar(p.chr), Val::Glue(lua_to_glue(lua, &v)?)),
        Cmd::AssignMuGlue => (
            Loc::GluePar(p.chr + MU_GLUE_OFFSET),
            Val::Glue(lua_to_glue(lua, &v)?),
        ),
        Cmd::AssignToks => (Loc::ToksPar(p.chr), lua_to_val(lua, Reg::Toks, &v)?),
        _ => {
            return Err(mlua::Error::runtime(format!(
                "tex.set: '{name}' is not a parameter"
            )));
        }
    };
    with_engine(lua, |e| {
        e.define(global, loc, val);
        if let Loc::IntPar(i) = loc {
            e.int_param_changed(i);
        }
    })
}

/// LuaTeX's math style names, by style number.
pub(crate) const MATH_STYLE_NAMES: [&str; 8] = [
    "display",
    "crampeddisplay",
    "text",
    "crampedtext",
    "script",
    "crampedscript",
    "scriptscript",
    "crampedscriptscript",
];

/// `tex.linebreak(head, params)`: breaks a paragraph list into lines
/// (LuaTeX manual, "linebreak"). Parameters missing from `params` have
/// their current values.
fn line_break(lua: &Lua, args: MultiValue) -> mlua::Result<(Value, Table)> {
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

/// The numbers of math parameter `name` (`\Umath<name>`) and style
/// `style`, for function `f`, which names itself in the errors.
fn math_param(f: &str, name: &str, style: &Value) -> mlua::Result<(u32, u32)> {
    let param = format!("Umath{name}");
    let p = retex_engine::primitives_gen::PRIMITIVES
        .iter()
        .find(|p| p.cmd == Cmd::SetMathParam && p.name == param)
        .map(|p| p.chr)
        .ok_or_else(|| {
            mlua::Error::runtime(format!(
                "bad argument #1 to '{f}' (invalid option '{name}')"
            ))
        })?;
    let option = match style {
        Value::String(s) => s.to_str()?.to_string(),
        other => lua_int(other).to_string(),
    };
    let s = MATH_STYLE_NAMES
        .iter()
        .position(|n| matches!(style, Value::String(_)) && *n == option)
        .ok_or_else(|| {
            mlua::Error::runtime(format!(
                "bad argument #2 to '{f}' (invalid option '{option}')"
            ))
        })?;
    Ok((p, s as u32))
}

/// `tex.setmath(["global",] name, style, value)`: sets `\Umath<name>` in
/// style `style`. A spacing parameter takes a `glue_spec` node (observed),
/// or the numbers `tex.getmath` gives: width, stretch, shrink and their
/// orders. Without a value nothing happens (observed).
fn set_math(lua: &Lua, args: MultiValue) -> mlua::Result<()> {
    let (global, v) = split_global(args);
    let [Value::String(name), style, value, more @ ..] = v.as_slice() else {
        return Ok(());
    };
    let (p, s) = math_param("tex.setmath", &name.to_str()?, style)?;
    let int = |v: &Value| match v {
        Value::Integer(n) => Ok(*n as i32),
        Value::Number(x) => Ok(x.round() as i32),
        _ => Err(mlua::Error::runtime("argument must be a number")),
    };
    if retex_engine::codes::math_param_is_glue(p) {
        let mut g = match value {
            Value::Integer(_) | Value::Number(_) => Glue::fixed(int(value)?),
            node => lua_to_glue(lua, node)?,
        };
        if !more.is_empty() {
            let at = |i: usize| more.get(i).map_or(Ok(0), int);
            (g.stretch, g.shrink) = (at(0)?, at(1)?);
            g.stretch_order = at(2)?.clamp(0, 4) as u8;
            g.shrink_order = at(3)?.clamp(0, 4) as u8;
        }
        return with_engine(lua, |e| {
            let v = e.store_math_param_glue(g);
            e.define_math_param(global, p, s, v);
        });
    }
    let v = int(value)?;
    // Observed: \globaldefs does not make the assignment global.
    with_engine(lua, |e| e.define_math_param(global, p, s, v))
}

/// `tex.getmath(name, style)`: the value of `\Umath<name>` in style
/// `style` (a style name), as `\the` reads it; an unset spacing glue
/// gives `nil`.
fn get_math(lua: &Lua, (name, style): (String, Value)) -> mlua::Result<MultiValue> {
    let (m, s) = math_param("getmath", &name, &style)?;
    let (v, g) = with_engine(lua, |e| {
        let v = e.math_param_value(m, s);
        (v, e.math_param_glue(v))
    })?;
    if retex_engine::codes::math_param_is_glue(m) {
        if v == retex_engine::codes::UNDEFINED_MATH_PARAM {
            return Ok(MultiValue::from_iter([Value::Nil]));
        }
        return Ok(MultiValue::from_iter([
            Value::Integer(g.width.into()),
            Value::Integer(g.stretch.into()),
            Value::Integer(g.shrink.into()),
            mlua::IntoLua::into_lua(g.stretch_order, lua)?,
            mlua::IntoLua::into_lua(g.shrink_order, lua)?,
        ]));
    }
    Ok(MultiValue::from_iter([Value::Integer(v.into())]))
}

/// Functions of the `tex` library that were missing (each compared with
/// luatex): register glue, register tests, conversions, font names, the
/// page lists, marks, `tex.splitbox` and `tex.definefont`.
fn install_more(lua: &Lua, tex: &Table) -> mlua::Result<()> {
    use retex_engine::nodes::NodeRef;
    let int_at = |v: &[Value], i: usize| -> i32 {
        match v.get(i) {
            Some(Value::Integer(n)) => *n as i32,
            Some(Value::Number(x)) => x.round() as i32,
            _ => 0,
        }
    };
    // tex.setglue([global,] n, width, stretch, shrink, stretch_order,
    // shrink_order): missing values are 0. tex.getglue(n) gives them back.
    for (set, get, kind) in [
        ("setglue", "getglue", Reg::Skip),
        ("setmuglue", "getmuglue", Reg::MuSkip),
    ] {
        tex.set(
            set,
            lua.create_function(move |lua, args: MultiValue| {
                let (global, v) = split_global(args);
                let Some(k) = v.first() else {
                    return Err(mlua::Error::runtime("register index expected"));
                };
                let g = Glue {
                    width: int_at(&v, 1),
                    stretch: int_at(&v, 2),
                    shrink: int_at(&v, 3),
                    stretch_order: int_at(&v, 4).clamp(0, 4) as u8,
                    shrink_order: int_at(&v, 5).clamp(0, 4) as u8,
                };
                // Glue parameters by name too (`tex.setglue("spaceskip",
                // …)`, observed).
                if let Some(loc) = glue_param_loc(k, kind) {
                    return with_engine(lua, |e| e.define(global, loc, Val::Glue(g)));
                }
                let n = reg_index(lua, kind, k, true)?;
                with_engine(lua, |e| e.define(global, reg_loc(kind, n), Val::Glue(g)))
            })?,
        )?;
        tex.set(
            get,
            lua.create_function(move |lua, k: Value| {
                let loc = match glue_param_loc(&k, kind) {
                    Some(loc) => loc,
                    None => reg_loc(kind, reg_index(lua, kind, &k, false)?),
                };
                let g = match with_engine(lua, |e| e.eqtb.get(loc))? {
                    Val::Glue(g) => g,
                    _ => Glue::ZERO,
                };
                Ok((
                    g.width,
                    g.stretch,
                    g.shrink,
                    i64::from(g.stretch_order),
                    i64::from(g.shrink_order),
                ))
            })?,
        )?;
    }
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
            lua.create_function(move |lua, v: Option<Value>| {
                let is_box = cmd == Cmd::CharGiven;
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
                    None | Some(Value::Nil) => return Ok(Value::Boolean(false)),
                    _ if is_box => return Ok(Value::Boolean(false)),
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
