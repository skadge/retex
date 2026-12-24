//! What the functions of `node` accept as a node argument, and their errors.

use super::{LAttr, LNode};
use crate::with_engine;
use mlua::{Lua, MultiValue, Table, Value};

/// How a function of the `node` library treats its node argument when it
/// is missing, nil, or not a node (observed in LuaTeX; "fatal" is its
/// error "lua <node> expected, not an object with type ...").
#[derive(Clone, Copy)]
struct NodeArg {
    /// The argument's position (0-based).
    pos: usize,
    /// A missing argument is fine (the function returns nothing).
    absent_ok: bool,
    /// nil is fine.
    nil_ok: bool,
}

const STRICT: NodeArg = NodeArg {
    pos: 0,
    absent_ok: false,
    nil_ok: false,
};

const NIL_OK: NodeArg = NodeArg {
    pos: 0,
    absent_ok: false,
    nil_ok: true,
};

const ABSENT_OK: NodeArg = NodeArg {
    pos: 0,
    absent_ok: true,
    nil_ok: false,
};

const NOTHING_OK: NodeArg = NodeArg {
    pos: 0,
    absent_ok: true,
    nil_ok: true,
};

/// The functions of `node` (not `node.direct`) that check their node
/// argument. Before, such values were taken as no node and the run went
/// on where LuaTeX stops, or stopped where LuaTeX goes on.
const NODE_ARGUMENT: &[(&str, NodeArg)] = &[
    ("hpack", STRICT),
    ("vpack", STRICT),
    ("remove", STRICT),
    ("mlist_to_hlist", STRICT),
    ("has_attribute", STRICT),
    ("set_attribute", STRICT),
    ("unset_attribute", STRICT),
    ("protect_glyphs", STRICT),
    ("protect_glyph", STRICT),
    ("unprotect_glyphs", STRICT),
    ("unprotect_glyph", STRICT),
    ("flatten_discretionaries", STRICT),
    ("is_char", STRICT),
    ("is_glyph", STRICT),
    ("has_glyph", STRICT),
    ("getglue", STRICT),
    ("setglue", STRICT),
    ("is_zero_glue", STRICT),
    ("hyphenating", STRICT),
    ("write", ABSENT_OK),
    ("first_glyph", ABSENT_OK),
    ("kerning", ABSENT_OK),
    ("ligaturing", ABSENT_OK),
    ("copy", NIL_OK),
    ("copy_list", NIL_OK),
    ("tail", NIL_OK),
    ("length", NIL_OK),
    ("slide", NIL_OK),
    ("end_of_math", NIL_OK),
    ("traverse", NIL_OK),
    ("traverse_char", NIL_OK),
    ("traverse_glyph", NIL_OK),
    ("count", NodeArg { pos: 1, ..NIL_OK }),
    ("traverse_id", NodeArg { pos: 1, ..NIL_OK }),
    ("free", NOTHING_OK),
    ("flush_node", NOTHING_OK),
    ("flush_list", NOTHING_OK),
];

/// Lua errors (not fatal) of `node` functions called with too few
/// arguments, raised at the caller's position as LuaTeX does.
pub(super) const ARGUMENT_COUNT_CHECKS: &str = r##"
local node, direct, select, error = node, node.direct, select, error
local function check(t, name, n, msg)
  local f = t[name]
  if f == nil then return end
  t[name] = function(...)
    if select("#", ...) < n then error(msg, 2) end
    return f(...)
  end
end
check(node, "remove", 2, "Not enough arguments for node.remove()")
check(node, "insert_after", 3, "Not enough arguments for node.insert_after()")
check(node, "insert_before", 3, "Not enough arguments for node.insert_before()")
check(node, "set_attribute", 3, "incorrect number of arguments")
check(node, "unset_attribute", 2,
  "bad argument #2 to 'unset_attribute' (number expected, got no value)")
do
  local f = node.unset_attribute
  node.unset_attribute = function(...)
    local id = select(2, ...)
    if select("#", ...) >= 2 and type(id) ~= "number" then
      error("bad argument #2 to 'unset_attribute' (number expected, got " .. type(id) .. ")", 2)
    end
    return f(...)
  end
end
check(node, "dimensions", 1, "missing argument to 'dimensions' (node expected)")
check(node, "rangedimensions", 2,
  "missing argument to 'rangedimensions' (2 or more nodes expected)")
check(direct, "dimensions", 1, "missing argument to 'dimensions' (direct node expected)")
check(direct, "rangedimensions", 2,
  "missing argument to 'rangedimensions' (2 or more direct nodes expected)")
"##;

/// Wraps the functions of [`NODE_ARGUMENT`].
pub(super) fn require_nodes(lua: &Lua, node: &Table) -> mlua::Result<()> {
    for &(name, rule) in NODE_ARGUMENT {
        let Ok(f) = node.get::<mlua::Function>(name) else {
            continue;
        };
        let checked = lua.create_function(move |lua, args: MultiValue| {
            let arg = args.get(rule.pos).cloned();
            let fine = match &arg {
                None => rule.absent_ok,
                Some(Value::Nil) => rule.nil_ok,
                // Attribute lists are nodes too, for traversal.
                Some(Value::UserData(u)) => {
                    u.is::<LNode>() || (u.is::<LAttr>() && name.starts_with("traverse"))
                }
                Some(_) => false,
            };
            if !fine {
                return Err(match &arg {
                    None => {
                        let msg = "lua <node> expected, not an object with type no value";
                        match with_engine(lua, |e| e.luatex_fatal("node lib", msg)) {
                            Err(e) => e,
                        }
                    }
                    Some(v) => crate::texlib::not_a_node(lua, v),
                });
            }
            if arg.is_none() {
                // Observed: nil comes back.
                return Ok(MultiValue::from_iter([Value::Nil]));
            }
            f.call::<MultiValue>(args)
        })?;
        node.set(name, checked)?;
    }
    // node.dimensions and node.rangedimensions take glue settings or a
    // parent before the node: nil there is fatal. Observed: nil after the
    // first node is fine for node.dimensions (`node.dimensions(n, n.next)`
    // at the end of a list, as for no stop node), fatal for
    // node.rangedimensions.
    for name in ["dimensions", "rangedimensions"] {
        if let Ok(f) = node.get::<mlua::Function>(name) {
            let ranged = name == "rangedimensions";
            let checked = lua.create_function(move |lua, args: MultiValue| {
                let is_node = |v: &Value| matches!(v, Value::UserData(u) if u.is::<LNode>());
                let mut seen_node = false;
                let mut kept = Vec::with_capacity(args.len());
                for v in args {
                    if matches!(v, Value::Integer(_) | Value::Number(_)) {
                        kept.push(v);
                    } else if is_node(&v) {
                        seen_node = true;
                        kept.push(v);
                    } else if matches!(v, Value::Nil) && seen_node && !ranged {
                        // As if absent: the arguments after it are ignored.
                        break;
                    } else {
                        return Err(crate::texlib::not_a_node(lua, &v));
                    }
                }
                f.call::<MultiValue>(MultiValue::from_iter(kept))
            })?;
            node.set(name, checked)?;
        }
    }
    Ok(())
}
