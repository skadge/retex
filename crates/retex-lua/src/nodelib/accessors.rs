//! The accessors by field (`getnext`, `setwhd`...), mostly of `node.direct`.

use super::fields::{get_field_impl, set_field};
use super::library::list_iterator;
use super::{LAttr, attr_value, int, set_attr_value, to_ref, wrap};
use crate::with_engine;
use mlua::{Lua, MultiValue, Table, Value};
use retex_engine::Engine;
use retex_engine::nodes::{NodeData, NodeRef, id};

/// Creates `name` in `t`.
pub(super) fn set_fn<A, R, F>(lua: &Lua, t: &Table, name: &str, f: F) -> mlua::Result<()>
where
    A: mlua::FromLuaMulti,
    R: mlua::IntoLuaMulti,
    F: Fn(&Lua, A) -> mlua::Result<R> + 'static,
{
    t.set(name, lua.create_function(f)?)
}

/// [`set_fn`] for a function whose errors start with the caller's
/// position (`[\directlua]:1: ...`), as LuaTeX's.
fn set_fn_caller_errors<A, R, F>(lua: &Lua, t: &Table, name: &str, f: F) -> mlua::Result<()>
where
    A: mlua::FromLuaMulti,
    R: mlua::IntoLuaMulti,
    F: Fn(&Lua, A) -> mlua::Result<R> + 'static,
{
    t.set(name, crate::create_function_caller_errors(lua, f)?)
}

/// The glyph's character, font and subtype, if `p` is a glyph.
fn glyph_of(e: &Engine, p: NodeRef) -> Option<(u32, u32, u16)> {
    match &e.nodes.get(p).data {
        NodeData::Glyph(g) => Some((g.chr, g.font, e.nodes.get(p).subtype)),
        _ => None,
    }
}

/// The field `getdata` and `setdata` access: a user_defined whatsit's
/// value (observed; its `data` field is nil), else `key`.
fn data_key(lua: &Lua, p: NodeRef, key: &'static str) -> mlua::Result<&'static str> {
    if key != "data" {
        return Ok(key);
    }
    with_engine(lua, |e| match &e.nodes.get(p).data {
        NodeData::Whatsit(w)
            if matches!(&**w, retex_engine::nodes::Whatsit::UserDefined { .. }) =>
        {
            "value"
        }
        _ => key,
    })
}

/// The `get…`/`set…` accessors and helpers of LuaTeX's `node.direct`
/// (most are also in `node`), LuaTeX manual §10.6.
pub(super) fn install_accessors(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    install_plain_accessors(lua, t, direct)?;
    install_links(lua, t, direct)?;
    install_dimensions(lua, t, direct)?;
    install_characters(lua, t, direct)?;
    install_searches(lua, t, direct)?;
    install_boxes(lua, t, direct)?;
    Ok(())
}

/// A getter and a setter for each field that is a plain value.
fn install_plain_accessors(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    // Plain field accessors.
    for (name, key) in [
        ("data", "data"),
        ("lang", "lang"),
        ("fam", "fam"),
        ("sub", "sub"),
        ("sup", "sup"),
        ("nucleus", "nucleus"),
        ("shift", "shift"),
        ("dir", "dir"),
        ("direction", "direction"),
        ("components", "components"),
        ("expansion", "expansion_factor"),
    ] {
        set_fn(
            lua,
            t,
            &format!("get{name}"),
            move |lua, v: Value| match to_ref(&v) {
                Some(p) => get_field_impl(lua, p, data_key(lua, p, key)?, direct),
                None => Ok(Value::Nil),
            },
        )?;
        set_fn(
            lua,
            t,
            &format!("set{name}"),
            move |lua, (v, x): (Value, Value)| match to_ref(&v) {
                Some(p) => set_field(lua, p, data_key(lua, p, key)?, x),
                None => Ok(()),
            },
        )?;
    }
    if direct {
        // SyncTeX fields: those of glyphs, kerns, glue, math nodes, boxes
        // and rules (others have none: nil). Zeros are ignored when
        // setting (observed).
        fn has_sync(id: u8) -> bool {
            matches!(
                id,
                id::GLYPH | id::KERN | id::GLUE | id::MATH | id::HLIST | id::VLIST | id::RULE
            )
        }
        set_fn(lua, t, "get_synctex_fields", |lua, v: Value| {
            let Some(p) = to_ref(&v) else {
                return Ok(MultiValue::new());
            };
            let f = with_engine(lua, |e| {
                has_sync(e.nodes.id(p)).then(|| e.nodes.sync_fields(p))
            })?;
            Ok(match f {
                Some((tag, line)) => MultiValue::from_iter([
                    Value::Integer(i64::from(tag)),
                    Value::Integer(i64::from(line)),
                ]),
                None => MultiValue::new(),
            })
        })?;
        set_fn(
            lua,
            t,
            "set_synctex_fields",
            |lua, (v, tag, line): (Value, Option<i64>, Option<i64>)| {
                let Some(p) = to_ref(&v) else {
                    return Ok(());
                };
                with_engine(lua, |e| {
                    if !has_sync(e.nodes.id(p)) {
                        return;
                    }
                    let (mut t0, mut l0) = e.nodes.sync_fields(p);
                    if let Some(t) = tag.filter(|&t| t > 0) {
                        t0 = t as u32;
                    }
                    if let Some(l) = line.filter(|&l| l > 0) {
                        l0 = l as i32;
                    }
                    e.nodes.set_sync_fields(p, (t0, l0));
                })
            },
        )?;
    }
    Ok(())
}

/// The attribute list, and the neighbours of a node.
fn install_links(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    set_fn(lua, t, "current_attr", |lua, ()| {
        match with_engine(lua, |e| e.cur_attr())? {
            Some(a) => Ok(Value::UserData(lua.create_userdata(LAttr(a))?)),
            None => Ok(Value::Nil),
        }
    })?;
    set_fn(lua, t, "getattributelist", |lua, v: Value| {
        match to_ref(&v) {
            Some(p) => attr_value(lua, p),
            None => Ok(Value::Nil),
        }
    })?;
    set_fn(
        lua,
        t,
        "setattributelist",
        |lua, (v, a): (Value, Value)| match to_ref(&v) {
            Some(p) => set_attr_value(lua, p, &a),
            None => Ok(()),
        },
    )?;
    set_fn(lua, t, "getboth", move |lua, v: Value| {
        let Some(p) = to_ref(&v) else {
            return Ok((Value::Nil, Value::Nil));
        };
        let (pv, nx) = with_engine(lua, |e| (e.nodes.get(p).prev, e.nodes.next(p)))?;
        Ok((wrap(lua, pv, direct)?, wrap(lua, nx, direct)?))
    })?;
    set_fn(
        lua,
        t,
        "setboth",
        |lua, (v, a, b): (Value, Value, Value)| {
            if let Some(p) = to_ref(&v) {
                let a = to_ref(&a).unwrap_or(NodeRef::NULL);
                let b = to_ref(&b).unwrap_or(NodeRef::NULL);
                with_engine(lua, |e| {
                    let n = e.nodes.get_mut(p);
                    n.prev = a;
                    n.next = b;
                })?;
            }
            Ok(())
        },
    )?;
    set_fn(lua, t, "setlink", move |lua, args: MultiValue| {
        let refs: Vec<NodeRef> = args.iter().filter_map(to_ref).collect();
        with_engine(lua, |e| {
            for w in refs.windows(2) {
                e.nodes.link(w[0], w[1]);
            }
        })?;
        match refs.first() {
            Some(p) => wrap(lua, *p, direct),
            None => Ok(Value::Nil),
        }
    })?;
    set_fn(lua, t, "setsplit", |lua, (a, b): (Value, Value)| {
        let (a, b) = (to_ref(&a), to_ref(&b));
        with_engine(lua, |e| {
            if let Some(a) = a {
                e.nodes.get_mut(a).next = NodeRef::NULL;
            }
            if let Some(b) = b {
                e.nodes.get_mut(b).prev = NodeRef::NULL;
            }
        })
    })?;
    Ok(())
}

/// The dimensions of a node, its discretionary lists, glue and offsets.
fn install_dimensions(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    set_fn(
        lua,
        t,
        "getwhd",
        move |lua, (v, ex): (Value, Option<bool>)| {
            let Some(p) = to_ref(&v) else {
                return Ok(MultiValue::new());
            };
            let mut out = Vec::new();
            for k in ["width", "height", "depth"] {
                out.push(get_field_impl(lua, p, k, direct)?);
            }
            if ex == Some(true) {
                out.push(get_field_impl(lua, p, "expansion_factor", direct)?);
            }
            Ok(MultiValue::from_iter(out))
        },
    )?;
    set_fn(
        lua,
        t,
        "setwhd",
        |lua, (v, w, h, d): (Value, Value, Value, Value)| {
            if let Some(p) = to_ref(&v) {
                for (k, x) in [("width", w), ("height", h), ("depth", d)] {
                    if !x.is_nil() {
                        set_field(lua, p, k, x)?;
                    }
                }
            }
            Ok(())
        },
    )?;
    set_fn(
        lua,
        t,
        "getdisc",
        move |lua, (v, tails): (Value, Option<bool>)| {
            let Some(p) = to_ref(&v) else {
                return Ok(MultiValue::new());
            };
            let lists = with_engine(lua, |e| match &e.nodes.get(p).data {
                NodeData::Disc {
                    pre, post, replace, ..
                } => {
                    let l = [*pre, *post, *replace];
                    let t = l.map(|h| if h.is_null() { h } else { e.nodes.tail_of(h) });
                    Some((l, t))
                }
                _ => None,
            })?;
            let Some((l, tl)) = lists else {
                return Ok(MultiValue::new());
            };
            let mut out = Vec::new();
            for h in l {
                out.push(wrap(lua, h, direct)?);
            }
            if tails == Some(true) {
                for h in tl {
                    out.push(wrap(lua, h, direct)?);
                }
            }
            Ok(MultiValue::from_iter(out))
        },
    )?;
    set_fn(lua, t, "setdisc", |lua, args: MultiValue| {
        let v: Vec<Value> = args.into_iter().collect();
        let Some(p) = v.first().and_then(to_ref) else {
            return Ok(());
        };
        let get = |i: usize| v.get(i).and_then(to_ref).unwrap_or(NodeRef::NULL);
        let (pre, post, rep) = (get(1), get(2), get(3));
        let sub = v.get(4).filter(|x| !x.is_nil()).map(int);
        let pen = v.get(5).filter(|x| !x.is_nil()).map(int);
        with_engine(lua, |e| {
            if e.nodes.id(p) != id::DISC {
                return;
            }
            e.nodes.set_disc_lists(p, (pre, post, rep));
            if let Some(s) = sub {
                e.nodes.get_mut(p).subtype = s as u16;
            }
            if let (Some(x), NodeData::Disc { penalty, .. }) = (pen, &mut e.nodes.get_mut(p).data) {
                *penalty = x as i32;
            }
        })
    })?;
    set_fn(lua, t, "getglue", |lua, (v, all): (Value, Value)| {
        let Some(p) = to_ref(&v) else {
            return Ok(MultiValue::new());
        };
        let vals: Vec<Value> = with_engine(lua, |e| match &e.nodes.get(p).data {
            NodeData::Glue { spec: g, .. } | NodeData::Math { glue: g, .. } => vec![
                Value::Integer(g.width.into()),
                Value::Integer(g.stretch.into()),
                Value::Integer(g.shrink.into()),
                Value::Integer(g.stretch_order.into()),
                Value::Integer(g.shrink_order.into()),
            ],
            // Observed order for boxes: set, order, sign.
            NodeData::Box(b) => vec![
                Value::Number(b.glue_set),
                Value::Integer(b.glue_order.into()),
                Value::Integer(b.glue_sign.into()),
            ],
            _ => Vec::new(),
        })?;
        // Observed: the width alone if the second argument is false.
        let count = if matches!(all, Value::Boolean(false)) {
            1
        } else {
            5
        };
        Ok(MultiValue::from_iter(vals.into_iter().take(count)))
    })?;
    set_fn(lua, t, "setglue", |lua, args: MultiValue| {
        let v: Vec<Value> = args.into_iter().collect();
        let Some(p) = v.first().and_then(to_ref) else {
            return Ok(());
        };
        let n = |i: usize| v.get(i).map(int).unwrap_or(0);
        with_engine(lua, |e| {
            let g = match &mut e.nodes.get_mut(p).data {
                NodeData::Glue { spec, .. } => spec,
                NodeData::Math { glue, .. } => glue,
                _ => return,
            };
            g.width = n(1) as i32;
            g.stretch = n(2) as i32;
            g.shrink = n(3) as i32;
            g.stretch_order = n(4) as u8;
            g.shrink_order = n(5) as u8;
        })
    })?;
    set_fn(lua, t, "is_zero_glue", |lua, v: Value| {
        let Some(p) = to_ref(&v) else {
            return Ok(false);
        };
        with_engine(lua, |e| match &e.nodes.get(p).data {
            NodeData::Glue { spec: g, .. } | NodeData::Math { glue: g, .. } => {
                g.width == 0 && g.stretch == 0 && g.shrink == 0
            }
            _ => true,
        })
    })?;
    set_fn(lua, t, "getoffsets", |lua, v: Value| {
        let Some(p) = to_ref(&v) else {
            return Ok((Value::Nil, Value::Nil));
        };
        with_engine(lua, |e| match &e.nodes.get(p).data {
            NodeData::Glyph(g) => (
                Value::Integer(g.xoffset.into()),
                Value::Integer(g.yoffset.into()),
            ),
            _ => (Value::Nil, Value::Nil),
        })
    })?;
    set_fn(
        lua,
        t,
        "setoffsets",
        |lua, (v, x, y): (Value, Value, Value)| {
            if let Some(p) = to_ref(&v) {
                if !x.is_nil() {
                    set_field(lua, p, "xoffset", x)?;
                }
                if !y.is_nil() {
                    set_field(lua, p, "yoffset", y)?;
                }
            }
            Ok(())
        },
    )?;
    Ok(())
}

/// Finding characters and glyphs.
fn install_characters(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    // is_char: the character of an unprocessed glyph (subtype below 256),
    // false for other glyphs or another font, nil for other nodes.
    set_fn(lua, t, "is_char", |lua, (v, f): (Value, Option<i64>)| {
        let Some(p) = to_ref(&v) else {
            return Ok(Value::Nil);
        };
        Ok(match with_engine(lua, |e| glyph_of(e, p))? {
            Some((c, font, sub)) if sub < 256 && f.is_none_or(|f| f == i64::from(font)) => {
                Value::Integer(c.into())
            }
            Some(_) => Value::Boolean(false),
            None => Value::Nil,
        })
    })?;
    set_fn(lua, t, "is_glyph", |lua, v: Value| {
        let Some(p) = to_ref(&v) else {
            return Ok(MultiValue::from_iter([Value::Boolean(false)]));
        };
        Ok(match with_engine(lua, |e| glyph_of(e, p))? {
            Some((c, font, _)) => {
                MultiValue::from_iter([Value::Integer(c.into()), Value::Integer(font.into())])
            }
            None => MultiValue::from_iter([Value::Boolean(false)]),
        })
    })?;
    set_fn(lua, t, "traverse_char", move |lua, v: Value| {
        let start = to_ref(&v).unwrap_or(NodeRef::NULL);
        list_iterator(lua, start, direct, |e, p| match glyph_of(e, p) {
            Some((c, f, s)) if s < 256 => {
                Some(vec![Value::Integer(c.into()), Value::Integer(f.into())])
            }
            _ => None,
        })
    })?;
    set_fn(lua, t, "traverse_glyph", move |lua, v: Value| {
        let start = to_ref(&v).unwrap_or(NodeRef::NULL);
        list_iterator(lua, start, direct, |e, p| {
            glyph_of(e, p).map(|(c, f, _)| vec![Value::Integer(c.into()), Value::Integer(f.into())])
        })
    })?;
    set_fn(lua, t, "traverse_list", move |lua, v: Value| {
        let start = to_ref(&v).unwrap_or(NodeRef::NULL);
        let (iter, s, c) = list_iterator(lua, start, direct, |e, p| {
            let n = e.nodes.get(p);
            match &n.data {
                NodeData::Box(b) if n.id == id::HLIST || n.id == id::VLIST => Some(vec![
                    Value::Integer(n.id.into()),
                    Value::Integer(n.subtype.into()),
                    // The list as a direct number, wrapped below.
                    Value::Integer(i64::from(b.head.0)),
                ]),
                _ => None,
            }
        })?;
        let wrapper = lua
            .load(
                "local iter, direct = ...
                 return function(s, c)
                   local n, i, st, l = iter(s, c)
                   if n == nil then return nil end
                   if l == 0 then l = nil elseif not direct then l = node.direct.tonode(l) end
                   return n, i, st, l
                 end",
            )
            .set_name("=[retex]")
            .call::<mlua::Function>((iter, direct))?;
        Ok((wrapper, s, c))
    })?;
    set_fn(lua, t, "has_glyph", move |lua, v: Value| {
        let mut p = to_ref(&v).unwrap_or(NodeRef::NULL);
        let found = with_engine(lua, |e| {
            while !p.is_null() {
                let i = e.nodes.id(p);
                if i == id::GLYPH || i == id::DISC {
                    return p;
                }
                p = e.nodes.next(p);
            }
            NodeRef::NULL
        })?;
        wrap(lua, found, direct)
    })?;
    set_fn(
        lua,
        t,
        "first_glyph",
        move |lua, (v, stop): (Value, Value)| {
            let mut p = to_ref(&v).unwrap_or(NodeRef::NULL);
            let stop = to_ref(&stop);
            // Observed: the first glyph whose subtype is 1 or 257 (a plain
            // character); `node.direct` gives 0 when there is none.
            let found = with_engine(lua, |e| {
                while !p.is_null() {
                    if glyph_of(e, p).is_some_and(|(_, _, s)| s & 0xFF == 1) {
                        return p;
                    }
                    if Some(p) == stop {
                        break;
                    }
                    p = e.nodes.next(p);
                }
                NodeRef::NULL
            })?;
            if direct && found.is_null() {
                return Ok(Value::Integer(0));
            }
            wrap(lua, found, direct)
        },
    )?;
    Ok(())
}

/// Searching attributes and fonts, the glue as set, and protected glyphs.
fn install_searches(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    set_fn(lua, t, "get_attribute", |lua, (v, n): (Value, i64)| {
        let Some(p) = to_ref(&v) else {
            return Ok(None);
        };
        with_engine(lua, |e| {
            e.nodes.get(p).attr.as_ref().and_then(|l| {
                l.iter()
                    .find(|(k, _)| i64::from(*k) == n)
                    .map(|x| i64::from(x.1))
            })
        })
    })?;
    set_fn(
        lua,
        t,
        "find_attribute",
        move |lua, (v, n): (Value, i64)| {
            let mut p = to_ref(&v).unwrap_or(NodeRef::NULL);
            let found =
                with_engine(lua, |e| {
                    while !p.is_null() {
                        if let Some(x) =
                            e.nodes.get(p).attr.as_ref().and_then(|l| {
                                l.iter().find(|(k, _)| i64::from(*k) == n).map(|x| x.1)
                            })
                        {
                            return Some((x, p));
                        }
                        p = e.nodes.next(p);
                    }
                    None
                })?;
            match found {
                Some((x, p)) => Ok(MultiValue::from_iter([
                    Value::Integer(x.into()),
                    wrap(lua, p, direct)?,
                ])),
                None => Ok(MultiValue::new()),
            }
        },
    )?;
    set_fn(
        lua,
        t,
        "effective_glue",
        |lua, (g, parent): (Value, Value)| {
            let Some(g) = to_ref(&g) else {
                return Ok(Value::Nil);
            };
            let parent = to_ref(&parent);
            with_engine(lua, |e| {
                let spec = match &e.nodes.get(g).data {
                    NodeData::Glue { spec, .. } => *spec,
                    _ => return Value::Nil,
                };
                // Observed: without a parent, the natural width, an
                // integer (with one, a float).
                let Some(b) = parent else {
                    return Value::Integer(spec.width.into());
                };
                let Some(bx) = e.nodes.box_data(b) else {
                    return Value::Number(spec.width.into());
                };
                let mut w = f64::from(spec.width);
                if bx.glue_sign == 1 && spec.stretch_order == bx.glue_order {
                    w += bx.glue_set * f64::from(spec.stretch);
                } else if bx.glue_sign == 2 && spec.shrink_order == bx.glue_order {
                    w -= bx.glue_set * f64::from(spec.shrink);
                }
                Value::Number(w.round())
            })
        },
    )?;
    for (name, protect) in [("protect_glyph", true), ("unprotect_glyph", false)] {
        set_fn(lua, t, name, move |lua, v: Value| {
            if let Some(p) = to_ref(&v) {
                with_engine(lua, |e| {
                    // Observed: protecting turns subtype 1 into 256 and
                    // adds 256 to subtypes up to 256; unprotecting takes
                    // 256 from subtypes above 256.
                    if e.nodes.id(p) == id::GLYPH {
                        let n = e.nodes.get_mut(p);
                        let s = n.subtype;
                        n.subtype = match (protect, s) {
                            (true, 1) => 256,
                            (true, s) if s <= 256 => s + 256,
                            (false, s) if s > 256 => s - 256,
                            (_, s) => s,
                        };
                    }
                })?;
            }
            Ok(())
        })?;
    }
    set_fn(lua, t, "uses_font", |lua, (v, f): (Value, i64)| {
        let Some(p) = to_ref(&v) else {
            return Ok(false);
        };
        with_engine(lua, |e| {
            let uses = |e: &Engine, mut q: NodeRef| {
                while !q.is_null() {
                    if glyph_of(e, q).is_some_and(|(_, font, _)| i64::from(font) == f) {
                        return true;
                    }
                    q = e.nodes.next(q);
                }
                false
            };
            match &e.nodes.get(p).data {
                NodeData::Glyph(g) => i64::from(g.font) == f,
                NodeData::Disc {
                    pre, post, replace, ..
                } => uses(e, *pre) || uses(e, *post) || uses(e, *replace),
                _ => false,
            }
        })
    })?;
    Ok(())
}

/// The box registers, and what only direct nodes have.
fn install_boxes(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    set_fn_caller_errors(lua, t, "getbox", move |lua, n: i64| {
        // Observed: LuaTeX names the tex function.
        if !(0..=65535).contains(&n) {
            return Err(mlua::Error::runtime(format!(
                "incorrect index value {n} for tex.getbox()"
            )));
        }
        let p = with_engine(lua, |e| {
            match e.eqtb.get(retex_engine::eqtb::Loc::Box(n as u32)) {
                retex_engine::eqtb::Val::Node(p) => p,
                _ => NodeRef::NULL,
            }
        })?;
        wrap(lua, p, direct)
    })?;
    set_fn_caller_errors(lua, t, "setbox", |lua, args: MultiValue| {
        let mut v: Vec<Value> = args.into_iter().collect();
        let global = matches!(v.first(), Some(Value::String(s)) if &*s.to_str()? == "global");
        if global {
            v.remove(0);
        }
        let n = v.first().map(int).unwrap_or(0);
        if !(0..=65535).contains(&n) {
            return Err(mlua::Error::runtime(format!(
                "incorrect index value {n} for tex.setbox()"
            )));
        }
        let n = n as u32;
        let p = v.get(1).and_then(to_ref).unwrap_or(NodeRef::NULL);
        with_engine(lua, |e| {
            e.define(
                global,
                retex_engine::eqtb::Loc::Box(n),
                retex_engine::eqtb::Val::Node(p),
            )
        })
    })?;
    if direct {
        // Observed: the number itself for a direct node.
        set_fn(lua, t, "is_direct", |_, v: Value| {
            Ok(match v {
                Value::Integer(n) if n > 0 => Value::Integer(n),
                _ => Value::Boolean(false),
            })
        })?;
    } else {
        for (name, next) in [("next", true), ("prev", false)] {
            set_fn(lua, t, name, move |lua, v: Value| {
                let Some(p) = to_ref(&v) else {
                    return Ok(Value::Nil);
                };
                let q = with_engine(lua, |e| {
                    if next {
                        e.nodes.next(p)
                    } else {
                        e.nodes.get(p).prev
                    }
                })?;
                wrap(lua, q, false)
            })?;
        }
    }
    Ok(())
}
