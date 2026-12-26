//! The functions that `node` and `node.direct` share.

use super::accessors::{install_accessors, set_fn};
use super::fields::{get_field_impl, new_data, new_whatsit, set_field};
use super::{LAttr, LNode, Pick, attr_entries, attr_proxy_field, info, int, to_ref, wrap};
use crate::with_engine;
use mlua::{Lua, MultiValue, Table, Value};
use retex_engine::Engine;
use retex_engine::nodes::{NodeData, NodeRef, id};

pub(super) fn install_common(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    install_types(lua, t, direct)?;
    install_creation(lua, t, direct)?;
    install_lists(lua, t, direct)?;
    install_fields(lua, t, direct)?;
    install_accessors(lua, t, direct)?;
    install_typesetting(lua, t, direct)?;
    install_list_ops(lua, t, direct)?;
    install_measures(lua, t)?;
    install_attributes(lua, t)?;
    Ok(())
}

/// The types and subtypes of nodes, their names and fields.
fn install_types(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    t.set(
        "types",
        lua.create_function(|lua, ()| {
            let out = lua.create_table()?;
            for (k, v) in &info().names {
                out.set(*k, v.as_str())?;
            }
            Ok(out)
        })?,
    )?;
    t.set(
        "whatsits",
        lua.create_function(|lua, ()| {
            let out = lua.create_table()?;
            for (k, v) in &info().whatsits {
                out.set(*k, v.as_str())?;
            }
            Ok(out)
        })?,
    )?;
    t.set(
        "id",
        lua.create_function(|_, name: String| Ok(info().ids.get(&name).copied()))?,
    )?;
    t.set(
        "subtype",
        lua.create_function(|_, name: String| {
            Ok(info()
                .whatsits
                .iter()
                .find(|(_, n)| *n == name)
                .map(|(k, _)| *k))
        })?,
    )?;
    t.set(
        "type",
        lua.create_function(|lua, v: Value| match &v {
            Value::Integer(n) if !matches!(v, Value::UserData(_)) => {
                Ok(info().names.get(&(*n as u8)).cloned())
            }
            _ => match to_ref(&v) {
                Some(p) => {
                    let t = with_engine(lua, |e| e.nodes.id(p))?;
                    Ok(info().names.get(&t).cloned())
                }
                None => Ok(None),
            },
        })?,
    )?;
    t.set(
        "subtypes",
        lua.create_function(|lua, v: Value| {
            let idn = match &v {
                Value::Integer(n) => *n as u8,
                Value::String(s) => match info().ids.get(&*s.to_str()?) {
                    Some(i) => *i,
                    None => return Ok(Value::Nil),
                },
                _ => return Ok(Value::Nil),
            };
            let out = lua.create_table()?;
            if let Some(st) = info().subtypes.get(&idn) {
                for (k, n) in st {
                    out.set(*k, n.as_str())?;
                }
            }
            Ok(Value::Table(out))
        })?,
    )?;
    t.set(
        "fields",
        lua.create_function(|lua, (v, sub): (Value, Option<i64>)| {
            let idn = match &v {
                Value::Integer(n) => *n as u8,
                Value::String(s) => match info().ids.get(&*s.to_str()?) {
                    Some(i) => *i,
                    None => return Ok(Value::Nil),
                },
                _ => return Ok(Value::Nil),
            };
            let list = if idn == id::WHATSIT {
                sub.and_then(|s| info().whatsit_fields.get(&(s as u16)))
            } else {
                info().fields.get(&idn)
            };
            let out = lua.create_table()?;
            if let Some(fl) = list {
                for (k, n) in fl {
                    out.set(*k, n.as_str())?;
                }
            }
            Ok(Value::Table(out))
        })?,
    )?;
    t.set(
        "is_node",
        lua.create_function(move |_, v: Value| {
            Ok(match &v {
                Value::UserData(u) => u.borrow::<LNode>().is_ok(),
                Value::Integer(n) => direct && *n > 0,
                _ => false,
            })
        })?,
    )?;
    Ok(())
}

/// Making, freeing and copying nodes and lists.
fn install_creation(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    t.set(
        "new",
        lua.create_function(move |lua, (ty, sub): (Value, Option<Value>)| {
            let t = match &ty {
                Value::Integer(n) => *n as u8,
                Value::String(s) => *info()
                    .ids
                    .get(&*s.to_str()?)
                    .ok_or_else(|| mlua::Error::runtime("unknown node type"))?,
                _ => return Err(mlua::Error::runtime("node type expected")),
            };
            let st = match &sub {
                Some(Value::Integer(n)) => *n as u16,
                Some(Value::String(s)) => {
                    let s = s.to_str()?.to_owned();
                    info()
                        .whatsits
                        .iter()
                        .find(|(_, n)| *n == s)
                        .map(|(k, _)| *k)
                        .unwrap_or(0)
                }
                _ => 0,
            };
            let data = if t == id::WHATSIT {
                NodeData::Whatsit(Box::new(new_whatsit(st)))
            } else if t == id::STYLE {
                // Observed: a style node's subtype is its style.
                NodeData::Style {
                    style: st.min(7) as u8,
                }
            } else {
                new_data(t)
            };
            // Observed: new nodes carry the current attributes.
            let p = with_engine(lua, |e| e.new_node(t, st, data))?;
            wrap(lua, p, direct)
        })?,
    )?;
    // Observed: free returns the node's successor.
    t.set(
        "free",
        lua.create_function(move |lua, v: Value| {
            impossible(lua, &v, "free")?;
            let Some(p) = to_ref(&v) else {
                return Ok(Value::Nil);
            };
            let next = with_engine(lua, |e| {
                let n = e.nodes.next(p);
                e.nodes.free(p);
                e.check_double_free();
                n
            })?;
            if next.is_null() {
                Ok(Value::Nil)
            } else {
                wrap(lua, next, direct)
            }
        })?,
    )?;
    t.set(
        "flush_node",
        lua.create_function(|lua, v: Value| {
            impossible(lua, &v, "free")?;
            if let Some(p) = to_ref(&v) {
                with_engine(lua, |e| {
                    e.nodes.free(p);
                    e.check_double_free();
                })?;
            }
            Ok(())
        })?,
    )?;
    t.set(
        "flush_list",
        lua.create_function(|lua, v: Value| {
            impossible(lua, &v, "free")?;
            if let Some(p) = to_ref(&v) {
                with_engine(lua, |e| {
                    e.nodes.flush_list(p);
                    e.check_double_free();
                })?;
            }
            Ok(())
        })?,
    )?;
    t.set(
        "copy",
        lua.create_function(move |lua, v: Value| {
            match impossible(lua, &v, "copy").map(|()| to_ref(&v))? {
                Some(p) => {
                    let q = with_engine(lua, |e| e.nodes.copy_node(p))?;
                    wrap(lua, q, direct)
                }
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    t.set(
        "copy_list",
        lua.create_function(move |lua, v: Value| {
            match impossible(lua, &v, "copy").map(|()| to_ref(&v))? {
                Some(p) => {
                    let q = with_engine(lua, |e| e.nodes.copy_list(p))?;
                    wrap(lua, q, direct)
                }
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    Ok(())
}

/// Walking through lists, and inserting and removing nodes.
fn install_lists(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    t.set(
        "tail",
        lua.create_function(move |lua, v: Value| match to_ref(&v) {
            Some(p) => {
                let q = with_engine(lua, |e| tail(e, p))?;
                wrap(lua, q, direct)
            }
            None => Ok(Value::Nil),
        })?,
    )?;
    t.set(
        "slide",
        lua.create_function(move |lua, v: Value| match to_ref(&v) {
            Some(p) => {
                let q = with_engine(lua, |e| slide(e, p))?;
                wrap(lua, q, direct)
            }
            None => Ok(Value::Nil),
        })?,
    )?;
    t.set(
        "length",
        lua.create_function(|lua, v: Value| match to_ref(&v) {
            Some(p) => with_engine(lua, |e| count(e, p, None)),
            None => Ok(0),
        })?,
    )?;
    t.set(
        "count",
        lua.create_function(|lua, (ty, v): (i64, Value)| match to_ref(&v) {
            Some(p) => with_engine(lua, |e| count(e, p, Some(ty as u8))),
            None => Ok(0),
        })?,
    )?;
    for (name, by_id) in [("traverse", false), ("traverse_id", true)] {
        t.set(
            name,
            lua.create_function(move |lua, args: MultiValue| {
                let v: Vec<Value> = args.into_iter().collect();
                let (filter, start) = if by_id {
                    (
                        Some(int(v.first().unwrap_or(&Value::Nil)) as u8),
                        v.get(1).cloned(),
                    )
                } else {
                    (None, v.first().cloned())
                };
                if let Some(Value::UserData(u)) = &start
                    && u.is::<LAttr>()
                {
                    let mut entries =
                        attr_entries(lua, u)?.into_iter().filter(move |[_, id, _]| {
                            filter.is_none_or(|f| *id == Value::Integer(i64::from(f)))
                        });
                    let iter = lua.create_function_mut(move |_, (_s, _cur): (Value, Value)| {
                        Ok(match entries.next() {
                            Some([n, _, sub]) if by_id => MultiValue::from_iter([n, sub]),
                            Some([n, id, sub]) => MultiValue::from_iter([n, id, sub]),
                            None => MultiValue::new(),
                        })
                    })?;
                    return Ok((iter, Value::Nil, Value::Nil));
                }
                let start = start.and_then(|s| to_ref(&s)).unwrap_or(NodeRef::NULL);
                let iter = lua.create_function(move |lua, (_s, cur): (Value, Value)| {
                    let next = match to_ref(&cur) {
                        Some(c) => with_engine(lua, |e| e.nodes.next(c))?,
                        None => start,
                    };
                    let mut p = next;
                    let found = with_engine(lua, |e| {
                        while !p.is_null() {
                            if filter.is_none_or(|f| e.nodes.id(p) == f) {
                                return (p, e.nodes.id(p), e.nodes.get(p).subtype);
                            }
                            p = e.nodes.next(p);
                        }
                        (NodeRef::NULL, 0, 0)
                    })?;
                    if found.0.is_null() {
                        return Ok(MultiValue::new());
                    }
                    // `traverse` yields node, id and subtype;
                    // `traverse_id` node and subtype.
                    let n = wrap(lua, found.0, direct)?;
                    let sub = Value::Integer(i64::from(found.2));
                    Ok(if by_id {
                        MultiValue::from_iter([n, sub])
                    } else {
                        MultiValue::from_iter([n, Value::Integer(i64::from(found.1)), sub])
                    })
                })?;
                Ok((iter, Value::Nil, Value::Nil))
            })?,
        )?;
    }
    t.set(
        "insert_after",
        lua.create_function(move |lua, (h, c, n): (Value, Value, Value)| {
            // Observed: without a node to insert, the head comes back.
            let (Some(n), head) = (to_ref(&n), to_ref(&h)) else {
                return Ok(MultiValue::from_iter([h, Value::Nil]));
            };
            let cur = to_ref(&c);
            // Observed: only the node is inserted, not the list it may
            // start (its `next` is replaced, the rest of its list left
            // alone); without a current node, after the tail; without a
            // head, the node alone.
            let head = with_engine(lua, |e| match head {
                None => {
                    e.nodes.get_mut(n).next = NodeRef::NULL;
                    e.nodes.get_mut(n).prev = NodeRef::NULL;
                    n
                }
                Some(h) => {
                    let c = match cur {
                        Some(c) => c,
                        None => tail(e, h),
                    };
                    // The next node is taken before linking: inserting a
                    // node after itself must not make a loop (found by
                    // fuzzing).
                    let nx = e.nodes.next(c);
                    e.nodes.link(c, n);
                    e.nodes.link(n, nx);
                    h
                }
            })?;
            Ok(MultiValue::from_iter([
                wrap(lua, head, direct)?,
                wrap(lua, n, direct)?,
            ]))
        })?,
    )?;
    t.set(
        "insert_before",
        lua.create_function(move |lua, (h, c, n): (Value, Value, Value)| {
            let Some(n) = to_ref(&n) else {
                return Ok(MultiValue::from_iter([h, Value::Nil]));
            };
            let head = to_ref(&h);
            let cur = to_ref(&c);
            // Observed: only the node is inserted, not the list it may
            // start; without a current node, before the tail; without a
            // head, the node alone.
            let head = with_engine(lua, |e| match head {
                None => {
                    e.nodes.get_mut(n).next = NodeRef::NULL;
                    e.nodes.get_mut(n).prev = NodeRef::NULL;
                    n
                }
                Some(h) => {
                    let c = match cur {
                        Some(c) => c,
                        None => tail(e, h),
                    };
                    if c == n {
                        return h;
                    }
                    let pv = predecessor(e, h, c);
                    e.nodes.link(n, c);
                    if c == h || pv.is_null() {
                        e.nodes.get_mut(n).prev = NodeRef::NULL;
                        n
                    } else {
                        e.nodes.link(pv, n);
                        h
                    }
                }
            })?;
            Ok(MultiValue::from_iter([
                wrap(lua, head, direct)?,
                wrap(lua, n, direct)?,
            ]))
        })?,
    )?;
    t.set(
        "prepend_prevdepth",
        // The box with the interline glue TeX would put before it after
        // depth `pd`, and the box's depth (as LuaTeX: for an
        // append_to_vlist_filter callback).
        lua.create_function(move |lua, (n, pd): (Value, Option<i64>)| {
            let Some(n) = to_ref(&n) else {
                return Ok(MultiValue::from_iter([Value::Nil]));
            };
            let pd = pd.unwrap_or(i64::from(retex_engine::maincontrol::IGNORE_DEPTH)) as i32;
            let (head, depth) = with_engine(lua, |e| {
                let depth = e.node_depth(n);
                match e.interline_glue(n, pd) {
                    Some(g) => {
                        e.nodes.link(g, n);
                        (g, depth)
                    }
                    None => (n, depth),
                }
            })?;
            Ok(MultiValue::from_iter([
                wrap(lua, head, direct)?,
                Value::Integer(i64::from(depth)),
            ]))
        })?,
    )?;
    t.set(
        "remove",
        lua.create_function(move |lua, (h, c): (Value, Value)| {
            // Observed: without a node to remove, the head comes back.
            let (Some(h), Some(c)) = (to_ref(&h), to_ref(&c)) else {
                return Ok(MultiValue::from_iter([h, Value::Nil]));
            };
            let (head, next) = with_engine(lua, |e| {
                let pv = predecessor(e, h, c);
                let nx = e.nodes.next(c);
                let head = if c == h {
                    nx
                } else {
                    e.nodes.link(pv, nx);
                    h
                };
                if !nx.is_null() && c == h {
                    e.nodes.get_mut(nx).prev = NodeRef::NULL;
                }
                // Observed: the removed node keeps its links.
                (head, nx)
            })?;
            Ok(MultiValue::from_iter([
                wrap(lua, head, direct)?,
                wrap(lua, next, direct)?,
            ]))
        })?,
    )?;
    Ok(())
}

/// The fields of a node by name.
fn install_fields(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    t.set(
        "has_field",
        lua.create_function(|lua, (v, f): (Value, String)| match to_ref(&v) {
            Some(p) => {
                let t = with_engine(lua, |e| e.nodes.id(p))?;
                Ok(info()
                    .fields
                    .get(&t)
                    .is_some_and(|fl| fl.iter().any(|(_, n)| *n == f)))
            }
            None => Ok(false),
        })?,
    )?;
    t.set(
        "getfield",
        lua.create_function(move |lua, (v, f): (Value, String)| match to_ref(&v) {
            Some(p) => get_field_impl(lua, p, &f, direct),
            None => Ok(attr_proxy_field(&v, &f).unwrap_or(Value::Nil)),
        })?,
    )?;
    t.set(
        "setfield",
        crate::create_function_caller_errors(lua, |lua, (v, f, x): (Value, String, Value)| {
            match to_ref(&v) {
                Some(p) => {
                    super::check_settable(lua, p, &f)?;
                    set_field(lua, p, &f, x)
                }
                None => Ok(()),
            }
        })?,
    )?;
    // Direct-style accessors (also accepted by node.* in LuaTeX).
    for name in [
        "id", "subtype", "next", "prev", "char", "font", "width", "height", "depth", "list",
        "penalty", "kern", "leader",
    ] {
        let key = if name == "list" { "head" } else { name };
        if name != "id" && name != "subtype" {
            t.set(
                format!("get{name}"),
                lua.create_function(move |lua, v: Value| match to_ref(&v) {
                    Some(p) => get_field_impl(lua, p, key, direct),
                    None => Ok(Value::Nil),
                })?,
            )?;
        } else {
            t.set(
                format!("get{name}"),
                lua.create_function(move |lua, v: Value| match to_ref(&v) {
                    Some(p) => get_field_impl(lua, p, key, direct),
                    None => Ok(attr_proxy_field(&v, key).unwrap_or(Value::Nil)),
                })?,
            )?;
        }
        t.set(
            format!("set{name}"),
            lua.create_function(move |lua, (v, x): (Value, Value)| match to_ref(&v) {
                Some(p) => set_field(lua, p, key, x),
                None => Ok(()),
            })?,
        )?;
    }
    // setfont(n, font, char): the character too, when given (luatexja
    // makes its glyphs in math so).
    t.set(
        "setfont",
        lua.create_function(move |lua, (v, f, c): (Value, Value, Option<Value>)| {
            match to_ref(&v) {
                Some(p) => {
                    set_field(lua, p, "font", f)?;
                    match c {
                        Some(c) if !c.is_nil() => set_field(lua, p, "char", c),
                        _ => Ok(()),
                    }
                }
                None => Ok(()),
            }
        })?,
    )?;
    Ok(())
}

/// The engine's operations on lists: math, ligatures, kerns, hyphenation.
fn install_typesetting(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    // Engine operations that ltluatex installs as callback defaults; the
    // real implementations come with the typesetting code.
    // node.mlist_to_hlist(head, style, penalties): the engine's conversion.
    t.set(
        "mlist_to_hlist",
        lua.create_function(move |lua, args: MultiValue| {
            let v: Vec<Value> = args.into_iter().collect();
            let head = v.first().and_then(to_ref).unwrap_or(NodeRef::NULL);
            // Observed: nodes that cannot be in a math list are LuaTeX's
            // "This can't happen (mlist1)", a boundary "(mlist3)".
            with_engine(lua, |e| {
                let mut p = head;
                let mut steps = e.nodes.capacity();
                while !p.is_null() && steps > 0 {
                    steps -= 1;
                    match e.nodes.id(p) {
                        id::GLYPH
                        | id::MATH
                        | id::MARGIN_KERN
                        | id::LOCAL_PAR
                        | id::DIR
                        | id::SUB_BOX
                        | id::UNSET
                        | id::GLUE_SPEC
                        | id::HLIST
                        | id::VLIST
                        | id::TEMP
                        | id::DELIM
                        | id::MATH_CHAR
                        | id::SUB_MLIST
                        | id::MATH_TEXT_CHAR
                        | 38 => e.confusion("mlist1"),
                        id::BOUNDARY => e.confusion("mlist3"),
                        _ => {}
                    }
                    p = e.nodes.next(p);
                }
            })?;
            let style = match v.get(1) {
                Some(Value::String(s)) => {
                    let s = s.to_str()?.to_string();
                    crate::texlib::MATH_STYLE_NAMES
                        .iter()
                        .position(|n| *n == s)
                        .unwrap_or(2) as i32
                }
                Some(Value::Integer(n)) => (*n as i32).clamp(0, 7),
                _ => 2,
            };
            let pen = matches!(v.get(2), Some(Value::Boolean(true)));
            if head.is_null() {
                return Ok(Value::Nil);
            }
            let r = with_engine(lua, |e| e.mlist_to_hlist(head, style, pen))?;
            if r.is_null() {
                return Ok(Value::Nil);
            }
            wrap(lua, r, direct)
        })?,
    )?;
    // rangedimensions(parent, first [, last]): the size of the list from
    // first up to last (exclusive), its glue set as in the box `parent`
    // (#92); the natural size if `parent` is not a box.
    t.set(
        "rangedimensions",
        lua.create_function(|lua, args: MultiValue| {
            let parent = args.front().and_then(to_ref).unwrap_or(NodeRef::NULL);
            let first = args.get(1).and_then(to_ref).unwrap_or(NodeRef::NULL);
            let stop = args.get(2).and_then(to_ref).unwrap_or(NodeRef::NULL);
            if first.is_null() {
                return Ok((0, 0, 0));
            }
            with_engine(lua, |e| {
                let set = match (!parent.is_null()).then(|| &e.nodes.get(parent).data) {
                    Some(NodeData::Box(b)) => {
                        Some((b.glue_set, i32::from(b.glue_sign), i32::from(b.glue_order)))
                    }
                    _ => None,
                };
                match set {
                    Some((gs, sign, order)) => e.set_dimensions(first, stop, gs, sign, order),
                    None => e.natural_dimensions(first, stop),
                }
            })
        })?,
    )?;
    // ligaturing(head) and kerning(head): the built-in passes; they give
    // the head, the tail and success.
    for (name, pass) in [
        ("ligaturing", retex_engine::nodeproc::NodePass::Ligaturing),
        ("kerning", retex_engine::nodeproc::NodePass::Kerning),
    ] {
        t.set(
            name,
            lua.create_function(move |lua, args: MultiValue| {
                let Some(h) = args.front().and_then(to_ref) else {
                    return Ok(MultiValue::from_iter([Value::Nil]));
                };
                let (h, tl) = with_engine(lua, |e| e.lua_node_pass(pass, h))?;
                Ok(MultiValue::from_iter([
                    wrap(lua, h, direct)?,
                    wrap(lua, tl, direct)?,
                    Value::Boolean(true),
                ]))
            })?,
        )?;
    }
    for name in ["hyphenating", "flatten_discretionaries"] {
        t.set(
            name,
            lua.create_function(move |_, args: MultiValue| Ok(args))?,
        )?;
    }
    Ok(())
}

/// The size of a list, and the font of a math family.
fn install_measures(lua: &Lua, t: &Table) -> mlua::Result<()> {
    // The font of a math family in text size.
    t.set(
        "family_font",
        // family_font(fam [, size]): the font of family `fam` in text
        // (0, the default), script (1) or scriptscript (2) size, 0 for
        // other sizes (observed).
        lua.create_function(|lua, (fam, size): (i64, Option<i64>)| {
            let size = size.unwrap_or(0);
            if !(0..retex_engine::eqtb::NUM_FAMILIES as i64).contains(&fam)
                || !(0..=2).contains(&size)
            {
                return Ok(0);
            }
            with_engine(lua, |e| i64::from(e.fam_fnt(fam as u32, size as u32)))
        })?,
    )?;
    t.set(
        "dimensions",
        lua.create_function(|lua, args: MultiValue| {
            // dimensions([glue_set, glue_sign, glue_order,] n [, t]): the
            // size of the list from n up to t (exclusive), its glue set
            // as given. Direct nodes are numbers too, so four or more
            // arguments start with the glue settings.
            let args: Vec<Value> = args.into_iter().collect();
            let (set, rest) = if args.len() >= 4 {
                let num = |v: &Value| match v {
                    Value::Integer(i) => *i as f64,
                    Value::Number(f) => *f,
                    _ => 0.0,
                };
                (
                    Some((num(&args[0]), num(&args[1]) as i32, num(&args[2]) as i32)),
                    &args[3..],
                )
            } else {
                (None, &args[..])
            };
            let refs: Vec<NodeRef> = rest.iter().filter_map(to_ref).collect();
            let Some(&first) = refs.first() else {
                return Ok((0, 0, 0));
            };
            let stop = refs.get(1).copied().unwrap_or(NodeRef::NULL);
            with_engine(lua, |e| match set {
                Some((gs, sign, order)) => e.set_dimensions(first, stop, gs, sign, order),
                None => e.natural_dimensions(first, stop),
            })
        })?,
    )?;
    Ok(())
}

/// The attributes of a node.
fn install_attributes(lua: &Lua, t: &Table) -> mlua::Result<()> {
    t.set(
        "has_attribute",
        lua.create_function(|lua, (v, n, val): (Value, i64, Option<i64>)| {
            let Some(p) = to_ref(&v) else {
                return Ok(None);
            };
            let a = with_engine(lua, |e| {
                e.nodes
                    .get(p)
                    .attr
                    .as_ref()
                    .and_then(|l| l.iter().find(|(k, _)| i64::from(*k) == n).map(|x| x.1))
            })?;
            Ok(match (a, val) {
                (Some(x), Some(w)) if i64::from(x) != w => None,
                (a, _) => a.map(i64::from),
            })
        })?,
    )?;
    t.set(
        "set_attribute",
        lua.create_function(|lua, (v, n, val): (Value, Value, Value)| {
            // Observed: both numbers are read as `lua_tointeger` does,
            // anything else being 0 (tagpdf passes nil).
            let (n, val) = (to_integer(&n), to_integer(&val));
            if let Some(p) = to_ref(&v) {
                with_engine(lua, |e| set_attr(e, p, n as u32, Some(val as i32)))?;
            }
            Ok(())
        })?,
    )?;
    t.set(
        "unset_attribute",
        lua.create_function(|lua, (v, n): (Value, i64)| {
            if let Some(p) = to_ref(&v) {
                with_engine(lua, |e| set_attr(e, p, n as u32, None))?;
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

/// A value as `lua_tointeger` converts it: integers, floats with an
/// integral value and strings holding one; 0 otherwise.
fn to_integer(v: &Value) -> i64 {
    let float = |f: f64| {
        if f.fract() == 0.0 && f >= i64::MIN as f64 && f < i64::MAX as f64 {
            f as i64
        } else {
            0
        }
    };
    match v {
        Value::Integer(n) => *n,
        Value::Number(f) => float(*f),
        Value::String(s) => match s.to_str() {
            Ok(t) => {
                let t = t.trim();
                t.parse::<i64>()
                    .ok()
                    .or_else(|| t.parse::<f64>().ok().map(float))
                    .unwrap_or(0)
            }
            Err(_) => 0,
        },
        _ => 0,
    }
}

fn set_attr(e: &mut Engine, p: NodeRef, n: u32, v: Option<i32>) {
    let node = e.nodes.get_mut(p);
    let mut list: Vec<(u32, i32)> = node.attr.as_ref().map(|l| l.to_vec()).unwrap_or_default();
    list.retain(|(k, _)| *k != n);
    if let Some(v) = v {
        list.push((n, v));
        list.sort();
    }
    node.attr = if list.is_empty() {
        None
    } else {
        Some(std::rc::Rc::new(list.into_boxed_slice()))
    };
}

/// LuaTeX's fatal error for a direct node number that names no node
/// (negative, or beyond the node memory).
fn impossible(lua: &Lua, v: &Value, what: &str) -> mlua::Result<()> {
    // Observed: freeing the temporary head that the node processing
    // callbacks get for a paragraph is "attempt to free an impossible
    // node" too (in a box, it is freed twice later).
    if what == "free"
        && let Some(p) = to_ref(v)
        && with_engine(lua, |e| p == e.nodes.par_temp)?
    {
        let msg = format!("attempt to free an impossible node {}", p.0);
        return match with_engine(lua, |e| e.luatex_fatal("nodes", &msg)) {
            Err(e) => Err(e),
        };
    }
    if let Value::Integer(n) = *v {
        let cap = with_engine(lua, |e| e.nodes.capacity())?;
        if n < 0 || n as u64 >= cap as u64 {
            let msg = format!("attempt to {what} an impossible node {n}");
            return match with_engine(lua, |e| e.luatex_fatal("nodes", &msg)) {
                Err(e) => Err(e),
            };
        }
    }
    Ok(())
}

/// The node before `c` in the list starting at `h`: its `prev` when that
/// links back to it, else the node found walking from `h` (observed:
/// LuaTeX's insert_before and remove find the place of a node linked
/// with setnext only, or whose prev was freed; luatexja's ruby joins
/// lists so), or null.
fn predecessor(e: &mut Engine, h: NodeRef, c: NodeRef) -> NodeRef {
    let pv = e.nodes.get(c).prev;
    if !pv.is_null() && !e.nodes.is_free(pv) && e.nodes.next(pv) == c {
        return pv;
    }
    if c == h {
        return NodeRef::NULL;
    }
    let mut p = h;
    let mut left = e.nodes.capacity();
    while !p.is_null() && left > 0 {
        let nx = e.nodes.next(p);
        if nx == c {
            return p;
        }
        p = nx;
        left -= 1;
    }
    pv
}

/// Ends the run for a list that Lua code linked into a loop: walking it
/// would never end (LuaTeX hangs).
fn circular(e: &mut Engine) -> ! {
    e.luatex_fatal("nodes", "circular node list")
}

/// The last node of the list `p` (`node.tail`).
fn tail(e: &mut Engine, p: NodeRef) -> NodeRef {
    match e.nodes.bounded_tail(p) {
        Some(t) => t,
        None => circular(e),
    }
}

fn slide(e: &mut Engine, mut p: NodeRef) -> NodeRef {
    for _ in 0..e.nodes.capacity() {
        let n = e.nodes.next(p);
        if n.is_null() {
            return p;
        }
        e.nodes.get_mut(n).prev = p;
        p = n;
    }
    circular(e)
}

pub(super) fn count(e: &mut Engine, mut p: NodeRef, ty: Option<u8>) -> i64 {
    let mut n = 0;
    let mut left = e.nodes.capacity();
    while !p.is_null() {
        if left == 0 {
            circular(e);
        }
        left -= 1;
        if ty.is_none_or(|t| e.nodes.id(p) == t) {
            n += 1;
        }
        p = e.nodes.next(p);
    }
    n
}

/// An iterator over the list from `start` returning, for each node that
/// `pick` accepts, the node and the values `pick` gives.
pub(super) fn list_iterator(
    lua: &Lua,
    start: NodeRef,
    direct: bool,
    pick: Pick,
) -> mlua::Result<(mlua::Function, Value, Value)> {
    let iter = lua.create_function(move |lua, (_s, cur): (Value, Value)| {
        let mut p = match to_ref(&cur) {
            Some(c) => with_engine(lua, |e| e.nodes.next(c))?,
            None => start,
        };
        let found = with_engine(lua, |e| {
            while !p.is_null() {
                if let Some(v) = pick(e, p) {
                    return Some((p, v));
                }
                p = e.nodes.next(p);
            }
            None
        })?;
        let Some((p, vals)) = found else {
            return Ok(MultiValue::new());
        };
        let mut out = vec![wrap(lua, p, direct)?];
        out.extend(vals);
        Ok(MultiValue::from_iter(out))
    })?;
    Ok((iter, Value::Nil, Value::Nil))
}

/// `hpack`, `vpack`, `write`, `last_node`, `end_of_math`,
/// `protect_glyphs` and `unprotect_glyphs` (LuaTeX manual §10.6).
fn install_list_ops(lua: &Lua, t: &Table, direct: bool) -> mlua::Result<()> {
    use retex_engine::build::PackSpec;
    for (name, horizontal) in [("hpack", true), ("vpack", false)] {
        set_fn(lua, t, name, move |lua, args: MultiValue| {
            let v: Vec<Value> = args.into_iter().collect();
            let head = v.first().and_then(to_ref).unwrap_or(NodeRef::NULL);
            let w = v.get(1).map(int).unwrap_or(0) as i32;
            let exactly = matches!(v.get(2), Some(Value::String(s)) if &*s.to_str()? == "exactly");
            let spec = if exactly {
                PackSpec::Exactly(w)
            } else {
                PackSpec::Additional(w)
            };
            let dir = match v.get(3) {
                Some(Value::String(s)) => match &*s.to_str()? {
                    "TLT" => 0,
                    "TRT" => 1,
                    "LTL" => 2,
                    "RTT" => 3,
                    _ => -1,
                },
                Some(Value::Integer(n)) => *n as i8,
                _ => -1,
            };
            let (b, badness) = with_engine(lua, |e| {
                // Without a direction, as LuaTeX: `hpack` takes the current
                // `\textdir` and `vpack` the current `\bodydir`, in every mode.
                use retex_engine::primitives_gen::assign_dir as ad;
                e.pack_dir = if dir >= 0 {
                    dir
                } else if horizontal {
                    e.dir_param(ad::TEXTDIR) as i8
                } else {
                    e.dir_param(ad::BODYDIR) as i8
                };
                let b = if horizontal {
                    e.hpack(head, spec)
                } else {
                    e.vpack(head, spec)
                };
                e.pack_dir = -1;
                (b, e.last_badness)
            })?;
            Ok((wrap(lua, b, direct)?, Value::Integer(badness.into())))
        })?;
    }
    // Appends a list to the current list.
    set_fn(lua, t, "write", |lua, v: Value| {
        if let Some(p) = to_ref(&v) {
            with_engine(lua, |e| {
                let tail = tail(e, p);
                e.tail_append(p);
                e.cur_list_mut().tail = tail;
            })?;
        }
        Ok(())
    })?;
    // Removes the last node of the current list and returns it.
    set_fn(lua, t, "last_node", move |lua, ()| {
        let p = with_engine(lua, |e| {
            let l = e.cur_list();
            let (head, tail) = (l.head, l.tail);
            if tail == head {
                return NodeRef::NULL;
            }
            let mut q = head;
            while e.nodes.next(q) != tail {
                q = e.nodes.next(q);
            }
            e.nodes.get_mut(q).next = NodeRef::NULL;
            let n = e.nodes.get_mut(tail);
            n.prev = NodeRef::NULL;
            e.cur_list_mut().tail = q;
            tail
        })?;
        wrap(lua, p, direct)
    })?;
    // The math node that ends the formula starting at a begin math node.
    set_fn(lua, t, "end_of_math", move |lua, v: Value| {
        let Some(mut p) = to_ref(&v) else {
            return Ok(Value::Nil);
        };
        let found = with_engine(lua, |e| {
            if e.nodes.id(p) == id::MATH && e.nodes.subtype(p) == 0 {
                p = e.nodes.next(p);
            }
            while !p.is_null() {
                if e.nodes.id(p) == id::MATH && e.nodes.subtype(p) == 1 {
                    return p;
                }
                p = e.nodes.next(p);
            }
            NodeRef::NULL
        })?;
        wrap(lua, found, direct)
    })?;
    for (name, protect) in [("protect_glyphs", true), ("unprotect_glyphs", false)] {
        set_fn(lua, t, name, move |lua, (h, stop): (Value, Value)| {
            let mut p = to_ref(&h).unwrap_or(NodeRef::NULL);
            let stop = to_ref(&stop);
            with_engine(lua, |e| {
                while !p.is_null() {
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
                    if Some(p) == stop {
                        break;
                    }
                    p = e.nodes.next(p);
                }
            })
        })?;
    }
    Ok(())
}
