//! The parameters by name (`tex.get`, `tex.set`), those of math included.

use super::codes::lua_int;
use super::registers::{Reg, lua_to_glue, lua_to_val, split_global, val_to_lua};
use crate::with_engine;
use mlua::{Lua, MultiValue, Value};
use retex_engine::cmd::Cmd;
use retex_engine::eqtb::{Loc, MU_GLUE_OFFSET, Val};
use retex_engine::glue::Glue;

/// Reads a parameter by primitive name.
/// `all`: for glue, `Some(true)` gives the five fields, `Some(false)` the
/// width (observed), `None` the glue.
pub(super) fn get_param(
    lua: &Lua,
    name: &str,
    all: Option<bool>,
    unknown: Value,
) -> mlua::Result<MultiValue> {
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
pub(super) fn set_param(lua: &Lua, global: bool, name: &str, v: Value) -> mlua::Result<()> {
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
pub(super) fn set_math(lua: &Lua, args: MultiValue) -> mlua::Result<()> {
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
pub(super) fn get_math(lua: &Lua, (name, style): (String, Value)) -> mlua::Result<MultiValue> {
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
