//! The node fields that LuaTeX lets Lua code set: an assignment to any
//! other field is an error (`You cannot set field width in a node of type
//! penalty`), by assignment as by `setfield`; the accessors such as
//! `setwidth` ignore it.

use std::sync::OnceLock;

use mlua::Lua;
use retex_engine::nodes::{NodeRef, id};

use crate::with_engine;

/// Observed for each type of node: `type subtype name: fields`, where the
/// subtype is `-` except for whatsits, and `*` stands for any field.
const FIELDS: &str = include_str!("../../data/luatex-settable-fields.txt");

/// The fields of the node types, and those of the whatsit subtypes.
struct Settable {
    nodes: Vec<Vec<&'static str>>,
    whatsits: Vec<Vec<&'static str>>,
}

fn settable() -> &'static Settable {
    static TABLE: OnceLock<Settable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = Settable {
            nodes: Vec::new(),
            whatsits: Vec::new(),
        };
        for line in FIELDS.lines() {
            let Some((head, fields)) = line.split_once(": ") else {
                continue;
            };
            let mut head = head.split(' ');
            let (Some(ty), Some(sub)) = (head.next(), head.next()) else {
                continue;
            };
            let (list, i) = match sub.parse::<usize>() {
                Ok(s) => (&mut t.whatsits, s),
                Err(_) => (&mut t.nodes, ty.parse().unwrap_or(0)),
            };
            if list.len() <= i {
                list.resize(i + 1, Vec::new());
            }
            list[i] = fields.split(' ').collect();
        }
        t
    })
}

/// An error unless LuaTeX sets field `key` of node `p`.
pub(super) fn check_settable(lua: &Lua, p: NodeRef, key: &str) -> mlua::Result<()> {
    if matches!(key, "next" | "prev" | "attr" | "subtype") {
        return Ok(());
    }
    let (ty, sub) = with_engine(lua, |e| {
        let n = e.nodes.get(p);
        (n.id, n.subtype)
    })?;
    let t = settable();
    let fields = if ty == id::WHATSIT {
        t.whatsits.get(usize::from(sub))
    } else {
        t.nodes.get(usize::from(ty))
    };
    // Of an unknown type nothing was observed.
    if fields.is_none_or(|f| f.is_empty() || f[0] == "*" || f.contains(&key)) {
        return Ok(());
    }
    Err(mlua::Error::runtime(format!(
        "You cannot set field {key} in a node of type {}",
        retex_engine::nodes::type_name(ty)
    )))
}
