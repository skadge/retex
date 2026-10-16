//! A native replacement for luaotfload.
//!
//! The LaTeX kernel loads luaotfload in `\everyjob` with
//! `require('luaotfload-main')` and `luaotfload.main()`. Here that module is
//! provided natively: `main()` makes the same `luatexbase` registrations as
//! luaotfload (so logs show the same lines), and the registered functions
//! are implemented in Rust on top of `retex-font`:
//!
//! * `luaotfload.define_font` loads OpenType fonts with luaotfload's
//!   request syntax and metrics,
//! * `luaotfload.node_processor` shapes glyph runs (ligatures, kerning) in
//!   node mode.
//!
//! The registration sequence and messages were taken from the log of a
//! lualatex run.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use mlua::{Lua, Value};
use retex_engine::Engine;
use retex_engine::fonts::{CharMetrics, FontData, FontInfo, FontKind};
use retex_engine::nodes::{GlyphData, NodeData, NodeRef, glyph_sub, id, kern_sub};
use retex_font::{LoadedFont, ShapedItem};

use crate::with_engine;

/// Host-side state of the font loader.
#[derive(Default)]
pub struct FontState {
    loader: Option<retex_font::FontLoader>,
    /// Engine font id of each loaded font (by `LoadedFont` identity).
    ids: HashMap<usize, u32>,
}

/// The Lua glue: the module table and `main`, which performs luaotfload's
/// registrations through `luatexbase` in the order lualatex shows them.
const MAIN_LUA: &str = r#"
local native = ...
local lb = luatexbase
local function noop(...) return ... end
local function log(cat, msg)
  texio.write_nl("log", "luaotfload | " .. cat .. " : " .. msg)
end
luaotfload = luaotfload or {}
luaotfload.define_font = native.define_font
luaotfload.node_processor = native.node_processor
luaotfload.main = function()
  lb.provides_module({ name = "luaotfload", date = "2024-12-03", version = "3.29",
    description = "Lua based OpenType font support" })
  lb.provides_module({ name = "lualibs", date = "2023-07-13", version = "2.76",
    description = "ConTeXt Lua standard libraries." })
  lb.provides_module({ name = "lualibs-extended", date = "2023-07-13", version = "2.76",
    description = "ConTeXt Lua libraries -- extended collection." })
  local cache = native.cache_dir()
  log("conf", 'Root cache directory is "' .. cache .. '".')
  local loader = kpse.find_file("fontloader-2023-12-28.lua", "lua") or "fontloader-2023-12-28.lua"
  log("init", 'Loading fontloader "fontloader-2023-12-28.lua" from kpse-resolved path "' .. loader .. '".')
  lb.new_attribute("luaotfload@noligature")
  log("init", "Context OpenType loader version 3.134")
  lb.add_to_callback("pre_linebreak_filter", native.node_processor, "luaotfload.node_processor")
  lb.add_to_callback("hpack_filter", native.node_processor, "luaotfload.node_processor")
  lb.add_to_callback("glyph_stream_provider", noop, "luaotfload.glyph_stream")
  lb.add_to_callback("define_font", native.define_font, "luaotfload.define_font")
  lb.new_attribute("luaotfload_color_attribute")
  log("conf", 'Root cache directory is "' .. cache .. '".')
  lb.add_to_callback("find_opentype_file", noop, "luaotfload.harf.strip_prefix")
  lb.add_to_callback("find_truetype_file", noop, "luaotfload.harf.strip_prefix")
  lb.remove_from_callback("glyph_stream_provider", "luaotfload.glyph_stream")
  lb.add_to_callback("glyph_stream_provider", noop, "luaotfload.harf.glyphstream")
  lb.add_to_callback("post_linebreak_filter", noop, "luaotfload.harf.finalize_vlist")
  lb.add_to_callback("hpack_filter", noop, "luaotfload.harf.finalize_hlist")
  lb.add_to_callback("wrapup_run", noop, "luaotfload.cleanup_files")
  lb.add_to_callback("finish_pdffile", noop, "luaotfload.harf.finalize_unicode")
  lb.add_to_callback("glyph_info", noop, "luaotfload.glyphinfo")
  lb.new_attribute("luaotfload.letterspace_done")
  lb.create_callback("luaotfload.patch_font", "simple", noop)
  lb.create_callback("luaotfload.patch_font_unsafe", "simple", noop)
  lb.add_to_callback("luaotfload.patch_font", noop, "luaotfload.aux.set_sscale_dimens")
  lb.add_to_callback("luaotfload.patch_font", noop, "luaotfload.aux.set_font_index")
  lb.add_to_callback("luaotfload.patch_font", noop, "luaotfload.aux.patch_cambria_domh")
  lb.add_to_callback("luaotfload.patch_font_unsafe", noop, "luaotfload.aux.fixup_fontdata")
  lb.add_to_callback("luaotfload.patch_font", noop, "luaotfload.aux.set_capheight")
  lb.add_to_callback("luaotfload.patch_font", noop, "luaotfload.aux.set_xheight")
  lb.add_to_callback("luaotfload.patch_font", noop, "luaotfload.rewrite_fontname")
  lb.create_callback("luaotfload.parse_color", "exclusive", noop)
  return true
end
return luaotfload
"#;

/// Installs the `luaotfload-main` module (in `package.preload`).
pub fn install(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(Rc::new(RefCell::new(FontState::default())));
    let native = lua.create_table()?;
    native.set(
        "define_font",
        lua.create_function(|lua, (name, size, _id): (mlua::String, i64, Option<i64>)| {
            let name = name.to_str()?.to_owned();
            define_font(lua, &name, size as i32)
        })?,
    )?;
    native.set(
        "node_processor",
        lua.create_function(|lua, (head, _group): (Value, Value)| {
            let h = match &head {
                Value::UserData(u) => u
                    .borrow::<crate::nodelib::LNode>()
                    .ok()
                    .map(|n| NodeRef(n.0)),
                _ => None,
            };
            if let Some(h) = h {
                let nh = with_engine(lua, |e| process_list(e, h))?;
                if nh != h {
                    return Ok(Value::UserData(
                        lua.create_userdata(crate::nodelib::LNode(nh.0))?,
                    ));
                }
            }
            Ok(Value::Boolean(true))
        })?,
    )?;
    native.set(
        "cache_dir",
        lua.create_function(|lua, ()| {
            with_engine(lua, |e| {
                e.kpse
                    .as_ref()
                    .and_then(|k| k.borrow().var_value("TEXMFVAR"))
                    .map(|v| format!("{v}/luatex-cache/generic/names"))
                    .unwrap_or_default()
            })
        })?,
    )?;
    let loader = lua.create_function(move |lua, ()| {
        let f = lua
            .load(MAIN_LUA)
            .set_name("=luaotfload-main")
            .into_function()?;
        let native: mlua::Table = lua.named_registry_value("retex.luaotfload.native")?;
        f.call::<Value>(native)
    })?;
    lua.set_named_registry_value("retex.luaotfload.native", native)?;
    let package: mlua::Table = lua.globals().get("package")?;
    let preload: mlua::Table = package.get("preload")?;
    preload.set("luaotfload-main", loader)?;
    Ok(())
}

/// Loads a font for the `define_font` callback and registers it with the
/// engine. Returns the engine font id, or nil if the font cannot be loaded.
fn define_font(lua: &Lua, name: &str, size: i32) -> mlua::Result<Value> {
    let state = lua
        .app_data_ref::<Rc<RefCell<FontState>>>()
        .map(|s| s.clone())
        .ok_or_else(|| mlua::Error::runtime("font state missing"))?;
    let loaded: Result<Arc<LoadedFont>, String> = with_engine(lua, |e| {
        let mut st = state.borrow_mut();
        if st.loader.is_none() {
            let k = e
                .kpse
                .clone()
                .ok_or_else(|| "kpathsea unavailable".to_owned())?;
            st.loader = Some(retex_font::FontLoader::new(k));
        }
        st.loader
            .as_mut()
            .expect("loader initialized")
            .load(name, size)
            .map_err(|e| e.to_string())
    })?;
    let Ok(font) = loaded else {
        // luaotfload falls back to TeX metric files (e.g. `cmr10`).
        let plain = name.strip_prefix("file:").unwrap_or(name);
        let plain = plain.split(':').next().unwrap_or(plain).to_owned();
        let id = with_engine(lua, |e| {
            e.load_tfm(plain.as_bytes(), size).map(|mut info| {
                info.name = name.as_bytes().to_vec();
                e.register_font(info)
            })
        })?;
        return Ok(id.map_or(Value::Nil, |i| Value::Integer(i64::from(i))));
    };
    let key = Arc::as_ptr(&font) as usize;
    if let Some(&id) = state.borrow().ids.get(&key) {
        return Ok(Value::Integer(i64::from(id)));
    }
    let id = with_engine(lua, |e| {
        let tex = &font.tex;
        let mut params = vec![0; 8];
        for (i, p) in tex.params.iter().enumerate() {
            params[i + 1] = *p;
        }
        let mut chars = HashMap::with_capacity(tex.num_chars());
        for (code, m) in tex.chars() {
            chars.insert(
                code,
                CharMetrics {
                    width: m.width,
                    height: m.height,
                    depth: m.depth,
                    italic: m.italic,
                    index: u32::from(m.glyph),
                },
            );
        }
        let info = FontInfo {
            name: tex.name.clone().into_bytes(),
            size: tex.size,
            design_size: tex.design_size,
            checksum: 0,
            params,
            chars,
            hyphen_char: i32::MIN,
            skew_char: i32::MIN,
            kind: FontKind::OpenType,
            handle: 0,
            char_codes: Default::default(),
            ignore_ligatures: 0,
            data: Some(FontData(Rc::new(font.clone()))),
            lig_kern: Default::default(),
            right_boundary: None,
        };
        e.register_font(info)
    })?;
    state.borrow_mut().ids.insert(key, id);
    Ok(Value::Integer(i64::from(id)))
}

/// The OpenType font behind engine font `f`, if any.
pub fn loaded_font(e: &Engine, f: u32) -> Option<Arc<LoadedFont>> {
    let data = e.font(f).data.as_ref()?;
    data.0.downcast_ref::<Arc<LoadedFont>>().cloned()
}

/// Shapes all runs of unprocessed glyphs in the list starting at `head`
/// (luaotfload's node mode). Glyphs keep their attributes; ligatures get
/// their components as a sublist; kerns are inserted as font kerns.
/// Returns the (possibly new) head of the list.
pub fn process_list(e: &mut Engine, head: NodeRef) -> NodeRef {
    let mut head = head;
    let mut p = head;
    while !p.is_null() {
        let node = e.nodes.get(p);
        match &node.data {
            NodeData::Glyph(g) if node.subtype < 256 => {
                let font = g.font;
                let Some(lf) = loaded_font(e, font) else {
                    p = e.nodes.next(p);
                    continue;
                };
                // Collect the run of glyphs in this font.
                let mut run = vec![p];
                let mut q = e.nodes.next(p);
                while !q.is_null() {
                    let n = e.nodes.get(q);
                    match &n.data {
                        NodeData::Glyph(g2) if g2.font == font && n.subtype < 256 => run.push(q),
                        _ => break,
                    }
                    q = e.nodes.next(q);
                }
                let after = q;
                let new_first = shape_run(e, &lf, &run);
                if run[0] == head {
                    head = new_first;
                }
                p = after;
            }
            NodeData::Disc {
                pre, post, replace, ..
            } => {
                let (pre, post, replace) = (*pre, *post, *replace);
                let new =
                    [pre, post, replace].map(|l| if l.is_null() { l } else { process_list(e, l) });
                if let NodeData::Disc {
                    pre, post, replace, ..
                } = &mut e.nodes.get_mut(p).data
                {
                    *pre = new[0];
                    *post = new[1];
                    *replace = new[2];
                }
                p = e.nodes.next(p);
            }
            _ => p = e.nodes.next(p),
        }
    }
    head
}

/// Replaces the glyph nodes of `run` by the shaped result; returns the
/// node now in the place of the run's first node.
fn shape_run(e: &mut Engine, lf: &Arc<LoadedFont>, run: &[NodeRef]) -> NodeRef {
    let chars: Vec<u32> = run
        .iter()
        .map(|&n| match &e.nodes.get(n).data {
            NodeData::Glyph(g) => g.chr,
            _ => 0,
        })
        .collect();
    let items = lf.shaper.shape(&lf.file, &lf.tex, &chars);
    // Fast path: nothing changed except possible protection.
    let unchanged = items.len() == run.len()
        && items.iter().zip(&chars).all(|(it, &c)| {
            matches!(it, ShapedItem::Glyph(g) if g.code == c && g.components.is_empty()
                && g.x_offset == 0 && g.y_offset == 0)
        });
    let first = run[0];
    let last = *run.last().expect("non-empty run");
    if unchanged {
        for &n in run {
            e.nodes.get_mut(n).subtype |= 256;
        }
        return first;
    }
    let prev = e.nodes.get(first).prev;
    let next = e.nodes.next(last);
    let template = match &e.nodes.get(first).data {
        NodeData::Glyph(g) => g.clone(),
        _ => GlyphData::default(),
    };
    let attr = e.nodes.get(first).attr.clone();
    let mut new_nodes: Vec<NodeRef> = Vec::with_capacity(items.len());
    let mut used = 0usize; // input characters consumed so far
    for it in &items {
        match it {
            ShapedItem::Glyph(g) => {
                let n_in = g.components.len().max(1);
                let mut data = template.clone();
                data.chr = g.code;
                data.xoffset = g.x_offset;
                data.yoffset = g.y_offset;
                let mut subtype = glyph_sub::CHARACTER | 256;
                if !g.components.is_empty() {
                    // Build the component list from the original nodes.
                    let mut ch = NodeRef::NULL;
                    let mut tail = NodeRef::NULL;
                    for k in 0..g.components.len() {
                        let src = run.get(used + k).copied();
                        let c = match src {
                            Some(s) => e.nodes.copy_node(s),
                            None => e.nodes.alloc(
                                id::GLYPH,
                                glyph_sub::CHARACTER,
                                NodeData::Glyph(template.clone()),
                            ),
                        };
                        if let NodeData::Glyph(gd) = &mut e.nodes.get_mut(c).data {
                            gd.chr = g.components[k];
                        }
                        if ch.is_null() {
                            ch = c;
                        } else {
                            e.nodes.link(tail, c);
                        }
                        tail = c;
                    }
                    data.components = ch;
                    subtype = glyph_sub::LIGATURE | 256;
                }
                let n = e.nodes.alloc(id::GLYPH, subtype, NodeData::Glyph(data));
                e.nodes.get_mut(n).attr = attr.clone();
                new_nodes.push(n);
                used += n_in;
            }
            ShapedItem::Kern(k) => {
                let n = e.nodes.new_kern(*k, kern_sub::FONT);
                e.nodes.get_mut(n).attr = attr.clone();
                new_nodes.push(n);
            }
        }
    }
    // Free the original glyphs and splice the new nodes in.
    for &n in run {
        e.nodes.get_mut(n).next = NodeRef::NULL;
        e.nodes.flush_list(n);
    }
    let mut new_first = NodeRef::NULL;
    let mut cur = prev;
    for &n in &new_nodes {
        if cur.is_null() {
            e.nodes.get_mut(n).prev = NodeRef::NULL;
        } else {
            e.nodes.link(cur, n);
        }
        if new_first.is_null() {
            new_first = n;
        }
        cur = n;
    }
    if cur.is_null() {
        // Everything vanished (cannot happen for non-empty input).
        return next;
    }
    e.nodes.link(cur, next);
    new_first
}
