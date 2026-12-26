//! The `node` library (LuaTeX manual §10.5) and `node.direct`.
//!
//! Node userdata ([`LNode`]) and direct integers both refer to nodes in the
//! engine's arena. Type ids, subtypes and field names come from the data
//! recorded from LuaTeX's own `node` library
//! ([`retex_engine::nodes::LUATEX_NODE_TYPES`]).

mod accessors;
mod checks;
mod fields;
mod library;
mod settable;

use std::collections::HashMap;
use std::sync::OnceLock;

use mlua::{Lua, MetaMethod, Table, UserData, UserDataMethods, Value};
use retex_engine::Engine;
use retex_engine::nodes::NodeRef;

use crate::with_engine;
use checks::{ARGUMENT_COUNT_CHECKS, require_nodes};
use fields::{get_field, set_field};
use library::install_common;
use settable::check_settable;

/// Node type information parsed from LuaTeX's API dump.
struct TypeInfo {
    names: HashMap<u8, String>,
    ids: HashMap<String, u8>,
    fields: HashMap<u8, Vec<(i32, String)>>,
    subtypes: HashMap<u8, Vec<(i32, String)>>,
    whatsits: Vec<(u16, String)>,
    whatsit_fields: HashMap<u16, Vec<(i32, String)>>,
}

fn info() -> &'static TypeInfo {
    static T: OnceLock<TypeInfo> = OnceLock::new();
    T.get_or_init(|| {
        let data = retex_engine::nodes::LUATEX_NODE_TYPES;
        let mut ti = TypeInfo {
            names: HashMap::new(),
            ids: HashMap::new(),
            fields: HashMap::new(),
            subtypes: HashMap::new(),
            whatsits: Vec::new(),
            whatsit_fields: HashMap::new(),
        };
        let pairs = |s: &str| -> Vec<(i32, String)> {
            s.split_whitespace()
                .filter_map(|kv| {
                    let (k, v) = kv.split_once('=')?;
                    Some((k.parse().ok()?, v.to_owned()))
                })
                .collect()
        };
        let mut cur: u8 = 0;
        for line in data.lines() {
            let l = line.trim_start();
            if let Some(rest) = line.strip_prefix("type ") {
                let mut it = rest.split_whitespace();
                let i: u8 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                let name = it.next().unwrap_or("").to_owned();
                ti.names.insert(i, name.clone());
                ti.ids.insert(name, i);
                cur = i;
            } else if let Some(rest) = l.strip_prefix("fields ") {
                ti.fields.insert(cur, pairs(rest));
            } else if let Some(rest) = l.strip_prefix("subtypes ") {
                ti.subtypes.insert(cur, pairs(rest));
            } else if let Some(rest) = line.strip_prefix("whatsits ") {
                ti.whatsits = pairs(rest)
                    .into_iter()
                    .map(|(k, v)| (k as u16, v))
                    .collect();
            } else if let Some(rest) = l.strip_prefix("whatsit ") {
                let mut it = rest.splitn(4, ' ');
                let _name = it.next();
                let n: u16 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                let _ = it.next();
                ti.whatsit_fields.insert(n, pairs(it.next().unwrap_or("")));
            }
        }
        ti
    })
}

/// A node userdata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LNode(pub u32);

impl UserData for LNode {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Index, |lua, this, key: String| {
            get_field(lua, NodeRef(this.0), &key)
        });
        m.add_meta_method(MetaMethod::Eq, |_, this, other: mlua::AnyUserData| {
            Ok(other
                .borrow::<LNode>()
                .map(|o| o.0 == this.0)
                .unwrap_or(false))
        });
        m.add_meta_method(MetaMethod::ToString, |lua, this, ()| {
            let p = NodeRef(this.0);
            let (t, sub, prev, next) = with_engine(lua, |e| {
                (
                    e.nodes.id(p),
                    e.nodes.subtype(p),
                    e.nodes.prev(p),
                    e.nodes.next(p),
                )
            })?;
            let name = info().names.get(&t).cloned().unwrap_or_default();
            // As LuaTeX: `<node prev < this > next : type subtype>`.
            let num = |q: NodeRef| {
                if q.is_null() {
                    "nil".to_owned()
                } else {
                    q.0.to_string()
                }
            };
            Ok(format!(
                "<node {:>6} < {:>6} > {:>6} : {name} {sub}>",
                num(prev),
                this.0,
                num(next)
            ))
        });
    }
}

/// The Lua name of node type `t` (`glyph`).
pub(crate) fn type_name(t: u8) -> String {
    info().names.get(&t).cloned().unwrap_or_default()
}

pub(crate) fn to_ref(v: &Value) -> Option<NodeRef> {
    match v {
        Value::UserData(u) => u.borrow::<LNode>().ok().map(|n| NodeRef(n.0)),
        Value::Integer(n) if *n > 0 => Some(NodeRef(*n as u32)),
        _ => None,
    }
}

pub(crate) fn wrap(lua: &Lua, p: NodeRef, direct: bool) -> mlua::Result<Value> {
    if p.is_null() {
        return Ok(Value::Nil);
    }
    if direct {
        Ok(Value::Integer(i64::from(p.0)))
    } else {
        Ok(Value::UserData(lua.create_userdata(LNode(p.0))?))
    }
}

/// An attribute list as Lua sees it (`n.attr`, `node.current_attr`): a
/// value that can be given to other nodes, compared, and traversed. LuaTeX
/// returns an `attribute_list` node (id 40), followed by an `attribute`
/// node (id 38) per attribute set; here only `id` and `subtype` are
/// fields, and [`attr_entries`] is what `node.traverse` yields.
#[derive(Clone, Debug)]
pub struct LAttr(pub retex_engine::nodes::AttrList);

impl UserData for LAttr {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Eq, |_, this, other: mlua::AnyUserData| {
            Ok(other
                .borrow::<LAttr>()
                .map(|o| o.0 == this.0)
                .unwrap_or(false))
        });
        m.add_meta_method(MetaMethod::Index, |_, _, key: Value| {
            Ok(match &key {
                Value::String(k) if k.as_bytes().as_ref() == b"id" => Value::Integer(40),
                Value::String(k) if k.as_bytes().as_ref() == b"subtype" => Value::Integer(0),
                _ => Value::Nil,
            })
        });
        m.add_meta_method(MetaMethod::ToString, |_, _, ()| {
            Ok("<node attribute_list>".to_string())
        });
    }
}

/// One `attribute` node of a traversed attribute list: its number and
/// value.
#[derive(Clone, Copy, Debug)]
struct LAttrEntry(u32, i32);

impl UserData for LAttrEntry {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Index, |_, this, key: Value| {
            let Value::String(k) = &key else {
                return Ok(Value::Nil);
            };
            Ok(match k.as_bytes().as_ref() {
                b"id" => Value::Integer(38),
                b"subtype" => Value::Integer(0),
                b"number" => Value::Integer(i64::from(this.0)),
                b"value" => Value::Integer(i64::from(this.1)),
                _ => Value::Nil,
            })
        });
        m.add_meta_method(MetaMethod::ToString, |_, _, ()| {
            Ok("<node attribute>".to_string())
        });
    }
}

/// Field `key` of an attribute list or of one of its attributes (as
/// `node.traverse` yields them), for the node functions that take one
/// (`getid`, `getsubtype`, `getfield`): luatexja walks attribute lists
/// with them.
fn attr_proxy_field(v: &Value, key: &str) -> Option<Value> {
    let Value::UserData(u) = v else {
        return None;
    };
    if u.borrow::<LAttr>().is_ok() {
        return Some(match key {
            "id" => Value::Integer(40),
            "subtype" => Value::Integer(0),
            _ => Value::Nil,
        });
    }
    let e = u.borrow::<LAttrEntry>().ok()?;
    Some(match key {
        "id" => Value::Integer(38),
        "subtype" => Value::Integer(0),
        "number" => Value::Integer(i64::from(e.0)),
        "value" => Value::Integer(i64::from(e.1)),
        _ => Value::Nil,
    })
}

/// What `node.traverse` yields for an attribute list: the list itself,
/// then each attribute (node, id and subtype).
fn attr_entries(lua: &Lua, list: &mlua::AnyUserData) -> mlua::Result<Vec<[Value; 3]>> {
    let a = list.borrow::<LAttr>()?.0.clone();
    let mut out = vec![[
        Value::UserData(list.clone()),
        Value::Integer(40),
        Value::Integer(0),
    ]];
    for &(n, v) in a.iter() {
        out.push([
            Value::UserData(lua.create_userdata(LAttrEntry(n, v))?),
            Value::Integer(38),
            Value::Integer(0),
        ]);
    }
    Ok(out)
}

/// `n.attr`: nil for a node without attributes.
fn attr_value(lua: &Lua, p: NodeRef) -> mlua::Result<Value> {
    match with_engine(lua, |e| e.nodes.attr(p).cloned())? {
        Some(a) => Ok(Value::UserData(lua.create_userdata(LAttr(a))?)),
        None => Ok(Value::Nil),
    }
}

/// `n.attr = v`: another node's list, or nil.
fn set_attr_value(lua: &Lua, p: NodeRef, v: &Value) -> mlua::Result<()> {
    let a = match v {
        Value::UserData(u) => match u.borrow::<LAttr>() {
            Ok(a) => Some(a.0.clone()),
            Err(_) => return Ok(()),
        },
        Value::Nil => None,
        _ => return Ok(()),
    };
    with_engine(lua, |e| e.nodes.set_attr(p, a))
}

fn int(v: &Value) -> i64 {
    match v {
        Value::Integer(n) => *n,
        Value::Number(n) => n.round() as i64,
        Value::Boolean(b) => i64::from(*b),
        _ => 0,
    }
}

/// Installs `node` and `node.direct`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let node = lua.create_table()?;
    let direct = lua.create_table()?;
    for (t, is_direct) in [(&node, false), (&direct, true)] {
        install_common(lua, t, is_direct)?;
    }
    direct.set(
        "todirect",
        lua.create_function(|_, v: Value| Ok(to_ref(&v).map(|p| i64::from(p.0))))?,
    )?;
    direct.set(
        "tonode",
        lua.create_function(|lua, v: Value| match to_ref(&v) {
            Some(p) => wrap(lua, p, false),
            None => Ok(Value::Nil),
        })?,
    )?;
    // An error of an assignment is a plain string with its position, which
    // mlua's own metamethods do not give.
    let assign = crate::create_function_caller_errors(
        lua,
        |lua, (this, key, v): (mlua::UserDataRef<LNode>, String, Value)| {
            let p = NodeRef(this.0);
            check_settable(lua, p, &key)?;
            set_field(lua, p, &key, v)
        },
    )?;
    lua.load("local node, assign = ... debug.getmetatable(node).__newindex = assign")
        .call::<()>((lua.create_userdata(LNode(0))?, assign))?;
    install_properties(lua, &node, &direct)?;
    require_nodes(lua, &node)?;
    node.set("direct", direct)?;
    lua.globals().set("node", node)?;
    lua.load(ARGUMENT_COUNT_CHECKS)
        .set_name("=[retex node checks]")
        .exec()?;
    Ok(())
}

/// Registry key of the table holding node properties by direct number.
const PROPERTIES_KEY: &str = "retex.node.properties";

/// The property store, with the engine's pending frees and copies of
/// nodes with properties applied (see [`retex_engine::nodes::Properties`]).
fn properties(lua: &Lua) -> mlua::Result<Table> {
    let store: Table = match lua.named_registry_value::<Value>(PROPERTIES_KEY)? {
        Value::Table(t) => t,
        _ => {
            let t = lua.create_table()?;
            lua.set_named_registry_value(PROPERTIES_KEY, &t)?;
            t
        }
    };
    let events = with_engine(lua, |e| std::mem::take(&mut e.nodes.props.events))?;
    for ev in events {
        match ev {
            retex_engine::nodes::PropEvent::Flush(n) => store.raw_set(n, Value::Nil)?,
            retex_engine::nodes::PropEvent::Copy(from, to) => {
                // Observed (properties mode copy): a table is inherited
                // through `__index`; other values are not copied.
                let v = match store.raw_get::<Value>(from)? {
                    Value::Table(t) => {
                        let copy = lua.create_table()?;
                        let mt = lua.create_table()?;
                        mt.set("__index", t)?;
                        copy.set_metatable(Some(mt))?;
                        Value::Table(copy)
                    }
                    _ => Value::Nil,
                };
                if v.is_nil() {
                    with_engine(lua, |e| e.nodes.props.nodes.remove(&to))?;
                }
                store.raw_set(to, v)?;
            }
        }
    }
    Ok(store)
}

fn set_property(lua: &Lua, p: NodeRef, v: Value) -> mlua::Result<()> {
    let store = properties(lua)?;
    with_engine(lua, |e| {
        let props = &mut e.nodes.props;
        if v.is_nil() {
            props.nodes.remove(&p.0);
        } else if props.flush || props.copy {
            props.nodes.insert(p.0);
        }
    })?;
    store.raw_set(p.0, v)
}

/// Sets the `injections` of glyph `n`'s properties as luaotfload does for
/// a glyph with kerns `left` before and `right` after it (see
/// `otfnodes::take_injections`), keeping its other properties.
pub(crate) fn set_injections(lua: &Lua, n: NodeRef, left: i32, right: i32) -> mlua::Result<()> {
    let store = properties(lua)?;
    let t = match store.raw_get::<Value>(n.0)? {
        Value::Table(t) => t,
        _ => {
            let t = lua.create_table()?;
            set_property(lua, n, Value::Table(t.clone()))?;
            t
        }
    };
    let inj = lua.create_table()?;
    inj.set("leftkern", f64::from(left))?;
    inj.set("rightkern", f64::from(right))?;
    t.set("injections", inj)
}

/// Sets the `glyph_info` property of glyph `n` (luaotfload's text of a
/// `mode=harf` glyph for box displays, see `otfactual`), keeping its other
/// properties.
pub(crate) fn set_glyph_info(lua: &Lua, n: NodeRef, text: &str) -> mlua::Result<()> {
    let store = properties(lua)?;
    let t = match store.raw_get::<Value>(n.0)? {
        Value::Table(t) => t,
        _ => {
            let t = lua.create_table()?;
            set_property(lua, n, Value::Table(t.clone()))?;
            t
        }
    };
    t.set("glyph_info", text)
}

/// `get_properties_table`, `getproperty`, `setproperty`,
/// `flush_properties_table` and `set_properties_mode` (LuaTeX manual
/// §10.6.6). The tables returned by `get_properties_table` are proxies
/// indexed by node (`node`) or direct number (`node.direct`), so that
/// properties of freed nodes go away as in LuaTeX.
fn install_properties(lua: &Lua, node: &Table, direct: &Table) -> mlua::Result<()> {
    for t in [node, direct] {
        let proxy = lua.create_table()?;
        let mt = lua.create_table()?;
        mt.set(
            "__index",
            lua.create_function(|lua, (_t, k): (Value, Value)| match to_ref(&k) {
                Some(p) => properties(lua)?.raw_get::<Value>(p.0),
                None => Ok(Value::Nil),
            })?,
        )?;
        mt.set(
            "__newindex",
            lua.create_function(|lua, (_t, k, v): (Value, Value, Value)| match to_ref(&k) {
                Some(p) => set_property(lua, p, v),
                None => Ok(()),
            })?,
        )?;
        proxy.set_metatable(Some(mt))?;
        t.set(
            "get_properties_table",
            lua.create_function(move |_, ()| Ok(proxy.clone()))?,
        )?;
        t.set(
            "getproperty",
            lua.create_function(|lua, v: Value| match to_ref(&v) {
                Some(p) => properties(lua)?.raw_get::<Value>(p.0),
                None => Ok(Value::Nil),
            })?,
        )?;
        t.set(
            "setproperty",
            lua.create_function(|lua, (v, x): (Value, Value)| match to_ref(&v) {
                Some(p) => set_property(lua, p, x),
                None => Ok(()),
            })?,
        )?;
        t.set(
            "flush_properties_table",
            lua.create_function(|lua, ()| {
                let store = lua.create_table()?;
                lua.set_named_registry_value(PROPERTIES_KEY, &store)?;
                with_engine(lua, |e| {
                    e.nodes.props.nodes.clear();
                    e.nodes.props.events.clear();
                })
            })?,
        )?;
        t.set(
            "set_properties_mode",
            lua.create_function(|lua, (flush, copy): (Option<bool>, Option<bool>)| {
                with_engine(lua, |e| {
                    e.nodes.props.flush = flush.unwrap_or(false);
                    e.nodes.props.copy = copy.unwrap_or(false);
                })
            })?,
        )?;
    }
    Ok(())
}

/// What a list iterator returns besides the node.
type Pick = fn(&Engine, NodeRef) -> Option<Vec<Value>>;

/// Registry key of the table of Lua values kept by reference.
const LUA_REFS_KEY: &str = "retex.node.luarefs";

fn lua_refs(lua: &Lua) -> mlua::Result<Table> {
    match lua.named_registry_value::<Value>(LUA_REFS_KEY)? {
        Value::Table(t) => Ok(t),
        _ => {
            let t = lua.create_table()?;
            lua.set_named_registry_value(LUA_REFS_KEY, &t)?;
            Ok(t)
        }
    }
}

/// The table of Lua values kept by reference, with the values of the
/// references node copies made since the last call.
pub(crate) fn lua_refs_synced(lua: &Lua) -> mlua::Result<Table> {
    let refs = lua_refs(lua)?;
    let copies = with_engine(lua, |e| std::mem::take(&mut e.nodes.lua_refs.copies))?;
    for (new, old) in copies {
        let v: Value = refs.raw_get(old)?;
        refs.raw_set(new, v)?;
    }
    Ok(refs)
}

/// Keeps a Lua value by reference; returns its number (see
/// [`retex_engine::nodes::LuaRefs`]; they only show in box displays).
pub(crate) fn lua_ref(lua: &Lua, v: Value) -> mlua::Result<i32> {
    let refs = lua_refs_synced(lua)?;
    let n = with_engine(lua, |e| e.nodes.lua_refs.take())?;
    refs.raw_set(n, v)?;
    Ok(n)
}
