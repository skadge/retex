//! The registers of TeX (`tex.count`, `tex.box`...) and the values they hold.

use std::rc::Rc;

use super::codes::{CodeT, code_table, get_code, set_code};
use super::int_at;
use super::params::{get_param, set_param};
use crate::{create_function_caller_errors, with_engine};
use mlua::{Lua, MultiValue, Table, Value};
use retex_engine::Engine;
use retex_engine::cmd::Cmd;
use retex_engine::eqtb::{CodeKind, Loc, MU_GLUE_OFFSET, Val};
use retex_engine::glue::Glue;
use retex_engine::scan::REG_OFFSET;

/// Registers, character code tables and parameters.
pub(super) fn install_registers(lua: &Lua, tex: &Table) -> mlua::Result<()> {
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
    Ok(())
}

/// Register kinds of the `tex.count` style tables.
#[derive(Clone, Copy)]
pub(super) enum Reg {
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
pub(super) fn reg_index(lua: &Lua, kind: Reg, k: &Value, set: bool) -> mlua::Result<u32> {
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

pub(super) fn val_to_lua(lua: &Lua, v: Val) -> mlua::Result<Value> {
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
pub(super) fn glue_node(lua: &Lua, spec: Glue) -> mlua::Result<Value> {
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
pub(super) fn lua_to_glue(lua: &Lua, v: &Value) -> mlua::Result<Glue> {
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

/// Splits an optional leading `"global"` argument off.
pub(super) fn split_global(args: MultiValue) -> (bool, Vec<Value>) {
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
pub(super) fn split_prefix(args: MultiValue, n: usize) -> (bool, Vec<Value>) {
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

pub(super) fn lua_to_val(lua: &Lua, kind: Reg, v: &Value) -> mlua::Result<Val> {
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

/// The glue registers by their components.
pub(super) fn install_glue_registers(lua: &Lua, tex: &Table) -> mlua::Result<()> {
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
    Ok(())
}
